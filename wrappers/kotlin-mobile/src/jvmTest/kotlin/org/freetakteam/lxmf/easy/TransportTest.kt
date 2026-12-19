package org.freetakteam.lxmf.easy

import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.firstOrNull
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.freetakteam.lxmf.bindings.BindingException
import org.freetakteam.lxmf.bindings.NativeClient
import org.freetakteam.lxmf.bindings.NativeEvents
import org.freetakteam.lxmf.bindings.NoPointer

class TransportTest {
    @Test
    fun readFailureOnlyEndsTheCollectorOfAStoppedSession() = runBlocking {
        val reading = CompletableDeferred<Unit>()
        val release = CountDownLatch(1)
        val code = "SDK_APP_RUNTIME_INVALID_STATE"
        val backend = NativeBackend {
            object : NativeClient(NoPointer) {
                override fun start(profile: String, batchLimit: UInt) = "same-runtime"
                override fun stop(immediate: Boolean) = Unit
                override fun subscribe(replay: Boolean) = object : NativeEvents(NoPointer) {
                    override fun nextEvent(): String? {
                        reading.complete(Unit)
                        check(release.await(5, TimeUnit.SECONDS))
                        throw BindingException.Sdk(code, "poll after stop", false, true)
                    }
                }
            }
        }
        LxmfEasyClient(backend).use { client ->
            withTimeout(5_000) {
                client.start()
                val old = async { client.events().firstOrNull() }
                try {
                    reading.await()
                    client.stop()
                    client.start()
                } finally {
                    release.countDown()
                }
                assertNull(old.await())
                val error = assertFailsWith<LxmfEasyError.Sdk> { client.events().firstOrNull() }
                assertEquals(code, error.code)
            }
        }
    }

    @Test
    fun tailSkipsHistoryAndCollectorsReleaseTheirSessions() = runBlocking {
        LxmfEasyClient.embedded(LxmfEasyClient.createIdentity()).use { client ->
            client.start()
            client.announce()
            val firstLive = CompletableDeferred<Long>()
            val tail = launch { client.events().collect { firstLive.complete(it.sequence) } }
            withTimeout(5_000) {
                while (!firstLive.isCompleted) {
                    delay(50)
                    client.announce()
                }
                assertTrue(firstLive.await() > 1)
                client.stop()
                client.start()
                tail.join()
            }
            client.announce()
            val received = CompletableDeferred<Long>()
            val replay = launch {
                client.events(SubscriptionStart.Replay).collect { received.complete(it.sequence) }
            }
            withTimeout(5_000) {
                assertEquals(1L, received.await())
                replay.cancelAndJoin()
            }
        }
    }

    @Test
    fun signedMessageCrossesTwoIndependentEmbeddedNodes() = runBlocking {
        ServerSocket(0, 2, InetAddress.getByName("127.0.0.1")).use { server ->
            server.soTimeout = 5000
            val peers = listOf(TcpPeer("127.0.0.1:${server.localPort}", "test-network", "test-passphrase"))
            val aliceKey = LxmfEasyClient.createIdentity()
            val bobKey = LxmfEasyClient.createIdentity()
            val source = LxmfEasyClient.deliveryAddressFor(aliceKey)
            val destination = LxmfEasyClient.deliveryAddressFor(bobKey)
            LxmfEasyClient.embedded(aliceKey, peers).use { alice ->
                LxmfEasyClient.embedded(bobKey, peers).use { bob ->
                    alice.start()
                    bob.start()
                    server.accept().use { left ->
                        server.accept().use { right ->
                            relay(left, right)
                            relay(right, left)
                            alice.announce()
                            bob.announce()
                            val receipt = alice.send(SendRequest(source, destination,
                                mapOf("content" to "hello 🐦"), "correlation", 30_000, "opportunistic"))
                            assertNotEquals(receipt.correlationId, receipt.messageId)
                            val incoming = withTimeout(10_000) {
                                bob.events(SubscriptionStart.Replay).filterIsInstance<LxmfEvent.InboundMessage>().first()
                            }
                            assertEquals(receipt.messageId, incoming.messageId)
                            assertEquals(source, incoming.source)
                            assertEquals(destination, incoming.destination)
                            assertEquals(true, incoming.signatureValid)
                            assertEquals("hello 🐦", incoming.content)
                            assertTrue(incoming.wireHex!!.startsWith(destination + source))
                            assertEquals("sent", alice.status(receipt.messageId)?.state)
                            val link = alice.openLink(destination, "lxmf", "delivery", 5000)
                            alice.identifyLink(link)
                            val active = withTimeout(5_000) {
                                alice.events(SubscriptionStart.Replay).filterIsInstance<LxmfEvent.LinkActive>().first()
                            }
                            assertEquals(link, active.linkId)
                            assertEquals(destination, active.destination)
                            assertFailsWith<LxmfEasyError.InvalidArgument> { alice.sendLink(link, ByteArray(262_144)) }
                            // The Link accepts opaque packets; the LXMF receiver still verifies signatures.
                            val tampered = incoming.wireHex.hexToByteArray()
                            tampered[32] = (tampered[32].toInt() xor 1).toByte()
                            alice.sendLink(link, tampered)
                            val rejected = withTimeout(5_000) {
                                bob.events(SubscriptionStart.Replay).filterIsInstance<LxmfEvent.Other>()
                                    .first { it.type == "inbound_dropped" && "invalid signature" in it.detailsJson }
                            }
                            val direct = alice.send(SendRequest(source, destination,
                                mapOf("content" to "over link"), "second", 30_000, "direct"))
                            val linked = withTimeout(5_000) {
                                bob.events(SubscriptionStart.Replay).filterIsInstance<LxmfEvent.InboundMessage>()
                                    .first { it.sequence > rejected.sequence }
                            }
                            assertEquals(direct.messageId, linked.messageId)
                            alice.closeLink(link)
                            assertFailsWith<LxmfEasyError.ConnectivityDisconnected> {
                                alice.sendLink(link, byteArrayOf(1))
                            }
                            Unit
                        }
                    }
                }
            }
        }
    }

    // Only bridge TCP bytes. Path discovery, encryption, signing and decoding run in Rust.
    private fun relay(from: Socket, to: Socket) = thread(isDaemon = true) {
        try {
            from.getInputStream().copyTo(to.getOutputStream())
        } catch (e: SocketException) {
            if (!from.isClosed && !to.isClosed) throw e
        }
    }
}

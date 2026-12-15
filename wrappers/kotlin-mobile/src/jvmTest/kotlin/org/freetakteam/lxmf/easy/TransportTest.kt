package org.freetakteam.lxmf.easy

import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketException
import kotlin.concurrent.thread
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

class TransportTest {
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

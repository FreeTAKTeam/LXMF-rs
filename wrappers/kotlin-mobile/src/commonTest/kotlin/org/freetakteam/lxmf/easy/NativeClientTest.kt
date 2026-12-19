package org.freetakteam.lxmf.easy

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest

class NativeClientTest {
    @Test
    fun identityAndSessionSurviveRestart() = runTest {
        val key = LxmfEasyClient.createIdentity()
        assertEquals(64, key.size)
        val address = LxmfEasyClient.deliveryAddressFor(key)
        assertEquals(32, address.length)
        assertFailsWith<LxmfEasyError.InvalidArgument> { LxmfEasyClient.deliveryAddressFor(ByteArray(63)) }
        val client = LxmfEasyClient.embedded(key)
        key.fill(0)
        client.use {
            assertFailsWith<LxmfEasyError.RuntimeNotStarted> { client.identities() }
            val handle = client.start()
            assertEquals(handle, client.start())
            val identity = client.identities().single()
            assertEquals(128, identity.publicKey.length)
            assertNotEquals(address, identity.hash)
            assertFailsWith<LxmfEasyError.Sdk> { client.start(Config.desktopDefault()) }
            client.announce()
            val event = client.events(SubscriptionStart.Replay).first() as LxmfEvent.Other
            assertEquals("announce_sent", event.type)
            assertTrue(address in event.detailsJson)
            client.stop()
            assertNotEquals(handle, client.start())
            assertEquals(identity, client.identities().single())
            assertFailsWith<LxmfEasyError.InvalidArgument> {
                client.send(SendRequest("wrong-source", address, mapOf("content" to "hi"), "id", 1000))
            }
        }
        client.close()
        assertFailsWith<LxmfEasyError.RuntimeNotStarted> { client.start() }
    }

    @Test
    fun queuePressureUsesTheActualQueueDepth() {
        fun pressure(type: String, details: String) = decodeEvent(
            """{"metadata":{"seq_no":7,"runtime_id":"node"},"kind":"QueuePressureRaised","raw_event_type":"$type","details":$details}"""
        )
        val capacity = """{"policy":"reject_new","outbound_count":12,"max_messages":10}"""
        assertEquals(LxmfEvent.QueuePressureRaised(7, 12), pressure("store_forward_capacity_reached", capacity))
        assertEquals(LxmfEvent.QueuePressureRaised(7, 3), pressure("queue_pressure", """{"pending_messages":3}"""))

        val pruned = """{"pruned_count":2,"max_messages":10}"""
        assertEquals(LxmfEvent.Other(7, "store_forward_pruned", pruned), pressure("store_forward_pruned", pruned))
        val overflow = """{"outbound_count":2147483648}"""
        assertTrue(pressure("store_forward_capacity_reached", overflow) is LxmfEvent.Other)
    }

    @Test
    fun unknownEventAndGapSurviveDecoding() {
        val metadata = """{"seq_no":9,"runtime_id":"node","added":true}"""
        val unknown = decodeEvent("""{"metadata":$metadata,"kind":{"Unknown":"future"},"raw_event_type":"future","details":{"added":42}}""")
        assertEquals(LxmfEvent.Other(9, "future", """{"added":42}"""), unknown)
        val gap = decodeEvent("""{"metadata":$metadata,"kind":{"StreamGapDetected":{"expected_seq_no":7,"observed_seq_no":9,"dropped_count":2}},"details":{}}""")
        assertEquals(LxmfEvent.StreamGapDetected(9, 7, 9, 2), gap)
    }
}

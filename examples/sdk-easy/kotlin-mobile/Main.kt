package org.example.lxmfeasy

import org.freetakteam.lxmf.easy.Config
import org.freetakteam.lxmf.easy.LxmfEasyClient
import org.freetakteam.lxmf.easy.LxmfEvent
import org.freetakteam.lxmf.easy.SendRequest
import org.freetakteam.lxmf.easy.SubscriptionStart
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

fun main() = runBlocking {
    val endpoint = System.getenv("LXMF_RPC") ?: "unix:/tmp/lxmf-rpc.sock"
    LxmfEasyClient.rpc(endpoint).use { client ->
        // lifecycle.start_stop_restart: use releases local handles without stopping a shared daemon.
        val handle = client.start(Config.mobile_default())
        println("runtime_id=${handle.runtimeId}")

        val receipt = client.send(
            SendRequest(
                source = requireNotNull(System.getenv("LXMF_SOURCE")),
                destination = requireNotNull(System.getenv("LXMF_DESTINATION")),
                payload = mapOf("title" to "hello", "content" to "sent from Kotlin easy mode"),
                correlationId = "easy-kotlin-mobile-send",
                ttlMs = 30_000,
            )
        )

        // events.delivery_ordering: replay includes events recorded before collection began.
        withTimeout(35_000) {
            client.subscribeEvents(SubscriptionStart.Replay).first { event ->
                when (event) {
                    is LxmfEvent.MessageDelivered -> event.messageId == receipt.messageId
                    is LxmfEvent.MessageFailed -> {
                        if (event.messageId == receipt.messageId) throw event.error
                        false
                    }
                    is LxmfEvent.StreamGapDetected -> client.status(receipt.messageId)?.state == "delivered"
                    is LxmfEvent.QueuePressureRaised -> {
                        println("delivery.queue_pressure: ${event.pendingMessages} pending")
                        false
                    }
                    else -> false
                }
            }
        }
        println("delivered=${receipt.messageId}")
    }
}

package org.freetakteam.lxmf.easy

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.long
import kotlinx.serialization.json.longOrNull

private fun JsonObject.text(key: String) = (this[key] as? JsonPrimitive)?.contentOrNull
private fun JsonObject.number(key: String) = (this[key] as? JsonPrimitive)?.longOrNull

// The Rust app layer owns event normalization. Preserve unknown and incomplete events.
internal fun decodeEvent(json: String): LxmfEvent {
    val event = Json.parseToJsonElement(json).jsonObject
    val metadata = event.getValue("metadata").jsonObject
    val sequence = (metadata.getValue("seq_no") as JsonPrimitive).long
    val runtime = metadata.getValue("runtime_id") as JsonPrimitive
    val id = metadata.text("message_id")
    val details = event.getValue("details")
    val data = details as? JsonObject ?: JsonObject(emptyMap())
    val gap = (event["kind"] as? JsonObject)?.get("StreamGapDetected") as? JsonObject
    if (gap != null) return LxmfEvent.StreamGapDetected(
        sequence, gap.number("expected_seq_no") ?: -1, gap.number("observed_seq_no") ?: -1,
        gap.number("dropped_count") ?: 0,
    )
    fun other() = LxmfEvent.Other(sequence, event.text("raw_event_type") ?: "unknown", details.toString())
    val linkId = data.text("link_id")
    if (linkId != null) {
        when (event.text("raw_event_type")) {
            "link_active" -> return LxmfEvent.LinkActive(sequence, linkId, data.text("destination") ?: return other())
            "link_closed" -> return LxmfEvent.LinkClosed(sequence, linkId)
            "link_data" -> {
                val hex = data.text("data_hex") ?: return other()
                val bytes = try { hex.hexToByteArray() } catch (_: IllegalArgumentException) { return other() }
                return LxmfEvent.LinkData(sequence, linkId, bytes)
            }
        }
    }
    return when (event.text("kind")) {
        "RuntimeStarted" -> LxmfEvent.RuntimeStarted(sequence, runtime.content)
        "RuntimeStopped" -> LxmfEvent.RuntimeStopped(sequence, runtime.content)
        "MessageQueued" -> LxmfEvent.MessageQueued(sequence, id ?: return other())
        "MessageDispatching" -> LxmfEvent.MessageDispatching(sequence, id ?: return other())
        "MessageSent" -> LxmfEvent.MessageSent(sequence, id ?: return other())
        "MessageDelivered" -> LxmfEvent.MessageDelivered(sequence, id ?: return other())
        "MessageFailed" -> LxmfEvent.MessageFailed(sequence, id ?: return other(),
            LxmfEasyError.Sdk(data.text("reason_code") ?: "SDK_APP_DELIVERY_FAILED",
                false, true, data.text("reason") ?: "delivery failed"))
        "QueuePressureRaised" -> {
            val pending = data.number("pending_messages") ?: data.number("outbound_count") ?: return other()
            if (pending !in 0L..Int.MAX_VALUE.toLong()) return other()
            LxmfEvent.QueuePressureRaised(sequence, pending.toInt())
        }
        "RetryScheduled" -> LxmfEvent.RetryScheduled(
            sequence, id ?: return other(), data.number("delay_ms") ?: return other())
        "InboundMessageReceived" -> {
            val message = data["message"] as? JsonObject
            val fields = (message ?: data)["fields"] as? JsonObject
            val checks = fields?.get("_lxmf") as? JsonObject
            LxmfEvent.InboundMessage(sequence, id, message?.text("source") ?: data.text("source_hash"),
                message?.text("destination") ?: data.text("destination_hash"), data.text("lxmf_bytes_hex"),
                ((checks ?: data)["signature_valid"] as? JsonPrimitive)?.booleanOrNull, details.toString(),
                (message ?: data).text("content"), (message ?: data).text("title"))
        }
        else -> other()
    }
}

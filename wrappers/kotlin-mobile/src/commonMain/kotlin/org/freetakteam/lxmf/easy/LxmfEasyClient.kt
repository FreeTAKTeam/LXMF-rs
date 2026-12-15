package org.freetakteam.lxmf.easy

import kotlinx.coroutines.flow.Flow
import org.freetakteam.lxmf.bindings.NativeClient
import org.freetakteam.lxmf.bindings.NativeTcpPeer
import org.freetakteam.lxmf.bindings.deliveryAddress
import org.freetakteam.lxmf.bindings.generateIdentity

data class Config(
    val profile: String,
    val eventBufferLimit: Int,
    val retryEnabled: Boolean,
) {
    companion object {
        fun mobile_default(): Config = Config(
            profile = "mobile_default",
            eventBufferLimit = 256,
            retryEnabled = true,
        )

        fun desktopDefault(): Config = Config("desktop_default", 64, true)
    }
}

data class RuntimeHandle(
    val runtimeId: String,
)

data class SendRequest(
    val source: String,
    val destination: String,
    val payload: Map<String, String>,
    val correlationId: String,
    val ttlMs: Long,
    val deliveryMethod: String? = null,
    val idempotencyKey: String? = null,
)

data class SendReceipt(
    val messageId: String,
    val correlationId: String,
)

data class DeliveryStatus(val state: String, val terminal: Boolean, val attempts: Long, val reason: String?)

data class Identity(val hash: String, val publicKey: String, val displayName: String?)

class TcpPeer(val endpoint: String, val networkName: String? = null, val passphrase: String? = null)

enum class SubscriptionStart {
    Tail,
    Replay,
}

enum class ShutdownMode {
    Graceful,
    Immediate,
}

sealed class LxmfEvent {
    abstract val sequence: Long

    data class RuntimeStarted(
        override val sequence: Long,
        val runtimeId: String,
    ) : LxmfEvent()

    data class RuntimeStopped(
        override val sequence: Long,
        val runtimeId: String,
    ) : LxmfEvent()

    data class MessageQueued(
        override val sequence: Long,
        val messageId: String,
    ) : LxmfEvent()

    data class MessageDispatching(
        override val sequence: Long,
        val messageId: String,
    ) : LxmfEvent()

    data class MessageSent(
        override val sequence: Long,
        val messageId: String,
    ) : LxmfEvent()

    data class MessageDelivered(
        override val sequence: Long,
        val messageId: String,
    ) : LxmfEvent()

    data class MessageFailed(
        override val sequence: Long,
        val messageId: String,
        val error: LxmfEasyError,
    ) : LxmfEvent()

    data class QueuePressureRaised(
        override val sequence: Long,
        val pendingMessages: Int,
    ) : LxmfEvent()

    data class RetryScheduled(
        override val sequence: Long,
        val messageId: String,
        val delayMs: Long,
    ) : LxmfEvent()

    data class StreamGapDetected(
        override val sequence: Long,
        val expectedNextSequence: Long,
        val observedSequence: Long,
        val droppedCount: Long = 0,
    ) : LxmfEvent()

    data class InboundMessage(
        override val sequence: Long,
        val messageId: String?,
        val source: String?,
        val destination: String?,
        val wireHex: String?,
        val signatureValid: Boolean?,
        val detailsJson: String,
        val content: String?,
        val title: String?,
    ) : LxmfEvent()

    data class Other(
        override val sequence: Long,
        val type: String,
        val detailsJson: String,
    ) : LxmfEvent()

    data class LinkActive(override val sequence: Long, val linkId: String, val destination: String) : LxmfEvent()
    data class LinkData(override val sequence: Long, val linkId: String, val data: ByteArray) : LxmfEvent()
    data class LinkClosed(override val sequence: Long, val linkId: String) : LxmfEvent()
}

sealed class LxmfEasyError(
    val code: String,
    val retryable: Boolean,
    val terminal: Boolean,
    val reason: String,
) : RuntimeException("$code: $reason") {
    class InvalidArgument(reason: String = "invalid argument") : LxmfEasyError(
        code = "SDK_APP_VALIDATION_INVALID_ARGUMENT",
        retryable = false,
        terminal = true,
        reason = reason,
    )

    class RuntimeNotStarted(reason: String = "runtime has not been started") : LxmfEasyError(
        code = "SDK_APP_RUNTIME_NOT_STARTED",
        retryable = false,
        terminal = true,
        reason = reason,
    )

    class QueuePressure(reason: String = "delivery queue pressure") : LxmfEasyError(
        code = "SDK_APP_DELIVERY_QUEUE_PRESSURE",
        retryable = true,
        terminal = false,
        reason = reason,
    )

    class ConnectivityDisconnected(reason: String = "disconnected") : LxmfEasyError(
        code = "SDK_APP_CONNECTIVITY_DISCONNECTED",
        retryable = true,
        terminal = false,
        reason = reason,
    )

    class Sdk(code: String, retryable: Boolean, terminal: Boolean, reason: String) :
        LxmfEasyError(code, retryable, terminal, reason)
}

interface LxmfEasyBackend : AutoCloseable {
    suspend fun start(config: Config): RuntimeHandle
    fun events(start: SubscriptionStart): Flow<LxmfEvent>
    suspend fun send(request: SendRequest): SendReceipt
    suspend fun stop(mode: ShutdownMode)
    suspend fun status(messageId: String): DeliveryStatus? = unsupported()
    suspend fun identities(): List<Identity> = unsupported()
    suspend fun announce(): Unit = unsupported()
    suspend fun openLink(destination: String, appName: String, aspects: String, timeoutMs: Int): String = unsupported()
    suspend fun identifyLink(linkId: String): Unit = unsupported()
    suspend fun sendLink(linkId: String, data: ByteArray): Unit = unsupported()
    suspend fun closeLink(linkId: String): Unit = unsupported()
    override fun close() = Unit
}

private fun unsupported(): Nothing = throw LxmfEasyError.Sdk(
    "SDK_APP_CAPABILITY_REQUIRED_FEATURE_MISSING", false, true, "unsupported backend operation",
)

class LxmfEasyClient(
    private val backend: LxmfEasyBackend,
) : AutoCloseable {
    companion object {
        fun rpc(endpoint: String): LxmfEasyClient =
            LxmfEasyClient(NativeBackend { NativeClient.rpc(endpoint) })

        fun zmqLocal(endpoint: String): LxmfEasyClient =
            LxmfEasyClient(NativeBackend { NativeClient.zmq(endpoint) })

        /** Client-owned copy of the key is cleared on close. The caller owns the original. */
        fun embedded(privateKey: ByteArray, tcpPeers: List<TcpPeer> = emptyList()): LxmfEasyClient {
            val key = privateKey.copyOf()
            val peers = tcpPeers.map { NativeTcpPeer(it.endpoint, it.networkName, it.passphrase) }
            return LxmfEasyClient(NativeBackend(onClose = { key.fill(0) }) {
                NativeClient.embedded(key, peers)
            })
        }

        fun createIdentity(): ByteArray = generateIdentity()

        fun deliveryAddressFor(privateKey: ByteArray): String =
            sdkCall { deliveryAddress(privateKey) }
    }

    suspend fun start(config: Config = Config.mobile_default()): RuntimeHandle =
        backend.start(config)

    fun subscribeEvents(start: SubscriptionStart = SubscriptionStart.Tail): Flow<LxmfEvent> =
        events(start)

    fun events(start: SubscriptionStart = SubscriptionStart.Tail): Flow<LxmfEvent> =
        backend.events(start)

    suspend fun send(request: SendRequest): SendReceipt =
        backend.send(request)

    suspend fun stop(mode: ShutdownMode = ShutdownMode.Graceful) =
        backend.stop(mode)

    suspend fun status(messageId: String): DeliveryStatus? = backend.status(messageId)

    suspend fun identities(): List<Identity> = backend.identities()

    suspend fun announce() = backend.announce()

    /** Resolve a named destination and open or reuse an outgoing Reticulum Link. Embedded only. */
    suspend fun openLink(
        destination: String, appName: String, aspects: String = "", timeoutMs: Int = 20_000,
    ): String = backend.openLink(destination, appName, aspects, timeoutMs)

    /** Explicitly identify this node to the remote Link peer. */
    suspend fun identifyLink(linkId: String) = backend.identifyLink(linkId)

    suspend fun sendLink(linkId: String, data: ByteArray) = backend.sendLink(linkId, data)

    suspend fun closeLink(linkId: String) = backend.closeLink(linkId)

    /** Release local resources. Explicit stop() requests SDK shutdown on the remote runtime too. */
    override fun close() = backend.close()
}

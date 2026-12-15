package org.freetakteam.lxmf.easy

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.withContext
import kotlinx.atomicfu.locks.SynchronizedObject
import kotlinx.atomicfu.locks.synchronized
import org.freetakteam.lxmf.bindings.BindingException
import org.freetakteam.lxmf.bindings.NativeClient
import org.freetakteam.lxmf.bindings.NativeSend

internal inline fun <T> sdkCall(block: () -> T): T = try {
    block()
} catch (error: BindingException.Sdk) {
    throw when (error.code) {
        "SDK_APP_VALIDATION_INVALID_ARGUMENT" -> LxmfEasyError.InvalidArgument(error.reason)
        "SDK_APP_RUNTIME_NOT_STARTED" -> LxmfEasyError.RuntimeNotStarted(error.reason)
        "SDK_APP_DELIVERY_QUEUE_PRESSURE" -> LxmfEasyError.QueuePressure(error.reason)
        "SDK_APP_CONNECTIVITY_DISCONNECTED" -> LxmfEasyError.ConnectivityDisconnected(error.reason)
        else -> LxmfEasyError.Sdk(error.code, error.retryable, error.terminal, error.reason)
    }
}

internal class NativeBackend(
    private val onClose: () -> Unit = {},
    private val open: () -> NativeClient,
) : LxmfEasyBackend {
    private class Session(val client: NativeClient, val config: Config, val handle: RuntimeHandle)

    private val lock = SynchronizedObject()
    private var current: Session? = null
    private var closed = false

    private fun session() = current ?: throw LxmfEasyError.RuntimeNotStarted()

    private suspend fun <T> io(block: () -> T): T = withContext(Dispatchers.IO) {
        synchronized(lock) { sdkCall(block) }
    }

    override suspend fun start(config: Config): RuntimeHandle = io {
        if (closed) throw LxmfEasyError.RuntimeNotStarted()
        if (config.eventBufferLimit <= 0) throw LxmfEasyError.InvalidArgument()
        current?.let {
            if (config == it.config) return@io it.handle
            throw LxmfEasyError.Sdk("SDK_APP_RUNTIME_ALREADY_RUNNING_DIFFERENT_CONFIG",
                false, true, "stop before changing configuration")
        }
        val client = open()
        try {
            val handle = RuntimeHandle(client.start(config.profile, config.eventBufferLimit.toUInt()))
            current = Session(client, config, handle)
            handle
        } finally {
            if (current == null) client.close()
        }
    }

    override fun events(start: SubscriptionStart): Flow<LxmfEvent> = flow {
        val (owner, stream) = synchronized(lock) {
            val owner = session()
            owner to sdkCall { owner.client.subscribe(start == SubscriptionStart.Replay) }
        }
        try {
            while (synchronized(lock) { current === owner }) {
                currentCoroutineContext().ensureActive()
                val json = try {
                    sdkCall { stream.nextEvent() }
                } catch (error: LxmfEasyError) {
                    // stop() can invalidate an in-flight poll before the native read returns.
                    currentCoroutineContext().ensureActive()
                    if (synchronized(lock) { current !== owner }) break
                    throw error
                } ?: continue
                if (synchronized(lock) { current === owner }) emit(decodeEvent(json))
            }
        } finally {
            stream.close()
        }
    }.flowOn(Dispatchers.IO).buffer(0)

    override suspend fun send(request: SendRequest): SendReceipt = io {
        val owner = session()
        if (request.source.isBlank() || request.destination.isBlank() || request.ttlMs <= 0 ||
            request.correlationId.isBlank() || request.idempotencyKey?.isBlank() == true
        ) throw LxmfEasyError.InvalidArgument()
        val input = NativeSend(request.source, request.destination, request.payload,
            request.correlationId, request.ttlMs.toULong(), request.deliveryMethod, request.idempotencyKey)
        SendReceipt(owner.client.send(input, owner.config.retryEnabled), request.correlationId)
    }

    override suspend fun identities() = io {
        session().client.identities().map { Identity(it.identity, it.publicKey, it.displayName) }
    }

    override suspend fun announce() = io { session().client.announce() }

    override suspend fun openLink(destination: String, appName: String, aspects: String, timeoutMs: Int) = io {
        if (timeoutMs <= 0) throw LxmfEasyError.InvalidArgument()
        session().client.openLink(destination, appName, aspects, timeoutMs.toUInt())
    }

    override suspend fun identifyLink(linkId: String) = io { session().client.identifyLink(linkId) }

    override suspend fun sendLink(linkId: String, data: ByteArray) = io { session().client.sendLink(linkId, data) }

    override suspend fun closeLink(linkId: String) = io { session().client.closeLink(linkId) }

    override suspend fun status(messageId: String) = io {
        session().client.status(messageId)?.let {
            DeliveryStatus(it.state, it.terminal, it.attempts.toLong(), it.reason)
        }
    }

    override suspend fun stop(mode: ShutdownMode) = io {
        val owner = current ?: return@io
        owner.client.stop(mode == ShutdownMode.Immediate)
        current = null
        owner.client.close()
    }

    override fun close() = synchronized(lock) {
        if (!closed) {
            closed = true
            val owner = current
            current = null
            try {
                owner?.client?.close()
            } finally {
                onClose()
            }
        }
    }
}

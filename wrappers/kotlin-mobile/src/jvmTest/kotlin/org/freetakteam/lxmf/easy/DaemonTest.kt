package org.freetakteam.lxmf.easy

import java.net.ServerSocket
import java.net.Socket
import java.nio.file.Files
import java.util.concurrent.TimeUnit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.jupiter.api.condition.EnabledIfEnvironmentVariable

@EnabledIfEnvironmentVariable(named = "RETICULUMD_BIN", matches = ".+")
class DaemonTest {
    @Test
    fun negotiateRpcAndZeroMq() = runBlocking {
        val directory = Files.createTempDirectory("lxmf-kmp").toFile()
        val (rpcPort, zmqPort) = ServerSocket(0).use { rpc ->
            ServerSocket(0).use { zmq -> rpc.localPort to zmq.localPort }
        }
        val rpc = "127.0.0.1:$rpcPort"
        val zmq = "tcp://127.0.0.1:$zmqPort"
        val daemon = ProcessBuilder(System.getenv("RETICULUMD_BIN"),
            "--rpc", rpc, "--rpc-unix", directory.resolve("rpc.sock").path,
            "--zmq-rpc-endpoint", zmq, "--identity", "test.identity", "--db", "test.db")
            .directory(directory).inheritIO().start()
        try {
            withTimeout(15_000) {
                while (true) {
                    check(daemon.isAlive) { "reticulumd exited before startup" }
                    try {
                        Socket("127.0.0.1", rpcPort).close()
                        break
                    } catch (_: java.net.ConnectException) {
                        delay(50)
                    }
                }
            }
            val sessions = listOf(LxmfEasyClient.rpc(rpc), LxmfEasyClient.zmqLocal(zmq)).map { client ->
                client.use {
                    val handle = client.start(Config.desktopDefault())
                    assertTrue(handle.runtimeId.isNotBlank() && handle.runtimeId != "rpc:$rpc")
                    // Identity visibility is scoped to each transport's authorized session.
                    assertTrue(client.identities().all { it.hash.isNotBlank() })
                    handle
                }
            }
            assertEquals(sessions.first(), sessions.last())
        } finally {
            daemon.destroy()
            if (!daemon.waitFor(5, TimeUnit.SECONDS)) daemon.destroyForcibly().waitFor()
            directory.deleteRecursively()
        }
        LxmfEasyClient.rpc(rpc).use {
            assertFailsWith<LxmfEasyError> { it.start() }
        }
        Unit
    }
}

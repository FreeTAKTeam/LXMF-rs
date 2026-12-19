# LXMF Kotlin Multiplatform SDK

`org.freetakteam.lxmf.easy` exposes the SDK app v1 easy-mode API in `commonMain`.
Choose an embedded Rust node, a local ZeroMQ pipeline, or a daemon RPC endpoint.
The native bridge uses `lxmf-sdk`, `lxmf-runtime` and `reticulum-rs-transport`
from this workspace. UniFFI and Gobley generate the platform bindings at build time.

## Use from a KMP application

Keep this checkout intact. In the consuming project's `settings.gradle.kts`:

```kotlin
includeBuild("../LXMF-rs/wrappers/kotlin-mobile")
```

In the application's `kotlin.sourceSets.commonMain.dependencies`:

```kotlin
implementation("org.freetakteam.lxmf:lxmf-kotlin-mobile-wrapper:0.17.0")
```

Gradle substitutes the local project. Use the checkout's `VERSION` when
consuming Maven artifacts. Only build targets for which the native toolchain
is installed. Android applications need the `android.permission.INTERNET`
permission for TCP and must retain JNA classes and native method names when
minifying.

```kotlin
import org.freetakteam.lxmf.easy.*

suspend fun sendText(key: ByteArray, peer: String, destination: String): SendReceipt {
    val source = LxmfEasyClient.deliveryAddressFor(key)
    return LxmfEasyClient.embedded(key, listOf(TcpPeer(peer))).use { client ->
        client.start()
        client.announce()
        client.send(SendRequest(
            source, destination, mapOf("content" to "Hello"), "greeting", 30_000,
            deliveryMethod = "opportunistic",
        ))
    }
}
```

For a long-lived node, keep the client open for the application session.
Generate a 64-byte private identity once with `LxmfEasyClient.createIdentity()`
and store it in application-managed secure storage. The client copies the key;
clear your own byte array when done. `identities()` returns identity hashes;
the LXMF delivery address is a separate hash. Use `host:port` for TCP peers.
`TcpPeer` also accepts `networkName` and `passphrase` for IFAC. Connections
are asynchronous. `start()` completes local startup, not peer discovery.

- `LxmfEasyClient.zmqLocal("tcp://127.0.0.1:5555")` and
  `LxmfEasyClient.rpc("unix:/tmp/lxmf-rpc.sock")` use daemon-owned identities.
  RPC also accepts a local `host:port`. The wrapper has no TLS credentials API.
  Identity visibility depends on the negotiated session.
- `start()` defaults to `Config.mobile_default()`. `Config.desktopDefault()`
  selects the desktop profile. `stop()` requests SDK shutdown, including on a
  remote runtime, and allows restart. `close()` permanently releases local
  handles. Use `use` or `finally`; cancel collectors when their owner exits.
- `events()` and `subscribeEvents()` return a cold `Flow<LxmfEvent>`. Each
  collector gets its own cursor. `Tail` starts at collection time; use `Replay`
  to include retained events. On `StreamGapDetected`, reconcile using `status()`.
  `eventBufferLimit` caps the requested batch size. Native waits check for
  cancellation every 200 ms. Unknown events preserve the raw type and JSON.
- `send()` returns a message ID. A `sent` status means dispatch, not proof of
  delivery. Embedded text sends use `content` and optional `title`. Embedded
  receive handles signed opportunistic and direct Link packets; Resource
  reassembly, persistent inboxes and delivery-proof tracking are outside this
  binding. Daemon retries require `retryEnabled` and an explicit `idempotencyKey`.
- Embedded `openLink(destination, appName, aspects)` verifies the named
  destination and returns the outgoing Link ID. `identifyLink(id)` is explicit.
  `sendLink(id, bytes)` sends one packet within the negotiated payload limit.
  Collect `LinkActive`, `LinkData` and `LinkClosed` through the same event flow;
  use `closeLink(id)` for teardown. Application framing belongs to the caller.
- Catch `LxmfEasyError` for `code`, `retryable` and `terminal`. Applications
  can still inject a custom `LxmfEasyBackend`.

## Build and test

From the repository root, use Rust stable, JDK 21, Gradle 9.6.0 and the
Android SDK (`ANDROID_HOME`, platform `android-37.0`). Install the generator
on `PATH` or point `GOBLEY_BINDGEN` at the executable.

```sh
cargo install gobley-uniffi-bindgen --version 0.3.7 --locked
gradle -p wrappers/kotlin-mobile test compileAndroidMain
cargo build --locked -p reticulumd --bin reticulumd
RETICULUMD_BIN="$PWD/target/debug/reticulumd" gradle -p wrappers/kotlin-mobile test
gradle -p wrappers/kotlin-mobile jvmJar -PreleaseHost=true
```

The JVM JAR bundles the build host's native library under its JNA resource
prefix. The optional daemon test starts an isolated process on loopback.
The JVM suite also bridges two embedded clients over TCP, compiles the
[daemon example](../../examples/sdk-easy/kotlin-mobile/Main.kt) and checks
the shared fixtures in `conformance-manifest.json`.

For Android (API 24+, arm64-v8a and x86_64), use NDK r28c and CMake:

```sh
sdkmanager 'platforms;android-37.0' 'build-tools;37.0.0' 'ndk;28.2.13676358'
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
gradle -p wrappers/kotlin-mobile bundleAndroidMainAar
```

The AAR in `build/outputs/aar` includes the Rust libraries. Prefer Gradle
dependency resolution over copying the AAR alone: Android also needs JNA's
AAR and the Kotlin dependencies.

For iOS on Apple Silicon with Xcode, Kotlin/Native cinterop embeds the Rust
static library in each target's KLIB:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
gradle -p wrappers/kotlin-mobile compileKotlinIosArm64 iosSimulatorArm64Test
```

The `kotlin-wrapper-conformance` and `kotlin-wrapper-ios` jobs in
`.github/workflows/ci-full.yml` run on full-CI dispatches and pull requests
labeled `run-full-CI`.

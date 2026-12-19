# Kotlin Mobile Easy-Mode Example

`Main.kt` is a JVM example using the [Kotlin Multiplatform SDK](../../../wrappers/kotlin-mobile/README.md).
Set `LXMF_SOURCE` and `LXMF_DESTINATION` to real delivery addresses and
`LXMF_RPC` to the daemon endpoint (default `unix:/tmp/lxmf-rpc.sock`).
The wrapper's `jvmTest` compilation checks the example. Run its `main` from
the IDE with a running daemon. It replays retained events after sending so
an immediate delivery notification is not missed.

The names in `Main.kt` match the SDK app v1 contract and the first-party Kotlin
wrapper source:

- `Config.mobile_default()`
- `LxmfEasyClient.rpc(...)`
- `client.start(...)`
- `client.subscribeEvents(...)`
- `client.send(...)`
- typed event kinds such as `MessageDelivered`, `StreamGapDetected`, and
  `QueuePressureRaised`

Conformance anchors:

- `lifecycle.start_stop_restart`
- `events.delivery_ordering`
- `delivery.queue_pressure`
- `connectivity.reconnect_recovery`
- `errors.typed_mapping`

The executable wrapper test anchors live at
`wrappers/kotlin-mobile/src/jvmTest/kotlin/org/freetakteam/lxmf/easy/LxmfEasyConformanceTest.kt`.

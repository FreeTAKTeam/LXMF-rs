pub mod auto;

pub mod auto_runtime;

pub mod driver;

pub mod hdlc;

pub mod i2p;

pub mod kiss;

pub mod lora;

pub mod meshtastic;

#[cfg(unix)]
pub mod local;

pub mod pipe;

pub mod rnode_multi;

pub mod rnode_ble;

pub mod rnode_bearer;

mod path_request_queue;

use path_request_queue::PathRequestQueue;

mod tx_pressure;

use tx_pressure::TxPressure;

mod rnode_bearer_interface;
mod rnode_bearer_status;

pub mod rnode_spp;

pub mod serial;

pub mod tcp_client;

pub mod tcp_server;

pub mod udp;

pub mod vrn76_kiss_ble;

pub mod weave;

include!("iface_parts/module_prelude.rs");

include!("iface_types.rs");

include!("iface_parts/txmessagetype.rs");

include!("iface_parts/ifac_wire.rs");

include!("iface_parts/interface_traffic.rs");

include!("iface_runtime.rs");

include!("iface_parts/interfacemanager.rs");
include!("iface_parts/interfacemanager_inheritance.rs");
include!("iface_parts/interfacemanager_spawning.rs");

include!("iface_parts/interfacemanager_management.rs");

include!("iface_parts/interfacemanager_traffic.rs");

include!("iface_parts/interfacemanager_send.rs");

include!("iface_tests.rs");

#[cfg(test)]
#[path = "iface/tests/shared_client_ifac.rs"]
mod shared_client_ifac;

#[cfg(test)]
#[path = "iface/tests/live_child_policy.rs"]
mod live_child_policy;

#[cfg(test)]
#[path = "iface/tests/announce_queue_capacity.rs"]
mod announce_queue_capacity;

#[cfg(test)]
#[path = "iface/tests/rns_1_5_5_child_properties.rs"]
mod rns_1_5_5_child_properties;

#[cfg(test)]
#[path = "iface/tests/path_request_queue.rs"]
mod path_request_queue_tests;

include!("node_parts/module_prelude.rs");

#[path = "node_parts/announce_stamp.rs"]
mod announce_stamp;
pub use announce_stamp::ANNOUNCE_STAMP_VALUE;

include!("node_parts/testrng.rs");

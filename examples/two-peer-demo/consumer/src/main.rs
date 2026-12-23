//! Minimal standalone Fabric consumer.
//!
//! Sends one LXMF message through a running `reticulumd` and waits until the
//! daemon reports it delivered. Run it against the sender of
//! `fabric-demo.sh --hold`, which prints the three environment variables.

use std::time::Duration;

use lxmf_sdk::app::{Client, Config, EventKind, SendRequest, SubscriptionStart};
use serde_json::json;
use tokio_stream::StreamExt;

fn required(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set; see fabric-demo.sh --hold"))
}

// `lxmf_sdk::app::Error` 0.19.0 implements `Debug` but not `std::error::Error`,
// so report its code and message explicitly.
fn sdk(error: lxmf_sdk::app::Error) -> String {
    format!("{:?}: {}", error.code, error.message)
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let endpoint = required("LXMF_RPC_ENDPOINT")?;
    let source = required("LXMF_SOURCE")?;
    let destination = required("LXMF_DESTINATION")?;

    let client = Client::rpc(endpoint);
    client.runtime().start_async(Config::desktop_default()).await.map_err(sdk)?;

    // Subscribe before sending so the delivery event cannot be missed.
    let mut events = client.events().subscribe(SubscriptionStart::Tail).map_err(sdk)?;
    let accepted = client
        .messages()
        .send_async(SendRequest::new(
            source,
            destination,
            json!({"title": "consumer", "content": "hello from a standalone Rust consumer"}),
        ))
        .await
        .map_err(sdk)?;
    // Acceptance only means the daemon queued it; delivery is reported later.
    println!("accepted message_id={}", accepted.message_id);

    let wait = async {
        while let Some(event) = events.next().await.transpose()? {
            if event.metadata.message_id.as_deref() != Some(accepted.message_id.as_str()) {
                continue;
            }
            match event.kind {
                EventKind::MessageDelivered => return Ok(true),
                EventKind::MessageFailed => return Ok(false),
                _ => {}
            }
        }
        Ok::<bool, lxmf_sdk::app::Error>(false)
    };
    match tokio::time::timeout(Duration::from_secs(60), wait).await {
        Ok(Ok(true)) => {
            println!("delivered message_id={}", accepted.message_id);
            Ok(())
        }
        Ok(Ok(false)) => Err(format!("message {} was not delivered", accepted.message_id)),
        Ok(Err(error)) => Err(sdk(error)),
        Err(_) => Err(format!("no delivery receipt for {} within 60 s", accepted.message_id)),
    }
}

use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lxmf_sdk::app::{Error, ErrorCode, Event};
use tokio::runtime::Runtime;
use tokio_stream::{Stream, StreamExt};

use crate::{failure, BindingError};

type Subscription = Pin<Box<dyn Stream<Item = Result<Event, Error>> + Send>>;

/// One cursor per Flow collector. The caller never holds the client lock while waiting.
#[derive(uniffi::Object)]
pub struct NativeEvents {
    stream: Mutex<Subscription>,
    runtime: Arc<Runtime>,
}

impl NativeEvents {
    pub fn new(
        stream: impl Stream<Item = Result<Event, Error>> + Send + 'static,
        runtime: Arc<Runtime>,
    ) -> Self {
        Self { stream: Mutex::new(Box::pin(stream)), runtime }
    }
}

#[uniffi::export]
impl NativeEvents {
    /// Bound each wait so cancellation doesn't depend on a peer sending data.
    pub fn next_event(&self) -> Result<Option<String>, BindingError> {
        let mut stream = self
            .stream
            .try_lock()
            .map_err(|_| failure(ErrorCode::RuntimeInvalidState, "subscription already in use"))?;
        match self.runtime.block_on(async {
            tokio::time::timeout(Duration::from_millis(200), stream.next()).await
        }) {
            Err(_) => Ok(None),
            Ok(None) => Err(Error::not_started().into()),
            Ok(Some(event)) => serde_json::to_string(&event?).map(Some).map_err(|_| {
                failure(ErrorCode::InternalUnexpectedFailure, "event serialization failed")
            }),
        }
    }
}

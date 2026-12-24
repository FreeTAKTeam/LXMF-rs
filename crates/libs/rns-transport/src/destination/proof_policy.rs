use std::sync::{Arc, PoisonError, RwLock};

use super::{ProofRequestedHandler, ProofStrategy};
use crate::packet::Packet;

#[derive(Clone, Default)]
struct Settings {
    strategy: ProofStrategy,
    proof_requested: Option<Arc<dyn ProofRequestedHandler>>,
}

/// Decides whether received data is acknowledged with a delivery proof.
///
/// A clone shares the settings with its source. Each Link accepted by a
/// destination holds such a clone, so a strategy changed on the destination
/// also applies to the Links it already has, as in Python Reticulum, where
/// `Link.receive` reads `self.destination.proof_strategy` for every packet.
/// Reading it here needs no lock on the destination itself.
#[derive(Clone, Default)]
pub(crate) struct ProofPolicy(Arc<RwLock<Settings>>);

impl ProofPolicy {
    pub(crate) fn strategy(&self) -> ProofStrategy {
        self.settings().strategy
    }

    pub(crate) fn set_strategy(&self, strategy: ProofStrategy) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).strategy = strategy;
    }

    pub(crate) fn set_proof_requested(&self, handler: Arc<dyn ProofRequestedHandler>) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).proof_requested = Some(handler);
    }

    /// A copy with the same settings that no longer follows this policy.
    pub(crate) fn detached(&self) -> Self {
        Self(Arc::new(RwLock::new(self.settings())))
    }

    pub(crate) fn requests_proof(&self, packet: &Packet) -> bool {
        // The callback runs on a copy, after the guard is gone, so it may
        // itself change this policy.
        let settings = self.settings();
        match settings.strategy {
            ProofStrategy::None => false,
            ProofStrategy::All => true,
            ProofStrategy::App => {
                settings.proof_requested.is_some_and(|handler| handler.proof_requested(packet))
            }
        }
    }

    fn settings(&self) -> Settings {
        self.0.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

use std::sync::Arc;

use super::Link;
use crate::destination::{ProofPolicy, ProofRequestedHandler, ProofStrategy};

impl Link {
    /// Sets whether this Link proves the plain data it receives, for this Link
    /// alone.
    ///
    /// A Link accepted by a local destination follows that destination's
    /// strategy until this is called. A Link opened from here starts at
    /// `ProofStrategy::None`, so its owner sets this when the peer may send
    /// data back over it and expects delivery proofs. Channel messages are
    /// always proven, and requests, responses and Resources keep their own
    /// acknowledgements.
    pub fn set_proof_strategy(&mut self, strategy: ProofStrategy) {
        self.proof_policy = self.proof_policy.detached();
        self.proof_policy.set_strategy(strategy);
    }

    /// Sets the callback asked under `ProofStrategy::App`, for this Link
    /// alone. See [`ProofRequestedHandler`] for what the callback must not do.
    pub fn set_proof_requested_callback(&mut self, handler: Box<dyn ProofRequestedHandler>) {
        self.proof_policy = self.proof_policy.detached();
        self.proof_policy.set_proof_requested(Arc::from(handler));
    }

    /// Makes this Link follow the policy of the destination that accepted it.
    pub(crate) fn follow_proof_policy(&mut self, policy: &ProofPolicy) {
        self.proof_policy = policy.clone();
    }
}

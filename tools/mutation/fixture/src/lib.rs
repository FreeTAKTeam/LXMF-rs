//! A validation check and a state transition with real tests, and one function
//! whose test asserts nothing. The self-test expects cargo-mutants to tell them
//! apart; adding assertions to `weakly_tested` breaks it on purpose.

pub const MAX_HOPS: u8 = 128;

pub fn accepts_hops(hops: u8) -> bool {
    hops < MAX_HOPS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    Pending,
    Active,
    Closed,
}

pub fn on_proof(state: LinkState, proof_is_valid: bool) -> LinkState {
    match state {
        LinkState::Pending if proof_is_valid => LinkState::Active,
        LinkState::Pending => LinkState::Closed,
        settled => settled,
    }
}

pub fn weakly_tested(hops: u8) -> bool {
    hops == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hop_limit_is_exclusive() {
        assert!(accepts_hops(MAX_HOPS - 1));
        assert!(!accepts_hops(MAX_HOPS));
        assert!(!accepts_hops(MAX_HOPS + 1));
    }

    #[test]
    fn only_a_valid_proof_activates_a_pending_link() {
        assert_eq!(on_proof(LinkState::Pending, true), LinkState::Active);
        assert_eq!(on_proof(LinkState::Pending, false), LinkState::Closed);
        assert_eq!(on_proof(LinkState::Closed, true), LinkState::Closed);
    }

    #[test]
    fn runs_without_checking_the_result() {
        let _ = weakly_tested(1);
    }
}

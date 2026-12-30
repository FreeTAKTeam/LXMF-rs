use crate::control::Status;

/// Every way RPP input can be refused. Variants follow the RC1 negative
/// fixture classes so conformance runners can compare them directly.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RppError {
    #[error("malformed CBOR or structure: {0}")]
    Malformed(&'static str),
    #[error("non-deterministic CBOR encoding: {0}")]
    Noncanonical(&'static str),
    #[error("unsupported RPP version {0}")]
    UnsupportedVersion(u64),
    #[error("unsupported critical extension {0}")]
    UnsupportedExtension(u64),
    #[error("invalid manifest: {0}")]
    InvalidManifest(&'static str),
    #[error("invalid signature")]
    InvalidSignature,
    #[error("invalid publication reference: {0}")]
    InvalidPublication(&'static str),
    #[error("not authorized")]
    NotAuthorized,
    #[error("request expired or outside its validity window")]
    Expired,
    #[error("invalid chunk selection")]
    InvalidSelection,
    /// The answer REJECTED. The wire gives no reason; an expired request is one.
    #[error("the publisher rejected the request; check that both clocks are right")]
    Rejected,
    #[error("size or count limit exceeded")]
    LimitExceeded,
    #[error("chunk or bundle digest mismatch")]
    ChunkMismatch,
    #[error("conflicting duplicate Resource")]
    ConflictingDuplicate,
    #[error("Resource has no accepted plan")]
    NoAcceptedPlan,
    #[error("transfer incomplete")]
    Incomplete,
    #[error("request ID reused with different bytes")]
    ReplayConflict,
    #[error("package not found")]
    NotFound,
    #[error("storage failure: {0}")]
    Storage(String),
    #[error("transport failure: {0}")]
    Transport(String),
}

impl RppError {
    /// The RDO v1 outer status a responder returns for this refusal.
    pub fn status(&self) -> Status {
        match self {
            Self::NotAuthorized => Status::NotAuthorized,
            Self::NotFound => Status::NotFound,
            Self::Storage(_) | Self::Transport(_) => Status::Error,
            _ => Status::Rejected,
        }
    }
}

impl From<rdo_core::RdoError> for RppError {
    fn from(error: rdo_core::RdoError) -> Self {
        use rdo_core::RdoError as Rdo;
        match error {
            Rdo::Malformed(reason) => Self::Malformed(reason),
            Rdo::Noncanonical(reason) => Self::Noncanonical(reason),
            Rdo::LimitExceeded => Self::LimitExceeded,
            Rdo::UnsupportedVersion(version) => Self::UnsupportedVersion(version),
            Rdo::InvalidSignature => Self::InvalidSignature,
            Rdo::InvalidRevision(reason)
            | Rdo::InvalidBinding(reason)
            | Rdo::InvalidStatement(reason) => Self::InvalidPublication(reason),
            Rdo::Transport(reason) => Self::Transport(reason),
            Rdo::Store(error) => Self::Storage(error.to_string()),
            // `RdoError` can grow. None of today's refusals ends up here.
            other => Self::Storage(other.to_string()),
        }
    }
}

impl From<std::io::Error> for RppError {
    fn from(error: std::io::Error) -> Self {
        Self::Storage(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, RppError>;

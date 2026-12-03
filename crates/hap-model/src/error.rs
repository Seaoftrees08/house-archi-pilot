use thiserror::Error;

/// Core 共通の構造化エラー型。
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    #[error("invalid plugin id: '{0}'")]
    InvalidPluginId(String),

    #[error("arithmetic overflow in {0}")]
    Overflow(&'static str),

    #[error("invariant violation [{code}]: {message}")]
    InvariantViolation { code: &'static str, message: String },

    #[error("serialization error: {0}")]
    Serialization(String),
}

impl CoreError {
    pub const fn error_code(&self) -> &'static str {
        match self {
            Self::InvalidPluginId(_) => "HAP-MODEL-001",
            Self::Overflow(_) => "HAP-MODEL-002",
            Self::InvariantViolation { code, .. } => code,
            Self::Serialization(_) => "HAP-MODEL-003",
        }
    }
}

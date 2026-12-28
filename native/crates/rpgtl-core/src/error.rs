use thiserror::Error;

#[derive(Debug, Clone, Error, uniffi::Error)]
pub enum RpgtlError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("Database error: {0}")]
    Db(String),
    #[error("Input tidak valid: {0}")]
    InvalidInput(String),
    #[error("Regex tidak valid: {0}")]
    InvalidRegex(String),
    #[error("ZIP error: {0}")]
    Zip(String),
    #[error("RGSS3A error: {0}")]
    Rgss3a(String),
    #[error("Marshal error: {0}")]
    Marshal(String),
    #[error("Diff guard gagal: {0}")]
    DiffGuard(String),
    #[error("Cadangan tidak valid: {0}")]
    Backup(String),
    #[error("Cadangan belum didukung: {0}")]
    UnsupportedBackup(String),
    #[error("{0}")]
    LlmFatal(String),
    #[error("{0}")]
    LlmTransient(String),
    #[error("Dibatalkan")]
    Cancelled,
}

impl From<std::io::Error> for RpgtlError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

impl From<rusqlite::Error> for RpgtlError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e.to_string())
    }
}

impl From<serde_json::Error> for RpgtlError {
    fn from(e: serde_json::Error) -> Self {
        Self::InvalidInput(e.to_string())
    }
}

#[derive(Debug, Clone, Default)]
pub struct TokenUsageMeta {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

#[derive(Debug, Clone)]
pub struct LlmErrDetail {
    pub message: String,
    pub status: u16,
    pub fatal: bool,
    pub aborted: bool,
    pub retry_after_ms: Option<u64>,
    pub split: bool,
    pub no_retry: bool,
    pub usage: Option<TokenUsageMeta>,
}

impl LlmErrDetail {
    pub fn fatal(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
            status: 0,
            fatal: true,
            aborted: false,
            retry_after_ms: None,
            split: false,
            no_retry: true,
            usage: None,
        }
    }

    pub fn aborted() -> Self {
        Self {
            message: "Aborted".to_string(),
            status: 0,
            fatal: false,
            aborted: true,
            retry_after_ms: None,
            split: false,
            no_retry: true,
            usage: None,
        }
    }

    pub fn into_rpgtl_error(self) -> RpgtlError {
        if self.aborted {
            RpgtlError::Cancelled
        } else if self.fatal {
            RpgtlError::LlmFatal(self.message)
        } else {
            RpgtlError::LlmTransient(self.message)
        }
    }
}

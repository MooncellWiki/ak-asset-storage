use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("External service error:\n{0}")]
    ExternalService(#[source] anyhow::Error),

    #[error("Application error:\n{0}")]
    Application(#[from] anyhow::Error),

    /// Caller-supplied input was rejected before touching any resource.
    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Job {0} is already running")]
    JobAlreadyRunning(String),

    /// An expected rejection when the request exceeds a concurrency limit.
    #[error("Too many requests: {0}")]
    RateLimited(&'static str),

    /// A transient service condition such as an index still being built.
    /// The message is fixed text written by us, so it is safe to echo back.
    #[error("Temporarily unavailable: {0}")]
    Unavailable(String),
}

pub type AppResult<T> = std::result::Result<T, AppError>;

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        Self::Application(anyhow::anyhow!(err))
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::Application(anyhow::anyhow!(err))
    }
}

use crate::AppError;
use axum::{Json, http::StatusCode, response::IntoResponse};
use serde::Serialize;

#[derive(thiserror::Error, Debug)]
pub enum WebError {
    #[error("Internal Server Error:\n{0}")]
    CustomApiError(AppError),
    #[error("Not found")]
    NotFound,
    #[error("Service Unavailable:\n{0}")]
    ServiceUnavailable(anyhow::Error),
    #[error("Service Unavailable: {0}")]
    Unavailable(String),
    #[error("Unauthorized: {0}")]
    Unauthorized(String),
    #[error("Bad Request: {0}")]
    BadRequest(String),
    #[error("Conflict: {0}")]
    Conflict(&'static str),
    #[error("Too Many Requests: {0}")]
    TooManyRequests(&'static str),
}

#[derive(Debug, Serialize)]
pub struct ApiErrorDetail {
    detail: String,
}

impl From<WebError> for ApiErrorDetail {
    /// Internal failures are reduced to a fixed message: the full error chain
    /// (SQL, file paths, upstream responses) is logged in `into_response` and
    /// must not be echoed back to anonymous callers.
    fn from(value: WebError) -> Self {
        let detail = match value {
            WebError::CustomApiError(..) => "Internal Server Error".to_string(),
            WebError::ServiceUnavailable(..) => "Service Unavailable".to_string(),
            other => other.to_string(),
        };
        Self { detail }
    }
}

impl From<AppError> for WebError {
    fn from(err: AppError) -> Self {
        match err {
            err @ AppError::Application(..) => Self::CustomApiError(err),
            err @ AppError::ExternalService(..) => Self::ServiceUnavailable(err.into()),
            AppError::Unavailable(message) => Self::Unavailable(message),
            AppError::RateLimited(message) => Self::TooManyRequests(message),
            AppError::InvalidInput(message) => Self::BadRequest(message),
            AppError::JobAlreadyRunning(_) => {
                Self::Conflict("An extraction job is already running")
            }
        }
    }
}

impl IntoResponse for WebError {
    fn into_response(self) -> axum::response::Response {
        let status = match self {
            Self::CustomApiError(..) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::ServiceUnavailable(..) | Self::Unavailable(..) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Unauthorized(..) => StatusCode::UNAUTHORIZED,
            Self::BadRequest(..) => StatusCode::BAD_REQUEST,
            Self::Conflict(..) => StatusCode::CONFLICT,
            Self::TooManyRequests(..) => StatusCode::TOO_MANY_REQUESTS,
        };
        if status.is_server_error() {
            tracing::error!(status = status.as_u16(), error.msg = %self, error.details = ?self, "controller_error");
        } else {
            // WARN also creates Sentry events. Keep rejected requests in the application logs.
            tracing::info!(status = status.as_u16(), error.msg = %self, "controller_error");
        }
        (status, Json(ApiErrorDetail::from(self))).into_response()
    }
}

pub type WebResult<T> = std::result::Result<T, WebError>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::state::SearchGate;
    use std::sync::mpsc;
    use tracing::{Event, Level};
    use tracing_subscriber::{Layer, Registry, layer::Context, prelude::*};

    struct LogLevels(mpsc::Sender<Level>);

    impl Layer<Registry> for LogLevels {
        fn on_event(&self, event: &Event<'_>, _: Context<'_, Registry>) {
            self.0.send(*event.metadata().level()).unwrap();
        }
    }

    #[test]
    fn only_server_errors_are_logged_as_errors() {
        let gate = SearchGate::new(1);
        let _permit = gate.try_acquire().unwrap();
        let (tx, rx) = mpsc::channel();
        let subscriber = tracing_subscriber::registry().with(LogLevels(tx));
        let _guard = tracing::subscriber::set_default(subscriber);
        for (error, status, level) in [
            (
                WebError::BadRequest("invalid".into()),
                StatusCode::BAD_REQUEST,
                Level::INFO,
            ),
            (
                WebError::Unauthorized("missing".into()),
                StatusCode::UNAUTHORIZED,
                Level::INFO,
            ),
            (WebError::NotFound, StatusCode::NOT_FOUND, Level::INFO),
            (
                AppError::JobAlreadyRunning("extractor".into()).into(),
                StatusCode::CONFLICT,
                Level::INFO,
            ),
            (
                gate.try_acquire().unwrap_err().into(),
                StatusCode::TOO_MANY_REQUESTS,
                Level::INFO,
            ),
            (
                AppError::Application(anyhow::anyhow!("internal")).into(),
                StatusCode::INTERNAL_SERVER_ERROR,
                Level::ERROR,
            ),
            (
                AppError::ExternalService(anyhow::anyhow!("upstream")).into(),
                StatusCode::SERVICE_UNAVAILABLE,
                Level::ERROR,
            ),
            (
                AppError::Unavailable("index not ready".into()).into(),
                StatusCode::SERVICE_UNAVAILABLE,
                Level::ERROR,
            ),
        ] {
            assert_eq!(error.into_response().status(), status);
            assert_eq!(rx.try_recv().unwrap(), level, "{status}");
        }
    }
}

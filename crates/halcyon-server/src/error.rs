use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use halcyon_core::{PterodactylImportError, TemplateError};
use halcyon_runtime::RuntimeError;
use kronos_http::ApiError;
use thiserror::Error;

/// Domain errors of the API, rendered as RFC 9457 problem+json through [`ApiError`].
/// Internal errors are logged with their cause and answered without details.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    ServiceUnavailable(String),
    #[error("{0}")]
    NotImplemented(String),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("{0}")]
    Internal(String),
    /// An already rendered platform error (e.g. a rejected extractor).
    #[error("{0}")]
    Api(ApiError),
}

impl From<ApiError> for AppError {
    fn from(err: ApiError) -> Self {
        Self::Api(err)
    }
}

impl From<RuntimeError> for AppError {
    fn from(err: RuntimeError) -> Self {
        match err {
            RuntimeError::ClusterUnavailable(msg) => Self::ServiceUnavailable(msg),
            RuntimeError::NotImplemented(msg) => Self::NotImplemented(msg),
            RuntimeError::InvalidState(msg) => Self::BadRequest(msg),
            RuntimeError::Kube(e) => Self::Internal(format!("kubernetes API error: {e}")),
            RuntimeError::Io(e) => Self::Internal(format!("runtime I/O error: {e}")),
        }
    }
}

impl From<TemplateError> for AppError {
    fn from(err: TemplateError) -> Self {
        Self::BadRequest(err.to_string())
    }
}

impl From<PterodactylImportError> for AppError {
    fn from(err: PterodactylImportError) -> Self {
        Self::BadRequest(err.to_string())
    }
}

impl From<AppError> for ApiError {
    fn from(err: AppError) -> Self {
        match err {
            AppError::Unauthorized(d) => ApiError::unauthorized(d),
            AppError::Forbidden(d) => ApiError::forbidden(d),
            AppError::NotFound(d) => ApiError::not_found(d),
            AppError::BadRequest(d) => ApiError::bad_request(d),
            AppError::ServiceUnavailable(d) => ApiError::unavailable(d),
            AppError::NotImplemented(d) => ApiError::not_implemented(d),
            AppError::Database(sqlx::Error::RowNotFound) => {
                ApiError::new(StatusCode::NOT_FOUND, "not_found")
            }
            AppError::Database(e) => ApiError::internal(e),
            AppError::Internal(d) => ApiError::internal(anyhow_msg(d)),
            AppError::Api(api) => api,
        }
    }
}

fn anyhow_msg(msg: String) -> std::io::Error {
    std::io::Error::other(msg)
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        ApiError::from(self).into_response()
    }
}

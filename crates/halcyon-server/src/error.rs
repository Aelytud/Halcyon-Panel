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
    Conflict(String),
    #[error("{1}")]
    ConflictField(&'static str, String),
    #[error("{0}")]
    BadRequest(String),
    #[error("{1}")]
    BadRequestField(&'static str, String),
    #[error("{0}")]
    PayloadTooLarge(String),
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

pub fn is_pg_error_code(err: &sqlx::Error, code: &str) -> bool {
    matches!(
        err,
        sqlx::Error::Database(db) if db.code().as_deref() == Some(code)
    )
}

impl From<ApiError> for AppError {
    fn from(err: ApiError) -> Self {
        Self::Api(err)
    }
}

impl From<RuntimeError> for AppError {
    fn from(err: RuntimeError) -> Self {
        if let Some((code, msg)) = err.kube_api_status() {
            return match code {
                404 => Self::NotFound(msg.to_string()),
                400 | 422 => Self::BadRequest(msg.to_string()),
                403 => Self::Forbidden(msg.to_string()),
                409 => Self::Conflict(msg.to_string()),
                503 | 504 => Self::ServiceUnavailable(msg.to_string()),
                _ => Self::Internal(format!("kubernetes API error ({code}): {msg}")),
            };
        }

        match err {
            RuntimeError::ClusterUnavailable(msg) => Self::ServiceUnavailable(msg),
            RuntimeError::NotImplemented(msg) => Self::NotImplemented(msg),
            RuntimeError::WorkloadNotReady(msg) => Self::Conflict(msg),
            RuntimeError::NotFound(msg) => Self::NotFound(msg),
            RuntimeError::PayloadTooLarge(msg) => Self::PayloadTooLarge(msg),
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
            AppError::Conflict(d) => ApiError::conflict(d),
            AppError::ConflictField(field, d) => ApiError::conflict(d.clone()).field(field, d),
            AppError::BadRequest(d) => ApiError::bad_request(d),
            AppError::BadRequestField(field, d) => ApiError::bad_request(d.clone()).field(field, d),
            AppError::PayloadTooLarge(d) => {
                ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large").detail(d)
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn field_errors_render_problem_json_with_errors_array() {
        let resp =
            AppError::BadRequestField("name", "must not be empty".to_string()).into_response();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(resp.into_body(), 1 << 16)
            .await
            .expect("body");
        let v: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(v["errors"][0]["field"], "name");
        assert_eq!(v["errors"][0]["message"], "must not be empty");

        let resp2 = AppError::ConflictField("dnsName", "already taken".to_string()).into_response();
        assert_eq!(resp2.status(), StatusCode::CONFLICT);
        let body2 = axum::body::to_bytes(resp2.into_body(), 1 << 16)
            .await
            .expect("body");
        let v2: serde_json::Value = serde_json::from_slice(&body2).expect("json");
        assert_eq!(v2["errors"][0]["field"], "dnsName");
        assert_eq!(v2["errors"][0]["message"], "already taken");
    }
}

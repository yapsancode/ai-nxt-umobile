//! Error and result types and small helpers shared by every route module.

use crate::auth::ApiErr as ApiError;
use axum::Json;
use axum::http::StatusCode;

pub(super) fn bad(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}
pub(super) fn internal(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::INTERNAL_SERVER_ERROR, msg.into())
}

pub(super) type ApiResult<T> = Result<Json<T>, ApiError>;

//! Error handling for HTTP responses.
//!
//! Converts application errors to appropriate HTTP responses.
//! This is part of the adapters layer's responsibility.

use {
	crate::dto::ErrorResponse,
	application::AppError,
	axum::{
		Json,
		http::StatusCode,
		response::{IntoResponse, Response},
	},
};

/// Converts an `AppError` into an HTTP response.
///
/// Maps application errors to appropriate HTTP status codes:
/// - `NotFound` -> 404
/// - `InvalidInput` -> 400
/// - `EntryTooLarge` -> 413
/// - Internal -> 500
pub fn into_response(err: &AppError) -> Response {
	let (status, code, message) = match &err {
		AppError::NotFound { key } => (StatusCode::NOT_FOUND, "NOT_FOUND", format!("Key not found: {key}")),
		AppError::InvalidInput { message } => (StatusCode::BAD_REQUEST, "INVALID_INPUT", message.clone()),
		AppError::EntryTooLarge { size, max } =>
			(StatusCode::PAYLOAD_TOO_LARGE, "ENTRY_TOO_LARGE", format!("Entry size ({size} bytes) exceeds maximum ({max} bytes)")),
		AppError::Internal { message } => (StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", message.clone()),
	};

	let body = ErrorResponse { error: message, code: code.to_owned() };

	(status, Json(body)).into_response()
}

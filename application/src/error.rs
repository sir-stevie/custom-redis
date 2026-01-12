use std::fmt;

/// Application-level errors.
///
/// These errors wrap domain errors and add application-specific context.
/// The adapters layer will convert these to appropriate HTTP responses.
#[derive(Debug, Clone)]
pub enum AppError {
	/// The requested cache entry was not found.
	NotFound { key: String },

	/// The entry is too large to fit in the cache.
	EntryTooLarge { size: usize, max: usize },

	/// Invalid input provided.
	InvalidInput { message: String },

	/// An internal error occurred.
	Internal { message: String },
}

impl fmt::Display for AppError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::NotFound { key } => write!(f, "cache entry not found: {key}"),
			Self::EntryTooLarge { size, max } => {
				write!(f, "entry size ({size} bytes) exceeds maximum ({max} bytes)")
			},
			Self::InvalidInput { message } => write!(f, "invalid input: {message}"),
			Self::Internal { message } => write!(f, "internal error: {message}"),
		}
	}
}

impl std::error::Error for AppError {}

impl From<domain::CacheError> for AppError {
	fn from(err: domain::CacheError) -> Self {
		match err {
			domain::CacheError::EntryTooLarge { size, max } => Self::EntryTooLarge { size, max },
		}
	}
}

/// Convenience type alias for application results.
pub type AppResult<T> = Result<T, AppError>;

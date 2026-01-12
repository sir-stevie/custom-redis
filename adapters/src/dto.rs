//! Data Transfer Objects for HTTP API.
//!
//! These structs define the shape of request/response payloads.
//! They're serialized/deserialized by the web framework and
//! converted to/from application layer types.

use serde::{Deserialize, Serialize};

/// Request payload for inserting a cache entry.
#[derive(Debug, Clone, Deserialize)]
pub struct InsertRequest {
	/// The cache key
	pub key: String,

	/// Base64-encoded binary value
	pub value: String,

	/// Time-to-live in seconds (optional)
	#[serde(default)]
	pub ttl_seconds: Option<i64>,
}

/// Response after a successful insert.
#[derive(Debug, Clone, Serialize)]
pub struct InsertResponse {
	pub success: bool,
	pub key: String,
}

/// Response for a cache get operation.
#[derive(Debug, Clone, Serialize)]
pub struct GetResponse {
	pub key: String,

	/// Base64-encoded binary value
	pub value: String,

	/// Remaining TTL in seconds (null if no expiration)
	pub ttl_seconds: Option<i64>,

	/// Number of times this entry has been accessed
	pub access_count: u64,
}

/// Request payload for range query.
#[derive(Debug, Clone, Deserialize)]
pub struct RangeRequest {
	/// Start of the range (inclusive)
	pub start: String,

	/// End of the range (exclusive)
	pub end: String,

	/// Number of entries to skip
	#[serde(default)]
	pub offset: usize,

	/// Maximum number of entries to return (default: 100, max: 1000)
	#[serde(default = "default_limit")]
	pub limit: usize,
}

fn default_limit() -> usize {
	100
}

/// Response for a range query.
#[derive(Debug, Clone, Serialize)]
pub struct RangeResponse {
	pub entries: Vec<GetResponse>,
	pub total_returned: usize,
}

/// Cache statistics response.
#[derive(Debug, Clone, Serialize)]
pub struct StatsResponse {
	pub hits: u64,
	pub misses: u64,
	pub hit_ratio: f64,
	pub current_size_bytes: usize,
	pub entry_count: usize,
	pub average_access_time_nanos: f64,
}

/// Top-K entry in the response.
#[derive(Debug, Clone, Serialize)]
pub struct TopKEntry {
	pub key: String,
	pub access_count: u64,
}

/// Response for top-K query.
#[derive(Debug, Clone, Serialize)]
pub struct TopKResponse {
	pub entries: Vec<TopKEntry>,
}

/// Response for delete operation.
#[derive(Debug, Clone, Serialize)]
pub struct DeleteResponse {
	pub deleted: bool,
	pub key: String,
}

/// Response for clear operation.
#[derive(Debug, Clone, Serialize)]
pub struct ClearResponse {
	pub success: bool,
}

/// Response for cleanup operation.
#[derive(Debug, Clone, Serialize)]
pub struct CleanupResponse {
	pub removed_count: usize,
}

/// Generic error response.
#[derive(Debug, Clone, Serialize)]
pub struct ErrorResponse {
	pub error: String,
	pub code: String,
}

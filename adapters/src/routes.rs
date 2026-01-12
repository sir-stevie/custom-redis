//! HTTP route handlers for the cache API.
//!
//! These handlers receive HTTP requests, extract data, call use cases,
//! and format responses. They're part of the adapters layer.

use {
	crate::{
		dto::{
			CleanupResponse, ClearResponse, DeleteResponse, GetResponse, InsertRequest, InsertResponse, RangeRequest, RangeResponse, StatsResponse, TopKEntry,
			TopKResponse,
		},
		error::into_response,
		state::AppState,
	},
	application::{CachePort, InsertInput, RangeInput},
	axum::{
		Json, Router,
		extract::{Path, Query, State},
		http::StatusCode,
		response::IntoResponse,
		routing::{delete, get, post},
	},
	base64::prelude::*,
};

/// Creates the router for cache endpoints.
///
/// # Endpoints
/// - POST /cache - Insert a cache entry
/// - GET /cache/:key - Get a cache entry
/// - DELETE /cache/:key - Delete a cache entry
/// - GET /cache/range - Range query
/// - GET /cache/stats - Get statistics
/// - GET /cache/top/:k - Get top K accessed keys
/// - POST /cache/clear - Clear all entries
/// - POST /cache/cleanup - Trigger expired entry cleanup
pub fn cache_routes<C: CachePort + Clone + 'static>() -> Router<AppState<C>> {
	Router::new()
		.route("/cache", post(insert_handler::<C>))
		.route("/cache/{key}", get(get_handler::<C>))
		.route("/cache/{key}", delete(delete_handler::<C>))
		.route("/cache/range", get(range_handler::<C>))
		.route("/cache/stats", get(stats_handler::<C>))
		.route("/cache/top/{k}", get(top_k_handler::<C>))
		.route("/cache/clear", post(clear_handler::<C>))
		.route("/cache/cleanup", post(cleanup_handler::<C>))
}

/// Handler for inserting a cache entry.
///
/// POST /cache
/// Body: { "key": "...", "value": "base64...", "`ttl_seconds"`: 3600 }
async fn insert_handler<C: CachePort + Clone + 'static>(State(state): State<AppState<C>>, Json(req): Json<InsertRequest>) -> impl IntoResponse {
	// Decode base64 value
	let Ok(value) = BASE64_STANDARD.decode(&req.value) else {
		return (StatusCode::BAD_REQUEST, Json(InsertResponse { success: false, key: req.key.clone() })).into_response();
	};

	let input = InsertInput { key: req.key.clone(), value, ttl_seconds: req.ttl_seconds };

	match state.cache_use_cases.insert(input) {
		Ok(()) => (StatusCode::CREATED, Json(InsertResponse { success: true, key: req.key })).into_response(),
		Err(e) => into_response(&e),
	}
}

/// Handler for getting a cache entry.
///
/// GET /cache/:key
async fn get_handler<C: CachePort + Clone + 'static>(State(state): State<AppState<C>>, Path(key): Path<String>) -> impl IntoResponse {
	match state.cache_use_cases.get(&key) {
		Ok(output) => {
			let response =
				GetResponse { key: output.key, value: BASE64_STANDARD.encode(&output.value), ttl_seconds: output.ttl_seconds, access_count: output.access_count };
			(StatusCode::OK, Json(response)).into_response()
		},
		Err(e) => into_response(&e),
	}
}

/// Handler for deleting a cache entry.
///
/// DELETE /cache/:key
async fn delete_handler<C: CachePort + Clone + 'static>(State(state): State<AppState<C>>, Path(key): Path<String>) -> impl IntoResponse {
	let deleted = state.cache_use_cases.delete(&key);
	let status = if deleted { StatusCode::OK } else { StatusCode::NOT_FOUND };
	(status, Json(DeleteResponse { deleted, key }))
}

/// Handler for range queries.
///
/// GET /cache/range?start=a&end=z&offset=0&limit=100
async fn range_handler<C: CachePort + Clone + 'static>(State(state): State<AppState<C>>, Query(req): Query<RangeRequest>) -> impl IntoResponse {
	let input = RangeInput { start: req.start, end: req.end, offset: req.offset, limit: req.limit };

	let output = state.cache_use_cases.range(&input);

	let entries: Vec<GetResponse> = output
		.entries
		.into_iter()
		.map(|e| GetResponse { key: e.key, value: BASE64_STANDARD.encode(&e.value), ttl_seconds: e.ttl_seconds, access_count: e.access_count })
		.collect();

	let response = RangeResponse { entries, total_returned: output.total_returned };

	(StatusCode::OK, Json(response))
}

/// Handler for getting cache statistics.
///
/// GET /cache/stats
async fn stats_handler<C: CachePort + Clone + 'static>(State(state): State<AppState<C>>) -> impl IntoResponse {
	let stats = state.cache_use_cases.stats();

	let response = StatsResponse {
		hits: stats.hits,
		misses: stats.misses,
		hit_ratio: stats.hit_ratio(),
		current_size_bytes: stats.current_size,
		entry_count: stats.entry_count,
		average_access_time_nanos: stats.average_access_time_nanos,
	};

	(StatusCode::OK, Json(response))
}

/// Handler for getting top K accessed keys.
///
/// GET /cache/top/:k
async fn top_k_handler<C: CachePort + Clone + 'static>(State(state): State<AppState<C>>, Path(k): Path<usize>) -> impl IntoResponse {
	let top = state.cache_use_cases.top_k(k);

	let entries: Vec<TopKEntry> = top.into_iter().map(|(key, access_count)| TopKEntry { key, access_count }).collect();

	(StatusCode::OK, Json(TopKResponse { entries }))
}

/// Handler for clearing all cache entries.
///
/// POST /cache/clear
async fn clear_handler<C: CachePort + Clone + 'static>(State(state): State<AppState<C>>) -> impl IntoResponse {
	state.cache_use_cases.clear();
	(StatusCode::OK, Json(ClearResponse { success: true }))
}

/// Handler for triggering expired entry cleanup.
///
/// POST /cache/cleanup
async fn cleanup_handler<C: CachePort + Clone + 'static>(State(state): State<AppState<C>>) -> impl IntoResponse {
	let removed_count = state.cache_use_cases.clean_expired();
	(StatusCode::OK, Json(CleanupResponse { removed_count }))
}

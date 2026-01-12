//! Application setup and initialization.
//!
//! This module contains the dependency injection and server setup.
//! Following Clean Architecture, this is where concrete implementations
//! are wired together.

use std::sync::Arc;

use adapters::{AppState, ShardedCacheAdapter, cache_routes};
use application::CacheUseCases;
use axum::Router;
use domain::ShardedCache;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::config::AppConfig;

/// Initializes the tracing subscriber for logging.
pub fn init_tracing(log_level: &str) {
	let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(log_level));

	tracing_subscriber::registry()
		.with(filter)
		.with(tracing_subscriber::fmt::layer())
		.init();
}

/// Creates the application state with all dependencies wired up.
///
/// This is the dependency injection point where we:
/// 1. Create the concrete cache implementation (`ShardedCache`)
/// 2. Wrap it in the adapter (`ShardedCacheAdapter`)
/// 3. Create the use cases with the adapter
/// 4. Build the app state
///
/// Uses `ShardedCache` (64 shards) to prevent writer starvation
/// under high-concurrency workloads.
pub fn init_app_state(config: &AppConfig) -> AppState<ShardedCacheAdapter> {
	// Create domain layer sharded cache
	let cache = ShardedCache::with_max_size(config.cache_max_size);

	// Wrap in adapter (bridges domain to application port)
	let adapter = ShardedCacheAdapter::new(cache);

	// Create use cases with the adapter
	let use_cases = CacheUseCases::new(Arc::new(adapter));

	// Build app state
	AppState::new(Arc::new(use_cases))
}

/// Creates the Axum router with all routes.
pub fn create_router(state: AppState<ShardedCacheAdapter>) -> Router {
	Router::new()
		.merge(cache_routes::<ShardedCacheAdapter>())
		.with_state(state)
}

/// Runs the HTTP server.
///
/// # Errors
/// Returns an error if the server fails to bind or serve.
pub async fn run_server(config: &AppConfig) -> Result<(), Box<dyn std::error::Error>> {
	let state = init_app_state(config);
	let app = create_router(state);

	let listener = TcpListener::bind(config.bind_addr).await?;
	tracing::info!("Server listening on {}", config.bind_addr);

	axum::serve(listener, app).await?;

	Ok(())
}

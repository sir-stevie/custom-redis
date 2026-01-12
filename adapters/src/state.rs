//! Application state for the web server.
//!
//! Contains shared dependencies that handlers need access to.

use std::sync::Arc;

use application::{CachePort, CacheUseCases};

/// Shared application state.
///
/// This is passed to all Axum handlers via the State extractor.
/// It contains the cache use cases, which are generic over the
/// cache implementation (dependency inversion in action).
#[derive(Clone)]
pub struct AppState<C: CachePort + Clone + 'static> {
	pub cache_use_cases: Arc<CacheUseCases<C>>,
}

impl<C: CachePort + Clone + 'static> AppState<C> {
	pub fn new(cache_use_cases: Arc<CacheUseCases<C>>) -> Self {
		Self { cache_use_cases }
	}
}

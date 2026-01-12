//! Adapters that implement `CachePort` using domain cache implementations.
//!
//! This bridges the application layer's port abstraction with
//! the concrete domain implementations.

use std::sync::Arc;

use application::{AppError, AppResult, CachePort};
use domain::{CacheEntry, CacheStats, MyCache, ShardedCache};

/// Adapter wrapping `MyCache` to implement `CachePort`.
///
/// Uses a single `RwLock` for all operations. Simple but may cause
/// writer starvation under heavy read traffic.
///
/// Uses `Arc` internally to allow cloning while sharing the same cache.
#[derive(Clone)]
pub struct MyCacheAdapter {
	inner: Arc<MyCache>,
}

impl MyCacheAdapter {
	pub fn new(cache: MyCache) -> Self {
		Self { inner: Arc::new(cache) }
	}
}

impl CachePort for MyCacheAdapter {
	fn insert(&self, key: String, entry: CacheEntry) -> AppResult<()> {
		self.inner.insert(key, entry).map_err(AppError::from)
	}

	fn get(&self, key: &str) -> Option<CacheEntry> {
		self.inner.get(key)
	}

	fn delete(&self, key: &str) -> bool {
		self.inner.delete(key)
	}

	fn range(&self, start: &str, end: &str, offset: usize, limit: usize) -> Vec<(String, CacheEntry)> {
		self.inner.range(start, end, offset, limit)
	}

	fn stats(&self) -> CacheStats {
		self.inner.stats()
	}

	fn top_k(&self, k: usize) -> Vec<(String, u64)> {
		self.inner.top_k(k)
	}

	fn clear(&self) {
		self.inner.clear();
	}

	fn len(&self) -> usize {
		self.inner.len()
	}

	fn is_empty(&self) -> bool {
		self.inner.is_empty()
	}

	fn clean_expired(&self) -> usize {
		self.inner.clean_expired()
	}
}

/// Adapter wrapping `ShardedCache` to implement `CachePort`.
///
/// Uses sharding (64 independent partitions) to reduce lock contention.
/// Writers only block their specific shard, preventing writer starvation.
///
/// **Recommended for production use with high-concurrency workloads.**
///
/// Uses `Arc` internally to allow cloning while sharing the same cache.
#[derive(Clone)]
pub struct ShardedCacheAdapter {
	inner: Arc<ShardedCache>,
}

impl ShardedCacheAdapter {
	pub fn new(cache: ShardedCache) -> Self {
		Self { inner: Arc::new(cache) }
	}
}

impl CachePort for ShardedCacheAdapter {
	fn insert(&self, key: String, entry: CacheEntry) -> AppResult<()> {
		self.inner.insert(key, entry).map_err(AppError::from)
	}

	fn get(&self, key: &str) -> Option<CacheEntry> {
		self.inner.get(key)
	}

	fn delete(&self, key: &str) -> bool {
		self.inner.delete(key)
	}

	fn range(&self, start: &str, end: &str, offset: usize, limit: usize) -> Vec<(String, CacheEntry)> {
		self.inner.range(start, end, offset, limit)
	}

	fn stats(&self) -> CacheStats {
		self.inner.stats()
	}

	fn top_k(&self, k: usize) -> Vec<(String, u64)> {
		self.inner.top_k(k)
	}

	fn clear(&self) {
		self.inner.clear();
	}

	fn len(&self) -> usize {
		self.inner.len()
	}

	fn is_empty(&self) -> bool {
		self.inner.is_empty()
	}

	fn clean_expired(&self) -> usize {
		self.inner.clean_expired()
	}
}

use domain::{CacheEntry, CacheStats};

use crate::AppResult;

/// Port for cache operations (dependency inversion).
///
/// This trait defines the interface that the application layer expects
/// from any cache implementation. The adapters layer will provide concrete
/// implementations.
///
/// Following Clean Architecture, this trait lives in the application layer
/// so that:
/// 1. The application layer doesn't depend on concrete implementations
/// 2. Different cache backends can be swapped without changing use cases
/// 3. Testing is simplified with mock implementations
pub trait CachePort: Send + Sync {
	/// Inserts or updates a cache entry.
	///
	/// # Errors
	///
	/// Returns an error if the cache operation fails.
	fn insert(&self, key: String, entry: CacheEntry) -> AppResult<()>;

	/// Retrieves a cache entry by key.
	fn get(&self, key: &str) -> Option<CacheEntry>;

	/// Deletes a cache entry.
	fn delete(&self, key: &str) -> bool;

	/// Performs a range query on keys.
	fn range(&self, start: &str, end: &str, offset: usize, limit: usize) -> Vec<(String, CacheEntry)>;

	/// Returns cache statistics.
	fn stats(&self) -> CacheStats;

	/// Returns the top K most accessed keys.
	fn top_k(&self, k: usize) -> Vec<(String, u64)>;

	/// Clears all entries from the cache.
	fn clear(&self);

	/// Returns the current number of entries.
	fn len(&self) -> usize;

	/// Returns true if the cache is empty.
	fn is_empty(&self) -> bool;

	/// Triggers cleanup of expired entries.
	fn clean_expired(&self) -> usize;
}

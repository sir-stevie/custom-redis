//! Sharded cache implementation for high-concurrency workloads.
//!
//! # Why Sharding?
//!
//! A single `RwLock` can cause writer starvation under heavy read traffic.
//! Sharding splits the cache into N independent partitions, each with its
//! own lock. This provides:
//!
//! - **Reduced contention**: Writers only block one shard, not the entire cache
//! - **Concurrent writes**: Different keys can be written simultaneously
//! - **Better scalability**: Performance scales with number of CPU cores
//!
//! # Trade-offs
//!
//! - Range queries must scan all shards and merge results
//! - LRU eviction is per-shard, not globally optimal
//! - Slightly more memory overhead for per-shard structures

use std::{
	collections::{BTreeMap, BinaryHeap, VecDeque},
	hash::{DefaultHasher, Hash, Hasher},
	sync::atomic::{AtomicU64, AtomicUsize, Ordering},
	time::Instant,
};

use chrono::{DateTime, Utc};
use parking_lot::RwLock;

use crate::{CacheConfig, CacheEntry, CacheError, CacheStats};

/// Number of shards. Should be a power of 2 for efficient modulo via bitwise AND.
/// 64 shards provides good parallelism while keeping overhead reasonable.
const NUM_SHARDS: usize = 64;

/// Wrapper for expiration heap entries to create a min-heap.
#[derive(Debug, Clone, Eq, PartialEq)]
struct ExpirationEntry {
	expiration: DateTime<Utc>,
	key: String,
}

impl Ord for ExpirationEntry {
	fn cmp(&self, other: &Self) -> std::cmp::Ordering {
		// Reverse ordering for min-heap behavior
		other.expiration.cmp(&self.expiration)
	}
}

impl PartialOrd for ExpirationEntry {
	fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
		Some(self.cmp(other))
	}
}

/// A single shard of the cache.
///
/// Each shard is independently locked, allowing concurrent access
/// to different parts of the cache.
#[derive(Debug)]
struct CacheShard {
	store: RwLock<BTreeMap<String, CacheEntry>>,
	lru_order: RwLock<VecDeque<String>>,
	exp_heap: RwLock<BinaryHeap<ExpirationEntry>>,
}

impl Default for CacheShard {
	fn default() -> Self {
		Self::new()
	}
}

impl CacheShard {
	fn new() -> Self {
		Self {
			store: RwLock::new(BTreeMap::new()),
			lru_order: RwLock::new(VecDeque::new()),
			exp_heap: RwLock::new(BinaryHeap::new()),
		}
	}

	/// Inserts an entry into this shard.
	/// Returns the size change (positive for new/larger, negative for smaller updates).
	fn insert(&self, key: String, mut entry: CacheEntry) -> i64 {
		entry.last_access = Utc::now();

		let mut store = self.store.write();
		let mut lru = self.lru_order.write();

		// Calculate size change
		let old_size = store.get(&key).map_or(0, |e| e.size as i64);
		let new_size = entry.size as i64;
		let size_delta = new_size - old_size;

		// Remove old LRU entry if updating
		if store.contains_key(&key) && let Some(pos) = lru.iter().position(|k| k == &key) {
			lru.remove(pos);
		}

		// Schedule expiration if TTL is set
		if let Some(exp) = entry.expiration {
			let mut heap = self.exp_heap.write();
			heap.push(ExpirationEntry { expiration: exp, key: key.clone() });
		}

		// Add to LRU (most recently used at back)
		lru.push_back(key.clone());

		// Store the entry
		store.insert(key, entry);

		size_delta
	}

	/// Gets an entry from this shard.
	fn get(&self, key: &str) -> Option<CacheEntry> {
		// First, try read lock to check if entry exists and is valid
		{
			let store = self.store.read();
			let entry = store.get(key)?;
			if entry.is_expired() {
				return None;
			}
		}

		// Entry exists and is valid - update LRU and access metadata
		let mut store = self.store.write();
		let mut lru = self.lru_order.write();

		let entry = store.get_mut(key)?;
		if entry.is_expired() {
			return None;
		}

		// Update access metadata
		entry.last_access = Utc::now();
		entry.access_count += 1;

		// Update LRU order
		if let Some(pos) = lru.iter().position(|k| k == key) {
			lru.remove(pos);
			lru.push_back(key.to_owned());
		}

		Some(entry.clone())
	}

	/// Deletes an entry from this shard.
	/// Returns the size of the removed entry, or 0 if not found.
	fn delete(&self, key: &str) -> usize {
		let mut store = self.store.write();

		if let Some(entry) = store.remove(key) {
			let size = entry.size;

			// Remove from LRU order
			let mut lru = self.lru_order.write();
			if let Some(pos) = lru.iter().position(|k| k == key) {
				lru.remove(pos);
			}

			size
		} else {
			0
		}
	}

	/// Evicts the least recently used entry from this shard.
	/// Returns the size of the evicted entry, or 0 if shard is empty.
	fn evict_lru(&self) -> usize {
		let key_to_evict = {
			let lru = self.lru_order.read();
			lru.front().cloned()
		};

		if let Some(key) = key_to_evict {
			self.delete(&key)
		} else {
			0
		}
	}

	/// Cleans expired entries in this shard.
	/// Returns the total size of removed entries.
	fn clean_expired(&self) -> usize {
		let now = Utc::now();
		let mut total_removed_size = 0;

		loop {
			let should_remove = {
				let heap = self.exp_heap.read();
				heap.peek().is_some_and(|entry| entry.expiration <= now)
			};

			if !should_remove {
				break;
			}

			let expired_key = {
				let mut heap = self.exp_heap.write();
				heap.pop().map(|e| e.key)
			};

			if let Some(key) = expired_key {
				// Verify it's actually expired (entry might have been updated)
				let should_delete = {
					let store = self.store.read();
					store.get(&key).is_some_and(|e| e.is_expired())
				};

				if should_delete {
					total_removed_size += self.delete(&key);
				}
			}
		}

		total_removed_size
	}

	/// Returns entries in range for this shard.
	fn range(&self, start: &str, end: &str) -> Vec<(String, CacheEntry)> {
		let store = self.store.read();
		let now = Utc::now();

		store
			.range(start.to_owned()..end.to_owned())
			.filter(|(_, entry)| entry.expiration.is_none_or(|exp| now <= exp))
			.map(|(k, v)| (k.clone(), v.clone()))
			.collect()
	}

	/// Returns the number of entries in this shard.
	fn len(&self) -> usize {
		self.store.read().len()
	}

	/// Collects all entries with their access counts for top-K computation.
	fn collect_access_counts(&self) -> Vec<(String, u64)> {
		let store = self.store.read();
		store.iter().map(|(k, e)| (k.clone(), e.access_count)).collect()
	}

	/// Clears all entries from this shard. Returns the total size cleared.
	fn clear(&self) -> usize {
		let mut store = self.store.write();
		let mut lru = self.lru_order.write();
		let mut heap = self.exp_heap.write();

		let total_size: usize = store.values().map(|e| e.size).sum();

		store.clear();
		lru.clear();
		heap.clear();

		total_size
	}
}

/// High-performance sharded cache.
///
/// Distributes entries across multiple shards based on key hash,
/// reducing lock contention and enabling concurrent writes.
///
/// # Complexity Analysis
///
/// - Insert: O(log N/S) where S = number of shards
/// - Get: O(log N/S) with minimal contention
/// - Delete: O(log N/S)
/// - Range Query: O(S * log N/S + K) - must check all shards
/// - Eviction: O(1) per shard
#[derive(Debug)]
pub struct ShardedCache {
	config: CacheConfig,
	shards: Vec<CacheShard>,
	current_size: AtomicUsize,
	hits: AtomicU64,
	misses: AtomicU64,
	total_access_time_nanos: AtomicU64,
	access_count: AtomicU64,
}

impl Default for ShardedCache {
	fn default() -> Self {
		Self::new(CacheConfig::builder().build())
	}
}

impl ShardedCache {
	/// Creates a new sharded cache with the given configuration.
	#[must_use]
	pub fn new(config: CacheConfig) -> Self {
		let shards = (0..NUM_SHARDS).map(|_| CacheShard::new()).collect();

		Self {
			config,
			shards,
			current_size: AtomicUsize::new(0),
			hits: AtomicU64::new(0),
			misses: AtomicU64::new(0),
			total_access_time_nanos: AtomicU64::new(0),
			access_count: AtomicU64::new(0),
		}
	}

	/// Creates a new sharded cache with the specified max size.
	#[must_use]
	pub fn with_max_size(max_size: usize) -> Self {
		Self::new(CacheConfig::builder().max_size(max_size).build())
	}

	/// Returns the shard index for a given key.
	#[inline]
	fn shard_index(&self, key: &str) -> usize {
		let mut hasher = DefaultHasher::new();
		key.hash(&mut hasher);
		(hasher.finish() as usize) & (NUM_SHARDS - 1)
	}

	/// Returns a reference to the shard for a given key.
	#[inline]
	fn shard(&self, key: &str) -> &CacheShard {
		&self.shards[self.shard_index(key)]
	}

	/// Returns the maximum size in bytes.
	#[must_use]
	pub fn max_size(&self) -> usize {
		self.config.max_size
	}

	/// Inserts or updates a cache entry.
	///
	/// # Errors
	/// Returns `Err` if the entry is too large for the cache.
	pub fn insert(&self, key: String, mut entry: CacheEntry) -> Result<(), CacheError> {
		let entry_size = entry.compute_size(key.len());

		// Check if single entry exceeds max size
		if entry_size > self.config.max_size {
			return Err(CacheError::EntryTooLarge { size: entry_size, max: self.config.max_size });
		}

		entry.size = entry_size;

		// Clean expired entries first (lazy cleanup across all shards)
		self.clean_expired();

		// Evict until we have space
		while self.current_size.load(Ordering::Acquire) + entry_size > self.config.max_size {
			if !self.evict_one() {
				break;
			}
		}

		// Insert into appropriate shard
		let shard = self.shard(&key);
		let size_delta = shard.insert(key, entry);

		// Update global size
		if size_delta > 0 {
			self.current_size.fetch_add(size_delta as usize, Ordering::AcqRel);
		} else {
			self.current_size.fetch_sub((-size_delta) as usize, Ordering::AcqRel);
		}

		Ok(())
	}

	/// Retrieves a cache entry by key.
	#[must_use]
	pub fn get(&self, key: &str) -> Option<CacheEntry> {
		let start = Instant::now();

		let shard = self.shard(key);
		let result = shard.get(key);

		// Update statistics
		let elapsed = start.elapsed().as_nanos() as u64;
		self.total_access_time_nanos.fetch_add(elapsed, Ordering::Relaxed);
		self.access_count.fetch_add(1, Ordering::Relaxed);

		if result.is_some() {
			self.hits.fetch_add(1, Ordering::Relaxed);
		} else {
			self.misses.fetch_add(1, Ordering::Relaxed);
		}

		result
	}

	/// Deletes an entry from the cache.
	pub fn delete(&self, key: &str) -> bool {
		let shard = self.shard(key);
		let removed_size = shard.delete(key);

		if removed_size > 0 {
			self.current_size.fetch_sub(removed_size, Ordering::AcqRel);
			true
		} else {
			false
		}
	}

	/// Performs a range query on keys.
	///
	/// Since keys are distributed across shards by hash (not lexicographically),
	/// we must query all shards and merge results.
	#[must_use]
	pub fn range(&self, start: &str, end: &str, offset: usize, limit: usize) -> Vec<(String, CacheEntry)> {
		// Collect from all shards
		let mut all_results: Vec<(String, CacheEntry)> =
			self.shards.iter().flat_map(|shard| shard.range(start, end)).collect();

		// Sort by key for consistent ordering
		all_results.sort_by(|a, b| a.0.cmp(&b.0));

		// Apply pagination
		all_results.into_iter().skip(offset).take(limit).collect()
	}

	/// Cleans up expired entries across all shards.
	pub fn clean_expired(&self) -> usize {
		let total_removed: usize = self.shards.iter().map(|shard| shard.clean_expired()).sum();

		if total_removed > 0 {
			self.current_size.fetch_sub(total_removed, Ordering::AcqRel);
		}

		total_removed
	}

	/// Evicts one entry from the cache.
	///
	/// Uses round-robin across shards to distribute eviction pressure.
	fn evict_one(&self) -> bool {
		// Find shard with entries to evict (simple round-robin based on current size)
		for shard in &self.shards {
			let removed_size = shard.evict_lru();
			if removed_size > 0 {
				self.current_size.fetch_sub(removed_size, Ordering::AcqRel);
				return true;
			}
		}
		false
	}

	/// Returns the current cache statistics.
	#[must_use]
	pub fn stats(&self) -> CacheStats {
		let entry_count: usize = self.shards.iter().map(|s| s.len()).sum();
		let hits = self.hits.load(Ordering::Relaxed);
		let misses = self.misses.load(Ordering::Relaxed);
		let access_count = self.access_count.load(Ordering::Relaxed);
		let total_time = self.total_access_time_nanos.load(Ordering::Relaxed);

		CacheStats {
			hits,
			misses,
			current_size: self.current_size.load(Ordering::Relaxed),
			entry_count,
			average_access_time_nanos: if access_count == 0 { 0.0 } else { total_time as f64 / access_count as f64 },
		}
	}

	/// Returns the top K most frequently accessed keys.
	#[must_use]
	pub fn top_k(&self, k: usize) -> Vec<(String, u64)> {
		// Collect access counts from all shards
		let mut all_entries: Vec<(String, u64)> =
			self.shards.iter().flat_map(|shard| shard.collect_access_counts()).collect();

		// Sort by access count descending
		all_entries.sort_by(|a, b| b.1.cmp(&a.1));

		all_entries.into_iter().take(k).collect()
	}

	/// Clears all entries from the cache.
	pub fn clear(&self) {
		for shard in &self.shards {
			shard.clear();
		}
		self.current_size.store(0, Ordering::Release);
	}

	/// Returns the current size in bytes.
	#[must_use]
	pub fn current_size(&self) -> usize {
		self.current_size.load(Ordering::Relaxed)
	}

	/// Returns the number of entries in the cache.
	#[must_use]
	pub fn len(&self) -> usize {
		self.shards.iter().map(|s| s.len()).sum()
	}

	/// Returns `true` if the cache is empty.
	#[must_use]
	pub fn is_empty(&self) -> bool {
		self.shards.iter().all(|s| s.len() == 0)
	}

	/// Returns the hit ratio (hits / total accesses).
	#[must_use]
	pub fn hit_ratio(&self) -> f64 {
		self.stats().hit_ratio()
	}
}

#[cfg(test)]
mod tests {
	use chrono::Duration;

	use super::*;

	fn create_entry(value: &[u8], ttl_seconds: Option<i64>) -> CacheEntry {
		let expiration = ttl_seconds.map(|s| Utc::now() + Duration::seconds(s));
		CacheEntry::builder().value(value.to_vec()).maybe_expiration(expiration).build()
	}

	#[test]
	fn test_insert_and_get() {
		let cache = ShardedCache::with_max_size(1024);

		cache.insert("key1".to_owned(), create_entry(b"value1", None)).unwrap();

		let entry = cache.get("key1").unwrap();
		assert_eq!(entry.value, b"value1");
	}

	#[test]
	fn test_miss() {
		let cache = ShardedCache::with_max_size(1024);

		assert!(cache.get("nonexistent").is_none());
		assert_eq!(cache.stats().misses, 1);
	}

	#[test]
	fn test_delete() {
		let cache = ShardedCache::with_max_size(1024);

		cache.insert("key1".to_owned(), create_entry(b"value1", None)).unwrap();
		assert!(cache.delete("key1"));
		assert!(cache.get("key1").is_none());
	}

	#[test]
	fn test_eviction() {
		// Each entry: key(4) + value(100) + overhead(128) = 232 bytes
		let cache = ShardedCache::with_max_size(500);

		cache.insert("key1".to_owned(), create_entry(&[0u8; 100], None)).unwrap();
		cache.insert("key2".to_owned(), create_entry(&[0u8; 100], None)).unwrap();

		// This should trigger eviction
		cache.insert("key3".to_owned(), create_entry(&[0u8; 100], None)).unwrap();

		// One of the earlier keys should be evicted
		let count = [cache.get("key1").is_some(), cache.get("key2").is_some(), cache.get("key3").is_some()]
			.iter()
			.filter(|&&x| x)
			.count();

		assert!(count <= 2, "should have evicted at least one entry");
	}

	#[test]
	fn test_expiration() {
		let cache = ShardedCache::with_max_size(1024);

		// Insert entry with negative TTL (already expired)
		cache.insert("expired".to_owned(), create_entry(b"value", Some(-1))).unwrap();

		// Should not be retrievable
		assert!(cache.get("expired").is_none());
	}

	#[test]
	fn test_range_query() {
		let cache = ShardedCache::with_max_size(10240);

		cache.insert("apple".to_owned(), create_entry(b"1", None)).unwrap();
		cache.insert("banana".to_owned(), create_entry(b"2", None)).unwrap();
		cache.insert("cherry".to_owned(), create_entry(b"3", None)).unwrap();
		cache.insert("date".to_owned(), create_entry(b"4", None)).unwrap();

		let results = cache.range("banana", "date", 0, 10);
		assert_eq!(results.len(), 2);
		assert_eq!(results[0].0, "banana");
		assert_eq!(results[1].0, "cherry");
	}

	#[test]
	fn test_stats() {
		let cache = ShardedCache::with_max_size(1024);

		cache.insert("key1".to_owned(), create_entry(b"value1", None)).unwrap();

		let _ = cache.get("key1"); // hit
		let _ = cache.get("key2"); // miss

		let stats = cache.stats();
		assert_eq!(stats.hits, 1);
		assert_eq!(stats.misses, 1);
		assert!((stats.hit_ratio() - 0.5).abs() < f64::EPSILON);
	}

	#[test]
	fn test_entry_too_large() {
		let cache = ShardedCache::with_max_size(100);

		let result = cache.insert("key".to_owned(), create_entry(&[0u8; 200], None));
		assert!(matches!(result, Err(CacheError::EntryTooLarge { .. })));
	}

	#[test]
	fn test_sharding_distribution() {
		let cache = ShardedCache::with_max_size(1_000_000);

		// Insert many keys and verify they're distributed across shards
		for i in 0..1000 {
			let key = format!("key{i}");
			cache.insert(key, create_entry(b"v", None)).unwrap();
		}

		// Check that entries are spread across multiple shards
		let non_empty_shards = cache.shards.iter().filter(|s| s.len() > 0).count();
		assert!(non_empty_shards > 10, "keys should be distributed across many shards");
	}
}

//! Simple single-lock cache implementation.
//!
//! This is a reference implementation using `std::sync::RwLock`.
//! For production use with high concurrency, prefer `ShardedCache`
//! which uses `parking_lot::RwLock` and sharding.

#![allow(clippy::disallowed_types)] // RwLock is intentional here for simplicity

use {
	crate::entry::CacheEntry,
	chrono::{DateTime, Utc},
	std::{
		collections::{BTreeMap, BinaryHeap, VecDeque},
		sync::{
			RwLock,
			atomic::{AtomicU64, AtomicUsize, Ordering},
		},
		time::Instant,
	},
};

/// Configuration for cache initialization.
#[derive(Debug, Clone, bon::Builder)]
pub struct CacheConfig {
	/// Maximum size in bytes (default: 1GB)
	#[builder(default = 1_073_741_824)]
	pub max_size: usize,
}

/// Statistics about cache operations.
#[derive(Debug, Clone, Default)]
pub struct CacheStats {
	pub hits: u64,
	pub misses: u64,
	pub current_size: usize,
	pub entry_count: usize,
	pub average_access_time_nanos: f64,
}

impl CacheStats {
	#[must_use]
	pub fn hit_ratio(&self) -> f64 {
		let total = self.hits + self.misses;
		if total == 0 { 0.0 } else { self.hits as f64 / total as f64 }
	}
}

/// Wrapper for expiration heap entries to create a min-heap.
/// Uses reversed ordering to make `BinaryHeap` behave as min-heap.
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

/// High-performance in-memory cache with LRU eviction and TTL support.
///
/// # Design Decisions (Clean Architecture - Domain Layer)
///
/// - **Primary Storage**: `BTreeMap<String, CacheEntry>` for O(log N) operations
///   and efficient range queries on lexicographically sorted keys.
/// - **LRU Eviction**: `VecDeque<String>` maintains access order. On access,
///   keys are moved to back; eviction pops from front. O(N) for move, but simple
///   and correct. For production, consider a custom doubly-linked list.
/// - **Expiration**: `BinaryHeap` with reversed ordering creates a min-heap
///   for efficient O(log N) expiration scheduling and O(1) peek.
/// - **Concurrency**: `RwLock` allows multiple readers, single writer.
///   For higher throughput, consider sharding by key hash.
///
/// # Complexity Analysis
/// - Insert: O(log N) for `BTreeMap` + O(1) amortized for LRU/heap
/// - Get: O(log N) for `BTreeMap` + O(N) for LRU update
/// - Delete: O(log N) for `BTreeMap` + O(N) for LRU removal
/// - Range Query: O(log N + K) where K is result count
/// - Eviction: O(1) to find victim + O(log N) to remove
#[derive(Debug)]
pub struct MyCache {
	config: CacheConfig,
	current_size: AtomicUsize,
	store: RwLock<BTreeMap<String, CacheEntry>>,
	lru_order: RwLock<VecDeque<String>>,
	exp_heap: RwLock<BinaryHeap<ExpirationEntry>>,
	hits: AtomicU64,
	misses: AtomicU64,
	total_access_time_nanos: AtomicU64,
	access_count: AtomicU64,
}

impl Default for MyCache {
	fn default() -> Self {
		Self::new(CacheConfig::builder().build())
	}
}

impl MyCache {
	/// Creates a new cache with the given configuration.
	#[must_use]
	pub fn new(config: CacheConfig) -> Self {
		Self {
			config,
			current_size: AtomicUsize::new(0),
			store: RwLock::new(BTreeMap::new()),
			lru_order: RwLock::new(VecDeque::new()),
			exp_heap: RwLock::new(BinaryHeap::new()),
			hits: AtomicU64::new(0),
			misses: AtomicU64::new(0),
			total_access_time_nanos: AtomicU64::new(0),
			access_count: AtomicU64::new(0),
		}
	}

	/// Creates a new cache with the specified max size.
	#[must_use]
	pub fn with_max_size(max_size: usize) -> Self {
		Self::new(CacheConfig::builder().max_size(max_size).build())
	}

	/// Returns the maximum size in bytes.
	#[must_use]
	pub fn max_size(&self) -> usize {
		self.config.max_size
	}

	/// Inserts or updates a cache entry.
	///
	/// If the key exists, updates the value and refreshes TTL.
	/// Evicts entries if necessary to make room.
	///
	/// # Errors
	/// Returns `Err` if the entry is too large for the cache.
	pub fn insert(&self, key: String, mut entry: CacheEntry) -> Result<(), CacheError> {
		let entry_size = entry.compute_size(key.len());

		// Check if single entry exceeds max size
		if entry_size > self.config.max_size {
			return Err(CacheError::EntryTooLarge { size: entry_size, max: self.config.max_size });
		}

		// Clean expired entries first (lazy cleanup)
		self.clean_expired();

		// Evict until we have space
		while self.current_size.load(Ordering::Acquire) + entry_size > self.config.max_size {
			if !self.evict_one() {
				// No more entries to evict
				break;
			}
		}

		// Update entry metadata
		entry.last_access = Utc::now();
		entry.size = entry_size;

		let mut store = self.store.write().expect("store lock poisoned");
		let mut lru = self.lru_order.write().expect("lru lock poisoned");

		// If key exists, remove old size and LRU entry
		if let Some(old_entry) = store.remove(&key) {
			self.current_size.fetch_sub(old_entry.size, Ordering::AcqRel);
			// Remove from LRU order
			if let Some(pos) = lru.iter().position(|k| k == &key) {
				lru.remove(pos);
			}
		}

		// Schedule expiration if TTL is set
		if let Some(exp) = entry.expiration {
			let mut heap = self.exp_heap.write().expect("exp_heap lock poisoned");
			heap.push(ExpirationEntry { expiration: exp, key: key.clone() });
		}

		// Add to LRU (most recently used at back)
		lru.push_back(key.clone());

		// Update size and store
		self.current_size.fetch_add(entry_size, Ordering::AcqRel);
		store.insert(key, entry);

		Ok(())
	}

	/// Retrieves a cache entry by key.
	///
	/// Updates access statistics and LRU order.
	/// Returns `None` if key doesn't exist or entry is expired.
	#[must_use]
	pub fn get(&self, key: &str) -> Option<CacheEntry> {
		let start = Instant::now();

		let store = self.store.read().expect("store lock poisoned");

		let result = store.get(key).and_then(|entry| {
			if entry.is_expired() { None } else { Some(entry.clone()) }
		});

		drop(store);

		// Update statistics
		let elapsed = start.elapsed().as_nanos() as u64;
		self.total_access_time_nanos.fetch_add(elapsed, Ordering::Relaxed);
		self.access_count.fetch_add(1, Ordering::Relaxed);

		if result.is_some() {
			self.hits.fetch_add(1, Ordering::Relaxed);

			// Update LRU order - move to back
			let mut lru = self.lru_order.write().expect("lru lock poisoned");
			if let Some(pos) = lru.iter().position(|k| k == key) {
				lru.remove(pos);
				lru.push_back(key.to_owned());
			}

			// Update access metadata in store
			let mut store = self.store.write().expect("store lock poisoned");
			if let Some(entry) = store.get_mut(key) {
				entry.last_access = Utc::now();
				entry.access_count += 1;
			}
		} else {
			self.misses.fetch_add(1, Ordering::Relaxed);
		}

		result
	}

	/// Deletes an entry from the cache.
	///
	/// Returns `true` if the entry existed and was removed.
	pub fn delete(&self, key: &str) -> bool {
		let mut store = self.store.write().expect("store lock poisoned");

		if let Some(entry) = store.remove(key) {
			self.current_size.fetch_sub(entry.size, Ordering::AcqRel);

			// Remove from LRU order
			let mut lru = self.lru_order.write().expect("lru lock poisoned");
			if let Some(pos) = lru.iter().position(|k| k == key) {
				lru.remove(pos);
			}

			true
		} else {
			false
		}
	}

	/// Performs a range query on keys.
	///
	/// Returns entries where `start <= key < end` in lexicographical order.
	/// Supports pagination via `offset` and `limit`.
	#[must_use]
	pub fn range(&self, start: &str, end: &str, offset: usize, limit: usize) -> Vec<(String, CacheEntry)> {
		let store = self.store.read().expect("store lock poisoned");
		let now = Utc::now();

		store
			.range(start.to_owned()..end.to_owned())
			.filter(|(_, entry)| {
				// Filter out expired entries
				entry.expiration.is_none_or(|exp| now <= exp)
			})
			.skip(offset)
			.take(limit)
			.map(|(k, v)| (k.clone(), v.clone()))
			.collect()
	}

	/// Cleans up expired entries.
	///
	/// Uses a min-heap to efficiently find and remove expired entries.
	/// Returns the number of entries removed.
	pub fn clean_expired(&self) -> usize {
		let now = Utc::now();
		let mut removed = 0;

		loop {
			// Peek at the next expiration
			let should_remove = {
				let heap = self.exp_heap.read().expect("exp_heap lock poisoned");
				heap.peek().is_some_and(|entry| entry.expiration <= now)
			};

			if !should_remove {
				break;
			}

			// Pop and remove the expired entry
			let expired_key = {
				let mut heap = self.exp_heap.write().expect("exp_heap lock poisoned");
				heap.pop().map(|e| e.key)
			};

			if let Some(key) = expired_key {
				// Verify it's actually expired (entry might have been updated)
				let should_delete = {
					let store = self.store.read().expect("store lock poisoned");
					store.get(&key).is_some_and(|e| e.is_expired())
				};

				if should_delete && self.delete(&key) {
					removed += 1;
				}
			}
		}

		removed
	}

	/// Evicts the least recently used entry.
	///
	/// Returns `true` if an entry was evicted, `false` if cache is empty.
	fn evict_one(&self) -> bool {
		let key_to_evict = {
			let lru = self.lru_order.read().expect("lru lock poisoned");
			lru.front().cloned()
		};

		if let Some(key) = key_to_evict {
			self.delete(&key)
		} else {
			false
		}
	}

	/// Returns the current cache statistics.
	#[must_use]
	pub fn stats(&self) -> CacheStats {
		let store = self.store.read().expect("store lock poisoned");
		let hits = self.hits.load(Ordering::Relaxed);
		let misses = self.misses.load(Ordering::Relaxed);
		let access_count = self.access_count.load(Ordering::Relaxed);
		let total_time = self.total_access_time_nanos.load(Ordering::Relaxed);

		CacheStats {
			hits,
			misses,
			current_size: self.current_size.load(Ordering::Relaxed),
			entry_count: store.len(),
			average_access_time_nanos: if access_count == 0 { 0.0 } else { total_time as f64 / access_count as f64 },
		}
	}

	/// Returns the hit ratio (hits / total accesses).
	#[must_use]
	pub fn hit_ratio(&self) -> f64 {
		self.stats().hit_ratio()
	}

	/// Returns the average access time in nanoseconds.
	#[must_use]
	pub fn average_access_time(&self) -> f64 {
		self.stats().average_access_time_nanos
	}

	/// Returns the current size in bytes.
	#[must_use]
	pub fn current_size(&self) -> usize {
		self.current_size.load(Ordering::Relaxed)
	}

	/// Returns the number of entries in the cache.
	#[must_use]
	pub fn len(&self) -> usize {
		let store = self.store.read().expect("store lock poisoned");
		store.len()
	}

	/// Returns `true` if the cache is empty.
	#[must_use]
	pub fn is_empty(&self) -> bool {
		self.len() == 0
	}

	/// Returns the top K most frequently accessed keys.
	#[must_use]
	pub fn top_k(&self, k: usize) -> Vec<(String, u64)> {
		let store = self.store.read().expect("store lock poisoned");

		// Collect all entries with their access counts
		let mut entries: Vec<_> = store.iter().map(|(key, entry)| (key.clone(), entry.access_count)).collect();

		// Sort by access count descending
		entries.sort_by(|a, b| b.1.cmp(&a.1));

		entries.into_iter().take(k).collect()
	}

	/// Clears all entries from the cache.
	pub fn clear(&self) {
		let mut store = self.store.write().expect("store lock poisoned");
		let mut lru = self.lru_order.write().expect("lru lock poisoned");
		let mut heap = self.exp_heap.write().expect("exp_heap lock poisoned");

		store.clear();
		lru.clear();
		heap.clear();
		self.current_size.store(0, Ordering::Release);
	}
}

/// Errors that can occur during cache operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheError {
	/// The entry is too large to fit in the cache.
	EntryTooLarge { size: usize, max: usize },
}

impl std::fmt::Display for CacheError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::EntryTooLarge { size, max } => {
				write!(f, "entry size ({size} bytes) exceeds maximum cache size ({max} bytes)")
			},
		}
	}
}

impl std::error::Error for CacheError {}

#[cfg(test)]
mod tests {
	use chrono::Duration as ChronoDuration;

	use super::*;

	fn create_entry(value: &[u8], ttl_seconds: Option<i64>) -> CacheEntry {
		let expiration = ttl_seconds.map(|s| Utc::now() + ChronoDuration::seconds(s));
		CacheEntry::builder()
			.value(value.to_vec())
			.maybe_expiration(expiration)
			.build()
	}

	#[test]
	fn test_insert_and_get() {
		let cache = MyCache::with_max_size(1024);

		cache.insert("key1".to_owned(), create_entry(b"value1", None)).unwrap();

		let entry = cache.get("key1").unwrap();
		assert_eq!(entry.value, b"value1");
	}

	#[test]
	fn test_miss() {
		let cache = MyCache::with_max_size(1024);

		assert!(cache.get("nonexistent").is_none());
		assert_eq!(cache.stats().misses, 1);
	}

	#[test]
	fn test_delete() {
		let cache = MyCache::with_max_size(1024);

		cache.insert("key1".to_owned(), create_entry(b"value1", None)).unwrap();
		assert!(cache.delete("key1"));
		assert!(cache.get("key1").is_none());
	}

	#[test]
	fn test_eviction() {
		// Each entry: key(4) + value(100) + overhead(128) = 232 bytes
		// Cache can hold 2 entries (500 bytes), so inserting 3rd evicts 1st
		let cache = MyCache::with_max_size(500);

		// Insert entries until eviction occurs
		cache.insert("key1".to_owned(), create_entry(&[0u8; 100], None)).unwrap();
		cache.insert("key2".to_owned(), create_entry(&[0u8; 100], None)).unwrap();

		// This should trigger eviction of key1
		cache.insert("key3".to_owned(), create_entry(&[0u8; 100], None)).unwrap();

		// key1 should be evicted (LRU)
		assert!(cache.get("key1").is_none());
		assert!(cache.get("key2").is_some());
		assert!(cache.get("key3").is_some());
	}

	#[test]
	fn test_expiration() {
		let cache = MyCache::with_max_size(1024);

		// Insert entry with negative TTL (already expired)
		cache.insert("expired".to_owned(), create_entry(b"value", Some(-1))).unwrap();

		// Should not be retrievable
		assert!(cache.get("expired").is_none());
	}

	#[test]
	fn test_range_query() {
		let cache = MyCache::with_max_size(10240);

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
		let cache = MyCache::with_max_size(1024);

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
		let cache = MyCache::with_max_size(100);

		let result = cache.insert("key".to_owned(), create_entry(&[0u8; 200], None));
		assert!(matches!(result, Err(CacheError::EntryTooLarge { .. })));
	}

	#[test]
	fn test_top_k() {
		let cache = MyCache::with_max_size(10240);

		cache.insert("key1".to_owned(), create_entry(b"v", None)).unwrap();
		cache.insert("key2".to_owned(), create_entry(b"v", None)).unwrap();
		cache.insert("key3".to_owned(), create_entry(b"v", None)).unwrap();

		// Access key2 multiple times
		let _ = cache.get("key2");
		let _ = cache.get("key2");
		let _ = cache.get("key2");

		// Access key1 once
		let _ = cache.get("key1");

		let top = cache.top_k(2);
		assert_eq!(top[0].0, "key2");
		assert_eq!(top[0].1, 3);
	}
}

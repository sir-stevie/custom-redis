use {
	crate::{AppError, AppResult, CachePort},
	chrono::{Duration, Utc},
	domain::{CacheEntry, CacheStats},
	std::sync::Arc,
};

/// Maximum value size in bytes (1MB).
pub const MAX_VALUE_SIZE: usize = 1_048_576;

/// Input for inserting a cache entry.
#[derive(Debug, Clone)]
pub struct InsertInput {
	pub key: String,
	pub value: Vec<u8>,
	pub ttl_seconds: Option<i64>,
}

/// Output after retrieving a cache entry.
#[derive(Debug, Clone)]
pub struct GetOutput {
	pub key: String,
	pub value: Vec<u8>,
	pub ttl_seconds: Option<i64>,
	pub access_count: u64,
}

/// Input for range query.
#[derive(Debug, Clone)]
pub struct RangeInput {
	pub start: String,
	pub end: String,
	pub offset: usize,
	pub limit: usize,
}

/// Output for range query.
#[derive(Debug, Clone)]
pub struct RangeOutput {
	pub entries: Vec<GetOutput>,
	pub total_returned: usize,
}

/// Cache use cases implementing application-specific business logic.
///
/// This struct orchestrates cache operations, applying business rules
/// like input validation and TTL calculation. It depends on the `CachePort`
/// trait, not on concrete implementations (dependency inversion).
///
/// # Design (Clean Architecture - Application Layer)
///
/// - Use cases represent actions that users can perform
/// - They orchestrate domain entities and services
/// - They are independent of delivery mechanisms (HTTP, CLI, etc.)
/// - They depend on abstractions (ports), not implementations
pub struct CacheUseCases<C: CachePort> {
	cache: Arc<C>,
}

impl<C: CachePort> CacheUseCases<C> {
	/// Creates new cache use cases with the given cache port.
	pub fn new(cache: Arc<C>) -> Self {
		Self { cache }
	}

	/// Inserts or updates a cache entry.
	///
	/// # Business Rules
	/// - Key must not be empty
	/// - Value must not exceed 1MB
	/// - TTL is converted to absolute expiration time
	///
	/// # Errors
	/// Returns `AppError::InvalidInput` if validation fails.
	/// Returns `AppError::EntryTooLarge` if entry exceeds cache capacity.
	pub fn insert(&self, input: InsertInput) -> AppResult<()> {
		// Validate key
		if input.key.is_empty() {
			return Err(AppError::InvalidInput { message: "key cannot be empty".to_owned() });
		}

		// Validate value size
		if input.value.len() > MAX_VALUE_SIZE {
			return Err(AppError::InvalidInput { message: format!("value size ({} bytes) exceeds maximum ({} bytes)", input.value.len(), MAX_VALUE_SIZE) });
		}

		// Calculate expiration time
		let expiration = input.ttl_seconds.map(|seconds| Utc::now() + Duration::seconds(seconds));

		// Build entry
		let entry = CacheEntry::builder().value(input.value).maybe_expiration(expiration).build();

		self.cache.insert(input.key, entry)
	}

	/// Retrieves a cache entry by key.
	///
	/// # Errors
	/// Returns `AppError::NotFound` if the key doesn't exist or is expired.
	pub fn get(&self, key: &str) -> AppResult<GetOutput> {
		self.cache.get(key).map_or_else(
			|| Err(AppError::NotFound { key: key.to_owned() }),
			|entry| {
				let ttl_seconds = entry.ttl_seconds();
				let access_count = entry.access_count;
				Ok(GetOutput { key: key.to_owned(), value: entry.value, ttl_seconds, access_count })
			},
		)
	}

	/// Deletes a cache entry.
	///
	/// Returns `true` if the entry existed and was removed.
	pub fn delete(&self, key: &str) -> bool {
		self.cache.delete(key)
	}

	/// Performs a range query on keys.
	///
	/// Returns entries where `start <= key < end` in lexicographical order.
	///
	/// # Business Rules
	/// - Limit is capped at 1000 to prevent excessive memory usage
	/// - Default limit is 100 if not specified or zero
	pub fn range(&self, input: &RangeInput) -> RangeOutput {
		// Apply business rules for pagination
		let limit = if input.limit == 0 { 100 } else { input.limit.min(1000) };

		let entries = self.cache.range(&input.start, &input.end, input.offset, limit);

		let outputs: Vec<GetOutput> = entries
			.into_iter()
			.map(|(key, entry)| {
				let ttl_seconds = entry.ttl_seconds();
				let access_count = entry.access_count;
				GetOutput { key, value: entry.value, ttl_seconds, access_count }
			})
			.collect();

		let total_returned = outputs.len();
		RangeOutput { entries: outputs, total_returned }
	}

	/// Returns cache statistics.
	pub fn stats(&self) -> CacheStats {
		self.cache.stats()
	}

	/// Returns the top K most accessed keys.
	///
	/// # Business Rules
	/// - K is capped at 100 to prevent excessive computation
	pub fn top_k(&self, k: usize) -> Vec<(String, u64)> {
		let k = k.min(100);
		self.cache.top_k(k)
	}

	/// Clears all entries from the cache.
	pub fn clear(&self) {
		self.cache.clear();
	}

	/// Returns the current number of entries.
	pub fn len(&self) -> usize {
		self.cache.len()
	}

	/// Returns true if the cache is empty.
	pub fn is_empty(&self) -> bool {
		self.cache.is_empty()
	}

	/// Triggers cleanup of expired entries.
	///
	/// Returns the number of entries removed.
	pub fn clean_expired(&self) -> usize {
		self.cache.clean_expired()
	}

	/// Returns the hit ratio (0.0 to 1.0).
	pub fn hit_ratio(&self) -> f64 {
		self.stats().hit_ratio()
	}
}

#[cfg(test)]
mod tests {
	use {super::*, domain::CacheStats};

	/// Mock cache implementation for testing.
	struct MockCache {
		entries: std::sync::RwLock<std::collections::HashMap<String, CacheEntry>>,
	}

	impl MockCache {
		fn new() -> Self {
			Self { entries: std::sync::RwLock::new(std::collections::HashMap::new()) }
		}
	}

	impl CachePort for MockCache {
		fn insert(&self, key: String, entry: CacheEntry) -> AppResult<()> {
			self.entries.write().unwrap().insert(key, entry);
			Ok(())
		}

		fn get(&self, key: &str) -> Option<CacheEntry> {
			self.entries.read().unwrap().get(key).cloned()
		}

		fn delete(&self, key: &str) -> bool {
			self.entries.write().unwrap().remove(key).is_some()
		}

		fn range(&self, start: &str, end: &str, offset: usize, limit: usize) -> Vec<(String, CacheEntry)> {
			let entries = self.entries.read().unwrap();
			entries.iter().filter(|(k, _)| k.as_str() >= start && k.as_str() < end).skip(offset).take(limit).map(|(k, v)| (k.clone(), v.clone())).collect()
		}

		fn stats(&self) -> CacheStats {
			CacheStats::default()
		}

		fn top_k(&self, _k: usize) -> Vec<(String, u64)> {
			vec![]
		}

		fn clear(&self) {
			self.entries.write().unwrap().clear();
		}

		fn len(&self) -> usize {
			self.entries.read().unwrap().len()
		}

		fn is_empty(&self) -> bool {
			self.entries.read().unwrap().is_empty()
		}

		fn clean_expired(&self) -> usize {
			0
		}
	}

	#[test]
	fn test_insert_and_get() {
		let cache = Arc::new(MockCache::new());
		let use_cases = CacheUseCases::new(cache);

		let input = InsertInput { key: "test".to_owned(), value: b"hello".to_vec(), ttl_seconds: None };

		use_cases.insert(input).unwrap();

		let output = use_cases.get("test").unwrap();
		assert_eq!(output.key, "test");
		assert_eq!(output.value, b"hello");
	}

	#[test]
	fn test_empty_key_rejected() {
		let cache = Arc::new(MockCache::new());
		let use_cases = CacheUseCases::new(cache);

		let input = InsertInput { key: String::new(), value: b"hello".to_vec(), ttl_seconds: None };

		let result = use_cases.insert(input);
		assert!(matches!(result, Err(AppError::InvalidInput { .. })));
	}

	#[test]
	fn test_value_too_large_rejected() {
		let cache = Arc::new(MockCache::new());
		let use_cases = CacheUseCases::new(cache);

		let input = InsertInput { key: "test".to_owned(), value: vec![0u8; MAX_VALUE_SIZE + 1], ttl_seconds: None };

		let result = use_cases.insert(input);
		assert!(matches!(result, Err(AppError::InvalidInput { .. })));
	}

	#[test]
	fn test_not_found() {
		let cache = Arc::new(MockCache::new());
		let use_cases = CacheUseCases::new(cache);

		let result = use_cases.get("nonexistent");
		assert!(matches!(result, Err(AppError::NotFound { .. })));
	}

	#[test]
	fn test_delete() {
		let cache = Arc::new(MockCache::new());
		let use_cases = CacheUseCases::new(cache);

		let input = InsertInput { key: "test".to_owned(), value: b"hello".to_vec(), ttl_seconds: None };

		use_cases.insert(input).unwrap();
		assert!(use_cases.delete("test"));
		assert!(!use_cases.delete("test")); // Already deleted
	}
}

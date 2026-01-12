use chrono::{DateTime, Utc};

/// Core entity representing a cache entry.
///
/// This encapsulates business rules like size calculation and expiration check.
/// No external dependencies—pure domain logic.
#[derive(Clone, Debug, bon::Builder)]
#[builder(on(Vec<u8>, into))]
pub struct CacheEntry {
	/// Binary data up to 1MB
	pub value: Vec<u8>,

	/// Precomputed size for memory tracking (set by cache on insert)
	#[builder(default)]
	pub size: usize,

	/// Per-entry TTL (None = never expires)
	pub expiration: Option<DateTime<Utc>>,

	/// Timestamp of last access
	#[builder(default = Utc::now())]
	pub last_access: DateTime<Utc>,

	/// Number of times this entry has been accessed (for LFU policy)
	#[builder(default)]
	pub access_count: u64,
}

impl CacheEntry {
	/// Computes size for memory tracking (business rule).
	///
	/// Includes key length, value length, and approximate struct overhead.
	#[must_use]
	pub fn compute_size(&self, key_len: usize) -> usize {
		// Key length + value length + struct overhead (~128 bytes for:
		// - size: 8 bytes
		// - expiration: 16 bytes (Option<DateTime>)
		// - last_access: 12 bytes (DateTime)
		// - access_count: 8 bytes
		// - Vec overhead: ~24 bytes
		// - padding and alignment: ~60 bytes
		key_len + self.value.len() + 128
	}

	/// Checks if this entry has expired (core business rule).
	#[must_use]
	pub fn is_expired(&self) -> bool {
		self.expiration.is_some_and(|exp| Utc::now() > exp)
	}

	/// Returns the value as a byte slice.
	#[must_use]
	pub fn value(&self) -> &[u8] {
		&self.value
	}

	/// Returns the remaining TTL in seconds, or None if no expiration.
	#[must_use]
	pub fn ttl_seconds(&self) -> Option<i64> {
		self.expiration.map(|exp| {
			let remaining = exp - Utc::now();
			remaining.num_seconds()
		})
	}
}

#[cfg(test)]
mod tests {
	use chrono::Duration;

	use super::*;

	#[test]
	fn test_new_entry() {
		let entry = CacheEntry::builder().value(vec![1, 2, 3]).build();
		assert_eq!(entry.value, vec![1, 2, 3]);
		assert!(entry.expiration.is_none());
		assert!(!entry.is_expired());
	}

	#[test]
	fn test_entry_with_expiration() {
		let expiration = Utc::now() + Duration::seconds(3600);
		let entry = CacheEntry::builder()
			.value(vec![1, 2, 3])
			.expiration(expiration)
			.build();

		assert!(entry.expiration.is_some());
		assert!(!entry.is_expired());
		assert!(entry.ttl_seconds().unwrap() > 3590);
	}

	#[test]
	fn test_expired_entry() {
		let expiration = Utc::now() - Duration::seconds(1);
		let entry = CacheEntry::builder()
			.value(vec![1, 2, 3])
			.expiration(expiration)
			.build();

		assert!(entry.is_expired());
	}

	#[test]
	fn test_size_calculation() {
		let entry = CacheEntry::builder().value(vec![0; 100]).build();
		let size = entry.compute_size(10); // 10-char key
		assert_eq!(size, 10 + 100 + 128); // key + value + overhead
	}

	#[test]
	fn test_builder_with_defaults() {
		let entry = CacheEntry::builder().value(b"hello".to_vec()).build();

		assert_eq!(entry.value, b"hello");
		assert_eq!(entry.size, 0);
		assert!(entry.expiration.is_none());
		assert_eq!(entry.access_count, 0);
	}
}

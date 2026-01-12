use chrono::{DateTime, Utc};

/// Trait for eviction policies (abstract business rule).
///
/// Primary: LRU (time-based).
/// Alternative: LFU (frequency-based) for skewed access—better for hot keys but O(log N) updates vs. O(1).
/// Benefit of alt: Handles cache pollution in write-heavy loads; trade-off: Higher maintenance cost.
pub trait EvictionPolicy {
	fn on_access(&mut self, key: &str);
	fn evict(&mut self) -> Option<String>; // Key to evict
}

/// Trait for expiration handling.
pub trait ExpirationPolicy {
	fn schedule_expiration(&mut self, key: &str, expiration: DateTime<Utc>);
	fn clean_expired(&mut self) -> Vec<String>; // Keys to remove
}

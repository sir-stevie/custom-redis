//! Application configuration.
//!
//! Loads configuration from environment variables.
//! This is part of the infrastructure layer.

use std::env;
use std::net::SocketAddr;

/// Application configuration.
#[derive(Debug, Clone)]
pub struct AppConfig {
	/// Server bind address
	pub bind_addr: SocketAddr,

	/// Cache maximum size in bytes
	pub cache_max_size: usize,

	/// Log level (e.g., "info", "debug")
	pub log_level: String,
}

impl AppConfig {
	/// Loads configuration from environment variables.
	///
	/// # Environment Variables
	/// - `BIND_ADDR`: Server address (default: "127.0.0.1:3000")
	/// - `CACHE_MAX_SIZE`: Max cache size in bytes (default: 1GB)
	/// - `LOG_LEVEL`: Log level (default: "info")
	///
	/// # Panics
	/// Panics if `BIND_ADDR` is invalid.
	#[must_use]
	pub fn from_env() -> Self {
		let bind_addr = env::var("BIND_ADDR")
			.unwrap_or_else(|_| "127.0.0.1:3000".to_owned())
			.parse()
			.expect("invalid BIND_ADDR");

		let cache_max_size = env::var("CACHE_MAX_SIZE")
			.ok()
			.and_then(|s| s.parse().ok())
			.unwrap_or(1_073_741_824); // 1GB

		let log_level = env::var("LOG_LEVEL").unwrap_or_else(|_| "info".to_owned());

		Self { bind_addr, cache_max_size, log_level }
	}
}

impl Default for AppConfig {
	fn default() -> Self {
		Self {
			bind_addr: "127.0.0.1:3000".parse().expect("valid default addr"),
			cache_max_size: 1_073_741_824,
			log_level: "info".to_owned(),
		}
	}
}

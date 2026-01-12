//! Cache Server Entry Point
//!
//! This is the main entry point for the cache server application.
//! Following Clean Architecture, this file is minimal and delegates
//! to the infrastructure layer for setup.

use inftrastructure::{AppConfig, init_tracing, run_server};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
	// Load configuration
	let config = AppConfig::from_env();

	// Initialize logging
	init_tracing(&config.log_level);

	tracing::info!("Starting cache server...");
	tracing::info!("Max cache size: {} bytes", config.cache_max_size);

	// Run the server
	run_server(&config).await
}

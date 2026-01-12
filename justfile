set shell := ["bash", "-uc"]
set export
set dotenv-load

default:
  @just --choose --justfile {{justfile()}}

help:
  #!/usr/bin/env bash
  set -euo pipefail
  echo "Cache Server Recipes:"
  just --list

# Run the cache server
run:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo run -p inftrastructure

# Run the cache server in release mode
run-release:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo run -p inftrastructure --release

# Run with custom port and cache size
run-custom port="3000" cache_mb="1024":
  #!/usr/bin/env bash
  set -euo pipefail
  BIND_ADDR="127.0.0.1:{{port}}" \
  CACHE_MAX_SIZE=$(({{cache_mb}} * 1024 * 1024)) \
  cargo run -p inftrastructure

# Build the project
build:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo build

# Build in release mode
build-release:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo build --release

# Run all tests
test:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo test

# Run tests with output
test-verbose:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo test -- --nocapture

# Run clippy lints
lint:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo clippy --all-targets

# Format code
fmt:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo fmt

# Check formatting
fmt-check:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo fmt -- --check

# Run all checks (format, lint, test)
check:
  #!/usr/bin/env bash
  set -euo pipefail
  echo "Checking format..."
  cargo fmt -- --check
  echo "Running clippy..."
  cargo clippy --all-targets
  echo "Running tests..."
  cargo test
  echo "All checks passed!"

# Watch for changes and rebuild
watch:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo watch -x 'run -p inftrastructure'

# Clean build artifacts
clean:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo clean

# Deep clean (including lock file)
deep-clean:
  #!/usr/bin/env bash
  set -euo pipefail
  cargo clean
  rm -f Cargo.lock

# Show cache API examples using curl
demo:
  #!/usr/bin/env bash
  set -euo pipefail
  echo "=== Cache API Demo ==="
  echo ""
  echo "1. Insert entry:"
  echo '   curl -X POST http://localhost:3000/cache -H "Content-Type: application/json" -d '\''{"key":"hello","value":"d29ybGQ=","ttl_seconds":3600}'\'''
  echo ""
  echo "2. Get entry:"
  echo '   curl http://localhost:3000/cache/hello'
  echo ""
  echo "3. Range query:"
  echo '   curl "http://localhost:3000/cache/range?start=a&end=z&limit=10"'
  echo ""
  echo "4. Stats:"
  echo '   curl http://localhost:3000/cache/stats'
  echo ""
  echo "5. Top-K:"
  echo '   curl http://localhost:3000/cache/top/5'
  echo ""
  echo "6. Delete:"
  echo '   curl -X DELETE http://localhost:3000/cache/hello'

# Quick health check (requires server running)
health:
  #!/usr/bin/env bash
  set -euo pipefail
  curl -s http://localhost:3000/cache/stats | jq .

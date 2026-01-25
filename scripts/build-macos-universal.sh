#!/bin/bash
# Build universal macOS binary (x86_64 + arm64)

set -e

echo "Building macOS universal binary..."

# Ensure both targets are installed
rustup target add x86_64-apple-darwin 2>/dev/null || true
rustup target add aarch64-apple-darwin 2>/dev/null || true

# Build for Intel
echo "Building for x86_64 (Intel)..."
cargo build --release --target x86_64-apple-darwin

# Build for Apple Silicon
echo "Building for aarch64 (Apple Silicon)..."
cargo build --release --target aarch64-apple-darwin

# Create output directory
mkdir -p target/universal-apple-darwin/release

# Combine into universal binary
echo "Creating universal binary..."
lipo -create \
    target/x86_64-apple-darwin/release/startctl \
    target/aarch64-apple-darwin/release/startctl \
    -output target/universal-apple-darwin/release/startctl

# Verify the result
echo ""
echo "Universal binary created:"
file target/universal-apple-darwin/release/startctl
ls -lh target/universal-apple-darwin/release/startctl

echo ""
echo "Done! Binary is at: target/universal-apple-darwin/release/startctl"

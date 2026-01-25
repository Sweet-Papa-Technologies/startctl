//! Platform-specific implementations
//!
//! This module contains platform-specific code for managing startup items.

#[cfg(target_os = "macos")]
pub mod macos;

// Windows module is always compiled (with internal cfg guards for platform-specific code)
// This allows cross-compilation and ensures the stub compiles on all platforms.
pub mod windows;

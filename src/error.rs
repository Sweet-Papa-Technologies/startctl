//! Error types for startctl
//!
//! This module defines the error types used throughout the application,
//! using thiserror for specific, typed errors.

use std::path::PathBuf;
use thiserror::Error;

/// Errors that can occur during startup item operations
#[derive(Error, Debug)]
pub enum StartctlError {
    /// Item not found by name
    #[error("Startup item not found: {name}")]
    ItemNotFound { name: String },

    /// Multiple items match the given name
    #[error("Multiple items match '{name}'. Please be more specific or use the full identifier.")]
    AmbiguousName { name: String, matches: Vec<String> },

    /// Permission denied for operation
    #[error("Permission denied: {operation}. {hint}")]
    PermissionDenied { operation: String, hint: String },

    /// File not found
    #[error("File not found: {}", path.display())]
    FileNotFound { path: PathBuf },

    /// Invalid plist file
    #[error("Invalid plist file '{}': {reason}", path.display())]
    InvalidPlist { path: PathBuf, reason: String },

    /// launchctl command failed
    #[error("launchctl failed: {message}")]
    LaunchctlFailed { message: String },

    /// Item is already in the requested state
    #[error("Item '{name}' is already {state}")]
    AlreadyInState { name: String, state: String },

    /// Item cannot be modified (e.g., system protected)
    #[error("Cannot modify '{name}': {reason}")]
    ReadOnly { name: String, reason: String },

    /// Invalid item name or identifier
    #[error("Invalid item name: {name}. {reason}")]
    InvalidName { name: String, reason: String },

    /// Path does not exist or is not executable
    #[error("Invalid executable path '{}': {reason}", path.display())]
    InvalidExecutable { path: PathBuf, reason: String },

    /// Platform not supported for this operation
    #[error("Operation not supported on this platform: {operation}")]
    UnsupportedPlatform { operation: String },

    /// Configuration error
    #[error("Configuration error: {message}")]
    ConfigError { message: String },

    /// I/O error with context
    #[error("I/O error {context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    /// Generic error for wrapping other errors
    #[error("{0}")]
    Other(String),
}

impl StartctlError {
    /// Create an I/O error with context
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    /// Create a permission denied error with a helpful hint
    pub fn permission_denied(operation: impl Into<String>, hint: impl Into<String>) -> Self {
        Self::PermissionDenied {
            operation: operation.into(),
            hint: hint.into(),
        }
    }

    /// Check if this error is a permission error
    pub fn is_permission_error(&self) -> bool {
        matches!(self, Self::PermissionDenied { .. })
    }

    /// Check if this error is a not-found error
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::ItemNotFound { .. } | Self::FileNotFound { .. })
    }
}

/// Result type alias using StartctlError
pub type Result<T> = std::result::Result<T, StartctlError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_display() {
        let err = StartctlError::ItemNotFound {
            name: "com.example.app".to_string(),
        };
        assert_eq!(
            err.to_string(),
            "Startup item not found: com.example.app"
        );
    }

    #[test]
    fn test_permission_error() {
        let err = StartctlError::permission_denied(
            "disable system daemon",
            "Try running with sudo",
        );
        assert!(err.is_permission_error());
        assert!(err.to_string().contains("Permission denied"));
    }

    #[test]
    fn test_io_error() {
        let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "file not found");
        let err = StartctlError::io("reading config", io_err);
        assert!(err.to_string().contains("I/O error"));
        assert!(err.to_string().contains("reading config"));
    }
}

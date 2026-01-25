//! Stub implementation for unsupported platforms (Linux, etc.)
//!
//! This allows the binary to compile and provide help/version information
//! on unsupported platforms, while returning appropriate errors for actual operations.

use crate::error::{Result, StartctlError};
use crate::manager::StartupManager;
use crate::types::{ItemScope, ItemStatus, StartupItem};
use std::path::Path;

/// Stub manager for unsupported platforms
pub struct UnsupportedManager;

impl UnsupportedManager {
    pub fn new() -> Self {
        Self
    }
}

impl Default for UnsupportedManager {
    fn default() -> Self {
        Self::new()
    }
}

impl StartupManager for UnsupportedManager {
    fn list(&self, _scope: ItemScope) -> Result<Vec<StartupItem>> {
        Err(StartctlError::UnsupportedPlatform {
            platform: std::env::consts::OS.to_string(),
        })
    }

    fn enable(&self, _name: &str) -> Result<()> {
        Err(StartctlError::UnsupportedPlatform {
            platform: std::env::consts::OS.to_string(),
        })
    }

    fn disable(&self, _name: &str) -> Result<()> {
        Err(StartctlError::UnsupportedPlatform {
            platform: std::env::consts::OS.to_string(),
        })
    }

    fn status(&self, _name: &str) -> Result<ItemStatus> {
        Err(StartctlError::UnsupportedPlatform {
            platform: std::env::consts::OS.to_string(),
        })
    }

    fn info(&self, _name: &str) -> Result<StartupItem> {
        Err(StartctlError::UnsupportedPlatform {
            platform: std::env::consts::OS.to_string(),
        })
    }

    fn add(&self, _executable: &Path, _name: &str, _scope: ItemScope) -> Result<()> {
        Err(StartctlError::UnsupportedPlatform {
            platform: std::env::consts::OS.to_string(),
        })
    }

    fn remove(&self, _name: &str) -> Result<()> {
        Err(StartctlError::UnsupportedPlatform {
            platform: std::env::consts::OS.to_string(),
        })
    }

    fn can_modify_system(&self) -> bool {
        false
    }

    fn platform_name(&self) -> &'static str {
        "Unsupported"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_unsupported_manager_returns_error() {
        let manager = UnsupportedManager::new();
        let result = manager.list(ItemScope::All);
        assert!(result.is_err());
        if let Err(StartctlError::UnsupportedPlatform { .. }) = result {
            // Expected
        } else {
            panic!("Expected UnsupportedPlatform error");
        }
    }

    #[test]
    fn test_platform_name() {
        let manager = UnsupportedManager::new();
        assert_eq!(manager.platform_name(), "Unsupported");
    }
}

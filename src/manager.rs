//! Startup manager trait and factory
//!
//! This module defines the common trait that all platform-specific
//! startup managers must implement.

use crate::error::Result;
use crate::types::{ItemScope, ItemStatus, StartupItem};

/// Common interface for managing startup items across platforms
pub trait StartupManager {
    /// List all startup items matching the given scope
    fn list(&self, scope: ItemScope) -> Result<Vec<StartupItem>>;

    /// Enable a startup item by name
    fn enable(&self, name: &str) -> Result<()>;

    /// Disable a startup item by name (without deleting)
    fn disable(&self, name: &str) -> Result<()>;

    /// Get the current status of a startup item
    fn status(&self, name: &str) -> Result<ItemStatus>;

    /// Get detailed information about a startup item
    fn info(&self, name: &str) -> Result<StartupItem>;

    /// Add a new startup item
    fn add(&self, executable: &std::path::Path, name: &str, scope: ItemScope) -> Result<()>;

    /// Remove a startup item completely
    fn remove(&self, name: &str) -> Result<()>;

    /// Find items matching a search pattern
    fn find(&self, pattern: &str, scope: ItemScope) -> Result<Vec<StartupItem>> {
        let items = self.list(scope)?;
        let pattern_lower = pattern.to_lowercase();

        Ok(items
            .into_iter()
            .filter(|item| {
                item.name.to_lowercase().contains(&pattern_lower)
                    || item
                        .label
                        .as_ref()
                        .is_some_and(|l| l.to_lowercase().contains(&pattern_lower))
            })
            .collect())
    }

    /// Check if we have permission to modify system items
    fn can_modify_system(&self) -> bool;

    /// Get platform name
    fn platform_name(&self) -> &'static str;
}

/// Create the startup manager, acting for `target` when one is given.
///
/// A target user (`--user-sid`) is supported on Windows only; elsewhere it is
/// an error rather than silently ignored.
pub fn create_manager_for(
    target: Option<crate::user_target::UserTarget>,
) -> Result<Box<dyn StartupManager>> {
    let Some(target) = target else {
        return Ok(create_manager());
    };

    #[cfg(target_os = "windows")]
    {
        Ok(Box::new(
            crate::platform::windows::WindowsManager::for_user(target)?,
        ))
    }

    #[cfg(not(target_os = "windows"))]
    {
        Err(crate::error::StartctlError::UnsupportedPlatform {
            operation: format!("--user-sid {} (Windows only)", target.sid),
        })
    }
}

/// Create the appropriate startup manager for the current platform
pub fn create_manager() -> Box<dyn StartupManager> {
    #[cfg(target_os = "macos")]
    {
        Box::new(crate::platform::macos::MacOSManager::new())
    }

    #[cfg(target_os = "windows")]
    {
        Box::new(crate::platform::windows::WindowsManager::new())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // Return stub manager for unsupported platforms
        // This allows the binary to compile and show help/version info
        Box::new(crate::platform::unsupported::UnsupportedManager::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_manager() {
        let manager = create_manager();
        #[cfg(target_os = "macos")]
        assert_eq!(manager.platform_name(), "macOS");
        #[cfg(target_os = "windows")]
        assert_eq!(manager.platform_name(), "Windows");
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        assert_eq!(manager.platform_name(), "Unsupported");
    }

    #[test]
    fn test_create_manager_for_no_target() {
        assert!(create_manager_for(None).is_ok());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn test_user_target_is_windows_only() {
        let target = crate::user_target::UserTarget {
            sid: "S-1-5-21-1-2-3-1001".to_string(),
            profile_dir: None,
        };
        assert!(matches!(
            create_manager_for(Some(target)),
            Err(crate::error::StartctlError::UnsupportedPlatform { .. })
        ));
    }
}

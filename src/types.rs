//! Core types for startctl
//!
//! This module defines the common data structures used across all platforms.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Scope of startup items to query or modify
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemScope {
    /// User-level items only (no elevation required)
    User,
    /// System-level items only (may require elevation)
    System,
    /// All items (user and system)
    #[default]
    All,
}

impl std::fmt::Display for ItemScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::User => write!(f, "user"),
            Self::System => write!(f, "system"),
            Self::All => write!(f, "all"),
        }
    }
}

/// Status of a startup item
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemStatus {
    /// Item is enabled and will run at startup
    Enabled,
    /// Item is disabled and will not run at startup
    Disabled,
    /// Status cannot be determined
    Unknown,
}

impl std::fmt::Display for ItemStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Enabled => write!(f, "enabled"),
            Self::Disabled => write!(f, "disabled"),
            Self::Unknown => write!(f, "unknown"),
        }
    }
}

/// Type/source of a startup item
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemType {
    // macOS types
    /// macOS Launch Agent (user context)
    LaunchAgent,
    /// macOS Launch Daemon (system context)
    LaunchDaemon,
    /// macOS Login Item
    LoginItem,

    // Windows types
    /// Windows Registry Run key
    RegistryRun,
    /// Windows Startup folder shortcut
    StartupFolder,
    /// Windows Scheduled Task
    ScheduledTask,
    /// Windows Service
    Service,

    /// Unknown or other type
    Other(String),
}

impl std::fmt::Display for ItemType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LaunchAgent => write!(f, "LaunchAgent"),
            Self::LaunchDaemon => write!(f, "LaunchDaemon"),
            Self::LoginItem => write!(f, "LoginItem"),
            Self::RegistryRun => write!(f, "RegistryRun"),
            Self::StartupFolder => write!(f, "StartupFolder"),
            Self::ScheduledTask => write!(f, "ScheduledTask"),
            Self::Service => write!(f, "Service"),
            Self::Other(s) => write!(f, "{}", s),
        }
    }
}

/// Location where the startup item is defined
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemLocation {
    /// Human-readable description of the location
    pub description: String,
    /// Full path to the configuration file or registry key
    pub path: PathBuf,
    /// Whether this location requires elevation to modify
    pub requires_elevation: bool,
    /// Whether this location is read-only (e.g., SIP-protected)
    pub read_only: bool,
}

impl ItemLocation {
    /// Create a new item location
    pub fn new(description: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            description: description.into(),
            path: path.into(),
            requires_elevation: false,
            read_only: false,
        }
    }

    /// Mark this location as requiring elevation
    pub fn with_elevation(mut self) -> Self {
        self.requires_elevation = true;
        self
    }

    /// Mark this location as read-only
    pub fn with_read_only(mut self) -> Self {
        self.read_only = true;
        self
    }
}

/// A startup item on the system
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupItem {
    /// Unique identifier (e.g., "com.example.app" or registry key name)
    pub name: String,

    /// Human-readable label (may differ from name)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,

    /// Current status
    pub status: ItemStatus,

    /// Type of startup item
    #[serde(rename = "type")]
    pub item_type: ItemType,

    /// User or system scope
    pub scope: ItemScope,

    /// Path to executable or command
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executable: Option<PathBuf>,

    /// Command-line arguments
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Vec<String>>,

    /// Where this item is defined
    pub location: ItemLocation,

    /// Additional details (platform-specific)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<ItemDetails>,
}

impl StartupItem {
    /// Create a new startup item with minimal required fields
    pub fn new(
        name: impl Into<String>,
        status: ItemStatus,
        item_type: ItemType,
        scope: ItemScope,
        location: ItemLocation,
    ) -> Self {
        Self {
            name: name.into(),
            label: None,
            status,
            item_type,
            scope,
            executable: None,
            arguments: None,
            location,
            details: None,
        }
    }

    /// Get the display name (label if available, otherwise name)
    pub fn display_name(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.name)
    }

    /// Get the full command string (executable + arguments)
    pub fn command_string(&self) -> String {
        let exe = self
            .executable
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "-".to_string());

        if let Some(args) = &self.arguments {
            if !args.is_empty() {
                return format!("{} {}", exe, args.join(" "));
            }
        }
        exe
    }

    /// Check if this item can be modified
    pub fn is_modifiable(&self) -> bool {
        !self.location.read_only
    }

    /// Check if modifying this item requires elevation
    pub fn requires_elevation(&self) -> bool {
        self.location.requires_elevation
    }
}

/// Additional details for a startup item (platform-specific)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ItemDetails {
    /// macOS launchd-specific details
    Launchd(LaunchdDetails),
    /// Windows registry-specific details
    Registry(RegistryDetails),
    /// Windows service-specific details
    Service(ServiceDetails),
}

/// macOS launchd-specific details
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchdDetails {
    /// Run at load
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_at_load: Option<bool>,
    /// Keep alive
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_alive: Option<bool>,
    /// Process type
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_type: Option<String>,
    /// Working directory
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_directory: Option<PathBuf>,
    /// Environment variables
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<std::collections::HashMap<String, String>>,
    /// Standard output path
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stdout_path: Option<PathBuf>,
    /// Standard error path
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stderr_path: Option<PathBuf>,
}

/// Windows registry-specific details
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryDetails {
    /// Registry hive (HKCU or HKLM)
    pub hive: String,
    /// Registry key path
    pub key_path: String,
    /// Value name
    pub value_name: String,
    /// Value data
    pub value_data: String,
}

/// Windows service-specific details
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceDetails {
    /// Service name
    pub service_name: String,
    /// Display name
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Start type
    pub start_type: String,
    /// Current state
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_state: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_item_scope_display() {
        assert_eq!(ItemScope::User.to_string(), "user");
        assert_eq!(ItemScope::System.to_string(), "system");
        assert_eq!(ItemScope::All.to_string(), "all");
    }

    #[test]
    fn test_item_status_display() {
        assert_eq!(ItemStatus::Enabled.to_string(), "enabled");
        assert_eq!(ItemStatus::Disabled.to_string(), "disabled");
        assert_eq!(ItemStatus::Unknown.to_string(), "unknown");
    }

    #[test]
    fn test_startup_item_creation() {
        let location = ItemLocation::new("User LaunchAgents", "/Users/test/Library/LaunchAgents/com.example.plist");
        let item = StartupItem::new(
            "com.example.app",
            ItemStatus::Enabled,
            ItemType::LaunchAgent,
            ItemScope::User,
            location,
        );

        assert_eq!(item.name, "com.example.app");
        assert_eq!(item.display_name(), "com.example.app");
        assert!(item.is_modifiable());
    }

    #[test]
    fn test_startup_item_with_label() {
        let location = ItemLocation::new("Test", "/test");
        let mut item = StartupItem::new(
            "com.example.app",
            ItemStatus::Enabled,
            ItemType::LaunchAgent,
            ItemScope::User,
            location,
        );
        item.label = Some("Example App".to_string());

        assert_eq!(item.display_name(), "Example App");
    }

    #[test]
    fn test_command_string() {
        let location = ItemLocation::new("Test", "/test");
        let mut item = StartupItem::new(
            "test",
            ItemStatus::Enabled,
            ItemType::LaunchAgent,
            ItemScope::User,
            location,
        );
        item.executable = Some(PathBuf::from("/usr/bin/example"));
        item.arguments = Some(vec!["--daemon".to_string(), "-v".to_string()]);

        assert_eq!(item.command_string(), "/usr/bin/example --daemon -v");
    }

    #[test]
    fn test_item_location_flags() {
        let location = ItemLocation::new("System", "/Library/LaunchDaemons")
            .with_elevation()
            .with_read_only();

        assert!(location.requires_elevation);
        assert!(location.read_only);
    }
}

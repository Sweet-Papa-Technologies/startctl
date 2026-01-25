//! macOS startup manager implementation
//!
//! This module handles macOS-specific startup items including:
//! - LaunchAgents (user and global)
//! - LaunchDaemons (system)
//!
//! It uses launchctl for enable/disable operations and directly parses
//! plist files for configuration information.

use crate::error::{Result, StartctlError};
use crate::manager::StartupManager;
use crate::types::{
    ItemLocation, ItemScope, ItemStatus, ItemType, LaunchdDetails, StartupItem, ItemDetails,
};
use plist::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Locations to scan for launchd items
struct LaunchdLocation {
    path: PathBuf,
    item_type: ItemType,
    scope: ItemScope,
    requires_elevation: bool,
    read_only: bool,
    description: &'static str,
}

/// macOS startup manager
pub struct MacOSManager {
    /// Effective user's UID (original user when running via sudo)
    uid: u32,
    /// The actual UID of the running process (0 if root/sudo)
    effective_uid: u32,
    /// Home directory of the effective user
    home_dir: PathBuf,
    /// Cached disabled items - use RefCell for interior mutability
    disabled_items: std::cell::RefCell<HashMap<String, bool>>,
}

impl MacOSManager {
    /// Create a new macOS startup manager
    pub fn new() -> Self {
        let effective_uid = unsafe { libc::getuid() };

        // Detect if we're running via sudo and get the original user
        let (uid, home_dir) = if effective_uid == 0 {
            // Running as root - check for SUDO_UID/SUDO_USER
            if let Ok(sudo_uid) = std::env::var("SUDO_UID") {
                if let Ok(uid) = sudo_uid.parse::<u32>() {
                    // Get the original user's home directory
                    let home = if let Ok(sudo_user) = std::env::var("SUDO_USER") {
                        PathBuf::from(format!("/Users/{}", sudo_user))
                    } else {
                        // Fallback: try to get home from passwd
                        dirs::home_dir_for_uid(uid)
                            .unwrap_or_else(|| PathBuf::from("/tmp"))
                    };
                    (uid, home)
                } else {
                    (0, dirs::home_dir().unwrap_or_else(|| PathBuf::from("/var/root")))
                }
            } else {
                // Truly running as root, not via sudo
                (0, dirs::home_dir().unwrap_or_else(|| PathBuf::from("/var/root")))
            }
        } else {
            // Normal user
            (effective_uid, dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp")))
        };

        let manager = Self {
            uid,
            effective_uid,
            home_dir,
            disabled_items: std::cell::RefCell::new(HashMap::new()),
        };

        // Load disabled items cache
        manager.load_disabled_items();
        manager
    }

    /// Get all locations to scan for launchd items
    fn get_locations(&self) -> Vec<LaunchdLocation> {
        vec![
            // User LaunchAgents (no elevation needed)
            LaunchdLocation {
                path: self.home_dir.join("Library/LaunchAgents"),
                item_type: ItemType::LaunchAgent,
                scope: ItemScope::User,
                requires_elevation: false,
                read_only: false,
                description: "User LaunchAgents",
            },
            // Global LaunchAgents (needs elevation to modify)
            LaunchdLocation {
                path: PathBuf::from("/Library/LaunchAgents"),
                item_type: ItemType::LaunchAgent,
                scope: ItemScope::System,
                requires_elevation: true,
                read_only: false,
                description: "Global LaunchAgents",
            },
            // LaunchDaemons (needs elevation)
            LaunchdLocation {
                path: PathBuf::from("/Library/LaunchDaemons"),
                item_type: ItemType::LaunchDaemon,
                scope: ItemScope::System,
                requires_elevation: true,
                read_only: false,
                description: "LaunchDaemons",
            },
            // System LaunchAgents (SIP protected, read-only)
            LaunchdLocation {
                path: PathBuf::from("/System/Library/LaunchAgents"),
                item_type: ItemType::LaunchAgent,
                scope: ItemScope::System,
                requires_elevation: true,
                read_only: true,
                description: "System LaunchAgents (read-only)",
            },
            // System LaunchDaemons (SIP protected, read-only)
            LaunchdLocation {
                path: PathBuf::from("/System/Library/LaunchDaemons"),
                item_type: ItemType::LaunchDaemon,
                scope: ItemScope::System,
                requires_elevation: true,
                read_only: true,
                description: "System LaunchDaemons (read-only)",
            },
        ]
    }

    /// Load disabled items from launchd database
    fn load_disabled_items(&self) {
        let mut disabled = self.disabled_items.borrow_mut();
        disabled.clear();

        // Try to get disabled items using launchctl print-disabled
        // For user domain (gui/UID is for GUI session)
        if let Ok(output) = Command::new("launchctl")
            .args(["print-disabled", &format!("gui/{}", self.uid)])
            .output()
        {
            Self::parse_disabled_output_into(&String::from_utf8_lossy(&output.stdout), &mut disabled);
        }

        // Also try user domain (user/UID is for user context)
        if let Ok(output) = Command::new("launchctl")
            .args(["print-disabled", &format!("user/{}", self.uid)])
            .output()
        {
            Self::parse_disabled_output_into(&String::from_utf8_lossy(&output.stdout), &mut disabled);
        }

        // System domain (may fail without sudo)
        if let Ok(output) = Command::new("launchctl")
            .args(["print-disabled", "system"])
            .output()
        {
            Self::parse_disabled_output_into(&String::from_utf8_lossy(&output.stdout), &mut disabled);
        }
    }

    /// Refresh the disabled items cache
    fn refresh_disabled_items(&self) {
        self.load_disabled_items();
    }

    /// Parse launchctl print-disabled output into a HashMap
    fn parse_disabled_output_into(output: &str, map: &mut HashMap<String, bool>) {
        // Output format is like:
        // disabled services = {
        //     "com.example.app" => disabled
        //     "com.other.app" => enabled
        // }
        // Note: The value can be "disabled", "enabled", "true", or "false"
        for line in output.lines() {
            let line = line.trim();
            if line.contains("=>") {
                // Parse "com.example.app" => disabled/enabled
                if let Some((name_part, value_part)) = line.split_once("=>") {
                    let name = name_part
                        .trim()
                        .trim_matches('"')
                        .trim_matches('\'')
                        .to_string();
                    let value = value_part.trim().to_lowercase();
                    // "disabled" or "true" means disabled
                    let is_disabled = value.starts_with("disabled") || value.starts_with("true");
                    if !name.is_empty() {
                        map.insert(name, is_disabled);
                    }
                }
            }
        }
    }

    /// Check if an item is disabled via launchctl
    fn is_item_disabled(&self, name: &str) -> Option<bool> {
        self.disabled_items.borrow().get(name).copied()
    }

    /// Parse a plist file and create a StartupItem
    fn parse_plist(&self, path: &Path, location: &LaunchdLocation) -> Result<StartupItem> {
        let content = fs::read(path).map_err(|e| StartctlError::io("reading plist", e))?;

        let plist: Value = plist::from_bytes(&content).map_err(|e| StartctlError::InvalidPlist {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;

        let dict = plist.as_dictionary().ok_or_else(|| StartctlError::InvalidPlist {
            path: path.to_path_buf(),
            reason: "Root element is not a dictionary".to_string(),
        })?;

        // Get the label (required)
        let label = dict
            .get("Label")
            .and_then(|v| v.as_string())
            .ok_or_else(|| StartctlError::InvalidPlist {
                path: path.to_path_buf(),
                reason: "Missing 'Label' key".to_string(),
            })?
            .to_string();

        // Determine status
        let status = match self.is_item_disabled(&label) {
            Some(true) => ItemStatus::Disabled,
            Some(false) => ItemStatus::Enabled,
            None => {
                // Check if Disabled key is set in the plist itself
                if dict.get("Disabled").and_then(|v| v.as_boolean()) == Some(true) {
                    ItemStatus::Disabled
                } else {
                    ItemStatus::Enabled
                }
            }
        };

        // Get executable
        let executable = self.extract_executable(dict);

        // Get arguments
        let arguments = self.extract_arguments(dict);

        // Create location info
        let item_location = ItemLocation {
            description: location.description.to_string(),
            path: path.to_path_buf(),
            requires_elevation: location.requires_elevation,
            read_only: location.read_only,
        };

        // Create the item
        let mut item = StartupItem::new(
            label.clone(),
            status,
            location.item_type.clone(),
            location.scope,
            item_location,
        );

        item.executable = executable;
        item.arguments = arguments;

        // Add launchd-specific details
        item.details = Some(ItemDetails::Launchd(LaunchdDetails {
            run_at_load: dict.get("RunAtLoad").and_then(|v| v.as_boolean()),
            keep_alive: dict.get("KeepAlive").and_then(|v| v.as_boolean()),
            process_type: dict
                .get("ProcessType")
                .and_then(|v| v.as_string())
                .map(|s| s.to_string()),
            working_directory: dict
                .get("WorkingDirectory")
                .and_then(|v| v.as_string())
                .map(PathBuf::from),
            environment: dict.get("EnvironmentVariables").and_then(|v| {
                v.as_dictionary().map(|d| {
                    d.iter()
                        .filter_map(|(k, v)| v.as_string().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
            }),
            stdout_path: dict
                .get("StandardOutPath")
                .and_then(|v| v.as_string())
                .map(PathBuf::from),
            stderr_path: dict
                .get("StandardErrorPath")
                .and_then(|v| v.as_string())
                .map(PathBuf::from),
        }));

        Ok(item)
    }

    /// Extract the executable path from a plist dictionary
    fn extract_executable(&self, dict: &plist::Dictionary) -> Option<PathBuf> {
        // First try Program key
        if let Some(program) = dict.get("Program").and_then(|v| v.as_string()) {
            return Some(PathBuf::from(program));
        }

        // Then try first element of ProgramArguments
        if let Some(args) = dict.get("ProgramArguments").and_then(|v| v.as_array()) {
            if let Some(first) = args.first().and_then(|v| v.as_string()) {
                return Some(PathBuf::from(first));
            }
        }

        None
    }

    /// Extract arguments from a plist dictionary
    fn extract_arguments(&self, dict: &plist::Dictionary) -> Option<Vec<String>> {
        dict.get("ProgramArguments")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .skip(1) // Skip the program itself
                    .filter_map(|v| v.as_string().map(|s| s.to_string()))
                    .collect()
            })
            .filter(|v: &Vec<String>| !v.is_empty())
    }

    /// Scan a location for plist files
    fn scan_location(&self, location: &LaunchdLocation) -> Vec<StartupItem> {
        let mut items = Vec::new();

        if !location.path.exists() {
            return items;
        }

        let entries = match fs::read_dir(&location.path) {
            Ok(e) => e,
            Err(_) => return items, // Permission denied or other error
        };

        // Check if debug mode is enabled
        let debug_mode = std::env::var("STARTCTL_DEBUG").is_ok();

        for entry in entries.filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "plist") {
                match self.parse_plist(&path, location) {
                    Ok(item) => items.push(item),
                    Err(e) => {
                        // Only log warnings in debug mode
                        if debug_mode {
                            eprintln!(
                                "Warning: Could not parse {}: {}",
                                path.display(),
                                e
                            );
                        }
                    }
                }
            }
        }

        items
    }

    /// Get the launchctl domain for an item
    fn get_domain(&self, item: &StartupItem) -> String {
        match item.scope {
            ItemScope::User => format!("gui/{}", self.uid),
            ItemScope::System | ItemScope::All => {
                if matches!(item.item_type, ItemType::LaunchDaemon) {
                    "system".to_string()
                } else {
                    format!("gui/{}", self.uid)
                }
            }
        }
    }

    /// Find an item by name, searching all locations
    fn find_item(&self, name: &str) -> Result<StartupItem> {
        let items = self.list(ItemScope::All)?;

        let matches: Vec<_> = items
            .into_iter()
            .filter(|item| {
                item.name.eq_ignore_ascii_case(name)
                    || item.name.to_lowercase().contains(&name.to_lowercase())
            })
            .collect();

        match matches.len() {
            0 => Err(StartctlError::ItemNotFound {
                name: name.to_string(),
            }),
            1 => Ok(matches.into_iter().next().unwrap()),
            _ => {
                // Check for exact match first
                for item in &matches {
                    if item.name.eq_ignore_ascii_case(name) {
                        return Ok(item.clone());
                    }
                }
                // Multiple partial matches
                Err(StartctlError::AmbiguousName {
                    name: name.to_string(),
                    matches: matches.iter().map(|i| i.name.clone()).collect(),
                })
            }
        }
    }

    /// Validate a name for use as a LaunchAgent label and filename.
    /// Prevents path traversal and XML injection by ensuring the name
    /// contains only safe characters.
    fn validate_name(name: &str) -> Result<()> {
        if name.is_empty() {
            return Err(StartctlError::InvalidName {
                name: name.to_string(),
                reason: "Name cannot be empty".to_string(),
            });
        }

        // Check for path traversal attempts
        if name.contains('/') || name.contains('\\') || name.contains("..") {
            return Err(StartctlError::InvalidName {
                name: name.to_string(),
                reason: "Name cannot contain path separators (/, \\) or '..'".to_string(),
            });
        }

        // Check for null bytes
        if name.contains('\0') {
            return Err(StartctlError::InvalidName {
                name: name.to_string(),
                reason: "Name cannot contain null bytes".to_string(),
            });
        }

        // Validate characters: allow alphanumeric, dots, hyphens, underscores
        // This is the standard format for launchd labels (reverse DNS)
        let valid_chars = name.chars().all(|c| {
            c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'
        });

        if !valid_chars {
            return Err(StartctlError::InvalidName {
                name: name.to_string(),
                reason: "Name must contain only alphanumeric characters, dots, hyphens, and underscores".to_string(),
            });
        }

        // Must not start or end with a dot
        if name.starts_with('.') || name.ends_with('.') {
            return Err(StartctlError::InvalidName {
                name: name.to_string(),
                reason: "Name cannot start or end with a dot".to_string(),
            });
        }

        Ok(())
    }

    /// Generate a plist file for a new LaunchAgent using secure serialization.
    /// Uses the plist crate to properly escape all values, preventing XML injection.
    fn generate_plist(
        &self,
        name: &str,
        executable: &Path,
        _scope: ItemScope,
    ) -> Result<Vec<u8>> {
        // Validate the executable exists
        if !executable.exists() {
            return Err(StartctlError::InvalidExecutable {
                path: executable.to_path_buf(),
                reason: "File does not exist".to_string(),
            });
        }

        // Build the plist dictionary using the plist crate for safe serialization
        let mut dict = plist::Dictionary::new();

        // Label (required)
        dict.insert("Label".to_string(), Value::String(name.to_string()));

        // ProgramArguments (required) - array containing the executable
        let program_args = Value::Array(vec![
            Value::String(executable.to_string_lossy().into_owned())
        ]);
        dict.insert("ProgramArguments".to_string(), program_args);

        // RunAtLoad - start when loaded
        dict.insert("RunAtLoad".to_string(), Value::Boolean(true));

        // Serialize to XML plist format
        let mut buffer = Vec::new();
        plist::to_writer_xml(&mut buffer, &dict).map_err(|e| {
            StartctlError::Other(format!("Failed to serialize plist: {}", e))
        })?;

        Ok(buffer)
    }

    /// Write a plist file with secure permissions (0644 for user-readable)
    #[cfg(unix)]
    fn write_plist_secure(path: &Path, content: &[u8]) -> Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        use std::io::Write;

        // Create file with restrictive permissions (owner read/write, group/other read)
        // This prevents TOCTOU race conditions by setting permissions atomically
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o644)
            .open(path)
            .map_err(|e| StartctlError::io("creating plist file", e))?;

        file.write_all(content)
            .map_err(|e| StartctlError::io("writing plist file", e))?;

        file.sync_all()
            .map_err(|e| StartctlError::io("syncing plist file", e))?;

        Ok(())
    }
}

impl Default for MacOSManager {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for MacOSManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacOSManager")
            .field("uid", &self.uid)
            .field("effective_uid", &self.effective_uid)
            .field("home_dir", &self.home_dir)
            .finish()
    }
}

impl StartupManager for MacOSManager {
    fn list(&self, scope: ItemScope) -> Result<Vec<StartupItem>> {
        let mut items = Vec::new();

        for location in self.get_locations() {
            // Filter by scope
            match scope {
                ItemScope::User if location.scope != ItemScope::User => continue,
                ItemScope::System if location.scope != ItemScope::System => continue,
                ItemScope::All | ItemScope::User | ItemScope::System => {}
            }

            items.extend(self.scan_location(&location));
        }

        // Sort by name
        items.sort_by(|a, b| a.name.cmp(&b.name));

        Ok(items)
    }

    fn enable(&self, name: &str) -> Result<()> {
        let item = self.find_item(name)?;

        if item.status == ItemStatus::Enabled {
            return Err(StartctlError::AlreadyInState {
                name: item.name,
                state: "enabled".to_string(),
            });
        }

        if item.location.read_only {
            return Err(StartctlError::ReadOnly {
                name: item.name,
                reason: "System-protected item cannot be modified".to_string(),
            });
        }

        let domain = self.get_domain(&item);

        // Use launchctl enable
        let output = Command::new("launchctl")
            .args(["enable", &format!("{}/{}", domain, item.name)])
            .output()
            .map_err(|e| StartctlError::io("running launchctl", e))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            // Check for permission error
            if stderr.contains("Operation not permitted") || stderr.contains("Permission denied") {
                return Err(StartctlError::permission_denied(
                    format!("enable {}", item.name),
                    "Try running with sudo for system items",
                ));
            }
            return Err(StartctlError::LaunchctlFailed {
                message: stderr.to_string(),
            });
        }

        // Refresh cache so subsequent status checks are accurate
        self.refresh_disabled_items();

        Ok(())
    }

    fn disable(&self, name: &str) -> Result<()> {
        let item = self.find_item(name)?;

        if item.status == ItemStatus::Disabled {
            return Err(StartctlError::AlreadyInState {
                name: item.name,
                state: "disabled".to_string(),
            });
        }

        if item.location.read_only {
            return Err(StartctlError::ReadOnly {
                name: item.name,
                reason: "System-protected item cannot be modified".to_string(),
            });
        }

        let domain = self.get_domain(&item);

        // Use launchctl disable
        let output = Command::new("launchctl")
            .args(["disable", &format!("{}/{}", domain, item.name)])
            .output()
            .map_err(|e| StartctlError::io("running launchctl", e))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("Operation not permitted") || stderr.contains("Permission denied") {
                return Err(StartctlError::permission_denied(
                    format!("disable {}", item.name),
                    "Try running with sudo for system items",
                ));
            }
            return Err(StartctlError::LaunchctlFailed {
                message: stderr.to_string(),
            });
        }

        // Refresh cache so subsequent status checks are accurate
        self.refresh_disabled_items();

        Ok(())
    }

    fn status(&self, name: &str) -> Result<ItemStatus> {
        // Refresh cache to get current status
        self.refresh_disabled_items();
        let item = self.find_item(name)?;
        Ok(item.status)
    }

    fn info(&self, name: &str) -> Result<StartupItem> {
        self.find_item(name)
    }

    fn add(&self, executable: &Path, name: &str, scope: ItemScope) -> Result<()> {
        // VULN-002 FIX: Validate name to prevent path traversal and injection
        Self::validate_name(name)?;

        // Check if item already exists
        if self.find_item(name).is_ok() {
            return Err(StartctlError::Other(format!(
                "A startup item named '{}' already exists",
                name
            )));
        }

        // Canonicalize the executable path to prevent path traversal
        let executable = executable.canonicalize().map_err(|e| {
            StartctlError::InvalidExecutable {
                path: executable.to_path_buf(),
                reason: format!("Cannot resolve path: {}", e),
            }
        })?;

        // Determine the target directory
        let target_dir = match scope {
            ItemScope::User | ItemScope::All => self.home_dir.join("Library/LaunchAgents"),
            ItemScope::System => PathBuf::from("/Library/LaunchAgents"),
        };

        // Ensure directory exists
        if !target_dir.exists() {
            fs::create_dir_all(&target_dir)
                .map_err(|e| StartctlError::io("creating LaunchAgents directory", e))?;
        }

        // VULN-001 FIX: Generate plist using secure serialization (not string formatting)
        let plist_content = self.generate_plist(name, &executable, scope)?;

        // Construct the plist path safely (name is already validated)
        let plist_path = target_dir.join(format!("{}.plist", name));

        // VULN-003 FIX: Write with secure permissions atomically
        Self::write_plist_secure(&plist_path, &plist_content)?;

        // Load the new agent
        let output = Command::new("launchctl")
            .args(["load", plist_path.to_str().unwrap()])
            .output()
            .map_err(|e| StartctlError::io("running launchctl load", e))?;

        if !output.status.success() {
            // Clean up the plist file if load failed
            let _ = fs::remove_file(&plist_path);

            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(StartctlError::LaunchctlFailed {
                message: format!("Failed to load agent: {}", stderr),
            });
        }

        Ok(())
    }

    fn remove(&self, name: &str) -> Result<()> {
        let item = self.find_item(name)?;

        if item.location.read_only {
            return Err(StartctlError::ReadOnly {
                name: item.name,
                reason: "System-protected item cannot be removed".to_string(),
            });
        }

        // First, unload the agent if it's loaded
        let _ = Command::new("launchctl")
            .args(["unload", item.location.path.to_str().unwrap()])
            .output();

        // Remove the plist file
        fs::remove_file(&item.location.path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                StartctlError::permission_denied(
                    format!("remove {}", item.name),
                    "Try running with sudo for system items",
                )
            } else {
                StartctlError::io("removing plist file", e)
            }
        })?;

        Ok(())
    }

    fn can_modify_system(&self) -> bool {
        // Check if we're running as root (effective UID is the process UID)
        self.effective_uid == 0
    }

    fn platform_name(&self) -> &'static str {
        "macOS"
    }
}

/// Get the home directory
mod dirs {
    use std::path::PathBuf;

    pub fn home_dir() -> Option<PathBuf> {
        std::env::var("HOME").ok().map(PathBuf::from)
    }

    /// Get home directory for a specific UID using dscl
    pub fn home_dir_for_uid(uid: u32) -> Option<PathBuf> {
        // Use dscl to lookup the user's home directory
        use std::process::Command;

        // First get the username for this UID
        let output = Command::new("id")
            .args(["-un", &uid.to_string()])
            .output()
            .ok()?;

        if !output.status.success() {
            return None;
        }

        let username = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if username.is_empty() {
            return None;
        }

        // Standard macOS user home directory
        Some(PathBuf::from(format!("/Users/{}", username)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_manager_creation() {
        let manager = MacOSManager::new();
        assert_eq!(manager.platform_name(), "macOS");
    }

    #[test]
    fn test_locations() {
        let manager = MacOSManager::new();
        let locations = manager.get_locations();
        assert!(!locations.is_empty());

        // User LaunchAgents should be first and not require elevation
        assert!(!locations[0].requires_elevation);
        assert_eq!(locations[0].scope, ItemScope::User);
    }

    #[test]
    fn test_domain_generation() {
        let manager = MacOSManager::new();

        let user_item = StartupItem::new(
            "com.test.user",
            ItemStatus::Enabled,
            ItemType::LaunchAgent,
            ItemScope::User,
            ItemLocation::new("test", "/test"),
        );

        let domain = manager.get_domain(&user_item);
        assert!(domain.starts_with("gui/"));
    }

    // Security tests for VULN-002: Path traversal prevention
    #[test]
    fn test_validate_name_valid() {
        // Valid names should pass
        assert!(MacOSManager::validate_name("com.example.app").is_ok());
        assert!(MacOSManager::validate_name("my-app").is_ok());
        assert!(MacOSManager::validate_name("my_app_v2").is_ok());
        assert!(MacOSManager::validate_name("App123").is_ok());
    }

    #[test]
    fn test_validate_name_path_traversal() {
        // Path traversal attempts should fail
        assert!(MacOSManager::validate_name("../../../tmp/evil").is_err());
        assert!(MacOSManager::validate_name("..").is_err());
        assert!(MacOSManager::validate_name("foo/bar").is_err());
        assert!(MacOSManager::validate_name("foo\\bar").is_err());
        assert!(MacOSManager::validate_name("/etc/passwd").is_err());
    }

    #[test]
    fn test_validate_name_injection() {
        // XML/special character injection attempts should fail
        assert!(MacOSManager::validate_name("hello</string><key>Evil").is_err());
        assert!(MacOSManager::validate_name("name\0with\0nulls").is_err());
        assert!(MacOSManager::validate_name("name with spaces").is_err());
        assert!(MacOSManager::validate_name("<script>alert(1)</script>").is_err());
    }

    #[test]
    fn test_validate_name_edge_cases() {
        // Edge cases
        assert!(MacOSManager::validate_name("").is_err());
        assert!(MacOSManager::validate_name(".hidden").is_err());
        assert!(MacOSManager::validate_name("trailing.").is_err());
    }
}

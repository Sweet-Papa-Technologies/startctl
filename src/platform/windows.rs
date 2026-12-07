//! Windows startup manager implementation
//!
//! This module handles Windows-specific startup items including:
//! - Registry Run keys (HKCU and HKLM, including RunOnce and Wow6432Node)
//! - Startup folders (user and common)
//! - Scheduled Tasks (via planif crate)
//! - Windows Services (auto-start)
//!
//! The implementation uses a backup-based enable/disable pattern similar to
//! Sysinternals Autoruns, allowing non-destructive toggling of startup items.

use crate::error::{Result, StartctlError};
use crate::manager::StartupManager;
use crate::types::{ItemScope, ItemStatus, StartupItem};
#[cfg(windows)]
use crate::types::{ItemLocation, ItemType};
use std::path::Path;

// ============================================================================
// Stub implementation for non-Windows platforms
// ============================================================================

#[cfg(not(windows))]
pub struct WindowsManager;

#[cfg(not(windows))]
impl WindowsManager {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl Default for WindowsManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(windows))]
impl StartupManager for WindowsManager {
    fn list(&self, _scope: ItemScope) -> Result<Vec<StartupItem>> {
        Err(StartctlError::UnsupportedPlatform {
            operation: "list (Windows implementation not available on this platform)".to_string(),
        })
    }

    fn enable(&self, name: &str) -> Result<()> {
        Err(StartctlError::UnsupportedPlatform {
            operation: format!(
                "enable '{}' (Windows implementation not available on this platform)",
                name
            ),
        })
    }

    fn disable(&self, name: &str) -> Result<()> {
        Err(StartctlError::UnsupportedPlatform {
            operation: format!(
                "disable '{}' (Windows implementation not available on this platform)",
                name
            ),
        })
    }

    fn status(&self, name: &str) -> Result<ItemStatus> {
        Err(StartctlError::UnsupportedPlatform {
            operation: format!(
                "status '{}' (Windows implementation not available on this platform)",
                name
            ),
        })
    }

    fn info(&self, name: &str) -> Result<StartupItem> {
        Err(StartctlError::UnsupportedPlatform {
            operation: format!(
                "info '{}' (Windows implementation not available on this platform)",
                name
            ),
        })
    }

    fn add(&self, _executable: &Path, name: &str, _scope: ItemScope) -> Result<()> {
        Err(StartctlError::UnsupportedPlatform {
            operation: format!(
                "add '{}' (Windows implementation not available on this platform)",
                name
            ),
        })
    }

    fn remove(&self, name: &str) -> Result<()> {
        Err(StartctlError::UnsupportedPlatform {
            operation: format!(
                "remove '{}' (Windows implementation not available on this platform)",
                name
            ),
        })
    }

    fn can_modify_system(&self) -> bool {
        false
    }

    fn platform_name(&self) -> &'static str {
        "Windows"
    }
}

// ============================================================================
// Full Windows implementation
// ============================================================================

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use crate::types::{ItemDetails, RegistryDetails, ServiceDetails};
    use crate::user_target::{
        expand_env_vars, profile_list_key, user_hive_path, user_startup_folder, validate_user_sid,
        UserTarget,
    };
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use winreg::enums::*;
    use winreg::RegKey;

    // Registry key paths
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_ONCE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
    const WOW6432_RUN_KEY: &str = r"Software\Wow6432Node\Microsoft\Windows\CurrentVersion\Run";
    const WOW6432_RUN_ONCE_KEY: &str =
        r"Software\Wow6432Node\Microsoft\Windows\CurrentVersion\RunOnce";

    // Backup key suffix for disabled items (like Autoruns)
    const DISABLED_SUFFIX: &str = "-AutorunsDisabled";

    // Service registry path
    const SERVICES_KEY: &str = r"SYSTEM\CurrentControlSet\Services";

    /// Startup folder location info
    struct StartupFolderLocation {
        path: PathBuf,
        scope: ItemScope,
        requires_elevation: bool,
        description: &'static str,
    }

    /// Registry location info for scanning
    struct RegistryLocation {
        /// "HKCU" or "HKLM"; see `WindowsManager::hive` for what "HKCU" means
        hive_name: &'static str,
        key_path: &'static str,
        scope: ItemScope,
        requires_elevation: bool,
        is_run_once: bool,
        is_wow64: bool,
    }

    /// The user startctl acts for (`--user-sid`), resolved
    struct TargetUser {
        sid: String,
        profile_dir: PathBuf,
    }

    /// Windows startup manager
    pub struct WindowsManager {
        /// Whether running with administrator privileges
        is_elevated: bool,
        /// Cache of items for quick lookup
        item_cache: RefCell<HashMap<String, StartupItem>>,
        /// User whose items "HKCU" and the user Startup folder mean; None for
        /// the calling user's own HKCU and %APPDATA%
        target: Option<TargetUser>,
    }

    impl WindowsManager {
        /// Create a new Windows startup manager for the calling user
        pub fn new() -> Self {
            Self {
                is_elevated: is_elevated(),
                item_cache: RefCell::new(HashMap::new()),
                target: None,
            }
        }

        /// Create a manager that acts for another user (`--user-sid`).
        ///
        /// Run as SYSTEM, HKCU and %APPDATA% are SYSTEM's own, so a service
        /// acting for a signed-in user names that user by SID. Their hive must
        /// be loaded (they are signed in); it is never loaded here.
        pub fn for_user(target: UserTarget) -> Result<Self> {
            validate_user_sid(&target.sid)?;

            if RegKey::predef(HKEY_USERS).open_subkey(&target.sid).is_err() {
                return Err(StartctlError::ConfigError {
                    message: format!(
                        "the registry of user {} is not loaded (is the user signed in?)",
                        target.sid
                    ),
                });
            }

            let profile_dir = match target.profile_dir {
                Some(dir) => dir,
                None => profile_dir_for_sid(&target.sid)?,
            };

            Ok(Self {
                is_elevated: is_elevated(),
                item_cache: RefCell::new(HashMap::new()),
                target: Some(TargetUser {
                    sid: target.sid,
                    profile_dir,
                }),
            })
        }

        /// Root key for a hive name used in item details ("HKCU" or "HKLM").
        ///
        /// With a target user, "HKCU" is HKEY_USERS (see `subkey`).
        fn hive(&self, hive_name: &str) -> RegKey {
            match (hive_name, &self.target) {
                ("HKCU", Some(_)) => RegKey::predef(HKEY_USERS),
                ("HKCU", None) => RegKey::predef(HKEY_CURRENT_USER),
                _ => RegKey::predef(HKEY_LOCAL_MACHINE),
            }
        }

        /// Path below `hive(hive_name)` of `key_path`: `<SID>\<key_path>` for
        /// the target user's "HKCU", otherwise `key_path` itself.
        fn subkey(&self, hive_name: &str, key_path: &str) -> String {
            match (hive_name, &self.target) {
                ("HKCU", Some(t)) => user_hive_path(&t.sid, key_path),
                _ => key_path.to_string(),
            }
        }

        /// Get all registry locations to scan
        fn get_registry_locations(&self) -> Vec<RegistryLocation> {
            vec![
                // User Run keys (HKCU) - no elevation needed
                RegistryLocation {
                    hive_name: "HKCU",
                    key_path: RUN_KEY,
                    scope: ItemScope::User,
                    requires_elevation: false,
                    is_run_once: false,
                    is_wow64: false,
                },
                RegistryLocation {
                    hive_name: "HKCU",
                    key_path: RUN_ONCE_KEY,
                    scope: ItemScope::User,
                    requires_elevation: false,
                    is_run_once: true,
                    is_wow64: false,
                },
                // User 32-bit Run keys (WOW6432Node)
                RegistryLocation {
                    hive_name: "HKCU",
                    key_path: WOW6432_RUN_KEY,
                    scope: ItemScope::User,
                    requires_elevation: false,
                    is_run_once: false,
                    is_wow64: true,
                },
                RegistryLocation {
                    hive_name: "HKCU",
                    key_path: WOW6432_RUN_ONCE_KEY,
                    scope: ItemScope::User,
                    requires_elevation: false,
                    is_run_once: true,
                    is_wow64: true,
                },
                // System Run keys (HKLM) - need elevation to modify
                RegistryLocation {
                    hive_name: "HKLM",
                    key_path: RUN_KEY,
                    scope: ItemScope::System,
                    requires_elevation: true,
                    is_run_once: false,
                    is_wow64: false,
                },
                RegistryLocation {
                    hive_name: "HKLM",
                    key_path: RUN_ONCE_KEY,
                    scope: ItemScope::System,
                    requires_elevation: true,
                    is_run_once: true,
                    is_wow64: false,
                },
                // System 32-bit Run keys (WOW6432Node)
                RegistryLocation {
                    hive_name: "HKLM",
                    key_path: WOW6432_RUN_KEY,
                    scope: ItemScope::System,
                    requires_elevation: true,
                    is_run_once: false,
                    is_wow64: true,
                },
                RegistryLocation {
                    hive_name: "HKLM",
                    key_path: WOW6432_RUN_ONCE_KEY,
                    scope: ItemScope::System,
                    requires_elevation: true,
                    is_run_once: true,
                    is_wow64: true,
                },
            ]
        }

        /// Get startup folder locations
        fn get_startup_folder_locations(&self) -> Vec<StartupFolderLocation> {
            let mut locations = Vec::new();

            // User startup folder: %APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup,
            // or the target user's (SYSTEM's %APPDATA% is not theirs)
            let user_startup = match &self.target {
                Some(t) => Some(user_startup_folder(&t.profile_dir)),
                None => std::env::var_os("APPDATA").map(|appdata| {
                    PathBuf::from(appdata)
                        .join("Microsoft")
                        .join("Windows")
                        .join("Start Menu")
                        .join("Programs")
                        .join("Startup")
                }),
            };
            if let Some(user_startup) = user_startup {
                locations.push(StartupFolderLocation {
                    path: user_startup,
                    scope: ItemScope::User,
                    requires_elevation: false,
                    description: "User Startup Folder",
                });
            }

            // Common startup folder: %ProgramData%\Microsoft\Windows\Start Menu\Programs\Startup
            if let Some(programdata) = std::env::var_os("ProgramData") {
                let common_startup = PathBuf::from(programdata)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
                    .join("Startup");
                locations.push(StartupFolderLocation {
                    path: common_startup,
                    scope: ItemScope::System,
                    requires_elevation: true,
                    description: "Common Startup Folder",
                });
            }

            locations
        }

        /// Scan registry for startup items
        fn scan_registry(&self, scope: ItemScope) -> Vec<StartupItem> {
            let mut items = Vec::new();
            let debug = std::env::var("STARTCTL_DEBUG").is_ok();

            for location in self.get_registry_locations() {
                // Filter by scope
                if !scope_matches(scope, location.scope) {
                    continue;
                }

                if debug {
                    eprintln!("DEBUG: Scanning registry {}\\{}", location.hive_name, location.key_path);
                }

                // Scan enabled items
                let enabled = self.scan_registry_key(&location, false);
                if debug && !enabled.is_empty() {
                    eprintln!("DEBUG:   Found {} enabled items", enabled.len());
                }
                items.extend(enabled);

                // Also scan disabled (backup) keys
                let disabled = self.scan_registry_key(&location, true);
                if debug && !disabled.is_empty() {
                    eprintln!("DEBUG:   Found {} disabled items", disabled.len());
                }
                items.extend(disabled);
            }

            items
        }

        /// Scan a specific registry key for startup items
        fn scan_registry_key(
            &self,
            location: &RegistryLocation,
            scan_disabled: bool,
        ) -> Vec<StartupItem> {
            let mut items = Vec::new();

            let key_path = if scan_disabled {
                format!("{}{}", location.key_path, DISABLED_SUFFIX)
            } else {
                location.key_path.to_string()
            };

            let hkey = self.hive(location.hive_name);
            let run_key = match hkey.open_subkey(self.subkey(location.hive_name, &key_path)) {
                Ok(k) => k,
                Err(_) => return items, // Key doesn't exist, which is fine
            };

            for result in run_key.enum_values() {
                let (name, value) = match result {
                    Ok(v) => v,
                    Err(_) => continue,
                };

                // Skip empty names
                if name.is_empty() {
                    continue;
                }

                // Extract string value
                let value_data = match extract_reg_string(&value) {
                    Some(s) => s,
                    None => continue,
                };

                // Parse command line to extract executable and arguments
                let (executable, arguments) = parse_windows_command_line(&value_data);

                // Build description
                let mut description = format!("{}\\{}", location.hive_name, location.key_path);
                if location.is_run_once {
                    description.push_str(" (RunOnce)");
                }
                if location.is_wow64 {
                    description.push_str(" (32-bit)");
                }
                if scan_disabled {
                    description.push_str(" [Disabled]");
                }

                let item_location = ItemLocation {
                    description,
                    path: PathBuf::from(format!("{}\\{}", location.hive_name, key_path)),
                    requires_elevation: location.requires_elevation,
                    read_only: false,
                };

                let status = if scan_disabled {
                    ItemStatus::Disabled
                } else {
                    ItemStatus::Enabled
                };

                let mut item = StartupItem::new(
                    name.clone(),
                    status,
                    ItemType::RegistryRun,
                    location.scope,
                    item_location,
                );

                item.executable = executable.map(PathBuf::from);
                item.arguments = arguments;
                item.details = Some(ItemDetails::Registry(RegistryDetails {
                    hive: location.hive_name.to_string(),
                    key_path: location.key_path.to_string(),
                    value_name: name,
                    value_data,
                }));

                items.push(item);
            }

            items
        }

        /// Scan startup folders for shortcut files
        fn scan_startup_folders(&self, scope: ItemScope) -> Vec<StartupItem> {
            let mut items = Vec::new();
            let debug = std::env::var("STARTCTL_DEBUG").is_ok();

            for location in self.get_startup_folder_locations() {
                if !scope_matches(scope, location.scope) {
                    continue;
                }

                if debug {
                    eprintln!("DEBUG: Checking startup folder: {}", location.path.display());
                }

                if !location.path.exists() {
                    if debug {
                        eprintln!("DEBUG:   Folder does not exist");
                    }
                    continue;
                }

                let entries = match fs::read_dir(&location.path) {
                    Ok(e) => e,
                    Err(e) => {
                        if debug {
                            eprintln!("DEBUG:   Failed to read folder: {}", e);
                        }
                        continue;
                    }
                };

                for entry in entries.filter_map(|e| e.ok()) {
                    let path = entry.path();
                    let file_name = match path.file_name().and_then(|n| n.to_str()) {
                        Some(n) => n.to_string(),
                        None => continue,
                    };

                    // Check if it's a .lnk file (or .disabled extension for disabled items)
                    let (is_disabled, effective_name) = if file_name.ends_with(".lnk.disabled") {
                        (true, file_name.trim_end_matches(".disabled").to_string())
                    } else if file_name.ends_with(".lnk") {
                        (false, file_name.clone())
                    } else {
                        // Not a shortcut, but include other executables
                        if path.extension().is_some_and(|e| {
                            e.eq_ignore_ascii_case("exe")
                                || e.eq_ignore_ascii_case("bat")
                                || e.eq_ignore_ascii_case("cmd")
                        }) {
                            (false, file_name.clone())
                        } else if file_name.ends_with(".disabled") {
                            // Check if original was executable
                            let original = file_name.trim_end_matches(".disabled");
                            let ext = Path::new(original)
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("");
                            if ext.eq_ignore_ascii_case("exe")
                                || ext.eq_ignore_ascii_case("bat")
                                || ext.eq_ignore_ascii_case("cmd")
                            {
                                (true, original.to_string())
                            } else {
                                continue;
                            }
                        } else {
                            continue;
                        }
                    };

                    // Use filename without extension as the name
                    let name = Path::new(&effective_name)
                        .file_stem()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&file_name)
                        .to_string();

                    let mut description = location.description.to_string();
                    if is_disabled {
                        description.push_str(" [Disabled]");
                    }

                    let item_location = ItemLocation {
                        description,
                        path: path.clone(),
                        requires_elevation: location.requires_elevation,
                        read_only: false,
                    };

                    let status = if is_disabled {
                        ItemStatus::Disabled
                    } else {
                        ItemStatus::Enabled
                    };

                    let mut item = StartupItem::new(
                        name,
                        status,
                        ItemType::StartupFolder,
                        location.scope,
                        item_location,
                    );

                    // For .lnk files, try to resolve the target
                    // Note: Full .lnk parsing requires COM interfaces; simplified here
                    if effective_name.ends_with(".lnk") {
                        // Store the shortcut path; full resolution would need IShellLink COM
                        item.executable = Some(path.clone());
                        item.label = Some(format!("Shortcut: {}", effective_name));
                    } else {
                        item.executable = Some(path.clone());
                    }

                    items.push(item);
                }
            }

            items
        }

        /// Scan scheduled tasks for startup tasks
        fn scan_scheduled_tasks(&self, scope: ItemScope) -> Vec<StartupItem> {
            let mut items = Vec::new();
            let debug = std::env::var("STARTCTL_DEBUG").is_ok();

            if debug {
                eprintln!("DEBUG: Scanning scheduled tasks...");
            }

            // Use catch_unwind to prevent panics in COM code from crashing the program
            if debug {
                eprintln!("DEBUG:   About to call enumerate_startup_tasks...");
            }

            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.enumerate_startup_tasks()
            }));

            if debug {
                eprintln!("DEBUG:   catch_unwind completed, processing result...");
            }

            match result {
                Ok(Ok(tasks)) => {
                    if debug {
                        eprintln!("DEBUG:   enumerate_startup_tasks returned {} tasks", tasks.len());
                    }
                    for (i, task) in tasks.into_iter().enumerate() {
                        if debug && i % 10 == 0 {
                            eprintln!("DEBUG:   Processing task {}", i);
                        }
                        if scope_matches(scope, task.scope) {
                            items.push(task);
                        }
                    }
                    if debug {
                        eprintln!("DEBUG:   Done processing tasks, {} items matched scope", items.len());
                    }
                }
                Ok(Err(e)) => {
                    // Log but don't fail - Task Scheduler might not be available
                    if debug {
                        eprintln!("DEBUG:   Could not enumerate scheduled tasks: {}", e);
                    }
                }
                Err(panic_info) => {
                    if debug {
                        eprintln!("DEBUG:   Panic in scheduled tasks scanning: {:?}", panic_info);
                    }
                }
            }

            if debug {
                eprintln!("DEBUG:   Returning {} scheduled task items", items.len());
            }
            items
        }

        /// Enumerate scheduled tasks with startup triggers using windows-rs COM API
        fn enumerate_startup_tasks(&self) -> Result<Vec<StartupItem>> {
            use windows::core::BSTR;
            use windows::Win32::System::Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize,
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
            };
            use windows::Win32::System::TaskScheduler::{
                ITaskService, TaskScheduler,
            };
            use windows::Win32::System::Variant::VARIANT;

            let debug = std::env::var("STARTCTL_DEBUG").is_ok();
            let mut items = Vec::new();

            unsafe {
                if debug {
                    eprintln!("DEBUG:   Initializing COM...");
                }
                // Initialize COM
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

                // Use a nested scope to ensure all COM objects are dropped before CoUninitialize
                let scan_result: Result<()> = (|| {
                    if debug {
                        eprintln!("DEBUG:   Creating TaskScheduler instance...");
                    }
                    // Create TaskScheduler instance
                    let task_service: ITaskService = CoCreateInstance(
                        &TaskScheduler,
                        None,
                        CLSCTX_INPROC_SERVER,
                    ).map_err(|e| StartctlError::Other(format!(
                        "Failed to create TaskScheduler: {}", e
                    )))?;

                    if debug {
                        eprintln!("DEBUG:   Connecting to Task Scheduler...");
                    }
                    // Connect to local task scheduler (empty VARIANT = local connection)
                    let empty_var = VARIANT::default();
                    task_service.Connect(
                        &empty_var,
                        &empty_var,
                        &empty_var,
                        &empty_var,
                    ).map_err(|e| StartctlError::Other(format!(
                        "Failed to connect to Task Scheduler: {}", e
                    )))?;

                    if debug {
                        eprintln!("DEBUG:   Getting root folder...");
                    }
                    // Get root folder
                    let root_path = BSTR::from("\\");
                    let root_folder = task_service.GetFolder(&root_path)
                        .map_err(|e| StartctlError::Other(format!(
                            "Failed to get root folder: {}", e
                        )))?;

                    if debug {
                        eprintln!("DEBUG:   Scanning task folders recursively...");
                    }
                    // Recursively scan folders
                    self.scan_task_folder_com(&root_folder, "\\", &mut items);

                    if debug {
                        eprintln!("DEBUG:   Done scanning, found {} startup tasks", items.len());
                        let _ = std::io::Write::flush(&mut std::io::stderr());
                    }

                    Ok(())
                    // COM objects (task_service, root_folder) are dropped here
                })();

                if debug {
                    eprintln!("DEBUG:   COM objects dropped, calling CoUninitialize...");
                    let _ = std::io::Write::flush(&mut std::io::stderr());
                }

                CoUninitialize();

                if debug {
                    eprintln!("DEBUG:   CoUninitialize completed");
                    let _ = std::io::Write::flush(&mut std::io::stderr());
                }

                // Propagate any error from the scan
                scan_result?;
            }

            if debug {
                eprintln!("DEBUG:   Returning {} startup tasks", items.len());
                let _ = std::io::Write::flush(&mut std::io::stderr());
            }
            Ok(items)
        }

        /// Recursively scan a task folder using COM interfaces
        fn scan_task_folder_com(
            &self,
            folder: &windows::Win32::System::TaskScheduler::ITaskFolder,
            path: &str,
            items: &mut Vec<StartupItem>,
        ) {
            use windows::core::Interface;
            use windows::Win32::System::TaskScheduler::{
                TASK_STATE_DISABLED, TASK_STATE_READY, TASK_STATE_RUNNING,
                TASK_TRIGGER_BOOT, TASK_TRIGGER_LOGON, TASK_TRIGGER_SESSION_STATE_CHANGE,
                TASK_ACTION_EXEC, TASK_TRIGGER_TYPE2, TASK_ACTION_TYPE,
                IRegisteredTask, ITaskFolder,
            };
            use windows::Win32::System::Variant::VARIANT;

            unsafe {
                // Get tasks in this folder (0 = exclude hidden, 1 = include hidden)
                if let Ok(tasks) = folder.GetTasks(0) {
                    let count = tasks.Count().unwrap_or(0);
                    for i in 1..=count {
                        let index_var = VARIANT::from(i);
                        if let Ok(task) = tasks.get_Item(&index_var) {
                            let task: IRegisteredTask = task;
                            // Get task name
                            let name = task.Name()
                                .map(|s| s.to_string())
                                .unwrap_or_else(|_| "Unknown".to_string());

                            let full_path = if path == "\\" {
                                format!("\\{}", name)
                            } else {
                                format!("{}\\{}", path, name)
                            };

                            // Get task definition to check triggers
                            let definition = match task.Definition() {
                                Ok(def) => def,
                                Err(_) => continue,
                            };

                            // Check if task has startup triggers (boot, logon, session state)
                            let has_startup_trigger = if let Ok(triggers) = definition.Triggers() {
                                let mut trigger_count = 0i32;
                                let _ = triggers.Count(&mut trigger_count);
                                let mut found = false;
                                for j in 1..=trigger_count {
                                    if let Ok(trigger) = triggers.get_Item(j) {
                                        let mut trigger_type = TASK_TRIGGER_TYPE2::default();
                                        if trigger.Type(&mut trigger_type).is_ok() {
                                            if trigger_type == TASK_TRIGGER_BOOT
                                                || trigger_type == TASK_TRIGGER_LOGON
                                                || trigger_type == TASK_TRIGGER_SESSION_STATE_CHANGE
                                            {
                                                found = true;
                                                break;
                                            }
                                        }
                                    }
                                }
                                found
                            } else {
                                false
                            };

                            if !has_startup_trigger {
                                continue;
                            }

                            // Get task state
                            let status = match task.State() {
                                Ok(state) if state == TASK_STATE_DISABLED => ItemStatus::Disabled,
                                Ok(state) if state == TASK_STATE_READY || state == TASK_STATE_RUNNING => {
                                    ItemStatus::Enabled
                                }
                                _ => ItemStatus::Unknown,
                            };

                            // Get executable from actions
                            let (executable, arguments): (Option<String>, Option<Vec<String>>) = if let Ok(actions) = definition.Actions() {
                                let mut action_count = 0i32;
                                let _ = actions.Count(&mut action_count);
                                if action_count > 0 {
                                    if let Ok(action) = actions.get_Item(1) {
                                        let mut action_type = TASK_ACTION_TYPE::default();
                                        let action_type_ok = action.Type(&mut action_type).is_ok();
                                        if action_type_ok && action_type == TASK_ACTION_EXEC {
                                            // Cast to IExecAction
                                            if let Ok(exec_action) = action.cast::<windows::Win32::System::TaskScheduler::IExecAction>() {
                                                let mut path_bstr = windows::core::BSTR::default();
                                                let exe = if exec_action.Path(&mut path_bstr).is_ok() && !path_bstr.is_empty() {
                                                    Some(path_bstr.to_string())
                                                } else {
                                                    None
                                                };
                                                let mut args_bstr = windows::core::BSTR::default();
                                                let args = if exec_action.Arguments(&mut args_bstr).is_ok() && !args_bstr.is_empty() {
                                                    let arg_str = args_bstr.to_string();
                                                    Some(shell_words::split(&arg_str)
                                                        .unwrap_or_else(|_| vec![arg_str]))
                                                } else {
                                                    None
                                                };
                                                (exe, args)
                                            } else {
                                                (None, None)
                                            }
                                        } else {
                                            (None, None)
                                        }
                                    } else {
                                        (None, None)
                                    }
                                } else {
                                    (None, None)
                                }
                            } else {
                                (None, None)
                            };

                            // Determine scope (Microsoft tasks are system-level)
                            let scope = if full_path.contains("\\Microsoft\\") {
                                ItemScope::System
                            } else {
                                ItemScope::User
                            };

                            let item_location = ItemLocation {
                                description: format!("Task Scheduler: {}", path),
                                path: PathBuf::from(&full_path),
                                requires_elevation: scope == ItemScope::System,
                                read_only: false,
                            };

                            let mut item = StartupItem::new(
                                name,
                                status,
                                ItemType::ScheduledTask,
                                scope,
                                item_location,
                            );

                            item.executable = executable.map(PathBuf::from);
                            item.arguments = arguments;

                            items.push(item);
                        }
                    }
                }

                // Recursively scan subfolders
                if let Ok(subfolders) = folder.GetFolders(0) {
                    let count = subfolders.Count().unwrap_or(0);
                    for i in 1..=count {
                        let index_var = VARIANT::from(i);
                        if let Ok(subfolder) = subfolders.get_Item(&index_var) {
                            let subfolder: ITaskFolder = subfolder;
                            let subfolder_name = subfolder.Name()
                                .map(|s| s.to_string())
                                .unwrap_or_default();
                            if !subfolder_name.is_empty() {
                                let subfolder_path = if path == "\\" {
                                    format!("\\{}", subfolder_name)
                                } else {
                                    format!("{}\\{}", path, subfolder_name)
                                };
                                self.scan_task_folder_com(&subfolder, &subfolder_path, items);
                            }
                        }
                    }
                }
            }
        }

        /// Scan Windows services for auto-start services
        fn scan_services(&self, scope: ItemScope) -> Vec<StartupItem> {
            let debug = std::env::var("STARTCTL_DEBUG").is_ok();

            // Only include in System scope
            if !scope_matches(scope, ItemScope::System) {
                if debug {
                    eprintln!("DEBUG: Skipping services scan (scope filter)");
                }
                return Vec::new();
            }

            let mut items = Vec::new();

            // Read from registry - services are system-level
            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            let services_key = match hklm.open_subkey(SERVICES_KEY) {
                Ok(k) => k,
                Err(e) => {
                    if debug {
                        eprintln!("DEBUG: Failed to open services key: {}", e);
                    }
                    return items;
                }
            };

            if debug {
                eprintln!("DEBUG: Scanning services registry key");
            }

            for subkey_name in services_key.enum_keys().filter_map(|r| r.ok()) {
                let service_key = match services_key.open_subkey(&subkey_name) {
                    Ok(k) => k,
                    Err(_) => continue,
                };

                // Check start type (2 = auto-start, 3 = manual, 4 = disabled)
                let start_type: u32 = match service_key.get_value("Start") {
                    Ok(v) => v,
                    Err(_) => continue,
                };

                // Only include auto-start (2) and auto-start delayed (2 with DelayedAutostart=1)
                // Also include disabled services for completeness
                let (is_auto_start, is_disabled) = match start_type {
                    0 => (true, false),  // Boot
                    1 => (true, false),  // System
                    2 => (true, false),  // Automatic
                    4 => (false, true),  // Disabled
                    _ => continue,       // Manual (3) or unknown - skip
                };

                if !is_auto_start && !is_disabled {
                    continue;
                }

                // Get service details
                let display_name: String = service_key
                    .get_value("DisplayName")
                    .unwrap_or_else(|_| subkey_name.clone());
                let image_path: String = service_key
                    .get_value("ImagePath")
                    .unwrap_or_default();

                // Parse the image path
                let (executable, arguments) = parse_windows_command_line(&image_path);

                let item_location = ItemLocation {
                    description: "Windows Service".to_string(),
                    path: PathBuf::from(format!("{}\\{}", SERVICES_KEY, subkey_name)),
                    requires_elevation: true,
                    read_only: false,
                };

                let status = if is_disabled {
                    ItemStatus::Disabled
                } else {
                    ItemStatus::Enabled
                };

                let start_type_str = match start_type {
                    0 => "Boot",
                    1 => "System",
                    2 => "Automatic",
                    3 => "Manual",
                    4 => "Disabled",
                    _ => "Unknown",
                };

                let mut item = StartupItem::new(
                    subkey_name.clone(),
                    status,
                    ItemType::Service,
                    ItemScope::System,
                    item_location,
                );

                item.executable = executable.map(PathBuf::from);
                item.arguments = arguments;
                item.label = Some(display_name.clone());
                item.details = Some(ItemDetails::Service(ServiceDetails {
                    service_name: subkey_name,
                    display_name: Some(display_name),
                    start_type: start_type_str.to_string(),
                    current_state: None, // Would require SC API to get
                }));

                items.push(item);
            }

            items
        }

        /// Find an item by name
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
                    Err(StartctlError::AmbiguousName {
                        name: name.to_string(),
                        matches: matches.iter().map(|i| i.name.clone()).collect(),
                    })
                }
            }
        }

        /// Enable a registry run item
        fn enable_registry_item(&self, item: &StartupItem) -> Result<()> {
            let details = match &item.details {
                Some(ItemDetails::Registry(d)) => d,
                _ => {
                    return Err(StartctlError::Other(
                        "Invalid item details for registry item".to_string(),
                    ))
                }
            };

            // Check elevation
            if item.requires_elevation() && !self.is_elevated {
                return Err(StartctlError::permission_denied(
                    format!("enable '{}'", item.name),
                    "Run as Administrator to modify system startup items",
                ));
            }

            let hkey = self.hive(&details.hive);
            let run_path = self.subkey(&details.hive, &details.key_path);

            // Move from disabled key back to enabled key
            let disabled_path = self.subkey(
                &details.hive,
                &format!("{}{}", details.key_path, DISABLED_SUFFIX),
            );

            // Read from disabled key
            let disabled_key = hkey.open_subkey(&disabled_path).map_err(|e| {
                StartctlError::Other(format!("Failed to open disabled key: {}", e))
            })?;

            let value: String = disabled_key
                .get_value(&details.value_name)
                .map_err(|e| StartctlError::Other(format!("Failed to read value: {}", e)))?;

            // Write to enabled key
            let enabled_key = hkey
                .open_subkey_with_flags(&run_path, KEY_SET_VALUE)
                .map_err(|e| StartctlError::Other(format!("Failed to open run key: {}", e)))?;

            enabled_key
                .set_value(&details.value_name, &value)
                .map_err(|e| StartctlError::Other(format!("Failed to write value: {}", e)))?;

            // Delete from disabled key
            let disabled_key_write = hkey
                .open_subkey_with_flags(&disabled_path, KEY_SET_VALUE)
                .map_err(|e| StartctlError::Other(format!("Failed to open disabled key: {}", e)))?;

            disabled_key_write
                .delete_value(&details.value_name)
                .map_err(|e| StartctlError::Other(format!("Failed to delete disabled value: {}", e)))?;

            Ok(())
        }

        /// Disable a registry run item
        fn disable_registry_item(&self, item: &StartupItem) -> Result<()> {
            let details = match &item.details {
                Some(ItemDetails::Registry(d)) => d,
                _ => {
                    return Err(StartctlError::Other(
                        "Invalid item details for registry item".to_string(),
                    ))
                }
            };

            // Check elevation
            if item.requires_elevation() && !self.is_elevated {
                return Err(StartctlError::permission_denied(
                    format!("disable '{}'", item.name),
                    "Run as Administrator to modify system startup items",
                ));
            }

            let hkey = self.hive(&details.hive);
            let run_path = self.subkey(&details.hive, &details.key_path);

            // Move to disabled key (create if needed)
            let disabled_path = self.subkey(
                &details.hive,
                &format!("{}{}", details.key_path, DISABLED_SUFFIX),
            );

            // Create disabled key if it doesn't exist
            let (disabled_key, _) = hkey
                .create_subkey(&disabled_path)
                .map_err(|e| StartctlError::Other(format!("Failed to create disabled key: {}", e)))?;

            // Copy value to disabled key
            disabled_key
                .set_value(&details.value_name, &details.value_data)
                .map_err(|e| StartctlError::Other(format!("Failed to write disabled value: {}", e)))?;

            // Delete from enabled key
            let enabled_key = hkey
                .open_subkey_with_flags(&run_path, KEY_SET_VALUE)
                .map_err(|e| StartctlError::Other(format!("Failed to open run key: {}", e)))?;

            enabled_key
                .delete_value(&details.value_name)
                .map_err(|e| StartctlError::Other(format!("Failed to delete value: {}", e)))?;

            Ok(())
        }

        /// Enable a startup folder item
        fn enable_startup_folder_item(&self, item: &StartupItem) -> Result<()> {
            // Check elevation
            if item.requires_elevation() && !self.is_elevated {
                return Err(StartctlError::permission_denied(
                    format!("enable '{}'", item.name),
                    "Run as Administrator to modify system startup items",
                ));
            }

            // Rename from .disabled extension
            let current_path = &item.location.path;
            let current_name = current_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");

            if !current_name.ends_with(".disabled") {
                return Err(StartctlError::AlreadyInState {
                    name: item.name.clone(),
                    state: "enabled".to_string(),
                });
            }

            let new_name = current_name.trim_end_matches(".disabled");
            let new_path = current_path.with_file_name(new_name);

            fs::rename(current_path, &new_path).map_err(|e| {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    StartctlError::permission_denied(
                        format!("enable '{}'", item.name),
                        "Run as Administrator to modify system startup items",
                    )
                } else {
                    StartctlError::io("renaming startup item", e)
                }
            })?;

            Ok(())
        }

        /// Disable a startup folder item
        fn disable_startup_folder_item(&self, item: &StartupItem) -> Result<()> {
            // Check elevation
            if item.requires_elevation() && !self.is_elevated {
                return Err(StartctlError::permission_denied(
                    format!("disable '{}'", item.name),
                    "Run as Administrator to modify system startup items",
                ));
            }

            // Rename to .disabled extension
            let current_path = &item.location.path;
            let current_name = current_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");

            if current_name.ends_with(".disabled") {
                return Err(StartctlError::AlreadyInState {
                    name: item.name.clone(),
                    state: "disabled".to_string(),
                });
            }

            let new_name = format!("{}.disabled", current_name);
            let new_path = current_path.with_file_name(new_name);

            fs::rename(current_path, &new_path).map_err(|e| {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    StartctlError::permission_denied(
                        format!("disable '{}'", item.name),
                        "Run as Administrator to modify system startup items",
                    )
                } else {
                    StartctlError::io("renaming startup item", e)
                }
            })?;

            Ok(())
        }

        /// Enable a scheduled task using windows-rs COM API
        fn enable_scheduled_task(&self, item: &StartupItem) -> Result<()> {
            self.set_scheduled_task_enabled(item, true)
        }

        /// Disable a scheduled task using windows-rs COM API
        fn disable_scheduled_task(&self, item: &StartupItem) -> Result<()> {
            self.set_scheduled_task_enabled(item, false)
        }

        /// Set the enabled state of a scheduled task
        fn set_scheduled_task_enabled(&self, item: &StartupItem, enabled: bool) -> Result<()> {
            use windows::core::BSTR;
            use windows::Win32::Foundation::VARIANT_BOOL;
            use windows::Win32::System::Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize,
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
            };
            use windows::Win32::System::TaskScheduler::{ITaskService, TaskScheduler};
            use windows::Win32::System::Variant::VARIANT;

            // Check elevation for system tasks
            if item.requires_elevation() && !self.is_elevated {
                let action = if enabled { "enable" } else { "disable" };
                return Err(StartctlError::permission_denied(
                    format!("{} '{}'", action, item.name),
                    "Run as Administrator to modify system scheduled tasks",
                ));
            }

            // Get the task path from location
            let task_path = item.location.path.to_string_lossy();
            let (folder_path, task_name) = parse_task_path(&task_path);

            unsafe {
                // Initialize COM
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

                let result = (|| -> Result<()> {
                    // Create TaskScheduler instance
                    let task_service: ITaskService = CoCreateInstance(
                        &TaskScheduler,
                        None,
                        CLSCTX_INPROC_SERVER,
                    )
                    .map_err(|e| StartctlError::Other(format!(
                        "Failed to create TaskScheduler: {}",
                        e
                    )))?;

                    // Connect to local task scheduler (empty VARIANT = local connection)
                    let empty_var = VARIANT::default();
                    task_service.Connect(
                        &empty_var,
                        &empty_var,
                        &empty_var,
                        &empty_var,
                    )
                    .map_err(|e| StartctlError::Other(format!(
                        "Failed to connect to Task Scheduler: {}",
                        e
                    )))?;

                    // Get the folder
                    let folder = task_service.GetFolder(&BSTR::from(folder_path.as_str()))
                        .map_err(|e| StartctlError::Other(format!(
                            "Failed to get task folder '{}': {}",
                            folder_path, e
                        )))?;

                    // Get the task
                    let task = folder.GetTask(&BSTR::from(task_name.as_str()))
                        .map_err(|_| StartctlError::ItemNotFound {
                            name: item.name.clone(),
                        })?;

                    // Set enabled state
                    let enabled_val = if enabled { VARIANT_BOOL(-1) } else { VARIANT_BOOL(0) };
                    task.SetEnabled(enabled_val)
                        .map_err(|e| {
                            let action = if enabled { "enable" } else { "disable" };
                            StartctlError::Other(format!("Failed to {} task: {}", action, e))
                        })?;

                    Ok(())
                })();

                CoUninitialize();
                result
            }
        }

        /// Enable a Windows service
        fn enable_service(&self, item: &StartupItem) -> Result<()> {
            let details = match &item.details {
                Some(ItemDetails::Service(d)) => d,
                _ => {
                    return Err(StartctlError::Other(
                        "Invalid item details for service".to_string(),
                    ))
                }
            };

            if !self.is_elevated {
                return Err(StartctlError::permission_denied(
                    format!("enable service '{}'", item.name),
                    "Run as Administrator to modify Windows services",
                ));
            }

            // Use registry to set start type
            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            let service_path = format!("{}\\{}", SERVICES_KEY, details.service_name);
            let service_key = hklm
                .open_subkey_with_flags(&service_path, KEY_SET_VALUE)
                .map_err(|e| StartctlError::Other(format!("Failed to open service key: {}", e)))?;

            // Set to Automatic (2)
            service_key
                .set_value("Start", &2u32)
                .map_err(|e| StartctlError::Other(format!("Failed to set start type: {}", e)))?;

            Ok(())
        }

        /// Disable a Windows service
        fn disable_service(&self, item: &StartupItem) -> Result<()> {
            let details = match &item.details {
                Some(ItemDetails::Service(d)) => d,
                _ => {
                    return Err(StartctlError::Other(
                        "Invalid item details for service".to_string(),
                    ))
                }
            };

            if !self.is_elevated {
                return Err(StartctlError::permission_denied(
                    format!("disable service '{}'", item.name),
                    "Run as Administrator to modify Windows services",
                ));
            }

            // Use registry to set start type
            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            let service_path = format!("{}\\{}", SERVICES_KEY, details.service_name);
            let service_key = hklm
                .open_subkey_with_flags(&service_path, KEY_SET_VALUE)
                .map_err(|e| StartctlError::Other(format!("Failed to open service key: {}", e)))?;

            // Set to Disabled (4)
            service_key
                .set_value("Start", &4u32)
                .map_err(|e| StartctlError::Other(format!("Failed to set start type: {}", e)))?;

            Ok(())
        }

        /// Add a new registry run item
        fn add_registry_item(
            &self,
            executable: &Path,
            name: &str,
            scope: ItemScope,
        ) -> Result<()> {
            // Validate executable
            if !executable.exists() {
                return Err(StartctlError::InvalidExecutable {
                    path: executable.to_path_buf(),
                    reason: "File does not exist".to_string(),
                });
            }

            // Determine which hive to use
            let (hive_name, requires_elevation) = match scope {
                ItemScope::User => ("HKCU", false),
                ItemScope::System | ItemScope::All => ("HKLM", true),
            };
            let hkey = self.hive(hive_name);

            if requires_elevation && !self.is_elevated {
                return Err(StartctlError::permission_denied(
                    format!("add '{}' to system startup", name),
                    "Run as Administrator to add system startup items",
                ));
            }

            // Open the Run key
            let run_key = hkey
                .open_subkey_with_flags(self.subkey(hive_name, RUN_KEY), KEY_SET_VALUE)
                .map_err(|e| StartctlError::Other(format!("Failed to open Run key: {}", e)))?;

            // Format the value - quote path if it contains spaces
            let exe_str = executable.to_string_lossy();
            let value = if exe_str.contains(' ') {
                format!("\"{}\"", exe_str)
            } else {
                exe_str.to_string()
            };

            // Set the value
            run_key
                .set_value(name, &value)
                .map_err(|e| StartctlError::Other(format!("Failed to set registry value: {}", e)))?;

            Ok(())
        }

        /// Remove an item completely
        fn remove_item(&self, item: &StartupItem) -> Result<()> {
            match &item.item_type {
                ItemType::RegistryRun => self.remove_registry_item(item),
                ItemType::StartupFolder => self.remove_startup_folder_item(item),
                ItemType::ScheduledTask => Err(StartctlError::Other(
                    "Removing scheduled tasks is not supported. Use Task Scheduler.".to_string(),
                )),
                ItemType::Service => Err(StartctlError::Other(
                    "Removing services is not supported. Use sc.exe or services.msc.".to_string(),
                )),
                _ => Err(StartctlError::Other(format!(
                    "Unknown item type: {}",
                    item.item_type
                ))),
            }
        }

        /// Remove a registry item
        fn remove_registry_item(&self, item: &StartupItem) -> Result<()> {
            let details = match &item.details {
                Some(ItemDetails::Registry(d)) => d,
                _ => {
                    return Err(StartctlError::Other(
                        "Invalid item details for registry item".to_string(),
                    ))
                }
            };

            if item.requires_elevation() && !self.is_elevated {
                return Err(StartctlError::permission_denied(
                    format!("remove '{}'", item.name),
                    "Run as Administrator to remove system startup items",
                ));
            }

            let hkey = self.hive(&details.hive);

            // Determine which key to delete from
            let key_path = if item.status == ItemStatus::Disabled {
                format!("{}{}", details.key_path, DISABLED_SUFFIX)
            } else {
                details.key_path.clone()
            };
            let key_path = self.subkey(&details.hive, &key_path);

            let run_key = hkey
                .open_subkey_with_flags(&key_path, KEY_SET_VALUE)
                .map_err(|e| StartctlError::Other(format!("Failed to open run key: {}", e)))?;

            run_key
                .delete_value(&details.value_name)
                .map_err(|e| StartctlError::Other(format!("Failed to delete value: {}", e)))?;

            Ok(())
        }

        /// Remove a startup folder item
        fn remove_startup_folder_item(&self, item: &StartupItem) -> Result<()> {
            if item.requires_elevation() && !self.is_elevated {
                return Err(StartctlError::permission_denied(
                    format!("remove '{}'", item.name),
                    "Run as Administrator to remove system startup items",
                ));
            }

            fs::remove_file(&item.location.path).map_err(|e| {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    StartctlError::permission_denied(
                        format!("remove '{}'", item.name),
                        "Run as Administrator to remove system startup items",
                    )
                } else if e.kind() == std::io::ErrorKind::NotFound {
                    StartctlError::ItemNotFound {
                        name: item.name.clone(),
                    }
                } else {
                    StartctlError::io("removing startup item", e)
                }
            })?;

            Ok(())
        }

        /// Validate a name for use as a registry value name.
        /// Prevents null bytes, backslashes, and other registry-unsafe characters.
        fn validate_name(name: &str) -> Result<()> {
            if name.is_empty() {
                return Err(StartctlError::InvalidName {
                    name: name.to_string(),
                    reason: "Name cannot be empty".to_string(),
                });
            }

            // Check for null bytes (would truncate the name)
            if name.contains('\0') {
                return Err(StartctlError::InvalidName {
                    name: name.to_string(),
                    reason: "Name cannot contain null bytes".to_string(),
                });
            }

            // Check for backslashes (registry key separator)
            if name.contains('\\') {
                return Err(StartctlError::InvalidName {
                    name: name.to_string(),
                    reason: "Name cannot contain backslashes".to_string(),
                });
            }

            // Check for control characters (ASCII 0-31)
            if name.chars().any(|c| c.is_ascii_control()) {
                return Err(StartctlError::InvalidName {
                    name: name.to_string(),
                    reason: "Name cannot contain control characters".to_string(),
                });
            }

            // Reasonable length limit (registry value names can be long, but let's be sensible)
            if name.len() > 255 {
                return Err(StartctlError::InvalidName {
                    name: name.to_string(),
                    reason: "Name is too long (max 255 characters)".to_string(),
                });
            }

            Ok(())
        }
    }

    impl Default for WindowsManager {
        fn default() -> Self {
            Self::new()
        }
    }

    impl StartupManager for WindowsManager {
        fn list(&self, scope: ItemScope) -> Result<Vec<StartupItem>> {
            let mut items = Vec::new();
            let debug = std::env::var("STARTCTL_DEBUG").is_ok();

            // Scan all sources
            let registry_items = self.scan_registry(scope);
            if debug {
                eprintln!("DEBUG: Found {} registry items", registry_items.len());
            }
            items.extend(registry_items);

            let folder_items = self.scan_startup_folders(scope);
            if debug {
                eprintln!("DEBUG: Found {} startup folder items", folder_items.len());
            }
            items.extend(folder_items);

            // Skip scheduled tasks if STARTCTL_NO_TASKS is set (workaround for COM issues)
            let task_items = if std::env::var("STARTCTL_NO_TASKS").is_ok() {
                if debug {
                    eprintln!("DEBUG: Skipping scheduled tasks (STARTCTL_NO_TASKS is set)");
                }
                Vec::new()
            } else {
                self.scan_scheduled_tasks(scope)
            };
            if debug {
                eprintln!("DEBUG: Found {} scheduled task items", task_items.len());
            }
            items.extend(task_items);

            let service_items = self.scan_services(scope);
            if debug {
                eprintln!("DEBUG: Found {} service items", service_items.len());
            }
            items.extend(service_items);

            if debug {
                eprintln!("DEBUG: Total items: {}", items.len());
            }

            // Sort by name
            items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

            // Update cache
            let mut cache = self.item_cache.borrow_mut();
            cache.clear();
            for item in &items {
                cache.insert(item.name.clone(), item.clone());
            }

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

            match &item.item_type {
                ItemType::RegistryRun => self.enable_registry_item(&item),
                ItemType::StartupFolder => self.enable_startup_folder_item(&item),
                ItemType::ScheduledTask => self.enable_scheduled_task(&item),
                ItemType::Service => self.enable_service(&item),
                _ => Err(StartctlError::Other(format!(
                    "Unknown item type: {}",
                    item.item_type
                ))),
            }
        }

        fn disable(&self, name: &str) -> Result<()> {
            let item = self.find_item(name)?;

            if item.status == ItemStatus::Disabled {
                return Err(StartctlError::AlreadyInState {
                    name: item.name,
                    state: "disabled".to_string(),
                });
            }

            match &item.item_type {
                ItemType::RegistryRun => self.disable_registry_item(&item),
                ItemType::StartupFolder => self.disable_startup_folder_item(&item),
                ItemType::ScheduledTask => self.disable_scheduled_task(&item),
                ItemType::Service => self.disable_service(&item),
                _ => Err(StartctlError::Other(format!(
                    "Unknown item type: {}",
                    item.item_type
                ))),
            }
        }

        fn status(&self, name: &str) -> Result<ItemStatus> {
            let item = self.find_item(name)?;
            Ok(item.status)
        }

        fn info(&self, name: &str) -> Result<StartupItem> {
            self.find_item(name)
        }

        fn add(&self, executable: &Path, name: &str, scope: ItemScope) -> Result<()> {
            // Validate name for security (prevent registry key injection)
            Self::validate_name(name)?;

            // Check if item already exists
            if self.find_item(name).is_ok() {
                return Err(StartctlError::Other(format!(
                    "A startup item named '{}' already exists",
                    name
                )));
            }

            // Add to registry (most common method)
            self.add_registry_item(executable, name, scope)
        }

        fn remove(&self, name: &str) -> Result<()> {
            let item = self.find_item(name)?;
            self.remove_item(&item)
        }

        fn can_modify_system(&self) -> bool {
            self.is_elevated
        }

        fn platform_name(&self) -> &'static str {
            "Windows"
        }
    }

    // ========================================================================
    // Helper functions
    // ========================================================================

    /// The profile folder of `sid`, from HKLM\...\ProfileList\<SID>\ProfileImagePath
    fn profile_dir_for_sid(sid: &str) -> Result<PathBuf> {
        let key = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(profile_list_key(sid))
            .map_err(|e| StartctlError::ConfigError {
                message: format!("no profile is recorded for user {}: {}", sid, e),
            })?;
        let raw: String =
            key.get_value("ProfileImagePath")
                .map_err(|e| StartctlError::ConfigError {
                    message: format!("no profile folder is recorded for user {}: {}", sid, e),
                })?;
        let dir = PathBuf::from(expand_env_vars(&raw, |name| std::env::var(name).ok()));
        if !dir.is_absolute() {
            return Err(StartctlError::ConfigError {
                message: format!("the profile folder of user {} is not absolute: {}", sid, raw),
            });
        }
        Ok(dir)
    }

    /// Check if the current process is running with elevated privileges
    fn is_elevated() -> bool {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Security::{
            GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }

            let mut elevation = TOKEN_ELEVATION::default();
            let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;

            if GetTokenInformation(
                token,
                TokenElevation,
                Some(&mut elevation as *mut _ as *mut _),
                size,
                &mut size,
            )
            .is_err()
            {
                return false;
            }

            elevation.TokenIsElevated != 0
        }
    }

    /// Check if a scope matches the filter
    fn scope_matches(filter: ItemScope, item_scope: ItemScope) -> bool {
        match filter {
            ItemScope::All => true,
            ItemScope::User => item_scope == ItemScope::User,
            ItemScope::System => item_scope == ItemScope::System,
        }
    }

    /// Extract a string from a registry value
    fn extract_reg_string(value: &winreg::RegValue) -> Option<String> {
        match value.vtype {
            REG_SZ | REG_EXPAND_SZ => {
                // Windows strings are typically stored as UTF-16LE with null terminator
                // The winreg crate may return them as bytes
                let bytes = &value.bytes;
                if bytes.len() >= 2 {
                    // Try to decode as UTF-16LE
                    let u16_vec: Vec<u16> = bytes
                        .chunks_exact(2)
                        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
                        .collect();
                    // Remove null terminators
                    let trimmed: Vec<u16> = u16_vec.into_iter().take_while(|&c| c != 0).collect();
                    Some(String::from_utf16_lossy(&trimmed))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Parse a Windows command line into executable and arguments
    ///
    /// Handles quoted paths like:
    /// - `"C:\Program Files\App.exe" --silent`
    /// - `C:\App.exe /arg1 /arg2`
    /// - `"C:\Path With Spaces\App.exe"`
    fn parse_windows_command_line(cmd: &str) -> (Option<String>, Option<Vec<String>>) {
        let cmd = cmd.trim();
        if cmd.is_empty() {
            return (None, None);
        }

        // Use shell_words to properly parse Windows-style command lines
        // But first handle the Windows-specific quoting
        let parts: Vec<String> = if cmd.starts_with('"') {
            // Find matching close quote
            if let Some(close_pos) = cmd[1..].find('"') {
                let exe = cmd[1..=close_pos].to_string();
                let rest = cmd[close_pos + 2..].trim();
                let mut parts = vec![exe];
                if !rest.is_empty() {
                    // Parse remaining arguments
                    parts.extend(
                        shell_words::split(rest)
                            .unwrap_or_else(|_| rest.split_whitespace().map(String::from).collect()),
                    );
                }
                parts
            } else {
                // No closing quote, treat whole thing as executable
                vec![cmd.to_string()]
            }
        } else {
            // No quotes, split on whitespace but be careful with paths
            // First check if the first word looks like a path without spaces
            let parts: Vec<&str> = cmd.splitn(2, char::is_whitespace).collect();
            if parts.len() == 1 {
                vec![cmd.to_string()]
            } else {
                let exe = parts[0].to_string();
                let rest = parts[1].trim();
                let mut result = vec![exe];
                if !rest.is_empty() {
                    result.extend(
                        shell_words::split(rest)
                            .unwrap_or_else(|_| rest.split_whitespace().map(String::from).collect()),
                    );
                }
                result
            }
        };

        if parts.is_empty() {
            return (None, None);
        }

        let exe = Some(parts[0].clone());
        let args = if parts.len() > 1 {
            Some(parts[1..].to_vec())
        } else {
            None
        };

        (exe, args)
    }

    /// Parse a task scheduler path into folder and task name
    fn parse_task_path(path: &str) -> (String, String) {
        let path = path.trim_start_matches('\\');
        if let Some(last_sep) = path.rfind('\\') {
            let folder = format!("\\{}", &path[..last_sep]);
            let name = path[last_sep + 1..].to_string();
            (folder, name)
        } else {
            ("\\".to_string(), path.to_string())
        }
    }

    // ========================================================================
    // Tests (inside windows_impl to access private functions)
    // ========================================================================

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn test_parse_quoted_path() {
            let (exe, args) = parse_windows_command_line("\"C:\\Program Files\\App.exe\" --silent");
            assert_eq!(exe, Some("C:\\Program Files\\App.exe".to_string()));
            assert_eq!(args, Some(vec!["--silent".to_string()]));
        }

        #[test]
        fn test_parse_unquoted_path() {
            let (exe, args) = parse_windows_command_line("C:\\App.exe /arg1 /arg2");
            assert_eq!(exe, Some("C:\\App.exe".to_string()));
            assert_eq!(args, Some(vec!["/arg1".to_string(), "/arg2".to_string()]));
        }

        #[test]
        fn test_parse_path_only() {
            let (exe, args) = parse_windows_command_line("\"C:\\My App\\app.exe\"");
            assert_eq!(exe, Some("C:\\My App\\app.exe".to_string()));
            assert_eq!(args, None);
        }

        #[test]
        fn test_scope_matches() {
            assert!(scope_matches(ItemScope::All, ItemScope::User));
            assert!(scope_matches(ItemScope::All, ItemScope::System));
            assert!(scope_matches(ItemScope::User, ItemScope::User));
            assert!(!scope_matches(ItemScope::User, ItemScope::System));
        }

        fn manager_for(sid: &str, profile: &str) -> WindowsManager {
            WindowsManager {
                is_elevated: false,
                item_cache: RefCell::new(HashMap::new()),
                target: Some(TargetUser {
                    sid: sid.to_string(),
                    profile_dir: PathBuf::from(profile),
                }),
            }
        }

        #[test]
        fn test_target_user_registry_paths() {
            let sid = "S-1-5-21-1-2-3-1001";
            let m = manager_for(sid, r"C:\Users\fofotester");
            assert_eq!(m.subkey("HKCU", RUN_KEY), format!("{}\\{}", sid, RUN_KEY));
            assert_eq!(
                m.subkey("HKCU", &format!("{}{}", RUN_ONCE_KEY, DISABLED_SUFFIX)),
                format!("{}\\{}{}", sid, RUN_ONCE_KEY, DISABLED_SUFFIX)
            );
            // Machine keys are not affected by the target user
            assert_eq!(m.subkey("HKLM", RUN_KEY), RUN_KEY);

            // Without a target, HKCU stays the caller's own
            let own = WindowsManager::new();
            assert_eq!(own.subkey("HKCU", RUN_KEY), RUN_KEY);
        }

        #[test]
        fn test_target_user_startup_folder() {
            let m = manager_for("S-1-5-21-1-2-3-1001", r"C:\Users\fofotester");
            let user = m
                .get_startup_folder_locations()
                .into_iter()
                .find(|l| l.scope == ItemScope::User)
                .expect("user startup folder");
            assert_eq!(
                user.path,
                PathBuf::from(
                    r"C:\Users\fofotester\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup"
                )
            );
        }

        #[test]
        fn test_for_user_rejects_non_user_sids() {
            for sid in ["S-1-5-18", "S-1-5-21-1-2-3-1001_Classes", ""] {
                assert!(WindowsManager::for_user(UserTarget {
                    sid: sid.to_string(),
                    profile_dir: None,
                })
                .is_err());
            }
        }

        #[test]
        fn test_list_does_not_panic() {
            let manager = WindowsManager::new();
            // This should not panic, though results depend on system state
            let _ = manager.list(ItemScope::User);
        }

        // Security tests for name validation
        #[test]
        fn test_validate_name_valid() {
            assert!(WindowsManager::validate_name("MyApp").is_ok());
            assert!(WindowsManager::validate_name("My App").is_ok());
            assert!(WindowsManager::validate_name("app-v2.0").is_ok());
            assert!(WindowsManager::validate_name("com.example.app").is_ok());
        }

        #[test]
        fn test_validate_name_empty() {
            assert!(WindowsManager::validate_name("").is_err());
        }

        #[test]
        fn test_validate_name_null_bytes() {
            assert!(WindowsManager::validate_name("name\0evil").is_err());
            assert!(WindowsManager::validate_name("\0").is_err());
        }

        #[test]
        fn test_validate_name_backslash() {
            assert!(WindowsManager::validate_name("foo\\bar").is_err());
            assert!(WindowsManager::validate_name("..\\..\\evil").is_err());
        }

        #[test]
        fn test_validate_name_control_chars() {
            assert!(WindowsManager::validate_name("name\ttab").is_err());
            assert!(WindowsManager::validate_name("name\nnewline").is_err());
            assert!(WindowsManager::validate_name("name\rcarriage").is_err());
        }

        #[test]
        fn test_validate_name_too_long() {
            let long_name = "a".repeat(256);
            assert!(WindowsManager::validate_name(&long_name).is_err());
            let ok_name = "a".repeat(255);
            assert!(WindowsManager::validate_name(&ok_name).is_ok());
        }
    }
}

#[cfg(windows)]
pub use windows_impl::WindowsManager;

// ============================================================================
// Tests (cross-platform)
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_windows_manager_creation() {
        let manager = WindowsManager::new();
        assert_eq!(manager.platform_name(), "Windows");
    }

    #[cfg(not(windows))]
    #[test]
    fn test_stub_returns_unsupported() {
        let manager = WindowsManager::new();
        let result = manager.list(ItemScope::All);
        assert!(result.is_err());
        if let Err(StartctlError::UnsupportedPlatform { .. }) = result {
            // Expected
        } else {
            panic!("Expected UnsupportedPlatform error");
        }
    }
}

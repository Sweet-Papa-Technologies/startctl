# Building a cross-platform CLI for startup item management

A unified command-line tool for managing auto-start programs across macOS and Windows fills a significant gap in current tooling. This research identifies **Rust as the optimal development choice**, with specific library recommendations and architecture patterns to handle the platform-specific complexity of startup mechanisms.

## The case for Rust over Go and native implementations

**Rust emerges as the clear winner** for this project based on ecosystem maturity, system-level capabilities, and cross-platform compilation support. The `windows-rs` crate from Microsoft provides complete Windows API access with **620+ million downloads** for `windows-sys`, while macOS has workable (though less polished) launchd interaction crates. Go's simpler cross-compilation becomes less compelling when CGO is required for system-level operations.

The critical crate stack for this project:

| Layer | Crate | Purpose |
|-------|-------|---------|
| CLI | `clap` 4.5.x | Argument parsing with derive macros |
| Windows Registry | `winreg` 0.55 | Read/write startup registry keys |
| Windows Tasks | `planif` 1.0 | Task Scheduler COM wrapper |
| Windows Services | `windows-service` 0.8 | Service management |
| macOS launchd | `launchctl` + `plist` | Service control and plist parsing |
| UAC Detection | `deelevate` 0.2 | Privilege level detection |
| Errors | `anyhow` + `thiserror` | Application vs library errors |

**Universal binary building** for macOS requires compiling for both `aarch64-apple-darwin` and `x86_64-apple-darwin` targets, then combining with `lipo -create`. Windows cross-compilation from macOS works well using MinGW (`x86_64-pc-windows-gnu` target), though native compilation is recommended for release builds.

Binary size optimization is achievable through aggressive profile settings (`strip = true`, `opt-level = "z"`, `lto = true`, `panic = "abort"`), reducing typical CLI binaries to **1-3MB** compared to Go's 4-8MB baseline.

## macOS startup mechanisms require multiple approaches

macOS splits auto-start functionality across **launchd services** and **login items**—two separate systems requiring distinct handling.

**Launchd services** live in five directories with escalating privilege requirements:
- `~/Library/LaunchAgents` — User agents, no sudo needed
- `/Library/LaunchAgents` — Global agents, requires root
- `/Library/LaunchDaemons` — System daemons, requires root
- `/System/Library/*` — Apple services, protected by SIP (read-only)

The modern launchctl syntax uses domain specifiers: `gui/<UID>` for GUI sessions, `user/<UID>` for user context, and `system` for root-level operations. Enable/disable commands follow this pattern:

```bash
launchctl disable gui/$(id -u)/com.example.app    # Disable user service
sudo launchctl disable system/com.example.daemon  # Disable system daemon
```

**Critically, disabled state persists** in `/var/db/com.apple.xpc.launchd/disabled.*.plist`—not in the service plist files themselves. The `print-disabled` command reveals current disabled services per domain.

**Login items** (separate from launchd) now use **SMAppService** on macOS 13+, requiring apps to register through the ServiceManagement framework. Legacy LSSharedFileList APIs remain functional but deprecated. Reading login items programmatically requires either parsing the BTM database via `sudo sfltool dumpbtm` or using ServiceManagement APIs.

## Windows presents four distinct startup locations

Windows auto-start complexity stems from multiple independent mechanisms, each requiring different APIs:

**Registry Run keys** are the most common startup location. User-level entries in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` require no elevation, while system-wide `HKLM` keys require administrator access. The `winreg` crate handles enumeration cleanly:

```rust
let hkcu = RegKey::predef(HKEY_CURRENT_USER);
let run_key = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?;
for (name, value) in run_key.enum_values().filter_map(|x| x.ok()) {
    // Process startup entry
}
```

**Startup folders** (`shell:startup` for user, `shell:common startup` for all users) contain shortcut files. The `windows-rs` `SHGetKnownFolderPath` API provides proper paths.

**Task Scheduler** items triggering at logon or boot require COM interaction. The `planif` crate abstracts Task Scheduler 2.0 COM interfaces into Rust-friendly APIs for creating, querying, and disabling scheduled tasks.

**Windows Services** with automatic start types live in `HKLM\SYSTEM\CurrentControlSet\Services`. The `windows-service` crate provides `ServiceManager` for querying and modifying service configurations.

**WMI offers a unified view** through `Win32_StartupCommand`, but direct API access outperforms WMI for targeted operations.

## Privilege elevation patterns differ significantly by platform

| Operation | macOS | Windows |
|-----------|-------|---------|
| List user items | No sudo | No elevation |
| List system items | `sudo` needed | No elevation (read) |
| Modify user items | No sudo | No elevation |
| Modify system items | `sudo` required | Admin elevation required |

**macOS** uses traditional `sudo` for elevation. User operations on `~/Library/LaunchAgents` never require root. System operations always do.

**Windows** uses UAC with application manifest embedding. Detection of current elevation status uses `GetTokenInformation` with `TokenElevation`:

```rust
// Simplified elevation check
fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_ok() {
            let mut elevation = TOKEN_ELEVATION::default();
            // ... query token information
            return elevation.TokenIsElevated != 0;
        }
        false
    }
}
```

For operations requiring elevation, re-launching with `ShellExecuteExW` using the "runas" verb triggers the UAC prompt.

**Design principle**: Graceful degradation should allow read-only operations without elevation, with clear messaging when writes require privilege escalation.

## Naming and command structure recommendations

**`startctl`** is the recommended tool name—it follows the familiar `systemctl`/`launchctl` convention, is memorable, and is available across package managers and crate registries. Alternatives like `bootctl` (taken by systemd) and `autostart` (common crate name) present conflicts.

The command structure should follow systemctl's pattern:

```bash
startctl list                     # List all startup items
startctl list --json              # Machine-parseable output
startctl list --system            # System-level items only

startctl enable <name>            # Enable a startup item
startctl disable <name>           # Disable without deleting
startctl status <name>            # Show detailed status
startctl info <name>              # Configuration details

startctl add <path> --name <id>   # Add new startup item
startctl remove <name>            # Remove startup item
```

**Output conventions**: Human-readable tables by default with color-coded status, `--json` flag for scripting, respect `NO_COLOR` environment variable, and write errors to stderr with actionable suggestions.

**Configuration files** should follow XDG spec on Linux/macOS (`~/.config/startctl/config.toml`) and standard Windows paths (`%APPDATA%\startctl\`).

## Current tooling gaps create market opportunity

The landscape analysis reveals significant gaps:

**Windows** has Sysinternals Autoruns covering **200+ ASEP locations**, but it's GUI-first with CLI as secondary, closed-source, and has accumulated bugs that Microsoft hasn't prioritized fixing. No open-source equivalent exists.

**macOS** has paid tools (LaunchControl $21, Lingon ~$15) but **no good free/open-source option**. launchctl's confusing syntax changes between macOS versions frustrate users. Login items and launchd services remain siloed.

**Cross-platform** tools barely exist. The `service-manager-rs` Rust crate (225 GitHub stars) handles service installation but not discovery/enumeration. `go-autoruns` (59 stars) provides basic enumeration but limited coverage.

The open-source `go-autoruns` project demonstrates a good architectural pattern: platform-specific files (`autoruns_darwin.go`, `autoruns_windows.go`) with a common struct interface. This pattern translates directly to Rust's conditional compilation:

```rust
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;
```

## Recommended architecture and feature priorities

**Core architecture** should separate platform-specific modules behind a common trait:

```rust
pub trait StartupManager {
    fn list(&self, scope: Scope) -> Result<Vec<StartupItem>>;
    fn enable(&self, name: &str) -> Result<()>;
    fn disable(&self, name: &str) -> Result<()>;
    fn status(&self, name: &str) -> Result<ItemStatus>;
}
```

**Feature priority matrix**:

| Feature | Priority | Rationale |
|---------|----------|-----------|
| Windows registry enumeration | P0 | Covers most common startup mechanism |
| macOS LaunchAgent enumeration | P0 | Core macOS functionality |
| CLI with JSON output | P0 | Enables scripting and automation |
| Enable/disable operations | P1 | Primary user need |
| Windows Task Scheduler | P1 | Significant startup location |
| Windows Services enumeration | P1 | Complete Windows coverage |
| macOS login items | P1 | Complete macOS coverage |
| Privilege elevation handling | P1 | Required for system-level operations |
| Shell completions | P2 | Developer experience |
| Signature/hash verification | P2 | Security use cases |
| Change history/diff | P3 | Advanced forensics |

## Recommended Cargo.toml dependencies

```toml
[dependencies]
clap = { version = "4.5", features = ["derive", "env"] }
anyhow = "1.0"
thiserror = "2.0"
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
directories = "5"
comfy-table = "7"
console = "0.15"
indicatif = "0.17"

[target.'cfg(windows)'.dependencies]
winreg = "0.55"
windows = { version = "0.58", features = ["Win32_System_Registry", "Win32_Security"] }
windows-service = "0.8"
planif = "1.0"
deelevate = "0.2"

[target.'cfg(target_os = "macos")'.dependencies]
plist = "1"
# launchctl crate for service management

[build-dependencies]
winres = "0.1"  # For embedding Windows manifest
```

## Key implementation considerations

**Disable-not-delete by default**: Following Autoruns' pattern, disabled items should be preserved (moved to backup registry key on Windows, stored in disabled database on macOS) rather than deleted.

**Multi-location scanning**: Windows requires checking 10+ registry locations, both startup folders, Task Scheduler, and Services. Missing locations means incomplete coverage.

**32-bit/64-bit registry handling**: Windows Wow6432Node redirection requires explicit handling with `KEY_WOW64_64KEY` and `KEY_WOW64_32KEY` flags.

**macOS SIP limitations**: System Library launch items are read-only on modern macOS. The tool should detect and clearly communicate when system services cannot be modified.

**Distribution**: Plan for Homebrew formula (macOS), Chocolatey/winget packages (Windows), and cargo install. Universal macOS binaries should be standard for releases.
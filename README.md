# startctl

A cross-platform command-line tool for managing auto-start programs on macOS and Windows.

## Overview

`startctl` provides a unified interface for viewing, enabling, disabling, and managing startup items across different operating systems. It follows the familiar `systemctl`/`launchctl` command pattern and supports both human-readable and JSON output formats.

## Features

- **Cross-platform**: Works on macOS and Windows
- **Unified interface**: Same commands work on both platforms
- **Multiple startup sources**:
  - macOS: LaunchAgents, LaunchDaemons
  - Windows: Registry Run keys, Startup folders, Task Scheduler, Services
- **Non-destructive**: Disable items without deleting them
- **Scriptable**: JSON output for automation
- **Privilege-aware**: Clear messaging about elevation requirements

## Installation

### From source

```bash
# Clone the repository
git clone https://github.com/example/startctl.git
cd startctl

# Build release binary
cargo build --release

# Install to PATH (optional)
cargo install --path .
```

### Binary releases

Download pre-built binaries from the [Releases](https://github.com/example/startctl/releases) page.

## Usage

### List startup items

```bash
# List all startup items
startctl list

# List user items only
startctl list --user

# List system items only (may require elevation)
startctl list --system

# Output as JSON for scripting
startctl list --json
```

### Manage startup items

```bash
# Disable a startup item (non-destructive)
startctl disable com.example.app

# Re-enable a disabled item
startctl enable com.example.app

# Check current status
startctl status com.example.app

# Get detailed information
startctl info com.example.app
```

### Add and remove items

```bash
# Add a new startup item
startctl add /path/to/executable --name com.example.myapp

# Add a system-level item (requires elevation)
startctl add /path/to/daemon --name com.example.daemon --system

# Remove a startup item permanently
startctl remove com.example.app
```

### Search for items

```bash
# Find items by name pattern
startctl find adobe

# Find items and output as JSON
startctl find chrome --json
```

## Platform Details

### macOS

`startctl` scans the following locations:

| Location | Scope | Elevation Required |
|----------|-------|-------------------|
| `~/Library/LaunchAgents` | User | No |
| `/Library/LaunchAgents` | System | Yes (to modify) |
| `/Library/LaunchDaemons` | System | Yes |
| `/System/Library/Launch*` | System | Read-only (SIP) |

**Enable/Disable mechanism**: Uses `launchctl enable/disable` commands. The disabled state is stored in `/var/db/com.apple.xpc.launchd/disabled.*.plist`.

**sudo support**: When running via `sudo`, `startctl` automatically detects the original user's context using `SUDO_UID`/`SUDO_USER` environment variables.

### Windows

`startctl` scans the following locations:

| Location | Scope | Elevation Required |
|----------|-------|-------------------|
| `HKCU\...\Run` | User | No |
| `HKLM\...\Run` | System | Yes (to modify) |
| User Startup folder | User | No |
| Common Startup folder | System | Yes |
| Task Scheduler | Varies | Varies |
| Windows Services | System | Yes |

**Enable/Disable mechanism**: For registry items, uses an Autoruns-compatible backup key pattern. For startup folder items, renames files with `.disabled` extension.

## Output Formats

### Table (default)

```
┌────────────────────────┬─────────────┬──────────┬───────┬──────────────────────┐
│ Name                   ┆ Type        ┆ Status   ┆ Scope ┆ Path                 │
╞════════════════════════╪═════════════╪══════════╪═══════╪══════════════════════╡
│ com.example.app        ┆ LaunchAgent ┆ enabled  ┆ user  ┆ /path/to/executable  │
│ com.example.helper     ┆ LaunchAgent ┆ disabled ┆ user  ┆ /path/to/helper      │
└────────────────────────┴─────────────┴──────────┴───────┴──────────────────────┘
```

### JSON

```json
[
  {
    "name": "com.example.app",
    "status": "enabled",
    "type": "launch_agent",
    "scope": "user",
    "executable": "/path/to/executable",
    "arguments": ["--daemon"],
    "location": {
      "path": "/Users/user/Library/LaunchAgents/com.example.app.plist",
      "requires_elevation": false
    }
  }
]
```

## Environment Variables

| Variable | Description |
|----------|-------------|
| `NO_COLOR` | Disable colored output when set |
| `STARTCTL_DEBUG` | Enable debug output when set |

## Exit Codes

| Code | Meaning |
|------|---------|
| 0 | Success |
| 1 | General error |
| 2 | Item not found |
| 3 | Permission denied |
| 4 | Invalid input |

## Security

`startctl` implements several security measures:

- **Input validation**: Names are validated to prevent path traversal and injection attacks
- **Secure file creation**: Plist files are created with restrictive permissions (0644)
- **Safe serialization**: Uses the `plist` crate for XML generation to prevent injection
- **Privilege separation**: Clear distinction between user and system operations

## Building

### Requirements

- Rust 1.70 or later
- macOS 10.15+ or Windows 10+

### Build commands

```bash
# Debug build
cargo build

# Release build (optimized, small binary)
cargo build --release

# Run tests
cargo test

# Build for specific target
cargo build --release --target x86_64-apple-darwin
cargo build --release --target aarch64-apple-darwin
```

### Creating universal macOS binary

```bash
# Build for both architectures
cargo build --release --target x86_64-apple-darwin
cargo build --release --target aarch64-apple-darwin

# Combine into universal binary
lipo -create \
  target/x86_64-apple-darwin/release/startctl \
  target/aarch64-apple-darwin/release/startctl \
  -output startctl-universal
```

## Contributing

Contributions are welcome! Please see [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.

## License

Apache License 2.0 - see [LICENSE](LICENSE) for details.

## Acknowledgments

- Inspired by [Sysinternals Autoruns](https://docs.microsoft.com/en-us/sysinternals/downloads/autoruns)
- Uses the excellent [clap](https://github.com/clap-rs/clap) crate for CLI parsing

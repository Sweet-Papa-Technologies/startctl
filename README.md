# startctl

[![CI](https://github.com/Sweet-Papa-Technologies/startctl/actions/workflows/ci.yml/badge.svg)](https://github.com/Sweet-Papa-Technologies/startctl/actions/workflows/ci.yml)
[![Security](https://github.com/Sweet-Papa-Technologies/startctl/actions/workflows/security.yml/badge.svg)](https://github.com/Sweet-Papa-Technologies/startctl/actions/workflows/security.yml)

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
git clone https://github.com/Sweet-Papa-Technologies/startctl.git
cd startctl

# Build release binary
cargo build --release

# Install to PATH (optional)
cargo install --path .
```

### Binary releases

Download pre-built binaries from the [Releases](https://github.com/Sweet-Papa-Technologies/startctl/releases) page.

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

**Acting for a signed-in user**: Run as SYSTEM (for example from a service), `HKCU` and `%APPDATA%` are SYSTEM's own. Pass `--user-sid <SID>` (a `S-1-5-21-...` user SID) to use `HKEY_USERS\<SID>` and that user's Startup folder instead; the profile folder comes from the `ProfileList` key, or from `--user-profile <DIR>`. The user must be signed in (their registry hive loaded).

```bash
startctl --user-sid S-1-5-21-1111111111-2222222222-3333333333-1001 list --json
```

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
| `STARTCTL_AUDIT` | Enable audit logging (see below) |
| `STARTCTL_NO_TASKS` | Skip Task Scheduler scanning on Windows |

## Audit Logging

`startctl` supports structured audit logging for security-sensitive operations. This is useful for enterprise environments, compliance requirements, or security monitoring.

### Enabling Audit Logging

```bash
# Log to stderr
STARTCTL_AUDIT=stderr startctl enable com.example.app

# Log to a file (appends)
STARTCTL_AUDIT=/var/log/startctl-audit.log startctl disable com.example.app

# Enable with value "1" (logs to stderr)
STARTCTL_AUDIT=1 startctl remove myapp --force
```

### Log Format

Audit logs are written in JSON Lines format, one entry per line:

```json
{"timestamp":"2026-01-25T12:00:00Z","operation":"enable","target":"com.example.app","user":"admin","elevated":false,"success":true}
{"timestamp":"2026-01-25T12:01:00Z","operation":"disable","target":"com.example.app","user":"admin","elevated":true,"success":true}
{"timestamp":"2026-01-25T12:02:00Z","operation":"remove","target":"malware.app","user":"admin","elevated":true,"success":false,"error":"Item not found"}
```

### Logged Operations

| Operation | Description |
|-----------|-------------|
| `enable` | Re-enabling a disabled startup item |
| `disable` | Disabling a startup item |
| `add` | Adding a new startup item |
| `remove` | Permanently removing a startup item |

### Log Fields

| Field | Description |
|-------|-------------|
| `timestamp` | ISO 8601 UTC timestamp |
| `operation` | The operation performed |
| `target` | Name of the startup item |
| `user` | Current username |
| `elevated` | Whether running with admin/root privileges |
| `success` | Whether the operation succeeded |
| `error` | Error message (only if `success` is false) |
| `details` | Additional context (optional) |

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
- **Audit logging**: Optional structured logging for compliance and monitoring
- **Memory safety**: Written in Rust with minimal unsafe code

For detailed security information, see [`docs/security/SECURITY_REVIEW_ROUND_2.md`](docs/security/SECURITY_REVIEW_ROUND_2.md).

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

Copyright 2024-2026 Sweet Papa Technologies LLC

## Author

Created by [Forrester Terry](https://github.com/SweetPapa) at [Sweet Papa Technologies LLC](https://sweetpapatechnologies.com)

## Acknowledgments

- Inspired by [Sysinternals Autoruns](https://docs.microsoft.com/en-us/sysinternals/downloads/autoruns)
- Uses the excellent [clap](https://github.com/clap-rs/clap) crate for CLI parsing

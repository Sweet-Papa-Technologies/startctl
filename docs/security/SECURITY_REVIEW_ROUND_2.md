# Security Review Round 2 - startctl

**Review Date:** 2026-01-25
**Reviewer:** Security Audit
**Version:** 0.1.1
**Scope:** Full application security review for normal user and admin/root/service execution contexts

---

## Executive Summary

`startctl` is a cross-platform CLI tool for managing auto-start programs on macOS and Windows. This second security review found the application to be **well-secured** with appropriate mitigations in place for common attack vectors. Previous vulnerabilities (VULN-001 through VULN-003) have been properly addressed.

**Overall Risk Assessment: LOW**

| Category | Rating | Notes |
|----------|--------|-------|
| Input Validation | Strong | Path traversal and injection prevented |
| Privilege Handling | Strong | Clear user/system boundaries, no escalation |
| File Operations | Strong | Atomic writes with restrictive permissions |
| Memory Safety | Strong | Rust language with minimal unsafe code |
| Dependencies | Low Risk | Well-maintained, no network/crypto libs |
| Attack Surface | Minimal | Local-only, no network operations |

---

## 1. Scope of Review

### 1.1 Components Reviewed

| File | Lines | Purpose |
|------|-------|---------|
| `src/main.rs` | 252 | Entry point, error handling |
| `src/cli.rs` | 325 | CLI argument parsing |
| `src/error.rs` | 137 | Error type definitions |
| `src/types.rs` | 362 | Core data structures |
| `src/platform/macos.rs` | 879 | macOS implementation |
| `src/platform/windows.rs` | 1860 | Windows implementation |
| `Cargo.toml` | 66 | Dependencies |

### 1.2 Execution Contexts Analyzed

1. **Normal User** - Running without elevated privileges
2. **Elevated User (sudo/Administrator)** - Running with root/admin rights
3. **Service Context** - Potential use in automated/daemon scenarios

---

## 2. Security Findings

### 2.1 Resolved Issues from Previous Review

#### VULN-001: XML Injection in Plist Generation (RESOLVED)

**Location:** `src/platform/macos.rs:471-507`

**Previous Issue:** String formatting was used to generate XML plist files, allowing potential XML injection via malicious item names.

**Current Implementation:**
```rust
fn generate_plist(&self, name: &str, executable: &Path, _scope: ItemScope) -> Result<Vec<u8>> {
    // Build the plist dictionary using the plist crate for safe serialization
    let mut dict = plist::Dictionary::new();
    dict.insert("Label".to_string(), Value::String(name.to_string()));
    // ...
    plist::to_writer_xml(&mut buffer, &dict).map_err(|e| { ... })?;
    Ok(buffer)
}
```

**Status:** Fixed. The `plist` crate properly escapes all values during XML serialization.

---

#### VULN-002: Path Traversal via Item Name (RESOLVED)

**Location:** `src/platform/macos.rs:421-467`

**Previous Issue:** User-supplied item names could contain path traversal sequences (`../`) allowing file writes outside intended directories.

**Current Implementation:**
```rust
fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() { return Err(...); }

    // Check for path traversal attempts
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err(StartctlError::InvalidName { ... });
    }

    // Check for null bytes
    if name.contains('\0') {
        return Err(StartctlError::InvalidName { ... });
    }

    // Validate characters: allow alphanumeric, dots, hyphens, underscores
    let valid_chars = name.chars().all(|c| {
        c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'
    });

    // Must not start or end with a dot
    if name.starts_with('.') || name.ends_with('.') {
        return Err(StartctlError::InvalidName { ... });
    }
    // ...
}
```

**Status:** Fixed. Comprehensive validation rejects:
- Path separators (`/`, `\`, `..`)
- Null bytes (`\0`)
- Special characters (spaces, XML characters, etc.)
- Hidden file prefixes (`.name`)

**Test Coverage:** Lines 844-877 include security-focused tests for this validation.

---

#### VULN-003: TOCTOU Race Condition in File Creation (RESOLVED)

**Location:** `src/platform/macos.rs:511-532`

**Previous Issue:** Files were created with default permissions, then chmod'd, creating a race condition window.

**Current Implementation:**
```rust
fn write_plist_secure(path: &Path, content: &[u8]) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;

    // Create file with restrictive permissions atomically
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)  // rw-r--r--
        .open(path)
        .map_err(|e| StartctlError::io("creating plist file", e))?;

    file.write_all(content)?;
    file.sync_all()?;
    Ok(())
}
```

**Status:** Fixed. File is created with permissions set atomically via `OpenOptionsExt::mode()`.

---

### 2.2 Current Security Posture

#### 2.2.1 Input Validation

| Input Source | Validation | Status |
|--------------|------------|--------|
| CLI arguments | Parsed by clap (type-safe) | Secure |
| Item names (macOS) | `validate_name()` strict validation | Secure |
| Item names (Windows) | Empty check only | Adequate (registry names less restricted) |
| Executable paths | `canonicalize()` resolves symlinks | Secure |
| Search patterns | Used for substring match only | Secure |

**Note:** Windows name validation at `windows.rs:1603-1609` is minimal (only empty check). While Windows registry names have fewer restrictions, consider adding validation for registry-unsafe characters.

#### 2.2.2 Process Execution

**macOS:** Uses `std::process::Command` with explicit arguments (not shell parsing):
```rust
Command::new("launchctl")
    .args(["enable", &format!("{}/{}", domain, item.name)])
    .output()
```

**Windows:** Uses COM APIs directly for Task Scheduler; no shell execution.

**Finding:** No command injection vectors identified.

#### 2.2.3 File System Operations

| Operation | Location | Security Measure |
|-----------|----------|------------------|
| Read plist | macos.rs:208-301 | Safe parsing via `plist` crate |
| Write plist | macos.rs:511-532 | Atomic creation with 0644 permissions |
| Scan directories | macos.rs:334-369 | Graceful error handling |
| Registry read | windows.rs:330-415 | Safe winreg API |
| File rename | windows.rs:1140-1191 | Permission checks before operation |

#### 2.2.4 Memory Safety

Rust provides memory safety by default. Identified `unsafe` blocks:

| Location | Purpose | Risk |
|----------|---------|------|
| `macos.rs:46` | `libc::getuid()` | Minimal - Safe syscall |
| `windows.rs:610-683` | COM initialization | Moderate - Properly scoped with cleanup |
| `windows.rs:1649-1671` | Token elevation check | Minimal - Read-only operation |

**COM Safety (Windows):** Recent fix (commit e4225a3) ensures COM objects are dropped before `CoUninitialize()`:
```rust
unsafe {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

    // Nested scope ensures COM objects dropped before CoUninitialize
    let scan_result: Result<()> = (|| {
        // ... COM operations ...
        Ok(())
        // COM objects dropped here
    })();

    CoUninitialize();  // Safe - all COM objects already dropped
}
```

---

## 3. Privilege Analysis

### 3.1 Normal User Context

When running without elevation, the tool can:

| Operation | macOS | Windows |
|-----------|-------|---------|
| List all items | Yes | Yes |
| Modify user items | Yes | Yes |
| Modify system items | No (returns error) | No (returns error) |
| Read system items | Yes | Yes |

**Security Properties:**
- Cannot escalate privileges
- Cannot modify system-protected items
- Clear error messages guide users to use appropriate elevation

### 3.2 Elevated Context (sudo/Administrator)

When running with elevation:

| Operation | macOS | Windows |
|-----------|-------|---------|
| Modify /Library/LaunchAgents | Yes | N/A |
| Modify /Library/LaunchDaemons | Yes | N/A |
| Modify HKLM registry | N/A | Yes |
| Modify services | N/A | Yes |
| Modify system startup folder | N/A | Yes |
| Modify SIP-protected items | No | N/A |

**macOS sudo Context Preservation:**
```rust
// Detects sudo and preserves original user context
let (uid, home_dir) = if effective_uid == 0 {
    if let Ok(sudo_uid) = std::env::var("SUDO_UID") {
        // Uses original user's UID for user-level operations
        // ...
    }
}
```

**Security Note:** The tool uses `SUDO_UID`/`SUDO_USER` environment variables which could theoretically be spoofed, but this would require the attacker to already have shell access, limiting the practical risk.

### 3.3 Service/Daemon Context

The tool is suitable for use in automated/service contexts:

**Safe for automation:**
- `--force` flag bypasses interactive confirmation
- `--json` output for machine parsing
- No interactive prompts in read operations
- Exit codes indicate success/failure

**Considerations:**
- No logging to syslog/Event Log (relies on stderr)
- `STARTCTL_DEBUG` enables verbose logging to stderr
- `STARTCTL_NO_TASKS` can skip problematic COM operations on Windows

---

## 4. Attack Surface Analysis

### 4.1 Entry Points

```
User Input ─┬─> CLI Arguments ─> clap Parser (type-safe)
            │
            ├─> Item Names ─────> validate_name() (macOS)
            │                 └─> Empty check (Windows)
            │
            └─> File Paths ─────> canonicalize() ─> Existence check
```

### 4.2 External Interactions

| Interface | Type | Risk Mitigation |
|-----------|------|-----------------|
| File system (plist) | Read/Write | Validated paths, atomic writes |
| File system (registry simulation) | Read/Write | Safe API usage |
| Windows Registry | Read/Write | winreg crate, permission checks |
| launchctl binary | Execute | No shell parsing, fixed arguments |
| COM (Task Scheduler) | API | Proper initialization/cleanup |

### 4.3 What the Tool Does NOT Do

- Does not access network
- Does not execute user-provided commands
- Does not handle secrets or credentials
- Does not modify system files beyond startup configurations
- Does not attempt privilege escalation
- Does not bypass SIP (macOS) or other OS protections

---

## 5. Dependency Analysis

### 5.1 Direct Dependencies

| Dependency | Version | Purpose | Security Notes |
|------------|---------|---------|----------------|
| clap | 4.5 | CLI parsing | Well-audited, no known vulns |
| anyhow | 1.0 | Error handling | No security impact |
| thiserror | 2.0 | Error types | No security impact |
| serde | 1.0 | Serialization | Well-audited |
| serde_json | 1.0 | JSON output | Safe deserialization not used |
| comfy-table | 7 | Table formatting | Output only |
| console | 0.15 | Terminal colors | Output only |
| directories | 5 | Path resolution | Trusted paths |
| plist | 1 | Plist parsing | Handles untrusted XML safely |
| libc | 0.2 | System calls | Standard library |
| winreg | 0.55 | Registry access | Official Windows crate |
| windows | 0.58 | Windows API | Microsoft official |
| shell-words | 1.1 | Arg parsing | Parsing only, not execution |

### 5.2 Supply Chain Considerations

- No network dependencies at runtime
- No cryptographic operations requiring constant-time implementation
- All dependencies from crates.io (auditable)

**Recommendation:** Consider running `cargo audit` in CI/CD pipeline.

---

## 6. Recommendations

### 6.1 Code Improvements (Low Priority)

1. **Windows Name Validation Enhancement**

   Current validation at `windows.rs:1603-1609` only checks for empty names. Consider adding:
   ```rust
   fn validate_windows_name(name: &str) -> Result<()> {
       if name.is_empty() { return Err(...); }
       // Reject registry-unsafe characters
       if name.contains('\0') || name.contains('\\') {
           return Err(...);
       }
       Ok(())
   }
   ```
   **Risk:** Low - Windows registry names are inherently more permissive.

2. **Audit Logging Option**

   Consider adding optional structured logging for enterprise deployments:
   - Log all modification operations
   - Include timestamp, user, operation, target
   - Could write to syslog (macOS) or Event Log (Windows)

3. **Rate Limiting for Scans**

   Large startup folders could cause slow operations. Consider:
   - Progress indication for long operations
   - Configurable scan limits for automated use

### 6.2 Deployment Recommendations

1. **Principle of Least Privilege**
   - Run user-level operations without sudo/admin
   - Only elevate for system-level modifications
   - Consider separate user/admin binaries for enterprise

2. **Baseline Tracking**
   ```bash
   # Create baseline
   startctl list --json > /var/log/startctl-baseline.json

   # Compare for drift detection
   startctl list --json | diff - /var/log/startctl-baseline.json
   ```

3. **CI/CD Integration**
   - Add `cargo audit` to build pipeline
   - Run tests with `STARTCTL_DEBUG=1` for verbose output
   - Test both user and elevated contexts

### 6.3 Documentation Recommendations

1. Add security considerations to README
2. Document the `--force` flag warning for automated use
3. Document `STARTCTL_DEBUG` for troubleshooting

---

## 7. Test Coverage for Security

### 7.1 Existing Security Tests

| Test | Location | Coverage |
|------|----------|----------|
| `test_validate_name_path_traversal` | macos.rs:853-859 | Path traversal attempts |
| `test_validate_name_injection` | macos.rs:863-868 | XML injection attempts |
| `test_validate_name_edge_cases` | macos.rs:872-877 | Empty, dots, etc. |
| `test_parse_quoted_path` | windows.rs:1821-1825 | Windows path parsing |
| `test_scope_matches` | windows.rs:1845-1850 | Privilege boundaries |

### 7.2 Recommended Additional Tests

```rust
#[test]
fn test_windows_name_with_backslash() {
    // Ensure registry key path separators are rejected
    let result = add_registry_item("foo\\bar");
    assert!(result.is_err());
}

#[test]
fn test_symlink_resolution() {
    // Ensure symlinks don't bypass intended directories
    // Create symlink pointing outside LaunchAgents
    // Verify add() rejects or resolves correctly
}

#[test]
fn test_concurrent_modification() {
    // Test for TOCTOU by simulating concurrent access
    // Verify atomic operations prevent race conditions
}
```

---

## 8. Conclusion

`startctl` demonstrates security-conscious design with:

1. **Strong input validation** preventing path traversal and injection
2. **Proper privilege separation** respecting OS security models
3. **Safe file operations** using atomic writes with correct permissions
4. **Minimal attack surface** with no network or shell execution
5. **Memory safety** via Rust language guarantees

The application is suitable for production use in system administration workflows. The identified low-priority recommendations are enhancements rather than critical fixes.

**Final Risk Rating: LOW**

---

## Appendix A: File Checksums

For verification of reviewed code:

```
src/main.rs:252 lines
src/cli.rs:325 lines
src/error.rs:137 lines
src/types.rs:362 lines
src/platform/macos.rs:879 lines
src/platform/windows.rs:1860 lines
```

## Appendix B: Environment Variables

| Variable | Purpose | Security Impact |
|----------|---------|-----------------|
| `STARTCTL_DEBUG` | Enable verbose logging | Exposes internal paths to stderr |
| `STARTCTL_NO_TASKS` | Skip Task Scheduler scan | Workaround for COM issues |
| `STARTCTL_AUDIT` | Enable audit logging | Logs operations to stderr or file |
| `NO_COLOR` | Disable color output | None |
| `SUDO_UID` | Original user when sudo | Used to preserve user context |
| `SUDO_USER` | Original username when sudo | Used to locate home directory |

## Appendix C: Revision History

| Date | Version | Changes |
|------|---------|---------|
| 2026-01-25 | Round 2 | Full security review, verified VULN-001/002/003 fixes |
| 2026-01-25 | Round 2.1 | Implemented recommendations: Windows name validation, audit logging, CI/CD |

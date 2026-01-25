//! Audit logging for startctl operations
//!
//! Provides optional structured logging for security-sensitive operations.
//! Enabled via the `STARTCTL_AUDIT` environment variable.
//!
//! Log output destinations:
//! - `STARTCTL_AUDIT=stderr` - Write to stderr (default if set without value)
//! - `STARTCTL_AUDIT=/path/to/file` - Append to specified file
//!
//! Log format (JSON Lines):
//! ```json
//! {"timestamp":"2026-01-25T12:00:00Z","operation":"enable","target":"com.example.app","user":"username","elevated":false,"success":true}
//! ```

use serde::Serialize;
use std::io::Write;

/// Audit log entry
#[derive(Debug, Serialize)]
pub struct AuditEntry {
    /// ISO 8601 timestamp
    pub timestamp: String,
    /// Operation performed (enable, disable, add, remove)
    pub operation: String,
    /// Target item name
    pub target: String,
    /// Current user
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Whether running with elevated privileges
    pub elevated: bool,
    /// Whether the operation succeeded
    pub success: bool,
    /// Error message if operation failed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Additional context
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
}

impl AuditEntry {
    /// Create a new audit entry for an operation
    pub fn new(operation: &str, target: &str) -> Self {
        Self {
            timestamp: chrono_lite_now(),
            operation: operation.to_string(),
            target: target.to_string(),
            user: get_current_user(),
            elevated: is_elevated(),
            success: true,
            error: None,
            details: None,
        }
    }

    /// Mark the operation as failed
    pub fn with_error(mut self, error: &str) -> Self {
        self.success = false;
        self.error = Some(error.to_string());
        self
    }

    /// Add details to the entry
    pub fn with_details(mut self, details: &str) -> Self {
        self.details = Some(details.to_string());
        self
    }
}

/// Check if audit logging is enabled
pub fn is_enabled() -> bool {
    std::env::var("STARTCTL_AUDIT").is_ok()
}

/// Log an audit entry
pub fn log(entry: &AuditEntry) {
    if !is_enabled() {
        return;
    }

    let json = match serde_json::to_string(entry) {
        Ok(j) => j,
        Err(_) => return, // Silently fail if serialization fails
    };

    let audit_dest = std::env::var("STARTCTL_AUDIT").unwrap_or_default();

    if audit_dest.is_empty() || audit_dest == "1" || audit_dest.eq_ignore_ascii_case("stderr") {
        // Write to stderr
        let _ = writeln!(std::io::stderr(), "[AUDIT] {}", json);
    } else {
        // Write to file
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&audit_dest)
        {
            let _ = writeln!(file, "{}", json);
        }
    }
}

/// Log a successful operation
pub fn log_success(operation: &str, target: &str) {
    log(&AuditEntry::new(operation, target));
}

/// Log a successful operation with details
pub fn log_success_with_details(operation: &str, target: &str, details: &str) {
    log(&AuditEntry::new(operation, target).with_details(details));
}

/// Log a failed operation
pub fn log_failure(operation: &str, target: &str, error: &str) {
    log(&AuditEntry::new(operation, target).with_error(error));
}

// ============================================================================
// Helper functions
// ============================================================================

/// Get current timestamp in ISO 8601 format (simplified, no external deps)
fn chrono_lite_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};

    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    let secs = duration.as_secs();

    // Calculate date/time components (simplified UTC)
    let days = secs / 86400;
    let remaining = secs % 86400;
    let hours = remaining / 3600;
    let minutes = (remaining % 3600) / 60;
    let seconds = remaining % 60;

    // Calculate year, month, day from days since epoch (1970-01-01)
    // Simplified calculation - good enough for logging
    let mut year = 1970i32;
    let mut remaining_days = days as i32;

    loop {
        let days_in_year = if is_leap_year(year) { 366 } else { 365 };
        if remaining_days < days_in_year {
            break;
        }
        remaining_days -= days_in_year;
        year += 1;
    }

    let days_in_months: [i32; 12] = if is_leap_year(year) {
        [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    } else {
        [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    };

    let mut month = 1;
    for days_in_month in days_in_months.iter() {
        if remaining_days < *days_in_month {
            break;
        }
        remaining_days -= days_in_month;
        month += 1;
    }

    let day = remaining_days + 1;

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, month, day, hours, minutes, seconds
    )
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Get the current username
fn get_current_user() -> Option<String> {
    #[cfg(unix)]
    {
        std::env::var("USER").ok()
    }
    #[cfg(windows)]
    {
        std::env::var("USERNAME").ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

/// Check if running with elevated privileges
fn is_elevated() -> bool {
    #[cfg(unix)]
    {
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(windows)]
    {
        // Simplified check - the real check is in windows.rs
        std::env::var("__STARTCTL_ELEVATED").is_ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_audit_entry_creation() {
        let entry = AuditEntry::new("enable", "com.example.app");
        assert_eq!(entry.operation, "enable");
        assert_eq!(entry.target, "com.example.app");
        assert!(entry.success);
        assert!(entry.error.is_none());
    }

    #[test]
    fn test_audit_entry_with_error() {
        let entry = AuditEntry::new("enable", "com.example.app")
            .with_error("Permission denied");
        assert!(!entry.success);
        assert_eq!(entry.error, Some("Permission denied".to_string()));
    }

    #[test]
    fn test_audit_entry_serialization() {
        let entry = AuditEntry::new("disable", "test.app");
        let json = serde_json::to_string(&entry).unwrap();
        assert!(json.contains("\"operation\":\"disable\""));
        assert!(json.contains("\"target\":\"test.app\""));
        assert!(json.contains("\"success\":true"));
    }

    #[test]
    fn test_timestamp_format() {
        let ts = chrono_lite_now();
        // Should match ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ
        assert!(ts.len() == 20);
        assert!(ts.ends_with('Z'));
        assert!(ts.contains('T'));
    }
}

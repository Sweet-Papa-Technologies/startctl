//! Acting for another user on Windows (`--user-sid`)
//!
//! A service running as LocalSystem that calls startctl on a user's behalf
//! cannot use HKEY_CURRENT_USER or %APPDATA%: for SYSTEM those are SYSTEM's own
//! hive (HKEY_USERS\S-1-5-18) and profile, so the user's Run keys and Startup
//! folder are invisible and every disable fails. With a target user, user-scope
//! registry access goes to `HKEY_USERS\<SID>` and the user Startup folder is
//! taken from that user's profile.
//!
//! The helpers here are pure so they can be tested on any platform.

use crate::error::{Result, StartctlError};
use std::path::{Path, PathBuf};

/// The user startctl acts for, as given on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserTarget {
    /// The user's SID, already checked by [`validate_user_sid`]
    pub sid: String,
    /// The user's profile folder (e.g. `C:\Users\alice`). When absent it is
    /// read from the ProfileList key for the SID.
    pub profile_dir: Option<PathBuf>,
}

/// Check that `sid` is a local or domain user account SID: `S-1-5-21-a-b-c-rid`.
///
/// Nothing else is accepted - not well-known SIDs such as SYSTEM (S-1-5-18),
/// not `..._Classes` hive names - because the SID becomes part of a registry
/// path under HKEY_USERS.
pub fn validate_user_sid(sid: &str) -> Result<()> {
    let invalid = |reason: &str| StartctlError::ConfigError {
        message: format!("invalid user SID '{}': {}", sid, reason),
    };

    let parts: Vec<&str> = sid.split('-').collect();
    if parts.len() != 8 || parts[..4] != ["S", "1", "5", "21"] {
        return Err(invalid("expected S-1-5-21-<n>-<n>-<n>-<rid>"));
    }
    for part in &parts[4..] {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid("sub-authorities must be decimal numbers"));
        }
        // Each sub-authority is a 32-bit value.
        if part.len() > 10 || part.parse::<u32>().is_err() {
            return Err(invalid("sub-authority out of range"));
        }
    }
    Ok(())
}

/// clap value parser for `--user-sid`.
pub fn parse_user_sid(value: &str) -> std::result::Result<String, String> {
    validate_user_sid(value)
        .map(|()| value.to_string())
        .map_err(|e| e.to_string())
}

/// Path under HKEY_USERS of a key that would be `HKCU\<key_path>` for the user.
pub fn user_hive_path(sid: &str, key_path: &str) -> String {
    format!("{}\\{}", sid, key_path.trim_start_matches('\\'))
}

/// Key under HKLM that records where the user's profile lives.
pub fn profile_list_key(sid: &str) -> String {
    format!(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{}",
        sid
    )
}

/// The user's Startup folder inside their profile.
///
/// Built as a string with backslashes so the result is the same on every
/// platform (and testable off Windows). A redirected AppData folder is not
/// followed.
pub fn user_startup_folder(profile_dir: &Path) -> PathBuf {
    let profile = profile_dir.to_string_lossy();
    let profile = profile.trim_end_matches(['\\', '/']);
    PathBuf::from(format!(
        r"{}\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup",
        profile
    ))
}

/// Expand `%NAME%` references (as in a REG_EXPAND_SZ value such as
/// `%SystemDrive%\Users\alice`). Unknown names and a lone `%` are left as they are.
pub fn expand_env_vars(value: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match lookup(name) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_user_sids() {
        assert!(validate_user_sid("S-1-5-21-3623811015-3361044348-30300820-1013").is_ok());
        assert!(validate_user_sid("S-1-5-21-0-0-0-500").is_ok());
        assert!(validate_user_sid("S-1-5-21-4294967295-1-2-3").is_ok());
    }

    #[test]
    fn rejects_everything_else() {
        for sid in [
            "",
            "S-1-5-18",                    // LocalSystem
            "S-1-5-19",                    // LocalService
            "S-1-5-32-544",                // Administrators
            "S-1-5-21-1-2-3",              // too short
            "S-1-5-21-1-2-3-4-5",          // too long
            "S-1-5-21-1-2-3-1013_Classes", // classes hive
            "S-1-5-21-1-2-3-",             // empty rid
            "s-1-5-21-1-2-3-4",            // lower case
            "S-1-5-21-1-2-3-4\\Software",  // path
            "S-1-5-21-1-2-3-4 ",           // trailing space
            "S-1-5-21-+1-2-3-4",           // sign
            "S-1-5-21-4294967296-1-2-3",   // > u32
            "S-1-5-21-1-2-3-12345678901",  // > 10 digits
            "S-1-5-21-１-2-3-4",           // non-ASCII digit
            "..\\..\\S-1-5-21-1-2-3-4",
        ] {
            assert!(validate_user_sid(sid).is_err(), "accepted {:?}", sid);
        }
    }

    #[test]
    fn parse_user_sid_reports_the_reason() {
        assert_eq!(
            parse_user_sid("S-1-5-21-1-2-3-4"),
            Ok("S-1-5-21-1-2-3-4".to_string())
        );
        let err = parse_user_sid("S-1-5-18").unwrap_err();
        assert!(err.contains("S-1-5-18"), "{}", err);
    }

    #[test]
    fn builds_hkey_users_paths() {
        assert_eq!(
            user_hive_path(
                "S-1-5-21-1-2-3-1001",
                r"Software\Microsoft\Windows\CurrentVersion\Run"
            ),
            r"S-1-5-21-1-2-3-1001\Software\Microsoft\Windows\CurrentVersion\Run"
        );
        assert_eq!(
            user_hive_path("S-1-5-21-1-2-3-1001", r"\Software\X-AutorunsDisabled"),
            r"S-1-5-21-1-2-3-1001\Software\X-AutorunsDisabled"
        );
        assert_eq!(
            profile_list_key("S-1-5-21-1-2-3-1001"),
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\S-1-5-21-1-2-3-1001"
        );
    }

    #[test]
    fn builds_the_user_startup_folder() {
        let expected = PathBuf::from(
            r"C:\Users\fofotester\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup",
        );
        assert_eq!(
            user_startup_folder(Path::new(r"C:\Users\fofotester")),
            expected
        );
        assert_eq!(
            user_startup_folder(Path::new(r"C:\Users\fofotester\")),
            expected
        );
    }

    #[test]
    fn expands_profile_image_paths() {
        let env = |name: &str| match name {
            "SystemDrive" => Some("C:".to_string()),
            "SystemRoot" => Some(r"C:\Windows".to_string()),
            _ => None,
        };
        assert_eq!(
            expand_env_vars(r"%SystemDrive%\Users\alice", env),
            r"C:\Users\alice"
        );
        assert_eq!(expand_env_vars(r"C:\Users\bob", env), r"C:\Users\bob");
        assert_eq!(
            expand_env_vars(r"%Unknown%\x%SystemRoot%", env),
            r"%Unknown%\xC:\Windows"
        );
        assert_eq!(expand_env_vars("100%", env), "100%");
        assert_eq!(expand_env_vars("a%%b", env), "a%%b");
    }
}

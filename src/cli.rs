//! Command-line interface definition
//!
//! This module defines the CLI structure using clap derive macros.

use crate::types::ItemScope;
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

/// A cross-platform CLI for managing auto-start programs
///
/// startctl provides a unified interface for managing startup items on macOS
/// (LaunchAgents, LaunchDaemons) and Windows (Registry Run keys, Startup folders,
/// Scheduled Tasks, Services).
///
/// Examples:
///   startctl list                    # List all startup items
///   startctl list --json             # Output as JSON for scripting
///   startctl disable com.example.app # Disable a startup item
///   startctl enable com.example.app  # Re-enable a startup item
#[derive(Parser, Debug)]
#[command(name = "startctl")]
#[command(author, version, about, long_about = None)]
#[command(propagate_version = true)]
#[command(arg_required_else_help = true)]
pub struct Cli {
    /// Output format
    #[arg(global = true, long, value_enum, default_value = "auto")]
    pub color: ColorChoice,

    #[command(subcommand)]
    pub command: Commands,
}

/// Color output choice
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorChoice {
    /// Automatically detect color support
    Auto,
    /// Always use colors
    Always,
    /// Never use colors
    Never,
}

impl ColorChoice {
    /// Determine if colors should be used based on this choice and environment
    pub fn should_use_color(self) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::Auto => {
                // Respect NO_COLOR environment variable
                if std::env::var("NO_COLOR").is_ok() {
                    return false;
                }
                // Check if stdout is a terminal
                console::Term::stdout().is_term()
            }
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// List all startup items
    ///
    /// By default, lists both user and system startup items in a human-readable
    /// table format. Use --json for machine-parseable output.
    ///
    /// Examples:
    ///   startctl list                # List all items
    ///   startctl list --user         # List user items only
    ///   startctl list --system       # List system items only
    ///   startctl list --json         # Output as JSON
    #[command(visible_alias = "ls")]
    List {
        /// Show only user-level startup items
        #[arg(short, long, conflicts_with = "system")]
        user: bool,

        /// Show only system-level startup items (may require elevation)
        #[arg(short, long, conflicts_with = "user")]
        system: bool,

        /// Output as JSON instead of a table
        #[arg(short, long)]
        json: bool,
    },

    /// Enable a startup item
    ///
    /// Re-enables a previously disabled startup item. The item will run
    /// at the next system startup or user login.
    ///
    /// Examples:
    ///   startctl enable com.example.app
    ///   startctl enable "My App"
    Enable {
        /// Name or identifier of the startup item
        #[arg(required = true)]
        name: String,
    },

    /// Disable a startup item
    ///
    /// Disables a startup item without deleting it. The item's configuration
    /// is preserved and can be re-enabled later.
    ///
    /// Examples:
    ///   startctl disable com.example.app
    ///   startctl disable "My App"
    Disable {
        /// Name or identifier of the startup item
        #[arg(required = true)]
        name: String,
    },

    /// Show the current status of a startup item
    ///
    /// Displays whether the item is currently enabled or disabled.
    ///
    /// Examples:
    ///   startctl status com.example.app
    Status {
        /// Name or identifier of the startup item
        #[arg(required = true)]
        name: String,

        /// Output as JSON instead of human-readable text
        #[arg(short, long)]
        json: bool,
    },

    /// Show detailed information about a startup item
    ///
    /// Displays comprehensive information including the executable path,
    /// arguments, configuration file location, and platform-specific details.
    ///
    /// Examples:
    ///   startctl info com.example.app
    ///   startctl info "My App" --json
    Info {
        /// Name or identifier of the startup item
        #[arg(required = true)]
        name: String,

        /// Output as JSON instead of human-readable text
        #[arg(short, long)]
        json: bool,
    },

    /// Add a new startup item
    ///
    /// Creates a new startup item that will run the specified program at
    /// system startup or user login.
    ///
    /// Examples:
    ///   startctl add /usr/local/bin/myapp --name com.example.myapp
    ///   startctl add ./my-script.sh --name my-script --user
    ///   startctl add /path/to/app --name my-app --system
    Add {
        /// Path to the executable to run at startup
        #[arg(required = true)]
        path: PathBuf,

        /// Unique identifier for the startup item
        #[arg(long, required = true)]
        name: String,

        /// Create a user-level startup item (default)
        #[arg(long, conflicts_with = "system")]
        user: bool,

        /// Create a system-level startup item (requires elevation)
        #[arg(long, conflicts_with = "user")]
        system: bool,

        /// Arguments to pass to the executable
        #[arg(long, num_args = 1..)]
        args: Option<Vec<String>>,

        /// Label or description for the startup item
        #[arg(long)]
        label: Option<String>,
    },

    /// Remove a startup item
    ///
    /// Permanently removes a startup item and its configuration. This action
    /// cannot be undone. Consider using 'disable' if you might want to
    /// re-enable the item later.
    ///
    /// Examples:
    ///   startctl remove com.example.app
    ///   startctl remove "My App"
    #[command(visible_alias = "rm")]
    Remove {
        /// Name or identifier of the startup item
        #[arg(required = true)]
        name: String,

        /// Skip confirmation prompt
        #[arg(short, long)]
        force: bool,
    },

    /// Search for startup items by name
    ///
    /// Searches for startup items whose name or label contains the given pattern.
    ///
    /// Examples:
    ///   startctl find docker
    ///   startctl find "google" --json
    Find {
        /// Search pattern (case-insensitive substring match)
        #[arg(required = true)]
        pattern: String,

        /// Show only user-level startup items
        #[arg(short, long, conflicts_with = "system")]
        user: bool,

        /// Show only system-level startup items
        #[arg(short, long, conflicts_with = "user")]
        system: bool,

        /// Output as JSON instead of a table
        #[arg(short, long)]
        json: bool,
    },
}

impl Commands {
    /// Get the item scope from command flags
    pub fn get_scope(&self) -> ItemScope {
        match self {
            Commands::List { user, system, .. } | Commands::Find { user, system, .. } => {
                if *user {
                    ItemScope::User
                } else if *system {
                    ItemScope::System
                } else {
                    ItemScope::All
                }
            }
            Commands::Add { system, .. } => {
                if *system {
                    ItemScope::System
                } else {
                    // Default to user
                    ItemScope::User
                }
            }
            _ => ItemScope::All,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_list() {
        let cli = Cli::parse_from(["startctl", "list"]);
        assert!(matches!(cli.command, Commands::List { .. }));
    }

    #[test]
    fn test_parse_list_json() {
        let cli = Cli::parse_from(["startctl", "list", "--json"]);
        if let Commands::List { json, .. } = cli.command {
            assert!(json);
        } else {
            panic!("Expected List command");
        }
    }

    #[test]
    fn test_parse_enable() {
        let cli = Cli::parse_from(["startctl", "enable", "com.example.app"]);
        if let Commands::Enable { name } = cli.command {
            assert_eq!(name, "com.example.app");
        } else {
            panic!("Expected Enable command");
        }
    }

    #[test]
    fn test_parse_add() {
        let cli = Cli::parse_from([
            "startctl",
            "add",
            "/usr/bin/test",
            "--name",
            "com.example.test",
        ]);
        if let Commands::Add { path, name, .. } = cli.command {
            assert_eq!(path, PathBuf::from("/usr/bin/test"));
            assert_eq!(name, "com.example.test");
        } else {
            panic!("Expected Add command");
        }
    }

    #[test]
    fn test_scope_flags() {
        let cli = Cli::parse_from(["startctl", "list", "--user"]);
        assert_eq!(cli.command.get_scope(), ItemScope::User);

        let cli = Cli::parse_from(["startctl", "list", "--system"]);
        assert_eq!(cli.command.get_scope(), ItemScope::System);

        let cli = Cli::parse_from(["startctl", "list"]);
        assert_eq!(cli.command.get_scope(), ItemScope::All);
    }

    #[test]
    fn test_color_choice() {
        // Note: These tests may behave differently in CI vs local
        assert!(ColorChoice::Always.should_use_color());
        assert!(!ColorChoice::Never.should_use_color());
    }
}

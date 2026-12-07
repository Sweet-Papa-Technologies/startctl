//! startctl - Cross-platform CLI for managing auto-start programs
//!
//! A unified command-line tool for managing startup items on macOS and Windows.

use anyhow::{Context, Result};
use clap::Parser;
use console::style;
use std::io::{self, Write};
use std::process::ExitCode;

use startctl::audit;
use startctl::cli::{Cli, ColorChoice, Commands};
use startctl::error::StartctlError;
use startctl::manager::create_manager_for;
use startctl::output::{OutputFormatter, StatusOutput};
use startctl::types::ItemScope;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // Print error to stderr, with its causes ({:#}): "Failed to disable
            // 'x': Startup item not found: x". The outer context alone hid
            // why, so callers could not tell "not found" from a failure worth
            // retrying.
            let use_color = ColorChoice::Auto.should_use_color();
            if use_color {
                eprintln!("{} {:#}", style("Error:").red().bold(), e);
            } else {
                eprintln!("Error: {:#}", e);
            }

            // Print cause chain for debugging
            if std::env::var("STARTCTL_DEBUG").is_ok() {
                let mut source = e.source();
                while let Some(cause) = source {
                    eprintln!("  Caused by: {}", cause);
                    source = cause.source();
                }
            }

            // Provide helpful hints for common errors
            if let Some(startctl_err) = e.downcast_ref::<StartctlError>() {
                if startctl_err.is_permission_error() {
                    eprintln!();
                    if use_color {
                        eprintln!(
                            "{} For system items, try running with sudo",
                            style("Hint:").cyan()
                        );
                    } else {
                        eprintln!("Hint: For system items, try running with sudo");
                    }
                }
            }

            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();

    // Determine color usage
    let use_color = cli.color.should_use_color();
    let formatter = OutputFormatter::new(use_color);

    // Create the platform-specific manager, acting for --user-sid if given
    let target = cli.user_target().map_err(anyhow::Error::msg)?;
    let manager = create_manager_for(target)?;

    // Warn on unsupported platforms
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if use_color {
            eprintln!(
                "{} startctl is designed for macOS and Windows. Running on {} will not manage startup items.",
                style("Warning:").yellow().bold(),
                std::env::consts::OS
            );
        } else {
            eprintln!(
                "Warning: startctl is designed for macOS and Windows. Running on {} will not manage startup items.",
                std::env::consts::OS
            );
        }
        eprintln!();
    }

    match cli.command {
        Commands::List { user, system, json } => {
            let scope = if user {
                ItemScope::User
            } else if system {
                ItemScope::System
            } else {
                ItemScope::All
            };

            let items = manager.list(scope).context("Failed to list startup items")?;

            if json {
                let output = OutputFormatter::format_json(&items)?;
                println!("{}", output);
            } else {
                println!("{}", formatter.format_table(&items));
            }
        }

        Commands::Enable { name } => {
            match manager.enable(&name) {
                Ok(()) => {
                    audit::log_success("enable", &name);
                    println!("{}", formatter.format_success(&format!("Enabled '{}'", name)));
                }
                Err(e) => {
                    audit::log_failure("enable", &name, &e.to_string());
                    return Err(e).with_context(|| format!("Failed to enable '{}'", name));
                }
            }
        }

        Commands::Disable { name } => {
            match manager.disable(&name) {
                Ok(()) => {
                    audit::log_success("disable", &name);
                    println!(
                        "{}",
                        formatter.format_success(&format!("Disabled '{}'", name))
                    );
                }
                Err(e) => {
                    audit::log_failure("disable", &name, &e.to_string());
                    return Err(e).with_context(|| format!("Failed to disable '{}'", name));
                }
            }
        }

        Commands::Status { name, json } => {
            let status = manager
                .status(&name)
                .with_context(|| format!("Failed to get status of '{}'", name))?;

            if json {
                let output = StatusOutput {
                    name: name.clone(),
                    status,
                };
                println!("{}", OutputFormatter::format_json(&output)?);
            } else {
                println!("{}", formatter.format_status(&name, status));
            }
        }

        Commands::Info { name, json } => {
            let item = manager
                .info(&name)
                .with_context(|| format!("Failed to get info for '{}'", name))?;

            if json {
                println!("{}", OutputFormatter::format_json(&item)?);
            } else {
                println!("{}", formatter.format_info(&item));
            }
        }

        Commands::Add {
            path,
            name,
            user: _,    // user is the default, only check system flag
            system,
            args: _,    // TODO: Implement argument handling
            label: _,   // TODO: Implement label handling
        } => {
            let scope = if system {
                ItemScope::System
            } else {
                ItemScope::User
            };

            // Canonicalize the path
            let canonical_path = path
                .canonicalize()
                .with_context(|| format!("Invalid path: {}", path.display()))?;

            match manager.add(&canonical_path, &name, scope) {
                Ok(()) => {
                    audit::log_success_with_details(
                        "add",
                        &name,
                        &format!("executable={}", canonical_path.display()),
                    );
                    println!(
                        "{}",
                        formatter.format_success(&format!(
                            "Added '{}' -> {}",
                            name,
                            canonical_path.display()
                        ))
                    );
                }
                Err(e) => {
                    audit::log_failure("add", &name, &e.to_string());
                    return Err(e).with_context(|| format!("Failed to add '{}'", name));
                }
            }
        }

        Commands::Remove { name, force } => {
            // Confirm unless --force is specified
            if !force {
                print!(
                    "Are you sure you want to remove '{}'? This cannot be undone. [y/N] ",
                    name
                );
                io::stdout().flush()?;

                let mut input = String::new();
                io::stdin().read_line(&mut input)?;

                if !input.trim().eq_ignore_ascii_case("y") {
                    audit::log_success_with_details("remove", &name, "cancelled_by_user");
                    println!("Cancelled.");
                    return Ok(());
                }
            }

            match manager.remove(&name) {
                Ok(()) => {
                    audit::log_success("remove", &name);
                    println!(
                        "{}",
                        formatter.format_success(&format!("Removed '{}'", name))
                    );
                }
                Err(e) => {
                    audit::log_failure("remove", &name, &e.to_string());
                    return Err(e).with_context(|| format!("Failed to remove '{}'", name));
                }
            }
        }

        Commands::Find {
            pattern,
            user,
            system,
            json,
        } => {
            let scope = if user {
                ItemScope::User
            } else if system {
                ItemScope::System
            } else {
                ItemScope::All
            };

            let items = manager
                .find(&pattern, scope)
                .with_context(|| format!("Failed to search for '{}'", pattern))?;

            if json {
                let output = OutputFormatter::format_json(&items)?;
                println!("{}", output);
            } else if items.is_empty() {
                println!("No items found matching '{}'", pattern);
            } else {
                println!(
                    "Found {} item(s) matching '{}':\n",
                    items.len(),
                    pattern
                );
                println!("{}", formatter.format_table(&items));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cli_parsing() {
        // Just ensure it compiles and basic parsing works
        let result = Cli::try_parse_from(["startctl", "list"]);
        assert!(result.is_ok());
    }

    #[test]
    fn test_cli_help() {
        let result = Cli::try_parse_from(["startctl", "--help"]);
        assert!(result.is_err()); // --help causes an error (but prints help)
    }
}

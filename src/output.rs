//! Output formatting for startctl
//!
//! This module handles formatting output as either human-readable tables
//! with color support, or as JSON for scripting.

use crate::types::{ItemStatus, StartupItem};
use comfy_table::{presets::UTF8_FULL_CONDENSED, Cell, Color, ContentArrangement, Table};
use console::style;
use serde::Serialize;

/// Output formatter configuration
pub struct OutputFormatter {
    /// Whether to use colors in output
    use_color: bool,
}

impl OutputFormatter {
    /// Create a new output formatter
    pub fn new(use_color: bool) -> Self {
        Self { use_color }
    }

    /// Format a list of startup items as a table
    pub fn format_table(&self, items: &[StartupItem]) -> String {
        if items.is_empty() {
            return "No startup items found.".to_string();
        }

        let mut table = Table::new();
        table
            .load_preset(UTF8_FULL_CONDENSED)
            .set_content_arrangement(ContentArrangement::Dynamic)
            .set_header(vec!["Name", "Type", "Status", "Scope", "Path"]);

        for item in items {
            let status_cell = if self.use_color {
                match item.status {
                    ItemStatus::Enabled => Cell::new("enabled").fg(Color::Green),
                    ItemStatus::Disabled => Cell::new("disabled").fg(Color::Red),
                    ItemStatus::Unknown => Cell::new("unknown").fg(Color::Yellow),
                }
            } else {
                Cell::new(item.status.to_string())
            };

            let path = item
                .executable
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "-".to_string());

            // Truncate long paths for display
            let path_display = if path.len() > 50 {
                format!("...{}", &path[path.len() - 47..])
            } else {
                path
            };

            table.add_row(vec![
                Cell::new(&item.name),
                Cell::new(item.item_type.to_string()),
                status_cell,
                Cell::new(item.scope.to_string()),
                Cell::new(path_display),
            ]);
        }

        table.to_string()
    }

    /// Format a list of startup items as JSON
    pub fn format_json<T: Serialize>(data: &T) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(data)
    }

    /// Format a single startup item's status
    pub fn format_status(&self, name: &str, status: ItemStatus) -> String {
        let status_str = if self.use_color {
            match status {
                ItemStatus::Enabled => style("enabled").green().to_string(),
                ItemStatus::Disabled => style("disabled").red().to_string(),
                ItemStatus::Unknown => style("unknown").yellow().to_string(),
            }
        } else {
            status.to_string()
        };

        format!("{}: {}", name, status_str)
    }

    /// Format detailed info for a startup item
    pub fn format_info(&self, item: &StartupItem) -> String {
        let mut output = String::new();

        // Header
        output.push_str(&format!(
            "{}\n",
            if self.use_color {
                style(&item.name).bold().to_string()
            } else {
                item.name.clone()
            }
        ));
        output.push_str(&"=".repeat(item.name.len()));
        output.push('\n');

        // Basic info
        output.push_str(&format!("Type:       {}\n", item.item_type));
        output.push_str(&format!("Scope:      {}\n", item.scope));

        let status_str = if self.use_color {
            match item.status {
                ItemStatus::Enabled => style("enabled").green().to_string(),
                ItemStatus::Disabled => style("disabled").red().to_string(),
                ItemStatus::Unknown => style("unknown").yellow().to_string(),
            }
        } else {
            item.status.to_string()
        };
        output.push_str(&format!("Status:     {}\n", status_str));

        // Executable
        if let Some(exe) = &item.executable {
            output.push_str(&format!("Executable: {}\n", exe.display()));
        }

        // Arguments
        if let Some(args) = &item.arguments {
            if !args.is_empty() {
                output.push_str(&format!("Arguments:  {}\n", args.join(" ")));
            }
        }

        // Location
        output.push_str(&format!("\nLocation\n"));
        output.push_str(&format!("  Path:     {}\n", item.location.path.display()));
        output.push_str(&format!("  Type:     {}\n", item.location.description));

        if item.location.requires_elevation {
            let msg = if self.use_color {
                style("Requires elevation to modify").yellow().to_string()
            } else {
                "Requires elevation to modify".to_string()
            };
            output.push_str(&format!("  Note:     {}\n", msg));
        }

        if item.location.read_only {
            let msg = if self.use_color {
                style("Read-only (system protected)").red().to_string()
            } else {
                "Read-only (system protected)".to_string()
            };
            output.push_str(&format!("  Warning:  {}\n", msg));
        }

        // Platform-specific details
        if let Some(details) = &item.details {
            output.push_str(&format!("\nDetails\n"));
            match details {
                crate::types::ItemDetails::Launchd(launchd) => {
                    if let Some(run_at_load) = launchd.run_at_load {
                        output.push_str(&format!("  Run at load:  {}\n", run_at_load));
                    }
                    if let Some(keep_alive) = launchd.keep_alive {
                        output.push_str(&format!("  Keep alive:   {}\n", keep_alive));
                    }
                    if let Some(process_type) = &launchd.process_type {
                        output.push_str(&format!("  Process type: {}\n", process_type));
                    }
                    if let Some(working_dir) = &launchd.working_directory {
                        output.push_str(&format!("  Working dir:  {}\n", working_dir.display()));
                    }
                    if let Some(stdout) = &launchd.stdout_path {
                        output.push_str(&format!("  Stdout:       {}\n", stdout.display()));
                    }
                    if let Some(stderr) = &launchd.stderr_path {
                        output.push_str(&format!("  Stderr:       {}\n", stderr.display()));
                    }
                    if let Some(env) = &launchd.environment {
                        if !env.is_empty() {
                            output.push_str("  Environment:\n");
                            for (key, value) in env {
                                output.push_str(&format!("    {}={}\n", key, value));
                            }
                        }
                    }
                }
                crate::types::ItemDetails::Registry(reg) => {
                    output.push_str(&format!("  Hive:       {}\n", reg.hive));
                    output.push_str(&format!("  Key:        {}\n", reg.key_path));
                    output.push_str(&format!("  Value name: {}\n", reg.value_name));
                    output.push_str(&format!("  Value data: {}\n", reg.value_data));
                }
                crate::types::ItemDetails::Service(svc) => {
                    output.push_str(&format!("  Service:    {}\n", svc.service_name));
                    if let Some(display) = &svc.display_name {
                        output.push_str(&format!("  Display:    {}\n", display));
                    }
                    output.push_str(&format!("  Start type: {}\n", svc.start_type));
                    if let Some(state) = &svc.current_state {
                        output.push_str(&format!("  State:      {}\n", state));
                    }
                }
            }
        }

        output
    }

    /// Format a success message
    pub fn format_success(&self, message: &str) -> String {
        if self.use_color {
            format!("{} {}", style("✓").green(), message)
        } else {
            format!("OK: {}", message)
        }
    }

    /// Format an error message
    pub fn format_error(&self, message: &str) -> String {
        if self.use_color {
            format!("{} {}", style("✗").red(), message)
        } else {
            format!("Error: {}", message)
        }
    }

    /// Format a warning message
    pub fn format_warning(&self, message: &str) -> String {
        if self.use_color {
            format!("{} {}", style("!").yellow(), message)
        } else {
            format!("Warning: {}", message)
        }
    }
}

/// Wrapper for JSON output of status
#[derive(Serialize)]
pub struct StatusOutput {
    pub name: String,
    pub status: ItemStatus,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ItemLocation, ItemScope, ItemType};

    fn create_test_item() -> StartupItem {
        let location = ItemLocation::new("Test", "/test/path.plist");
        let mut item = StartupItem::new(
            "com.example.test",
            ItemStatus::Enabled,
            ItemType::LaunchAgent,
            ItemScope::User,
            location,
        );
        item.executable = Some(std::path::PathBuf::from("/usr/bin/test"));
        item
    }

    #[test]
    fn test_format_table() {
        let formatter = OutputFormatter::new(false);
        let items = vec![create_test_item()];
        let output = formatter.format_table(&items);

        assert!(output.contains("com.example.test"));
        assert!(output.contains("enabled"));
        assert!(output.contains("LaunchAgent"));
    }

    #[test]
    fn test_format_empty_table() {
        let formatter = OutputFormatter::new(false);
        let output = formatter.format_table(&[]);
        assert_eq!(output, "No startup items found.");
    }

    #[test]
    fn test_format_status() {
        let formatter = OutputFormatter::new(false);
        let output = formatter.format_status("test", ItemStatus::Enabled);
        assert!(output.contains("test"));
        assert!(output.contains("enabled"));
    }

    #[test]
    fn test_format_json() {
        let items = vec![create_test_item()];
        let output = OutputFormatter::format_json(&items).unwrap();
        assert!(output.contains("com.example.test"));
        assert!(output.contains("\"status\": \"enabled\""));
    }

    #[test]
    fn test_format_info() {
        let formatter = OutputFormatter::new(false);
        let item = create_test_item();
        let output = formatter.format_info(&item);

        assert!(output.contains("com.example.test"));
        assert!(output.contains("LaunchAgent"));
        assert!(output.contains("/usr/bin/test"));
    }

    #[test]
    fn test_format_messages() {
        let formatter = OutputFormatter::new(false);

        let success = formatter.format_success("done");
        assert!(success.contains("OK"));

        let error = formatter.format_error("failed");
        assert!(error.contains("Error"));

        let warning = formatter.format_warning("careful");
        assert!(warning.contains("Warning"));
    }
}

//! startctl - Cross-platform startup item management
//!
//! This library provides a unified interface for managing auto-start programs
//! on macOS and Windows.
//!
//! # Example
//!
//! ```no_run
//! use startctl::{create_manager, ItemScope};
//!
//! fn main() -> anyhow::Result<()> {
//!     let manager = create_manager();
//!
//!     // List all user startup items
//!     let items = manager.list(ItemScope::User)?;
//!     for item in items {
//!         println!("{}: {}", item.name, item.status);
//!     }
//!
//!     Ok(())
//! }
//! ```

pub mod audit;
pub mod cli;
pub mod error;
pub mod manager;
pub mod output;
pub mod platform;
pub mod types;
pub mod user_target;

// Re-export commonly used types
pub use error::{Result, StartctlError};
pub use manager::{create_manager, StartupManager};
pub use types::{ItemScope, ItemStatus, ItemType, StartupItem};
pub use user_target::UserTarget;

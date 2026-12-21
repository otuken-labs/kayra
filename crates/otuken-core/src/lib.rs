//! Shared core library for the Otuken developer ecosystem.
//!
//! Provides platform detection, declarative YAML catalog loading,
//! filesystem helpers, and JSON-serializable report models shared by
//! the CLI, TUI, and future GPUI desktop clients.

pub mod backup;
pub mod catalog;
pub mod fs_utils;
pub mod history;
pub mod model;
pub mod platform;
pub mod self_update;
pub mod setup;
pub mod tweaks;
pub mod update;

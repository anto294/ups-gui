//! What every part of ups-gui shares, with no toolkit in it: the client of upsd, the table of UPS
//! models, the settings, the guided setup, the texts, when to notify, when to turn the computer
//! off, the blackouts seen, the report for an issue, what a window shows and how one is started.
//!
//! The tray icon (tray/) and the windows (kde/, gnome/) are programs of their own over this.

pub mod alerts;
pub mod config;
pub mod db;
#[cfg(test)]
mod fake;
pub mod guide;
pub mod health;
pub mod history;
pub mod i18n;
pub mod launch;
pub mod nut;
pub mod report;
pub mod samples;
pub mod setup;
pub mod shutdown;
pub mod upsmon;
pub mod usb;
pub mod view;

/// The version of ups-gui.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where ups-gui lives; its issues are where bugs are reported.
pub const HOMEPAGE: &str = env!("CARGO_PKG_REPOSITORY");

/// Who wrote ups-gui, and holds its copyright.
pub const AUTHOR: &str = "anto294";

/// The copyright line of the page about the application.
pub const COPYRIGHT: &str = "© 2026 anto294";

/// The license of ups-gui, shown from the page about the application.
pub const LICENSE: &str = include_str!("../../LICENSE");

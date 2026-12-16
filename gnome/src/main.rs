//! ups-gui-gnome: the window of ups-gui for GNOME and the other GTK desktops, a libadwaita one.
//!
//! The tray icon, ups-gui, starts it; it can be started by itself too.

mod report;
mod setup;
mod window;

use std::process::ExitCode;

use ups_gui_core::launch;

// ---------------------------
//   main
// ---------------------------
/// Shows the window, on the page the command line asks for, until it is closed.
fn main() -> ExitCode {
    launch::window_main(launch::GNOME_WINDOW, window::run)
}

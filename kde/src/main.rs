//! ups-gui-kde: the window of ups-gui for KDE Plasma and the other Qt desktops, a Kirigami one.
//!
//! The tray icon, ups-gui, starts it; it can be started by itself too.

mod window;

use std::process::ExitCode;

use ups_gui_core::launch;

// ---------------------------
//   main
// ---------------------------
/// Shows the window, on the page the command line asks for, until it is closed.
fn main() -> ExitCode {
    launch::window_main(launch::KDE_WINDOW, window::run)
}

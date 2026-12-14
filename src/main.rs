//! ups-gui: a monitor for a UPS managed by NUT, with a window and a system tray icon.
//!
//! One binary, two roles:
//!   - the resident process: the tray icon, the periodic readings, the notifications;
//!   - `--window`: the window, opened on request by the icon and closed at will.

mod config;
mod db;
mod i18n;
mod icon;
mod nut;
mod theme;
mod tray;
mod window;

use i18n::{t, tf};

/// The options of the command line.
const OPTIONS: [&str; 6] = ["--hidden", "--window", "-h", "--help", "-V", "--version"];

/// The option that names the page the window opens on, and the pages there are.
const PAGE_OPTION: &str = "--page=";

/// The pages of the window; the overview is the first, and the one under the others.
const PAGES: [&str; 4] = ["overview", "details", "settings", "about"];

/// The lock of the resident process: one per session.
const TRAY_LOCK: &str = "ups-gui-tray.lock";

/// The lock of the window: one per session.
const WINDOW_LOCK: &str = "ups-gui-window.lock";

// ---------------------------
//   main
// ---------------------------
/// Reads the command line and takes the role it asks for.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);

    let page = args.iter().find_map(|a| a.strip_prefix(PAGE_OPTION)).unwrap_or_default();
    let known = |a: &String| OPTIONS.contains(&a.as_str()) || a.strip_prefix(PAGE_OPTION).is_some_and(|p| PAGES.contains(&p));
    if let Some(unknown) = args.iter().find(|a| !known(a)) {
        eprintln!("ups-gui: {}\n\n{}", tf("app.unknown_option", &[unknown]), t("app.help"));
        std::process::exit(2);
    }

    if has("-h") || has("--help") {
        println!("{}", t("app.help"));
        return;
    }
    if has("-V") || has("--version") {
        println!("ups-gui {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let hidden = has("--hidden");

    if has("--window") {
        run_window(page);
        return;
    }

    // One resident process per session. When there is one already, this start only opens the window.
    match config::lock(TRAY_LOCK) {
        Some(_lock) => {
            if let Err(e) = tray::run((!hidden).then_some(page)) {
                eprintln!("ups-gui: {e}");
                // Without a system tray it is still of use as a plain window.
                run_window(page);
            }
        }
        None if hidden => {}
        None => run_window(page),
    }
}

// ---------------------------
//   run_window
// ---------------------------
/// Shows the window, on the page asked for, until it is closed; does nothing when one is open already.
fn run_window(page: &str) {
    let Some(_lock) = config::lock(WINDOW_LOCK) else {
        eprintln!("ups-gui: the window is already open");
        return;
    };
    if let Err(e) = window::run(page) {
        eprintln!("ups-gui: {e}");
        std::process::exit(1);
    }
}

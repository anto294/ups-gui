//! ups-gui: a monitor for a UPS managed by NUT. This is its resident program: the system tray
//! icon, the periodic readings, the notifications, and the shutdown of this computer in a
//! blackout when the settings ask for it. Started as root with --setup-nut it sets NUT up.
//!
//! The window is another program, one per family of desktops (ups-gui-kde, ups-gui-gnome), that
//! the icon starts on request: none of the toolkits of a window is loaded here.

mod applet;
mod icon;
mod named;
mod notify;
mod power;
mod renew;
mod saver;
mod setup;
mod theme;
mod tray;
mod trial;

use std::process::ExitCode;

use ups_gui_core::i18n::{t, tf};
use ups_gui_core::setup as guided;
use ups_gui_core::{alerts, config, db, history, i18n, launch, nut, report, samples, shutdown, upsmon};

/// The options of the command line.
const OPTIONS: [&str; 12] = [
    "--hidden",
    "--window",
    "--status",
    "--stop",
    upsmon::OPTION,
    guided::OPTION,
    guided::REPAIR_OPTION,
    report::OPTION,
    "-h",
    "--help",
    "-V",
    "--version",
];

// ---------------------------
//   main
// ---------------------------
/// Reads the command line and takes the role it asks for.
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // As root, and with words of its own after it: nothing else of the command line is read.
    if args.first().is_some_and(|first| first == guided::OPTION) {
        return setup::run(&args[1..]);
    }
    if args.first().is_some_and(|first| first == guided::REPAIR_OPTION) {
        return setup::repair(&args[1..]);
    }
    let has = |flag: &str| args.iter().any(|a| a == flag);

    let page = args.iter().find_map(|a| launch::page_of(a)).unwrap_or_default();
    let known = |a: &String| OPTIONS.contains(&a.as_str()) || launch::page_of(a).is_some() || applet::switch_of(a).is_some();
    if let Some(unknown) = args.iter().find(|a| !known(a)) {
        eprintln!("ups-gui: {}\n\n{}", tf("app.unknown_option", &[unknown]), t("app.help"));
        return ExitCode::from(2);
    }

    if has("-h") || has("--help") {
        println!("{}", t("app.help"));
        return ExitCode::SUCCESS;
    }
    if has("-V") || has("--version") {
        println!("ups-gui {}", ups_gui_core::VERSION);
        return ExitCode::SUCCESS;
    }
    if has(upsmon::OPTION) {
        return upsmon_setup();
    }
    // For the panel of Plasma: what it shows, and its button that stops the shutdown.
    if has("--status") {
        return applet::print_status();
    }
    if let Some((option, on)) = args.iter().find_map(|a| applet::switch_of(a)) {
        return applet::switch(option, on);
    }
    if has("--stop") {
        return if launch::stop_icon() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if has(report::OPTION) {
        print!("{}", report::text());
        return ExitCode::SUCCESS;
    }
    let hidden = has("--hidden");

    if has("--window") {
        return run_window(page);
    }

    // One resident process per session. When there is one already, this start only opens the window.
    match config::lock(config::TRAY_LOCK) {
        Some(_lock) => {
            if let Err(e) = tray::run((!hidden).then_some(page)) {
                eprintln!("ups-gui: {e}");
                // Without a system tray it is still of use as a plain window.
                return run_window(page);
            }
            ExitCode::SUCCESS
        }
        None if hidden => ExitCode::SUCCESS,
        None => run_window(page),
    }
}

// ---------------------------
//   upsmon_setup
// ---------------------------
/// Writes the script that sets upsmon up, to be piped to a shell: on an error, nothing.
fn upsmon_setup() -> ExitCode {
    match config::Config::read().and_then(|cfg| upsmon::script(&cfg)) {
        Ok(script) => {
            print!("{script}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("ups-gui: {e}");
            ExitCode::FAILURE
        }
    }
}

// ---------------------------
//   run_window
// ---------------------------
/// Runs the window of this desktop, on the page asked for, until it is closed.
fn run_window(page: &str) -> ExitCode {
    let Some(mut command) = launch::window_command(page, launch::token().as_deref()) else {
        tray::tell_no_window();
        notify::finish();
        return ExitCode::FAILURE;
    };
    match command.status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("ups-gui: {}", tf("tray.window_failed", &[&e]));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manual_page_has_every_option_and_every_page() {
        // In a manual page a hyphen to be typed is written "\-".
        let manual = include_str!("../../packaging/linux/ups-gui.1").replace("\\-", "-");
        for word in OPTIONS
            .into_iter()
            .chain([launch::PAGE_OPTION])
            .chain(launch::PAGES)
            .chain(applet::SWITCHES)
        {
            assert!(manual.contains(word), "{word} is not in the manual page");
        }
    }
}

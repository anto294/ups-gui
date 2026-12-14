//! How the parts of ups-gui start one another: the tray icon is one program, and each window
//! another, one per family of desktops, so that none carries the toolkit of the other.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

use crate::config;
use crate::i18n::{t, tf};

/// The program of the tray icon and the notifications.
pub const TRAY_PROGRAM: &str = "ups-gui";

/// The window for KDE Plasma and the other Qt desktops: Kirigami.
pub const KDE_WINDOW: &str = "ups-gui-kde";

/// The window for GNOME and the other GTK desktops: libadwaita.
pub const GNOME_WINDOW: &str = "ups-gui-gnome";

/// The desktops, as XDG_CURRENT_DESKTOP names them, whose applications are Qt ones.
const QT_DESKTOPS: [&str; 3] = ["KDE", "LXQt", "DDE"];

/// The option that names the page a window opens on.
pub const PAGE_OPTION: &str = "--page=";

/// The pages of a window; the overview is the first, and the one under the others.
pub const PAGES: [&str; 6] = ["overview", "details", "history", "graphs", "settings", "about"];

/// The lock of the window: one per session, whichever window it is.
const WINDOW_LOCK: &str = "ups-gui-window.lock";

/// The socket the window listens on: a later start asks it there to come forward.
const WINDOW_SOCKET: &str = "ups-gui-window.sock";

/// The longest request the window reads: the name of a page.
const MAX_REQUEST: u64 = 64;

/// How long the window waits for a request to be written, once a connection is made.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

// ---------------------------
//   windows_for
// ---------------------------
/// The window programs in the order to try them on a desktop: its own toolkit first.
fn windows_for(desktop: &str) -> [&'static str; 2] {
    let qt = desktop
        .split(':')
        .any(|name| QT_DESKTOPS.iter().any(|qt| name.eq_ignore_ascii_case(qt)));
    if qt {
        [KDE_WINDOW, GNOME_WINDOW]
    } else {
        [GNOME_WINDOW, KDE_WINDOW]
    }
}

// ---------------------------
//   find
// ---------------------------
/// The first of the directories that has a file of that name.
fn find(program: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter().map(|dir| dir.join(program)).find(|path| path.is_file())
}

/// Where the programs of ups-gui are looked for: beside this one, then along PATH.
fn program_dirs() -> Vec<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let path = std::env::var_os("PATH").unwrap_or_default();
    beside.into_iter().chain(std::env::split_paths(&path)).collect()
}

// ---------------------------
//   tray_program
// ---------------------------
/// The program of the tray icon, for the start at login; None when it is not installed.
pub fn tray_program() -> Option<PathBuf> {
    find(TRAY_PROGRAM, &program_dirs())
}

// ---------------------------
//   window_command
// ---------------------------
/// The command that opens the window of this desktop on a page (empty for the overview); None
/// when no window is installed.
pub fn window_command(page: &str) -> Option<Command> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let dirs = program_dirs();
    let program = windows_for(&desktop).iter().find_map(|name| find(name, &dirs))?;
    let mut command = Command::new(program);
    if !page.is_empty() {
        command.arg(format!("{PAGE_OPTION}{page}"));
    }
    Some(command)
}

// ---------------------------
//   page_of
// ---------------------------
/// The page an argument of the command line names, when it is the page option with a page there is.
pub fn page_of(arg: &str) -> Option<&str> {
    arg.strip_prefix(PAGE_OPTION).filter(|page| PAGES.contains(page))
}

// ---------------------------
//   Requests
// ---------------------------
/// What the window is asked by later starts of ups-gui: to come forward, on a page. The window
/// that holds the lock listens; a start that finds the lock taken asks, and ends.
pub struct Requests {
    /// The socket, in the folder of the session.
    listener: UnixListener,
}

// ---------------------------
//   Requests impl
// ---------------------------
impl Requests {
    /// Starts listening at a path. The window holds the lock: a socket left there is of a
    /// window that is gone, and is replaced.
    fn bind(path: &Path) -> io::Result<Self> {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let listener = UnixListener::bind(path)?;
        // The user's own: the folder of the session is, but its stand-in, the temporary one, is not.
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(Self { listener })
    }

    /// Hands each page asked for to `show`, from a thread of its own, for as long as the
    /// program runs. An empty page asks only for the window to come forward.
    pub fn serve(self, show: impl Fn(String) + Send + 'static) {
        thread::spawn(move || {
            for stream in self.listener.incoming().flatten() {
                if let Some(page) = read_request(&stream) {
                    show(page);
                }
            }
        });
    }
}

/// The page one connection asks for; None for anything that is not a page, or the empty line.
fn read_request(stream: &UnixStream) -> Option<String> {
    stream.set_read_timeout(Some(REQUEST_TIMEOUT)).ok()?;
    let mut line = String::new();
    BufReader::new(stream.take(MAX_REQUEST)).read_line(&mut line).ok()?;
    let page = line.trim();
    (page.is_empty() || PAGES.contains(&page)).then(|| page.to_string())
}

/// Asks the window listening at a path to come forward on a page; false when none answers.
fn ask(path: &Path, page: &str) -> bool {
    UnixStream::connect(path)
        .and_then(|mut stream| stream.write_all(format!("{page}\n").as_bytes()))
        .is_ok()
}

// ---------------------------
//   window_main
// ---------------------------
/// The main of a window program. It reads the command line and keeps the window to one per
/// session: with one open already, it asks that one to come forward and ends. Otherwise it calls
/// `run` with the page to open on and with the requests of later starts, when they can be
/// listened for; `run` returns when the window is closed.
pub fn window_main(program: &str, run: impl FnOnce(&str, Option<Requests>) -> Result<(), String>) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |short: &str, long: &str| args.iter().any(|a| a == short || a == long);
    if has("-h", "--help") {
        println!("{}", tf("app.window_help", &[&program]));
        return ExitCode::SUCCESS;
    }
    if has("-V", "--version") {
        println!("{program} {}", crate::VERSION);
        return ExitCode::SUCCESS;
    }
    if let Some(unknown) = args.iter().find(|a| page_of(a).is_none()) {
        eprintln!(
            "{program}: {}\n\n{}",
            tf("app.unknown_option", &[unknown]),
            tf("app.window_help", &[&program])
        );
        return ExitCode::from(2);
    }
    let page = args.iter().find_map(|a| page_of(a)).unwrap_or_default();

    let socket = config::runtime_dir().join(WINDOW_SOCKET);
    let Some(_lock) = config::lock(WINDOW_LOCK) else {
        if !ask(&socket, page) {
            eprintln!("{program}: {}", t("app.window_open"));
        }
        return ExitCode::SUCCESS;
    };
    match run(page, Requests::bind(&socket).ok()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{program}: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_gets_the_window_of_its_toolkit_first() {
        assert_eq!(windows_for("KDE"), [KDE_WINDOW, GNOME_WINDOW]);
        assert_eq!(windows_for("LXQt"), [KDE_WINDOW, GNOME_WINDOW]);
        assert_eq!(windows_for("GNOME"), [GNOME_WINDOW, KDE_WINDOW]);
        assert_eq!(windows_for("ubuntu:GNOME"), [GNOME_WINDOW, KDE_WINDOW]);
        assert_eq!(windows_for("X-Cinnamon"), [GNOME_WINDOW, KDE_WINDOW]);
        assert_eq!(windows_for(""), [GNOME_WINDOW, KDE_WINDOW]);
    }

    #[test]
    fn a_program_is_found_in_the_first_directory_that_has_it() {
        let base = std::env::temp_dir().join(format!("ups-gui-launch-test-{}", std::process::id()));
        let (first, second) = (base.join("a"), base.join("b"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join(KDE_WINDOW), "").unwrap();
        let dirs = [first.clone(), second.clone()];
        assert_eq!(find(KDE_WINDOW, &dirs), Some(second.join(KDE_WINDOW)));
        assert_eq!(find(GNOME_WINDOW, &dirs), None);
        std::fs::write(first.join(KDE_WINDOW), "").unwrap();
        assert_eq!(find(KDE_WINDOW, &dirs), Some(first.join(KDE_WINDOW)));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_later_start_asks_the_window_for_a_page() {
        let base = std::env::temp_dir().join(format!("ups-gui-requests-test-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let socket = base.join("window.sock");
        // No window listens yet.
        assert!(!ask(&socket, "settings"));
        // A socket left by a window that is gone does not stand in the way.
        std::fs::write(&socket, "").unwrap();
        let (seen, pages) = std::sync::mpsc::channel();
        Requests::bind(&socket).unwrap().serve(move |page| seen.send(page).unwrap());
        assert!(ask(&socket, "settings"));
        assert!(ask(&socket, "nowhere"));
        assert!(ask(&socket, ""));
        let wait = Duration::from_secs(5);
        assert_eq!(pages.recv_timeout(wait).as_deref(), Ok("settings"));
        // What is not a page is dropped: the next one is the empty request, to come forward.
        assert_eq!(pages.recv_timeout(wait).as_deref(), Ok(""));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn only_a_page_there_is_is_taken_from_the_command_line() {
        assert_eq!(page_of("--page=settings"), Some("settings"));
        assert_eq!(page_of("--page=nowhere"), None);
        assert_eq!(page_of("--hidden"), None);
    }
}

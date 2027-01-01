//! How the parts of ups-gui start one another: the tray icon is one program, and each window
//! another, one per family of desktops, so that none carries the toolkit of the other.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

use crate::config::{self, ShutdownAction};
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
pub const PAGES: [&str; 8] = [
    "overview", "details", "history", "graphs", "settings", "setup", "report", "about",
];

/// The lock of the window: one per session, whichever window it is.
const WINDOW_LOCK: &str = "ups-gui-window.lock";

/// The socket the window listens on: a later start asks it there to come forward.
const WINDOW_SOCKET: &str = "ups-gui-window.sock";

/// The socket the tray icon listens on: the window asks it there to try the shutdown.
const TRAY_SOCKET: &str = "ups-gui-tray.sock";

/// What a request to try the shutdown starts with, before the name of the way to turn off.
const TRIAL: &str = "try ";

/// The request that ends the tray icon, from the menu of the window.
pub const QUIT: &str = "quit";

/// The request that stops the countdown to the shutdown, or the trial, from the panel of Plasma.
pub const STOP: &str = "stop";

/// The request to read the settings again at once, changed by the panel of Plasma.
pub const RELOAD: &str = "reload";

/// The longest request read: the name of a page, or of a trial, and a token.
const MAX_REQUEST: u64 = 1024;

/// Where the desktop leaves the token of a click for the program it starts, in its environment: the name on
/// Wayland, and that of before, on X11. With the token a window may come forward: on Wayland none does by
/// itself, and the desktop only says that it is ready.
const TOKENS: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

/// How long a request is waited for once a connection is made.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

// ---------------------------
//   windows_for
// ---------------------------
/// The window programs in the order to try them on a desktop: its own toolkit first. The package that
/// has one has the same name.
pub fn windows_for(desktop: &str) -> [&'static str; 2] {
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
//   desktop
// ---------------------------
/// The desktop of this session, as XDG_CURRENT_DESKTOP names it; empty when nothing says it.
pub fn desktop() -> String {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()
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
/// The command that opens the window of this desktop on a page (empty for the overview), with the token
/// of the click that asks for it; None when no window is installed.
pub fn window_command(page: &str, token: Option<&str>) -> Option<Command> {
    let dirs = program_dirs();
    let program = windows_for(&desktop()).iter().find_map(|name| find(name, &dirs))?;
    let mut command = Command::new(program);
    if !page.is_empty() {
        command.arg(format!("{PAGE_OPTION}{page}"));
    }
    give_token(&mut command, token);
    Some(command)
}

/// Gives a program the token of the click that asks for it. The one that this program was started with is
/// of another click: the icon runs for days.
fn give_token(command: &mut Command, token: Option<&str>) {
    for name in TOKENS {
        match token {
            Some(token) => command.env(name, token),
            None => command.env_remove(name),
        };
    }
}

// ---------------------------
//   token
// ---------------------------
/// The token of the click that started this program; None when there is none. It is read from what the
/// program was started with: GTK takes it out of the environment before the program begins.
pub fn token() -> Option<String> {
    token_in(&fs::read("/proc/self/environ").ok()?)
}

/// The token in an environment as /proc gives it, with a zero after each variable.
fn token_in(environment: &[u8]) -> Option<String> {
    let variables = || {
        environment
            .split(|byte| *byte == 0)
            .filter_map(|variable| std::str::from_utf8(variable).ok()?.split_once('='))
    };
    TOKENS
        .iter()
        .find_map(|wanted| variables().find(|(name, value)| name == wanted && !value.is_empty()))
        .map(|(_, token)| token.to_string())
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
/// What one program of ups-gui is asked by another of the session: a line, and for a window to come
/// forward the token of the click below it. The window that holds the lock is asked by later starts to
/// come forward, on a page; the tray icon is asked by the window to try the shutdown.
pub struct Requests {
    /// The socket, in the folder of the session.
    listener: UnixListener,
    /// Whether a line is a request there is: the others are dropped.
    known: fn(&str) -> bool,
}

// ---------------------------
//   Requests impl
// ---------------------------
impl Requests {
    /// Starts listening at a path. The program holds its lock: a socket left there is of one that
    /// is gone, and is replaced.
    fn bind(path: &Path, known: fn(&str) -> bool) -> io::Result<Self> {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        // The socket is the user's own from its first instant. The folder of the session is, but its
        // stand-in, the temporary one, is open to all: there the socket is made in a folder of the
        // user's own, and moved to its place only once no one else can reach it.
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let private = path.with_file_name(format!(".{}.{}", name.to_string_lossy(), std::process::id()));
        let made = private.join(name);
        let folder = fs::DirBuilder::new().mode(0o700).create(&private);
        if folder.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::AlreadyExists) {
            // Left by a program of the same number that ended before it could take it away.
            fs::remove_dir_all(&private)?;
            fs::DirBuilder::new().mode(0o700).create(&private)?;
        } else {
            folder?;
        }
        let listener = UnixListener::bind(&made).and_then(|listener| {
            fs::set_permissions(&made, fs::Permissions::from_mode(0o600))?;
            fs::rename(&made, path)?;
            Ok(listener)
        });
        let _ = fs::remove_file(&made);
        let _ = fs::remove_dir(&private);
        Ok(Self {
            listener: listener?,
            known,
        })
    }

    /// Hands each request to `take`, with the token of the click when there is one, from a thread of its
    /// own, for as long as the program runs. To the window it is the name of a page, or nothing only to
    /// come forward.
    pub fn serve(self, take: impl Fn(String, Option<String>) + Send + 'static) {
        thread::spawn(move || {
            for stream in self.listener.incoming().flatten() {
                if let Some((request, token)) = read_request(&stream).filter(|(line, _)| (self.known)(line)) {
                    take(request, token);
                }
            }
        });
    }
}

/// The line one connection sends, and the token below it; None when nothing comes.
fn read_request(stream: &UnixStream) -> Option<(String, Option<String>)> {
    stream.set_read_timeout(Some(REQUEST_TIMEOUT)).ok()?;
    let mut lines = BufReader::new(stream.take(MAX_REQUEST)).lines();
    let request = lines.next()?.ok()?.trim().to_string();
    let token = lines.next().and_then(Result::ok).map(|token| token.trim().to_string());
    Some((request, token.filter(|token| !token.is_empty())))
}

/// Whether a line asks for a page, or with nothing in it only for the window to come forward.
fn is_page(line: &str) -> bool {
    line.is_empty() || PAGES.contains(&line)
}

/// Sends a request to the program listening at a path; false when none answers.
fn ask(path: &Path, request: &str) -> bool {
    UnixStream::connect(path)
        .and_then(|mut stream| stream.write_all(format!("{request}\n").as_bytes()))
        .is_ok()
}

// ---------------------------
//   The trial of the shutdown
// ---------------------------
/// The requests of the window to the tray icon, which holds its lock: to try the shutdown, or to
/// end. None when they cannot be listened for.
pub fn trials() -> Option<Requests> {
    Requests::bind(&config::runtime_dir().join(TRAY_SOCKET), is_for_icon).ok()
}

/// Whether a line is a request the tray icon takes.
fn is_for_icon(line: &str) -> bool {
    line == QUIT || line == STOP || line == RELOAD || trial_of(line).is_some()
}

/// Ends the tray icon, as the user asked from the window; false when none runs.
pub fn quit_icon() -> bool {
    ask(&config::runtime_dir().join(TRAY_SOCKET), QUIT)
}

/// Stops the countdown to the shutdown, or the trial, as the user asked from the panel of Plasma;
/// false when no icon runs.
pub fn stop_icon() -> bool {
    ask(&config::runtime_dir().join(TRAY_SOCKET), STOP)
}

/// Has the tray icon read the settings again at once; false when none runs.
pub fn reload_icon() -> bool {
    ask(&config::runtime_dir().join(TRAY_SOCKET), RELOAD)
}

/// How the computer is to turn off in the trial a request asks for.
pub fn trial_of(request: &str) -> Option<ShutdownAction> {
    let name = request.strip_prefix(TRIAL)?;
    ShutdownAction::ALL.into_iter().find(|action| action.name() == name)
}

/// Asks the tray icon to try the shutdown, without turning the computer off. What comes of it is
/// said in words: to look at the notice, or that the icon does not run.
pub fn try_shutdown(action: ShutdownAction) -> &'static str {
    let socket = config::runtime_dir().join(TRAY_SOCKET);
    if ask(&socket, &format!("{TRIAL}{}", action.name())) {
        t("trial.started")
    } else {
        t("trial.no_icon")
    }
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
        // The token goes with the request: this program ends, and it is the other that has a window.
        if !ask(&socket, &format!("{page}\n{}", token().unwrap_or_default())) {
            eprintln!("{program}: {}", t("app.window_open"));
        }
        return ExitCode::SUCCESS;
    };
    match run(page, Requests::bind(&socket, is_page).ok()) {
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
    fn a_window_has_the_token_of_its_own_click_alone() {
        let given = |token| {
            let mut command = Command::new("window");
            give_token(&mut command, token);
            let mut names: Vec<_> = command
                .get_envs()
                .map(|(name, value)| (name.to_owned(), value.map(ToOwned::to_owned)))
                .collect();
            names.sort();
            names
        };
        // Taken away is not the same as left as it is.
        let [old, new] = ["DESKTOP_STARTUP_ID".into(), "XDG_ACTIVATION_TOKEN".into()];
        assert_eq!(given(None), [(old, None), (new, None)]);
        assert!(given(Some("abc")).iter().all(|(_, value)| *value == Some("abc".into())));
        // GNOME makes them with the name of the program, spaces and all.
        let wayland = b"A=\xff\0DESKTOP_STARTUP_ID=old\0XDG_ACTIVATION_TOKEN=gnome-shell/UPS Monitor/1_TIME42\0LANG=it\0";
        assert_eq!(token_in(wayland).as_deref(), Some("gnome-shell/UPS Monitor/1_TIME42"));
        assert_eq!(
            token_in(b"XDG_ACTIVATION_TOKEN=\0DESKTOP_STARTUP_ID=x11\0").as_deref(),
            Some("x11")
        );
        assert_eq!(token_in(b"HOME=/home/a\0"), None);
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
        Requests::bind(&socket, is_page)
            .unwrap()
            .serve(move |page, token| seen.send((page, token)).unwrap());
        assert!(ask(&socket, "settings"));
        assert!(ask(&socket, "nowhere"));
        assert!(ask(&socket, ""));
        assert!(ask(&socket, "\ngnome-shell-1882-ups-gui_TIME42"));
        assert!(ask(&socket, "history\n"));
        let next = || {
            let (page, token) = pages.recv_timeout(Duration::from_secs(5)).unwrap();
            (page, token.unwrap_or_default())
        };
        assert_eq!(next(), ("settings".into(), String::new()));
        // What is not a page is dropped: the next one is the empty request, to come forward.
        assert_eq!(next(), (String::new(), String::new()));
        assert_eq!(next(), (String::new(), "gnome-shell-1882-ups-gui_TIME42".into()));
        assert_eq!(next(), ("history".into(), String::new()));
        // The user's own, and nothing else is left beside it.
        assert_eq!(std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(&base).unwrap().count(), 1);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_trial_is_asked_for_by_the_way_to_turn_off() {
        assert_eq!(trial_of("try poweroff"), Some(ShutdownAction::PowerOff));
        assert_eq!(trial_of("try hibernate"), Some(ShutdownAction::Hibernate));
        assert_eq!(trial_of("try reboot"), None);
        assert_eq!(trial_of("poweroff"), None);
        assert_eq!(trial_of(""), None);
        // The icon takes those and its three words, and nothing else.
        assert!(is_for_icon("try poweroff") && is_for_icon(QUIT) && is_for_icon(STOP) && is_for_icon(RELOAD));
        assert!(!is_for_icon("quit now") && !is_for_icon("settings") && !is_for_icon(""));
    }

    #[test]
    fn only_a_page_there_is_is_taken_from_the_command_line() {
        assert_eq!(page_of("--page=settings"), Some("settings"));
        assert_eq!(page_of("--page=nowhere"), None);
        assert_eq!(page_of("--hidden"), None);
    }
}

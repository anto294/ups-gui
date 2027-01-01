//! The system tray icon (StatusNotifierItem: KDE, and the other desktops that support it) and
//! the notifications on power changes. It runs as the resident process; the window is another one.

use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use serde_json::json;

use crate::alerts::{Alerts, Conditions};
use crate::applet::Applet;
use crate::config::{Config, ShutdownAction, ShutdownWhen};
use crate::db;
use crate::history;
use crate::i18n::{one_line, t, tf};
use crate::icon;
use crate::launch;
use crate::named::Icons;
use crate::notify;
use crate::nut::{self, Level, UpsData};
use crate::power::{self, Wakes, Word, Words};
use crate::renew::Renewal;
use crate::samples;
use crate::saver::Saver;
use crate::shutdown::{Keeper, Step};
use crate::theme::Scheme;
use crate::trial::Trial;

/// The sizes the icon is drawn at; the desktop picks the one that fits its panel.
const ICON_SIZES: [i32; 4] = [22, 32, 48, 64];

/// How long the UPS has to be there again after a sleep of the computer, before it is said to be lost:
/// its driver, or the network, starts again meanwhile.
const BACK_AFTER_SLEEP: Duration = Duration::from_secs(60);

/// The size of the coloured icon of the panel of Plasma, which scales it to its own.
const PICTURE_SIZE: u32 = 64;

// ---------------------------
//   UpsTray
// ---------------------------
/// What the icon shows.
// Independent facts, each with a line of the panel of its own: no state machine is hidden in them.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, PartialEq)]
struct UpsTray {
    /// The last reading, or why it failed; None before the first one.
    state: Option<Result<UpsData, String>>,
    /// The look of the icon, by the settings and the desktop theme.
    look: icon::Look,
    /// The battery icons of the desktop, for the minimal look; None to draw it here.
    named: Option<Icons>,
    /// Whether the interface is the advanced one; the easy one says less, in plain words.
    advanced: bool,
    /// Whether this computer shuts down when the battery runs out: upsmon does it, or ups-gui.
    shutdown: bool,
    /// Whether the countdown to the shutdown runs, or that of a trial, which the panel can stop.
    counting: bool,
    /// Whether the power saver of the system is held for the blackout.
    saving: bool,
    /// Whether the notifications are on, for the switch of the panel of Plasma.
    notify: bool,
    /// Whether the power saver is to be held in a blackout, for the switch of the panel of Plasma.
    save_power: bool,
}

// ---------------------------
//   UpsTray impl
// ---------------------------
impl UpsTray {
    /// One line on the state, whatever it is.
    fn summary(&self) -> String {
        match &self.state {
            None => t("tray.connecting").into(),
            Some(Ok(d)) => d.summary(),
            Some(Err(_)) => t("tray.unreachable").into(),
        }
    }

    /// What the coloured icon draws: the state, the charge, and whether it charges.
    fn drawn(&self) -> (Option<Level>, Option<u8>, bool) {
        match &self.state {
            Some(Ok(d)) => (Some(d.level()), d.charge_percent(), d.is_charging()),
            // No reading yet, or none that came: the barred battery.
            _ => (None, None, false),
        }
    }

    /// The coloured icon, for the panel of Plasma: a name for its look, and the picture as PNG.
    fn picture(&self) -> (String, impl FnOnce() -> Vec<u8>) {
        let (level, charge, charging) = self.drawn();
        let name = format!(
            "{}-{}-{}-{:?}",
            level.map_or_else(|| "none".into(), |level| format!("{level:?}")),
            charge.map_or_else(|| "full".into(), |charge| charge.to_string()),
            if charging { "charging" } else { "idle" },
            self.look.style,
        )
        .to_lowercase();
        let look = self.look;
        (name, move || {
            icon::png(PICTURE_SIZE, &icon::render(PICTURE_SIZE, level, charge, charging, look))
        })
    }

    /// The tooltip: a title and a line under it, in plain text.
    fn tip(&self) -> (String, String) {
        match &self.state {
            Some(Ok(d)) if self.advanced => (d.model(), d.summary()),
            Some(Ok(d)) => (d.plain_state().0, d.detail_lines(false).join(" · ")),
            Some(Err(e)) => (t("tray.unreachable").to_string(), e.clone()),
            None => (t("app.name").to_string(), self.summary()),
        }
    }

    /// What the panel of Plasma shows, as the JSON object it reads: the same as the icon and its
    /// menu, in the same words, with the name of its icon in the theme of the desktop.
    /// `picture` is the file of the coloured icon, for the look that is not the minimal one.
    fn status(&self, picture: Option<String>) -> String {
        let reading = self.state.as_ref().map(|state| state.as_ref().ok());
        // Breeze names its icons as most themes do: where it is not the theme, they are still found.
        let icons = self.named.unwrap_or(Icons::Breeze { leaf: false });
        let icon =
            picture.unwrap_or_else(|| reading.map_or_else(|| "battery-missing".into(), |data| icons.name(data, self.saving)));
        // What the reading says: a title, the state, a sentence, the charge and the other values.
        let mut status = match &self.state {
            Some(Ok(d)) => {
                // The charge and the load are bars, and are not said again below them.
                let charge_name = t(if self.advanced { "value.charge" } else { "easy.charge" });
                let rows: Vec<_> = d
                    .details(self.advanced)
                    .into_iter()
                    .filter(|(label, _)| label != charge_name && label != t("value.load"))
                    .map(|(label, value)| json!({ "label": label, "value": value }))
                    .collect();
                let (heading, state, note) = if self.advanced {
                    (d.model(), d.status_text(), String::new())
                } else {
                    let (title, note) = d.plain_state();
                    (title, String::new(), note)
                };
                json!({
                    "heading": heading,
                    "state": state,
                    "note": note,
                    "charge": d.charge_percent(),
                    "chargeText": d.charge_text().unwrap_or_default(),
                    "charging": d.is_charging(),
                    "load": d.number("ups.load").map(|load| load.round().clamp(0.0, 100.0) as u8),
                    "loadText": d.load_text().unwrap_or_default(),
                    "loadLabel": t(if self.advanced { "value.load" } else { "tray.load" }),
                    "rows": rows,
                })
            }
            Some(Err(e)) => json!({ "heading": t("tray.unreachable"), "note": e }),
            None => json!({ "heading": t("tray.connecting") }),
        };
        let mut notes = Vec::new();
        if self.saving {
            notes.push(t("saver.on").to_string());
        }
        if matches!(self.state, Some(Ok(_))) && !self.shutdown {
            notes.push(format!("{}: {}", t("shutdown.label"), t("shutdown.off")));
        }
        let (tip, tip_more) = self.tip();
        // The panel stands out while there is something to see to: a blackout, a UPS that does not
        // protect or cannot be reached, a shutdown on its way.
        let urgent = self.counting
            || match &self.state {
                Some(Ok(d)) => !matches!(d.level(), Level::Online | Level::Testing),
                Some(Err(_)) => true,
                None => false,
            };
        let more = json!({
            "title": t("app.name"),
            "icon": icon,
            "urgent": urgent,
            "notes": notes,
            "tooltip": tip,
            "tooltipSub": tip_more,
            "counting": self.counting,
            // What the panel can turn on and off, as the settings do: the name of its option too.
            "switches": [
                { "option": "--save-power", "label": t("tray.save_power"), "on": self.save_power },
                { "option": "--notify", "label": t("tray.notify"), "on": self.notify },
            ],
            "open": t("tray.open"),
            "configure": t("tray.configure"),
            "stop": t("shutdown.stop"),
        });
        if let (Some(status), serde_json::Value::Object(more)) = (status.as_object_mut(), more) {
            status.extend(more);
        }
        status.to_string()
    }
}

// ---------------------------
//   Item
// ---------------------------
/// The icon in the bar of a desktop where a click opens its panel (the menu), as the right button does; or,
/// without `MENU`, where a click is for the program, and opens the window.
struct Item<const MENU: bool>(UpsTray);

// ---------------------------
//   ksni::Tray for Item
// ---------------------------
impl<const MENU: bool> ksni::Tray for Item<MENU> {
    const MENU_ON_ACTIVATE: bool = MENU;

    fn activate(&mut self, _x: i32, _y: i32) {
        open_window("", ksni::current_xdg_activation_token().as_deref());
    }

    fn id(&self) -> String {
        "ups-gui".into()
    }

    fn title(&self) -> String {
        t("app.name").into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Hardware
    }

    fn icon_name(&self) -> String {
        // The desktop takes the name before the picture, when there is one.
        match self.0.named {
            Some(icons) if self.0.look.minimal => {
                let reading = self.0.state.as_ref().map(|state| state.as_ref().ok());
                // Before the first reading nothing is known: the picture, drawn barred, is enough.
                reading.map_or_else(String::new, |data| icons.name(data, self.0.saving))
            }
            _ => String::new(),
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let (level, charge, charging) = self.0.drawn();
        ICON_SIZES
            .into_iter()
            .map(|size| ksni::Icon {
                width: size,
                height: size,
                data: icon::rgba_to_argb(icon::render(size.unsigned_abs(), level, charge, charging, self.0.look)),
            })
            .collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let (title, description) = self.0.tip();
        ksni::ToolTip {
            title: untagged(&title),
            description: plain(&description),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        // The icon's panel: the desktop draws it, in its own theme.
        let line = |label: String| -> ksni::MenuItem<Self> {
            StandardItem {
                label: menu_label(&label),
                enabled: false,
                ..Default::default()
            }
            .into()
        };
        let mut items = match &self.0.state {
            Some(Ok(d)) => {
                let mut items = if self.0.advanced {
                    vec![line(d.model()), line(d.status_text()), ksni::MenuItem::Separator]
                } else {
                    vec![line(d.plain_state().0), ksni::MenuItem::Separator]
                };
                items.extend(d.detail_lines(self.0.advanced).into_iter().map(line));
                if self.0.saving {
                    items.push(line(t("saver.on").into()));
                }
                if !self.0.shutdown {
                    // Said only when it is news: nothing will shut this computer down.
                    items.push(line(format!("{}: {}", t("shutdown.label"), t("shutdown.off"))));
                }
                items
            }
            _ => vec![line(self.0.summary())],
        };
        if self.0.counting {
            items.extend([
                ksni::MenuItem::Separator,
                StandardItem {
                    label: t("shutdown.stop").into(),
                    icon_name: "dialog-cancel".into(),
                    activate: Box::new(|_| power::tell(Word::Stop)),
                    ..Default::default()
                }
                .into(),
            ]);
        }
        items.extend([
            ksni::MenuItem::Separator,
            StandardItem {
                label: t("tray.open").into(),
                icon_name: "window".into(),
                activate: Box::new(|_| open_window("", ksni::current_xdg_activation_token().as_deref())),
                ..Default::default()
            }
            .into(),
            // No item ends the icon, as no icon of the system has one: pressed by mistake, it would
            // leave the computer with no notice of a blackout, and without the shutdown ups-gui does.
            StandardItem {
                label: t("window.settings").into(),
                icon_name: "preferences-system".into(),
                activate: Box::new(|_| open_window("settings", ksni::current_xdg_activation_token().as_deref())),
                ..Default::default()
            }
            .into(),
        ]);
        items
    }
}

// ---------------------------
//   TrayIcon
// ---------------------------
/// The icon that runs, of the kind that its desktop wants.
enum TrayIcon {
    /// A click opens the menu.
    Menu(Handle<Item<true>>),
    /// A click opens the window.
    Window(Handle<Item<false>>),
}

// ---------------------------
//   TrayIcon impl
// ---------------------------
impl TrayIcon {
    /// Registers the icon on that desktop, as XDG_CURRENT_DESKTOP names it.
    fn start(first: UpsTray, desktop: &str) -> Result<Self, ksni::Error> {
        Ok(if menu_on_click(desktop) {
            Self::Menu(register(Item(first))?)
        } else {
            Self::Window(register(Item(first))?)
        })
    }

    /// Has the icon show that; false when its service ended.
    fn show(&self, next: &UpsTray) -> bool {
        match self {
            Self::Menu(handle) => handle.update(|item| item.0 = next.clone()),
            Self::Window(handle) => handle.update(|item| item.0 = next.clone()),
        }
        .is_some()
    }
}

/// Registers an icon. A missing system tray is no failure: the icon appears as soon as there is one, at login
/// for example, or on GNOME once the AppIndicator extension is turned on.
fn register<const MENU: bool>(item: Item<MENU>) -> Result<Handle<Item<MENU>>, ksni::Error> {
    item.assume_sni_available(true)
        // A name made of the number of the process would be the same after an update, which starts the icon
        // again in its place: the extension of GNOME then takes the new icon for the old one, and away
        // with it.
        .disable_dbus_name(true)
        .spawn()
}

/// Whether a click on an icon opens its menu there. KDE Plasma and GNOME do so for an icon that asks for it.
/// The bar of Cinnamon, and with it that of every Linux Mint, tells the program all the same, and nothing
/// would happen: elsewhere a click opens the window, which every bar knows how to ask for.
fn menu_on_click(desktop: &str) -> bool {
    let named = |wanted: &str| desktop.split(':').any(|name| name.eq_ignore_ascii_case(wanted));
    (named("KDE") || named("GNOME")) && !named("Budgie")
}

// ---------------------------
//   Texts from the server
// ---------------------------
/// A text for a notification's body or a tooltip, which desktops read as markup. What upsd
/// sends (a state, a name, an error) must stay text: a link or a picture in it is not shown as one.
pub fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A text for the title of a tooltip, which is plain by the rules, and which KDE Plasma reads as markup
/// all the same when there is a tag in it: there is none.
fn untagged(text: &str) -> String {
    text.replace('<', "‹").replace('>', "›")
}

/// A text for a line of the menu, where one underscore marks the next letter as the access key:
/// the underscores of a name ("my_ups") are doubled to be shown.
fn menu_label(text: &str) -> String {
    text.replace('_', "__")
}

// ---------------------------
//   open_window
// ---------------------------
/// Opens the window of this desktop as a separate process, on a page when one is named, with the token of
/// the click that asks for it; when a window is open already the new process has it come forward, and ends
/// by itself. With no window installed, says so.
pub fn open_window(page: &str, token: Option<&str>) {
    let Some(mut command) = launch::window_command(page, token) else {
        tell_no_window();
        return;
    };
    match command.spawn() {
        Ok(mut child) => {
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => eprintln!("ups-gui: {}", tf("tray.window_failed", &[&e])),
    }
}

// ---------------------------
//   tell_no_window
// ---------------------------
/// Says that no window is installed, and which package has one. In a notification too: who opened
/// ups-gui from the applications of the desktop sees no terminal.
pub fn tell_no_window() {
    let text = no_window(&launch::desktop());
    eprintln!("ups-gui: {}", one_line(&text));
    notify::message(&text);
}

/// What is said on a desktop with no window installed: the package made for that desktop comes first.
fn no_window(desktop: &str) -> String {
    let [own, other] = launch::windows_for(desktop);
    tf("tray.no_window", &[&own, &other])
}

// ---------------------------
//   run
// ---------------------------
/// Registers the icon, or on Plasma feeds its panel, opens the window when a page is given (empty
/// for the overview) and keeps reading the UPS. Returns when the window asks it to end, or on an
/// error: the icon could not be started, or its service ended.
pub fn run(show_window: Option<&str>) -> Result<(), String> {
    // On Plasma its own panel takes the place of the icon, where it is installed.
    let mut applet = Applet::start();
    let tray = if applet.is_some() {
        None
    } else {
        let first = UpsTray {
            state: None,
            look: icon::Look {
                style: icon::Style::Contrast,
                minimal: false,
            },
            named: None,
            advanced: false,
            shutdown: true,
            counting: false,
            saving: false,
            notify: true,
            save_power: true,
        };
        let started = TrayIcon::start(first, &launch::desktop());
        Some(started.map_err(|e| format!("the tray icon did not start: {e}"))?)
    };
    if let Some(page) = show_window {
        open_window(page, launch::token().as_deref());
    }

    let mut alerts = Alerts::new(samples::any());
    let mut conditions = Conditions::default();
    let mut blackouts = history::Recorder::new();
    let mut readings = samples::Recorder::new();
    let mut keeper = Keeper::default();
    let mut saver = Saver::new();
    let mut renewal = Renewal::new();
    let mut trial: Option<Trial> = None;
    let words = Words::new();
    if let Some(requests) = launch::trials() {
        requests.serve(|request, _| {
            if request == launch::QUIT {
                power::tell(Word::Quit);
            } else if request == launch::STOP {
                power::tell(Word::Stop);
            } else if request == launch::RELOAD {
                power::tell(Word::Reload);
            } else if let Some(action) = launch::trial_of(&request) {
                power::tell(Word::Try(action));
            }
        });
    }
    let mut wakes = Wakes::new();
    let mut woken: Option<Instant> = None;
    let started = Instant::now();
    let scheme = Scheme::new();
    let named = Icons::of_desktop();
    let mut shown: Option<UpsTray> = None;
    // The last settings read, and why the file could not be read at the last turn.
    let mut chosen: Option<Config> = None;
    let mut unreadable: Option<String> = None;
    loop {
        // Read again at each turn: the window, another process, may have changed them. A file that
        // can no longer be read does not undo what the user chose: the last settings read stand.
        let cfg = match Config::read() {
            Ok(cfg) => {
                unreadable = None;
                chosen.insert(cfg).clone()
            }
            Err(error) => {
                if unreadable.as_ref() != Some(&error) {
                    let text = if chosen.is_some() {
                        tf("settings.unreadable_now", &[&error])
                    } else {
                        tf("settings.unreadable", &[&error])
                    };
                    eprintln!("ups-gui: {}", one_line(&text));
                    notify::message(&text);
                    unreadable = Some(error);
                }
                chosen.clone().unwrap_or_default()
            }
        };
        let look = scheme.look(cfg.icon);
        let result = nut::fetch(&cfg.host, cfg.port, &cfg.ups)
            .map(|r| {
                let mut data = r.data;
                db::complete(&mut data, &cfg.model);
                data
            })
            .map_err(|failure| failure.text);
        // What was asked while the reading was on its way comes before what the reading calls for: a
        // server that is slow to answer does not have a shutdown done that was stopped in time.
        let mut read_again = false;
        while let Some(word) = words.heard() {
            // The settings of this turn were read before it was asked.
            read_again |= word == Word::Reload;
            if heed(word, &mut keeper, &mut trial, cfg.notify) {
                return Ok(());
            }
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let slept = wakes.slept();
        if slept {
            blackouts.sleep();
            woken = Some(Instant::now());
        }
        alerts.woken(woken.is_some_and(|since| since.elapsed() < BACK_AFTER_SLEEP));
        if let Some(worse) = blackouts.observe(&result, now) {
            if cfg.notify {
                notify::device(&tf("notify.battery_worse", &[&worse.text()]), worse.is_worn());
            }
        }
        if let Some(alert) = alerts.observe(&result, cfg.warn_runtime) {
            if cfg.notify {
                notify::alert(&alert.text, alert.critical, alert.lasting);
            }
        }
        for alert in conditions.observe(&result) {
            if cfg.notify {
                notify::device(&alert.text, alert.critical);
            }
        }
        // After the notification of this turn: the notice of the shutdown takes its place.
        let gone_by = if slept { keeper.wake() } else { None };
        match keeper.observe(&result, &cfg, started.elapsed().as_secs()) {
            // The notice left on screen by the sleep is gone by: this takes its place.
            Step::Idle => {
                if let Some(text) = gone_by {
                    notify::alert(text, false, false);
                }
            }
            Step::Announce(notice) => {
                // The real one takes the place of a trial.
                trial = None;
                notify::shutdown(&notice);
            }
            Step::CalledOff => notify::alert(t("shutdown.called_off"), false, false),
            Step::Now { again } => {
                // Asked to hibernate once, and still on: it shuts down.
                let action = if again {
                    ShutdownAction::PowerOff
                } else {
                    cfg.shutdown_action
                };
                if let Err(e) = power::turn_off(action) {
                    let text = tf("shutdown.failed", &[&e]);
                    eprintln!("ups-gui: {}", one_line(&text));
                    notify::shutdown(&text);
                }
            }
        }
        saver.observe(&result, cfg.save_power);
        if let Some(tried) = trial.take_if(|trial| trial.is_over()) {
            match tried.outcome() {
                Ok(text) => notify::alert(&text, false, false),
                Err(text) => notify::alert(&text, true, false),
            }
        }
        // They wait for the disk: whatever a blackout calls for is done by now. A new version, which
        // takes the place of this one, finds all on file.
        blackouts.save();
        readings.observe(&result, now);
        renewal.observe(&result, keeper.counting() || trial.is_some());
        // The desktop reads the icon, the tooltip and the menu again at each update: only a
        // reading or a style that differs from the one shown is worth one.
        // One that is not logged in to the UPS hears nothing of it.
        let watched = nut::upsmon_running() && !matches!(&result, Ok(data) if data.watched == Some(false));
        let next = UpsTray {
            state: Some(result),
            look,
            named,
            advanced: cfg.advanced,
            shutdown: cfg.shutdown != ShutdownWhen::Never || watched,
            counting: keeper.counting() || trial.is_some(),
            saving: saver.saving(),
            notify: cfg.notify,
            save_power: cfg.save_power,
        };
        if shown.as_ref() != Some(&next) {
            if tray.as_ref().is_some_and(|tray| !tray.show(&next)) {
                return Err("the tray icon's service ended".into());
            }
            if let Some(applet) = &mut applet {
                let picture = if next.look.minimal {
                    None
                } else {
                    let (name, draw) = next.picture();
                    applet.picture(&name, draw)
                };
                applet.show(&next.status(picture));
            }
            shown = Some(next);
        }
        let pause = match trial {
            _ if read_again => 0,
            Some(_) => 1,
            None => keeper.pause(&cfg),
        };
        if let Some(word) = words.wait(Duration::from_secs(pause)) {
            if heed(word, &mut keeper, &mut trial, cfg.notify) {
                return Ok(());
            }
        }
    }
}

// ---------------------------
//   heed
// ---------------------------
/// Does what the user asks; true when it is for the icon to end. `notify` is whether the settings
/// want the notices of a blackout.
fn heed(word: Word, keeper: &mut Keeper, trial: &mut Option<Trial>, notify: bool) -> bool {
    match word {
        // What runs ends with a word before the icon does: no notice stays on screen to say the
        // computer turns off, with a button that no one hears any more.
        Word::Quit => {
            if trial.take().is_some() {
                notify::alert(t("trial.quit"), false, false);
            } else if keeper.stop().is_some() {
                notify::alert(t("shutdown.quit"), false, false);
            } else {
                notify::close_lasting();
            }
            notify::finish();
            return true;
        }
        Word::Stop if trial.take().is_some() => notify::alert(t("trial.stopped"), false, false),
        Word::Stop => {
            if let Some(text) = keeper.stop() {
                // The notice of the blackout, which that of the shutdown took the place of, is this one
                // now: it stays until the one of the power back.
                notify::alert(text, notify, notify);
            }
        }
        Word::Try(action) if !keeper.counting() => {
            let (started, notice) = Trial::start(action);
            *trial = Some(started);
            notify::shutdown(&notice);
        }
        // To read the settings again takes no more than the next turn.
        Word::Try(_) | Word::Reload => {}
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_from_the_server_stay_text() {
        assert_eq!(
            plain("<a href=\"x\">OL</a> & more"),
            "&lt;a href=\"x\"&gt;OL&lt;/a&gt; &amp; more"
        );
        assert_eq!(untagged("<img src=\"x\"> R&D"), "‹img src=\"x\"› R&D");
        assert_eq!(menu_label("my_ups"), "my__ups");
    }

    #[test]
    fn a_click_opens_the_menu_only_where_the_bar_knows_how() {
        for desktop in ["KDE", "GNOME", "ubuntu:GNOME", "GNOME-Classic:GNOME"] {
            assert!(menu_on_click(desktop), "{desktop}");
        }
        for desktop in ["X-Cinnamon", "XFCE", "MATE", "LXQt", "Budgie:GNOME", ""] {
            assert!(!menu_on_click(desktop), "{desktop}");
        }
    }

    #[test]
    fn with_no_window_the_package_made_for_the_desktop_is_named_first() {
        for (desktop, own, other) in [
            ("ubuntu:GNOME", "ups-gui-gnome", "ups-gui-kde"),
            ("KDE", "ups-gui-kde", "ups-gui-gnome"),
        ] {
            let text = no_window(desktop);
            let at = |name: &str| text.find(name).unwrap();
            assert!(at(own) < at(other), "{desktop}: {text}");
        }
    }
}

//! The system tray icon (StatusNotifierItem: KDE, and the other desktops that support it) and
//! the notifications on power changes. It runs as the resident process; the window is another one.

use std::process::Command;
use std::thread;
use std::time::Duration;

use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;
use notify_rust::{Hint, Notification, Urgency};

use crate::config::{Config, APP_ID};
use crate::db;
use crate::i18n::{t, tf};
use crate::icon;
use crate::nut::{self, Level, UpsData};
use crate::theme::Scheme;

/// Failed readings in a row before the loss of communication is notified.
const FAILURES_BEFORE_ALERT: u32 = 3;

/// The sizes the icon is drawn at; the desktop picks the one that fits its panel.
const ICON_SIZES: [i32; 4] = [22, 32, 48, 64];

// ---------------------------
//   UpsTray
// ---------------------------
/// What the icon shows.
struct UpsTray {
    /// The last reading, or why it failed; None before the first one.
    state: Option<Result<UpsData, String>>,
    /// The look of the icon, by the settings and the desktop theme.
    style: icon::Style,
    /// Whether the interface is the advanced one; the easy one says less, in plain words.
    advanced: bool,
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
}

// ---------------------------
//   ksni::Tray for UpsTray
// ---------------------------
impl ksni::Tray for UpsTray {
    /// The left click opens the panel (the menu), as the right one does.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "ups-gui".into()
    }

    fn title(&self) -> String {
        t("app.name").into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Hardware
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let (level, charge, charging) = match &self.state {
            Some(Ok(d)) => (d.level(), d.charge_percent(), d.has_flag("CHRG")),
            _ => (Level::Unknown, None, false),
        };
        ICON_SIZES
            .into_iter()
            .map(|size| ksni::Icon {
                width: size,
                height: size,
                data: icon::rgba_to_argb(icon::render(size.unsigned_abs(), level, charge, charging, self.style)),
            })
            .collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let (title, description) = match &self.state {
            Some(Ok(d)) if self.advanced => (d.model(), plain(&d.summary())),
            Some(Ok(d)) => (d.plain_state().0, plain(&d.detail_lines(false).join(" · "))),
            Some(Err(e)) => (t("tray.unreachable").to_string(), plain(e)),
            None => (t("app.name").to_string(), self.summary()),
        };
        ksni::ToolTip {
            title,
            description,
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
        let mut items = match &self.state {
            Some(Ok(d)) => {
                let mut items = if self.advanced {
                    vec![line(d.model()), line(d.status_text()), ksni::MenuItem::Separator]
                } else {
                    vec![line(d.plain_state().0), ksni::MenuItem::Separator]
                };
                items.extend(d.detail_lines(self.advanced).into_iter().map(line));
                items
            }
            _ => vec![line(self.summary())],
        };
        items.extend([
            ksni::MenuItem::Separator,
            StandardItem {
                label: t("tray.open").into(),
                icon_name: "window".into(),
                activate: Box::new(|_| open_window("")),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: t("tray.quit").into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|_| std::process::exit(0)),
                ..Default::default()
            }
            .into(),
        ]);
        items
    }
}

// ---------------------------
//   Texts from the server
// ---------------------------
/// A text for a notification's body or a tooltip, which desktops read as markup. What upsd
/// sends (a state, a name, an error) must stay text: a link or a picture in it is not shown as one.
fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A text for a line of the menu, where one underscore marks the next letter as the access key:
/// the underscores of a name ("my_ups") are doubled to be shown.
fn menu_label(text: &str) -> String {
    text.replace('_', "__")
}

// ---------------------------
//   open_window
// ---------------------------
/// Opens the window as a separate process, on a page when one is named; when a window is open
/// already the new process ends by itself.
pub fn open_window(page: &str) {
    let Ok(exe) = std::env::current_exe() else { return };
    let mut command = Command::new(exe);
    command.arg("--window");
    if !page.is_empty() {
        command.arg(format!("--page={page}"));
    }
    match command.spawn() {
        Ok(mut child) => {
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => eprintln!("ups-gui: cannot open the window: {e}"),
    }
}

// ---------------------------
//   Notifier
// ---------------------------
/// Decides when to notify, from one reading to the next.
struct Notifier {
    /// The level of the last good reading.
    last_level: Level,
    /// Failed readings in a row.
    failures: u32,
    /// Whether the loss of communication was notified, so that its end is too.
    lost_notified: bool,
}

// ---------------------------
//   Notifier impl
// ---------------------------
impl Notifier {
    /// A notifier that has seen nothing yet.
    fn new() -> Self {
        Self {
            last_level: Level::Unknown,
            failures: 0,
            lost_notified: false,
        }
    }

    /// Takes a reading and gives the notification it calls for, if any.
    fn observe(&mut self, result: &Result<UpsData, String>) -> Option<(String, Urgency)> {
        match result {
            Ok(d) => {
                let level = d.level();
                let was_on_battery = matches!(self.last_level, Level::OnBattery | Level::LowBattery);
                let back = || (t("notify.back").to_string(), Urgency::Normal);
                let out = if level == self.last_level {
                    self.lost_notified.then(back)
                } else if level == Level::LowBattery {
                    Some((tf("notify.low", &[&d.summary()]), Urgency::Critical))
                } else if level == Level::OnBattery && self.last_level != Level::LowBattery {
                    Some((tf("notify.on_battery", &[&d.summary()]), Urgency::Critical))
                } else if level == Level::Online && was_on_battery {
                    Some((t("notify.restored").to_string(), Urgency::Normal))
                } else {
                    self.lost_notified.then(back)
                };
                self.last_level = level;
                self.failures = 0;
                self.lost_notified = false;
                out
            }
            Err(e) => {
                self.failures += 1;
                if self.failures == FAILURES_BEFORE_ALERT && !self.lost_notified {
                    self.lost_notified = true;
                    Some((tf("notify.lost", &[e]), Urgency::Normal))
                } else {
                    None
                }
            }
        }
    }
}

// ---------------------------
//   notify
// ---------------------------
/// Sends a desktop notification; a failure is only logged.
fn notify(text: &str, urgency: Urgency) {
    let shown = Notification::new()
        .appname(t("app.name"))
        .summary(t("app.name"))
        .body(&plain(text))
        .icon(APP_ID)
        // The desktop entry: the desktop files the notification under the application.
        .hint(Hint::DesktopEntry(APP_ID.into()))
        .urgency(urgency)
        .show();
    if let Err(e) = shown {
        eprintln!("ups-gui: notification not sent: {e}");
    }
}

// ---------------------------
//   run
// ---------------------------
/// Registers the icon, opens the window when a page is given (empty for the overview) and keeps
/// reading the UPS. Returns only on an error: the icon could not be
/// started, or its service ended.
pub fn run(show_window: Option<&str>) -> Result<(), String> {
    // A missing system tray is no failure: the icon appears as soon as there is one, at login
    // for example, or on GNOME once the AppIndicator extension is turned on.
    let handle = UpsTray {
        state: None,
        style: icon::Style::Contrast,
        advanced: false,
    }
    .assume_sni_available(true)
    .spawn()
    .map_err(|e| format!("the tray icon did not start: {e}"))?;
    if let Some(page) = show_window {
        open_window(page);
    }

    let mut notifier = Notifier::new();
    let scheme = Scheme::new();
    let mut shown: Option<(Result<UpsData, String>, icon::Style, bool)> = None;
    loop {
        // Read again at each turn: the window, another process, may have changed them.
        let cfg = Config::load();
        let style = scheme.style(cfg.icon);
        let result = nut::fetch(&cfg.host, cfg.port, &cfg.ups).map(|r| {
            let mut data = r.data;
            db::complete(&mut data, &cfg.model);
            data
        });
        if let Some((text, urgency)) = notifier.observe(&result) {
            if cfg.notify {
                notify(&text, urgency);
            }
        }
        // The desktop reads the icon, the tooltip and the menu again at each update: only a
        // reading or a style that differs from the one shown is worth one.
        let next = (result, style, cfg.advanced);
        if shown.as_ref() != Some(&next) {
            let (state, style, advanced) = next.clone();
            let updated = handle.update(|tray| {
                tray.state = Some(state);
                tray.style = style;
                tray.advanced = advanced;
            });
            if updated.is_none() {
                return Err("the tray icon's service ended".into());
            }
            shown = Some(next);
        }
        thread::sleep(Duration::from_secs(cfg.interval.clamp(1, 300)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A good reading with that ups.status.
    // A Result, as the notifier takes a reading.
    #[allow(clippy::unnecessary_wraps)]
    fn data(status: &str) -> Result<UpsData, String> {
        let mut d = UpsData::default();
        d.vars.insert("ups.status".into(), status.into());
        Ok(d)
    }

    #[test]
    fn texts_from_the_server_stay_text() {
        assert_eq!(
            plain("<a href=\"x\">OL</a> & more"),
            "&lt;a href=\"x\"&gt;OL&lt;/a&gt; &amp; more"
        );
        assert_eq!(menu_label("my_ups"), "my__ups");
    }

    #[test]
    fn notifies_on_transitions_only() {
        let mut n = Notifier::new();
        assert!(n.observe(&data("OL")).is_none());
        assert!(n.observe(&data("OL CHRG")).is_none());
        assert!(n.observe(&data("OB DISCHRG")).unwrap().0.contains("Mains power lost"));
        assert!(n.observe(&data("OB DISCHRG")).is_none());
        assert!(n.observe(&data("OB LB")).unwrap().0.contains("almost empty"));
        assert!(n.observe(&data("OL")).unwrap().0.contains("Mains power restored"));

        let err = Err("x".to_string());
        assert!(n.observe(&err).is_none());
        assert!(n.observe(&err).is_none());
        assert!(n.observe(&err).unwrap().0.contains("lost: x"));
        assert!(n.observe(&err).is_none());
        assert!(n
            .observe(&data("OL"))
            .unwrap()
            .0
            .contains("Communication with the UPS restored"));
        assert!(n.observe(&data("OL")).is_none());
    }
}

//! The system tray icon (StatusNotifierItem: KDE, and the other desktops that support it) and
//! the notifications on power changes. It runs as the resident process; the window is another one.

use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;
use notify_rust::{Hint, Notification, Urgency};

use crate::alerts::Alerts;
use crate::config::{Config, APP_ID};
use crate::db;
use crate::history::Recorder;
use crate::i18n::{t, tf};
use crate::icon;
use crate::launch;
use crate::nut::{self, UpsData};
use crate::theme::Scheme;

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
    /// Whether upsmon runs here, to shut this computer down when the battery runs out.
    shutdown: bool,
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
            Some(Ok(d)) => (Some(d.level()), d.charge_percent(), d.has_flag("CHRG")),
            // No reading yet, or none that came: the barred battery.
            _ => (None, None, false),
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
                if !self.shutdown {
                    // Said only when it is news: nothing will shut this computer down.
                    items.push(line(format!("{}: {}", t("shutdown.label"), t("shutdown.off"))));
                }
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
/// Opens the window of this desktop as a separate process, on a page when one is named; when a
/// window is open already the new process ends by itself. With no window installed, says so.
pub fn open_window(page: &str) {
    let Some(mut command) = launch::window_command(page) else {
        eprintln!("ups-gui: {}", t("tray.no_window"));
        notify(t("tray.no_window"), Urgency::Normal);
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
        shutdown: true,
    }
    .assume_sni_available(true)
    .spawn()
    .map_err(|e| format!("the tray icon did not start: {e}"))?;
    if let Some(page) = show_window {
        open_window(page);
    }

    let mut alerts = Alerts::new();
    let mut blackouts = Recorder::new();
    let scheme = Scheme::new();
    let mut shown: Option<(Result<UpsData, String>, icon::Style, bool, bool)> = None;
    loop {
        // Read again at each turn: the window, another process, may have changed them.
        let cfg = Config::load();
        let style = scheme.style(cfg.icon);
        let result = nut::fetch(&cfg.host, cfg.port, &cfg.ups).map(|r| {
            let mut data = r.data;
            db::complete(&mut data, &cfg.model);
            data
        });
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        blackouts.observe(&result, now);
        if let Some(alert) = alerts.observe(&result) {
            if cfg.notify {
                let urgency = if alert.critical { Urgency::Critical } else { Urgency::Normal };
                notify(&alert.text, urgency);
            }
        }
        // The desktop reads the icon, the tooltip and the menu again at each update: only a
        // reading or a style that differs from the one shown is worth one.
        let next = (result, style, cfg.advanced, nut::upsmon_running());
        if shown.as_ref() != Some(&next) {
            let (state, style, advanced, shutdown) = next.clone();
            let updated = handle.update(|tray| {
                tray.state = Some(state);
                tray.style = style;
                tray.advanced = advanced;
                tray.shutdown = shutdown;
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

    #[test]
    fn texts_from_the_server_stay_text() {
        assert_eq!(
            plain("<a href=\"x\">OL</a> & more"),
            "&lt;a href=\"x\"&gt;OL&lt;/a&gt; &amp; more"
        );
        assert_eq!(menu_label("my_ups"), "my__ups");
    }
}

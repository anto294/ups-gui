//! The light or dark theme of the desktop, to choose the icon when its style is automatic.
//! The XDG portal tells it (org.freedesktop.appearance color-scheme), on KDE, GNOME and the others,
//! and signals its changes.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

use crate::applet::is_plasma;
use crate::config::IconStyle;
use crate::icon::{Look, Style};
use crate::launch;

/// The portal: its name on the bus, its object and the interface of the settings.
const PORTAL: (&str, &str, &str) = (
    "org.freedesktop.portal.Desktop",
    "/org/freedesktop/portal/desktop",
    "org.freedesktop.portal.Settings",
);

/// The setting asked for: its namespace and its key.
const SETTING: (&str, &str) = ("org.freedesktop.appearance", "color-scheme");

/// How many times the first value is asked for, and the pause between two: at login the portal
/// may start after ups-gui does.
const FIRST_TRIES: (u32, Duration) = (12, Duration::from_secs(5));

// ---------------------------
//   Scheme
// ---------------------------
/// The colour scheme of the desktop, kept current by a thread of its own: the portal may take
/// long to answer, and the readings of the UPS must never wait for it.
pub struct Scheme {
    /// The portal's number: 1 prefers dark, 2 prefers light, 0 no preference or not known yet.
    number: Arc<AtomicU32>,
    /// Whether the desktop is KDE Plasma.
    plasma: bool,
}

// ---------------------------
//   Scheme impl
// ---------------------------
impl Scheme {
    /// Starts watching the colour scheme.
    pub fn new() -> Self {
        let number = Arc::new(AtomicU32::new(0));
        let shared = Arc::clone(&number);
        thread::spawn(move || watch(&shared));
        Self {
            number,
            plasma: is_plasma(&launch::desktop()),
        }
    }

    /// The look to draw: the one chosen, with an outline that suits the theme of the moment when it
    /// is not fixed.
    pub fn look(&self, wanted: IconStyle) -> Look {
        let style = match wanted {
            IconStyle::Light => Style::Light,
            IconStyle::Dark => Style::Dark,
            IconStyle::Contrast => Style::Contrast,
            IconStyle::Auto | IconStyle::Minimal => auto_style(dark_from(self.number.load(Ordering::Relaxed)), self.plasma),
        };
        Look {
            style,
            minimal: wanted == IconStyle::Minimal,
        }
    }
}

// ---------------------------
//   watch
// ---------------------------
/// Reads the colour scheme, then follows its changes for as long as the session bus lasts.
fn watch(number: &AtomicU32) {
    let Ok(conn) = Connection::session() else { return };
    // Listen before reading: a change between the two is not lost.
    let changes = Proxy::new(&conn, PORTAL.0, PORTAL.1, PORTAL.2)
        .and_then(|proxy| proxy.receive_signal("SettingChanged"))
        .ok();
    for _ in 0..FIRST_TRIES.0 {
        if let Some(n) = read(&conn) {
            number.store(n, Ordering::Relaxed);
            break;
        }
        thread::sleep(FIRST_TRIES.1);
    }
    for message in changes.into_iter().flatten() {
        let body = message.body();
        let Ok((namespace, key, value)) = body.deserialize::<(String, String, OwnedValue)>() else {
            continue;
        };
        if (namespace.as_str(), key.as_str()) == SETTING {
            if let Some(n) = scheme_number(&value) {
                number.store(n, Ordering::Relaxed);
            }
        }
    }
}

// ---------------------------
//   read
// ---------------------------
/// Asks the portal for the colour scheme; None when there is no portal or no answer.
fn read(conn: &Connection) -> Option<u32> {
    let reply = conn
        .call_method(Some(PORTAL.0), PORTAL.1, Some(PORTAL.2), "ReadOne", &SETTING)
        .ok()?;
    let value: OwnedValue = reply.body().deserialize().ok()?;
    scheme_number(&value)
}

// ---------------------------
//   Helpers
// ---------------------------
/// A dark theme has a dark panel and wants a light icon. With a light one the panel is light for sure on
/// KDE Plasma alone: on Cinnamon and on others it is dark all the same. There, and with no answer, the icon
/// is the one readable anywhere.
fn auto_style(dark: Option<bool>, plasma: bool) -> Style {
    match dark {
        Some(true) => Style::Light,
        Some(false) if plasma => Style::Dark,
        _ => Style::Contrast,
    }
}

/// The portal's values: 1 prefers dark, 2 prefers light, 0 no preference.
fn dark_from(number: u32) -> Option<bool> {
    match number {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// The number inside the answer, which some portals wrap in one more variant.
fn scheme_number(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::U32(n) => Some(*n),
        Value::Value(inner) => scheme_number(inner),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_follows_the_theme_and_falls_back_to_contrast() {
        for (number, on_plasma, elsewhere) in [
            (1, Style::Light, Style::Light),
            (2, Style::Dark, Style::Contrast),
            (0, Style::Contrast, Style::Contrast),
        ] {
            assert_eq!(auto_style(dark_from(number), true), on_plasma);
            assert_eq!(auto_style(dark_from(number), false), elsewhere);
        }
        assert_eq!(scheme_number(&Value::Value(Box::new(Value::U32(1)))), Some(1));
        assert_eq!(scheme_number(&Value::Str("x".into())), None);
    }
}

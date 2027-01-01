//! The texts of the interface, in English or in the language of the session.
//!
//! i18n/en.toml is the reference and the other files of i18n/ its translations, all embedded. A text is asked
//! for by its key, section and name ("tray.open"); what a translation lacks stays in English.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::{LazyLock, OnceLock};

/// The English texts: the reference.
const ENGLISH: &str = include_str!("../../i18n/en.toml");

/// The translations there are: the language code a locale starts with, and the embedded file.
const TRANSLATIONS: &[(&str, &str)] = &[
    ("it", include_str!("../../i18n/it.toml")),
    ("de", include_str!("../../i18n/de.toml")),
    ("fr", include_str!("../../i18n/fr.toml")),
    ("es", include_str!("../../i18n/es.toml")),
    ("pt", include_str!("../../i18n/pt.toml")),
];

/// The code of the reference.
const ENGLISH_CODE: &str = "en";

/// The language told by who started the program, when the environment does not have it.
static TOLD: OnceLock<String> = OnceLock::new();

/// Every text by its key, in the language of the session.
static TEXTS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut texts = parse(ENGLISH);
    if let Some((_, file)) = translation(TOLD.get().unwrap_or(&locale())) {
        texts.extend(parse(file));
    }
    texts
});

// ---------------------------
//   The language
// ---------------------------
/// The code of the language the texts are in: "en", "it".
pub fn language() -> &'static str {
    translation(&locale()).map_or(ENGLISH_CODE, |(code, _)| code)
}

/// Has the texts in a language, by its code, whatever the environment says: a program started as
/// root has that of the system. It counts before the first text is asked for; a code of no
/// translation is English.
pub fn speak(code: &str) {
    let _ = TOLD.set(code.to_string());
}

// ---------------------------
//   t
// ---------------------------
/// The text of a key; the key itself when no file has it (a test keeps that from happening).
pub fn t(key: &'static str) -> &'static str {
    TEXTS.get(key).map_or(key, String::as_str)
}

// ---------------------------
//   text
// ---------------------------
/// The text of a key that is not known when compiling, as the interface asks for its labels.
pub fn text(key: &str) -> Option<&'static str> {
    TEXTS.get(key).map(String::as_str)
}

// ---------------------------
//   tf
// ---------------------------
/// The text of a key with its {0}, {1}… replaced by the values given.
pub fn tf(key: &'static str, values: &[&dyn Display]) -> String {
    // One pass over the text: a value that itself holds "{1}" is not filled in again.
    let mut text = String::new();
    let mut rest = t(key);
    while let Some(open) = rest.find('{') {
        text.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let value = after
            .find('}')
            .and_then(|close| Some((close, values.get(after[..close].parse::<usize>().ok()?)?)));
        if let Some((close, value)) = value {
            text.push_str(&value.to_string());
            rest = &after[close + 1..];
        } else {
            text.push('{');
            rest = after;
        }
    }
    text + rest
}

// ---------------------------
//   capitalized, one_line
// ---------------------------
/// A text with its first letter big: what follows a colon starts small, and may have to stand by itself.
pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// The text of a notification, which has its title on the first line, on one line: for a terminal.
pub fn one_line(text: &str) -> String {
    text.replacen('\n', ": ", 1)
}

// ---------------------------
//   spoken
// ---------------------------
/// Texts shown one under the other as one that is read aloud: the end of a line is a pause for
/// the eye only, so a title gets a full stop. The empty ones are left out.
pub fn spoken(texts: &[impl AsRef<str>]) -> String {
    let mut whole = String::new();
    for text in texts.iter().map(|text| text.as_ref().trim()).filter(|text| !text.is_empty()) {
        if !whole.is_empty() {
            whole.push_str(if whole.ends_with(['.', ':', '?', '!', '…']) {
                " "
            } else {
                ". "
            });
        }
        whole.push_str(text);
    }
    whole
}

// ---------------------------
//   locale
// ---------------------------
/// The locale of the session as the environment names it ("it_IT.UTF-8"); empty when it does not.
/// The tests always run in English, whatever the machine they run on.
fn locale() -> String {
    if cfg!(test) {
        return String::new();
    }
    ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default()
}

// ---------------------------
//   translation
// ---------------------------
/// The code and the file of the translation for a locale, if there is one: "it_IT.UTF-8" gives
/// Italian. A list of languages in order of preference, as LANGUAGE holds ("sv:it:en"), gives
/// the first there is a text for: Italian here, and nothing, which is English, for "en:it".
fn translation(locale: &str) -> Option<(&'static str, &'static str)> {
    for wanted in locale.split(':') {
        let language = wanted.split(['_', '.', '@']).next().unwrap_or_default();
        if language == ENGLISH_CODE || language == "C" {
            return None;
        }
        if let Some(found) = TRANSLATIONS.iter().find(|(code, _)| *code == language) {
            return Some(*found);
        }
    }
    None
}

// ---------------------------
//   parse
// ---------------------------
/// The texts of one file by key. The files are embedded and checked by the tests: one that does
/// not parse gives no texts here.
fn parse(file: &str) -> HashMap<String, String> {
    let mut texts = HashMap::new();
    let Ok(table) = file.parse::<toml::Table>() else {
        return texts;
    };
    for (section, entries) in &table {
        let Some(entries) = entries.as_table() else { continue };
        for (name, text) in entries {
            if let Some(text) = text.as_str() {
                texts.insert(format!("{section}.{name}"), text.to_string());
            }
        }
    }
    texts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sources that ask for texts.
    const SOURCES: &[&str] = &[
        include_str!("alerts.rs"),
        include_str!("config.rs"),
        include_str!("guide.rs"),
        include_str!("health.rs"),
        include_str!("history.rs"),
        include_str!("launch.rs"),
        include_str!("nut.rs"),
        include_str!("samples.rs"),
        include_str!("setup.rs"),
        include_str!("upsmon.rs"),
        include_str!("view.rs"),
        include_str!("../../tray/src/applet.rs"),
        include_str!("../../tray/src/main.rs"),
        include_str!("../../tray/src/notify.rs"),
        include_str!("../../tray/src/renew.rs"),
        include_str!("../../tray/src/saver.rs"),
        include_str!("../../tray/src/setup.rs"),
        include_str!("../../tray/src/tray.rs"),
        include_str!("../../tray/src/trial.rs"),
        include_str!("../../kde/src/window.rs"),
        include_str!("shutdown.rs"),
        include_str!("../../tray/src/power.rs"),
        include_str!("../../kde/qml/Main.qml"),
        include_str!("../../gnome/src/window.rs"),
        include_str!("../../gnome/src/report.rs"),
        include_str!("../../gnome/src/setup.rs"),
    ];

    /// The keys a source asks for: the first argument of each t("…") and tf("…").
    fn keys_used(source: &str) -> Vec<String> {
        let mut keys = Vec::new();
        for call in ["t(", "tf("] {
            for (at, _) in source.match_indices(call) {
                let named = source[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_');
                let rest = source[at + call.len()..].trim_start();
                if named || !rest.starts_with('"') {
                    continue;
                }
                if let Some(end) = rest[1..].find('"') {
                    keys.push(rest[1..=end].to_string());
                }
            }
        }
        keys
    }

    /// The placeholders of a text, in order of appearance.
    fn placeholders(text: &str) -> Vec<String> {
        let mut found: Vec<String> = (0..9).map(|i| format!("{{{i}}}")).filter(|p| text.contains(p)).collect();
        found.sort();
        found
    }

    #[test]
    fn every_text_asked_for_exists() {
        let english = parse(ENGLISH);
        assert!(!english.is_empty());
        let mut used = 0;
        for source in SOURCES {
            for key in keys_used(source) {
                assert!(english.contains_key(&key), "no text for {key}");
                used += 1;
            }
        }
        assert!(used > 50, "only {used} keys found: the scan is broken");
    }

    #[test]
    fn no_text_is_left_that_nothing_shows() {
        for key in parse(ENGLISH).keys() {
            let named = format!("\"{key}\"");
            assert!(SOURCES.iter().any(|source| source.contains(&named)), "nothing shows {key}");
        }
    }

    #[test]
    fn translations_have_the_keys_and_placeholders_of_english() {
        let english = parse(ENGLISH);
        for (code, file) in TRANSLATIONS {
            let translated = parse(file);
            for (key, text) in &english {
                let other = translated.get(key).unwrap_or_else(|| panic!("{code}: {key} is missing"));
                assert_eq!(placeholders(text), placeholders(other), "{code}: {key}");
                // The title of a notification.
                assert_eq!(text.lines().count(), other.lines().count(), "{code}: {key}");
            }
            for key in translated.keys() {
                assert!(english.contains_key(key), "{code}: {key} is not in English");
            }
        }
    }

    #[test]
    fn texts_read_aloud_have_a_pause_between_them() {
        assert_eq!(
            spoken(&["In a long blackout", "The battery lasts.", "", "Where?", "Here"]),
            "In a long blackout. The battery lasts. Where? Here"
        );
        assert_eq!(spoken(&[""]), "");
    }

    #[test]
    fn a_locale_gives_its_language_and_values_fill_a_text() {
        assert!(translation("it_IT.UTF-8").is_some());
        assert!(translation("it:en").is_some());
        assert_eq!(translation("sv:it:en").map(|(code, _)| code), Some("it"));
        assert_eq!(translation("de_AT.UTF-8").map(|(code, _)| code), Some("de"));
        assert!(translation("en:it").is_none());
        // A value is put in once, whatever it holds.
        assert_eq!(tf("error.closed", &[&"{0}{1}"]), "{0}{1} closed the connection");
        assert_eq!(tf("error.no_answer", &[&"{1}", &"x"]), "No valid answer from {1}: x");
        assert!(translation("en_US.UTF-8").is_none());
        assert!(translation("").is_none());
        assert_eq!(t("window.settings"), "Settings");
        assert_eq!(tf("time.hours", &[&1, &"05"]), "1 h 05 min");
        assert_eq!(t("no.such"), "no.such");
    }
}

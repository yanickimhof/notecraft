//! The texts are written for the Mac. On Windows the keys, the names of the system's tools and "Mac"
//! are put right here, in one place.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Longest phrases first: each one is replaced before the shorter words it contains.
const WORDS: &[(&str, &str)] = &[
    ("Kept in your Mac Keychain", "Kept in the Windows Credential Manager"),
    ("dans le Trousseau de votre Mac", "dans le Gestionnaire d'identification de Windows"),
    ("enregistrée dans le trousseau macOS", "enregistrée dans le Gestionnaire d'identification"),
    ("stored in the macOS Keychain", "stored in the Windows Credential Manager"),
    ("in the macOS window", "in the Windows window"),
    ("dans la fenêtre macOS", "dans la fenêtre Windows"),
    ("dans le Finder", "dans l'Explorateur"),
    ("in Finder", "in Explorer"),
    ("in the Keychain", "in Credential Manager"),
    ("to Keychain", "to Credential Manager"),
    ("dans le Trousseau", "dans le Gestionnaire d'identification"),
    ("dans le trousseau", "dans le Gestionnaire d'identification"),
    ("dans le Keychain", "dans le Gestionnaire d'identification"),
    ("another Mac", "another computer"),
    ("un autre Mac", "un autre ordinateur"),
    ("this Mac", "this PC"),
    ("This Mac", "This PC"),
    ("the Mac", "the PC"),
    ("The Mac", "The PC"),
    ("your Mac", "your PC"),
    ("old Mac", "old PC"),
    ("any Mac", "any PC"),
    ("ce Mac", "ce PC"),
    ("Ce Mac", "Ce PC"),
    ("le Mac", "le PC"),
    ("Le Mac", "Le PC"),
    ("du Mac", "du PC"),
    ("votre Mac", "votre PC"),
    ("vieux Mac", "vieux PC"),
    ("tout Mac", "tout PC"),
];

/// Mac key symbols written the Windows way: `⌥⌘P` → `Ctrl+Alt+P`.
fn keys(text: &str) -> String {
    let mut out = String::new();
    let (mut command, mut alt, mut shift) = (false, false, false);
    for c in text.chars() {
        match c {
            '⌘' | '⌃' => command = true,
            '⌥' => alt = true,
            '⇧' => shift = true,
            _ => {
                for (held, name) in [(command, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")] {
                    if held {
                        out.push_str(name);
                    }
                }
                (command, alt, shift) = (false, false, false);
                if c == '↵' {
                    out.push_str("Enter");
                } else {
                    out.push(c);
                }
            }
        }
    }
    out
}

pub fn windows_text(text: &str) -> String {
    let mut out = keys(text);
    for (from, to) in WORDS {
        out = out.replace(from, to);
    }
    out
}

/// `text` as it should read on this system.
pub fn text(text: &'static str) -> &'static str {
    if !cfg!(windows) {
        return text;
    }
    static DONE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut done = DONE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    done.entry(text).or_insert_with(|| Box::leak(windows_text(text).into_boxed_str()))
}

#[cfg(test)]
mod tests {
    use super::windows_text;

    #[test]
    fn keys_are_written_the_windows_way() {
        assert_eq!(windows_text("⌥⌘P"), "Ctrl+Alt+P");
        assert_eq!(windows_text("⌘⇧↑ ⌘⇧↓"), "Ctrl+Shift+↑ Ctrl+Shift+↓");
        assert_eq!(windows_text("Bold (⌘B)"), "Bold (Ctrl+B)");
        assert_eq!(windows_text("⌘↵ save · Esc close"), "Ctrl+Enter save · Esc close");
    }

    #[test]
    fn no_text_of_the_application_names_the_mac_on_windows() {
        for key in crate::i18n::keys() {
            let (en, fr) = crate::i18n::raw(key);
            for text in [windows_text(en), windows_text(fr)] {
                for word in ["⌘", "⌥", "⇧", "Finder", "Keychain", "rousseau"] {
                    assert!(!text.contains(word), "{key}: {text}");
                }
                assert!(!text.split(|c: char| !c.is_alphanumeric()).any(|w| w == "Mac"), "{key}: {text}");
            }
        }
    }
}

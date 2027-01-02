//! The texts are written for the Mac. On Windows the keys, the names of the system's tools and "Mac"
//! are put right here, in one place.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub use notecraft_core::platform::windows_text;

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

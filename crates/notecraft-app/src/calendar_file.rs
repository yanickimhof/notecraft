//! Saving dated cards as a calendar file.

use notecraft_core::DocId;
use notecraft_core::export_ics;
use notecraft_core::fsutil;

use crate::app::{NcApp, reveal};
use crate::i18n::tr;

impl NcApp {
    /// Export the open cards of a board.
    pub(crate) fn export_board_calendar(&mut self, doc: &DocId) {
        let DocId::Database(db) = doc else { return };
        let Some(ws) = &self.ws else { return };
        let Some(title) = ws.dbs.get(db).map(|d| d.schema.title.clone()) else { return };
        let cards = export_ics::board_cards(ws, db);
        self.export_calendar(&cards, &title);
    }

    /// Ask where to save the calendar of these cards (database, card), and write it.
    pub(crate) fn export_calendar(&mut self, cards: &[(String, String)], name: &str) {
        self.flush_save();
        let lang = self.prefs.lang;
        let name = if name.trim().is_empty() { tr(lang, "untitled") } else { name };
        let Some(ws) = &self.ws else { return };
        let calendar = export_ics::calendar(ws, cards, name, jiff::Timestamp::now());
        if calendar.events == 0 {
            let mut msg = tr(lang, "ics_nothing").to_string();
            if calendar.locked > 0 {
                msg = format!("{msg} {} {}", tr(lang, "ics_locked"), calendar.locked);
            }
            return self.notify(msg);
        }
        let file = format!("{}.ics", fsutil::safe_file_name(name));
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr(lang, "ics_export"))
            .set_file_name(file)
            .add_filter("iCalendar", &["ics"])
            .save_file()
        else {
            return;
        };
        match fsutil::atomic_write(&path, calendar.text.as_bytes()) {
            Ok(()) => {
                reveal(&path);
                let mut msg = format!("{} {} ({})", tr(lang, "exported"), path.display(), calendar.events);
                if calendar.locked > 0 {
                    msg = format!("{msg} · {} {}", tr(lang, "ics_locked"), calendar.locked);
                }
                self.notify(msg);
            }
            Err(e) => self.notify_error("export", &e),
        }
    }
}

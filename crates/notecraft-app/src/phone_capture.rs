//! Tasks captured on a phone: the text files it saves in a chosen folder become cards of the inbox.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use notecraft_core::Workspace;
use notecraft_core::blocks;
use notecraft_core::capture_folder::{self, Scan, Watch};

use crate::app::NcApp;
use crate::dbview::DbAction;
use crate::i18n::{Lang, tr};

/// How often the folder is looked at.
const EVERY: Duration = Duration::from_secs(5);
/// A phone's clock may be a little behind.
const CLOCK_SLACK: u64 = 300;

#[derive(Default)]
pub struct PhoneCapture {
    folder: PathBuf,
    watch: Watch,
    running: Option<Receiver<(Watch, Scan)>>,
    last: Option<Instant>,
}

impl PhoneCapture {
    /// Start a pass when one is due, and give the result of a finished one. Reading happens on
    /// another thread: a file still in the cloud is downloaded when read, which can take long.
    fn poll(&mut self, folder: &Path, since: u64) -> Option<Scan> {
        if self.folder != folder {
            *self = PhoneCapture { folder: folder.to_path_buf(), ..Default::default() };
        }
        if let Some(rx) = &self.running {
            return match rx.try_recv() {
                Ok((watch, scan)) => {
                    self.watch = watch;
                    self.running = None;
                    Some(scan)
                }
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    self.running = None;
                    None
                }
            };
        }
        if self.last.is_some_and(|t| t.elapsed() < EVERY) {
            return None;
        }
        self.last = Some(Instant::now());
        let (tx, rx) = channel();
        let mut watch = std::mem::take(&mut self.watch);
        let folder = folder.to_path_buf();
        let since = UNIX_EPOCH + Duration::from_secs(since.saturating_sub(CLOCK_SLACK));
        std::thread::spawn(move || {
            let scan = watch.scan(&folder, since, Instant::now());
            let _ = tx.send((watch, scan));
        });
        self.running = Some(rx);
        None
    }
}

/// Make the cards of the files of a pass; gives how many.
fn take_in(ws: &mut Workspace, scan: &Scan, inbox: &str, lang: Lang, actions: &mut Vec<DbAction>) -> usize {
    let mut made = 0;
    for found in &scan.ready {
        let claimed = match capture_folder::claim(found) {
            Ok(c) => c,
            Err(e) => {
                notecraft_core::log::warn(&format!("capture: {}: {e}", found.path.display()));
                continue;
            }
        };
        if claimed.repeated {
            continue;
        }
        let Some(added) = crate::dbview::add_task(ws, &found.title, inbox, lang, actions) else {
            crate::disk::kept(claimed.undo());
            break;
        };
        made += 1;
        if !found.notes.is_empty()
            && let Some(row) = ws.dbs.get_mut(&added.db).and_then(|d| d.rows.get_mut(&added.row))
        {
            row.blocks = blocks::from_markdown(&found.notes);
            if let Err(e) = ws.save_row(&added.db, &added.row) {
                actions.push(DbAction::Error(e.to_string()));
            }
        }
    }
    made
}

impl NcApp {
    pub(crate) fn poll_phone_capture(&mut self, ctx: &egui::Context) {
        let Some(folder) = self.prefs.capture_folder.clone() else { return };
        let Some(root) = self.ws.as_ref().map(|w| w.root.clone()) else { return };
        if self.shot.is_some() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(if self.phone.running.is_some() { 200 } else { 5000 }));
        let Some(scan) = self.phone.poll(&folder, self.prefs.capture_since) else { return };
        if capture_folder::overlaps(&folder, &root) {
            return;
        }
        let lang = self.prefs.lang;
        let inbox = self.prefs.task_inbox.clone();
        let mut actions = Vec::new();
        let made = self.ws.as_mut().map_or(0, |ws| take_in(ws, &scan, &inbox, lang, &mut actions));
        if !scan.refused.is_empty() {
            self.notify(format!("{} {}", tr(lang, "capture_refused"), scan.refused.join(", ")));
        } else if made > 0 {
            self.notify(format!("{} {made}", tr(lang, "capture_made")));
        }
        self.handle_db_actions(actions);
    }

    /// Ask for the folder the phone saves into.
    fn pick_capture_folder(&mut self) {
        let lang = self.prefs.lang;
        let Some(dir) = rfd::FileDialog::new().set_title(tr(lang, "capture_pick")).pick_folder() else { return };
        if self.ws.as_ref().is_some_and(|w| capture_folder::overlaps(&dir, &w.root)) {
            return self.notify(tr(lang, "capture_in_notes").to_string());
        }
        self.prefs.capture_folder = Some(dir);
        self.prefs.capture_since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    }

    /// The line of the settings that turns capture on and off.
    pub(crate) fn capture_row(&mut self, ui: &mut egui::Ui) {
        use crate::widgets::{srow, text_link, toggle};
        let (pal, lang) = (self.pal, self.prefs.lang);
        let folder = self.prefs.capture_folder.clone();
        let sub = folder.as_ref().map_or(tr(lang, "capture_sub").to_string(), |f| f.display().to_string());
        let mut on = folder.is_some();
        let (mut pick, mut off) = (false, false);
        srow(ui, &pal, tr(lang, "capture_title"), &sub, None, |ui| {
            let r = toggle(ui, &pal, &mut on);
            crate::widgets::a11y(&r, tr(lang, "capture_title"));
            if r.changed() {
                if on {
                    pick = true;
                } else {
                    off = true;
                }
            }
            if folder.is_some() && text_link(ui, &pal, tr(lang, "capture_change")).clicked() {
                pick = true;
            }
        });
        if off {
            self.prefs.capture_folder = None;
        }
        if pick {
            self.pick_capture_folder();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notecraft_core::database::PropKind;

    #[test]
    fn a_dropped_file_becomes_a_card_of_the_inbox_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("notes")).unwrap();
        let drop = dir.path().join("drop");
        std::fs::create_dir_all(&drop).unwrap();
        std::fs::write(drop.join("a.txt"), "Ring the bank tomorrow #urgent\nask for Anna\n").unwrap();
        let mut watch = Watch::default();
        let now = Instant::now();
        watch.scan(&drop, UNIX_EPOCH, now);
        let scan = watch.scan(&drop, UNIX_EPOCH, now + capture_folder::SETTLE);
        let mut actions = Vec::new();
        assert_eq!(take_in(&mut ws, &scan, "", Lang::En, &mut actions), 1);
        assert_eq!(take_in(&mut ws, &scan, "", Lang::En, &mut actions), 0, "the file is gone");
        assert!(actions.is_empty());
        let d = ws.dbs.values().next().unwrap();
        let row = d.live_rows().next().unwrap();
        assert_eq!(row.meta.title, "Ring the bank");
        assert_eq!(row.blocks[0].text, "ask for Anna");
        let labels = d.schema.properties.iter().find(|p| p.kind == PropKind::MultiSelect).unwrap();
        assert_eq!(row.value(labels).display(), "urgent");
        assert!(drop.join("done/a.txt").exists());
    }
}

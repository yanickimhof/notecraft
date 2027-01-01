//! Encrypted pages: the locked screen, the passphrase window and the menu actions.

use crate::app::{GuardAction, NcApp};
use crate::i18n::tr;
use eframe::egui::{self, Id, RichText, Ui};
use notecraft_core::DocId;

#[derive(Clone, PartialEq)]
pub enum VaultAsk {
    /// Choose a passphrase (or enter the existing one) to encrypt this page.
    Encrypt(String),
    /// Enter the passphrase to read this page.
    Unlock(String),
    /// Remove the encryption of a page that has encrypted pages inside it.
    Remove(String),
}

/// Idle time after which the vault closes by itself.
const AUTO_LOCK: std::time::Duration = std::time::Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct VaultUi {
    pub ask: Option<VaultAsk>,
    pass: String,
    confirm: String,
    error: Option<String>,
    focus: bool,
    /// Apply to the pages inside this one too.
    subpages: bool,
    /// What would be encrypted, computed once per choice (it reads every page file).
    preview: Option<(bool, notecraft_core::workspace::VaultReport)>,
}

impl VaultUi {
    pub fn open(&mut self, ask: VaultAsk) {
        *self = VaultUi { ask: Some(ask), focus: true, ..Default::default() };
    }
    fn close(&mut self) {
        *self = VaultUi::default();
    }
}

impl NcApp {
    /// Ask to encrypt the page (the menu entry).
    pub fn ask_encrypt(&mut self, id: &str) {
        self.flush_save();
        // a page that is live on the web comes down before it is encrypted
        if !self.guard_live(GuardAction::Encrypt { id: id.to_string(), subpages: false }) {
            self.open_encrypt(id, false);
        }
    }

    /// The passphrase window for encrypting, with the choice about sub pages already made.
    pub(crate) fn open_encrypt(&mut self, id: &str, subpages: bool) {
        self.vault.open(VaultAsk::Encrypt(id.to_string()));
        self.vault.subpages = subpages;
    }

    /// Close the vault after a while without any key, click or pointer move.
    pub fn auto_lock(&mut self, ctx: &egui::Context) {
        let now = std::time::SystemTime::now();
        // the wall clock also counts the time the computer slept
        let idle = now.duration_since(self.last_input).unwrap_or_default();
        let open = self.ws.as_ref().is_some_and(|w| w.vault_is_open());
        if open && idle >= AUTO_LOCK && !self.busy_writing() {
            self.lock_vault_now();
        }
        if ctx.input(|i| !i.events.is_empty()) {
            self.last_input = now;
        } else if open {
            ctx.request_repaint_after(AUTO_LOCK.saturating_sub(idle).max(std::time::Duration::from_secs(5)));
        }
    }

    /// A recording or an AI request is still writing into a page.
    fn busy_writing(&self) -> bool {
        self.meeting.busy() || self.ai.running.is_some()
    }

    /// Encrypt again what another application changed in an opened file.
    pub(crate) fn save_open_copies(&mut self) {
        let Some(ws) = self.ws.as_mut() else { return };
        let (saved, failed) = self.open_copies.save_back(ws);
        if let (false, Some(ctx)) = (saved.is_empty(), &self.egui_ctx) {
            crate::sealed::forget(ctx);
        }
        if let Some(e) = failed.first() {
            self.notify(e.clone());
        }
    }

    /// Put away everything decrypted: undo steps, pictures, drafts, temporary copies.
    pub(crate) fn forget_decrypted(&mut self) {
        self.save_open_copies();
        self.editor.forget_history(None);
        self.editor.reset_for_doc();
        if let Some(ctx) = &self.egui_ctx {
            crate::sealed::forget(ctx);
        }
        let unsaved = self.open_copies.clear(false);
        if let Some(path) = unsaved.first() {
            let msg = format!("{} {}", tr(self.prefs.lang, "vault_unsaved_copy"), path.display());
            self.notify(msg);
        }
        self.base = None;
        self.ai.draft = None;
        self.ai.ctx = None;
        self.ai.review_kept.clear();
        self.ai.review_md.clear();
        self.present = None;
        self.vault.close();
    }

    /// Forget the passphrase and close every encrypted page.
    pub fn lock_vault_now(&mut self) {
        if self.busy_writing() {
            self.notify(tr(self.prefs.lang, "vault_busy").to_string());
            return;
        }
        self.flush_save();
        self.forget_decrypted();
        if let Some(ws) = self.ws.as_mut() {
            ws.lock_vault();
        }
        self.snapshot_base();
        self.notify(tr(self.prefs.lang, "vault_locked_now").to_string());
    }

    pub fn remove_encryption(&mut self, id: &str) {
        self.flush_save();
        let nested = self.ws.as_ref().is_some_and(|w| {
            w.descendants(&DocId::Page(id.to_string())).iter().any(|d| matches!(d, DocId::Page(p) if w.is_encrypted(p)))
        });
        if nested {
            self.vault.open(VaultAsk::Remove(id.to_string()));
            return;
        }
        self.decrypt_one(id);
    }

    fn decrypt_one(&mut self, id: &str) {
        let res = self.ws.as_mut().map(|w| w.decrypt_page(id));
        match res {
            Some(Err(e)) => self.notify(e.to_string()),
            Some(Ok(())) => self.notify(tr(self.prefs.lang, "vault_removed").to_string()),
            None => {}
        }
    }

    /// What replaces the editor while an encrypted page is locked.
    pub fn locked_page_ui(&mut self, ui: &mut Ui, id: &str) {
        let pal = self.pal;
        let lang = self.prefs.lang;
        // the session passphrase may already be known
        if self.ws.as_mut().is_some_and(|w| w.unlock_page_if_known(id)) {
            return;
        }
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("🔐").size(34.0));
            ui.add_space(6.0);
            ui.label(RichText::new(tr(lang, "vault_page_locked")).size(17.0).strong());
            ui.label(RichText::new(tr(lang, "vault_page_locked_hint")).size(13.0).color(pal.text_secondary));
            ui.add_space(12.0);
            if ui.button(tr(lang, "vault_unlock")).clicked() {
                self.vault.open(VaultAsk::Unlock(id.to_string()));
            }
        });
    }

    pub fn vault_ui(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.vault.ask.clone() else { return };
        let lang = self.prefs.lang;
        let pal = self.pal;
        let (encrypting, removing, id) = match &ask {
            VaultAsk::Encrypt(i) => (true, false, i.clone()),
            VaultAsk::Unlock(i) => (false, false, i.clone()),
            VaultAsk::Remove(i) => (false, true, i.clone()),
        };
        let Some(ws) = self.ws.as_ref() else {
            self.vault.close();
            return;
        };
        let session = ws.session_passphrase();
        let first = encrypting && !ws.has_vault();
        let has_children = ws.descendants(&DocId::Page(id.clone())).iter().any(|d| matches!(d, DocId::Page(_)));
        if encrypting && self.vault.preview.as_ref().is_none_or(|(s, _)| *s != self.vault.subpages) {
            self.vault.preview = Some((self.vault.subpages, ws.encryption_preview(&id, self.vault.subpages)));
        }
        let preview = self.vault.preview.as_ref().map(|(_, p)| p.clone()).filter(|_| encrypting);
        let title_key = match (encrypting, removing) {
            (true, _) => "vault_encrypt_title",
            (_, true) => "vault_remove",
            _ => "vault_unlock",
        };
        // nothing to type when the vault is already open
        let ask_pass = session.is_none();
        let (mut submit, mut cancel) = (false, false);
        let modal = egui::Modal::new(Id::unique("vault")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(tr(lang, title_key)).size(17.0).strong());
            ui.add_space(4.0);
            if first {
                ui.label(RichText::new(tr(lang, "vault_warning")).size(13.0).color(pal.danger));
            } else if encrypting && ask_pass {
                ui.label(RichText::new(tr(lang, "vault_same_pass")).size(13.0).color(pal.text_secondary));
            }
            if has_children && (encrypting || removing) {
                ui.add_space(4.0);
                ui.checkbox(&mut self.vault.subpages, tr(lang, "vault_subpages"));
            }
            if let Some(p) = &preview {
                let line = |key: &str, n: usize| format!("{} : {n}", tr(lang, key));
                ui.add_space(4.0);
                ui.label(RichText::new(line("vault_count_pages", p.pages.len())).size(13.0));
                ui.label(RichText::new(line("vault_count_files", p.files.len())).size(13.0));
                if p.databases > 0 {
                    let text = line("vault_count_databases", p.databases);
                    ui.label(RichText::new(text).size(13.0).color(pal.danger));
                }
                if !p.reshaped.is_empty() {
                    ui.label(RichText::new(tr(lang, "vault_reshaped")).size(13.0).color(pal.danger));
                    for title in p.reshaped.iter().take(5) {
                        ui.label(RichText::new(title).size(12.0).color(pal.text_secondary));
                    }
                }
                if !p.shared.is_empty() {
                    ui.label(RichText::new(tr(lang, "vault_shared")).size(13.0).color(pal.danger));
                    for f in p.shared.iter().take(5) {
                        let name = f.rsplit('/').next().unwrap_or(f);
                        ui.label(RichText::new(name).size(12.0).color(pal.text_secondary));
                    }
                }
            }
            ui.add_space(8.0);
            let mut enter = false;
            if ask_pass {
                let pass = egui::TextEdit::singleline(&mut self.vault.pass)
                    .password(true)
                    .hint_text(tr(lang, "vault_passphrase"))
                    .desired_width(f32::INFINITY);
                let r = ui.add(pass);
                if self.vault.focus {
                    r.request_focus();
                    self.vault.focus = false;
                }
                enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if first {
                    let r2 = ui.add(
                        egui::TextEdit::singleline(&mut self.vault.confirm)
                            .password(true)
                            .hint_text(tr(lang, "vault_confirm"))
                            .desired_width(f32::INFINITY),
                    );
                    enter |= r2.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                }
            }
            if let Some(e) = &self.vault.error {
                ui.add_space(4.0);
                ui.label(RichText::new(e).size(13.0).color(pal.danger));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let label = tr(
                    lang,
                    match (encrypting, removing) {
                        (true, _) => "vault_encrypt",
                        (_, true) => "vault_remove",
                        _ => "vault_unlock",
                    },
                );
                if ui.button(label).clicked() || enter {
                    submit = true;
                }
                if ui.button(tr(lang, "cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel || modal.should_close() {
            self.vault.close();
            return;
        }
        if !submit {
            return;
        }
        let typed = self.vault.pass.clone();
        if first && ask_pass && typed != self.vault.confirm {
            self.vault.error = Some(tr(lang, "vault_mismatch").to_string());
            return;
        }
        let pass = session.unwrap_or(typed);
        let subpages = self.vault.subpages && has_children;
        self.flush_save();
        if encrypting && self.guard_live(GuardAction::Encrypt { id: id.clone(), subpages }) {
            self.vault.close();
            return;
        }
        let res = self.ws.as_mut().map(|w| match (encrypting, removing) {
            (true, _) if subpages => w.encrypt_tree(&id, &pass).map(|_| ()),
            (true, _) => w.encrypt_page(&id, &pass),
            (_, true) if subpages => w.decrypt_tree(&id, &pass).map(|_| ()),
            (_, true) => w.unlock_page(&id, &pass).and_then(|()| w.decrypt_page(&id)),
            _ => w.unlock_page(&id, &pass),
        });
        // whatever changed, older undo steps may link to files that are gone
        if encrypting || removing {
            self.editor.forget_history(None);
            if let Some(w) = self.ws.as_mut() {
                w.take_relinked();
            }
        }
        match res {
            Some(Ok(())) => {
                self.vault.close();
                self.editor.reset_for_doc();
                if encrypting {
                    self.notify(tr(lang, "vault_encrypted").to_string());
                } else if removing {
                    self.notify(tr(lang, "vault_removed").to_string());
                }
            }
            Some(Err(e)) => {
                self.vault.error =
                    Some(if encrypting || removing { e.to_string() } else { tr(lang, "vault_wrong").to_string() });
            }
            None => self.vault.close(),
        }
    }
}

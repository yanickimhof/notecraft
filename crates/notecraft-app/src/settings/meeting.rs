//! Settings, meeting card. Everything has a default that works: what is left is the model that writes the notes
//! (when there is a choice to make), whether voices are recognised and whether the audio is kept.

use super::*;

impl NcApp {
    /// The next thing `/meeting` needs on this Mac and does not have yet.
    fn meeting_missing(&self) -> Option<(&'static str, crate::meeting::MeetingAction, u32)> {
        use crate::meeting::MeetingAction as A;
        use notecraft_meeting::models as m;
        if !m::MODELS.iter().any(|x| x.installed()) {
            let mb = m::MODELS.iter().find(|x| x.id == "turbo-f16").map_or(1600, |x| x.size_mb);
            return Some(("whisper", A::DownloadModel, mb));
        }
        #[cfg(target_os = "macos")]
        {
            if !m::vad_installed() {
                return Some(("vad", A::DownloadVad, 1));
            }
            if !m::speaker_installed() {
                return Some(("speakers", A::DownloadSpeaker, m::SPEAKER_MB));
            }
        }
        if !m::parakeet_installed() {
            return Some(("parakeet", A::DownloadParakeet, m::PARAKEET_MB));
        }
        None
    }

    pub(super) fn meeting_card(&mut self, ui: &mut Ui) {
        use crate::widgets::{cycle, srow, srow_tip, Glyph};
        let pal = self.pal;
        let lang = self.prefs.lang;
        let note = |ui: &mut Ui, text: &str, color: egui::Color32| {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(text).size(12.0).color(color));
            });
        };

        // shown only while something is missing: one button fetches it all, one file after the other
        let download = self.meeting_view().download;
        let missing = self.meeting_missing();
        if let Some((name, frac)) = &download {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.add(egui::ProgressBar::new(*frac).desired_width(300.0).text(format!("{name} {:.0}%", frac * 100.0)));
                if crate::widgets::text_link(ui, &pal, tr(lang, "cancel")).clicked() {
                    self.meeting.installing = None;
                    self.meeting_action(crate::meeting::MeetingAction::CancelDownload);
                }
            });
        } else if let Some((step, action, _)) = missing {
            match self.meeting.installing {
                // the step that was just tried is still missing: it failed or was stopped
                Some(last) if last == step => self.meeting.installing = None,
                Some(_) => {
                    self.meeting.installing = Some(step);
                    self.meeting_action(action);
                }
                None => {
                    let mut go = false;
                    srow(ui, &pal, tr(lang, "meeting_install_row"), "", None, |ui| {
                        go = ui.button(tr(lang, "meeting_install")).clicked();
                    });
                    if self.prefs.ai.network_lockdown {
                        note(ui, tr(lang, "models_locked"), pal.danger);
                    } else if go {
                        if step == "whisper" {
                            self.prefs.meeting.model = "turbo-f16".into();
                        }
                        self.meeting.installing = Some(step);
                        self.meeting_action(action);
                    }
                }
            }
        } else {
            self.meeting.installing = None;
        }
        if let Some(e) = self.meeting_view().error.filter(|e| e.contains(tr(lang, "meeting_download_failed"))) {
            note(ui, &e, pal.danger);
        }

        // the model that writes the notes: a row only when there is more than one to choose from
        if self.prefs.ai.engine == crate::ai_panel::EngineChoice::Ollama {
            let asked = egui::Id::unique("meeting-settings-models-asked");
            if self.ai.models.is_empty() && !ui.ctx().data(|d| d.get_temp::<bool>(asked)).unwrap_or(false) {
                ui.ctx().data_mut(|d| d.insert_temp(asked, true));
                self.refresh_models();
            }
            let chat: Vec<String> = self
                .ai
                .models
                .iter()
                .filter(|m| notecraft_ai::pick_chat_model(std::slice::from_ref(*m)).is_some())
                .cloned()
                .collect();
            if chat.len() > 1 {
                if !chat.contains(&self.prefs.ai.ollama_model) {
                    self.prefs.ai.ollama_model = chat[0].clone();
                }
                srow(ui, &pal, tr(lang, "meeting_notes_model"), "", None, |ui| {
                    let opts: Vec<(String, Glyph, String)> =
                        chat.iter().map(|m| (m.clone(), Glyph::None, m.clone())).collect();
                    cycle(ui, &pal, &mut self.prefs.ai.ollama_model, &opts, true);
                });
            }
        }

        srow_tip(ui, &pal, tr(lang, "meeting_voices_row"), "", None, tr(lang, "meeting_remember_voices_hint"), |ui| {
            if toggle(ui, &pal, &mut self.prefs.meeting.remember_voices).changed() {
                self.meeting.book_cache_reset();
            }
        });
        if self.prefs.meeting.remember_voices {
            #[cfg(target_os = "macos")]
            if notecraft_meeting::models::speaker_installed() {
                let known = notecraft_meeting::voice::load();
                let state = match &known {
                    Some(v) if v.enrolled => tr(lang, "my_voice_enrolled").to_string(),
                    Some(v) => format!("{} ({:.0} min)", tr(lang, "my_voice_known"), v.secs / 60.0),
                    None => tr(lang, "my_voice_unknown").to_string(),
                };
                srow_tip(ui, &pal, tr(lang, "my_voice"), &state, None, tr(lang, "my_voice_hint"), |ui| {
                    if known.is_some() && crate::widgets::text_link(ui, &pal, tr(lang, "my_voice_forget")).clicked() {
                        let _ = notecraft_meeting::voice::forget();
                    }
                    let train =
                        if known.as_ref().is_some_and(|v| v.enrolled) { "my_voice_retrain" } else { "my_voice_train" };
                    if crate::widgets::text_link(ui, &pal, tr(lang, train)).clicked() {
                        self.meeting_action(crate::meeting::MeetingAction::EnrollVoice);
                    }
                });
            }
            // each remembered person can be forgotten alone (the names are read again when the count changes)
            let n = self.voice_book_size();
            let cache_id = egui::Id::unique("voice-book-names");
            let cached: Option<(usize, Vec<String>)> = ui.ctx().data(|d| d.get_temp(cache_id));
            let names = match cached {
                Some((c, v)) if c == n => v,
                _ => {
                    let v = notecraft_meeting::book::Book::load().names();
                    ui.ctx().data_mut(|d| d.insert_temp(cache_id, (n, v.clone())));
                    v
                }
            };
            let mut forget: Option<String> = None;
            for name in &names {
                srow(ui, &pal, name, "", None, |ui| {
                    if ui.button(tr(lang, "meeting_person_forget")).clicked() {
                        forget = Some(name.clone());
                    }
                });
            }
            if let Some(name) = forget {
                let mut book = notecraft_meeting::book::Book::load();
                if book.forget(&name) {
                    let _ = book.save();
                }
                self.meeting.book_cache_reset();
            }
            if names.len() > 1 {
                let mut erase = false;
                srow(ui, &pal, "", "", None, |ui| {
                    erase = ui.button(tr(lang, "meeting_voice_erase")).clicked();
                });
                if erase {
                    self.meeting_action(crate::meeting::MeetingAction::EraseVoices);
                }
            }
        }

        srow_tip(ui, &pal, tr(lang, "meeting_keep_audio"), "", None, tr(lang, "meeting_keep_audio_hint"), |ui| {
            toggle(ui, &pal, &mut self.prefs.meeting.keep_audio);
        });
        // only shown to whoever had switched the notes off, so they can switch them back on
        let was_off = egui::Id::unique("meeting-settings-notes-were-off");
        let p = &mut self.prefs.meeting;
        let mut on = p.notes_ai && p.auto_notes;
        if !on || ui.ctx().data(|d| d.get_temp::<bool>(was_off)).unwrap_or(false) {
            ui.ctx().data_mut(|d| d.insert_temp(was_off, true));
            srow(ui, &pal, tr(lang, "meeting_auto_notes"), "", None, |ui| {
                if toggle(ui, &pal, &mut on).changed() {
                    (p.notes_ai, p.auto_notes) = (on, on);
                }
            });
        }

        // names and terms every meeting should spell right (a word a line or separated by commas)
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new(tr(lang, "meeting_vocabulary")).size(13.0).color(pal.text));
        });
        note(ui, tr(lang, "meeting_vocabulary_sub"), pal.text_faint);
        ui.add(
            egui::TextEdit::multiline(&mut self.prefs.meeting.vocabulary)
                .hint_text(tr(lang, "meeting_vocabulary_hint"))
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(10.0);
        let cloud = self.prefs.ai.leaves_this_mac();
        note(
            ui,
            tr(lang, if cloud { "meeting_privacy_cloud" } else { "meeting_privacy_local" }),
            if cloud { pal.danger } else { pal.text_faint },
        );
        note(ui, tr(lang, "meeting_consent"), pal.text_faint);
    }

    // ---------------------------------------------------------------------- ai
}

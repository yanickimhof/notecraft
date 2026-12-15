//! Settings, meeting card: speech engine, models and templates.

use super::*;

impl NcApp {
    /// Speech model, language and note template for `/meeting` blocks: icons for choices, one line each.
    pub(super) fn meeting_card(&mut self, ui: &mut Ui) {
        use crate::widgets::{cycle, icon_choice, model_row, srow, srow_tip, Glyph};
        use notecraft_meeting::MODELS;
        let pal = self.pal;
        let lang = self.prefs.lang;
        let downloading = self.meeting_view().download.is_some();
        let group = |ui: &mut Ui, title: &str, what: &str| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(title).size(15.0).color(pal.text));
            });
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(what).size(12.0).color(pal.text_faint));
            });
            ui.add_space(2.0);
        };
        if self.prefs.ai.network_lockdown {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(tr(lang, "models_locked")).size(12.0).color(pal.danger));
            });
        }
        let ram = crate::semantic::mac_ram_gb();
        let recommended = "turbo-f16";
        let fetching_name = self.meeting_view().download.map(|d| d.0);
        // under a name: the badge for this Mac, what the model is, its size and, if it is too big, what it needs
        let describe = |rec: bool, cap: &str, size: String, need: u32| -> (String, bool) {
            let heavy = ram > 0 && ram < need;
            let mut parts: Vec<String> = Vec::new();
            if rec {
                parts.push(tr(lang, "rec_short").to_string());
            }
            parts.push(cap.to_string());
            parts.push(size);
            if heavy {
                parts.push(tr(lang, "needs_gb").replace("{need}", &need.to_string()));
            }
            (parts.join(" · "), heavy)
        };
        // the longer explanation, shown when the pointer rests on the row
        let tip_for = |rec: bool, heavy: bool, key: &str| -> String {
            let mut t = String::new();
            if rec {
                t.push_str(tr(lang, "rec_badge"));
                t.push(' ');
            }
            if heavy {
                t.push_str(&tr(lang, "heavy_tip").replace("{have}", &ram.to_string()));
                t.push(' ');
            }
            t.push_str(tr(lang, key));
            t
        };
        if let Some(keep) = self.meeting.prune_to.clone() {
            if MODELS.iter().any(|m| m.id == keep && m.installed()) {
                for m in MODELS.iter().filter(|m| m.id != keep) {
                    let _ = m.delete();
                }
                self.meeting.prune_to = None;
            } else if !downloading {
                self.meeting.prune_to = None;
            }
        }
        group(ui, tr(lang, "grp_transcribe"), tr(lang, "grp_transcribe_what"));
        let mut action: Option<(&'static str, bool)> = None;
        for m in notecraft_meeting::models::offered() {
            let installed = m.installed();
            let fetching = fetching_name.as_deref() == Some(m.label);
            let on = (self.prefs.meeting.model == m.id && installed) || fetching;
            let size = if m.size_mb >= 1000 {
                format!("{:.1} GB", f32::from(u16::try_from(m.size_mb / 100).unwrap_or(0)) / 10.0)
            } else {
                format!("{} MB", m.size_mb)
            };
            let need = if m.note.starts_with("full") {
                16
            } else if m.note == "fast_light" {
                0
            } else {
                8
            };
            let rec = m.id == recommended;
            let (sub, heavy) = describe(rec, tr(lang, &format!("cap_{}", m.note)), size, need);
            let tip = tip_for(rec, heavy, &format!("use_{}", m.note));
            if let Some(now) = model_row(ui, &pal, m.label, &sub, heavy.then_some(pal.danger), &tip, on) {
                action = Some((m.id, now));
            }
        }
        if let Some((id, now_on)) = action {
            if let Some(m) = MODELS.iter().find(|m| m.id == id) {
                if now_on {
                    if !downloading {
                        self.prefs.meeting.model = m.id.to_string();
                        if m.installed() {
                            for o in MODELS.iter().filter(|o| o.id != m.id) {
                                let _ = o.delete();
                            }
                        } else {
                            self.meeting_action(crate::meeting::MeetingAction::DownloadModel);
                            self.meeting.prune_to = Some(m.id.to_string());
                        }
                    }
                } else if fetching_name.as_deref() == Some(m.label) {
                    self.meeting_action(crate::meeting::MeetingAction::CancelDownload);
                } else {
                    let _ = m.delete();
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            // the voice activity model: Whisper then reads only the parts where someone speaks
            use notecraft_meeting::models::{vad_delete, vad_installed, VAD_URL};
            let fetching = fetching_name.as_deref() == Some("VAD");
            let on = vad_installed() || fetching;
            let (sub, _) = describe(false, tr(lang, "vad_short"), "1 MB".to_string(), 0);
            let tip = format!("{}\n\n{VAD_URL}", tr(lang, "vad_tip"));
            if let Some(now) = model_row(ui, &pal, tr(lang, "vad_title"), &sub, None, &tip, on) {
                if now {
                    if !downloading {
                        self.meeting_action(crate::meeting::MeetingAction::DownloadVad);
                    }
                } else if fetching {
                    self.meeting_action(crate::meeting::MeetingAction::CancelDownload);
                } else {
                    let _ = vad_delete();
                }
            }
            if vad_installed() {
                srow_tip(ui, &pal, tr(lang, "vad_use"), "", None, tr(lang, "vad_use_hint"), |ui| {
                    toggle(ui, &pal, &mut self.prefs.meeting.vad);
                });
            }
        }
        {
            use notecraft_meeting::models::{parakeet_delete, parakeet_installed, PARAKEET_MB};
            let fetching = fetching_name.as_deref() == Some("Parakeet");
            let on = parakeet_installed() || fetching;
            let (sub, heavy) = describe(false, tr(lang, "parakeet_short"), format!("{PARAKEET_MB} MB"), 8);
            let tip = tip_for(false, heavy, "use_parakeet");
            if let Some(now) = model_row(ui, &pal, "Parakeet", &sub, heavy.then_some(pal.danger), &tip, on) {
                if now {
                    if !downloading {
                        self.meeting_action(crate::meeting::MeetingAction::DownloadParakeet);
                    }
                } else if fetching {
                    self.meeting_action(crate::meeting::MeetingAction::CancelDownload);
                } else {
                    let _ = parakeet_delete();
                }
            }
        }
        group(ui, tr(lang, "grp_speakers"), tr(lang, "grp_speakers_what"));
        #[cfg(target_os = "macos")]
        {
            use notecraft_meeting::models::{speaker_delete, speaker_installed, SPEAKER_MB};
            let fetching = fetching_name.as_deref() == Some("Speakers");
            let on = speaker_installed() || fetching;
            let (sub, _) = describe(false, tr(lang, "speaker_short"), format!("{SPEAKER_MB} MB"), 0);
            let tip = tip_for(false, false, "use_speaker");
            if let Some(now) = model_row(ui, &pal, tr(lang, "speaker_title"), &sub, None, &tip, on) {
                if now {
                    if !downloading {
                        self.meeting_action(crate::meeting::MeetingAction::DownloadSpeaker);
                    }
                } else if fetching {
                    self.meeting_action(crate::meeting::MeetingAction::CancelDownload);
                } else {
                    let _ = speaker_delete();
                }
            }
            // the voice of the person recording, learnt from calls, so the microphone tells them from the room
            if speaker_installed() {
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
        }
        if let Some((name, frac)) = self.meeting_view().download {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.add(egui::ProgressBar::new(frac).desired_width(300.0).text(format!("{name} {:.0}%", frac * 100.0)));
                if crate::widgets::text_link(ui, &pal, tr(lang, "cancel")).clicked() {
                    self.meeting_action(crate::meeting::MeetingAction::CancelDownload);
                }
            });
        }
        if let Some(e) = self.meeting_view().error.filter(|e| e.contains(tr(lang, "meeting_download_failed"))) {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(e).size(12.0).color(pal.danger));
            });
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(4.0);

        // how the meeting is held: sets what is recorded below
        let mut situation = self.prefs.meeting.situation.clone();
        srow_tip(ui, &pal, tr(lang, "meeting_situation_row"), "", None, tr(lang, "meeting_situation"), |ui| {
            let opts: Vec<(String, Glyph, String)> =
                [("auto", "sit_auto"), ("headset", "sit_headset"), ("room", "sit_room"), ("hybrid", "sit_hybrid")]
                    .iter()
                    .map(|(k, t)| (k.to_string(), Glyph::None, tr(lang, t).to_string()))
                    .collect();
            cycle(ui, &pal, &mut situation, &opts, true);
        });
        if situation != self.prefs.meeting.situation {
            self.prefs.meeting.apply_situation(&situation);
        }
        // what is recorded: the microphone, the system audio, or both
        srow_tip(ui, &pal, tr(lang, "meeting_source"), "", None, tr(lang, "meeting_source_hint"), |ui| {
            for (id, g, k) in [
                ("both", Glyph::Both, "meeting_source_both"),
                ("system", Glyph::Speaker, "meeting_source_system"),
                ("mic", Glyph::Mic, "meeting_source_mic"),
            ] {
                if icon_choice(ui, &pal, g, self.prefs.meeting.source == id, tr(lang, k)).clicked() {
                    self.prefs.meeting.source = id.to_string();
                    self.prefs.meeting.situation = "auto".into();
                }
            }
        });
        // one microphone for a whole room: tell the voices apart
        if self.prefs.meeting.source == "mic" {
            srow_tip(ui, &pal, tr(lang, "meeting_room_voices"), "", None, tr(lang, "meeting_room_voices_hint"), |ui| {
                toggle(ui, &pal, &mut self.prefs.meeting.room_voices);
            });
        }
        // the voices of people named in meetings, kept on this Mac to offer their names next time
        srow_tip(
            ui,
            &pal,
            tr(lang, "meeting_remember_voices"),
            "",
            None,
            tr(lang, "meeting_remember_voices_hint"),
            |ui| {
                toggle(ui, &pal, &mut self.prefs.meeting.remember_voices);
            },
        );
        if self.prefs.meeting.remember_voices {
            let n = self.voice_book_size();
            let mut erase = false;
            srow(ui, &pal, tr(lang, "meeting_voice_book"), "", None, |ui| {
                if n > 0 && ui.button(tr(lang, "meeting_voice_erase")).clicked() {
                    erase = true;
                }
                ui.label(format!("{n}"));
            });
            if erase {
                self.meeting_action(crate::meeting::MeetingAction::EraseVoices);
            }
            // each remembered person can be forgotten alone (the names are read again when the count changes)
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
        }
        // the microphone: a click steps to the next one
        srow(ui, &pal, tr(lang, "meeting_microphone"), "", None, |ui| {
            let (devices, default) = notecraft_meeting::input_devices();
            let default_label = match &default {
                Some(d) => format!("{} ({d})", tr(lang, "meeting_mic_default")),
                None => tr(lang, "meeting_mic_default").to_string(),
            };
            let short = |s: &str| -> String {
                if s.chars().count() > 26 {
                    format!("{}…", s.chars().take(25).collect::<String>())
                } else {
                    s.to_string()
                }
            };
            let mut opts: Vec<(String, Glyph, String)> = vec![(String::new(), Glyph::Mic, short(&default_label))];
            for d in devices {
                opts.push((d.clone(), Glyph::Mic, short(&d)));
            }
            cycle(ui, &pal, &mut self.prefs.meeting.microphone, &opts, true);
        });
        srow(ui, &pal, tr(lang, "meeting_spoken_language"), "", None, |ui| {
            let opts = [
                ("auto".to_string(), Glyph::Code("AUTO"), tr(lang, "meeting_lang_auto").to_string()),
                ("en".to_string(), Glyph::Code("EN"), tr(lang, "meeting_lang_en").to_string()),
                ("fr".to_string(), Glyph::Code("FR"), tr(lang, "meeting_lang_fr").to_string()),
            ];
            cycle(ui, &pal, &mut self.prefs.meeting.language, &opts, false);
        });
        // the speech engine is chosen by itself: Parakeet for French and English when it is switched on
        if self.prefs.meeting.engine != "auto" {
            self.prefs.meeting.engine = "auto".into();
        }
        // show a template that exists, not a built-in key left over from before
        self.prefs.meeting.template = self.effective_template();
        srow(ui, &pal, tr(lang, "meeting_template"), "", None, |ui| {
            // the transcription templates are the pages of their group; when none is left the general summary
            // keeps the block working
            let pages = self.ws.as_ref().map(crate::app::note_templates).unwrap_or_default();
            let mut opts: Vec<(String, Glyph, String)> = if pages.is_empty() {
                vec![("summary".to_string(), Glyph::None, crate::meeting::template_label(lang, "summary").to_string())]
            } else {
                pages.into_iter().map(|(k, t)| (k, Glyph::None, t)).collect()
            };
            if self.prefs.meeting.template == "custom" && opts.iter().all(|(k, _, _)| k != "custom") {
                opts.push((
                    "custom".to_string(),
                    Glyph::None,
                    crate::meeting::template_label(lang, "custom").to_string(),
                ));
            }
            cycle(ui, &pal, &mut self.prefs.meeting.template, &opts, true);
        });
        if self.prefs.meeting.template == "custom" {
            ui.add(
                egui::TextEdit::multiline(&mut self.prefs.meeting.custom)
                    .hint_text(tr(lang, "meeting_custom_hint"))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
        }
        srow_tip(ui, &pal, tr(lang, "meeting_notes_ai"), "", None, tr(lang, "meeting_notes_ai_hint"), |ui| {
            toggle(ui, &pal, &mut self.prefs.meeting.notes_ai);
        });
        if self.prefs.meeting.notes_ai {
            srow(ui, &pal, tr(lang, "meeting_auto_notes"), "", None, |ui| {
                toggle(ui, &pal, &mut self.prefs.meeting.auto_notes);
            });
            srow_tip(
                ui,
                &pal,
                tr(lang, "meeting_stretch_notes"),
                "",
                None,
                tr(lang, "meeting_stretch_notes_hint"),
                |ui| {
                    toggle(ui, &pal, &mut self.prefs.meeting.stretch_notes);
                },
            );
        }
        if self.prefs.meeting.notes_ai {
            srow_tip(ui, &pal, tr(lang, "meeting_structured"), "", None, tr(lang, "meeting_structured_hint"), |ui| {
                toggle(ui, &pal, &mut self.prefs.meeting.structured_notes);
            });
            if self.prefs.meeting.structured_notes {
                srow(ui, &pal, tr(lang, "meeting_show_times"), "", None, |ui| {
                    toggle(ui, &pal, &mut self.prefs.meeting.show_times);
                });
                srow(ui, &pal, tr(lang, "meeting_no_names"), "", None, |ui| {
                    toggle(ui, &pal, &mut self.prefs.meeting.no_names);
                });
                for (key, hint, text) in [
                    ("meeting_glossary", "meeting_glossary_hint", &mut self.prefs.meeting.glossary),
                    ("meeting_aliases", "meeting_aliases_hint", &mut self.prefs.meeting.aliases),
                ] {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new(tr(lang, key)).size(13.0).color(pal.text));
                    });
                    ui.add_space(2.0);
                    ui.add(
                        egui::TextEdit::multiline(text)
                            .hint_text(tr(lang, hint))
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                }
            }
        }
        srow_tip(ui, &pal, tr(lang, "meeting_keep_audio"), "", None, tr(lang, "meeting_keep_audio_hint"), |ui| {
            toggle(ui, &pal, &mut self.prefs.meeting.keep_audio);
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new(tr(lang, "meeting_vocabulary")).size(13.0).color(pal.text));
        });
        ui.add_space(2.0);
        ui.add(
            egui::TextEdit::multiline(&mut self.prefs.meeting.vocabulary)
                .hint_text(tr(lang, "meeting_vocabulary_hint"))
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(10.0);
        let cloud = self.prefs.ai.leaves_this_mac();
        let note = tr(lang, if cloud { "meeting_privacy_cloud" } else { "meeting_privacy_local" });
        ui.horizontal_wrapped(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new(note).size(12.0).color(if cloud { pal.danger } else { pal.text_faint }));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new(tr(lang, "meeting_consent")).size(12.0).color(pal.text_faint));
        });
    }

    // ---------------------------------------------------------------------- ai
}

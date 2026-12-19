//! The windows of a meeting: voice enrolment, the diagnostic and the new transcription of the kept audio.

use super::*;

impl NcApp {
    /// The Diagnostic window of a meeting: what really happened, to copy and send, or to open its folder;
    /// and a new transcription of the kept audio with other settings, compared with the first one.
    pub(super) fn start_enroll(&mut self) {
        if self.meeting.session.is_some() || self.meeting.enroll.is_some() {
            self.meeting.error = Some(self.t("meeting_busy").into());
            return;
        }
        let mut e =
            Enroll { recorder: None, heard: Vec::new(), started: Instant::now(), job: None, error: None, done: false };
        match permission::status() {
            MicAccess::Authorized => {
                match Recorder::start_with(Some(&self.prefs.meeting.microphone), notecraft_meeting::Source::Microphone)
                {
                    Ok(r) => e.recorder = Some(r),
                    Err(err) => e.error = Some(format!("{}: {err}", self.t("meeting_mic_error"))),
                }
            }
            MicAccess::NotDetermined => {
                permission::request();
                e.error = Some(self.t("meeting_allow_mic").into());
            }
            MicAccess::Denied => e.error = Some(self.t("meeting_silent").into()),
        }
        self.meeting.enroll = Some(e);
    }

    /// The window where the person reads the sentences; the voice is learnt on another thread at the end.
    pub fn enroll_ui(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.meeting.enroll.take() else { return };
        let (pal, lang) = (self.pal, self.prefs.lang);
        if let Some(r) = &e.recorder {
            e.heard.extend(r.take());
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some(rx) = &e.job {
            match rx.try_recv() {
                Ok(Ok(v)) => {
                    e.job = None;
                    match notecraft_meeting::voice::save(&v) {
                        Ok(()) => e.done = true,
                        Err(err) => e.error = Some(err.to_string()),
                    }
                }
                Ok(Err(err)) => {
                    e.job = None;
                    e.error = Some(format!("{} ({err})", self.t("my_voice_enroll_failed")));
                }
                Err(_) => ctx.request_repaint_after(Duration::from_millis(200)),
            }
        }
        let secs = e.started.elapsed().as_secs();
        let (mut close, mut finish, mut again) = (false, false, false);
        egui::Modal::new(egui::Id::unique("voice-enroll")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.heading(tr(lang, "my_voice_enroll_title"));
            ui.label(egui::RichText::new(tr(lang, "my_voice_enroll_hint")).size(12.5).color(pal.text_secondary));
            ui.add_space(8.0);
            if e.done {
                ui.label(egui::RichText::new(tr(lang, "my_voice_enroll_done")).size(14.0).color(pal.accent));
            } else if let Some(err) = &e.error {
                ui.label(egui::RichText::new(err).size(12.5).color(pal.danger));
            } else if e.job.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr(lang, "my_voice_enroll_working"));
                });
            } else {
                for s in notecraft_meeting::voice::sentences(lang == crate::i18n::Lang::Fr) {
                    ui.label(egui::RichText::new(*s).size(16.0).color(pal.text));
                    ui.add_space(4.0);
                }
                ui.add_space(6.0);
                let level = e.recorder.as_ref().map_or(0.0, |r| r.level());
                ui.add(
                    egui::ProgressBar::new(notecraft_meeting::audio::meter(level))
                        .desired_width(300.0)
                        .text(format!("{secs} s")),
                );
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if e.done || e.error.is_some() {
                    if ui.button(tr(lang, "close")).clicked() {
                        close = true;
                    }
                    if e.error.is_some() && ui.button(tr(lang, "my_voice_enroll_again")).clicked() {
                        again = true;
                    }
                } else if e.job.is_none() {
                    let ready = secs >= ENROLL_MIN_SECS;
                    if ui
                        .add_enabled(ready, egui::Button::new(tr(lang, "my_voice_enroll_finish")))
                        .on_disabled_hover_text(tr(lang, "my_voice_enroll_keep_reading"))
                        .clicked()
                    {
                        finish = true;
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        close = true;
                    }
                }
            });
        });
        if finish {
            e.recorder = None;
            let heard = std::mem::take(&mut e.heard);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(notecraft_meeting::voice::enroll(&heard));
            });
            e.job = Some(rx);
        }
        if again {
            self.meeting.enroll = None;
            self.start_enroll();
        } else if !close {
            self.meeting.enroll = Some(e);
        }
    }

    pub fn diagnostic_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.meeting.diagnostic.take() else { return };
        let (pal, lang) = (self.pal, self.prefs.lang);
        let fr = lang == crate::i18n::Lang::Fr;
        self.poll_replay(&mut d, fr);
        if d.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        let mut close = false;
        let mut start = false;
        let mut replace = false;
        let h = (ctx.content_rect().height() * 0.4).clamp(160.0, 360.0);
        let modal = egui::Modal::new(egui::Id::unique("meeting-diagnostic")).show(ctx, |ui| {
            ui.set_width(780.0);
            ui.heading(tr(lang, "meeting_diagnostic"));
            ui.label(egui::RichText::new(tr(lang, "meeting_diagnostic_hint")).size(12.0).color(pal.text_secondary));
            ui.add_space(6.0);
            egui::ScrollArea::both().id_salt("diag-report").max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                ui.label(egui::RichText::new(&d.report).monospace().size(11.5).color(pal.text));
            });
            ui.add_space(8.0);
            ui.separator();
            ui.label(egui::RichText::new(tr(lang, "meeting_replay")).strong());
            if d.recordings.is_empty() {
                ui.label(egui::RichText::new(tr(lang, "meeting_replay_no_audio")).size(12.0).color(pal.text_secondary));
            } else {
                ui.label(egui::RichText::new(tr(lang, "meeting_replay_hint")).size(12.0).color(pal.text_secondary));
                if d.missing > 0 {
                    ui.label(
                        egui::RichText::new(tr(lang, "meeting_replay_partial")).size(12.0).color(pal.text_secondary),
                    );
                }
                ui.add_enabled_ui(d.job.is_none(), |ui| {
                    ui.horizontal(|ui| {
                        let engines: Vec<(&str, &str)> = [
                            ("auto", tr(lang, "meeting_replay_auto")),
                            ("whisper", "Whisper"),
                            ("parakeet", "Parakeet"),
                        ]
                        .into_iter()
                        .filter(|(id, _)| *id != "parakeet" || models::parakeet_installed())
                        .collect();
                        pick(ui, "diag-engine", &mut d.engine, &engines);
                        let langs = [("auto", tr(lang, "meeting_replay_auto")), ("fr", "Français"), ("en", "English")];
                        pick(ui, "diag-lang", &mut d.language, &langs);
                        let installed: Vec<(&str, &str)> =
                            models::offered().filter(|m| m.installed()).map(|m| (m.id, m.label)).collect();
                        pick(ui, "diag-model", &mut d.model, &installed);
                        if ui.button(tr(lang, "meeting_replay_start")).clicked() {
                            start = true;
                        }
                    });
                });
            }
            if let Some(j) = &d.job {
                let done = j.progress.done.load(std::sync::atomic::Ordering::Relaxed);
                let total = j.progress.total.load(std::sync::atomic::Ordering::Relaxed).max(1);
                let part = j.part.load(std::sync::atomic::Ordering::Relaxed);
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_width(420.0).text(format!(
                        "{} {part}/{} · {}/{} min",
                        tr(lang, "meeting_replay_running"),
                        d.recordings.len(),
                        done / 60,
                        total / 60
                    )));
                    if ui.button(tr(lang, "cancel")).clicked() {
                        j.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                });
            }
            if let Some(e) = &d.error {
                ui.label(egui::RichText::new(e).size(12.0).color(pal.danger));
            }
            if let Some(r) = &d.result {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(&r.table).monospace().size(11.5).color(pal.text));
                egui::ScrollArea::vertical().id_salt("diag-new").max_height(h * 0.8).auto_shrink([false, true]).show(
                    ui,
                    |ui| {
                        ui.label(egui::RichText::new(r.lines.join("\n")).size(12.0).color(pal.text));
                    },
                );
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "meeting_replay_copy")).clicked() {
                        ui.ctx().copy_text(r.lines.join("\n"));
                    }
                    if ui
                        .button(tr(lang, "meeting_replay_replace"))
                        .on_hover_text(tr(lang, "meeting_replay_replace_hint"))
                        .clicked()
                    {
                        replace = true;
                    }
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr(lang, "meeting_diagnostic_copy")).clicked() {
                    ui.ctx().copy_text(d.report.clone());
                }
                let dir = trace::meeting_dir(&d.key);
                if dir.exists() && ui.button(tr(lang, "meeting_diagnostic_folder")).clicked() {
                    crate::app::reveal(&dir.join("trace.json"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr(lang, "close")).clicked() {
                        close = true;
                    }
                });
            });
        });
        if start {
            self.start_replay(&mut d);
        }
        if replace {
            if let Some(r) = d.result.take() {
                self.replace_transcript(&d.target, d.block, &r.lines);
                self.notify(self.t("meeting_replay_replaced").to_string());
            }
        }
        if close || modal.should_close() {
            if let Some(j) = &d.job {
                j.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        } else {
            self.meeting.diagnostic = Some(d);
        }
    }

    /// Transcribes every kept recording of the meeting again, one after the other, on a background thread.
    pub(super) fn start_replay(&mut self, d: &mut Diagnostic) {
        if self.meeting.session.is_some() {
            d.error = Some(self.t("meeting_busy").into());
            return;
        }
        let Some(model) = WhisperModel::by_id(&d.model).filter(|m| m.installed()) else { return };
        let vocabulary = self.meeting_vocabulary(&d.target, d.block);
        let opts = replay::Options {
            model: model.path(),
            model_id: model.id.to_string(),
            language: d.language.clone(),
            vocabulary,
            engine: d.engine.clone(),
            me: self.t("speaker_me").to_string(),
            others: self.t("speaker_others").to_string(),
            vad: self.prefs.meeting.vad,
            speakers: other_voices(
                self.meeting_participants(&d.target, d.block).len(),
                self.prefs.meeting.source == "both",
            ),
        };
        let (dir, recordings) = (trace::meeting_dir(&d.key), d.recordings.clone());
        let progress = Arc::new(replay::Progress::default());
        let part = Arc::new(std::sync::atomic::AtomicUsize::new(1));
        let (p2, part2) = (progress.clone(), part.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // one recording that fails does not cancel the others
            let (mut out, mut failed) = (Vec::new(), Vec::new());
            for (k, (audio, room)) in recordings.into_iter().enumerate() {
                part2.store(k + 1, std::sync::atomic::Ordering::Relaxed);
                match replay::run(&dir, &audio, room, &opts, &p2) {
                    Ok(o) => out.push(o),
                    Err(e) if e == "cancelled" => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                    Err(e) => failed.push(format!("{}: {e}", k + 1)),
                }
            }
            let _ = tx.send(if out.is_empty() { Err(failed.join(" · ")) } else { Ok((out, failed)) });
        });
        d.error = None;
        d.result = None;
        d.job = Some(ReplayJob { progress, part, rx });
    }

    /// Collects a finished new transcription: saves it next to the meeting and compares it with the first.
    pub(super) fn poll_replay(&mut self, d: &mut Diagnostic, fr: bool) {
        let Some(j) = &d.job else { return };
        let r = match j.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("the new transcription stopped unexpectedly".into()),
        };
        d.job = None;
        let (outcomes, failed) = match r {
            Ok(o) => o,
            Err(e) if e == "cancelled" => return,
            Err(e) => {
                d.error = Some(format!("{}: {e}", self.t("meeting_failed")));
                return;
            }
        };
        let mut t = Trace::load(&d.key).unwrap_or_default();
        let before_chunks: Vec<ChunkTrace> = t.sessions.iter().flat_map(|s| s.chunks.clone()).collect();
        let mut lines = Vec::new();
        let mut after_chunks = Vec::new();
        for mut o in outcomes {
            o.trace.started = now_label();
            lines.append(&mut o.lines);
            after_chunks.extend(o.trace.chunks.iter().cloned());
            t.replays.push(o.trace);
        }
        let n = t.replays.len();
        let _ = t.save(&d.key);
        let _ = std::fs::write(trace::meeting_dir(&d.key).join(format!("replay-{n}.txt")), lines.join("\n"));
        let vocabulary = self.prefs.meeting.vocabulary.clone();
        let before_lines = self.transcript_lines(&d.target, d.block);
        let before = trace::metrics(&before_lines, &before_chunks, &vocabulary);
        let after = trace::metrics(&lines, &after_chunks, &vocabulary);
        d.report = trace::report(&t, fr);
        d.result = Some(ReplayResult { table: trace::compare(&before, &after, fr), lines });
        if !failed.is_empty() {
            d.error = Some(format!("{} ({})", self.t("meeting_replay_partial"), failed.join(" · ")));
        }
    }

    /// The words given to the speech engine: the person's vocabulary, then the names found in the page above
    /// the meeting (its title, agenda, attendees).
    /// The attendees written on the page above the meeting ("Participants: Julie, Luc, Marc").
    pub(super) fn meeting_participants(&mut self, target: &Target, block: u64) -> Vec<String> {
        let page = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, target).map(|b| {
                    b.iter().take_while(|x| x.id != block).map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
                })
            })
            .unwrap_or_default();
        notecraft_ai::pipeline::participants_in(&page)
    }

    pub(super) fn meeting_vocabulary(&mut self, target: &Target, block: u64) -> String {
        let page = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, target).map(|b| {
                    b.iter().take_while(|x| x.id != block).map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
                })
            })
            .unwrap_or_default();
        let title = match (self.ws.as_ref(), target) {
            (Some(ws), Target::Doc(notecraft_core::DocId::Page(id))) => {
                ws.pages.get(id).map(|p| p.meta.title.clone()).unwrap_or_default()
            }
            _ => String::new(),
        };
        // the title does not use up the places of the page's names
        let mut names = notecraft_meeting::transcribe::names_in(&page, 30);
        for n in notecraft_meeting::transcribe::names_in(&title, 10) {
            if !names.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
                names.push(n);
            }
        }
        let mut v = self.prefs.meeting.vocabulary.trim().to_string();
        // a page called "Glossary" or "Glossaire" holds more terms, one per line ("Elio, Helio → Surelio")
        if let Some(ws) = self.ws.as_ref() {
            let glossary = ws
                .pages
                .values()
                .find(|p| matches!(p.meta.title.trim().to_lowercase().as_str(), "glossary" | "glossaire"));
            for b in glossary.map(|p| p.blocks.as_slice()).unwrap_or_default() {
                let t = b.text.trim();
                if !t.is_empty() && t.chars().count() <= 120 {
                    if !v.is_empty() {
                        v.push('\n');
                    }
                    v.push_str(t);
                }
            }
        }
        for n in names {
            if !v.is_empty() {
                v.push('\n');
            }
            v.push_str(&n);
        }
        v
    }

    /// The lines of the meeting's transcript, as written in the page.
    pub(super) fn transcript_lines(&mut self, target: &Target, block: u64) -> Vec<String> {
        let Some(b) = self.ws.as_mut().and_then(|ws| NcApp::blocks_mut(ws, target)) else { return Vec::new() };
        let Some(i) = b.iter().position(|x| x.id == block) else { return Vec::new() };
        let Some(j) = locate(b, i).transcript else { return Vec::new() };
        let end = blocks::subtree_end(b, j);
        b[j + 1..end].iter().map(|x| x.text.clone()).filter(|t| !t.trim().is_empty()).collect()
    }

    /// Puts the new transcription in place of the transcript (the page history keeps the old one).
    pub(super) fn replace_transcript(&mut self, target: &Target, block: u64, lines: &[String]) {
        let title = self.t("meeting_transcript").to_string();
        let lines = lines.to_vec();
        self.edit_page(target, |b| {
            let Some(i) = b.iter().position(|x| x.id == block) else { return };
            let depth = b[i].depth;
            let j = match locate(b, i).transcript {
                Some(j) => j,
                None => {
                    b.insert(i + 1, Block::new(BlockKind::Toggle { open: false }, title).with_depth(depth));
                    i + 1
                }
            };
            let end = blocks::subtree_end(b, j);
            b.drain(j + 1..end);
            for (k, l) in lines.into_iter().enumerate() {
                b.insert(j + 1 + k, Block::paragraph(l).with_depth(depth + 1));
            }
        });
    }
}

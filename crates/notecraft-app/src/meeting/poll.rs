//! The meeting's frame loop: audio to the transcriber, text to the page, and collecting the finished jobs.

use super::*;

impl NcApp {
    /// Called every frame: moves audio to the transcriber, text to the page, and collects finished jobs.
    pub fn poll_meeting(&mut self, ctx: &egui::Context) {
        if let Some((block, rx)) = &self.meeting.capture {
            match rx.try_recv() {
                Ok(names) => {
                    let block = *block;
                    self.meeting.capture = None;
                    self.meeting_action(MeetingAction::Captured(block, names));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(_) => self.meeting.capture = None,
            }
        }
        if !self.meeting_busy() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        self.poll_download();
        self.poll_pending_start();
        self.poll_session();
        self.poll_notes();
    }

    /// Starts the recording that was asked for as soon as what it waited for is there.
    pub(super) fn poll_pending_start(&mut self) {
        let Some((block, since)) = self.meeting.start_after else { return };
        if self.meeting.download.is_some() || self.meeting.session.is_some() {
            return;
        }
        let uses_mic = notecraft_meeting::Source::from_id(&self.prefs.meeting.source).uses_mic();
        let access = if uses_mic { permission::status() } else { MicAccess::Authorized };
        match access {
            MicAccess::Authorized => {
                self.meeting.start_after = None;
                self.meeting.error = None;
                self.start_meeting(block);
            }
            MicAccess::Denied => {
                self.meeting.start_after = None;
                self.meeting.error = Some(self.t("meeting_silent").into());
                self.meeting.mic_help = true;
            }
            MicAccess::NotDetermined if since.elapsed() > Duration::from_secs(120) => self.meeting.start_after = None,
            MicAccess::NotDetermined => {}
        }
    }

    pub(super) fn poll_download(&mut self) {
        let Some(d) = &self.meeting.download else { return };
        let Ok(r) = d.rx.try_recv() else { return };
        let label = d.label.clone();
        self.meeting.download = None;
        match r {
            Ok(()) => self.notify(format!("{label}: {}", self.t("meeting_model_ready"))),
            Err(e) if e == "cancelled" => self.meeting.start_after = None,
            Err(e) => {
                self.meeting.start_after = None;
                self.meeting.error = Some(format!("{}: {e}", self.t("meeting_download_failed")));
            }
        }
    }

    pub(super) fn poll_session(&mut self) {
        let mut texts: Vec<String> = Vec::new();
        let mut done = false;
        let mut failed: Option<String> = None;
        let mut silent_system = false;
        let mut device = String::new();
        let (target, block) = {
            let Some(s) = self.meeting.session.as_mut() else { return };
            device.clone_from(&s.device);
            if let Some(r) = &s.recorder {
                let (mic, sys) = if s.split { r.take_split() } else { (r.take(), Vec::new()) };
                s.pending.extend_from_slice(&mic);
                s.pending_sys.extend_from_slice(&sys);
                s.keep(&mic, &sys);
                let r = s.recorder.as_ref().expect("checked above");
                s.loudest = s.loudest.max(r.level());
                // the person recording is heard at once: the microphone is loud and the Mac plays much less
                if s.split {
                    let rms = |v: &[f32]| {
                        if v.is_empty() {
                            0.0
                        } else {
                            (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
                        }
                    };
                    let (m, y) = (rms(&mic), rms(&sys));
                    if m > 0.015 && m > 2.0 * y {
                        let me = s.me.clone();
                        s.hear(&me);
                    }
                }
            }
            // The microphone hears people but the Mac plays nothing: the call is heard through the room, so
            // the voices are told apart on the microphone. If the Mac starts playing, the sources are kept apart again.
            // The microphone track is always told apart by voice, so nothing changes in how it is transcribed;
            // this only notes it and tells the person once.
            if s.split && !s.finishing {
                match room_heard(&s.trace.levels) {
                    Some(true) if !s.room_mode => {
                        s.room_mode = true;
                        s.note("room: the Mac plays nothing, voices told apart on the microphone");
                        if !s.sys_warned {
                            s.sys_warned = true;
                            silent_system = true;
                        }
                    }
                    Some(false) if s.room_mode => {
                        s.room_mode = false;
                        s.note("call: the Mac plays sound again");
                    }
                    _ => {}
                }
            }
            if !s.finishing {
                for chunk in due_chunks(&mut s.pending) {
                    s.push_main(chunk);
                }
                if s.split {
                    for chunk in due_chunks(&mut s.pending_sys) {
                        s.push_system(chunk);
                    }
                }
            }
            while let Ok(ev) = s.transcriber.events.try_recv() {
                match ev {
                    Event::Ready => s.ready = true,
                    Event::Text(t) => {
                        let t = relabel(&t, &s.names);
                        for label in labels_in(&t) {
                            s.hear(&label);
                        }
                        s.parts.push(t.clone());
                        texts.push(t);
                        s.said = notecraft_meeting::names::suggest(&s.parts, &s.expected);
                    }
                    Event::Suggest(n, name, score) => {
                        let label = format!("{} {n}", s.others);
                        s.note(&format!("voice book: {label} looks like {name} ({score:.2})"));
                        if !s.offers.iter().any(|(l, _)| *l == label) {
                            s.offers.push((label, name));
                        }
                    }
                    Event::Prints(p) => s.prints = p,
                    Event::Chunk(mut c) => {
                        c.track = s.tracks.pop_front().unwrap_or("mixed").to_string();
                        s.trace.chunks.push(c);
                    }
                    Event::Note(n) => s.note(&n),
                    Event::Speakers(m) => s.speaker_map = m,
                    Event::Done => done = true,
                    Event::Failed(e) => failed = Some(e),
                }
            }
            if !s.finishing && s.started.elapsed() > Duration::from_secs(5) && s.loudest == 0.0 {
                if let Some(r) = &s.recorder {
                    let (cb, peak) = r.stats();
                    // Nobody may be speaking yet in a call: system audio alone is only a problem when it is dead.
                    if r.source() != notecraft_meeting::Source::System || cb == 0 {
                        notecraft_core::log::error(&format!(
                            "meeting: silent source {:?} {:?}: {cb} callbacks, peak {peak}, status {:?}",
                            r.source(),
                            s.device,
                            permission::status()
                        ));
                        let dead_system = r.source().uses_system() && r.system_callbacks() == 0;
                        failed = Some(String::from(if dead_system { "silent_system" } else { "silent" }));
                    }
                }
            }
            (s.target.clone(), s.block)
        };
        for t in texts {
            self.append_transcript(&target, block, &t);
        }
        if silent_system {
            self.toast = Some((self.t("meeting_system_quiet").to_string(), Instant::now()));
        }
        if let Some(e) = failed {
            let dead_system = e == "silent_system";
            if dead_system {
                self.meeting.audio_help = true;
            }
            if e == "silent" {
                self.meeting.silent_device = Some(device.clone());
            }
            let msg = if dead_system {
                self.t("meeting_silent_system").to_string()
            } else if e == "silent" {
                format!("{} {device}. {}", self.t("meeting_silent_device"), self.t("meeting_silent_device_hint"))
            } else {
                format!("{}: {e}", self.t("meeting_failed"))
            };
            self.meeting.error = Some(msg);
            if let Some(mut s) = self.meeting.session.take() {
                s.note(&format!("failed: {e}"));
                s.save_trace();
            }
            return;
        }
        if done {
            let Some(mut s) = self.meeting.session.take() else { return };
            s.save_trace();
            if self.prefs.meeting.remember_voices && !s.bound.is_empty() {
                let mut book = notecraft_meeting::book::Book::load();
                for (n, name) in &s.bound {
                    let Some(Some(k)) = s.speaker_map.get(n - 1) else { continue };
                    if let Some((_, v, secs)) = s.prints.iter().find(|p| p.0 == *k) {
                        book.learn(name, v, *secs);
                    }
                }
                let _ = book.save();
                self.meeting.book_cache.set(None);
            }
            if s.parts.is_empty() {
                self.meeting.error = Some(self.t("meeting_nothing_heard").into());
                return;
            }
            // the two tracks were read on their own: put the lines in the order of the recording, keep once what
            // both tracks heard
            let (lines, doubles) =
                notecraft_meeting::lines::tidy(std::mem::take(&mut s.parts), &s.me, &s.others, &s.speaker_map);
            // what the recording captured after the goodbyes (or before the start) stays in the transcript, marked
            let (lines, outside) = notecraft_meeting::lines::mark_outside(lines);
            s.parts = lines;
            if outside > 0 {
                s.note(&format!("{outside} line(s) outside the meeting marked and kept out of the notes"));
            }
            if doubles > 0 {
                s.note(&format!("{doubles} line(s) heard on both tracks kept once"));
            }
            s.save_trace();
            self.rewrite_transcript(&s.target, s.block, &s.parts);
            self.close_transcript(&s.target, s.block);
            if writes_by_itself(&self.prefs.meeting, self.prefs.ai.leaves_this_mac()) {
                self.start_notes(s.target, s.block, s.parts.join("\n\n"), None);
            }
        }
    }

    pub(super) fn poll_notes(&mut self) {
        let Some(n) = &self.meeting.notes else { return };
        let r = match n.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(AiError::BadResponse("the AI request stopped unexpectedly".into())),
        };
        let (target, block) = (n.target.clone(), n.block);
        let mut nt = NotesTrace {
            started: n.started.0.clone(),
            mode: n.mode.to_string(),
            engine: n.engine_label.clone(),
            seconds: n.started.1.elapsed().as_secs(),
            ..Default::default()
        };
        let key = n.key.clone();
        self.meeting.notes = None;
        match r {
            Ok((text, parts, flagged)) => {
                (nt.parts, nt.flagged) = (parts, flagged);
                let text = uncertain_marks(&text, self.t("meeting_uncertain"));
                self.insert_notes(&target, block, &text);
                set_notes_author(&key, &nt.mode, &nt.engine);
            }
            Err(e) => {
                nt.error = e.to_string();
                self.meeting.error = Some(e.to_string());
            }
        }
        if !key.is_empty() {
            let mut t = Trace::load(&key).unwrap_or_default();
            t.notes.push(nt);
            let _ = t.save(&key);
        }
    }
}

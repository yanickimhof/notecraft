//! Meeting notes: choosing the engine, writing the notes from the transcript and putting the text into the page.

use super::*;

impl NcApp {
    /// The engine of the other kind, to write the notes again: a model on this Mac ("local"), or a cloud
    /// engine ("cloud": the one of the settings, else the first with a key). Err is the message key.
    pub(super) fn engine_for(&self, mode: &str) -> Result<Engine, &'static str> {
        let ai = &self.prefs.ai;
        if mode == "local" {
            return Ok(Engine::Ollama { url: ai.ollama_url.clone(), model: ai.ollama_model.clone() });
        }
        if ai.network_lockdown {
            return Err("meeting_notes_lockdown");
        }
        if ai.engine != crate::ai_panel::EngineChoice::Ollama {
            return Ok(ai.engine());
        }
        let mut probe = ai.clone();
        for choice in [
            crate::ai_panel::EngineChoice::Claude,
            crate::ai_panel::EngineChoice::OpenAi,
            crate::ai_panel::EngineChoice::Grok,
        ] {
            probe.engine = choice;
            let e = probe.engine();
            let has_key = match &e {
                Engine::Claude { api_key, .. } | Engine::OpenAi { api_key, .. } | Engine::Grok { api_key, .. } => {
                    !api_key.trim().is_empty()
                }
                _ => false,
            };
            if has_key {
                return Ok(e);
            }
        }
        Err("meeting_notes_no_cloud")
    }

    pub(super) fn start_notes(&mut self, target: Target, block: u64, transcript: String, chosen: Option<Engine>) {
        let prefs = self.prefs.meeting.clone();
        let transcript = notecraft_meeting::lines::meeting_only(&transcript);
        let page_notes = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, &target).map(|b| {
                    // what is written above the meeting: agenda, attendees
                    b.iter()
                        .take_while(|x| x.id != block)
                        .map(|x| x.text.trim())
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                })
            })
            .unwrap_or_default();
        let (title, date) = {
            let t = self
                .ws
                .as_mut()
                .and_then(|ws| {
                    NcApp::blocks_mut(ws, &target)
                        .and_then(|b| b.iter().find(|x| x.id == block).map(|m| m.text.clone()))
                })
                .unwrap_or_default();
            // The date of the meeting, not of the moment the notes are generated.
            let d = notecraft_ai::meeting_date_from_title(&t).unwrap_or_else(|| notecraft_ai::DATE_UNKNOWN.to_string());
            (t, d)
        };
        let effective = self.effective_template();
        let (tpl, custom) = if effective.starts_with("page:") {
            match self.ws.as_ref().and_then(|ws| crate::app::note_template_text(ws, &effective)) {
                Some(t) => (
                    "custom".to_string(),
                    format!(
                        "Follow this template exactly: its headings, their order and its instructions. Fill each part from the transcript; if nothing was said for a part, keep its heading and say so in one short line:\n\n{t}"
                    ),
                ),
                None => ("summary".to_string(), String::new()),
            }
        } else {
            (prefs.template.clone(), prefs.custom.clone())
        };
        let structure = notecraft_ai::notes_structure(&tpl, &custom).to_string();
        let vocabulary = self.meeting_vocabulary(&target, block);
        // the "Voix : ..." line of the notes being replaced, as the person may have corrected it
        let voices = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, &target).and_then(|b| {
                    let i = b.iter().position(|x| x.id == block)?;
                    let range = locate(b, i).notes;
                    b[range].iter().map(|x| x.text.trim().to_string()).find(|t| t.starts_with("Voix :"))
                })
            })
            .unwrap_or_default();
        let mut engine = chosen.unwrap_or_else(|| self.prefs.ai.engine());
        // the lockdown comes first: a cloud engine is refused with a clear message, nothing is sent
        if !matches!(engine, Engine::Ollama { .. }) && self.prefs.ai.network_lockdown {
            self.meeting.error = Some(self.t("meeting_notes_lockdown").into());
            return;
        }
        if let Engine::Ollama { model, .. } = &mut engine {
            if model.trim().is_empty() {
                match notecraft_ai::pick_chat_model(&self.ai.models) {
                    Some(m) => *model = m,
                    None => {
                        self.meeting.error = Some(self.t("meeting_no_ai_model").into());
                        return;
                    }
                }
            }
        }
        let engine_label = engine.label();
        let mode = if matches!(engine, Engine::Ollama { .. }) { "local" } else { "cloud" };
        let key = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, &target).and_then(|b| b.iter().find(|x| x.id == block).map(|m| m.key.clone()))
            })
            .unwrap_or_default();
        let (tx, rx) = channel();
        let progress = Arc::new(notecraft_ai::pipeline::Progress::default());
        let shared = progress.clone();
        std::thread::spawn(move || {
            // each call may take a few minutes on a small local model; a long meeting makes several calls
            let t = Timeouts { connect: Duration::from_secs(6), total: Duration::from_secs(300) };
            // the same steps and checks whatever the engine; a meeting is read in one go when it fits in what the
            // model can read, part by part otherwise
            let single_pass = if matches!(engine, Engine::Ollama { .. }) {
                notecraft_ai::pipeline::LOCAL_SINGLE_PASS_CHARS
            } else {
                notecraft_ai::pipeline::CLOUD_SINGLE_PASS_CHARS
            };
            let llm = |p: &notecraft_ai::Prompt| notecraft_ai::complete_with_retry(&engine, p, t);
            let req = notecraft_ai::pipeline::NotesRequest {
                structure: &structure,
                title: &title,
                date: &date,
                transcript: &transcript,
                page_notes: &page_notes,
                vocabulary: &vocabulary,
                voices: &voices,
                detailed: false,
            };
            let result = notecraft_ai::pipeline::write_notes_with(&llm, &req, &shared, single_pass).map(|o| {
                // what may be missing from the notes goes to the log, so a cut is never silent
                for w in &o.warnings {
                    notecraft_core::log::warn(&format!("meeting notes: {w}"));
                }
                // who each voice was taken for comes first, as a line the person can correct
                let md = if o.voices.is_empty() { o.markdown } else { format!("{}\n\n{}", o.voices, o.markdown) };
                (md, o.parts, o.flagged)
            });
            let _ = tx.send(result);
        });
        self.meeting.notes = Some(NotesJob {
            target,
            block,
            engine_label,
            key,
            mode,
            started: (now_label(), Instant::now()),
            progress,
            rx,
        });
    }

    /// Put the notes after the meeting block, replacing the previous notes.
    pub(super) fn insert_notes(&mut self, target: &Target, block: u64, markdown: &str) {
        let new = blocks::from_markdown(markdown);
        if new.is_empty() {
            return;
        }
        self.edit_page(target, |b| {
            let Some(i) = b.iter().position(|x| x.id == block) else { return };
            let depth = b[i].depth;
            let range = locate(b, i).notes;
            // the notes are replaced, nothing else: never the meeting block or its transcript
            if b[range.clone()].iter().any(|x| x.kind == BlockKind::Meeting || is_transcript_block(x)) {
                return;
            }
            b.drain(range.clone());
            for (k, nb) in new.into_iter().enumerate() {
                let d = depth + nb.depth;
                b.insert(i + 1 + k, Block { depth: d, ..nb });
            }
        });
    }

    /// Writes the transcript lines again in the order given (one paragraph per line).
    pub(super) fn rewrite_transcript(&mut self, target: &Target, block: u64, lines: &[String]) {
        let lines = lines.to_vec();
        self.edit_page(target, |b| {
            let Some(i) = b.iter().position(|x| x.id == block) else { return };
            let Some(j) = locate(b, i).transcript else { return };
            let depth = b[j].depth;
            let end = blocks::subtree_end(b, j);
            let fresh: Vec<Block> = lines.iter().map(|t| Block::paragraph(t.clone()).with_depth(depth + 1)).collect();
            b.splice(j + 1..end, fresh);
        });
    }

    pub(super) fn close_transcript(&mut self, target: &Target, block: u64) {
        self.edit_page(target, |b| {
            if let Some(i) = b.iter().position(|x| x.id == block) {
                if let Some(j) = locate(b, i).transcript {
                    b[j].kind = BlockKind::Toggle { open: false };
                }
            }
        });
    }
}

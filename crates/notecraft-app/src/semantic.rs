//! Search by meaning, an option: an embedding model run by the person's own Ollama turns each note into
//! vectors, kept in the search index on this Mac, and the quick finder adds the notes closest in meaning
//! to what was typed. Nothing is downloaded until the person clicks, and nothing leaves this Mac.

use crate::app::NcApp;
use crate::i18n::tr;
use eframe::egui::{self, RichText, Ui};
use notecraft_ai::catalog::{Catalog, EmbModel};
use notecraft_ai::{AiError, Timeouts, EMBEDDING_MODELS};
use notecraft_core::semantic::Pending;
use notecraft_core::workspace::SearchResult;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Saved with the preferences.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SemanticPrefs {
    pub enabled: bool,
    /// Ollama tag of the embedding model (see `notecraft_ai::EMBEDDING_MODELS`).
    pub model: String,
}

impl Default for SemanticPrefs {
    fn default() -> Self {
        SemanticPrefs { enabled: false, model: EMBEDDING_MODELS[0].tag.to_string() }
    }
}

/// Passages per request to Ollama.
const BATCH_PASSAGES: usize = 24;
/// Look for new or changed notes this often.
const RESCAN: Duration = Duration::from_secs(90);
/// Wait before asking the embedding model for a query, so typing is not a request per letter.
const TYPING_PAUSE: Duration = Duration::from_millis(350);

struct PullJob {
    tag: String,
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<(), AiError>>,
}

type Embedded = Result<(Vec<Pending>, Vec<Vec<f32>>), String>;

#[derive(Default)]
pub struct SemanticState {
    /// Models installed in Ollama, once known.
    installed: Option<Vec<String>>,
    models_rx: Option<Receiver<Result<Vec<String>, AiError>>>,
    pull: Option<PullJob>,
    pub error: Option<String>,
    queue: Vec<Pending>,
    batch: Option<Receiver<Embedded>>,
    last_scan: Option<Instant>,
    retry_at: Option<Instant>,
    counts: Option<((usize, usize), Instant)>,
    // the query being looked for
    typed: String,
    typed_at: Option<Instant>,
    asked: String,
    query_rx: Option<Receiver<Result<Vec<f32>, String>>>,
    found_for: String,
    found: Vec<SearchResult>,
    /// The models offered: the list built into the app, plus what the project's catalog adds.
    pub catalog: Catalog,
    catalog_loaded: bool,
    catalog_asked: bool,
    catalog_rx: Option<Receiver<Option<Catalog>>>,
}

/// Memory of this computer in GB (8 when it cannot be read).
#[cfg(windows)]
pub fn mac_ram_gb() -> u32 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a plain structure of integers, with its size set as the call requires.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `status` is a valid structure with `dwLength` set, as the call requires.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return 8;
    }
    // Windows reports a little less than the memory installed
    status.ullTotalPhys.div_ceil(1 << 30) as u32
}

/// Memory of this Mac in GB (8 when it cannot be read).
#[cfg(not(windows))]
pub fn mac_ram_gb() -> u32 {
    static RAM: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *RAM.get_or_init(|| {
        std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map_or(8, |b| (b / 1_073_741_824) as u32)
    })
}

fn has_model(list: &[String], tag: &str) -> bool {
    let base = tag.split(':').next().unwrap_or(tag);
    list.iter().any(|m| m == tag || (!tag.contains(':') && m.split(':').next() == Some(base)))
}

impl NcApp {
    fn model_info(&self, tag: &str) -> EmbModel {
        let fallback = Catalog::default();
        self.semantic
            .catalog
            .embedding(tag)
            .or_else(|| fallback.embedding(tag))
            .or_else(|| fallback.embeddings.first())
            .cloned()
            .expect("the built-in list is not empty")
    }

    /// Loads the list kept from the last launch, then asks the project's catalog once per launch (same
    /// switch as the update check, never in lockdown).
    fn poll_catalog(&mut self, ctx: &egui::Context) {
        if !self.semantic.catalog_loaded {
            self.semantic.catalog_loaded = true;
            self.semantic.catalog = notecraft_ai::catalog::load_cached();
        }
        if let Some(rx) = &self.semantic.catalog_rx {
            match rx.try_recv() {
                Ok(found) => {
                    self.semantic.catalog_rx = None;
                    if let Some(c) = found {
                        self.semantic.catalog = c;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(500)),
                Err(_) => self.semantic.catalog_rx = None,
            }
        } else if !self.semantic.catalog_asked
            && self.prefs.check_updates
            && (self.prefs.onboarded || self.prefs.last_workspace.is_some())
            && !notecraft_net::lockdown()
        {
            self.semantic.catalog_asked = true;
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(notecraft_ai::catalog::refresh());
            });
            self.semantic.catalog_rx = Some(rx);
        }
    }

    fn semantic_ready(&self) -> bool {
        self.prefs.semantic.enabled
            && self.ws.is_some()
            && self.semantic.installed.as_ref().is_some_and(|l| has_model(l, &self.prefs.semantic.model))
    }

    fn semantic_refresh_models(&mut self) {
        let url = self.prefs.ai.ollama_url.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let t = Timeouts { connect: Duration::from_secs(2), total: Duration::from_secs(5) };
            let _ = tx.send(notecraft_ai::ollama_models(&url, t));
        });
        self.semantic.models_rx = Some(rx);
    }

    fn semantic_start_pull(&mut self, tag: &str) {
        if self.semantic.pull.is_some() {
            return;
        }
        let url = self.prefs.ai.ollama_url.clone();
        let (done, total, cancel) =
            (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (d2, t2, c2) = (done.clone(), total.clone(), cancel.clone());
        let name = tag.to_string();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let r = notecraft_ai::ollama_pull(&url, &name, |d, t| {
                d2.store(d, Ordering::Relaxed);
                t2.store(t, Ordering::Relaxed);
                !c2.load(Ordering::Relaxed)
            });
            let _ = tx.send(r);
        });
        self.semantic.error = None;
        self.semantic.pull = Some(PullJob { tag: tag.to_string(), done, total, cancel, rx });
    }

    /// Chooses the model: vectors made by another one are of no use, they are dropped.
    fn semantic_choose(&mut self, tag: &str) {
        if self.prefs.semantic.model == tag {
            return;
        }
        self.prefs.semantic.model = tag.to_string();
        if let Some(ws) = self.ws.as_mut() {
            ws.semantic_clear();
        }
        self.semantic.queue.clear();
        self.semantic.batch = None;
        self.semantic.last_scan = None;
        self.semantic.found.clear();
        self.semantic.found_for.clear();
    }

    /// Called every frame: keeps the vectors up to date in the background, a few notes at a time.
    pub fn poll_semantic(&mut self, ctx: &egui::Context) {
        self.poll_catalog(ctx);
        if let Some(rx) = &self.semantic.models_rx {
            if let Ok(r) = rx.try_recv() {
                self.semantic.models_rx = None;
                match r {
                    Ok(list) => self.semantic.installed = Some(list),
                    Err(e) => {
                        self.semantic.installed = Some(vec![]);
                        self.semantic.error = Some(e.to_string());
                    }
                }
            }
        }
        if let Some(job) = &self.semantic.pull {
            if let Ok(r) = job.rx.try_recv() {
                self.semantic.pull = None;
                match r {
                    Ok(()) => self.semantic_refresh_models(),
                    Err(e) => self.semantic.error = Some(e.to_string()),
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }
        if !self.prefs.semantic.enabled || self.ws.is_none() {
            return;
        }
        if self.semantic.installed.is_none() && self.semantic.models_rx.is_none() {
            self.semantic_refresh_models();
            return;
        }
        if !self.semantic_ready() {
            return;
        }
        let model = self.prefs.semantic.model.clone();
        if let Some(rx) = &self.semantic.batch {
            match rx.try_recv() {
                Ok(Ok((docs, vectors))) => {
                    self.semantic.batch = None;
                    let mut it = vectors.into_iter();
                    if let Some(ws) = self.ws.as_mut() {
                        for d in &docs {
                            let v: Vec<Vec<f32>> = it.by_ref().take(d.passages.len()).collect();
                            ws.semantic_store(&model, d, v);
                        }
                    }
                    self.semantic.error = None;
                    self.semantic.counts = None;
                }
                Ok(Err(e)) => {
                    // the notes stay queued: tried again in a while (Ollama stopped, model unloaded...)
                    self.semantic.batch = None;
                    self.semantic.error = Some(e);
                    self.semantic.retry_at = Some(Instant::now() + Duration::from_secs(30));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(500));
                    return;
                }
                Err(_) => self.semantic.batch = None,
            }
        }
        if self.semantic.retry_at.is_some_and(|t| Instant::now() < t) {
            ctx.request_repaint_after(Duration::from_secs(5));
            return;
        }
        if self.semantic.queue.is_empty() {
            let due = self.semantic.last_scan.is_none_or(|t| t.elapsed() > RESCAN);
            if due {
                self.semantic.last_scan = Some(Instant::now());
                if let Some(ws) = self.ws.as_mut() {
                    let mut pending = ws.semantic_scan(&model);
                    pending.reverse(); // popped from the end: the order of the workspace
                    self.semantic.queue = pending;
                }
            }
            ctx.request_repaint_after(RESCAN);
        }
        if self.semantic.queue.is_empty() || self.semantic.batch.is_some() {
            return;
        }
        let mut docs: Vec<Pending> = Vec::new();
        let mut n = 0;
        while let Some(d) = self.semantic.queue.pop() {
            n += d.passages.len();
            docs.push(d);
            if n >= BATCH_PASSAGES {
                break;
            }
        }
        let texts: Vec<String> = docs.iter().flat_map(|d| d.passages.iter().cloned()).collect();
        let url = self.prefs.ai.ollama_url.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let t = Timeouts { connect: Duration::from_secs(4), total: Duration::from_secs(600) };
            let r = notecraft_ai::ollama_embed(&url, &model, &texts, t).map(|v| (docs, v)).map_err(|e| e.to_string());
            let _ = tx.send(r);
        });
        self.semantic.batch = Some(rx);
        ctx.request_repaint_after(Duration::from_millis(200));
    }

    /// Notes close in meaning to what is typed in the finder (empty while there is nothing to offer yet).
    pub fn semantic_finder_results(&mut self, ctx: &egui::Context, query: &str) -> Vec<SearchResult> {
        let q = query.trim();
        if !self.semantic_ready() || q.chars().count() < 3 {
            return vec![];
        }
        if self.semantic.typed != q {
            self.semantic.typed = q.to_string();
            self.semantic.typed_at = Some(Instant::now());
        }
        let model = self.prefs.semantic.model.clone();
        let info = self.model_info(&model);
        if let Some(rx) = &self.semantic.query_rx {
            match rx.try_recv() {
                Ok(Ok(v)) => {
                    self.semantic.query_rx = None;
                    let v = notecraft_core::semantic::normalize(v);
                    let min_score = info.min_score;
                    if let Some(ws) = &self.ws {
                        self.semantic.found = ws.semantic_search(&model, &v, 12, min_score);
                    }
                    self.semantic.found_for = std::mem::take(&mut self.semantic.asked);
                }
                Ok(Err(e)) => {
                    self.semantic.query_rx = None;
                    self.semantic.asked.clear();
                    self.semantic.error = Some(e);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(80)),
                Err(_) => self.semantic.query_rx = None,
            }
        }
        let pause_over = self.semantic.typed_at.is_some_and(|t| t.elapsed() >= TYPING_PAUSE);
        if self.semantic.query_rx.is_none() && self.semantic.found_for != q && self.semantic.asked != q {
            if pause_over {
                self.semantic.asked = q.to_string();
                let text = format!("{}{q}", info.query_prefix);
                let url = self.prefs.ai.ollama_url.clone();
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let t = Timeouts { connect: Duration::from_secs(2), total: Duration::from_secs(60) };
                    let r = notecraft_ai::ollama_embed(&url, &model, &[text], t)
                        .map_err(|e| e.to_string())
                        .and_then(|mut v| v.pop().ok_or_else(|| "no vector".to_string()));
                    let _ = tx.send(r);
                });
                self.semantic.query_rx = Some(rx);
            } else {
                ctx.request_repaint_after(TYPING_PAUSE);
            }
        }
        if self.semantic.found_for == q {
            self.semantic.found.clone()
        } else {
            vec![]
        }
    }

    /// "Search by meaning" in the settings: switch, state of the notes, and the models to choose from.
    pub(crate) fn semantic_card(&mut self, ui: &mut Ui) {
        use crate::widgets::text_link;
        let pal = self.pal;
        let lang = self.prefs.lang;
        let model = self.prefs.semantic.model.clone();
        let enabled = self.prefs.semantic.enabled;
        let status = if !enabled {
            String::new()
        } else if !self.semantic_ready() {
            tr(lang, "semantic_need_model").to_string()
        } else {
            let (docs, passages) = match self.semantic.counts {
                Some((c, at)) if at.elapsed() < Duration::from_secs(2) => c,
                _ => {
                    let c = self.ws.as_ref().map_or((0, 0), |w| w.semantic_count(&model));
                    self.semantic.counts = Some((c, Instant::now()));
                    c
                }
            };
            let left = self.semantic.queue.iter().map(|p| p.passages.len()).sum::<usize>();
            if left > 0 || self.semantic.batch.is_some() {
                format!("{docs} {} · {} {left}", tr(lang, "semantic_notes_ready"), tr(lang, "semantic_left"))
            } else {
                format!("{docs} {}, {passages} {}", tr(lang, "semantic_notes_ready"), tr(lang, "semantic_passages"))
            }
        };
        let installed = self.semantic.installed.clone().unwrap_or_default();
        let ram = mac_ram_gb();
        let pulling = self.semantic.pull.as_ref().map(|j| j.tag.clone());
        let mut action: Option<(String, bool)> = None;
        // in use: one line. Off: the models to choose from.
        let in_use = enabled && has_model(&installed, &model);
        if in_use {
            if let Some(false) = crate::widgets::model_row(
                ui,
                &pal,
                tr(lang, "semantic_title"),
                &model,
                None,
                tr(lang, "semantic_what"),
                true,
            ) {
                action = Some((model.clone(), false));
            }
        } else {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(tr(lang, "semantic_title")).size(13.0).color(pal.text))
                    .on_hover_text(tr(lang, "semantic_what"));
            });
        }
        let offered = if in_use { Vec::new() } else { self.semantic.catalog.embeddings.clone() };
        for m in offered {
            let here = has_model(&installed, &m.tag);
            let fetching = pulling.as_deref() == Some(m.tag.as_str());
            let on = enabled && model == m.tag && (here || fetching);
            let (cap_key, use_key, need) = match m.tag.as_str() {
                "bge-m3" => ("cap_emb_bge", "use_emb_bge", 8),
                _ => ("cap_emb_qwen", "use_emb_qwen", 4),
            };
            let rec = m.tag == if ram < 16 { "qwen3-embedding:0.6b" } else { "bge-m3" };
            let heavy = ram > 0 && ram < need;
            let mut parts: Vec<String> = Vec::new();
            if rec {
                parts.push(tr(lang, "rec_short").to_string());
            }
            parts.push(tr(lang, cap_key).to_string());
            parts.push(format!("{:.1} GB", m.size_gb));
            if heavy {
                parts.push(tr(lang, "needs_gb").replace("{need}", &need.to_string()));
            }
            let mut tip = String::new();
            if rec {
                tip.push_str(tr(lang, "rec_badge"));
                tip.push(' ');
            }
            if heavy {
                tip.push_str(&tr(lang, "heavy_tip").replace("{have}", &ram.to_string()));
                tip.push(' ');
            }
            tip.push_str(tr(lang, use_key));
            if let Some(now) = crate::widgets::model_row(
                ui,
                &pal,
                &m.label,
                &parts.join(" \u{b7} "),
                heavy.then_some(pal.danger),
                &tip,
                on,
            ) {
                action = Some((m.tag.clone(), now));
            }
        }
        if let Some((tag, now_on)) = action {
            if now_on {
                if !enabled {
                    self.prefs.semantic.enabled = true;
                    self.semantic.installed = None;
                    self.semantic.last_scan = None;
                }
                let here = has_model(&installed, &tag);
                self.semantic_choose(&tag);
                if !here {
                    self.semantic_start_pull(&tag);
                }
            } else {
                self.prefs.semantic.enabled = false;
                self.semantic.queue.clear();
                self.semantic.batch = None;
                self.semantic.installed = None;
                self.semantic.last_scan = None;
            }
        }
        if !status.is_empty() {
            crate::widgets::row_note(ui, &pal, &status, None);
        }
        if let Some(job) = &self.semantic.pull {
            let (d, t) = (job.done.load(Ordering::Relaxed), job.total.load(Ordering::Relaxed));
            let frac = if t > 0 { d as f32 / t as f32 } else { 0.0 };
            let tag = job.tag.clone();
            let cancel = job.cancel.clone();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.add(egui::ProgressBar::new(frac).desired_width(300.0).text(format!("{tag} {:.0}%", frac * 100.0)));
                if text_link(ui, &pal, tr(lang, "cancel")).clicked() {
                    cancel.store(true, Ordering::Relaxed);
                }
            });
        }
        if let Some(e) = &self.semantic.error {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(e).size(12.0).color(pal.danger));
            });
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new(tr(lang, "semantic_privacy")).size(12.0).color(pal.text_faint));
        });
    }
}

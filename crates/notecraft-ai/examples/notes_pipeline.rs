//! Tries the meeting notes pipeline on a transcript file with a local Ollama model.
//!
//!     cargo run --release -p notecraft-ai --example notes_pipeline -- TRANSCRIPT TEMPLATE TITLE DATE MODEL [OUT]
//!
//! TRANSCRIPT is a text or Markdown file; when it holds a `<details>` block, only that block is read.
use notecraft_ai::pipeline::{write_notes, NotesRequest, Progress};
use notecraft_ai::{complete_with_retry, Engine, Prompt, Timeouts, DEFAULT_OLLAMA_URL};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 5 {
        eprintln!("usage: notes_pipeline TRANSCRIPT TEMPLATE TITLE DATE MODEL [OUT]");
        std::process::exit(2);
    }
    let raw = std::fs::read_to_string(&a[0]).expect("transcript");
    let transcript = match (raw.find("<details"), raw.rfind("</details>")) {
        (Some(s), Some(e)) if e > s => {
            let inner = &raw[s..e];
            inner.split_once('\n').map(|(_, rest)| rest).unwrap_or(inner).to_string()
        }
        _ => raw,
    };
    let template = std::fs::read_to_string(&a[1]).expect("template");
    let structure = format!(
        "Write the notes following this template. Keep its headings and structure, fill each part from the transcript and leave out what was not said:\n\n{template}"
    );
    let engine = Engine::Ollama { url: DEFAULT_OLLAMA_URL.to_string(), model: a[4].clone() };
    let t0 = Instant::now();
    let llm = |p: &Prompt| {
        let t = Instant::now();
        let r = complete_with_retry(
            &engine,
            p,
            Timeouts { connect: Duration::from_secs(6), total: Duration::from_secs(300) },
        );
        eprintln!("  call: {} chars in, {}s", p.system.len() + p.user.len(), t.elapsed().as_secs());
        r
    };
    let req = NotesRequest {
        structure: &structure,
        title: &a[2],
        date: &a[3],
        transcript: &transcript,
        page_notes: "",
        vocabulary: "",
        voices: "",
        detailed: true,
        enhance: Default::default(),
    };
    let progress = Progress::default();
    match write_notes(&llm, &req, &progress) {
        Ok(out) => {
            eprintln!("done in {}s: {} parts, {} lines marked (?)", t0.elapsed().as_secs(), out.parts, out.flagged);
            match a.get(5) {
                Some(path) => std::fs::write(path, &out.markdown).expect("write"),
                None => println!("{}", out.markdown),
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

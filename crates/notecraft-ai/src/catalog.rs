//! The list of models offered for download, kept up to date without a new version of the app: a small
//! `catalog.json` in the project's GitHub repository is read once per launch (with the update check, and
//! never in lockdown), kept on disk, and merged with the list built into the app, which stays the
//! fallback when offline.

use std::path::PathBuf;
use std::time::Duration;

const URL: &str = "https://raw.githubusercontent.com/yanickimhof/notecraft/main/catalog.json";

/// Small models that no longer give notes worth reading: never offered, even if a saved or downloaded list names them.
const RETIRED: &[&str] = &["qwen3:4b", "qwen3:8b"];

/// A language model offered in the model menu (downloaded into Ollama on a click).
#[derive(Debug, Clone, PartialEq)]
pub struct ChatModel {
    pub tag: String,
    pub size_gb: f32,
    /// Memory of the Mac from which it is a sensible choice.
    pub min_ram_gb: u32,
    /// A short note shown next to the model, in English and in French, to help choose ("" = none).
    pub note: String,
    pub note_fr: String,
}

impl ChatModel {
    /// The note in the language of the app (the English one when there is no French one).
    pub fn note(&self, french: bool) -> &str {
        if french && !self.note_fr.is_empty() {
            &self.note_fr
        } else {
            &self.note
        }
    }
}

/// An embedding model for the search by meaning.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbModel {
    pub tag: String,
    pub label: String,
    pub size_gb: f32,
    pub query_prefix: String,
    pub min_score: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Catalog {
    pub chat: Vec<ChatModel>,
    pub embeddings: Vec<EmbModel>,
}

impl Default for Catalog {
    /// The list built into the app.
    fn default() -> Self {
        // sizes from the Ollama library; the small models (4 and 8 billion parameters) are no longer offered
        let chat = [
            ("qwen3.5:9b", 7.6, 16, "Light and fast, suits a 16 GB Mac", "Léger et rapide, convient à un Mac de 16 Go"),
            (
                "qwen3.6:27b-q4_K_M",
                17.0,
                32,
                "Best quality under a 18 GB download: dense 27B, needs 32 GB of memory",
                "Meilleure qualité sous 18 Go de téléchargement : 27B dense, demande 32 Go de mémoire",
            ),
            (
                "gemma4:26b-nvfp4",
                16.0,
                24,
                "Under a 18 GB download and faster than the 27B, needs 24 GB of memory",
                "Sous 18 Go de téléchargement et plus rapide que le 27B, demande 24 Go de mémoire",
            ),
            ("gemma4:26b-mlx", 18.0, 24, "Larger, needs 24 GB", "Plus grand, demande 24 Go"),
            ("qwen3.6:27b-mlx", 19.0, 32, "Larger, needs 32 GB", "Plus grand, demande 32 Go"),
            ("qwen3.6:35b-mlx", 23.0, 48, "The largest, needs 48 GB", "Le plus grand, demande 48 Go"),
        ]
        .into_iter()
        .map(|(t, s, r, n, f)| ChatModel {
            tag: t.into(),
            size_gb: s,
            min_ram_gb: r,
            note: n.into(),
            note_fr: f.into(),
        })
        .collect();
        let embeddings = crate::EMBEDDING_MODELS
            .iter()
            .map(|m| EmbModel {
                tag: m.tag.into(),
                label: m.label.into(),
                size_gb: m.size_gb,
                query_prefix: m.query_prefix.into(),
                min_score: m.min_score,
            })
            .collect();
        Catalog { chat, embeddings }
    }
}

impl Catalog {
    /// Chat models that suit a Mac with `ram_gb` of memory, smallest first.
    pub fn chat_for(&self, ram_gb: u32) -> Vec<&ChatModel> {
        let mut v: Vec<&ChatModel> =
            self.chat.iter().filter(|m| m.min_ram_gb <= ram_gb.max(8) && !RETIRED.contains(&m.tag.as_str())).collect();
        v.sort_by(|a, b| a.size_gb.total_cmp(&b.size_gb));
        v
    }

    pub fn embedding(&self, tag: &str) -> Option<&EmbModel> {
        self.embeddings.iter().find(|m| m.tag == tag)
    }

    /// The built-in list with what the downloaded list adds or changes (by tag). Anything that does not
    /// look right in the downloaded list is ignored, the rest is kept.
    pub fn merged_with(mut self, json: &str) -> Catalog {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return self };
        for e in v["chat"].as_array().into_iter().flatten().take(40) {
            let (Some(tag), Some(size), Some(ram)) =
                (e["tag"].as_str(), e["size_gb"].as_f64(), e["min_ram_gb"].as_u64())
            else {
                continue;
            };
            if !valid_tag(tag) || !(0.1..=500.0).contains(&size) || ram > 1024 {
                continue;
            }
            let short = |k: &str| e[k].as_str().filter(|n| n.len() <= 120).unwrap_or("").to_string();
            let mut m = ChatModel {
                tag: tag.into(),
                size_gb: size as f32,
                min_ram_gb: ram as u32,
                note: short("note"),
                note_fr: short("note_fr"),
            };
            match self.chat.iter_mut().find(|x| x.tag == tag) {
                Some(x) => {
                    // a downloaded entry without a note keeps the one of the built-in list
                    if m.note.is_empty() && m.note_fr.is_empty() {
                        m.note.clone_from(&x.note);
                        m.note_fr.clone_from(&x.note_fr);
                    }
                    *x = m;
                }
                None => self.chat.push(m),
            }
        }
        for e in v["embeddings"].as_array().into_iter().flatten().take(20) {
            let (Some(tag), Some(label), Some(size), Some(score)) =
                (e["tag"].as_str(), e["label"].as_str(), e["size_gb"].as_f64(), e["min_score"].as_f64())
            else {
                continue;
            };
            let prefix = e["query_prefix"].as_str().unwrap_or("");
            if !valid_tag(tag)
                || label.len() > 60
                || prefix.len() > 300
                || !(0.1..=500.0).contains(&size)
                || !(0.05..=0.95).contains(&score)
            {
                continue;
            }
            let m = EmbModel {
                tag: tag.into(),
                label: label.into(),
                size_gb: size as f32,
                query_prefix: prefix.into(),
                min_score: score as f32,
            };
            match self.embeddings.iter_mut().find(|x| x.tag == tag) {
                Some(x) => *x = m,
                None => self.embeddings.push(m),
            }
        }
        self
    }
}

/// An Ollama tag: letters, digits and `. _ : / -`, at most 64 characters.
/// A model name Ollama can take ("qwen3:8b", "library/name:tag"), nothing else.
pub fn valid_tag(t: &str) -> bool {
    !t.is_empty() && t.len() <= 64 && t.chars().all(|c| c.is_ascii_alphanumeric() || ".:_/-".contains(c))
}

fn cache_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join("Library/Application Support/NoteCraft/catalog.json")
}

/// The list as last downloaded merged into the built-in one (the built-in one alone when there is none).
pub fn load_cached() -> Catalog {
    match std::fs::read_to_string(cache_path()) {
        Ok(json) => Catalog::default().merged_with(&json),
        Err(_) => Catalog::default(),
    }
}

/// Downloads the list and keeps it on disk. `None` when offline, refused or in lockdown.
pub fn refresh() -> Option<Catalog> {
    notecraft_net::check(notecraft_net::Purpose::UpdateCheck, URL).ok()?;
    let agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(4)))
        .timeout_global(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .build()
        .new_agent();
    let mut resp = agent.get(URL).header("User-Agent", "NoteCraft").call().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.body_mut().with_config().limit(100_000).read_to_string().ok()?;
    serde_json::from_str::<serde_json::Value>(&body).ok()?;
    if let Some(dir) = cache_path().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(cache_path(), &body);
    Some(Catalog::default().merged_with(&body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_downloaded_list_adds_and_changes_models_and_bad_entries_are_ignored() {
        let json = r#"{"chat":[
            {"tag":"qwen4:35b-a3b","size_gb":36,"min_ram_gb":48},
            {"tag":"qwen3:8b","size_gb":5.3,"min_ram_gb":16},
            {"tag":"bad tag; rm -rf","size_gb":1,"min_ram_gb":8},
            {"tag":"huge","size_gb":9999,"min_ram_gb":8}],
          "embeddings":[{"tag":"new-embed","label":"New","size_gb":0.5,"query_prefix":"q: ","min_score":0.4},
            {"tag":"x","label":"X","size_gb":0.5,"min_score":2.0}]}"#;
        let c = Catalog::default().merged_with(json);
        assert!(c.chat.iter().any(|m| m.tag == "qwen4:35b-a3b"));
        assert_eq!(c.chat.iter().find(|m| m.tag == "qwen3:8b").unwrap().size_gb, 5.3);
        assert!(!c.chat.iter().any(|m| m.tag.contains(' ') || m.tag == "huge"));
        assert!(c.embedding("new-embed").is_some() && c.embedding("x").is_none());
        assert!(c.embedding("bge-m3").is_some(), "the built-in list stays");
        assert_eq!(Catalog::default().merged_with("not json"), Catalog::default());
    }

    #[test]
    fn a_model_that_needs_more_memory_than_the_mac_has_is_not_offered() {
        let c = Catalog::default().merged_with(r#"{"chat":[{"tag":"qwen4:35b-a3b","size_gb":36,"min_ram_gb":48}]}"#);
        assert!(!c.chat_for(16).iter().any(|m| m.tag.starts_with("qwen4")));
        assert!(c.chat_for(64).iter().any(|m| m.tag.starts_with("qwen4")));
        assert!(c.chat_for(16).iter().any(|m| m.tag == "qwen3.5:9b"));
        assert!(!c.chat_for(16).iter().any(|m| m.tag == "gemma4:26b-mlx"));
    }

    #[test]
    fn a_model_under_18_gb_of_download_is_offered_with_a_note_in_each_language() {
        let c = Catalog::default();
        let tags: Vec<String> = c.chat_for(24).iter().map(|m| m.tag.clone()).collect();
        assert!(tags.contains(&"gemma4:26b-nvfp4".to_string()), "{tags:?}");
        assert!(!tags.contains(&"qwen3.6:27b-q4_K_M".to_string()), "{tags:?}");
        let m = c.chat.iter().find(|m| m.tag == "gemma4:26b-nvfp4").unwrap();
        assert!(m.note(false).contains("18 GB") && m.note(true).contains("18 Go"));
        // a downloaded entry without a note keeps the built-in one
        let c = c.merged_with(r#"{"chat":[{"tag":"gemma4:26b-nvfp4","size_gb":16,"min_ram_gb":24}]}"#);
        assert!(!c.chat.iter().find(|m| m.tag == "gemma4:26b-nvfp4").unwrap().note(false).is_empty());
    }

    #[test]
    fn small_models_are_never_offered() {
        let tags: Vec<String> = Catalog::default().chat_for(24).iter().map(|m| m.tag.clone()).collect();
        assert!(tags.contains(&"qwen3.5:9b".to_string()) && tags.contains(&"gemma4:26b-mlx".to_string()), "{tags:?}");
        assert!(!tags.iter().any(|t| t == "qwen3:4b" || t == "qwen3:8b"), "{tags:?}");
        // a downloaded list that still names them does not bring them back
        let c = Catalog::default()
            .merged_with(r#"{"chat":[{"tag":"qwen3:4b","size_gb":2.5,"min_ram_gb":8},{"tag":"qwen3:8b","size_gb":5.2,"min_ram_gb":16}]}"#);
        assert!(!c.chat_for(64).iter().any(|m| m.tag == "qwen3:4b" || m.tag == "qwen3:8b"));
    }
}

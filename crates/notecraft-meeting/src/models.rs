//! The speech models a person can download, and where they are kept.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// One downloadable Whisper model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WhisperModel {
    pub id: &'static str,
    pub label: &'static str,
    pub file: &'static str,
    /// Approximate download size in megabytes.
    pub size_mb: u32,
    /// One short line on what it is good for (English; translated in the app).
    pub note: &'static str,
}

const BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

pub const MODELS: &[WhisperModel] = &[
    WhisperModel { id: "base", label: "Base", file: "ggml-base-q5_1.bin", size_mb: 60, note: "fast_light" },
    WhisperModel { id: "small", label: "Small", file: "ggml-small-q5_1.bin", size_mb: 190, note: "balanced" },
    WhisperModel {
        id: "turbo",
        label: "Large v3 Turbo",
        file: "ggml-large-v3-turbo-q5_0.bin",
        size_mb: 574,
        note: "best",
    },
    // Full precision (f16): the weights as OpenAI trained them, without the 5-bit compression above.
    WhisperModel {
        id: "turbo-f16",
        label: "Large v3 Turbo, full precision",
        file: "ggml-large-v3-turbo.bin",
        size_mb: 1625,
        note: "full",
    },
    WhisperModel {
        id: "large-f16",
        label: "Large v3, full precision",
        file: "ggml-large-v3.bin",
        size_mb: 3095,
        note: "full_max",
    },
];

/// Models too small to give a transcript worth reading: still known (an old setting may name one, and the
/// tests use the smallest) but no longer offered in any menu.
const RETIRED: &[&str] = &["base", "small"];

/// The speech models offered in the menus: only those that can give a good transcript.
pub fn offered() -> impl Iterator<Item = &'static WhisperModel> {
    MODELS.iter().filter(|m| !RETIRED.contains(&m.id))
}

impl WhisperModel {
    pub fn by_id(id: &str) -> Option<&'static WhisperModel> {
        MODELS.iter().find(|m| m.id == id)
    }

    pub fn url(&self) -> String {
        format!("{BASE_URL}/{}", self.file)
    }

    pub fn path(&self) -> PathBuf {
        models_dir().join(self.file)
    }

    pub fn installed(&self) -> bool {
        self.path().is_file()
    }

    pub fn delete(&self) -> std::io::Result<()> {
        match fs::remove_file(self.path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// Models live next to the other app data, outside the notes folder.
pub fn models_dir() -> PathBuf {
    app_data().join("whisper")
}

pub(crate) fn app_data() -> PathBuf {
    notecraft_net::dirs::data_dir()
}

fn client() -> notecraft_net::Client {
    notecraft_net::Client::new(notecraft_net::Purpose::ModelDownload, |b| {
        b.timeout_connect(Some(std::time::Duration::from_secs(15)))
            // This limit covers the whole body, not each read: it must outlast the largest model on a slow line.
            .timeout_recv_body(Some(std::time::Duration::from_secs(45 * 60)))
            // The macOS certificate store, so a company proxy or antivirus that re-signs HTTPS is trusted.
            .tls_config(
                notecraft_net::ureq::tls::TlsConfig::builder()
                    .root_certs(notecraft_net::ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
    })
}

/// A network error in words a person can act on, with the technical detail kept at the end.
fn explain(url: &str, err: &str) -> String {
    let host = url.split('/').nth(2).unwrap_or(url);
    let low = err.to_lowercase();
    let why = if low.contains("status code 401") || low.contains("status code 403") {
        format!("{host} refused the request (access denied: a proxy or a filter may be blocking it)")
    } else if low.contains("status code 404") {
        format!("the file was not found on {host}")
    } else if low.contains("status code 429") || low.contains("status code 5") {
        format!("{host} is busy, try again in a few minutes")
    } else if low.contains("certificate") || low.contains("tls") || low.contains("handshake") {
        "the secure connection was refused: a company proxy or an antivirus may be inspecting HTTPS".to_string()
    } else if low.contains("dns") || low.contains("host") || low.contains("resolve") || low.contains("lookup") {
        format!("{host} cannot be reached: check the internet connection, VPN and DNS")
    } else if low.contains("timeout") || low.contains("timed out") {
        format!("{host} does not answer: check the internet connection, VPN or firewall")
    } else if low.contains("connection") {
        format!("the connection to {host} failed: check the internet connection, VPN or firewall")
    } else {
        format!("download from {host} failed")
    };
    format!("{why} ({err})")
}

/// Downloads `url` into `dest`, through a `.part` file: `dest` exists only when the file is complete.
/// `progress(done, total)` is about this file alone and returns false to cancel.
fn fetch(
    url: &str,
    dest: &Path,
    fallback_total: u64,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), String> {
    let resp = client().get_following(url, &[]).map_err(|e| match e {
        notecraft_net::FetchError::Blocked(b) => b.to_string(),
        other => explain(url, &other.to_string()),
    })?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(fallback_total);
    let part = dest.with_extension("part");
    let mut file = fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut body = resp.into_body();
    let mut reader = body.as_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(&part);
            e.to_string()
        })?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if !progress(done, total) {
            drop(file);
            let _ = fs::remove_file(&part);
            return Err("cancelled".into());
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    // A truncated download must never look like an installed model.
    if done < total.saturating_sub(total / 50) {
        let _ = fs::remove_file(&part);
        return Err("incomplete download".into());
    }
    fs::rename(&part, dest).map_err(|e| e.to_string())
}

/// Downloads `model` into the models folder. `progress(done, total)` returns false to cancel.
/// The file appears under its final name only when complete.
pub fn download(model: &WhisperModel, mut progress: impl FnMut(u64, u64) -> bool) -> Result<(), String> {
    fs::create_dir_all(models_dir()).map_err(|e| e.to_string())?;
    fetch(&model.url(), &model.path(), u64::from(model.size_mb) * 1_000_000, &mut progress)
}

// ---- Parakeet (NVIDIA), the second speech engine: fast, English and 24 other languages, no custom vocabulary.

const PARAKEET_URL: &str = "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main";

/// The files of the quantized Parakeet TDT 0.6B v3 and their exact sizes in bytes. They live together in one folder.
pub const PARAKEET_FILES: &[(&str, u64)] =
    &[("encoder-model.int8.onnx", 652_183_999), ("decoder_joint-model.int8.onnx", 18_202_004), ("vocab.txt", 93_939)];

/// Approximate download size in megabytes.
pub const PARAKEET_MB: u32 = 670;

/// Where the Parakeet files are kept (next to the Whisper ones, outside the notes folder).
pub fn parakeet_dir() -> PathBuf {
    app_data().join("parakeet")
}

/// True when every file is there: a file takes its final name only once complete.
pub fn parakeet_installed() -> bool {
    let dir = parakeet_dir();
    PARAKEET_FILES.iter().all(|(name, _)| dir.join(name).is_file())
}

/// Removes the Parakeet files; nothing to do when they are not there.
pub fn parakeet_delete() -> std::io::Result<()> {
    match fs::remove_dir_all(parakeet_dir()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Downloads the Parakeet files one after the other. `progress(done, total)` covers all of them and returns
/// false to cancel. Files already complete are not downloaded again.
pub fn parakeet_download(mut progress: impl FnMut(u64, u64) -> bool) -> Result<(), String> {
    let dir = parakeet_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let total: u64 = PARAKEET_FILES.iter().map(|(_, n)| n).sum();
    let mut before = 0u64;
    for (name, size) in PARAKEET_FILES {
        let dest = dir.join(name);
        if !dest.is_file() {
            let base = before;
            fetch(&format!("{PARAKEET_URL}/{name}"), &dest, *size, &mut |d, _| progress(base + d, total))?;
        }
        before += size;
        if !progress(before, total) {
            return Err("cancelled".into());
        }
    }
    Ok(())
}

// ---- Speaker model (WeSpeaker ResNet34, CC BY 4.0): tells voices apart better than the built-in voice print.

/// Fixed revision of the model repository, so what is downloaded is what was reviewed.
const SPEAKER_URL: &str = "https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34-LM/resolve/f0c48c298fd835726c27956a5d617bad7115627e/voxceleb_resnet34_LM.onnx";
pub const SPEAKER_FILE: &str = "voxceleb_resnet34_LM.onnx";
pub const SPEAKER_BYTES: u64 = 26_530_309;
/// Approximate download size in megabytes.
pub const SPEAKER_MB: u32 = 27;

pub fn speaker_dir() -> PathBuf {
    app_data().join("speaker")
}

pub fn speaker_path() -> PathBuf {
    speaker_dir().join(SPEAKER_FILE)
}

pub fn speaker_installed() -> bool {
    std::fs::metadata(speaker_path()).is_ok_and(|m| m.len() == SPEAKER_BYTES)
}

pub fn speaker_delete() -> std::io::Result<()> {
    match fs::remove_dir_all(speaker_dir()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Downloads the speaker model. `progress(done, total)` returns false to cancel.
pub fn speaker_download(mut progress: impl FnMut(u64, u64) -> bool) -> Result<(), String> {
    fs::create_dir_all(speaker_dir()).map_err(|e| e.to_string())?;
    fetch(SPEAKER_URL, &speaker_path(), SPEAKER_BYTES, &mut progress)
}

// ---- Voice activity model (Silero VAD v5.1.2, MIT), used by Whisper to skip silence and noise.

/// Fixed revision of the repository, so what is downloaded is what was reviewed.
pub const VAD_URL: &str = "https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v5.1.2.bin";
pub const VAD_FILE: &str = "ggml-silero-v5.1.2.bin";
pub const VAD_BYTES: u64 = 885_098;

/// Where the voice activity model is kept; a file copied there by hand is used too.
pub fn vad_path() -> PathBuf {
    app_data().join("vad").join(VAD_FILE)
}

pub fn vad_installed() -> bool {
    std::fs::metadata(vad_path()).is_ok_and(|m| m.len() == VAD_BYTES)
}

pub fn vad_delete() -> std::io::Result<()> {
    match fs::remove_dir_all(app_data().join("vad")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Downloads the voice activity model. `progress(done, total)` returns false to cancel.
pub fn vad_download(mut progress: impl FnMut(u64, u64) -> bool) -> Result<(), String> {
    fs::create_dir_all(app_data().join("vad")).map_err(|e| e.to_string())?;
    fetch(VAD_URL, &vad_path(), VAD_BYTES, &mut progress)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_consistent() {
        assert!(WhisperModel::by_id("small").is_some());
        // the two smallest are known but not offered; the ones worth using are
        let offered: Vec<&str> = offered().map(|m| m.id).collect();
        assert!(!offered.contains(&"base") && !offered.contains(&"small"));
        assert!(offered.contains(&"turbo-f16") && offered.contains(&"large-f16"));
        assert!(WhisperModel::by_id("nope").is_none());
        for m in MODELS {
            assert!(m.url().starts_with("https://huggingface.co/"));
            assert!(m.file.ends_with(".bin"));
        }
    }

    #[test]
    fn parakeet_files_are_listed_with_their_sizes() {
        assert!(PARAKEET_URL.starts_with("https://huggingface.co/"));
        assert!(VAD_URL.starts_with("https://huggingface.co/") && VAD_URL.ends_with(VAD_FILE));
        let mb = PARAKEET_FILES.iter().map(|(_, n)| n).sum::<u64>() / 1_000_000;
        assert_eq!(mb, u64::from(PARAKEET_MB), "the size shown to the person must match the files");
        assert!(PARAKEET_FILES.iter().any(|(n, _)| n.starts_with("encoder")));
        assert!(PARAKEET_FILES.iter().any(|(n, _)| *n == "vocab.txt"));
        assert!(parakeet_dir().ends_with("NoteCraft/parakeet"));
    }

    #[test]
    #[ignore = "uses the network"]
    fn a_full_precision_download_starts() {
        for id in ["turbo-f16", "large-f16"] {
            let m = WhisperModel::by_id(id).unwrap();
            let dest = std::env::temp_dir().join(format!("nc-probe-{id}.bin"));
            let r = fetch(&m.url(), &dest, u64::from(m.size_mb) * 1_000_000, &mut |d, _| d < 8_000_000);
            assert_eq!(r, Err("cancelled".to_string()), "{id}");
        }
    }
}

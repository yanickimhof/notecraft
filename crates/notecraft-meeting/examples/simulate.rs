//! Simulated meeting: macOS voices read a script, the audio is degraded on purpose, and the real engine
//! (the same code as "Transcribe again") transcribes it. The result is compared with the script, so a change to
//! the voices or the transcription can be checked in minutes, without a real meeting.
//!
//! Usage: cargo run --release -p notecraft-meeting --example simulate -- [options]
//!   --quality clean|phone|noisy|far   how bad the audio is (default clean)
//!   --mode call|room|hybrid|laptop    call: headset, "Me" on the microphone and the others on the system track;
//!                                     room: everybody on one microphone;
//!                                     hybrid: three in the room, three on the TV speaker of a call (heard by both tracks);
//!                                     laptop: a call without headset, the speaker leaks into the microphone (default call)
//!   --limit N                         people expected, as the participants list gives them (default 0 = unknown)
//!   --script FILE                     lines "Name: text" (default: a built-in meeting of six people)
//!   --overlap                         people sometimes talk over each other
//!   --engine auto|whisper|parakeet    (default auto)
//! Writes target/sim/transcript.md and target/sim/expected.md. Nothing leaves this Mac.

#[path = "support/clean.rs"]
mod clean;
use notecraft_meeting::replay::{self, Options, Progress};
use notecraft_meeting::wav::WavWriter;
use notecraft_meeting::{lines, WhisperModel, SAMPLE_RATE};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Invented people and a made-up subject: nothing here comes from a real meeting.
const SCRIPT: &str = "\
Julie: Bonjour à tous, merci d'être là. Le but de ce point est de décider comment présenter les cas d'usage au comité de pilotage.
Marc: Oui, j'ai préparé une liste avec la consommation de pièces, les anomalies de production et les scans anormaux des clients.
Nina: Moi je trouve que le terme anomalie de vieillissement n'est pas clair pour quelqu'un qui ne connaît pas le produit.
Marc: D'accord, alors on l'appelle consommation de pièces. C'est décidé, on change le nom dans le fichier.
Paul: Pour le marquage, I would prefer to say marked and unmarked instead of scoped and unscoped, but it is only my preference.
Sophie: On ne l'a pas tranché aujourd'hui, on y reviendra la semaine prochaine avec le client.
Julie: Il y a aussi la question de qui voit quoi. Les anomalies de production, est-ce que le ministère doit les voir ?
Luc: Je pense que oui pour les plus importantes, mais je ne sais pas encore à partir de quel seuil.
Nina: Il faudrait que quelqu'un relise le fichier complet avant la fin de la semaine, il reste des erreurs de vocabulaire.
Paul: Julie, tu peux envoyer la nouvelle version aux équipes avant jeudi, s'il te plaît ?
Julie: Oui, je l'envoie jeudi matin, pas de problème.
Marc: Et pour le budget du pilote, on a parlé de quarante mille francs, mais ce n'est pas validé.
Sophie: Right, nothing is signed yet. We need the approval of the steering committee first.
Luc: Alors on se retrouve lundi à dix heures pour faire le point. Merci à tous.
";

/// The voice of each person: all different, all French or bilingual.
const VOICES: &[(&str, &str)] = &[
    ("Julie", "Amélie (French (Canada))"),
    ("Marc", "Thomas"),
    ("Nina", "Flo (French (France))"),
    ("Paul", "Eddy (French (France))"),
    ("Sophie", "Sandy (French (Canada))"),
    ("Luc", "Grandpa (French (France))"),
];

/// What a good set of notes must contain, written from the script.
const EXPECTED: &str = "\
# What the notes must say

Decisions (the only one):
- Rename \"aging anomaly\" to \"part consumption\" (Marc, 4th line)

Provisional, NOT decisions:
- Marked/unmarked instead of scoped/unscoped (Paul: only a preference; Sophie: not settled)
- Budget of 40,000 francs (not validated)
- Whether the ministry sees production anomalies, and from which threshold (open)

Actions:
- Julie: send the new version to the teams before Thursday (owner named)
- Someone: proofread the whole file before the end of the week (NO owner named: must say unassigned)

Next meeting: Monday at 10:00

People: Julie, Marc, Nina, Paul, Sophie, Luc (nobody else, no \"Accepted\")
";

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f32) / (u32::MAX >> 1) as f32
    }
}

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
}

fn flag(name: &str) -> bool {
    std::env::args().any(|x| x == name)
}

/// One line of speech as 16 kHz samples.
fn speak(voice: &str, text: &str, dir: &Path, n: usize) -> Vec<f32> {
    let (aiff, wav) = (dir.join(format!("{n}.aiff")), dir.join(format!("{n}.wav")));
    let ok = Command::new("say").args(["-v", voice, "-o"]).arg(&aiff).arg(text).status().is_ok_and(|s| s.success())
        && Command::new("afconvert")
            .args(["-f", "WAVE", "-d", "LEF32@16000", "-c", "1"])
            .arg(&aiff)
            .arg(&wav)
            .status()
            .is_ok_and(|s| s.success());
    assert!(ok, "the voice {voice} could not be used (System Settings, Accessibility, Spoken content, System voice)");
    let b = std::fs::read(&wav).expect("wav");
    let at = b.windows(4).position(|w| w == b"data").expect("data chunk") + 8;
    b[at..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

/// One-pole filters: keeps roughly 300 Hz to 3.4 kHz, like a phone line.
fn phone(x: &mut [f32]) {
    let sr = SAMPLE_RATE as f32;
    let lp = 1.0 - (-2.0 * std::f32::consts::PI * 3400.0 / sr).exp();
    let hp = (-2.0 * std::f32::consts::PI * 300.0 / sr).exp();
    let (mut y, mut prev_in, mut prev_hp) = (0f32, 0f32, 0f32);
    for s in x.iter_mut() {
        y += lp * (*s - y);
        prev_hp = hp * (prev_hp + y - prev_in);
        prev_in = y;
        *s = prev_hp * 1.4;
    }
}

fn noise(x: &mut [f32], snr_db: f32, rng: &mut Rng) {
    let power = x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32;
    let amp = (power / 10f32.powf(snr_db / 10.0)).sqrt() * 1.7;
    let mut brown = 0f32;
    for s in x.iter_mut() {
        brown = (brown + (rng.next() - 0.5) * 0.2).clamp(-1.0, 1.0);
        *s += amp * ((rng.next() - 0.5) + brown * 0.5);
    }
}

/// A room: the voice arrives with a few echoes, and quieter.
fn room(x: &mut [f32], gain: f32) {
    let sr = SAMPLE_RATE;
    let src = x.to_vec();
    for (delay_ms, gain) in [(35usize, 0.35f32), (80, 0.25), (140, 0.15)] {
        let d = delay_ms * sr / 1000;
        for i in d..x.len() {
            x[i] += src[i - d] * gain;
        }
    }
    x.iter_mut().for_each(|s| *s *= gain);
}

fn degrade(x: &mut [f32], quality: &str, rng: &mut Rng) {
    match quality {
        "phone" => phone(x),
        "noisy" => noise(x, 12.0, rng),
        "far" => {
            room(x, 0.45);
            noise(x, 15.0, rng);
        }
        _ => {}
    }
}

/// What a cleaning step before the transcription could do: remove the rumble below 100 Hz and bring the
/// level to a comfortable one. Tried here first, to see whether it is worth putting in the app.
fn prep(x: &mut [f32]) {
    let a = (-2.0 * std::f32::consts::PI * 100.0 / SAMPLE_RATE as f32).exp();
    let (mut prev_in, mut prev_out) = (0f32, 0f32);
    for s in x.iter_mut() {
        let y = a * (prev_out + *s - prev_in);
        prev_in = *s;
        prev_out = y;
        *s = y;
    }
    let mut sorted: Vec<f32> = x.iter().map(|v| v.abs()).collect();
    sorted.sort_by(f32::total_cmp);
    let loud = sorted.get(sorted.len() * 99 / 100).copied().unwrap_or(0.0);
    if loud > 1e-4 {
        let g = (0.6 / loud).min(8.0);
        x.iter_mut().for_each(|v| *v = (*v * g).clamp(-1.0, 1.0));
    }
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(notecraft_ai_fold).collect()
}

/// Accents removed, so "décidé" and "decide" are the same word.
fn notecraft_ai_fold(w: &str) -> String {
    w.chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Share of the words of the script that the transcript got wrong (edit distance over words).
fn word_error_rate(reference: &[String], heard: &[String]) -> f32 {
    let (n, m) = (reference.len(), heard.len());
    let mut prev: Vec<usize> = (0..=m).collect();
    for i in 1..=n {
        let mut cur = vec![i; m + 1];
        for j in 1..=m {
            let sub = prev[j - 1] + usize::from(reference[i - 1] != heard[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        prev = cur;
    }
    prev[m] as f32 / n.max(1) as f32
}

fn main() {
    let quality = arg("--quality").unwrap_or_else(|| "clean".into());
    let mode = arg("--mode").unwrap_or_else(|| "call".into());
    let limit: usize = arg("--limit").and_then(|v| v.parse().ok()).unwrap_or(0);
    let engine = arg("--engine").unwrap_or_else(|| "auto".into());
    let script = arg("--script").map(|p| std::fs::read_to_string(p).expect("script")).unwrap_or_else(|| SCRIPT.into());
    // where each person is: "room" = one microphone for the whole room, "hybrid" = three people in the room and
    // three on the TV speaker of a call, "laptop" = a call without headset (the speaker leaks into the microphone),
    // "call" = headset (microphone only for the person recording)
    let is_room = mode == "room";
    let in_room = |who: &str| match mode.as_str() {
        "room" => true,
        "hybrid" => ["Julie", "Marc", "Nina"].contains(&who),
        _ => who == "Julie",
    };
    let leaks = mode == "hybrid" || mode == "laptop";
    let out_dir = PathBuf::from("target/sim");
    let work = std::env::temp_dir().join(format!("nc-sim-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&work);
    let _ = std::fs::create_dir_all(&out_dir);

    let model = WhisperModel::by_id("turbo-f16")
        .filter(|m| m.installed())
        .expect("install the speech model in NoteCraft first");
    let mut rng = Rng(7);

    // 1. the voices read the script
    let mut told: Vec<(String, Vec<f32>)> = Vec::new();
    for (i, l) in script.lines().filter(|l| l.contains(':')).enumerate() {
        let (who, text) = l.split_once(':').expect("Name: text");
        let who = who.trim();
        let voice = VOICES.iter().find(|v| v.0 == who).map_or(VOICES[0].1, |v| v.1);
        eprintln!("voice {who}: {}", text.trim().chars().take(50).collect::<String>());
        told.push((who.to_string(), speak(voice, text.trim(), &work, i)));
    }
    let _ = std::fs::remove_dir_all(&work);

    // 2. the timeline: who speaks when, with pauses (and people talking over each other)
    let mut mic: Vec<f32> = Vec::new();
    let mut sys: Vec<f32> = Vec::new();
    let mut at: Vec<(String, f32, f32)> = Vec::new();
    let mut cursor = 0usize;
    let overlap = flag("--overlap");
    for (who, audio) in &told {
        let pause = ((0.4 + rng.next() * 0.9) * SAMPLE_RATE as f32) as usize;
        cursor += pause;
        if overlap && rng.next() < 0.25 {
            cursor = cursor.saturating_sub(pause + SAMPLE_RATE / 2);
        }
        let people = ["Julie", "Marc", "Nina", "Paul", "Sophie", "Luc"];
        let idx = people.iter().position(|p| p == who).unwrap_or(0);
        let place = |track: &mut Vec<f32>, a: &[f32]| {
            if track.len() < cursor + a.len() {
                track.resize(cursor + a.len(), 0.0);
            }
            for (k, v) in a.iter().enumerate() {
                track[cursor + k] += v;
            }
        };
        if in_room(who) {
            let mut a = audio.clone();
            if mode == "room" || mode == "hybrid" {
                // people sit at different distances from the microphone
                room(&mut a, [1.0, 0.8, 0.6, 0.5, 0.7, 0.4][idx]);
            }
            place(&mut mic, &a);
        } else {
            place(&mut sys, audio);
            if leaks {
                // the speaker is heard by the microphone: quieter, late and echoing
                let mut a = audio.clone();
                room(&mut a, 0.35);
                place(&mut mic, &a);
            }
        }
        at.push((who.clone(), cursor as f32 / SAMPLE_RATE as f32, (cursor + audio.len()) as f32 / SAMPLE_RATE as f32));
        cursor += audio.len();
    }
    let total = mic.len().max(sys.len());
    mic.resize(total, 0.0);
    sys.resize(total, 0.0);
    degrade(&mut mic, &quality, &mut rng);
    degrade(&mut sys, &quality, &mut rng);
    if flag("--prep") {
        prep(&mut mic);
        prep(&mut sys);
    }
    if flag("--denoise") {
        mic = clean::clean(&mic);
        sys = clean::clean(&sys);
    }

    // 3. the files, as the app keeps them
    let kept = std::env::temp_dir().join(format!("nc-sim-meeting-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&kept);
    for (name, audio) in [("mic", &mic), ("system", &sys)] {
        if name == "system" && is_room {
            continue;
        }
        let mut w = WavWriter::create(&kept.join(format!("1-{name}.wav"))).expect("wav");
        w.write(audio).expect("write");
    }
    eprintln!(
        "meeting of {:.0} s, {} people, quality {quality}, mode {mode}",
        total as f32 / SAMPLE_RATE as f32,
        VOICES.len()
    );

    // 4. the real engine
    let opts = Options {
        model: model.path(),
        model_id: model.id.to_string(),
        language: "auto".into(),
        vocabulary: String::new(),
        engine,
        me: "Me".into(),
        others: "Speaker".into(),
        vad: notecraft_meeting::models::vad_installed(),
        speakers: limit,
    };
    let outcome = replay::run(
        &kept,
        &["1-mic.wav".to_string(), "1-system.wav".to_string()],
        is_room,
        &opts,
        &Progress::default(),
    )
    .expect("transcription");
    let _ = std::fs::remove_dir_all(&kept);

    // 5. the result against the script
    let lines_out = lines::in_order(outcome.lines.clone());
    let mut md = String::from("# Simulated meeting\n\nParticipants: Julie, Marc, Nina, Paul, Sophie, Luc\n\n");
    for l in &lines_out {
        md.push_str(&format!("  {l}\n\n"));
    }
    std::fs::write(out_dir.join("transcript.md"), md).expect("transcript");
    std::fs::write(out_dir.join("expected.md"), EXPECTED).expect("expected");

    // who each line was given to, against who really spoke at that moment
    let mut table: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for l in &lines_out {
        let Some(t) = lines::line_secs(l) else { continue };
        let label =
            notecraft_meeting::transcribe::split_time(l).1.split(" : ").next().unwrap_or("?").trim().to_string();
        let real = at.iter().rfind(|a| a.1 <= t + 1.0).map_or("?", |a| a.0.as_str());
        *table.entry(real.to_string()).or_default().entry(label).or_default() += 1;
    }
    let labels: std::collections::BTreeSet<&String> = table.values().flat_map(|m| m.keys()).collect();
    let expected_people = at.iter().map(|a| a.0.as_str()).collect::<std::collections::BTreeSet<_>>().len();
    println!("\n=== who was given to whom (real person: labels in the transcript) ===");
    let (mut right, mut all) = (0usize, 0usize);
    for (real, m) in &table {
        let best = m.values().max().copied().unwrap_or(0);
        right += best;
        all += m.values().sum::<usize>();
        println!("{real:8} {m:?}");
    }
    let heard: Vec<String> = lines_out
        .iter()
        .flat_map(|l| words(notecraft_meeting::transcribe::split_time(l).1.split_once(" : ").map_or("", |x| x.1)))
        .collect();
    let reference: Vec<String> = script.lines().filter_map(|l| l.split_once(':')).flat_map(|(_, t)| words(t)).collect();
    println!("\n=== summary ===");
    println!("people: {expected_people} in the script, {} labels in the transcript ({:?})", labels.len(), labels);
    println!("lines given to the label that best matches their speaker: {right}/{all}");
    println!("word error rate: {:.0} %", word_error_rate(&reference, &heard) * 100.0);
    println!(
        "RESULT prep={} dn={} quality={quality} mode={mode} limit={limit} overlap={overlap} people={expected_people} labels={} given={right}/{all} wer={:.0}",
        flag("--prep"),
        flag("--denoise"),
        labels.len(),
        word_error_rate(&reference, &heard) * 100.0
    );
    let tag = format!(
        "{quality}-{mode}-{limit}{}{}",
        if overlap { "-overlap" } else { "" },
        if flag("--prep") {
            "-prep"
        } else if flag("--denoise") {
            "-dn"
        } else {
            ""
        }
    );
    let _ = std::fs::copy(out_dir.join("transcript.md"), out_dir.join(format!("transcript-{tag}.md")));
    println!("transcript: target/sim/transcript-{tag}.md");
}

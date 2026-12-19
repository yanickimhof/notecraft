#[test]
fn a_glossary_line_with_an_arrow_is_read_like_the_equals_form() {
    let raw = "Elio, Helio → Surelio\nEUDR -> EUDR regulation\nJulie";
    assert_eq!(
        vocabulary_aliases(raw),
        vec![
            ("Surelio".to_string(), vec!["Elio".to_string(), "Helio".to_string()]),
            ("EUDR regulation".to_string(), vec!["EUDR".to_string()]),
        ]
    );
    assert_eq!(vocabulary_terms(raw), vec!["Surelio", "EUDR regulation", "Julie"]);
}

use super::*;

#[test]
fn the_call_heard_again_on_the_microphone_is_left_out_and_real_lines_go_out_in_time() {
    let mut e = Echo::default();
    e.waiting.push_back((10.0, 14.0, "[00:10] Me : bonjour tout le monde, on commence le budget".into(), 0.01));
    e.waiting.push_back((20.0, 23.0, "[00:20] Me : je pense que c'est une excellente idée".into(), 0.01));
    e.mic_until = 25.0;
    assert!(e.release(false).is_empty(), "held until the other track is done");
    e.remote.push_back((9.0, 15.0, echo_words("Bonjour tout le monde, on commence le budget"), 0.05));
    e.remote_until = 30.0;
    let out = e.release(false);
    assert_eq!(out.len(), 2);
    assert!(matches!(&out[0], Event::Note(n) if n.contains("echo")), "{out:?}");
    assert!(matches!(&out[1], Event::Text(t) if t.contains("excellente")), "{out:?}");
}

#[test]
fn my_voice_on_the_microphone_is_not_an_echo_of_its_copy_on_the_other_track() {
    // case C: a colleague's microphone sends my voice back through the call, quieter than the original
    let mut e = Echo::default();
    e.waiting.push_back((10.0, 14.0, "[00:10] Me : bonjour tout le monde, on commence le budget".into(), 0.08));
    e.remote.push_back((10.5, 14.5, echo_words("bonjour tout le monde on commence le budget"), 0.01));
    e.mic_until = 30.0;
    e.remote_until = 30.0;
    let out = e.release(false);
    assert!(matches!(&out[0], Event::Text(t) if t.contains("Me :")), "{out:?}");
    // the call heard through the speakers: quieter on the microphone than on the other track, so it goes
    let mut e = Echo::default();
    e.waiting.push_back((10.0, 14.0, "[00:10] Me : bonjour tout le monde, on commence le budget".into(), 0.01));
    e.remote.push_back((9.0, 15.0, echo_words("bonjour tout le monde on commence le budget"), 0.05));
    e.mic_until = 30.0;
    e.remote_until = 30.0;
    assert!(matches!(&e.release(false)[0], Event::Note(_)));
}

#[test]
fn a_sentence_heard_again_and_again_is_dropped_after_two_times() {
    let mut r = Repeats::default();
    assert!(!r.too_many("m:", 10.0, "Je ne suis pas content."));
    assert!(!r.too_many("m:", 20.0, "Je ne suis pas content"));
    assert!(r.too_many("m:", 30.0, "je ne suis pas content !"));
    // another track, another sentence, or much later: kept
    assert!(!r.too_many("r:", 31.0, "Je ne suis pas content"));
    assert!(!r.too_many("m:", 32.0, "On commence par le budget"));
    assert!(!r.too_many("m:", 120.0, "Je ne suis pas content"));
}

#[test]
fn a_run_of_numbers_alone_is_not_speech_but_a_sentence_with_numbers_is() {
    assert!(is_noise("4. 5. 5. 6. 6. 7."));
    assert!(!is_noise("On a 4 sites et 5 clients."));
    assert!(!is_noise("12, 15."));
}

#[test]
fn dots_and_foreign_subtitle_credits_are_not_speech() {
    for t in ["...", "…", " - ", "Altyazı M.K.", "Sottotitoli creati dalla comunità", "字幕由Amara.org社区提供"]
    {
        assert!(is_noise(t), "{t}");
    }
    assert!(!is_noise("On commence par le budget."));
}

#[test]
fn a_line_is_not_held_back_forever_when_the_other_track_lags() {
    let mut e = Echo::default();
    e.waiting.push_back((10.0, 14.0, "[00:10] Me : une phrase assez longue pour compter".into(), 0.01));
    e.mic_until = 30.0;
    assert!(e.release(false).is_empty());
    e.mic_until = 80.0;
    assert_eq!(e.release(false).len(), 1);
    e.waiting.push_back((90.0, 92.0, "[01:30] Me : oui".into(), 0.01));
    assert!(matches!(&e.release(true)[0], Event::Text(_)), "short lines are never echoes");
}

#[test]
fn the_language_changes_only_when_the_new_one_clearly_wins() {
    let sc = |fr: f32, en: f32| vec![("fr".to_string(), fr), ("en".to_string(), en)];
    let mut p = LanguagePick::new("auto");
    assert_eq!(p.allowed, ["fr", "en"]);
    assert_eq!(p.next(&sc(0.3, 0.2)), Some("fr"), "the first piece decides");
    assert_eq!(p.next(&sc(0.25, 0.3)), Some("fr"), "a small lead does nothing");
    assert_eq!(p.next(&sc(0.3, 0.6)), Some("fr"), "a clear lead once: leaning only");
    assert_eq!(p.next(&sc(0.3, 0.6)), Some("en"), "twice in a row: changed");
    assert_eq!(p.next(&sc(0.9, 0.05)), Some("fr"), "an overwhelming lead changes at once");
    assert_eq!(p.next(&sc(0.0, 0.0)), Some("fr"), "no scores: kept");
}

#[test]
fn the_language_setting_is_read() {
    assert!(!LanguagePick::new("fr").detects());
    assert_eq!(LanguagePick::new("fr").current.as_deref(), Some("fr"));
    assert_eq!(LanguagePick::new("auto:fr, en ,de").allowed, ["fr", "en", "de"]);
    assert_eq!(LanguagePick::new("auto:").allowed, ["fr", "en"]);
}

#[test]
fn video_subtitles_and_doubtful_short_words_are_silence_but_real_speech_is_kept() {
    assert!(is_noise("Sous-titres réalisés par la communauté d'Amara.org"));
    assert!(is_noise("Merci d'avoir regardé cette vidéo !"));
    assert!(is_noise("N'oubliez pas de vous abonner"));
    assert!(!is_noise("Merci pour le point sur le budget."));
    assert!(is_silence("Merci.", 0.5), "a lone thanks the model doubts");
    assert!(!is_silence("Merci.", 0.1), "a lone thanks really said");
    assert!(!is_silence("On valide le budget.", 0.5));
    assert!(is_silence("On valide le budget.", 0.9));
}

#[test]
fn the_context_carries_the_end_of_the_last_piece_after_the_words() {
    assert_eq!(context_prompt("", ""), "");
    assert_eq!(context_prompt("Contoso", ""), "Contoso");
    assert_eq!(context_prompt("", "on parle du budget"), "on parle du budget");
    assert_eq!(context_prompt("Contoso", "on parle du budget"), "Contoso. on parle du budget");
    let long = "mot ".repeat(100);
    let c = context_prompt("", &long);
    assert!(c.chars().count() <= MAX_CONTEXT_CHARS && c.starts_with("mot"), "{c}");
}

#[test]
fn names_are_taken_from_the_page_but_not_sentence_starts_or_common_words() {
    let page = "Réunion avec Amélie Dupont et Thomas.\nParticipants: Julie, Sabrina\nOn parle de Contoso et du ORION.";
    let n = names_in(page, 10);
    assert_eq!(n, ["Amélie", "Dupont", "Thomas", "Julie", "Sabrina", "Contoso", "ORION"], "{n:?}");
    assert_eq!(names_in(page, 2).len(), 2);
}

#[test]
fn misspelt_names_of_the_vocabulary_are_put_right_and_other_words_are_left_alone() {
    let terms: Vec<String> =
        ["Contoso", "Minergie", "Orion", "Alpha Ventilation", "ABC"].iter().map(|s| s.to_string()).collect();
    let (t, n) = correct_vocabulary("On a vu Contosso et orion, puis alpha ventilations.", &terms);
    assert_eq!(t, "On a vu Contoso et Orion, puis Alpha Ventilation.");
    assert_eq!(n, 3);
    let (t, n) = correct_vocabulary("Une énergie minérale et des orages.", &terms);
    assert_eq!((t.as_str(), n), ("Une énergie minérale et des orages.", 0), "close but not the same word");
    assert_eq!(correct_vocabulary("Contoso Minergie ABC ekz", &terms).1, 0, "short terms are left alone");
}

#[test]
fn a_time_tag_is_written_and_read_back() {
    assert_eq!(time_tag(0.0), "[00:00]");
    assert_eq!(time_tag(751.4), "[12:31]");
    assert_eq!(time_tag(4351.0), "[1:12:31]");
    assert_eq!(split_time("[12:31] Me : hi"), (Some("[12:31]"), "Me : hi"));
    assert_eq!(split_time("[1:12:31] hi"), (Some("[1:12:31]"), "hi"));
    assert_eq!(split_time("Me : hi"), (None, "Me : hi"));
    assert_eq!(split_time("[note] Me : hi"), (None, "[note] Me : hi"));
    assert_eq!(split_time("[12] x"), (None, "[12] x"));
}

#[test]
fn each_voice_gets_its_own_number_and_neighbours_of_one_voice_are_joined() {
    use crate::diarize::tests::voice;
    let sr = crate::SAMPLE_RATE;
    // man (3 s), the same man (3 s), a woman (3 s), the man again (3 s)
    let mut audio = Vec::new();
    for (f0, tract, seed) in [(115.0, 1.0, 1), (115.0, 1.0, 2), (210.0, 1.17, 3), (115.0, 1.0, 4)] {
        audio.extend(voice(f0, tract, seed, 3.0));
    }
    let segs: Vec<(String, usize, usize)> =
        (0..4).map(|i| (format!("part {i}"), i * 3 * sr, (i + 1) * 3 * sr)).collect();
    let mut d = crate::diarize::Diarizer::default();
    let out = remote_runs(&segs, &audio, &mut d, "Speaker");
    assert_eq!(out, vec!["Speaker 1 : part 0 part 1", "Speaker 2 : part 2", "Speaker 1 : part 3"]);
    // the numbers last for the whole meeting: the woman is still number 2 in the next chunk
    let next = vec![("again".to_string(), 0, 3 * sr)];
    let out = remote_runs(&next, &voice(210.0, 1.17, 5, 3.0), &mut d, "Speaker");
    assert_eq!(out, vec!["Speaker 2 : again"]);
}

/// The whole way, on this Mac: two real voices speak, Whisper transcribes, and each sentence comes
/// back under the right speaker number. Skipped without the "base" speech model or the voices.
#[cfg(target_os = "macos")]
#[test]
fn two_real_voices_in_one_recording_come_back_as_speaker_1_and_2() {
    use std::process::Command;
    let model = crate::models::WhisperModel::by_id("base").unwrap();
    if !model.installed() {
        eprintln!("speech model not installed: test skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nc-e2e-voices-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let say = |n: usize, voice: &str, text: &str| -> Option<Vec<f32>> {
        let (aiff, wav) = (dir.join(format!("{n}.aiff")), dir.join(format!("{n}.wav")));
        let a = Command::new("say").args(["-v", voice, "-o"]).arg(&aiff).arg(text).output().ok()?;
        let b = Command::new("afconvert")
            .args(["-f", "WAVE", "-d", "LEF32@16000", "-c", "1"])
            .arg(&aiff)
            .arg(&wav)
            .output()
            .ok()?;
        if !a.status.success() || !b.status.success() {
            return None;
        }
        let bytes = std::fs::read(&wav).ok()?;
        let at = bytes.windows(4).position(|w| w == b"data")? + 8;
        Some(bytes[at..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
    };
    let lines = [
        ("Thomas", "Bonjour à tous, nous allons commencer la réunion par le point sur le budget."),
        ("Amélie", "Merci Thomas, je pense que le projet avance bien et que nous serons prêts à temps."),
        ("Thomas", "Parfait, alors nous validons le calendrier et nous passons à la suite de l'ordre du jour."),
    ];
    let mut audio: Vec<f32> = Vec::new();
    for (n, (voice, text)) in lines.iter().enumerate() {
        let Some(part) = say(n, voice, text) else {
            eprintln!("voice {voice} not available: test skipped");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        audio.extend(vec![0.0; crate::SAMPLE_RATE / 2]);
        audio.extend(part);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let t = Transcriber::start(&model.path(), "fr");
    t.push_remote(audio, "Speaker");
    t.finish();
    let mut texts: Vec<String> = Vec::new();
    let start = std::time::Instant::now();
    loop {
        match t.events.recv_timeout(std::time::Duration::from_secs(120)) {
            Ok(Event::Text(x)) => texts.push(x),
            Ok(Event::Done) => break,
            Ok(Event::Failed(e)) => panic!("transcription failed: {e}"),
            Ok(
                Event::Ready
                | Event::Chunk(_)
                | Event::Note(_)
                | Event::Speakers(_)
                | Event::Suggest(..)
                | Event::Prints(_),
            ) => {}
            Err(_) => panic!("no answer after {:?}", start.elapsed()),
        }
    }
    let who: Vec<&str> = texts.iter().map(|x| split_time(x).1.split(" : ").next().unwrap()).collect();
    assert!(texts.iter().all(|x| split_time(x).0.is_some()), "every line has its time: {texts:?}");
    assert_eq!(who, vec!["Speaker 1", "Speaker 2", "Speaker 1"], "{texts:?}");
    assert!(texts[0].to_lowercase().contains("budget") && texts[1].to_lowercase().contains("projet"), "{texts:?}");
}

/// Real voice, real model: the person's own words are spelled as typed. Skipped without the "base"
/// speech model or the voice.
#[cfg(target_os = "macos")]
#[test]
fn the_custom_vocabulary_changes_how_rare_names_are_written() {
    use std::process::Command;
    let model = crate::models::WhisperModel::by_id("base").unwrap();
    if !model.installed() {
        eprintln!("speech model not installed: test skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nc-e2e-vocab-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let (aiff, wav) = (dir.join("v.aiff"), dir.join("v.wav"));
    let text = "Le dossier de non-conformité de la villa Orion à Lausanne est certifié Minergie, \
                    et l'entreprise Acme-Clima doit refaire la ventilation.";
    let ok = Command::new("say").args(["-v", "Thomas", "-o"]).arg(&aiff).arg(text).output().map(|o| o.status.success());
    let conv = Command::new("afconvert")
        .args(["-f", "WAVE", "-d", "LEF32@16000", "-c", "1"])
        .arg(&aiff)
        .arg(&wav)
        .output()
        .map(|o| o.status.success());
    let bytes = match (ok, conv, std::fs::read(&wav)) {
        (Ok(true), Ok(true), Ok(b)) => b,
        _ => {
            eprintln!("voice not available: test skipped");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
    };
    let _ = std::fs::remove_dir_all(&dir);
    let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
    let audio: Vec<f32> = bytes[at..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
    let run = |vocabulary: &str| -> String {
        let t = Transcriber::start_with(&model.path(), "fr", vocabulary);
        t.push(audio.clone());
        t.finish();
        let mut out = String::new();
        loop {
            match t.events.recv_timeout(std::time::Duration::from_secs(120)) {
                Ok(Event::Text(x)) => {
                    out.push_str(&x);
                    out.push(' ');
                }
                Ok(Event::Done) => break,
                Ok(Event::Failed(e)) => panic!("transcription failed: {e}"),
                Ok(
                    Event::Ready
                    | Event::Chunk(_)
                    | Event::Note(_)
                    | Event::Speakers(_)
                    | Event::Suggest(..)
                    | Event::Prints(_),
                ) => {}
                Err(_) => panic!("no answer"),
            }
        }
        out
    };
    let without = run("");
    let with = run("Orion, Minergie, Acme-Clima, Lausanne");
    eprintln!("without vocabulary: {without}\nwith vocabulary:    {with}");
    let hits = |s: &str| ["Orion", "Minergie", "Acme-Clima", "Lausanne"].iter().filter(|w| s.contains(*w)).count();
    assert!(hits(&with) >= hits(&without), "the vocabulary made it worse: {without:?} / {with:?}");
    // the small test model still gets some accented names wrong; the vocabulary must at least fix some
    assert!(hits(&with) >= 2 && hits(&with) > hits(&without), "the vocabulary did not help: {without:?} / {with:?}");
}

#[test]
fn the_speaker_label_is_added_only_when_there_is_one() {
    assert_eq!(labeled(Some("Me"), "hello".into()), "Me : hello");
    assert_eq!(labeled(Some(""), "hello".into()), "hello");
    assert_eq!(labeled(None, "hello".into()), "hello");
}

#[test]
fn the_vocabulary_is_cleaned_and_kept_in_order() {
    assert_eq!(
        vocabulary_terms("Orion, Minergie ;  Acme-Clima\n\n orion ,, Dupont  Menuiserie "),
        vec!["Orion", "Minergie", "Acme-Clima", "Dupont Menuiserie"]
    );
    assert_eq!(vocabulary_prompt("Orion, Minergie"), "Orion, Minergie");
    assert_eq!(vocabulary_prompt("  ,  "), "");
    assert_eq!(vocabulary_prompt(""), "");
}

#[test]
fn the_hint_is_cut_at_a_whole_word_under_the_limit() {
    let raw: String = (0..200).map(|i| format!("terme{i}")).collect::<Vec<_>>().join(", ");
    let p = vocabulary_prompt(&raw);
    assert!(p.chars().count() <= MAX_PROMPT_CHARS);
    assert!(p.starts_with("terme0, terme1"));
    assert!(!p.ends_with(','));
    let last = p.rsplit(", ").next().unwrap();
    assert!(raw.split(", ").any(|t| t == last), "{last}");
}

#[test]
fn a_repeated_hint_is_dropped_but_real_speech_is_kept() {
    let terms = vocabulary_terms("Orion, Minergie, Acme-Clima");
    assert!(echoes_vocabulary("Orion, Minergie, Acme-Clima.", &terms));
    assert!(echoes_vocabulary("Minergie Orion", &terms));
    // one word alone can be said for real
    assert!(!echoes_vocabulary("Orion.", &terms));
    assert!(!echoes_vocabulary("Le dossier Orion est prêt.", &terms));
    assert!(!echoes_vocabulary("Bonjour à tous", &[]));
}

#[test]
fn the_engine_is_chosen_from_the_preference_the_language_and_the_vocabulary() {
    use Engine::*;
    // automatic: Parakeet for known French or English when installed, vocabulary or not
    assert_eq!(choose_engine("auto", Some("en"), "", true), Parakeet);
    assert_eq!(choose_engine("auto", Some("fr"), "", true), Parakeet);
    assert_eq!(choose_engine("auto", Some("de"), "", true), Whisper);
    assert_eq!(choose_engine("auto", None, "", true), Whisper, "language not known yet");
    assert_eq!(choose_engine("auto", Some("en"), "Orion, Minergie", true), Parakeet);
    assert_eq!(choose_engine("auto", Some("en"), "", false), Whisper, "not downloaded");
    // forced
    assert_eq!(choose_engine("whisper", Some("en"), "", true), Whisper);
    assert_eq!(choose_engine("parakeet", Some("fr"), "Orion", true), Parakeet);
    assert_eq!(choose_engine("parakeet", Some("en"), "", false), Whisper, "never without its files");
    // an unknown value behaves like automatic
    assert_eq!(choose_engine("", Some("en"), "", true), Parakeet);
}

/// Real voice, real engine: Parakeet transcribes English and keeps the speakers apart like Whisper does.
/// Skipped without the Parakeet files, the "base" Whisper model or the voices.
#[cfg(target_os = "macos")]
#[test]
fn parakeet_transcribes_two_english_voices_and_numbers_the_speakers() {
    use std::process::Command;
    let model = crate::models::WhisperModel::by_id("base").unwrap();
    if !model.installed() || !crate::models::parakeet_installed() {
        eprintln!("speech models not installed: test skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nc-e2e-parakeet-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let say = |n: usize, voice: &str, text: &str| -> Option<Vec<f32>> {
        let (aiff, wav) = (dir.join(format!("{n}.aiff")), dir.join(format!("{n}.wav")));
        let a = Command::new("say").args(["-v", voice, "-o"]).arg(&aiff).arg(text).output().ok()?;
        let b = Command::new("afconvert")
            .args(["-f", "WAVE", "-d", "LEF32@16000", "-c", "1"])
            .arg(&aiff)
            .arg(&wav)
            .output()
            .ok()?;
        if !a.status.success() || !b.status.success() {
            return None;
        }
        let bytes = std::fs::read(&wav).ok()?;
        let at = bytes.windows(4).position(|w| w == b"data")? + 8;
        Some(bytes[at..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
    };
    let lines = [
        ("Daniel", "Good morning everyone, let us start the meeting with the budget review for the quarter."),
        ("Samantha", "Thank you Daniel, I think the project is going well and we will be ready on time."),
        ("Daniel", "Perfect, then we approve the schedule and move on to the next point on the agenda."),
    ];
    let mut audio: Vec<f32> = Vec::new();
    for (n, (voice, text)) in lines.iter().enumerate() {
        let Some(part) = say(n, voice, text) else {
            eprintln!("voice {voice} not available: test skipped");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        audio.extend(vec![0.0; crate::SAMPLE_RATE / 2]);
        audio.extend(part);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let t = Transcriber::start_engine(&model.path(), "en", "", "parakeet");
    t.push_remote(audio, "Speaker");
    t.finish();
    let mut texts: Vec<String> = Vec::new();
    loop {
        match t.events.recv_timeout(std::time::Duration::from_secs(180)) {
            Ok(Event::Text(x)) => texts.push(x),
            Ok(Event::Done) => break,
            Ok(Event::Failed(e)) => panic!("transcription failed: {e}"),
            Ok(
                Event::Ready
                | Event::Chunk(_)
                | Event::Note(_)
                | Event::Speakers(_)
                | Event::Suggest(..)
                | Event::Prints(_),
            ) => {}
            Err(_) => panic!("no answer"),
        }
    }
    let who: Vec<&str> = texts.iter().map(|x| split_time(x).1.split(" : ").next().unwrap()).collect();
    assert!(texts.iter().all(|x| split_time(x).0.is_some()), "every line has its time: {texts:?}");
    assert_eq!(who, vec!["Speaker 1", "Speaker 2", "Speaker 1"], "{texts:?}");
    assert!(texts[0].to_lowercase().contains("budget") && texts[1].to_lowercase().contains("project"), "{texts:?}");
}

#[test]
fn invented_text_is_dropped() {
    assert!(is_noise("[BLANK_AUDIO]"));
    assert!(is_noise("  "));
    assert!(is_noise("Thanks for watching!"));
    assert!(!is_noise("We agreed to ship on Friday."));
}

#[test]
fn repeated_text_is_dropped() {
    assert!(is_noise("merci merci merci merci merci merci merci merci merci"));
    assert!(is_noise("on va voir on va voir on va voir on va voir on va voir"));
    assert!(!is_noise(
        "On a décidé de lancer la version en janvier, puis de préparer la démonstration pour le client."
    ));
}
#[test]
fn known_wrong_spellings_are_put_right_and_ordinary_words_are_left_alone() {
    let vocab = "Acme = CIPA / SIPA\nCRM = B2J\nJira = girafe\nPortugal = cas action\nVega\nOrion = Orian / Oryon";
    assert_eq!(vocabulary_terms(vocab), vec!["Acme", "CRM", "Jira", "Portugal", "Vega", "Orion"]);
    let a = vocabulary_aliases(vocab);
    let (t, n) = correct_aliases("Chez CIPA, le projet B2J passe par girafe et le cas action.", &a);
    assert_eq!(t, "Chez Acme, le projet CRM passe par Jira et le Portugal.");
    assert_eq!(n, 4);
    // no spelling is replaced unless the person wrote it
    let (t, _) = correct_aliases("la CIPA", &vocabulary_aliases("Jira"));
    assert_eq!(t, "la CIPA");
    // the person's own variants
    let (t, _) = correct_aliases("à Orian on parle de oryon", &a);
    assert_eq!(t, "à Orion on parle de Orion");
}

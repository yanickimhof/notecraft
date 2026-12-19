use super::*;

#[test]
fn pieces_are_cut_in_pauses_and_the_rest_waits() {
    let sr = notecraft_meeting::SAMPLE_RATE;
    // 8 s of speech, a 1 s pause, then 3 s more speech
    let mut pending: Vec<f32> = Vec::new();
    pending.extend(std::iter::repeat_n(0.2, 8 * sr));
    pending.extend(std::iter::repeat_n(0.0, sr));
    pending.extend(std::iter::repeat_n(0.2, 3 * sr));
    let total = pending.len();
    let chunks = due_chunks(&mut pending);
    assert_eq!(chunks.len(), 1, "one cut, inside the pause");
    let cut = chunks[0].len();
    assert!(cut > 8 * sr && cut < 9 * sr + sr / 2, "cut in the pause, not in a word: {cut}");
    assert_eq!(cut + pending.len(), total, "nothing lost");
    // too short to cut yet
    assert!(due_chunks(&mut pending).is_empty());
}

#[test]
fn nonstop_speech_is_cut_at_the_longest_length() {
    let sr = notecraft_meeting::SAMPLE_RATE;
    let mut pending = vec![0.2f32; 60 * sr];
    let chunks = due_chunks(&mut pending);
    assert!(chunks.len() >= 2 && chunks.iter().all(|c| c.len() <= chunker::MAX_SECS * sr + sr));
    assert_eq!(chunks.iter().map(Vec::len).sum::<usize>() + pending.len(), 60 * sr);
}

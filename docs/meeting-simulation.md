# Testing meetings without a meeting

Meetings are confidential and slow to repeat, so the meeting engine is tested with **simulated meetings**: macOS voices read an invented script, the audio is degraded on purpose, and the real engine transcribes it and writes the notes. The result is compared with what the script really says. Everything runs on the Mac, nothing is sent anywhere, and no real meeting content is used.

## What is simulated

| Setup | `--mode` | What it reproduces |
|---|---|---|
| Call with a headset | `call` | The person recording is on the microphone, the others on the system track |
| Call without a headset | `laptop` | Same, and the speaker leaks into the microphone (late, quieter, with an echo) |
| One microphone in a room | `room` | Everybody on the microphone, at different distances |
| Room plus a call on a TV | `hybrid` | Three people in the room, three on the TV speaker, heard by both tracks |

| Audio quality | `--quality` | What it does |
|---|---|---|
| Clean | `clean` | The voices as they come out of the Mac |
| Phone | `phone` | Band limited to 300 Hz to 3.4 kHz |
| Noisy | `noisy` | Low-frequency and hiss noise at 12 dB |
| Far | `far` | Echoes of a room, 55 % quieter, noise at 15 dB |

`--overlap` makes people talk over each other, `--limit N` gives the number of people expected.

## How to run

```sh
cargo build --release -p notecraft-meeting --example simulate
cargo build --release -p notecraft-ai --example notes_pipeline
scripts/sim/run.sh noisy hybrid 6          # short meeting: transcription, notes, 10 checks
scripts/sim/run-long.sh clean call 6       # a longer meeting of about forty turns, 16 checks
cargo run --release -p notecraft-meeting --example voices   # how far apart the macOS voices sound
```

Needs the speech models installed from NoteCraft and Ollama with the notes model. The files are written to `target/sim` and `/tmp/sim-out`. `scripts/sim/check_notes.py` and `check_long.py` hold the checks: one real decision only, a figure corrected during the meeting counts in its last form, a task nobody took on has no owner, no invented person, the next meeting is there.

## What the simulation measures

- Voices found against the people in the script
- Share of lines given to the right voice
- Word error rate against the script
- The notes against the checks

## Limits of the method

- The macOS voices are synthetic and some sound alike (two pairs have a similarity above 0.75 for the speaker model, which is above the 0.50 at which the app joins two voices). Pick voices with `examples/voices.rs` before a test, and compare situations with each other rather than reading the absolute numbers.
- Some novelty voices are not understood by the speech model at all, whatever the audio quality.
- The noise and the room are modelled, not recorded. A real room will differ.

## Findings of 17 December 2026

Short meeting, six people, number of people given:

| Setup | Quality | Voices found (of 6) | Word errors | Notes checks |
|---|---|---|---|---|
| Headset | clean | 6 | 12 % | 10/10 |
| Headset | noisy | 3 | 36 % | 7/10 |
| Headset | far | 4 | 32 % | 8/10 |
| Laptop | clean | 6 | 19 % | 10/10 |
| Laptop | noisy | 4 | 45 % | 8/10 |
| Laptop | far | 4 | 46 % | 9/10 |
| Room and TV | clean | 6 | 18 % | 9/10 |
| Room and TV | noisy | 4 | 43 % | 7/10 |
| Room and TV | far | 4 | 38 % | 9/10 |
| One microphone | clean | 5 | 17 % | 10/10 |
| One microphone | noisy | 2 | 40 % | 7/10 |
| One microphone | far | 2 | 48 % | 7/10 |

Long meeting (six people, four subjects, a figure corrected during the meeting, a suggestion that was not decided, off-topic talk):

| Setup | Quality | Voices | Word errors | Notes checks |
|---|---|---|---|---|
| Headset | clean | 5 | 14 % | 13/16 |
| Room and TV | clean | 6 | 25 % | 14/16 |
| One microphone | noisy | 3 | 50 % | 10/16 |

### What the simulations showed

1. **The notes hold as long as the transcript does.** With a clean transcript the notes get the one real decision, keep suggestions, budgets not validated and open questions out of the decisions, and leave a task nobody took on without an owner. They never invent: when the audio is lost, the notes say "not specified" instead of guessing.
2. **The audio is what costs quality.** Noise, distance and an echo of the speaker in the microphone double the word errors and halve the voices found. Around 35 % word errors and above, the key sentences (who does what, when the next meeting is) are lost, and no summary can bring them back.
3. **Two voices that sound alike are one voice for the engine.** That is the right behaviour. The number of people expected only joins voices that were found in too great a number, it cannot split one.
4. **Cleaning the audio did not help.** A high-pass filter with a level boost, and RNNoise (a small neural noise remover), were tried before the transcription on four hard situations. Word errors stayed between 37 % and 56 % in every case, against 32 % to 45 % without any cleaning, so they were no better and often a little worse. Neither was added to the app. The code stays in `examples/support/clean.rs` for later tests.
5. **The local model varies from one run to the next.** The same transcript, written five times, gave between 7/10 and 9/10 checks with the default temperature (0.3), the model forgetting a budget or a task one time out of three. At 0.1 the same noisy transcript gave 9/10 five times out of five, and the clean ones 10/10. The notes now use 0.1: they extract what was said, and two runs on the same meeting must give the same notes.
6. **The level meter was misleading.** It was linear, so a voice two metres away filled a few pixels. It is now in decibels, with a test.

### What was corrected

- Lower temperature for the notes (0.1): the same meeting gives the same notes
- A figure corrected during the meeting counts in its last form
- A task somebody said has to be done but nobody took on stays in the list, without an owner
- A person who only raised a problem is not the owner of the task
- "Speaker 1" is not written in the notes: "a participant"
- The level meter shows far voices

## How other apps work

- Granola keeps two tracks (the microphone and the system audio), labels them "Me" and "Them" and writes notes from the transcript and the notes the person typed. Its help asks for the microphone input volume to be set high.
- WhisperX cuts the audio at pauses with a voice detector, does not feed the previous text back to the model and uses a beam search. NoteCraft does the same (beam of 3, no context, Silero).
- Research on meeting summaries finds omissions and invented decisions to be the usual errors, and pulls out the facts before writing. NoteCraft keeps the transcript as it is and only checks the owners and the times of what the model writes.

## Next

- Test the speech models against each other on the hard situations (the large model against the turbo one).
- A microphone placed in the middle of the table, or the "Wide Spectrum" microphone mode of macOS, probably helps a room more than any software. A recording of a real room, made with consent and kept off the repository, would settle it.

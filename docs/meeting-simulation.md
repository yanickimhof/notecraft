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

## How other apps work

- Granola keeps two tracks (the microphone and the system audio), labels them "Me" and "Them" and writes notes from the transcript and the notes the person typed. Its help asks for the microphone input volume to be set high.
- WhisperX cuts the audio at pauses with a voice detector, does not feed the previous text back to the model and uses a beam search. NoteCraft does the same (beam of 3, no context, Silero).
- Research on meeting summaries finds omissions and invented decisions to be the usual errors, and pulls out the facts before writing. NoteCraft keeps the transcript as it is and only checks the owners and the times of what the model writes.


# Changelog

New features by version. Bug fixes are not itemised.

## Unreleased

- Meetings: a Diagnostic window shows what really happened in a meeting (settings, engine and language of each piece, text thrown away, sound levels, who wrote the notes)
- Meetings: the audio is kept on this Mac for 30 days to check a meeting (can be switched off)
- Meetings: transcribe a meeting again from its kept audio with another engine, language or model, compare it with the first transcript and replace it if better
- Meetings: when the microphone and system audio are recorded together, the microphone is told apart by voice too: your words are yours (your voice is learnt from your calls, on this Mac), people next to you get their own names, and the call heard again through the speakers is left out
- Meetings: a call heard through the room is noticed at any time during the meeting, not only at the start
- Meetings: in automatic mode the language is checked on every piece, only between French and English, and changes only when the new one clearly wins (no more English or Korean lines in a French meeting)
- Meetings: fewer invented lines on silence (video subtitle phrases, doubtful short words), the end of the previous sentence and the names written on the page above the meeting are given to the speech engine
- Meetings: names of your vocabulary are put right after transcription, for both engines, so Parakeet (once downloaded) is used for French and English too
- Meetings: the notes go through the same steps and checks with a cloud AI as with a local one; times that do not exist in the transcript and doubtful lines are marked "(uncertain)"
- Meetings: the card shows who wrote the notes (on this Mac or cloud) and can rewrite them with the other one
- Meetings: names heard in the meeting ("I'm Thomas") are suggested for numbered speakers, one click to accept
- Meetings: notes by the AI can be switched off (transcript only, no AI at all)
- Meetings: train your voice by reading a few sentences aloud (Settings, Meetings, Your voice), like "Hey Siri"
- Meetings: optional voice detection (Silero VAD, under 1 MB): Whisper skips silence and noise
- Meetings: the microphone and the system audio are recorded by default; macOS asks once, and when the system audio cannot be opened the meeting records the microphone only

## 0.7.1 (2026-12-08)

- Bug fixes

## 0.7.0 (2026-12-04)

- Meeting notes for long recordings and meetings in a room, with speakers and times
- Links and formatting in tables and databases
- Better PDF and Word exports, databases included
- Export a page with its sub-pages
- Full precision speech models for the most faithful transcripts
- Search by meaning in the quick finder, with a local embedding model (optional)
- Neural speaker recognition for meetings (optional)
- Simpler settings: one switch per model (on downloads and uses it, off deletes it), a hint for each model and which one suits this Mac, and a visible message when the network lockdown blocks a download

## 0.6.0 (2026-11-29)

- Quick note from the menu bar
- AI proofreading, with Claude, ChatGPT, Grok or a local model
- Meeting notes with templates, speakers you can name and merge
- Publish a page on the web at a private link
- Send a page by email
- Page templates, richer tables and databases
- Paste from Word, Outlook or the web with formatting
- Network lockdown switch and activity log

## Earlier versions

- Pages and blocks, databases, import and export, private pages, backups, history, AI and MCP connection

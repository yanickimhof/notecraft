# Changelog

New features by version. Bug fixes are not itemised.

## [0.9.1] - 2026-12-16

- Meeting notes: better notes for long meetings with local models.
- Meetings have almost no settings left: whether voices are recognised, and the model that writes the notes when
  more than one is installed. Language, what is recorded and whether people are in a room are worked out by
  themselves, the notes are written when the recording stops, and the models are fetched with one button.
- Structured notes are gone, with their options.

## 0.9.0 (2026-12-15)

Brings together 0.8.1 to 0.9.0.

- Notes are plain folders and files that mirror the page tree, with links that work in any Markdown editor; existing notes are converted at the first opening, after a verified copy
- Tags on pages, with a tag list, a page per tag, renaming and merging
- Text highlighting in several colours, kept in the exports
- Meetings: a simpler card with one Record button; say whether it is a call, a room or a hybrid; one bubble per person, names applied to the whole transcript; participants read from a screenshot; an optional voice book kept on this Mac
- Meeting notes: an optional structured mode (on by default) reads the whole meeting a second time and writes TL;DR, decisions, actions, summary, open points and flow of the meeting, in the language of the meeting
- Meeting notes: actions and questions settled during the meeting are dropped, each action goes to the person who committed to it, and every time is checked against the transcript
- Meeting notes: a glossary (with "misheard = right" fixes), a "who is who" list, times shown only on request, no names of people outside the owner of an action, and a note listing the terms that may be misheard
- Meeting notes: a name called just before a numbered voice answers is proposed as "Speaker 1 ≈ Name (to confirm)"
- Local models: a note to help choose, and larger models
- Backups hold every file, whatever its size
- Encrypted pages now protect their images and files too, can include their sub-pages at once, and lock by themselves after 10 minutes without activity
- A clear warning when an assistant runs another version of the MCP server, with a button to update the connection, and when the notes were written by a newer version
- Bug fixes: meeting transcription and notes, pictures and links, sub-pages, security hardening

## 0.8.0 (2026-12-08)

- Meetings: Diagnostic per meeting, audio kept 30 days, transcribe again and compare
- Meetings: microphone and call recorded together; your voice is told apart from the room (train it by reading a few sentences), the call echo is removed
- Meetings: French or English checked on every piece, fewer invented lines on silence, optional voice detection
- Meetings: Parakeet for French and English, names from your vocabulary and from the page spelled right
- Meeting notes: the same checks for local and cloud AI, doubtful lines marked "(uncertain)", rewrite with the other AI, speaker names suggested, AI can be switched off
- Local AI: any Ollama model by its name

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

# Changelog

New features by version. Bug fixes are not itemised.

## 0.9.0 (2026-12-13)

- Notes are plain folders and files: the folders mirror the page tree, files are named after page titles, and attachment links work in any Markdown editor. Existing notes are converted at the first opening, after a verified copy of every file; nothing is changed if anything does not match
- Tags on pages: chips under the title, a list in the sidebar and a page per tag; a tag can be renamed or merged everywhere at once
- Highlight text in several colours, kept in PDF, Word and web exports
- Backups hold every attachment, whatever its size
- The version history of a page follows it through renames and moves
- A sub-page already linked on the page is no longer listed a second time below it

## 0.8.5 (2026-12-11)

- Meetings: long lists of participants wrap cleanly on the card, and names are read from a screenshot much more reliably (lists of names, status icons next to a name, interface words, initials and cut-off names); the participants card has a visible drop area, a new screenshot replaces the list, and a click on a name renames or removes it; names can also be typed; the bubble of the person recording lights up as soon as they speak; each voice of the voice book can be forgotten alone; a voice that is speaking and not named yet gets a one-click "who is it?" prompt with the people expected

## 0.8.4 (2026-12-11)

- Meetings: a simpler meeting card, with one Record button, a choice between Automatic, Call, Room and Hybrid, the participants as small chips, a single status line and the few settings that matter folded under Settings
- Meetings: the voice book is on by default; it stays on this Mac only and can be erased at any time
- Meetings: a thinner, clearer progress bar when a model downloads

## 0.8.3 (2026-12-11)

- Meetings: say how the meeting is held (video call with a headset, a room, or a hybrid of both), also while recording
- Meetings: one bubble per person, lit while they speak; click a voice to name it and the name is applied to the whole transcript and the notes, with names offered from what people say and from the participants listed
- Meetings: an optional voice book, kept on this Mac only, recognises people you named in earlier meetings (off by default, each voice can be erased)
- Meetings: read the participants from a screenshot of the call window or the invitation, picked or dropped on the meeting card (text recognised on this Mac, nothing sent), added to the page and to the people expected
- Meetings: a badge says whether the notes are written on this Mac or by a cloud engine; audio, voices and names always stay on this Mac
- Local models: a short note beside each model to help choose, and two larger models under a 18 GB download

## 0.8.1 (2026-12-10)

- Meetings: your voice is no longer dropped in a hybrid call, silence and repeated or invented lines (subtitle credits, "...") are rejected, lines are in the order of the recording and heard once
- Meetings: fewer speakers (voices put together over the whole meeting, capped by the participants listed on the page), each one matched to a participant in a "Voix" line you can correct
- Meeting notes: one language and one format for every stretch, coverage check, stricter decisions and actions, optional notes of each stretch under a toggle
- Meetings: the vocabulary of your field is pre-filled and known wrong spellings are corrected ("Term = variant / variant" in the vocabulary); what comes after the goodbyes is marked "(hors réunion)" and kept out of the notes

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

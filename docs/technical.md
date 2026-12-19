# NøteCraft technical guide

For developers and anyone who wants to know how it works. The everyday description is in the [README](../README.md).

## Build and run

Requirements: Rust (stable) and the Xcode command line tools on macOS.

```sh
cargo build --release            # core, CLI, app, MCP server, AI client
cargo test --workspace           # unit and integration tests
./target/release/notecraft-app                 # last workspace, or a welcome screen
./target/release/notecraft-app ~/Notes         # open (or create) a workspace folder
scripts/bundle-macos.sh                          # NoteCraft.app in target/NoteCraft.noindex
scripts/install-macos.sh [--dmg]                 # install in /Applications, optionally build the DMG
scripts/screenshots.sh                           # regenerate docs/screenshots (needs a demo workspace)
```

App options: `--workspace <folder>`, `--dark`, `--open <title>`, `--view table|board|list|gallery|calendar`, `--panel ai|settings|tabs|remind|demo:<page>|present:<slide>`, `--screenshot <file.png>` (saves the window as PNG), `--export-icns <file>`.

Checks run by CI (`.github/workflows/ci.yml`): `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, the bundle script, `cargo audit` and `cargo deny`; `windows.yml` builds and tests on Windows. CI also runs every Monday, so a new advisory shows up without a push. Dependabot (`.github/dependabot.yml`) opens a weekly pull request for the Actions and the Cargo dependencies. Actions are pinned by commit SHA: when updating one, resolve the new SHA with `gh api repos/<owner>/<action>/commits/<tag> --jq .sha` and keep the version in the comment. `scripts/check.sh` runs the same format, lint and test checks locally; `git config core.hooksPath .githooks` runs it before every push.

## Code rules enforced by the build

`#![forbid(unsafe_code)]` is set in every crate without `unsafe` (core, ai, net, mcp, cli); the `app` and `meeting` crates keep it, each block with a `SAFETY` comment. `clippy::unwrap_used` is a warning, so an `unwrap` outside tests, build scripts and the demo builders (`sample.rs`, `tour.rs`) fails CI; use `?`, `let ... else` or `expect` with the invariant. `rust-version` in `Cargo.toml` is the toolchain the code is built and tested with.

## Releases

1. Update `CHANGELOG.md` and the version in `Cargo.toml`.
2. `scripts/install-macos.sh --dmg` writes `target/release/NoteCraft.dmg` (not notarised; signed ad hoc).
3. Tag `vX.Y.Z`, push the tag, and attach the DMG and its `.sha256` file to a GitHub release (`gh release create`). To republish a release for the same version, move its tag (`git tag -f`, then `git push -f origin vX.Y.Z`) and replace the files with `gh release upload --clobber`. The `main` branch is never force-pushed.

Installing an update is manual (DMG or `scripts/install-macos.sh`). Notes are plain folders, so an update never touches them. `scripts/bundle-macos.sh` signs the app with a self-signed `NoteCraft Local` code-signing certificate when one is in the login keychain, and falls back to ad hoc otherwise. A stable identity keeps the Keychain and microphone permissions across rebuilds; an ad hoc build changes identity on every install, so macOS asks again.

## Vendored winit

`vendor/winit` is winit 0.30.13 with one change on macOS (see `vendor/winit/NOTECRAFT-PATCH.md`): the emoji and symbol picker (Control Command Space) and dictation send text outside any key press, which upstream drops; the patch passes it on as an IME commit so egui inserts it. It also adds a hidden Edit menu with the single item Emoji & Symbols (Control Command Space), which the keyboard's emoji key needs. The root `Cargo.toml` points to it with `[patch.crates-io]`. Remove both once a winit release fixes it.

## Crates

| Crate | Role |
|---|---|
| `notecraft-core` | Storage and logic, no UI: blocks and Markdown, inline formatting, pages, databases and queries, workspace, search index, import and export (HTML, Word, PDF), encryption, backups, sync helpers, file watching, conflicts |
| `notecraft-app` | The desktop app (eframe and egui) |
| `notecraft-cli` | The `notecraft` command: `reindex`, `search`, `import`, `export`, `bench`, `snapshots`, `restore` |
| `notecraft-mcp` | MCP server over stdio |
| `notecraft-net` | Network gatekeeper and only HTTP client (`Client`, `Purpose`, `check`, lockdown, activity log); owns the `ureq` dependency |
| `notecraft-ai` | Ollama, Claude, OpenAI and Grok clients, model lists, prompts, Keychain access |
| `notecraft-meeting` | Meeting notes: audio capture, chunking, Whisper transcription, model downloads, microphone permission |

`app`, `cli` and `mcp` depend on `core`; `app` also uses `ai` and `meeting`. The largest modules are folders (`app/`, `editor/`, `dbview/`, `workspace/`) with helpers and tests in their own files. The core never depends on them. More in [architecture.md](architecture.md).

## Data layout

```text
<workspace>/                    only notes live here
  pages/<title>.md              one Markdown file per page
  pages/<title>/<title>.md      the pages inside it, in a folder of the same name
  databases/<slug>-<id>/        one folder per database
    schema.json                 properties and views
    rows/<slug>-<id>.md         one Markdown file per row
    templates/<id>.md           row templates
  assets/                       images, PDFs, any attachment (relative paths)

~/Library/Application Support/NoteCraft/
  indexes/<hash of the workspace path>/index.db     SQLite + FTS5 search index (a rebuildable cache)
  indexes/<hash>/snapshots/                         automatic backups and restore points
  audit/<hash>.jsonl                                journal of assistant (MCP) calls
  logs/                                             local log file
  whisper/                                          speech models downloaded on request
  parakeet/                                         Parakeet engine files (ONNX), downloaded on request
```

Page front matter: `format, id, title, icon, cover, created, updated, parent, order, favorite, trashed, locked, encrypted`. Database rows add `properties:` keyed by property name. A block colour is a trailing `<!--c:NAME-->`: a text colour (`red`), a background (`bg-blue`) or both (`red bg-blue`). Bodies are readable Markdown: headings, lists, `- [ ]` to-dos, `<details>` toggles, `>` quotes, `> [!NOTE]` callouts, fenced code, `---`, images, files, `[[Page title]]` mentions, and inline `**bold**`, `*italic*`, `<u>underline</u>`, `~~strike~~` and `` `code` ``.

The index is never the source of truth: delete it at any time and it is rebuilt when the workspace opens (or with Settings, General, Rebuild). Set `NOTECRAFT_INDEX_DIR` to move it.

A file written by a newer version than the app knows makes the workspace read-only until the app is updated.

## Sync: no sync engine

NøteCraft never syncs by itself. Keep the workspace in a synced folder (iCloud Drive, kDrive, Dropbox, OneDrive) or a local one.

- **Live changes**: a file watcher notices files changed by another Mac, the MCP server, git or a text editor, and the open window updates.
- **Merging**: if the page you are editing changed elsewhere, both edits are merged block by block. If both sides changed the same block, your version is saved as `… (conflicted copy <date>).md` and a notice appears.
- **Conflict copies** made by sync tools are recognised and never indexed as a second page. The page offers to keep one version, the other, or both.
- **Safe writes**: every write goes to a temporary file in the same folder, is flushed, then renamed. If the file changed underneath, the write becomes a conflict instead of an overwrite.
- Settings shows which sync service the folder seems to be in, and warns when a synced folder is also a git repository.

## Private pages

A page with `encrypted: true` stores its body as an armored ChaCha20-Poly1305 block, with the key derived from one workspace passphrase by Argon2id. Titles stay readable, bodies are never indexed, images and attached files are sealed with the same key into `assets/enc-*.ncenc`, earlier plain copies are erased from the backups when a page is encrypted, and there is no recovery if the passphrase is lost. Details in [architecture.md](architecture.md#encrypted-pages).

## Assistants (MCP)

`notecraft-mcp --workspace <folder> [--read-only] [--allow-delete] [--scope <page>]` speaks the Model Context Protocol over stdio and edits the same files as the app, so changes appear live.

- Block edits (update, move, delete) accept an `expect` argument: the current text of the block as last read. If the block changed since, the call is refused and the assistant must read again.
- Permissions are chosen at start: read only, read and write (default), deletion tools only with `--allow-delete`, and `--scope` to limit an assistant to one page tree.
- Locked pages stay read-only for assistants, and every call is written to an audit journal outside the notes folder.
- Settings, MCP server shows the choices and can add the server to Claude Desktop (it edits `claude_desktop_config.json`, keeping a backup) or to Claude Code (`claude mcp add --scope user`).

Tools cover pages (list, get, search, create, update, append, rename, move, duplicate, trash, restore, lock), databases (create, properties, rows, queries, templates) and files (attachments, Import from Evernote, Obsidian, Bear, Joplin, Word, HTML and CSV; Markdown export). The full reference is in [mcp.md](mcp.md).

## AI help

Engines, chosen in Settings (icons: this Mac, Claude, OpenAI, Grok), each with a model menu fed by the provider's own model list, grouped by family and showing only the newest versions (the model in use is always kept):

- **Ollama** (default) at `http://localhost:11434`, using models already installed. NøteCraft never downloads one. Everything stays on the Mac.
- **Claude API** with your own key, stored in the macOS Keychain (service NøteCraft) or taken from `ANTHROPIC_API_KEY`. The panel and the top bar show that text leaves the Mac.
- **OpenAI API** (ChatGPT models) with your own key, stored the same way (account `openai-api-key`) or taken from `OPENAI_API_KEY`; chat completions, model list read from the account.

- **Grok (xAI)** with your own key, stored the same way (account `grok-api-key`) or taken from `XAI_API_KEY`; xAI's OpenAI compatible API at `https://api.x.ai`, default model `grok-4`.

Review actions (Summarize, Improve, Proofread, Translate) are applied to the page as soon as the answer arrives, as one undoable edit (⌘Z); Ask stays in the panel as a draft, and so does any answer whose figures or dates differ from the original. Before sending, `ai_review::prepare` replaces tables, databases, images, code and transcripts with `@@KEEPn@@` markers and `restore` puts them back, so they never reach the engine and cannot be altered.

Local requests (Ollama) are streamed (`stream: true`, one JSON line per chunk). The panel shows seconds, part and characters received, and the timeout applies to silence between chunks rather than to the whole answer. They bypass any system or corporate proxy (`local_agent`), which would otherwise intercept `localhost`. Models that echo the request (`Page title:`, `<page>` tags) are cleaned by `clean_answer`. Cloud engines still answer in one piece.

## Network guard

`notecraft_net::Client::new(purpose, configure)` is the only way to send a request. `get`, `post`, `put` and `delete` call `check(purpose, url)` first and return a `Blocked` error instead of a request when the host is not allowed for that purpose (local AI: loopback only; model download: Hugging Face; publishing: Cloudflare; update check: GitHub) or when lockdown is on. A client never follows a redirect inside `ureq` (`max_redirects(0)` is forced after `configure`): a plain `get` returns the 3xx answer, and `Client::get_following` follows up to five hops, running `check` on every one (headers go only to the first host). Link previews follow by hand with the same check. `crates/notecraft-net/tests/redirects.rs` covers a hop to a refused host, a chain, a loop and a non-web address. `notecraft-ai` and `notecraft-meeting` use `notecraft_net::ureq` for answer and error types only. `crates/notecraft-net/tests/guard_is_the_only_way.rs` fails if another crate builds an agent, opens a socket or lists an HTTP library in its `Cargo.toml`.

## Update check

`notecraft-ai::update::latest_release` reads `releases/latest` of the project on `api.github.com` (purpose `UpdateCheck`, refused by the network guard for any other host and in lockdown). It runs once per launch on a thread, after the first launch assistant, when `check_updates` is on (default); the answer is accepted only if its page address is on the project's GitHub page. `is_newer` compares version numbers. A newer version shows as a faint line above the trash in the sidebar and in Settings, About. Failures are silent.

## Meeting notes

- Crate `notecraft-meeting`: `audio` (cpal capture on the UI thread, linear resampler to 16 kHz mono; sources: microphone, system audio through a Core Audio tap on the default output device, or both mixed), `chunker` (cuts at pauses, 6 to 25 s), `transcribe` (whisper-rs with Metal and, for English, NVIDIA Parakeet through ONNX Runtime with `parakeet-rs`; worker thread, `choose_engine`, vocabulary hint, noise filter; `parakeet-rs` 0.3 needs `ort` 2.0.0-rc.13, kept by Cargo.lock), `models` (ggml files and Parakeet ONNX files downloaded from Hugging Face into the app support folder), `permission` (AVCaptureDevice authorization on macOS).
- The block is stored as `<!--meeting:Title-->`. The transcript is a `<details><summary>Transcript` toggle with one indented paragraph per chunk; the notes are ordinary blocks between the two.
- `notecraft-ai::build_notes_prompt` turns the transcript and a template into the prompt; only text leaves the machine, and only with a cloud engine (Claude, OpenAI or Grok).
- Two families of templates, both ordinary pages under the top level **Templates** page (`app/templates.rs`): page templates (the sub-pages pasted by `/template`, offered by the finder) and **transcription templates** (the sub-pages of the group page "Transcription templates", whose text is the instruction handed to `build_notes_prompt`; the selection is stored as `page:<id>`). The group is found by its title, or, for a workspace made before 0.6.0, by the built-in templates it holds, and renamed when the workspace opens. The first run writes one example of each kind, only into a section it creates; the choice shown in the block is always one of the existing pages, and the built-in general summary stands in only when none is left.
- System audio uses cpal's loopback (macOS 14.6+), pinned to a main-branch revision in `crates/notecraft-meeting/Cargo.toml` because released versions deliver silence; `NSAudioCaptureUsageDescription` in the bundle script is what lets macOS ask for permission. Mixing takes the part both tracks have reached, and pads one track only if the other stalls for more than a second.
- **Trace and kept audio** (`notecraft-meeting::trace`, `wav`): a meeting block carries a stable id, stored as `<!--meeting:Title--><!--mid:ID-->` (blocks without it are older meetings; they get one on their next recording). Everything about it is kept in `~/Library/Application Support/NoteCraft/meetings/<id>/`, outside the notes folder: `trace.json` (one entry per recording: settings, every chunk with its track, engine, language, characters kept and text thrown away, changes such as the switch to room voices, ten-second average levels per track; one entry per set of notes: local or cloud, engine, duration, parts, flagged items, error) and, when **Keep the audio** is on (default), `<n>-mic.wav` and `<n>-system.wav` (16 kHz mono 16-bit, header rewritten after each write so a crash leaves a readable file). The worker sends `Event::Chunk` for every chunk pushed, in order; the app matches the track with a FIFO of the tracks it pushed. Audio older than 30 days is deleted at the start of the next recording; traces stay. The Diagnostic link of the card shows `trace::report`.
- **Transcribe again** (`notecraft-meeting::replay`): reads `<n>-mic.wav` and `<n>-system.wav`, cuts them like live (`chunker::next_cut`), merges the pieces of both tracks by start time and feeds a new `Transcriber`, three pieces ahead so Cancel stops within one piece. Labels follow the recording: a system track that stayed silent (RMS below 0.002) means the call was heard in the room, so the microphone is diarized and the system track ignored. The app runs every kept recording of the meeting in turn on a background thread, stores the text as `replay-<n>.txt` and the trace in `Trace.replays`, and compares it with the page transcript using `trace::metrics`: words, words per minute of sound, languages and language changes, text thrown away, share of repeated word triples, vocabulary found, speakers. These need no reference text. **Replace the transcript** swaps the paragraphs of the transcript toggle (the page history keeps the old ones).
- **Speakers on two tracks**: with both sources, the microphone goes through `Transcriber::push_mic`. Each segment is embedded by the neural speaker model (`Diarizer::assign_mic`): it is the person recording when it matches their voice (cosine ≥ 0.5, `ME_COSINE`, and closer than any other voice), otherwise it is numbered with the voices of the other track, so the call heard through the speakers keeps its number. With no voice known yet, the first clear microphone voice (1.5 s or more) that matches no other voice is taken as the person recording. Without the neural model every microphone segment is "Me", as before. The voice is learnt at the end of a call where the other track had speech (`voice::learn`: 20 s at least, weighted mean capped at 600 s, refused when it is far from the known one) and kept as `my-voice.json` (vector only); a new transcription never teaches it (`finish_without_learning`). Settings, Meetings shows it and can forget it.
- **Echo**: microphone lines are held in the worker (`Echo`) until the other track has been transcribed past them (or for at most 60 s), then dropped when 60 % or more of their words (three letters or more) were said on the other track within 3 s. Each drop is an `Event::Note` in the trace.
- **Room heard**: `room_heard` looks at the last three ten-second level windows (system below 0.002 and microphone above 0.01), all along the meeting; it only notes the change and tells the person once, since the microphone is diarized either way.
- **Language** (`LanguagePick`): in auto mode, every piece of 2 s or more (and the first one whatever its length) goes through whisper's language detection (`pcm_to_mel`, `lang_detect`, one extra encoder pass). Only the allowed languages count ("auto" = French and English; the setting "auto:fr,en,de" allows others); their scores are brought to a total of 1. The language changes when the new one leads by 0.6 at once, or by 0.2 on two pieces in a row; each change is a note in the trace. A named language ("fr") is never looked at. The chosen language is given to Whisper and to `choose_engine`.
- **Quality**: Whisper's hint is the vocabulary, then the last 200 characters said on the same track (`context_prompt`), so a name or sentence cut at a piece boundary carries over. A segment is dropped as silence when Whisper's "no speech" probability is above 0.8, or above 0.4 for a lone "merci", "thank you"... (`is_silence`); `HALLUCINATIONS` lists subtitle phrases (Amara, "abonnez-vous"...). The vocabulary given to the engine adds up to 30 names found on the page above the meeting and in its title (`names_in`: capitalised words that do not start a sentence). Voice activity detection (Silero) is not used yet: it needs a model download.
- **Engine**: in auto mode `choose_engine` picks Parakeet when its files are installed and the language is French or English, Whisper otherwise (and while the language is unknown). Both engines go through `correct_vocabulary` afterwards: a run of one to three words with the same first letter as a term and within one change (two from 12 letters; accents and capitals ignored) becomes the term; terms under 4 letters are left alone. Corrections are counted in the trace. Parakeet in French has not been measured on real meetings yet: Diagnostic, Transcribe again compares both engines on a kept meeting.
- **Notes**: every engine goes through `pipeline::write_notes_with` (single pass up to `SINGLE_PASS_CHARS` for a local model, `CLOUD_SINGLE_PASS_CHARS` for Claude, ChatGPT or Grok; parts, extraction with quotes and writing beyond). `flag_unsupported` and `flag_times` (a time more than 30 s from every transcript line) mark doubtful lines "(?)", written "(incertain)" in French by the app (`uncertain_marks`). `build_notes_prompt` is no longer used for meetings. The lockdown is checked before a cloud job starts. "Rewrite with the other" uses `engine_for`: Ollama for local; for cloud, the engine of the settings, else the first of Claude, ChatGPT, Grok with a key. `MeetingPrefs.notes_ai = false` keeps the transcript only. The author shown on the card comes from the last successful `NotesTrace`, cached per meeting. On a 16 GB Mac the speech model is already freed when the notes start: the transcriber is dropped when the recording ends.
- **Voice detection**: `models::vad_*` downloads Silero v5.1.2 (ggml, 885 098 bytes, revision pinned) into `<app data>/vad/`. When present and `MeetingPrefs.vad` is on, `Transcriber::start_full(..., vad)` sets `enable_vad` with threshold 0.5, 300 ms of silence and 200 ms of padding; the chunk trace then says `whisper+vad`. Parakeet is not affected.
- **Voice enrolment**: `voice::sentences` (6 sentences, FR or EN), `voice::voiced` keeps the 20 ms frames louder than 3 times the 20th percentile (at least 0.004), `voice::enroll` needs 20 s of speech, embeds 3 s pieces with WeSpeaker and averages them. The result is saved with `enrolled = true` and a weight of 300 s, so calls refine it slowly (`learn` keeps the flag and still refuses a far voice).
- **Default source**: `both` since 0.8.0; `MeetingPrefs::upgrade` (rev 1) moves saved "mic" settings to "both" once. If the system audio cannot be opened, `start_meeting` falls back to the microphone and says so.
- **Meeting card**: `editor/meeting_card.rs` draws the recording state, `editor/meeting_setup.rs` the card at rest (Record button, participant chips, status line, microphone behind the settings link). Actions go through `MeetingAction`; the page's participants are cached by a hash of the text before the block.
- **Room or call**: nothing to choose. Both sources are recorded, and `room_heard` switches to telling the voices apart on the microphone when people speak and the Mac plays nothing.
- **Automatic notes**: written when the recording stops only if the engine is on this Mac (`writes_by_itself`); a cloud engine needs a click.
- **Voice book** (`notecraft-meeting::book`): `voice-book.json` in the app data folder holds voice embeddings and names, no audio. It is written to a temporary file with mode 0600 and renamed. On by default (`remember_voices`); each suggestion's score goes to the trace. Thresholds: 0.50 same voice during the meeting, 0.40 merge at the end, 0.60 name offered.
- **Participants from a screenshot** (`notecraft-meeting::ocr`): macOS Vision `VNRecognizeTextRequest` through `objc2-vision`, inside an autorelease pool; `names_in` keeps lines of one to four capitalised words and drops interface words. A picked or dropped image (`chrome::handle_dropped_files` checks the stored card rectangle) is read, merged into the page's `Participants:` line and added to the expected people. Nothing leaves the Mac.
- **Name suggestions** (`notecraft-meeting::names`): for speakers labelled "word number", votes from self introductions ("je suis", "I'm"..., 3 points), a name called at the end or start of the previous line, and "merci Name" at the start of the next line (1 point each); names written on the page above count double; 2 points needed, one name per speaker. Shown under the speakers; a click renames.
- macOS grants the microphone per code identity. Ad hoc signed builds change identity on every install, so the permission is asked again after a reinstall; the `NoteCraft Local` signature avoids that.

## Keyboard shortcuts

The list lives in `SHORTCUTS` (`crates/notecraft-app/src/app/mod.rs`), is shown in Settings, Shortcuts, and is reproduced in the [user guide](user-guide.md#keyboard-shortcuts).

## Tabs, presentation, reminders and workspaces

- **Tabs** are per window and restored at launch (stored with the app preferences); back and forward history is shared.
- **Presentation** (`present.rs`) opens the local preview of the page (the same HTML as the published page, with a full screen button) in the browser. Mermaid diagrams and equations are turned into SVG by `svg_export.rs`, which paints them on an off-screen egui context and writes the shapes as SVG. The built-in slide view (`--panel present:<n>`) remains for screenshots.
- **First launch and demo**: `app/onboarding.rs` is the four step assistant (`Prefs.onboarded`), and `notecraft-core/src/tour.rs` writes the French or English tour page into a new workspace. `demo.rs` holds the demo pages and its pictures (`crates/notecraft-app/assets/demo`, embedded with `include_bytes!`) and draws them in an `egui::Modal`: every page has the same size so Next stays under the pointer, and `Prefs.demo_seen` stores "Do not show again". It opens by itself once per launch until that box is ticked, and again on request from the welcome screen, the assistant or Settings, About.
- **Published marker**: the sidebar draws a green dot (and the lock, side by side) for pages found in the publish list (`pubs`), and the page menu shows "Publish... ● live".
- **Reminders** are stored in the page front matter and checked by the app while it runs (and once at launch for missed ones). The notification goes through `osascript`; the native API needs a signed app.
- **Workspaces**: recent ones are kept in the app preferences. `Remove from the list` only edits the list. `Move to the Trash` moves the folder to `~/.Trash` after a confirmation, only if it contains `pages/`, and never for the home folder, Desktop, Documents or Downloads (`is_too_broad`).

## Import

`import_any.rs` is the single entry point. It detects the source (a zip is unpacked first, to a scratch folder that is removed afterwards) and converts it to NøteCraft Markdown, then reuses the Markdown importer for pages, links and files.

| Source | Module | Notes |
|---|---|---|
| Markdown folder or CSV export | `import_export.rs`, `import_csv.rs` | Markdown and CSV exports; ids are stripped from names, databases and rows are rebuilt with typed properties, links between pages become mentions. A text column whose cells name the rows of another imported database (at least 80 %) becomes a real relation |
| HTML export | `import_html.rs` | HTML is converted to Markdown with html5ever; `data:` images are decoded, local images stay inside the page's folder |
| Evernote | `import_enex.rs` | Streams the file note by note (a 10 GB export does not load whole); attachments are matched by their MD5 |
| Word | `import_docx.rs` | Reads `word/document.xml` (DTDs refused): headings, lists, tables, links, images |
| Obsidian | `import_any.rs` | Wikilinks, embeds, callouts and comments are rewritten before the Markdown pass |
| Bear, Joplin | `import_export.rs`, `import_any.rs` | `.textbundle`, Markdown folder, `.jex` (tar read in memory) |
| CSV | `import_csv.rs` | Column types are guessed; one row per record |

Zip extraction (`import_zip.rs`) refuses paths that leave the target folder and caps entries and sizes. Anything skipped or imported with a caveat is listed on an "Import report" page next to the result.

## Hostile input and safety

- Parsers for formulas (`math.rs`), the equation solver (`solve.rs`) and diagrams (`mermaid.rs`) cap input length, nesting depth, nodes and edges. Fuzz style tests (`tests/robustness.rs`) feed them random text.
- Links open only for allowlisted targets; a file opens only if its canonical path stays inside the workspace. Export never copies files from outside the workspace.
- Equations are stored as `$$` lines, diagrams as ```` ```mermaid ```` code blocks and partial colour as `<span style="color:NAME">`, so plain Markdown stays readable anywhere.
- Importers treat every file as hostile: zip paths are confined to the target folder, XML refuses DTDs, HTML depth is capped, local files are only read from inside the imported folder.
- `scripts/e2e-cli.sh` checks the command line tool end to end on a scratch workspace.

## Known limits

- Mouse text selection works inside one block; block selection (Esc, then Shift and arrows) copies, cuts and pastes whole blocks as Markdown.
- Merging is per block: two people editing the same block make a conflict. A database's `schema.json` edited in two places keeps one version.
- One window with tabs. No comments or sharing yet. Formulas and rollups are computed in memory (`formula.rs`) and never written to the Markdown files.
- Reminders only fire while the app is running. Memory grows by roughly 6 MB per full reload at 25 000 documents (cause not established).
- Local AI answers are streamed; cloud answers arrive whole. A request cannot be cancelled once sent.
- Images are previewed; PDFs and other files open in their default app.

A page created or moved under an encrypted page is encrypted as well (refused while the passphrase is unknown). Encrypting removes the old text from the search index (secure delete, segment merge, vacuum) and the page passages kept for search by meaning.

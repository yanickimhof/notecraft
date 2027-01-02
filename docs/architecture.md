# Architecture

NøteCraft is a Cargo workspace. The core has no UI dependency, so the app, the CLI and the MCP server all sit on the same `Workspace` type.

## Crates

| Crate | Role |
|---|---|
| `notecraft-core` | Storage and logic: blocks and Markdown, inline formatting, pages, databases and their query engine, workspace load and save, trash, search index, import and export, sync helpers, file watching, conflict handling |
| `notecraft-app` | Desktop app (eframe and egui): sidebar, page view, block editor, database views, quick finder, AI panel, settings, first launch assistant (`app/onboarding.rs`) and the built in demo window (`demo.rs`) |
| `notecraft-cli` | `notecraft` command: `reindex`, `search`, `import`, `export`, `bench`, `snapshots`, `restore`, `version` |
| `notecraft-mcp` | MCP server over stdio, optional `--read-only`, `--allow-delete`, `--scope` |
| `notecraft-net` | The network gatekeeper and the only HTTP client: a `Client` is made for one purpose (AI request, update check, model download, publishing, link title) and checks every address, the lockdown switch and the activity log before a request exists |
| `notecraft-ai` | AI engines (Ollama on the Mac, Claude, OpenAI and Grok APIs), API keys in the macOS Keychain, prompts, review markers that protect tables and code, streamed local answers |
| `notecraft-meeting` | Meeting notes: audio capture, chunking, Whisper transcription, model downloads, microphone permission, voice book, participant screenshot reading |

Dependencies point one way: `app`, `cli` and `mcp` depend on `core`; `app` also depends on `ai` and `meeting`; `ai` and `meeting` reach the network only through `net`. The core never depends on them, and the MCP server has no network code at all. Large modules are folders (`app/`, `meeting/`, `editor/`, `dbview/`, `workspace/`, `pipeline/`, `transcribe/`) whose helpers and tests sit in their own files.

## Data layout

```text
<workspace>/
  pages/<title>.md              one Markdown file per page
  pages/<title>/<title>.md      the pages inside it, in a folder of the same name
  databases/<slug>-<id>/        one folder per database
    schema.json                 properties and views
    rows/<slug>-<id>.md         one file per row
    templates/<id>.md           row templates
  assets/                       attachments, relative paths
```

The search index is a rebuildable cache stored outside the workspace, in `~/Library/Application Support/NoteCraft/indexes/<hash of the workspace path>/index.db`, so that a synced folder never carries it. Every write goes to a temporary file in the same folder, is flushed, then renamed over the target.

## Reminders and calendar (macOS)

Both are off by default. Reminders while the app is closed use a LaunchAgent that runs the app with `--check-reminders` every minute (`core/src/reminder_watch.rs` records what was sent). Calendar events are read by a small Swift EventKit helper, `notecraft-app/macos/calendar.swift`, compiled into the bundle by `scripts/bundle-macos.sh`; they are shown and never written to the notes folder.

## Publishing on the web

Optional, on the person's own Cloudflare account: one Worker (`notecraft-pub`) serves the files kept in one KV namespace, under a random secret in the address. `notecraft-ai/src/publish.rs` talks to Cloudflare, `notecraft-app/src/publish.rs` prepares what is sent and keeps the record.

- The record of what is online (addresses included) is in the app data folder, never in the workspace. A damaged record is set aside and the previous copy is used; one that cannot be read is never overwritten.
- The secret is recorded before the first upload, so an interrupted publication can still be removed.
- A publication is reported removed only when Cloudflare lists no key left for it.
- The Worker is deployed again when its script changes. SVG files are served in a CSP sandbox; published HTML keeps its scripts.
- A moved or renamed workspace folder keeps its publications.

## File format version

Every file the app writes starts with `format: <n>` (front matter of pages, rows and templates) or has `"format": <n>` as the first key of `schema.json`. The current number is `FORMAT_VERSION` in `notecraft-core`. A file without it was written before versioning and counts as format 1.

Format 2 (0.9.0): the folders under `pages/` mirror the page tree, files are named after page titles (the id stays in the front matter; a number is added when two pages share a name), and attachment links are relative to the file, so they open in any Markdown editor. In memory, attachment paths stay relative to the workspace (`layout.rs`). Databases and encrypted pages remain specific to NøteCraft.

The first opening of a format 1 workspace converts it (`workspace/upgrade.rs`): every file is copied to the app data folder (`upgrades/<date>`) and compared byte for byte, the new tree is built next to the old one, contents are compared, and only then are they swapped. On any failure the files stay as they were and the workspace opens read-only. An interrupted conversion is undone at the next opening. The copy is never removed by the app.

- A workspace file with a **newer** format than the app knows is still read, but the whole workspace becomes read-only until the app is updated (one warning per file, error `newer format: ...`). An old app never rewrites what it does not fully understand.
- Changing the layout of the files in a way an older version could misread means raising `FORMAT_VERSION` and adding a migration that runs on open, after an automatic snapshot (see `docs/mcp.md`, Snapshots).

## Principles

1. Plain files are the source of truth; the index can be deleted at any time.
2. Sync is left to the folder provider (kDrive, Dropbox, iCloud Drive). The app watches files, merges outside edits with unsaved typing and keeps a "conflict copy" when both sides changed.
3. The app never runs git and never writes a `.git` folder.
4. Network access happens only for what the person asks for: an AI engine (local Ollama, or Claude, OpenAI, Grok with their own key), publishing, a speech model download, the title of a pasted link. The one automatic request is the update check, once per launch, which can be switched off. A lockdown switch refuses everything. There is no telemetry. The guard cannot be bypassed by accident: `ureq` is a dependency of `notecraft-net` only, and a test fails when another crate opens a connection or depends on an HTTP library.

## Build and release

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/bundle-macos.sh        # target/NoteCraft.noindex/NoteCraft.app with the MCP server and the CLI inside
```

Continuous integration runs the same checks plus `cargo audit` and `cargo deny` (`.github/workflows/ci.yml`), and the tests and the build on Windows (`windows.yml`; releases carry a beta Windows package, without an installer, not yet tried on a physical PC). Every GitHub Action is pinned by commit SHA and the workflow token is read-only.

## Performance budget

Measured with `notecraft bench <empty folder> 5000 20000` (5 000 pages and 20 000 database rows) on 2026-11-23, release build, Apple silicon.

| Operation | Budget | Measured |
|---|---|---|
| Open (index up to date) | 1 s | 0.37 s |
| Memory after open | 200 MB | 150 MB |
| Quick search | 50 ms | 15 ms |
| Sidebar tree (5 001 items) | 16 ms | 1.7 ms |
| Query 20 000 rows | 200 ms | 0.8 ms |
| Save one page | 30 ms | 9.7 ms |
| Scan for outside changes | 200 ms | 60 ms |

Memory grows by about 6 MB per full reload or fresh open at this size (linear, cause not established, shown by the bench as information, not as a budget).

The search index remembers a fingerprint of the files when the workspace closes cleanly and forgets it while open, so a crash always leads to a rebuild.

## Logs and crashes

`notecraft_core::log` appends warnings, errors and panics to a local file next to the search indexes (`NOTECRAFT_LOG_DIR` overrides the folder). The app reports every error through one function (`notify_error`), which shows a message and writes the log line. Nothing is uploaded.

## Backups and version history

`notecraft_core::backup` copies only the files that changed since the last run into an automatic snapshot (`reason == "auto"`) stored with the other snapshots outside the notes folder. A background thread in the app starts it on the configured interval. The same snapshots feed the per-page version history (`versions_of`, `version_text`, `Workspace::restore_snapshot_file`). Automatic snapshots are thinned like Time Machine (`prune_auto`: hourly for a day, daily for a month, weekly for a year, yearly after; the files only a removed snapshot held are handed to the next one, so no page vanishes). Manual snapshots and those taken before a destructive action are never thinned, but the workspace keeps at most `snapshot::KEEP` (200), oldest first. Every file is copied, attachments of any size included (on APFS a copy shares its data with the original). The history window (`backups::history_ui`) gives both lists a fixed height with their own scroll; a layout test (`layout_tests`) guards against the window growing every frame, which an `egui` separator inside a modal does.

## Encrypted pages

A page with `encrypted: true` in its front matter stores its body as an armored block
(`-----BEGIN NOTECRAFT ENCRYPTED PAGE-----`): salt, nonce and ChaCha20-Poly1305 ciphertext,
with the key derived by Argon2id (`vault.rs`). One passphrase per workspace is kept in memory only
for the session; each page has its own salt and a fresh nonce on every save. A locked page keeps
its stored ciphertext untouched when saved. Encrypted bodies are never indexed, two encrypted
versions of one page are never merged (the conflict copy is kept), and encrypting a page erases its
earlier plain copies from the automatic backups. There is no recovery mechanism.

Attachments of an encrypted page are sealed with the page key into `assets/enc-<id>.<ext>.ncenc`
(`NCFILE1`, Argon2id parameters, salt, nonce, ciphertext holding the original name and content).
`write_page` is the single place where this happens: the sealed file is written and read back, then
the page, and only then is the plain original removed, unless another document mentions it. Removing
the encryption writes plain files again and keeps the sealed ones, which older versions of the page
still link to.

What is left to erase (plain files, old backups) is noted in `.notecraft/pending-cleanup.json` until
it is done, and finished at the next unlock after an interruption; only plain files under `assets/`
are ever erased from that list. A page is not encrypted when one of its links could not be pointed at
the sealed file. Plain copies made for another application are deleted only when they hold exactly
what the sealed file holds; otherwise they are kept and, when the app quits, moved to the app's data
folder for that workspace.

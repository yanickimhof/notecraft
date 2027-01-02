# NøteCraft technical guide

For developers and anyone who wants to know how it works. The everyday description is in the [README](../README.md).

## Build and run

Requirements: Rust 1.101 (pinned in `rust-toolchain.toml`) and the Xcode command line tools on macOS.

```sh
cargo build --release            # core, CLI, app, MCP server, AI client
cargo test --workspace           # unit and integration tests
./target/release/notecraft-app                 # last workspace, or a welcome screen
./target/release/notecraft-app ~/Notes         # open (or create) a workspace folder
scripts/bundle-macos.sh                          # NoteCraft.app in target/NoteCraft.noindex
scripts/install-macos.sh [--dmg]                 # install in /Applications, optionally build the DMG
scripts/screenshots.sh                           # regenerate docs/screenshots from a sample workspace
python3 scripts/gen-readme.py                    # README pictures in docs/brand, from the screenshots (needs Pillow)
```

App options: `--workspace <folder>`, `--dark`, `--open <title>`, `--view table|board|list|gallery|calendar`, `--panel ai|settings|tabs|remind|demo:<page>|present:<slide>`, `--screenshot <file.png>` (saves the window as PNG; uses a sample workspace and never lists published files), `--export-icns <file>`.

Beyond the unit tests, `crates/notecraft-core/tests/torture.rs` replays long random sequences with restarts and two writers on one folder, and `tests/damage.rs` opens damaged files, types awkward text into database cells and checks that encrypted text never reaches the disk in clear.

Checks run by CI (`.github/workflows/ci.yml`): `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, the bundle script, `cargo audit` and `cargo deny`; `windows.yml` builds and tests on Windows. CI also runs every Monday, so a new advisory shows up without a push. Dependabot (`.github/dependabot.yml`) opens a weekly pull request for the Actions and the Cargo dependencies. Actions are pinned by commit SHA: when updating one, resolve the new SHA with `gh api repos/<owner>/<action>/commits/<tag> --jq .sha` and keep the version in the comment. `scripts/check.sh` runs the same format, lint and test checks locally; `git config core.hooksPath .githooks` runs it before every push.

## Code rules enforced by the build

`#![forbid(unsafe_code)]` is set in every crate without `unsafe` (core, ai, net, mcp, cli); the `app` and `meeting` crates keep it, each block with a `SAFETY` comment. `clippy::unwrap_used` is a warning, so an `unwrap` outside tests, build scripts and the demo builders (`sample.rs`, `tour.rs`) fails CI; use `?`, `let ... else` or `expect` with the invariant. `rust-version` in `Cargo.toml` is the toolchain the code is built and tested with.

## Releases

1. Update `CHANGELOG.md` and the version in `Cargo.toml`.
2. `scripts/install-macos.sh --dmg` writes `target/release/NoteCraft.dmg` (not notarised; signed ad hoc).
3. Tag `vX.Y.Z`, push the tag, and attach the DMG and its `.sha256` file to a GitHub release (`gh release create`). To republish a release for the same version, move its tag (`git tag -f`, then `git push -f origin vX.Y.Z`) and replace the files with `gh release upload --clobber`. The `main` branch is never force-pushed.

Installing an update is manual (DMG or `scripts/install-macos.sh`). Notes are plain folders, so an update never touches them. `scripts/bundle-macos.sh` signs the app with a self-signed `NoteCraft Local` code-signing certificate when one is in the login keychain, and falls back to ad hoc otherwise. A stable identity keeps the Keychain and microphone permissions across rebuilds; an ad hoc build changes identity on every install, so macOS asks again.

## Vendored winit

`vendor/winit` is winit 0.30.13 with one change on macOS (see `vendor/winit/NOTECRAFT-PATCH.md`): the emoji and symbol picker (Control Command Space) and dictation send text outside any key press, which upstream drops; the patch passes it on as an IME commit so egui inserts it. It also adds a hidden Edit menu with the single item Emoji & Symbols (Control Command Space), which the keyboard's emoji key needs. The application menu bar (`tray.rs`) replaces winit's default one, so it adds the same hidden item itself. The root `Cargo.toml` points to it with `[patch.crates-io]`. Remove both once a winit release fixes it.

## Sync: no sync engine

NøteCraft never syncs by itself. Keep the workspace in a synced folder (iCloud Drive, kDrive, Dropbox, OneDrive) or a local one.

- **Live changes**: a file watcher notices files changed by another Mac, the MCP server, git or a text editor, and the open window updates.
- **Merging**: if the page you are editing changed elsewhere, both edits are merged block by block. If both sides changed the same block, your version is saved as `… (conflicted copy <date>).md` and a notice appears.
- **Conflict copies** made by sync tools are recognised and never indexed as a second page. The page offers to keep one version, the other, or both.
- **Safe writes**: every write goes to a temporary file in the same folder, is flushed, then renamed. If the file changed underneath, the write becomes a conflict instead of an overwrite.
- Settings shows which sync service the folder seems to be in, and warns when a synced folder is also a git repository.

## Network guard

`notecraft_net::Client::new(purpose, configure)` is the only way to send a request. `get`, `post`, `put` and `delete` call `check(purpose, url)` first and return a `Blocked` error instead of a request when the host is not allowed for that purpose (local AI: loopback only; model download: Hugging Face; publishing: Cloudflare; update check: GitHub) or when lockdown is on. A client never follows a redirect inside `ureq` (`max_redirects(0)` is forced after `configure`): a plain `get` returns the 3xx answer, and `Client::get_following` follows up to five hops, running `check` on every one (headers go only to the first host). Link previews follow by hand with the same check. `crates/notecraft-net/tests/redirects.rs` covers a hop to a refused host, a chain, a loop and a non-web address. `notecraft-ai` and `notecraft-meeting` use `notecraft_net::ureq` for answer and error types only. `crates/notecraft-net/tests/guard_is_the_only_way.rs` fails if another crate builds an agent, opens a socket or lists an HTTP library in its `Cargo.toml`.

## Update check

`notecraft-ai::update::latest_release` reads `releases/latest` of the project on `api.github.com` (purpose `UpdateCheck`, refused by the network guard for any other host and in lockdown). It runs once per launch on a thread, after the first launch assistant, when `check_updates` is on (default); the answer is accepted only if its page address is on the project's GitHub page. `is_newer` compares version numbers. A newer version shows as a faint line above the trash in the sidebar and in Settings, About. Failures are silent.

## Hostile input and safety

- Parsers for formulas (`math.rs`), the equation solver (`solve.rs`) and diagrams (`mermaid.rs`) cap input length, nesting depth, nodes and edges. Fuzz style tests (`tests/robustness.rs`) feed them random text.
- Links open only for allowlisted targets; a file opens only if its canonical path stays inside the workspace. Export never copies files from outside the workspace.
- Equations are stored as `$$` lines, diagrams as ```` ```mermaid ```` code blocks and partial colour as `<span style="color:NAME">`, so plain Markdown stays readable anywhere.
- Importers treat every file as hostile: zip paths are confined to the target folder, XML refuses DTDs, HTML depth is capped, local files are only read from inside the imported folder.
- `scripts/e2e-cli.sh` checks the command line tool end to end on a scratch workspace.

## Command line

The `notecraft` command (crate `notecraft-cli`) works on a workspace folder without opening the app: `reindex`, `search`, `import`, `export`, `bench`, `snapshots`, `restore`. `scripts/e2e-cli.sh` checks it end to end on a scratch workspace.

## Where the rest is described

The crates and the layout of a workspace are in the [architecture](architecture.md), the assistant interface in the [MCP guide](mcp.md), and everyday use (shortcuts, tabs, import, meeting notes) in the [user guide](user-guide.md). How meeting notes are tested is in [Testing meetings without a meeting](meeting-simulation.md).

## Known limits

- Mouse text selection works inside one block; block selection (Esc, then Shift and arrows) copies, cuts and pastes whole blocks as Markdown.
- Merging is per block: two people editing the same block make a conflict. A database's `schema.json` edited in two places keeps one version.
- One window with tabs. No comments or sharing yet. Formulas and rollups are computed in memory (`formula.rs`) and never written to the Markdown files.
- Reminders only fire while the app is running. Memory grows by roughly 6 MB per full reload at 25 000 documents (cause not established).
- Local AI answers are streamed; cloud answers arrive whole. A request cannot be cancelled once sent.
- Images are previewed; PDFs and other files open in their default app.

A page created or moved under an encrypted page is encrypted as well (refused while the passphrase is unknown). Encrypting removes the old text from the search index (secure delete, segment merge, vacuum) and the page passages kept for search by meaning.

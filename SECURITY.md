# Security

## Reporting a vulnerability

Please do not open a public issue for a security problem. Use the repository's **Security** tab, then **Report a vulnerability** (private reporting). Describe what you found, how to reproduce it and the version you tested (Settings, About shows the version and the commit). You will get an answer within a few days.

Only the latest release is supported.

## What the app does with your data

- **Files.** Notes are plain Markdown files in the folder you choose. Backups and restore points are kept outside that folder (next to the search index), so a sync tool or an assistant that only reaches your notes cannot alter them.
- **No account, no telemetry.** The app sends nothing about you or your notes anywhere.
- **Network.** Every connection goes through one gatekeeper that knows its purpose (AI request, update check, model download, publishing, page title). It is the only HTTP client in the code: a test fails if any other part of the app opens a connection. A redirect is a new request, so every hop goes through the gatekeeper too. A lockdown switch in Settings refuses all of them, and an activity log shows what was attempted. The local AI model stays on the Mac. The MCP server has no network code.
- **AI keys** are stored in the macOS Keychain. Text is sent to an AI service only when you ask, and the panel says so.
- **Meetings.** Audio is recorded and transcribed on the Mac, and the voice book keeps numbers, never audio. NoteCraft stays fully local if you want it to; cloud AI is an option you turn on. The notes are written by the AI engine you chose: with a local model nothing leaves the Mac; with a cloud engine nothing is sent when a recording stops: the transcript goes to it only when you click to write the notes. The audio is kept on the Mac for 30 days, which can be switched off in the settings.
- **Private pages** are encrypted with a passphrase (Argon2 key derivation, ChaCha20-Poly1305). There is no recovery if the passphrase is lost. Encrypted pages are never published and never sent to an AI.
- **Publishing** creates a page at a private link that you can update or unpublish. Only web and mail links are kept on a published page; links to unpublished pages stay plain text.
- **MCP server.** Claude Desktop or Claude Code reach your notes only through the permissions you set (read-only, no delete, limited to chosen pages and folders). A snapshot is taken before any destructive change, and only a person can unlock a page or restore a snapshot.

## Hostile-input tests

Two test suites run in CI on every change (`crates/notecraft-core/tests/adversarial.rs` and `crates/notecraft-mcp/tests/adversarial.rs`). They feed the importers, parsers and renderers thousands of randomly damaged files with a fixed seed, and cover:

- zip files that try to write outside their folder, and decompression bombs;
- very deep nesting in Markdown, HTML and formulas (these found and fixed a stack overflow in the formula parser);
- scripts and dangerous links in published HTML;
- every MCP tool called with junk arguments, and every MCP tool aimed at a page outside the configured scope;
- file tools reached through symbolic links into hidden folders.

They are automated checks, not an independent penetration test.

## Code audit

The code was audited on 2026-12-19 (formatting, `clippy -D warnings`, `cargo deny`, `cargo audit`, manual review). No vulnerability and no secret was found. Fixed during the audit: every `unsafe` block now carries a written justification, the CI token is read-only, GitHub Actions are pinned by commit SHA, yanked dependencies were replaced, the network gatekeeper became the only way to connect, and the secret of a published page comes from the system random source on every platform.

## Dependencies and builds

- The build refuses new `unsafe` code in the crates that have none, and new `unwrap` calls in app code. A weekly CI run and Dependabot watch for new advisories and updates.

- `cargo deny` checks advisories, licences and sources in CI. The few accepted advisories are listed with their reason in `deny.toml`.
- The SHA-256 of each DMG is published with its release.
- `cargo audit` reports no vulnerability. It lists a few unmaintained libraries without a fix: build-time macros, the Linux-only menu stack, the PDF font reader (bundled fonts only) and the YAML reader of the page header. None has a known flaw; they are watched at each release.
- The app is not signed with an Apple Developer certificate yet, so macOS asks for a confirmation at the first launch (see the README).

## Known limits

- The first launch needs a manual confirmation because of the missing signature.
- A person with access to your Mac user account can read your notes and the Keychain items the app is allowed to use. Encrypt the pages that matter and use FileVault.

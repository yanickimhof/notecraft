<p align="center"><img src="assets/icon-1024.png" width="110" alt="NøteCraft icon"></p>

# NøteCraft

**Notes, tables and ideas in one fast Mac app. Your files stay in your folder.**

No account. No tracking. No subscription. Works offline.

<p align="center"><a href="../../releases/latest"><b>Download for Mac</b></a> · Apple silicon, macOS 11 or later</p>

![A page in NøteCraft](docs/screenshots/page.png)

## At a glance

![NøteCraft at a glance](docs/brand/features.png)

## Why NøteCraft

| | |
|---|---|
| **Yours** | Every page is a plain Markdown file in a folder you choose. Sync it with iCloud Drive, Dropbox or kDrive if you like. Nothing is locked in. |
| **Private** | No account, no telemetry. Pages, whole page trees and their attachments can be encrypted with your passphrase. |
| **Fast** | Native app written in Rust. Thousands of pages open in under a second. |
| **Meetings** | Record a call or a room, with a transcript, a bubble per speaker and structured notes (TL;DR, decisions, actions, summary, open points) written by your AI engine, on your Mac with a local model. Audio, voices and names stay on it; the transcript leaves it only if you pick a cloud engine. |
| **AI, if you want it** | On your Mac with Ollama, or with your own Claude, ChatGPT or Grok key. Every change can be undone. |

## See it in action

| Databases | Meeting notes |
|---|---|
| ![Board view](docs/screenshots/board.png) | ![Meeting notes](docs/screenshots/meeting.png) |
| **AI assistant** | **Dark mode** |
| ![AI assistant](docs/screenshots/ai.png) | ![Dark mode](docs/screenshots/page-dark.png) |

More: [table](docs/screenshots/table.png), [calendar](docs/screenshots/calendar.png), [tabs](docs/screenshots/tabs.png), [demo](docs/screenshots/demo.png), [reminders](docs/screenshots/reminder.png).

## Install

1. Download the DMG from the [latest release](../../releases/latest).
2. Drag **NøteCraft** into **Applications**.
3. First launch: macOS blocks the app once, because it is not yet signed with an Apple developer certificate. Right-click it and choose **Open**, or go to **System Settings, Privacy & Security** and click **Open Anyway**.

A short assistant then helps you pick your language and folder. Nothing is downloaded without your click.

## Learn more

- [User guide](docs/user-guide.md)
- [Technical guide](docs/technical.md), [architecture](docs/architecture.md), [MCP server](docs/mcp.md)
- [Security](SECURITY.md)
- [Changelog](CHANGELOG.md)

## License

Free for any non-commercial use (personal, study, research, charities, schools) under the [PolyForm Noncommercial License 1.0.0](LICENSE). Commercial use requires a separate licence from the author.

Third-party components keep their own licences: [models](THIRD_PARTY_MODELS.md), [fonts](THIRD_PARTY_FONTS.md). Contributions are released under the same licence, and the author may relicense them, including commercially. The name and logo "NoteCraft" are not covered by the licence.

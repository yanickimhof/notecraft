# Changelog

Notable changes by version, in the format of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A feature that was reworked over several versions is listed in the version where it reached its current form. The GitHub release notes are taken from this file.

## [0.10.0] - 2027-01-02

### Added
- Task boards, with due dates, priority, dependencies, templates and progress
- A Today page and a week planner, with tasks typed in plain English or French
- Several cards changed at once, and full keyboard control
- A line of a note sent to a board, ticked together with its card
- Richer repeats, expected durations, board rules and reminders
- Calendar events, capture from a phone, .ics export and board import
- Publish any file on the web, and see everything online in one place
- Meeting models installed in one click, call detection and a glossary
- Text read from PDFs and pictures, and richer tables
- Windows version (beta)

### Changed
- A quieter, clearer design for boards and cards
- Meeting notes follow the language of the meeting, and nothing goes to a cloud AI until you click
- Structured notes and most meeting settings are gone

### Fixed
- Saving, sync, imports, publishing, meeting notes and large boards

### Security
- Tighter limits on network access, imported files and AI assistants

Requires an Apple silicon Mac with macOS 11 or later (14.6 to record the audio of video calls). Local AI requires Ollama.

### Windows (beta)
Unzip and run NoteCraft.exe. No installer, and not yet tried on a physical PC.

## [0.9.0] - 2026-12-15

**Your files, your people**

> **Before updating:** the first launch converts your workspace to a new layout. Keep a copy of the workspace folder, and update every Mac that opens it.

### Added
- Tags on pages
- Text highlighting in several colours
- Speakers are told apart, named in one click and recognised in later meetings
- Participants read from a screenshot of the invite or the call
- A warning when an assistant runs another version of the MCP server

### Changed
- Notes are plain folders and Markdown files, readable in any editor
- Encrypted pages cover their images, files and sub-pages, and lock automatically
- Backups include every file, whatever its size

### Fixed
- Meeting transcription, pictures, links and sub-pages

### Security
- General hardening

Requires an Apple silicon Mac with macOS 11 or later (14.6 to record the audio of video calls). Local AI requires Ollama.

## [0.8.0] - 2026-12-08

**Reliable transcription**

### Added
- Audio kept 30 days, so a meeting can be transcribed again
- A diagnostic for each meeting
- Rewrite meeting notes with a local or a cloud AI
- Use any Ollama model by its name

### Changed
- Video calls: your microphone and the other participants are recorded together, without echo
- More accurate transcripts in French and English, with names spelled right

## [0.7.0] - 2026-12-06

**Find and export**

### Added
- Search by meaning, even if you do not remember the words
- Links and formatting in tables and databases

### Changed
- PDF and Word exports include databases and sub-pages

## [0.6.0] - 2026-11-29

**Write faster**

### Added
- Quick note from the menu bar
- AI proofreading
- Send a page by email
- Paste from Word, Outlook or the web with formatting

## [0.5.0] - 2026-11-24

**Share and stay private**

### Added
- Publish a page on the web at a private link
- Page templates
- Network lockdown: one switch so nothing leaves your Mac, with an activity log
- Guided first launch
- Grok as an AI option

### Changed
- New name, NøteCraft, and a new logo

## [0.4.0] - 2026-11-24

**Connect your information**

### Added
- Graph view of the links between pages
- Databases: people, files, unique IDs, nested filters, dashboards
- Import check: see what could break before importing
- ChatGPT as an AI option

## [0.3.0] - 2026-11-24

**Move in**

### Added
- Import from Evernote, Obsidian, Bear, Joplin, Word, HTML, CSV and Markdown
- Tabs, reminders and presentation mode
- Databases: formulas, rollups, charts and timelines
- New blocks: tables, bookmarks, equations, diagrams

## [0.2.0] - 2026-11-24

**Meeting notes**

### Added
- Record a meeting and transcribe it on your Mac
- AI writes the notes from a template: minutes, one to one, interview, sales call, lecture

## [0.1.0] - 2026-11-24

**The foundations**

First release.

### Added
- Pages and sub-pages, with links between them
- Databases: table, board, list, calendar, gallery
- Search, attachments and page history
- AI help with Claude or a local model
- MCP server, so AI assistants can work with your notes

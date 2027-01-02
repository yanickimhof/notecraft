# Changelog

Notable changes by version, in the format of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A feature that was reworked over several versions is listed in the version where it reached its current form. The GitHub release notes are taken from this file.

## [0.10.0] - 2027-01-02

**Tasks and boards, right inside your notes**

### Added
- Task boards: cards typed in the column, moved and ordered by hand, opened over the board, worked from the keyboard ("?" lists the keys)
- Today page and week planner; a task typed in plain words sets its day, hour, board, labels and priority, in English or French
- A line of a page can be sent to a board, and stays ticked together with its card
- Cards with priority, reminders, dependencies, templates, progress, archive and search
- Richer repeats (weekdays, every N days, weeks or months, after completion) and expected durations, added up per day
- Board rules: tick all steps on completion, archive completed cards after a number of days (both off by default)
- Several cards picked and changed at once, right-click menu on cards, undo with ⌘Z
- macOS: application menus; reminders while the app is closed and calendar events in Today and Week (both off by default)
- Capture from a phone through a folder of text files (off by default), calendar file (.ics) export, import of a board from a JSON file
- Publish a file on the web (HTML, PDF, image or text), with everything online listed in *On the web*
- Meetings: one-click install of the models, calls and rooms detected, glossary, new transcription from the kept audio
- Read the text of a PDF, scanned pages included; crop a picture and read its text
- Tables: move, sort, filter and merge cells; merged cells kept in exports
- Windows version (beta)
- Five app icons (macOS), page tags and task tools for AI assistants (MCP)

### Changed
- One quieter design for boards and cards, with stronger contrast and larger targets
- Meeting notes follow the language of the meeting; with a cloud AI, nothing is sent until you click. Structured notes and most meeting settings were removed
- Security: one guard for every network request, imported and synced files can no longer reach outside their folder, tighter limits for AI assistants
- Libraries and the compiler brought up to date

### Fixed
- Many fixes to saving, sync, imports, publishing, meeting notes and large boards

Requires an Apple silicon Mac with macOS 11 or later (14.6 to record the audio of video calls). Local AI requires Ollama.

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

# Changelog

Notable changes by version, in the format of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A feature that was reworked over several versions is listed in the version where it reached its current form. The GitHub release notes are taken from this file.

## [Unreleased]

### Added
- A right click on a card: open, complete, priority, due today or tomorrow, duplicate, archive, trash
- Boards that work as task boards: cards typed in the column, opened over the board, moved and ordered by hand
- Card dependencies, reminders, repetition, archive and search
- Today page with a week planner and the list of boards
- A line of a page can be sent to a board as a task
- The tour of a new workspace explains tasks and boards
- A line sent to a board keeps a box that is ticked together with its card; from a protected page the card gets a neutral title and the words stay in the page
- An hour on a due date, shown and sorted in Today and in the week
- Progress bar for each board, and a percentage set by hand on cards without a checklist
- The card of a task is a single quiet column: chips with icons open their choices, sections show only when used
- A task typed in plain words: "call tomorrow 2pm @work #urgent !1" sets the day, the hour, the board, the labels and the priority, in English or French
- Priority on cards, shown as marks before the title and used to sort Today and the week
- Card templates: keep a card as a template, then start a new one from it
- A board worked from the keyboard; "?" lists the keys
- A card typed straight into a day of the week
- A card ticked from its corner, and what was done to a card taken back with Undo or ⌘Z
- MCP: card reminders, repetition, progress and archiving; duplicating a card and moving it to another board; adding, renaming, moving and removing lists

### Changed
- Stronger contrast for small and coloured text, a visible ring on what the keyboard is on, and larger targets for the small buttons
- In a narrow window the tools of a board take their own line; the week planner opens on today
- Lists are renamed with a click on their title; a card shows its labels as dots of colour
- One scale of corners and text sizes across the app; board columns share one height
- Today, Week and My boards keep their place; dates read the same everywhere ("Today 14:00", "Mon 11 Jan")
- Clearer cards and columns in light and dark; the chips of a card say what they are

### Fixed
- Removing a list, a view, a field or a card template can be undone, and ⌘Z works on a board
- The menu of a view opens with a click or a right click
- A file name with an accent after a percent sign no longer stops the app
- A save that fails is now said instead of being lost in silence; a very deeply nested page with a long title is still saved
- A board with a thousand cards is saved without a pause
- MCP: a server limited to some pages no longer reaches others through relations, backlinks, the trash or a repeating card
- Import and export refuse the notes folder itself, and an assistant cannot import a whole home folder
- A repeating card you complete is no longer copied among the completed ones: it stays a single card, dated for the next time, and a note says when, with Undo
- A locked board or card is left unchanged by the task views and keys
- An open card no longer overwrites changes made outside, and what was typed is kept on quitting
- Sending a line to a board or moving a card to another board keeps links and fields
- Dates and hours are no longer read out of the words of a title

- A monthly card dated at the end of a month stays at the end of the month after February
- A box ticked through an assistant (MCP) completes its card instead of being unticked when the page is opened
- MCP: invalid dates and dependency loops are refused, a new card goes to the first list, completed cards tick their lines at once, and a server limited to some pages no longer moves cards outside them through a ticked line
- Two computers completing the same repeating card end up with the same date, not two steps ahead
- Large boards stay fluid: cards out of sight are no longer drawn
- Windows: emoji and symbols show again, shortcuts are written with Ctrl in the sample and tour pages, and these pages no longer name the Mac
## [0.9.7] - 2027-01-01

**Publish any file, see what is online**

### Added
- Publish a file on the web: HTML, PDF, image or text
- *On the web* in the sidebar: everything online, in one place

### Changed
- Libraries brought up to date (interface, encryption, dates, speech)
- One minute demo: larger window, readable pictures, publishing of files

### Fixed
- No page is left online unnoticed (encryption, interrupted upload, damaged record, moved folder)
- Published SVG drawings can no longer run scripts
- Typing shortcuts work on every line of a paragraph

## [0.9.6] - 2026-12-22

**Safer imports, a choice of app icons**

### Added
- Page tags for AI assistants (MCP)
- Five app icons (macOS)

### Security
- Files from elsewhere (imports, sync, backups) can no longer reach outside their folder
- Limits on oversized zips and encrypted files

### Fixed
- Untitled pages, sync conflicts and long AI answers

## [0.9.5] - 2026-12-19

**Stricter network guard**

### Security
- Redirects are checked too
- Follow-up of the security audit

### Fixed
- `/table`, the Windows build and the randomness of published addresses

## [0.9.4] - 2026-12-19

**Merged cells in exports**

### Added
- Merged cells in Word, PDF, HTML and text exports
- `/page` in a database row creates a sub-page
- One network guard for every request
- Windows port in the main line

## [0.9.3] - 2026-12-18

**Cleaner meeting notes, text from PDFs**

### Added
- Read the text of a PDF, scanned pages included
- Merge table cells downwards
- Meeting glossary, new transcription from the kept audio, warning when one voice dominates

### Fixed
- Outlook invitations, action owners, unsupported decisions, duplicated recordings

## [0.9.2] - 2026-12-18

**Better meeting notes, pictures and tables**

### Added
- Crop a picture, read its text
- Move, sort, filter and merge in tables
- Sound level meter, simulated meetings for testing

### Fixed
- Speakers, corrected figures, action owners and participants in meeting notes

## [0.9.1] - 2026-12-16

**Meetings that just work**

### Added
- One-click install of the meeting models

### Changed
- Calls and rooms detected, notes in the language of the meeting
- With a cloud AI, nothing is sent until you click

### Removed
- Structured notes and most meeting settings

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

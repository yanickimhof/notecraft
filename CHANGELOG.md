# Changelog

Notable changes by version, in the format of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A feature that was reworked over several versions is listed in the version where it reached its current form. The GitHub release notes are taken from this file.

## [Unreleased]

## [0.9.7] - 2027-01-01

**Publish a file on the web, and see everything that is online**

### Added
- Settings, Publishing, *Publish a file…*: one HTML, PDF, image, text, Markdown or CSV file (up to 25 MB) goes online with its own secret address
- Sidebar section *On the web*: published pages (green globe, right click to manage) and files (blue sheet: view online, copy link, update, rename in the sidebar only, open the local file, show in Finder, unpublish). A dot marks a file changed since it was sent

### Changed
- A published page shows a green globe in the page tree instead of a dot

### Fixed
- Encrypting a page that is published asks to unpublish it first
- A damaged list of publications is kept and the previous one used, instead of starting empty
- Unpublishing and updating report what could not be removed; an interrupted upload can be unpublished
- Typing `*`, `-`, `[]` and the other shortcuts at the start of any line works in a paragraph that holds several lines (imports, files written elsewhere): the line gets its own block
- A workspace folder that was moved or renamed keeps its publications
- A new version of the publishing Worker is installed at the next publication
- A published SVG drawing opened on its own can no longer run scripts

## [0.9.6] - 2026-12-22

**Security fixes for files that come from elsewhere, a choice of app icons**

### Added
- MCP server: assistants can read, search and set the tags of pages
- Settings, App icon (macOS): Standard, Minimal, Nordic, Paper or Seasonal for the Dock and Cmd+Tab

### Changed
- The app icon follows Apple's icon grid, so it is no longer larger than its neighbours

### Security
- Every path read from a file (an imported export, a page of the synced folder, a backup) stays inside its folder: absolute paths, `..` and symbolic links are refused. Imports, exports, e-mail, publishing, backups and the MCP server all use the same check
- Imports copy only the files of the export itself; hidden files are left out, links are not followed, and links that climb above a page with `..` are no longer followed. Exports with pictures in sub-folders, and Obsidian vaults with an attachments folder, import as before
- Pages, databases and attachments that are symbolic links in the notes folder are neither read nor written through
- Snapshot and backup files are handled only inside their own folder, whatever their manifest says, and restoring takes only regular files
- A file linked from a database cell opens only when it lies inside the notes folder
- The cost of opening an encrypted page or attachment, read from the file, is bounded
- Zip imports have one size budget shared with the zips they contain and a maximum compression ratio; a picture shown many times in a Word file is stored once

### Fixed
- A page left without a title no longer turns into "Untitled" after a restart
- In a synced folder, a file only touched by the sync tool no longer makes a conflicted copy, and typing in a database is no longer interrupted
- An answer from Claude cut by its length limit is reported, in meeting notes and in the AI panel, and Claude has more room to answer

## [0.9.5] - 2026-12-19

**Fixes, redirects checked by the network guard**

### Security
- The network guard also checks every redirect, so a server cannot send a request to a host the guard refuses
- Follow-up of the security audit: unsafe code is forbidden where none is used, a minimum Rust version is set, and dependencies are watched every week

### Fixed
- `/table` inserts a simple table again, the Windows build and tests pass, and the secret of a published page comes from the system random source on every platform

## [0.9.4] - 2026-12-19

**Merged cells in exports, sub-pages from database rows, stricter network guard**

### Added
- Merged cells keep their shape when a page is exported to Word, PDF, HTML or plain text
- `/page` in a database row creates a page under that database, linked from the row
- Every network request now goes through one guard that knows its purpose, so nothing can connect around the network lockdown
- The Windows port is part of the main line

### Fixed
- Various fixes and internal clean-ups, including a security audit of the code and its dependencies

## [0.9.3] - 2026-12-18

**Cleaner meeting notes, PDFs and merged cells**

### Added
- The text of a PDF can be read (right-click on the attachment): its text layer, or the recognised text of scanned pages
- Cells of a table can be merged downwards as well as sideways
- A page named "Glossary" (or "Glossaire") is read as the vocabulary of the meetings; a line may be written "Elio, Helio → Surelio"
- A recording can be transcribed again from its kept audio files, with a link next to "Rewrite the notes"
- The meeting diagnostic warns when one voice carries over 80 % of the speech

### Fixed
- Invitation lists from Outlook are read properly: roles, rooms and addresses are dropped, "Name, First name" is turned around, and the invited people head the participants
- An action keeps an owner only if that person speaks in the transcript, and the same fact is no longer repeated in several sections
- A decision or an action that the transcript does not support is marked with (?)
- A recording saved twice is counted once, and a failed recording no longer stops the others from being transcribed again
- The meeting block and its transcript are never removed when the notes are rewritten
- The custom vocabulary field is back in the settings, and the words of a title no longer use up its 30 names
- An unchanged sync copy of a page such as "Page 2.md" is removed silently

## [0.9.2] - 2026-12-18

**Better meeting notes, pictures and tables**

### Added
- The level meter of a recording is in decibels, so a voice a few metres away is visible
- A picture can be cropped: drag over the part to keep, the original file stays and the page uses the cut copy
- A picture has a Read text button: the text it contains is written below it, read on this Mac
- Rows and columns of a table can be moved by dragging their grip or column header, and the columns of a database table by dragging their header
- A table column has a menu: sort the rows (numbers as numbers), or show only the rows containing a text
- Cells of a table row can be merged (right-click on the selected cells) and split again
- Simulated meetings to test the transcription and the notes without a real meeting (see docs/meeting-simulation.md)

### Fixed
- People talking in the same room are less often merged into a single speaker
- Two runs on the same meeting give the same notes: the notes are written with a lower temperature
- A figure corrected during a meeting appears in its last form in the notes
- A task nobody took on stays in the list of actions, without an owner
- The owner of an action is the person who took it on, not the person who raised the problem
- A meeting action is left unassigned when nobody was named for it
- Invitation statuses such as "Accepted" or "Required" are no longer read as participants

## [0.9.1] - 2026-12-16

**Meetings that just work**

### Added
- One-click install of the models used for meetings

### Changed
- Better notes for long meetings with a local model
- A meeting held in French gets notes in French
- Calls and in-room meetings are detected automatically
- Settings show only the model in use. Switching a model off no longer deletes it
- With a cloud AI, meeting notes are written only when you click. Nothing is sent when a recording stops

### Removed
- Structured notes. Notes follow your template
- Most meeting settings, replaced by automatic defaults. Keeping the audio for 30 days can still be switched off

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

# Changelog

Format based on [Keep a Changelog](https://keepachangelog.com). Bug fixes are not itemised.

## 0.7.0 (2026-12-01)

### Added
- Meeting notes for long recordings with the local model: the transcript is cleaned, cut into overlapping parts, the decisions, actions, figures and questions are extracted part by part, then the notes are written from those extracts. Progress is shown as a step counter. Cloud engines keep a single pass.
- Checks against invented content: a decision or an action must rest on a quote from the transcript, unknown owners become "TBD", figures and names that are not in the source are marked with (?), and sections that only repeat the template are dropped.
- Your Whisper vocabulary (Settings, Meetings) is also used as a glossary when the notes are written, so names and jargon keep their spelling.
- The meeting date is read from the title ("27 Nov 2026", "30.11.2026", "2026-11-30"); when there is none, the model is told not to guess.
- One microphone in a meeting room: a new option tells the voices apart (Speaker 1, Speaker 2...) instead of labelling everything "Me".
- Every line of a transcript starts with the time it was said, for example [12:31]. Renaming speakers keeps the times, and decisions, actions and open points in the notes carry the time they come from.
- A notice when the microphone hears people but the Mac plays no sound (a call heard through the room, Teams muted): it suggests the microphone with "Tell the voices apart".
- A part of a long meeting that the model judges empty is asked about again more firmly, so that no stretch of the discussion is lost from the notes.
- The page text above the meeting block (agenda, attendees) is given to the model as context.

### Changed
- The local model gets a lower temperature for extraction and a cap on the length of each answer, which stops repetition loops.
- Empty sections ("none") are removed from the notes, and tasks outside the actions section become plain bullets.

## 0.6.0 (2026-11-27)

### Added
- Quick note from the menu bar icon: a small window that adds the text, with the date, to a page of your choice (Inbox by default, Settings). The page is pinned to the favourites the first time, and the confirmation opens it.
- AI proofreading of a page, with a short AI menu (Summarize, Improve, Proofread, Translate, Ask). The result is applied at once and Command Z undoes it; answers to questions stay in the panel. Transcripts, databases, images and code are never sent to the AI.
- A discreet notice in the sidebar when a newer version is available (can be switched off in Settings, About).
- Local AI shows its progress (seconds, part, characters) and no longer times out while the model is still writing.
- Network guard: one gatekeeper for every connection of the app, a network lockdown switch and an activity log. The local model stays on this Mac.
- Publish a page or a section on the web at a private link, with Preview, Update and Unpublish.
- Send a page by email: the default mail app opens with the title, and the formatted page is ready to paste.
- Flags of every country in the icon picker, with search. Apple colour emoji display in colour.
- The Apple emoji picker works in pages and tables (emoji key of the keyboard or Ctrl ⌘ Space).
- Grok as a fourth AI engine, next to Claude, ChatGPT and the local model.
- Meeting notes with one transcription template per kind of meeting; speakers told apart, renamed and merged.
- Page templates, a Templates section, and a one minute demo with a first launch assistant.
- Simple tables: select several cells and format them together (bold, colours, cell background).
- In a table, Shift and the arrows carry a selection over the neighbouring cells; Command Z undoes edits in a cell.
- Database tables: resizable columns, wrapped text, keyboard moves between cells, editable tag colours.
- Pasting from Outlook, Word or a web page keeps headings, lists, bold, links and tables.
- Actions on several selected lines, columns by dragging a line beside another, resizable images, today's date shortcut, cover gradients.
- A colour set on a callout now tints the whole box instead of a thin stripe on its left edge.
- Images get a bar on hover (alignment, size, caption, replace, delete); the caption is optional and lines up with the picture.
- Command click on a link opens it. Backups thinned like Time Machine. Foldable sidebar sections.

### Changed
- Smoother keyboard navigation: arrows, Shift and block selection behave the same way as in a text editor.
- Long pages stay smooth. Simpler page menu.

## 0.5.0 (2026-11-27)

### Added
- Publish a page or a section on the web at a private link, with Preview, Update and Unpublish. A green dot marks published pages, which cannot be trashed or deleted until unpublished.
- A one minute demo, a tour page and a first launch assistant (language, folder, AI and meetings); nothing is downloaded without a click.
- Grok as a fourth AI engine. Local models: suggested downloads with progress, and removal.
- Network guard: one gatekeeper for every connection, a lockdown switch, an activity log, and a lock that keeps the local model on this Mac.
- Templates section in the sidebar: page templates and meeting note templates (editable pages, chosen in the meeting block). Today's date with / date or Command Shift D.
- Actions on several selected lines, columns by dragging a line beside another, resizable images, cover gradients.
- Command A selects a line then the whole page; copying keeps bold, colours and links for a mail or Word.
- Database tables: resizable columns, wrapped text, keyboard moves between cells, editable status and tag options.
- Simple tables: typing, arrows, Tab and Shift Enter work as in a text editor.
- Pasting from Outlook, Word or a web page keeps headings, lists, bold, links and tables. Command click opens a link.
- Automatic backups thinned like Time Machine. Foldable sidebar sections.
- A database created by Claude (MCP) inside a page shows in that page.

### Changed
- Long pages stay smooth (blocks outside the window are not redrawn).
- Simpler page menu and sidebar. Presentation opens the page in the browser.
- Pasted links are never fetched when they point at this Mac or a private network.

### Security
- HTML export no longer writes links that run code. Colour changes and unusual pasted HTML can no longer damage text.

### Fixed
- Various bug fixes.

## 0.4.0 (2026-11-24)

### Added
- Dashboard view for databases and a graph of the links between pages.
- Meetings: speakers told apart and renamed, custom vocabulary.
- ChatGPT as a third AI engine.
- Import check to spot what an import broke.

### Changed
- Faster speech engine for meetings.

### Fixed
- Various bug fixes.

## 0.3.0 (2026-11-23)

### Added
- Import from Evernote, Obsidian, Bear, Joplin, Word, HTML and CSV.
- Tabs, presentation mode and reminders.
- Formula and rollup properties, chart and timeline views.
- Meetings can record what the Mac plays (Teams, Zoom, Meet).

### Fixed
- Various bug fixes.

## 0.2.0 (2026-11-23)

### Added
- Meeting notes with local transcription, note templates and microphone choice.

### Fixed
- Various bug fixes.

## 0.1.0 (2026-11-22)

First release: pages inside pages with a block editor, links and backlinks, databases with five views, search, attachments, import and export (Markdown, HTML, PDF, Word), private pages, automatic backups, page history, local AI (Ollama) or Claude, an assistant connection (MCP), light and dark appearance, English and French.

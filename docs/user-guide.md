# NøteCraft user guide

[Start](#start) · [Write](#write) · [Databases](#databases) · [Share and export](#share-and-export) · [AI](#ai-optional) · [Meetings](#meeting-notes) · [Safety and privacy](#safety-and-privacy) · [Shortcuts](#keyboard-shortcuts)

## Start

- A four step assistant opens the first time: language, folder, AI, meetings. Every step can be skipped.
- A new workspace opens on **Discover NøteCraft**, a tour with live examples. Delete it whenever you like.
- A one minute demo is available in Settings, About.
- **Create a second brain** (sidebar) adds a ready-made set of pages to organise your notes.

### Your folder

A workspace is a folder you choose. Each page is a Markdown file inside it.

- NøteCraft never syncs by itself. Put the folder in iCloud Drive, Dropbox or kDrive to use it on several Macs.
- If a page changes elsewhere while you edit it, both edits are merged. If the same block changed twice, your version is kept as a "conflicted copy".
- The workspace menu (top of the sidebar) switches, closes or moves a workspace to the Trash.
- Choose a dedicated folder, not your whole Documents folder.

## Write

- **Add anything** with `/`: headings, lists, to-dos, toggles, quotes, callouts, code, dividers, images, files, bookmarks, columns, tables, databases. Markdown shortcuts work too. `/table` gives a simple table; the database in table view is "Table view" just below it.
- **Organise**: pages inside pages, drag to reorder, favourites, tabs (⌘T), icons, covers, trash with restore.
- **Link** pages with `[[Page name]]`. The other page shows a backlink.
- **Format**: bold, italic, underline, strikethrough, code, links, text and background colours.
- **Several lines at once**: select them (⇧↓ or drag the handles), then turn into, colour, group, copy, move or delete.
- **Columns**: drag a line to the right edge of another.
- **Images**: hover to align, resize, caption, crop, read the text they contain, replace or delete. Drag the corner handle to resize freely.
- **Simple tables**: select cells to format them together. A click in a cell shows the format bar. The crosses delete a column or a row (⌘Z brings it back). **Link** or ⌘K adds a link. Drag the grip of a row or the header of a column to move it. The menu of a column sorts the rows or shows only those holding a text. Right-click selected cells of a row to merge them, and a merged cell to split it.
- **Emoji**: Ctrl ⌘ Space opens the Apple picker.
- **Templates**: pages in the **Templates** section can be pasted anywhere with `/` then Template. `{{date}}` becomes today's date.

### Also

- **Equations** (`/equation`), with a step by step solver.
- **Diagrams** (`/mermaid`): flowcharts, sequence, pie and state diagrams written as text.
- **Reminders**: set one from the page menu (•••). It fires while the app is open, or at the next launch.
- **Presentation** (⌥⌘P): the page opens full width in your browser. Press F for full screen.
- **Find**: ⌘P for any page, with full text search.

## Databases

- **Properties**: text (with formatting and links), number, select, multi-select, status, date, checkbox, link, email, phone, relation, person, files, unique ID, created and edited time, formula, rollup.
- **Views**: Table, Board, List, Calendar, Gallery, Chart, Timeline, Dashboard.
- **Filters, sorting, grouping and templates**. Every row is also a full page.

## Tasks

A task is a card, and a card is a page. **Today** (in the side bar) shows what is late and what is due, with the **Week** and **My boards** beside it.

- **Type it in plain words**, in English or French: `call the office tomorrow 2pm #work !1` sets the day, the hour, the label and the priority. `@board` picks the board, and words in quotes stay as written. What was understood is shown under the field before you press Enter.
- **Finish it** with the round mark, in Today, in the week, or on the corner of a card while the pointer is on it.
- **Undo** from the note at the bottom, or with ⌘Z, for a few seconds after a card was completed, dated, archived or trashed.
- **Open a card** to set its status, labels, priority, date, reminder, repetition, steps and files. **More** holds Duplicate, Save as template, Move to and Archive.
- **Templates**: a card saved as a template is offered under the field of a new card.
- **Several cards at once**: ⌘ click or X picks cards, ⇧ click picks a run in a column, then one choice applies to all of them.
- **Repeat**: choose a rhythm, or an interval under "Every". With "After completion", the next date is counted from the day you finish the card. A repeating card stays a single card: once completed it returns to the first list with its next date.
- **Duration**: pick one in the card, or put `~` in front in quick entry (`Write summary ~30m`). Today and Week add them up per day.
- **Board rules** (menu of the board view): tick all steps when a card is completed, and archive completed cards after a number of days. Both are off by default. Turning on archiving applies at once to cards completed before that delay.

### Reminders and calendar (macOS)

Both are off by default, in Settings.

- **Reminders when closed** installs a small background task that checks the last opened folder every minute; switching it off removes it. macOS may say that a background item was added.
- **Calendar in Today and Week** shows your events, read only, never saved. If access was refused, allow it in System Settings, Privacy & Security, Calendars.

### In and out

- **Capture from a phone**: turn it on in Settings and choose a folder in iCloud Drive or OneDrive. While NøteCraft is running, each new .txt or .md file saved there becomes a task and moves to a `done` subfolder. The first line is read like a task typed on Today, the following lines become the notes of the card.
- **Export calendar** (.ics), from a board, Today or Week: a copy taken at that moment. Locked cards are never included.
- **Import a board** from its JSON export, from the Import menu. The "Import report" page lists what was left out.

### Keys on a board

| Keys | Action |
|---|---|
| ↑ ↓ ← → | Go from card to card |
| ⇧ and an arrow | Move the card |
| Enter, E | Open the card |
| Space | Mark complete |
| N | New card in this list |
| T, M | Due today, tomorrow |
| 1 2 3, 0 | Priority, no priority |
| Esc | Let go of the card |
| ? | Show these keys |

## Share and export

All of these are in the page menu (•••).

### Export

| Format | Content |
|---|---|
| Markdown | A page, or the whole workspace |
| PDF, Word, HTML | A page or a database, with images and tables |
| Email | Your mail app opens with the title as subject. Paste the formatted page with ⌘V |

- A database shown in a page is exported as a table (its first view). Merged cells keep their shape in Word, PDF and HTML.
- **Include sub-pages** (switch in the Export menu) adds them to any format. It is off by default. Encrypted sub-pages are never included.
- PDF supports emoji and most alphabets, but not right to left layout.

### Import

From Evernote, Obsidian, Bear, Joplin, Word, HTML, CSV, Markdown (a zip, a file or a folder) and a board in JSON. Skipped items are listed in an "Import report" page.

### Publish on the web (optional)

- Publishes a page, or a page with its sub-pages, to a private, unguessable link on your own free Cloudflare account.
- **Preview** first, **Update** later, **Unpublish** to take it down (within a minute).
- A green dot marks published pages. Before one is trashed, archived, encrypted or deleted, NøteCraft asks you to unpublish it first.
- **Files:** Settings, Publishing, *Publish a file…* puts one file (up to 25 MB) online: self contained HTML, PDF, PNG, JPEG, GIF, WebP, SVG, or TXT, Markdown and CSV shown as plain text. The sidebar section *On the web* lists what is live: pages with a green globe (right click to manage), files with a blue sheet (click to view online, copy the link, update, rename in the sidebar only, open or reveal the local file, unpublish). A dot means the file changed since it was sent.
- Encrypted pages are never published. Links to unpublished pages stay plain text.
- One-time setup in Settings, Publishing: a Cloudflare API token with edit access to Workers Scripts and Workers KV Storage.

## AI (optional)

- **Engines**: Ollama on your Mac (nothing leaves it), or your own Claude, ChatGPT or Grok key. Choose in Settings.
- **Local models**: Settings, AI lists the models that suit the memory of this Mac (the list is updated from the project, without a new version). "Other model" downloads any model of the Ollama library by its name.
- **⌘J**: summarise, continue, improve, translate, proofread, or ask a question about the page.
- Changes are applied at once and **⌘Z undoes them**. Answers to questions stay in the panel. If figures or dates differ from the original, you check a draft first.
- Transcripts, databases, images and code are never sent to be rewritten.
- **Claude Desktop and Claude Code** can work on your notes through MCP (Settings, MCP server): read only, read and write, or with deletion, optionally limited to one page tree. They can also search pages by their tags and, with write access, set them.

## Meeting notes

1. Type `/meeting` and press **Record**. The models for meetings download once.
2. There is nothing to choose: French or English is detected on every sentence, and NoteCraft records your microphone and what the Mac plays (video calls, macOS 14.6 or later).
3. The transcript appears live, with the time of each line.
4. When you stop, a local model writes the notes from the transcript, following the selected template. With a cloud engine nothing is sent until you click to write the notes. The card says who wrote them (on this Mac or in the cloud) and offers to rewrite them with the other. Lines with a name, number or time not found in the transcript end with "(uncertain)".

**Speakers**
- They are told apart by their voices (**Speaker 1**, **Speaker 2**, and **Me** for your microphone), on your Mac. Similar voices or very short replies can be mixed up.
- When you record the microphone and system audio together, the microphone is told apart too: your own words are marked **Me**, people next to you get their own number, and what the microphone only heard from your speakers is left out. With the **Speaker model**, your voice is learnt from your calls (Settings, Meetings, **Your voice**, where you can also forget it).
- Meetings in a room are handled too: when people speak and the Mac plays nothing, the voices are told apart on the microphone.
- Voices are told apart by a neural model, installed with the other models for meetings.
- **Train your voice** (Settings, Meetings, Your voice, Train): read the six sentences shown, about 40 seconds, with your usual microphone. The microphone then tells you apart from the people next to you from the first meeting. Calls keep refining it.
- A voice detection model lets Whisper ignore silence and noise, which removes most invented sentences.
- By default NoteCraft records both your microphone and what the Mac plays (the call). macOS asks once for the system audio; the answer is remembered.
- **Names heard** under the speakers: when someone introduces themselves or is called by name, the name is suggested for that speaker; click it to rename them everywhere.
- When a voice that is not named yet speaks, the card asks who it is and offers the people expected. Click a speaker under the card to type the real name. Giving two speakers the same name merges them.

**The meeting card**
- One **Record** button. NoteCraft works out by itself whether the meeting is a call or people in a room around the Mac.
- While recording there is one bubble per person, lit while they speak. Click a bubble to name the voice: the name is applied to the whole transcript and the notes. Names are offered from what people say and from the participants listed.
- **Participants**: write a line `Participants: Julie, Marc` above the card, or drop a screenshot of the call window or the invitation on the dashed area of the card (or click it to choose a file). The names are read on this Mac, in the background, and nothing is sent. A new screenshot replaces the list. Click a name to rename or remove it, or use **+** to type one. Your own bubble lights up as soon as you speak.
- **Voice book** (on by default, Settings on the card): voices you named are remembered on this Mac, as numbers only, never as audio, and recognised in later meetings. Forget one person, or erase them all, in Settings, Meetings.
- A line under the card says whether the notes are written on this Mac or by a cloud engine. Audio, voices and names always stay on this Mac.
- **Settings** on the card: the microphone.

**Settings, Meetings**
- **Install**: shown only while a model for meetings is missing; one button fetches them.
- **Model for the notes**: shown only when more than one local model is installed.
- **Recognise voices**: on by default. Your voice and the people you named, each of whom can be forgotten.
- **Keep the audio of meetings for 30 days**: on by default.

**Search by meaning** (optional, in the settings, under AI): the quick finder also offers the notes closest in meaning to what you type, even when the words differ. It needs Ollama and an embedding model (0.6 to 1.2 GB), downloaded when you click. The vectors stay in the search index on your Mac.

**Diagnostic**: the link on the meeting card shows what really happened: settings, the speech engine and language of each piece, text thrown away, sound levels, and who wrote the notes. **Copy** it to send it, or **Show the audio and trace** to open the folder. The audio of each meeting is kept on your Mac for 30 days, outside your notes, to check it or transcribe it again; switch **Keep the audio of meetings** off in Settings, Meetings to stop this. **Transcribe again**, in the same window, runs the kept audio again, shows both transcripts side by side with simple measures (words per minute, language changes, repeated words, vocabulary found), and lets you replace the transcript if the new one is better; then write the notes again.

**Templates**: pages of the **Transcription templates** section. Their text is the instruction given to the AI. Add or edit them freely.

For calls, wear headphones when recording both sources. Only the transcript text is sent to a cloud engine, and only if you chose one.

## Safety and privacy

- **Private pages**: text, images and attached files are encrypted with your passphrase (••• menu, Protect), with their sub-pages if you wish. Titles and tags stay readable. They lock after 10 minutes without activity. A lost passphrase cannot be recovered.
  - A page created in, or moved into, an encrypted page is encrypted too. While the pages are locked, nothing can be added there.
  - An export made while the pages are unlocked is readable. Git history of the folder, if any, keeps earlier plain text.
  - Opening an encrypted file makes a temporary plain copy. What you save in the other application is encrypted again when you come back to the app. An unchanged copy is removed when the pages lock. Close the document before locking or quitting.
  - A change that could not be encrypted is never thrown away: the plain file is kept on this computer, outside your notes, and the app tells you where.
  - A file also used by a page that is not encrypted keeps a readable copy there; you are told before.
  - Database rows cannot be encrypted, so a database cannot be created in or moved into an encrypted page. Copies made earlier by Time Machine or a sync service are not changed.
- **Read-only lock** against accidental changes.
- **Automatic backups** and a **version history** for each page, kept outside your notes folder.
- **No account, no telemetry.** The app checks GitHub once per launch for a new version (can be switched off in Settings, About).
- Other connections happen only when you ask: AI engine, publishing, speech model download, link preview titles.
- A **lockdown switch** blocks every connection, and an activity log shows what was attempted.
- API keys and tokens are kept in the macOS Keychain.

## Everyday comfort

- Light and dark mode, English and French, zoom, VoiceOver labels.
- Application menus (macOS): settings, new page, search, import and export, sidebar, graph, full screen.
- Menu bar icon: open, new page, **quick note** (added with the date to your Inbox page), search, quit.
- A `notecraft` command line tool is described in the [technical guide](technical.md).

## Keyboard shortcuts

Also listed in Settings, Shortcuts.

| Keys | Action |
|---|---|
| ⌘P, ⌘K | Quick find (⌘K on a selection adds a link) |
| ⌘N | New page |
| ⌘\ | Show or hide the sidebar |
| ⌘[ ⌘] | Back, forward |
| ⌘T ⌘W | New tab, close tab |
| ⌃Tab ⌃⇧Tab | Next, previous tab |
| ⌥⌘P | Present the page |
| ⌘J | AI assistant |
| ⌘Z ⌘⇧Z | Undo, redo |
| ⌘B ⌘I ⌘U ⌘⇧S ⌘E | Bold, italic, underline, strikethrough, code |
| ⌘D | Duplicate block |
| ⌘⇧↑ ⌘⇧↓ | Move block |
| ⌘/ | Turn into |
| ⌘↵ | Check a to-do, open a toggle |
| Esc | Close a menu, or select the block |
| ⇧↑ ⇧↓ | Extend the selection, then select several blocks |
| ⌥← ⌥→ | Move by word |
| Tab ⇧Tab | Indent, outdent |
| ⇧↵ | Line break inside a block |
| ⌘= ⌘- ⌘0 | Zoom in, out, actual size |
| ⌘⇧L | Light or dark |
| ⌘, | Settings |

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

- **Add anything** with `/`: headings, lists, to-dos, toggles, quotes, callouts, code, dividers, images, files, bookmarks, columns, tables, databases. Markdown shortcuts work too.
- **Organise**: pages inside pages, drag to reorder, favourites, tabs (⌘T), icons, covers, trash with restore.
- **Link** pages with `[[Page name]]`. The other page shows a backlink.
- **Format**: bold, italic, underline, strikethrough, code, links, text and background colours.
- **Several lines at once**: select them (⇧↓ or drag the handles), then turn into, colour, group, copy, move or delete.
- **Columns**: drag a line to the right edge of another.
- **Images**: hover to align, resize, caption, replace or delete. Drag the corner handle to resize freely.
- **Simple tables**: select cells to format them together. A click in a cell shows the format bar. The crosses delete a column or a row (⌘Z brings it back). **Link** or ⌘K adds a link.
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

## Share and export

All of these are in the page menu (•••).

### Export

| Format | Content |
|---|---|
| Markdown | A page, or the whole workspace |
| PDF, Word, HTML | A page or a database, with images and tables |
| Email | Your mail app opens with the title as subject. Paste the formatted page with ⌘V |

- A database shown in a page is exported as a table (its first view).
- **Include sub-pages** (switch in the Export menu) adds them to any format. It is off by default. Encrypted sub-pages are never included.
- PDF supports emoji and most alphabets, but not right to left layout.

### Import

From Evernote, Obsidian, Bear, Joplin, Word, HTML, CSV and Markdown (a zip, a file or a folder). Skipped items are listed in an "Import report" page.

### Publish on the web (optional)

- Publishes a page, or a page with its sub-pages, to a private, unguessable link on your own free Cloudflare account.
- **Preview** first, **Update** later, **Unpublish** to take it down (within a minute).
- A green dot marks published pages. They must be unpublished before being trashed.
- Encrypted pages are never published. Links to unpublished pages stay plain text.
- One-time setup in Settings, Publishing: a Cloudflare API token with edit access to Workers Scripts and Workers KV Storage.

## AI (optional)

- **Engines**: Ollama on your Mac (nothing leaves it), or your own Claude, ChatGPT or Grok key. Choose in Settings.
- **Local models**: Settings, AI lists the models that suit the memory of this Mac (the list is updated from the project, without a new version). "Other model" downloads any model of the Ollama library by its name.
- **⌘J**: summarise, continue, improve, translate, proofread, or ask a question about the page.
- Changes are applied at once and **⌘Z undoes them**. Answers to questions stay in the panel. If figures or dates differ from the original, you check a draft first.
- Transcripts, databases, images and code are never sent to be rewritten.
- **Claude Desktop and Claude Code** can work on your notes through MCP (Settings, MCP server): read only, read and write, or with deletion, optionally limited to one page tree.

## Meeting notes

1. Type `/meeting` and press **Start recording**. The speech model downloads once (60 MB to 3.1 GB; the two full precision models give the most faithful transcripts).
2. Choose the language (by default French or English, checked on every sentence, so a meeting can change language), and what to record: **microphone**, **system audio** (video calls, macOS 14.6 or later), or both.
3. The transcript appears live, with the time of each line.
4. When you stop, your AI engine writes the notes from the transcript, following the selected template. The card says who wrote them (on this Mac or in the cloud) and offers to rewrite them with the other. Lines with a name, number or time not found in the transcript end with "(uncertain)". Notes by the AI can be switched off in Settings, Meetings.

**Speakers**
- They are told apart by their voices (**Speaker 1**, **Speaker 2**, and **Me** for your microphone), on your Mac. Similar voices or very short replies can be mixed up.
- When you record the microphone and system audio together, the microphone is told apart too: your own words are marked **Me**, people next to you get their own number, and what the microphone only heard from your speakers is left out. With the **Speaker model**, your voice is learnt from your calls (Settings, Meetings, **Your voice**, where you can also forget it).
- Meetings in a room are handled too: see the **Tell the voices apart** setting.
- With the optional **Speaker model** (27 MB) downloaded in the settings, voices are told apart by a neural model, which is much more reliable than the built-in method.
- **Train your voice** (Settings, Meetings, Your voice, Train): read the six sentences shown, about 40 seconds, with your usual microphone. The microphone then tells you apart from the people next to you from the first meeting. Calls keep refining it.
- **Voice detection** (Settings, Meetings): a 1 MB download. Whisper then ignores silence and noise, which removes most invented sentences. It can be switched off.
- By default NoteCraft records both your microphone and what the Mac plays (the call). macOS asks once for the system audio; the answer is remembered.
- **Names heard** under the speakers: when someone introduces themselves or is called by name, the name is suggested for that speaker; click it to rename them everywhere.
- When a voice that is not named yet speaks, the card asks who it is and offers the people expected. Click a speaker under the card to type the real name. Giving two speakers the same name merges them.

**The meeting card**
- One **Record** button. Beside it, choose how the meeting is held: **Automatic**, **Call** (video call with a headset), **Room**, or **Hybrid** (people in the room and on a call). Automatic finds out by itself; pick one if it is wrong. You can change it while recording.
- While recording there is one bubble per person, lit while they speak. Click a bubble to name the voice: the name is applied to the whole transcript and the notes. Names are offered from what people say and from the participants listed.
- **Participants**: write a line `Participants: Julie, Marc` above the card, or drop a screenshot of the call window or the invitation on the dashed area of the card (or click it to choose a file). The names are read on this Mac, in the background, and nothing is sent. A new screenshot replaces the list. Click a name to rename or remove it, or use **+** to type one. Your own bubble lights up as soon as you speak.
- **Voice book** (on by default, Settings on the card): voices you named are remembered on this Mac, as numbers only, never as audio, and recognised in later meetings. Forget one person, or erase them all, in Settings, Meetings.
- A line under the card says whether the notes are written on this Mac or by a cloud engine. Audio, voices and names always stay on this Mac.
- **Settings** on the card: language, microphone, the voice book, and writing the notes when you stop.

**Settings, Meetings**
- **Vocabulary**: names and jargon, so they are spelled right.
- **Structured notes** (off by default): the notes are written in one fixed layout (TL;DR, decisions, actions, summary, open points, flow of the meeting) after a second reading of the whole meeting. Duplicates are merged, what was settled during the meeting is dropped, each action goes to the person who committed to it, and times are checked against the transcript. Switch it off to follow your template as before.
- **Show times in the notes** (off by default), **No names in the notes** (on by default; only the owner of an action is named).
- **Glossary of the notes**: one term per line, or `misheard = right` to fix a recognition error. Terms that may be misheard are listed in a note at the top of the notes and never serve as the basis of a decision or an action.
- **Who is who**: one per line, for example `Speaker 1 = Antoine`. Without it, a name called just before a numbered voice answers is proposed as "Speaker 1 ≈ Antoine (to confirm)".
- **Model**: Base, Small or Large v3 Turbo (Whisper), or the full precision Large v3 Turbo and Large v3 for the most faithful transcripts (1.6 and 3.1 GB, 16 GB of memory or more).
- **Parakeet** (optional, about 670 MB): much faster, 25 languages; once downloaded it is used for French and English, and your vocabulary is put right after it. Compare it with Whisper on a real meeting with **Diagnostic**, **Transcribe again**.

**Search by meaning** (optional, settings next to the meeting options): the quick finder also offers the notes closest in meaning to what you type, even when the words differ. It needs Ollama and an embedding model (0.6 to 1.2 GB), downloaded when you click. The vectors stay in the search index on your Mac.

**Diagnostic**: the link on the meeting card shows what really happened: settings, the speech engine and language of each piece, text thrown away, sound levels, and who wrote the notes. **Copy** it to send it, or **Show the audio and trace** to open the folder. The audio of each meeting is kept on your Mac for 30 days, outside your notes, to check it or transcribe it again; switch **Keep the audio of meetings** off in Settings, Meetings to stop this. **Transcribe again**, in the same window, runs the kept audio through another engine, language or model, shows both transcripts side by side with simple measures (words per minute, language changes, repeated words, vocabulary found), and lets you replace the transcript if the new one is better; then write the notes again.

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

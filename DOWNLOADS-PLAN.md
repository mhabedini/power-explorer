# Download manager: plan

Built. What differs from this plan is under "State".

## What it is

A sixth app in the launcher, **Downloads**. It takes normal links, magnet links and `.torrent` files, and
keeps on downloading while its window is closed. What the players fetch while they play stands in the same
list, marked "From the player".

The players already have half of the engine: ranges of a file that are fetched in any order and never twice
(`web.rs`), torrents (`torrent.rs`), and pause and resume. The new app builds on these. There will not be a
second download engine beside them.

## Pages

One page with a list, and details below it for the chosen download. The design follows Windows 11 as the
rest of the program does: same colours, light and dark, English and Farsi.

**Left:** All, Downloading, Waiting, Finished, Uploading, With errors, From the player. Below them the kinds
of file: video, music, documents, programs, archives, other.

**Top:** Add (Ctrl+N), Resume, Pause, Delete, Pause all, a limit for the speed, search (Ctrl+F), settings.

**List:** name, size, progress with the percent written out, state in words, speed, time left. A click on a
heading sorts. Ctrl and Shift choose several, and the buttons then act on all of them. Dragging changes the
order in the queue.

**Bottom line:** speed down and up, how many run, free space on the drive.

Rules from the design check (ui-ux-pro-max), kept in all pages:

- A state is never told by colour alone: it has a word and an icon too.
- Numbers keep their width, so that rows do not tremble while speeds change. They change once a second.
- Long names end in dots, and the whole name shows when pointed at.
- Removing from the list can be undone. Deleting files from the drive asks first and names the file.
- An empty list says what to do and has the Add button.
- Everything works from the keyboard, with a visible frame on what is chosen.
- An error says what happened and what helps, with a button for it (Try again, New address, Other folder).

### Adding

Paste or drop one or many links, a magnet link or a `.torrent` file. The window looks up name and size before
anything is saved. It shows the folder with the free space, the kind, "Start now" or "Add to the queue".
For a torrent it shows the files as a tree with ticks. More: number of connections, name and password for the
site, a checksum to compare. If the link is in the list already it says so and offers to resume it.

### Details of a normal link

Overview, a map of the file with one bar for each connection and its speed, the speed of the last minutes, and
a log of what happened.

### Details of a torrent

| Tab | Shows |
|---|---|
| Overview | down, up, ratio, time left, people connected, folder, hash |
| Pieces | a map of all pieces: here, not here, not wanted. Pointed at: number and file |
| Peers | address, program, TCP or uTP, down, up, totals. By speed, and can be copied |
| Files | tree with ticks, progress of each file, Play for films and songs |
| Trackers | the addresses, add one, ask again |
| Speed | down and up over the last minutes |

## What it does

**Normal links:** up to 16 connections for each file. A connection that is done takes over half of the
slowest one's rest. Servers that allow only one get one. Resume after pause, lost network, restart or
power cut. It checks that the file on the server is still the same before it resumes. A new address can be
given to an old download when the link has run out. Streams (HLS) as in the player. Checksums (SHA-256,
SHA-1, MD5).

**Torrents:** magnet links and `.torrent` files, choice of files also while it runs, play while it downloads,
check the files again, create a torrent, extra trackers, limits, upload until a ratio or a time is reached.

**Queue:** how many run at once, order, start and stop at a time on chosen days, slower at chosen hours,
and at the end: nothing, sleep or shut down, with a minute to cancel.

**Catching links:** a small notice when a link to a file is copied (can be turned off), magnet links and
`.torrent` files opened by a click, and later a browser extension.

**From the player:** same list, with Play and "Keep as a file". One download is never fetched twice, even when
it plays and downloads at the same time.

## Settings

| Group | Settings (standard) |
|---|---|
| General | start with Windows (off), keep on in the tray (on), notice when done (on), watch copied links (on) |
| Folders | one folder (Downloads), one for each kind (off), one for unfinished files (off), ask each time (off) |
| Connections | connections per file (8, up to 16), downloads at once (3), proxy (none), tries (7) |
| Speed | limit down (none), limit up (none), other limits at chosen hours (off) |
| Torrents | port (any free one) or a fixed one, open the port in the router (off), DHT, local search and peer exchange (on), most peers (100 a torrent), list of blocked addresses (none), open magnet links and `.torrent` files with this program (asked once) |
| Uploading | while downloading (on, with the limit), afterwards until ratio 1.0 or 24 hours, whichever is first |
| Queue | days and hours (always), when all is done (nothing) |

## What it will not do

The torrent library (librqbit 9.1.0) sets these limits. They were looked up in its code:

- No high or low priority for a file: only wanted or not wanted.
- The speed limit of a single torrent can be set only when it is added. The limit for all can change any time.
- Which peer has which pieces, and what each tracker answered, are not told.
- No encrypted connections, no super seeding, no web seeds.
- Torrents of the new kind (v2) work only when they also hold the old kind (v1).

Films from YouTube and Instagram came later: see `SITES-PLAN.md`. Also not planned: files with copy protection, and FTP.

IDM's own trick of catching every download in the browser needs an extension. Links that work only while
signed in to a site need it too, because only the browser has the sign-in. Chrome and Edge install
extensions simply only from their stores, which needs a developer account in the user's name.

## Foundation

These come first, since the rest stands on them:

1. **One running program.** (Changed since: more windows can be open, but only the first one has the
   downloads. See PLAN.md.) A second start passes its link or file to the open window and ends. This is also
   the real cure for two windows writing over each other's lists, as with the error after the update.
2. **On while the window is closed.** An icon near the clock, with speeds, Pause all and Quit. It runs as the
   user. The Windows service is not fit for this: it has few rights, and cannot save into the user's folders.
3. **One list of downloads** for the new app and the players, written so that a power cut cannot spoil it.
   What the players saved so far is taken over.

## Kind to the drive

Bytes are gathered in memory and written in large pieces. On a hard disk fewer files are written at once.
Checking a torrent again reads all of it, so it happens only on request or when the files do not fit the
notes. Tests use small made-up files from this computer.

## Order of work

Each step ends with a setup that can be used.

1. Foundation: one program, icon near the clock, one list.
2. The app with normal links: list, Add, several connections, resume, errors, folders. The players' downloads
   are in the list.
3. Torrents: choice of files, all tabs, upload rules, magnet links and `.torrent` files opened by a click.
4. Queue, hours, limits, copied links, notices, all settings.
5. Browser extension for Chrome, Edge and Firefox, if wanted.

## State (2026-12-23)
Built: links (`src/media/web.rs`), torrents (`src/media/torrent.rs`), the list and queue (`src/downloads/`),
the icon near the clock (`src/tray.rs`), the page (`src/pages/downloads/`), the entries in Windows
(`src/install.rs`), and the extension for Chrome, Edge and Brave (`assets/browser/`, `src/browser.rs`).

Not there:
- Firefox, which only keeps extensions that Mozilla has signed.
- The stores of Chrome and Edge, which need a developer account of the user.
- What librqbit cannot do: priorities of files, which person has which piece, whether a tracker answers,
  encryption, super seeding, web seeds, and torrents of version 2 alone.

Never tried: a real torrent from the internet, and the extension inside a browser in daily use.

## Checks

Tests with servers on this computer: ones that break off, that allow one connection, that change the file,
that give no size. Torrents between two sessions on this computer. A kill in the middle of a download, and
then the file compared byte for byte. Pictures of all pages in both languages, light and dark, and in a small
window.

## Open choices

The plan goes with the first of each unless told otherwise:

- After a torrent is done: upload until ratio 1.0 or 24 hours. Or stop at once. Or go on until stopped.
- Closing the window: go on near the clock. Or stop all.
- Browser extension: as the last step. Or first. Or never.

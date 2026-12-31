# Power Explorer: the design

The program was called Windows Toolbox while most of this was written, and LapCheck before that.

One installed program that opens on a launcher of five apps: a check of a used Windows laptop, which
a buyer runs next to the seller to find out what is wrong with it before paying; a finder of big
files; a finder of repeated files; and a music player and a video player that remember where you
left off. The laptop check came first and still shapes
most of the design below.

## What shapes the design

| Constraint | Decision |
|---|---|
| It runs on someone else's laptop, often offline | One file holds the program, its setup and its service. No .NET, no WebView2, no VC++ runtime, no internet except for links and torrents the user opens |
| Jobs should go on while the window is closed | It is installed, with a Windows service. Everything is embedded, with a static CRT, so there is one file to install |
| The seller may not have the admin password | Only installing needs it; `--run` opens the program from the setup without. Starts without admin. Items that need it say so, with one button to restart elevated and keep results |
| Windows "N" editions lack Media Foundation | Camera code loads those DLLs at run time, so the app still starts |
| Fresh Windows may only have the basic display driver | UI renders through DirectX 12, which has a software fallback |
| Antivirus flags hardware-monitoring kernel drivers | No kernel driver. CPU temperature is shown only when Windows exposes it |
| The seller and the buyer may read Farsi | Second language with a right-to-left window, Farsi digits and a built-in font |

Stack: Rust, egui on wgpu (DirectX 12), and direct Win32/WMI calls.

## Interface

It looks and behaves like the Settings app of Windows 11: list at the side, cards, colour
icons, the accent colour of Windows, light and dark, and a top bar without a frame.

- **Two ways through.** The guided check is a row of steps: get ready, automatic checks, each
  check by hand, report. The list at the side opens any check at any time, also while the guide is on.
- **The program draws its own top bar**, but Windows does the moving, resizing and snapping. It
  asks which part of the window is which, and `frame.rs` answers.
- **Text is written in English and translated when drawn** (`i18n.rs`, `fa.rs`), so results follow
  a change of language. egui joins Farsi letters but does not order mixed lines, so `i18n.rs` does.

## Checks

**Automatic, on start**
1. Specs: model, serial, CPU, RAM sticks, GPU, panel, devices with driver errors
2. Battery: design against current capacity, cycle count, live drain
3. Drive health: NVMe health log and ATA SMART (wear, hours, bad sectors)
4. Ownership: company management, Autopilot, anti-theft agent, activation, TPM, Secure Boot

**By itself, after a click** (these make a sound or switch something on)
5. Wi-Fi and Bluetooth: real scans
6. Speakers and 7. Microphone: tones from each side, which the laptop's own microphone must hear.
   Refused when sound goes to a headset or monitor. The pages also allow a test by ear
8. Camera: a moving, lit picture. The page also has a live preview

A self-test that cannot be certain leaves the check open with the reason. It never guesses, and
never overrules what the buyer decided. After one that passed, the overview still asks the buyer to
listen and look, because a self-test cannot hear a rattle or see a blur.

**Hands on**
9. Screen: full-screen colours for dead pixels, bleed and banding; brightness sweep
10. Keyboard: every key by scan code, including Win and PrtSc; chatter detection
11. Touchpad: coverage, buttons, scrolling
12. Touchscreen: full-screen grid, finger count
13. Ports: detects which physical USB port was used, charger, external screen, new drives
14. Body: checklist for hinges, screws, swelling, BIOS password

**Under load**, also part of the automatic checks
15. Processor: all cores, every result verified, speed loss over time
16. Graphics: each GPU, verified compute and video memory patterns
17. Memory: patterns over most of the free RAM
18. Drive speed: sequential and random, plus a whole-drive read sample with admin

**Result**: a verdict with reasons, saved as a self-contained HTML report.

## Big and repeated files

A tool beside the checks, not a check itself: it has no verdict and does not count towards the
report. The buyer (or anyone) picks one drive, LapCheck lists its biggest files and the files
that are there more than once, and each can be shown in Explorer or moved to the Recycle Bin.

**Choosing the drive.** Cards for every fixed and removable drive that has a letter, with name,
file system, used and free space. Network and optical drives are left out.

**What to look for.** The biggest files and repeated ones, the biggest only, or repeated only. The
biggest only stops after the listing, so it opens no file at all.

**How to find repeated files.** Proof needs reading, and reading takes time, so the user picks the
balance. The page offers five ways, each with what it costs and what it can get wrong:

| Way | Reads | Can be wrong when |
|---|---|---|
| Name and size | Nothing: seconds | A copy has another name (missed), or two different files share both (paired) |
| Start and end | 4 to 8 KB of each file of the same size: minutes | Files differ only in the middle, like an edited video or disk image |
| Spot checks | Also 16 pieces of 64 KB spread over each file still alike | A small change falls between the pieces |
| Every byte | The whole of each file still alike | Never: a match is proof |
| Step by step | Name and size first, then a pause after each step | As the step reached |

Step by step shows what each step found and what the next one would read, with a rough time for this
kind of disk. The user can delete files at any pause, stop there, or go on. Each step works on what the
one before left alike (start and end goes back to every file of the same size, since name and size
misses renamed copies), so going on step by step costs about as much as choosing the surest way at once.
Each set carries how sure it is ("Likely, by name and size" up to "Exact copies"), and deleting files
of sets that are not proven says so in the question first.

**The search, cheapest work first** (`files/`):

| Stage | Work | Reads file contents? |
|---|---|---|
| 1. List | Folders read in parallel, 64 KB of entries per call (`FileIdBothDirectoryInfo`). Each entry has the size and the file ID, so no file is opened. The biggest files are kept in a heap of fixed size | No |
| 2. Same size | A file of a size nobody else has cannot have a copy. This removes most of them | No |
| 3. Same file | Hard links of one file share an ID from step 1. They take the room once, so they are not copies | No |
| 4. Start and end | A hash of the first and the last 4 KB. A spinning disk reads all heads in one sweep, then the tails of those still alike in a second | 4 to 8 KB per file |
| 5. Spot checks | When chosen: 16 pieces of 64 KB, the first at the start and the last at the end, in one hash. Files of 1 MB or less are read whole | 1 MB per file |
| 6. Every byte | When chosen: a 128-bit xxh3 hash of the whole file, for those still alike. Sets show on the page as each is confirmed | Only real candidates |

The C: drive of the development PC (NVMe, 2.97 million files, 895 GB) takes about 25 seconds. A USB hard
disk with 7,600 large files lists in 5 seconds and then reads at about 100 MB/s, its sequential speed.

**Gentle on the drive.**
- Nothing is written: no cache file, no index, no temporary file.
- Reads are in 1 MB blocks and bypass the Windows file cache (`FILE_FLAG_NO_BUFFERING`), so the scan
  does not push the owner's working files out of memory.
- Every opened file and folder gets low I/O priority, so Windows serves other programs first (a copy to the
  same drive goes ahead, and the search waits). The threads run below normal priority.
- Where Windows records the time of the last access, each opened file and folder is told not to, so
  neither listing nor reading causes metadata writes.
- Junctions and links are not followed. Cloud files that are not on the drive (OneDrive "online only")
  are skipped, because reading them would download them.
- Files of Windows and of programs (Windows, Program Files, ProgramData, AppData, system files) are
  listed among the big files, but cannot be deleted from here and are not compared.

**A spinning disk.** Its arm pays for every jump, so it is never sent back and forth:
- One reader, never several at once.
- Folders are listed in the order of their records in the file table (their ID without its reuse count),
  not depth first, so the arm sweeps the table instead of jumping around in it.
- Whether a disk spins is asked of Windows. Some USB cases do not pass that question on; then a disk
  without TRIM counts as spinning, because the careful way only costs an SSD time.
- Before any content is read, it asks where each file begins (`FSCTL_GET_RETRIEVAL_POINTERS`). It asks in
  the order of the file IDs, which is the order of the file table, and that table lies in one place.
- Every read after that goes in order of place on the disk, so the arm sweeps across it in one direction.
  The quick look reads the heads of all files in one sweep, then the tails of those still alike in a
  second sweep, so the arm never turns back in between.
- Spot checks and full reads go file after file in the same order, each file's pieces from start to end. A set shows up once its last file has been read, so
  on a hard disk most sets appear towards the end.

A USB hard disk of 1.4 TB with a million files (the development PC's F:): listing 17 s, finding where
9,500 same-size files lie 14 s, both sweeps of the quick look about 3 minutes. 395 GB of files were still
alike at both ends, which at the disk's 130 MB/s takes about 50 minutes to read and confirm.

**SSD and USB.** Several readers at once (up to 8; 2 on a USB stick), the sets with the most room first,
because an SSD is fastest with several requests at a time and has no arm to move.

**Choosing and deleting.** Each file has a tick box. "Choose extra copies" ticks every copy but the one with
the shortest path, which is listed first in its set. The bar at the bottom shows how many files and how
much room, and moves them all to the Recycle Bin as one action, after one question, so Explorer can undo
it. The last copy of a set can never be ticked. On a drive without a Recycle Bin, Windows asks once more.

## Launcher

The program opens on a launcher in the manner of Windows 11: cards on the plain ground of the
window, the accent colour and fonts of Windows, light and dark. At the top the laptop's name and
parts, as in the settings of Windows. Then a card for each app that shows what is going on in it, so
that most visits need no further click:

| Card | Shows | Does |
|---|---|---|
| Search field, above the cards | Its keys, or that it is new | Opens the bar, or the page that turns it on |
| Laptop check | One mark per check, in the colour of its result | Starts or continues the guided check |
| Big files | How full each drive is, red under 10 % free | Opens |
| Repeated files | The room that extra copies take, after a search | Opens |
| Music | Cover, title and progress on the colours of the cover | Previous, play, next |
| Video | A still of the film to go on with, and the time left | Continues it |

Under them, more films that were stopped half way. The drives are asked once when the launcher opens,
on a thread of their own, and nothing on them is read. Every app keeps its state while another is
open. The sidebar of checks belongs to the laptop check alone. The top bar has a back arrow and a
button to the launcher, and in Farsi keeps its order: the window buttons stay on the right.

## Setup

The setup is the program itself under a name with "setup" in it, so nothing else is needed to build
or ship it. Its window runs as the user. **Install** starts a second copy as administrator that does
the work and reports by its exit code which step failed and why, and a first installation that
fails is taken back.

- One file in Program Files, a shortcut in the Start menu for all users, and one on the desktop if asked.
- An entry in the list of installed apps, "Open with" for the types it plays, and the service.
- In "Open with" and on their files, the two players have a name and an icon of their own: the toolbox
  in the colour of the player, with a note or a play sign on it. They are kept in the exe beside the icon
  of the program, which stays the toolbox everywhere else.
- A running program is moved aside, not closed. Windows deletes the old file at the next start.
- Removing takes out exactly what was put in. Files that others put in the folder stay.
- Settings and the players' memory are per user in `%LOCALAPPDATA%\Windows Toolbox`, reports in Documents.

## Background service

One job: the names of files for the search, see `search.md`. It is off until a user turns it on. The
service runs as LocalSystem, because nothing less may read an NTFS drive's names, but gives up every
privilege except the two it needs. It takes no paths from anyone, writes only in its own folder, and is
started again after a crash.

The window asks it through a named pipe, one line of JSON each way. Only users at this computer may, none
of them may take the place of the service, and a client that hangs is dropped after a second. Before a
name is given out, Windows is asked whether that user may list its folder.

## Music and video players

Two apps on one engine: plays audio and video files, and remembers where the user was in each one.
Each has its own memory and library. Only one plays at a time: starting one pauses the other.

**Listening.** The cover, title and artist stand beside the queue and library, on a soft wash of the
cover's own colours. The controls lie along the bottom.

**Watching.** Nothing open: the film to go on with, large, and the others as a wall of stills. An open
video fills the window below the top bar, on black. The controls lie over the picture on a soft
shade and fade when the mouse rests, and subtitles move up to make room for them. The queue and library
open in a panel at the side (L). The time bar and the buttons keep their order in Farsi.

**Engine: FFmpeg 9.1**, so that nearly every file plays on every Windows, without extensions from the
Store. Media Foundation, which came first, depended on those and showed no subtitles inside a film.
Only the LGPL build is used, as separate DLLs that can be replaced, loaded by full path from the
folder of the program. Without them the player says so, and the rest of the program works. A file
is opened as a file only: one that points elsewhere gets nothing from the network.

- *Threads*, for each file: one reads, one decodes the picture, one the sound, and the sound
  card asks for its part. Reading ahead has a limit in seconds and in memory. No thread ever makes the window wait.
- *Picture*: decoded on the graphics card (D3D11VA), and on all cores where it cannot or fails half
  way. The planes go to a shader as they are, 8 to 16 bits deep, which turns them into colours,
  fits HDR to the screen, turns phone films upright and smooths interlaced ones.
- *Clock*: the sound leads and pictures are shown when it gets to them. Late ones are left out.
- *Speed*: the sound is stretched by overlapping alike pieces (WSOLA), so voices keep their pitch.
- *Jumps* go to the exact place: decoding starts at the key picture before it.
- *Incomplete files*, as from a download that stopped half way: the program reads the file for FFmpeg
  itself (`source.rs`) and notices long runs of zeros, which FFmpeg would search through for gigabytes. A
  jump into such a part goes back to where it was, and playing pauses in front of it, each with a message.
  A new jump also ends any wait for the drive. A Matroska film that lost its index, which is at its end,
  is searched by the times of its clusters (`places.rs`): 0.1 to 0.4 s on a hard disk instead of up to 14 s.
  What is missing is shown as grey dashes on the time bar (`gaps.rs`). Each film gets 24 small looks when it
  is opened, and only one that lacks something gets 512 more, from front to back, while nothing else is read.
- *Subtitles*: text is shown in the player's own style, and pictures (DVD, Blu-ray, DVB) where the
  disc has them, moved up to make room for the controls. The styles and positions of ASS are left out.
- *Thumbnails and tags*: first what Windows has stored, then FFmpeg, and last Windows is asked to make
  one, since that can take it seconds.

**One file to hand on.** The libraries are 125 MB. The setup carries them behind the program, compressed
together by Windows itself (LZMS), with a hash of each one. Installing puts them in `ffmpeg` beside the
program, and leaves those alone that are the same already. `--run` puts them among the temporary files,
and compares their hashes each time.

**Memory**, in one file per player in `%LOCALAPPDATA%\Windows Toolbox` (`music.json`, `video.json`):
- Each file is known by its size and a hash of its first and last 64 KB, the way the file search
  compares files. A file that was renamed or moved keeps its place; its path is only the quick way in.
- The position is noted in memory every 5 seconds and on pause, seek and a change of file. To spare
  the drive, the file is written at most once a minute while something plays, and when the program
  closes. It is written to a temporary name and then renamed, so a crash cannot leave it half written.
- Past 95 %, or in the last 30 seconds, a file counts as finished: it gets a tick, and the next time it
  starts from the beginning.
- Per file: audio track, subtitle file, subtitle delay, speed. For the player: volume, mute, shuffle,
  repeat.
- The session: the queue, the file playing, its position and the view, back as they were on the next start.
- The library: Continue watching (with progress), Recently played, folders the user adds, and playlists
  (M3U in and out). A file that is gone shows greyed; adding or opening its new folder finds it again
  by its hash.
- Clear history, and a switch to remember nothing.

**Playing.** Play and pause, a seek bar with the time, previous and next, volume and mute, speed from
0.5x to 2x with the pitch kept, full screen, drag and drop, open a file or a whole folder, audio track,
subtitles from SRT and WebVTT files beside the video (drawn by the program, with a delay setting),
A-B repeat, and a still of the current frame saved as PNG in Pictures\Windows Toolbox. Music shows its
cover, title, artist and album, read through the Windows property system. Files given on the command
line play at once, so the exe can be chosen in Windows' "Open with".

**Keys.** Space plays and pauses, left and right jump 5 seconds (with Ctrl 30), up and down change
the volume, F is full screen, Esc leaves it, M mutes, N and P go to the next and previous file,
[ and ] change the speed.

**Links and torrents** (`links.rs`, `web.rs`, `torrent.rs`, `join.rs`). Everything that arrives is written to
the disk and played from there, so a jump back costs nothing and the user has the file in the end.
- FFmpeg never opens an address itself. It reads through a `Body`: a file, a download or a torrent. A read
  waits at most 100 ms at a time, so that a jump or closing ends it.
- A download is a sparse `.part` file with a list of the stretches that are here. One connection fetches
  from where the player reads, and then what is missing. It is asked for anew, with growing pauses, when
  the connection is lost. The same file under a changed link is known by its size and tag.
- Sites without ranges are fetched from the start. Without a size there is no end: only played.
- HLS and DASH: the pieces go through a folder that the player shares with a second reader, which joins
  the best picture and sound into one MKV without encoding, after the player has enough.
- Torrents: librqbit, with no listening port, no search of the local network, 100 KB/s up, and a folder of
  its own for each torrent. It rests when no film of it is open. The file has its final name from the start.
- A stream may not reach files of this computer, and torrents may not write outside their folder.
- When the network is slower than the film, the clock stops until 2.5 seconds are there again.
- A paused download fetches nothing, whoever has it open. `links::pause_flag` is looked at by the fetcher,
  the pieces of a stream and the torrent. The list of paused ones is `paused.json` beside the links.
- eframe is built without its clipboard. `frame.rs` notes the keys to paste, `App::raw_input_hook` reads the
  clipboard of Windows, and `App::output_hook` writes what is copied.
- After a start, the last link is under Continue but is not opened by itself.
- Pictures above the time bar are made ahead by a second reader with low processor priority, on the graphics
  card where it can: 30 from all over the film after two seconds, and 240 once the pointer was on the bar.
  Until the exact one is there the nearest shows. Each round goes from front to back, and rests as long as
  it worked. Without an index in the film it takes the first picture it meets near the place (`about`).
  Of a download it reads only what is here (`links::peek`).

## Download manager

Planned in [downloads.md](downloads.md), and built.

- As many windows as wanted, each a program of its own. The first (`tray::begin`) has the downloads, links
  and torrents, the icon near the clock and the clipboard. The others are guests: their stores are read only,
  and what needs the first is handed to it with `WM_COPYDATA` (`tray::may`). When the first has ended, the
  first guest that needs its things takes its place.
- A start with nothing opens a new window, or brings the first back when it is hidden. A file goes to the
  first when nothing plays there, and a song also where music plays (`tray::takes`).
- The players' memory is one file for all windows. Each save takes in what others wrote (`Memory::join`).
- While the window is hidden eframe calls only `App::logic`, so the downloads never depend on a page.
- librqbit writes down which pieces are here only every 16 MB, so `torrent.rs` does it at every rest.
- The extension (`assets/browser/`, `browser.rs`) speaks to the program by native messaging: the browser
  starts the exe for each message. Its name is fixed by the key in the manifest. It is taken for links
  only, never for paths. What the program starts must not inherit the browser's pipes.
- The menu of the extension tells what became of the last download, and why one stayed in the browser: too
  small, made by the page itself, another extension, or no answer. Without that it looks broken.
- Firefox has the same `background.js` with a manifest of its own (`firefox.json`) and its own entry in the
  registry. It cannot hold a download until its name is known, so it is taken over 0.3 seconds after it began.
  Tried with the Firefox of the Microsoft Store: what it starts runs outside of its package, so there is one list.

## YouTube and Instagram

Planned in [sites.md](sites.md), and built (`src/media/sites/`): our own code, without a helper
program and without any account.

The extension notes what a page loads (`noteMedia` in `background.js`: films, sounds and lists of pieces, by their kind; pieces themselves are left
out), only in the memory of the browser. A click in the menu sends what was clicked and what was found to `--catch` (`catch.rs`), a window of its own. It
gets the list through its input, since there may be cookies in it, looks at each link, and gives the choice to the first window (`Ask::Fetch`),
which it starts if need be. The pieces of a stream are asked for with the page, browser and cookies of its list, the cookies only at the same host
(`web::access_of`). Copy protection is told and left alone.

How far a stream has come is counted by its pieces that are here (`Saved::stream_share`), as the joining waits while the player needs the line.

## Watch Together

Planned in [watch-together.md](watch-together.md), and built: `src/together/` is the room without any window (`keys`, `pipe`, `room` and `dht` know
neither sockets nor the clock, so the tests run them over a made-up network), and `src/pages/player/together.rs` the panel and what keeps the
player in step. Two copies can be tried without a key press: with `TOOLBOX_ROOM` set, a copy started with `--apart` does what stands in its file
`do.txt`, and writes what it sees to `room.json`. Such copies stay on this computer.

The apps for phones and Macs are one Flutter project in `apps/watch_together/`, which keeps to the same rules with the same tests.

## Letters of other languages

The fonts for Japanese, Chinese, Korean, Hindi, Thai and others are large, so each is taken from Windows only when a text needs it (`ui::need`), and shared
with other programs in memory.

## Files and tabs

Planned in [explorer.md](explorer.md), and built (`src/explorer/`, `src/pages/explorer/`, `src/app/tabs.rs`).

## The Island

Planned in [island.md](island.md), and built (`src/island/`). `media/keys.rs` tells Windows what our
players play, which also makes the media keys of the keyboard work for them.

## Wallpapers

Planned in [wallpapers.md](wallpapers.md), and built (`src/wallpaper/`).

## How loud the players are

`loud.rs`, on the way to the speakers: the mean of the last 10 seconds is lifted to -16 dB, at most by
12 dB, and silence is left alone. A limiter that sees the peaks of the same buffer holds everything below
the top. Measured on a film in 5.1: voices at -28.6 dB leave with -18 dB.

## Out of scope
- Booting outside Windows, so RAM in use by Windows itself cannot be tested
- Fan speed and per-core temperature, which need a signed kernel driver

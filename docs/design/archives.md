# Archives: plan

What differs from this plan once it is built stands under "State".

## What it is

An app in the launcher, **Archives**. It opens, unpacks, makes, changes, tests and mends archives, so that
WinRAR is not needed any more. An archive is shown like a folder.

## The engine

**7-Zip's own library, `7z.dll` 26.06**, unchanged, in a folder beside the program (`7zip/`).

| Question | Answer |
|---|---|
| May it be shipped? | Yes. LGPL 2.1 or later as a separate file, with its licence text beside it. Parts are BSD 2 and BSD 3, whose notices are in the same text |
| Is there a condition for RAR? | Yes. The code that opens RAR comes from unRAR and **may not be used to develop a RAR (WinRAR) compatible archiver**. So this program only opens RAR with it |
| What does it open? | 7z, RAR 4 and 5, ZIP, ZIPX, TAR, GZ, BZ2, XZ, ZST, LZMA, Z, CAB, ISO, UDF, WIM, ARJ, LZH, CPIO, DEB, RPM, DMG, VHD, VHDX, VMDK, NTFS, FAT, EXT, SquashFS, MSI, CHM, NSIS and more |
| What does it make? | 7z, ZIP, TAR, GZ, BZ2, XZ, WIM |
| What is missing? | Making ZST, and LZ4 and Brotli. Three small Rust libraries do these: `zstd`, `lz4_flex`, `brotli-decompressor` |
| Why not a fork that knows them all? | It follows 7-Zip months later, also with the fixes for security holes |
| How big is it? | 1.9 MB, and 0.2 MB for the start of archives that unpack themselves |

**RAR is made only by WinRAR itself**, through its `Rar.exe`, and only offered when WinRAR is installed.

**It works in a process of its own.** An archive comes from strangers, and a library that reads some fifty
formats will have holes. Each job runs in a second copy of the program without a window. If an archive brings it
down, the job fails and the window, the downloads and the players go on. Passwords go to it through a pipe and
never stand in a command line.

## What it does

**Opening.** The kind is found by what is in the file; the name only helps where the content says nothing.
Layers are looked through: a `.tar.gz`, `.deb`, `.rpm` or `.dmg` shows its files, not the layer in between, and
nothing is written to the drive for that. Of archives in several parts any part may be opened. Programs that
unpack themselves are opened like archives and never run.

**Making.** 7z (LZMA2, LZMA, PPMd, BZip2), ZIP (Deflate, Deflate64, BZip2, LZMA, AES-256), TAR, GZ, BZ2, XZ, ZST
and WIM. Of GZ, BZ2, XZ and ZST several files become a `.tar` inside. Level, dictionary, solid, threads,
password, hidden names, parts, self-extracting EXE, comment. Presets: Normal, Smallest, Fastest, For everyone
(ZIP), With a password; and own ones. What a format cannot do is not offered, with a word on why.

**Changing.** Add, delete, rename and replace in 7z, ZIP, TAR and WIM, and in `.tar.gz` and the like. In RAR
through WinRAR.

**The rest.** Test, repair, convert, checksums, search, sort, preview, open one file, drag in and out, several
archives at once, a password found among the saved ones.

**Repair** saves what can still be read into a new archive and names what is lost. A RAR with a recovery record
is mended by WinRAR when it is there. A ZIP whose list is gone is read file by file.

**Queue.** One archive after another, or up to four at once. Progress, speed, time left, pause, cancel. In the
Island all of it is one entry.

## Safety

- **Never outside the chosen folder.** `..`, drives, names of devices (`CON`, `NUL`), streams (`a:b`) and dots at
  the end are taken out of names. Links are never made: a link to a file inside the folder becomes a copy of that
  file, and one that leads outside is left out and named. No folder on the way may itself be a link.
- **Archives that grow enormously.** It asks before more than 1 GB comes from less than a hundredth of that, more
  files than 200,000, or more than the drive has room for. It counts what is really written, as an archive can lie.
- **From the internet.** The mark goes from the archive to every file that comes out of it.
- **The old archive is never lost.** A change is written to a new file beside it, which is opened and compared
  first. Only then do they change places, and the old one goes to the Recycle Bin.
- **Nothing is overwritten unasked.** Replace, skip or keep both, for one file or for all. A new file takes the
  place of an old one only when it is whole.
- **Deleting is the Recycle Bin**, for archives after unpacking and files after packing.
- **Names that pretend.** Signs that turn the direction of writing (`gpj.exe`) are taken out.
- A program out of an archive is not started without a question.
- Passwords that are saved are sealed by Windows for this user.

## In Windows

- **Right-click menu**, only if turned on: Extract here, Extract to a folder of its own, Open, Add to archive,
  Add to ZIP. For Windows 11's own short menu Windows wants a package, which it takes unsigned only from an
  administrator, so turning it on asks once. Without that it is under "Show more options".
- **Kinds of files**, only if turned on. Which program opens them stays the choice of the user in Windows.
- **Command line:** `--extract`, `--extract-here`, `--extract-to`, `--pack-files`, `--test-archive`.
- **Downloads** can unpack what is finished (off by default).

## What it will not do

- Make RAR with code of its own. The licence forbids it.
- Make archives in formats that are only opened (CAB, ISO, ARJ, …).
- Compress WIM. The engine stores files in it as they are.
- Write a comment into a 7z. The format has no place that others read.
- Break passwords. It only tries the ones that were saved.

## Order of work

1. The engine: open, list, unpack, test, make, change; each compared with 7-Zip's own program.
2. Safety and the queue.
3. The page, the window for making, the questions, settings.
4. Island, right-click menu, kinds of files, command line, Downloads.
5. Farsi, README, setup, pictures in both languages, light and dark.

## State (2026-12-27)

Everything above is built. What was tried, and how:

- **By tests, compared with 7-Zip 26.06 and WinRAR 7.23:** all kinds that can be made; parts, passwords, hidden names,
  changes, converting, repairing; opening RAR 4 and 5, LZH, DEB, CPIO, ISO, CAB, LZ4 and LZMA; names and links that lead
  out of the folder, archives that become enormous, the mark of the internet, overwriting, the queue.
- **By hand:** a program that unpacks itself; the command line; the entries of the Windows 11 menu, through a test package that was registered as a developer and removed again.
- **The small window** for work from Explorer (`src/pages/archives/small.rs`), each one a program of its own: with real files, long
  and short work, five starts at once, closing half-way, results and questions, and started by an entry of the menu.
- **By pictures:** the page, its windows, the work and the settings, in English and Farsi, light and dark; the Island.

Not tried yet:

- **The Windows 11 menu as a user gets it:** adding the unsigned package as administrator. When Windows refuses it, the
  entries go under "Show more options".
- **With the mouse:** dragging files out to Explorer.
- **Archives of these kinds**, for want of samples: ARJ, RPM, DMG, VHD, ZIPX, Brotli, and RAR 4 with a password. The engine
  (for Brotli its crate) opens them.
- **A real download that is unpacked by itself.** Finding the archives of a download and leaving out unfinished ones is tested.

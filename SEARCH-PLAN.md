# Instant search

A bar that opens over anything with one shortcut, finds any file or app by name while you type, and
acts on it without the mouse. It is built. What was
measured stands below; the first read of real drives has not been timed yet.

## What it must feel like

| Moment | Goal | Measured on this computer |
|---|---|---|
| Shortcut pressed to bar on screen | under 50 ms | 3 to 31 ms |
| Key pressed to results found | under 16 ms | 2 to 8 ms in a million made-up names |
| A new or renamed file can be found | within 2 seconds | not yet, needs the installed service |
| Processor while it is closed | close to 0% | 0.00 to 0.02 s in 6 s |
| Memory for a million files | under 100 MB | 58 MB in the service |
| Memory of the waiting bar | small | about 160 MB, most of it for the graphics driver |

## What was measured before planning (12/24, on this computer)

- A million made-up names (21 MB of text) searched in memory, with the best 20 picked: 0.6 to 2.0 ms.
- An ordinary user may ask Windows which files changed on NTFS drives C: and D:, but gets the records
  **without names**. Reading them with names, or reading a drive's file table, was refused (error 5).

## How it is fast

1. **The list of names lives in memory.** A key press never touches a disk.
2. **First fill:** the file table of an NTFS drive is read once, in order, rather than folder by folder.
   This needs administrator rights, so the service does it. Other drives (exFAT, FAT32) are walked once.
3. **Afterwards only changes are read,** from the journal that Windows keeps anyway. When the journal no
   longer reaches back far enough, that drive is read again once.
4. **The list is saved** when it changed enough and at shutdown, so a restart does not read drives again.
5. **The bar's window is made once and kept hidden,** so the shortcut only shows it.

## Rights and privacy

- The service runs as LocalSystem, as LocalService may not open a drive. It gives up all privileges but
  two. That part stays small: it reads names and changes, nothing else, and takes no paths.
- On a computer with several users, names in another user's folders are private. Before a result is
  shown, the program checks **as the user** that it may be seen; what may not be seen is left out.
- What is typed stays on the computer. The web is only asked when the user picks "Search the web".

## What it finds

- Files and folders on all fixed drives, apps from the Start menu, and apps of Windows Toolbox.
- Sums and units, worked out here.
- Actions: shut down, sleep, dark mode, recycle bin. Those that lose something ask first.
- Later: money (needs rates from the internet, shown with their date), and text inside files.

## The order of results

1. How the name matches: from its start, then from the start of a word, then anywhere. Words may be
   typed in any order.
2. What the user opened before, more so when it was often or lately, and for the same letters.
3. Apps before files. System and program folders last.
4. Farsi and Arabic forms of the same letter count as one (ی/ي, ک/ك), and so do Farsi and English digits.

A result under the selection does not move when later ones arrive.

## How it looks

From ui-ux-pro-max: results while typing, no dead ends, no flashing spinner, everything by keyboard with a
visible selection, never by colour alone, no decorative motion, contrast of at least 4.5:1. Its colours and
fonts were for a website and were left out: the bar keeps the look of Windows 11.

- One field and one column, in the upper third of the screen that has the mouse. Acrylic behind, corners
  and accent colour of Windows, light and dark, and mirrored in Farsi.
- Empty: recent files and apps. No match: says so and offers the web.
- The selection has a fill **and** a bar at its side. Matched letters are heavier **and** coloured.
- Long names end in "…"; the full path shows for the selected one.
- It is there at once, without a fade, and closes at once.
- The foot shows the keys for the selected result: Enter opens or plays, Ctrl+Enter shows the folder,
  Ctrl+C copies the path, Ctrl+K has more, Esc closes.

## Shortcut

Alt+Space opens the window menu in Windows today, and other launchers use it as well. It is suggested, and
can be changed. When another program holds it, the app says so and offers another.

It offers Alt+Space, Ctrl+Space and Ctrl+Shift+Space. Ctrl+Alt+Space belongs to the Claude app.

## Parts

| File in `src/search` | What it does |
|---|---|
| `journal.rs`, `folder.rs` | Names and changes, from the file table and journal, or by walking a drive that has none |
| `names.rs`, `text.rs` | The names in memory, how they match, how they are saved |
| `keeper.rs` | The service's side: all drives, and who may see what |
| `sums.rs`, `things.rs` | Sums and units; apps, icons, actions, and what was opened before |
| `bar/list.rs`, `bar/window.rs` | The order of results; the window and its keys |

## Still open

- Reading real drives needs the installed service, so it was only tested on made-up records and a small
  folder. When a drive cannot be read, the Search page shows the number that Windows gave.
- Money, and text inside files.

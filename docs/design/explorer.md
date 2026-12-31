# The file explorer

Windows Toolbox opens with a file explorer. Every app of the toolbox opens in a tab beside the folders.

## The window

- **Tabs** stand in the top bar: a folder, or one of the apps. An app is open in one tab only, since there is
  one player and one list of downloads. An app that is opened from a folder gets a tab of its own, so the folder
  stays. `Ctrl+T`, `Ctrl+W`, `Ctrl+Tab`, `Ctrl+1` to `Ctrl+9`, the middle mouse button.
- **Back and forward** stand left of the tabs. They belong to the tab.
- **A folder** has, from above: up, refresh, the way (each folder can be clicked, or typed as text) and the search;
  the buttons for what is chosen; then the side, the list and the preview; and below how many are chosen.
- **The side**: Home, the pinned folders (those of Windows itself), the drives with their folders as a tree, the
  Recycle Bin, the network, and the apps.
- **Home**: the folders of the user, the drives and how full they are, the apps, and what was opened last.
- **The list**: details, a plain list, or pictures from small to large. Sorted and grouped by name, date, kind or size.
  How a folder is shown is kept for that folder. A folder of pictures shows pictures by itself.

The colours, letters and buttons are those of the other apps (`ui.rs`, `fluent.rs`). Everything that can be dragged can
also be done with a menu or with keys.

## What Windows does and what we do

Windows does all the work on files (`IFileOperation`), with its own window for progress, questions about files of
the same name, permissions and the Recycle Bin. We note what was done, so that `Ctrl+Z` can take it back.

The right-click menu is ours at the top, in the look of Windows 11. Below stand the entries of the other programs,
which are read from the menu of Windows (`IContextMenu`) and run there. "Show more options" opens the menu of Windows
itself, with everything in it.

Folders are read with the plain file functions. Places that are no folders of a drive, such as the Recycle Bin, the network or
a phone, are read through the shell of Windows.

## In the place of Explorer

Off at first. When it is turned on, these are entered for this user only, and taken away when it is turned off or the
program is removed:

- `Classes\Directory\shell` and `Classes\Drive\shell`: folders and drives that are opened anywhere, also on the desktop.
- `Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow`: `Win+E` and the button in the taskbar.

What stays with Windows, as no program can take it: the desktop, the taskbar, the windows to open and save a
file in other programs, and programs that start `explorer.exe` themselves or ask Explorer to show a file.

## Where it is

- `src/explorer/`: no window. `place` (what is shown), `list` (reading, sorting, finding), `work` (copy, move, delete,
  undo), `clip` (cut, copy, paste), `menu` (the menu of Windows), `hand` (a thread for the shell), `pins`,
  `drag`, `pictures` (icons and small pictures), `stand_in` (the place of Explorer), `settings`.
- `src/pages/explorer/`: what is seen: `mod` (one folder tab), `view` (the list), `side`, `home`, `bars`, `menus`, `preview`.
- `src/app/tabs.rs`: the tabs of the window.

## Tests

With small made-up files in folders of their own. The registry only in a corner of its own. The user's pins and folders are not
changed.

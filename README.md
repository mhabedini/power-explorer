# Power Explorer

One program instead of a folder of separate tools, installed once for everyone who uses the
computer. It uses the internet only for the links and torrents
you download or play. In English and Farsi, light and dark. It is a file explorer with tabs, and
the other apps open in tabs beside the folders (films can be watched together with friends, see below):

- **Files**: folders, drives, copy and move with undo, and the right-click menu of Windows. It can take the
  place of File Explorer.
- **Search**: any file or app by its name, from anywhere in Windows, with Alt+Space.
- **Island**: a small live bar at the top of the screen, with the song, downloads, a timer and the battery.
- **Wallpapers**: free pictures from the internet for the desktop, also a new one every day.
- **Laptop check**, for a used Windows laptop before you pay for it.
- **Big files**: the biggest files on a drive you choose.
- **Repeated files**: files that are on a drive more than once.
- **Music player** and **Video player**, which remember where you left off.
- **Downloads**: a download manager for links, magnet links and torrents.
- **Viewer**: photos, drawings and icons of nearly every kind, also from phones and cameras, PDFs, Office files, books, comics, web pages, mails, fonts, 3D models, databases, texts, code and tables.
- **Archives**: opens RAR, 7z, ZIP and many more, and packs files. It takes the place of WinRAR.

Each app keeps its place while you use another: a search goes on, and music keeps playing. Closing the
tab of a player stops its music. **All apps** on Home shows what each one is doing: the marks of the checks,
how full your drives are, the song playing with its buttons, and the videos you stopped half way.

## Install it

1. Run `dist\PowerExplorerSetup.exe`. The file is not signed, so Windows may say "Windows protected
   your PC". Choose **More info**, then **Run anyway**.
2. Press **Install**. Windows asks for an administrator's permission.
3. Open **Power Explorer** from the Start menu.

It goes into `C:\Program Files\Windows Toolbox`. The setup also adds its players to **Open with**, as
**Power Music Player** and **Power Video Player**, each with an icon of its own (what opens your
files by default stays your choice in the settings of Windows), offers **Power Downloads** for magnet
links and torrent files, and installs a background service. The **Viewer** and **Archives** are added to **Open with** when you turn that on in the settings. To update, run a newer setup. The program was called **Windows Toolbox** before. The setup puts Power Explorer in its place, with your settings, playlists and choices.
Its folder, the program file `WindowsToolbox.exe` and `%LOCALAPPDATA%\Windows Toolbox` keep the old name, so that nothing is lost.
To remove it, use **Installed apps** in the settings
of Windows; it asks whether your settings and history should go too.

The **background service** starts with Windows and runs while the window is closed. It keeps the names
of files for the search, once that is turned on, and otherwise only waits. Settings shows whether it is
running.

## Check a laptop

1. Install Power Explorer on the laptop, as above.
2. Open **Laptop check** and press **Start** next to **Guided check**, or **Start the guided check** on
   Home. It tells you what to prepare, runs the automatic checks, and then leads you through
   everything that needs your eyes, ears and hands.
3. At the last step, save the report. It goes into `Power Explorer Reports` in Documents.
4. Remove the program again if the laptop is not yours.

If the seller has no administrator password, start the setup with a word after its name, and the
program opens without being installed: `PowerExplorerSetup.exe --run`.

The verdict is one of: good to buy, negotiate, walk away, or not finished.

You can also skip the guide: every check is in the list at the side of the laptop check, and **Only the automatic
checks** on the overview runs those 12 alone. The speakers, microphone, camera and Wi-Fi can
always be tried by hand afterwards. The overview lists the ones you have not tried yet, and
what you decide there counts over the automatic result.

## Files

The program opens at **Home**: the apps, your folders, the drives, and the files you opened last. At the side are your
pinned folders (the same as in File Explorer), the drives as a tree, the Recycle Bin and the apps.

**Tabs.** `Ctrl+T` opens one, `Ctrl+W` or the middle button of the mouse closes it, `Ctrl+Shift+T` brings a closed folder
back, and `Ctrl+Tab` or `Ctrl+1` to `Ctrl+9` go from one to another. Click a folder with the middle button for a tab of
its own. Tabs can be dragged to another place. Files that you hold over a tab open it, and can be let go there.

**Files.** Copy, cut, paste, drag, rename, delete and new folders work as in File Explorer, and with its files and
those of other programs. Windows does the work, with its own windows for progress and questions. `Ctrl+Z` takes back the
last one, also a delete. When you rename several, they get numbers.

**The right-click menu** has the entries of all your programs in it, and `Shift+F10` shows the one that Windows draws itself.

**Columns.** With details, each column keeps its own width: drag its far edge, or click it twice to fit what is in it. A click on a name sorts, and an arrow shows by what and which way. The **+** behind the last
one, or the right button, offers more: when a file was created or last opened, its ending, how long a film or song is, the points of a picture, when it was taken, title, artist and album. Drag a name to move its column.
The columns are the same in every folder.

**Widths.** The line between two panes can be dragged, as in File Explorer: the side, the preview and the search here, and the
side panes of the other apps too. So can the columns of the downloads and the archives. Each keeps its width for the next time,
and two clicks on the line bring the usual one back.

**Views.** Details, a list, or pictures in four sizes (`Ctrl` and the wheel), sorted and in groups as you like. Each folder
keeps its view. `Alt+P` shows a picture or the text of the chosen file at the side, and `Space` shows it large over the window.
The arrow keys then go to the next file, and `Space` or `Esc` closes it.

**Search.** Type in the field at the top to find names in the folder and all below it. `*` stands for any letters.

| Keys | What they do |
|---|---|
| `Enter`, `Ctrl+Enter`, `Ctrl+Shift+Enter` | Open, in a new tab, in a new window |
| `Space` | Show it large. In a name that you are typing it is a letter |
| `Backspace` or `Alt+Up`, `Alt+Left`, `Alt+Right` | Up, back, forward |
| `Ctrl+L`, `Ctrl+F` | Type an address, search |
| `F2`, `Del`, `Shift+Del` | Rename, delete, delete for good |
| `Ctrl+Shift+N`, `Ctrl+Shift+C` | New folder, copy the path |
| `F5`, `Ctrl+Shift+H` | Look again, show hidden files |

**In the place of File Explorer.** Turn on **Use this in place of File Explorer** in the settings, and folders and drives
open here, also those on the desktop and with `Windows+E`. It is only for your own user, and turning it off or removing the
program gives everything back. Some things always stay with File Explorer, as Windows lets no program take them:

- the desktop and the taskbar,
- the windows in which other programs open or save a file,
- programs that ask for File Explorer by its name, such as "Show in folder" in some browsers.

**In the preview of File Explorer.** Turn on **Show files in the preview of File Explorer** in the settings, and its preview pane (`Alt+P`) shows
what the Viewer shows: Office files, Markdown, code, books, comics, databases, 3D models and more, with scrolling, searching and copying. At first this is only for
files that have no preview there yet. **Also where it has a preview already** adds pictures, PDFs, plain texts and web pages. Films and music stay with
Windows. It is only for your own user, and when you turn it off or remove the program, the previews that were there before come back. Files of more than 1 GB are not shown there, and links in a file only work in the Viewer.

The preview at the side, and the quick look with `Space`, also play **films and music** and show what is in **archives**. A film is silent until you press play, stops when you choose
something else, and begins where you left it, in the preview or in the player. Folders in an archive open with a click, and nothing is unpacked. A button goes on in the player or in Archives.

| Keys in the quick look | What they do |
|---|---|
| `Space`, `Esc` | Close it |
| The arrows | The next file, the one before |
| `Enter` | Open the file |
| `K`, `M` | Play or pause, sound off or on |
| `Shift` or `Ctrl` with `Left`, `Right` | Jump a minute, or 30 seconds |

One thing of other explorers is not there: two folders side by side in one tab.

## The other apps

**Viewer** shows JPG, PNG, GIF, WebP, BMP, TIFF, ICO, AVIF, JPEG XL, JPEG 2000, PSD, TGA, DDS, EXR, HDR, QOI and a few old kinds, SVG drawings,
and, with the codecs of Windows, HEIC photos of phones and the RAW files of cameras. Most RAW files hold a JPG that the camera
made itself. When it is large enough, or when Windows lacks the codec, that one is shown, and the facts say so. Pictures that move do so. It only looks: turning and mirroring change nothing in the file. Each file is read in a
separate process with few rights, so one that is damaged or made to do harm cannot change your files or stop the program.

| Keys | What they do |
|---|---|
| `Left`, `Right`, `Home`, `End` | Go through the pictures of the folder |
| The wheel, `+`, `-`, `1`, `0` | Larger, smaller, in its own size, as large as fits |
| `R`, `Shift+R`, `M` | Turn right, turn left, change left and right |
| `Page Up`, `Page Down` | The pages of a TIFF |
| `Ctrl+C`, `Ctrl+P` | Copy, print |
| `F11`, `F5`, `I` | Full screen, slide show, about this file |

It also shows **PDFs**, with small pages and the chapters at the side. Text can be chosen with the mouse, copied and searched, also in Farsi. A file with a password asks for it
and does not keep it. Links show where they lead, open only after a click, and never start a program. The page where you stopped is kept, unless the video player is set to
remember nothing. In the file explorer, PDFs show beside the list and with `Space`.

| Keys in a PDF | What they do |
|---|---|
| `Up`, `Down`, `Page Up`, `Page Down`, `Space`, `Home`, `End` | Go through the pages |
| `Left`, `Right` | The file before, the next one |
| `Ctrl+F`, `F3`, `Shift+F3` | Find words, the next place, the one before |
| `Ctrl+G`, `Backspace` | Go to a page, and back to where you were before a link |
| `Ctrl+A`, `Ctrl+C` | Choose all text, copy what is chosen |
| `Ctrl` and the wheel, `+`, `-`, `0`, `1`, `2` | Larger, smaller, as wide as fits, as on paper, a whole page |
| `F4` | Pages and chapters at the side |
| `Ctrl+P` | Print |

And it shows **texts, code, Markdown and tables**. Code of about 200 languages has colours, numbers at its lines and parts that can be folded. JSON and XML in one long
line can be put in order, only for the view. Markdown is a page to read, with its headings, lists, tables, pictures and links; pictures from the web are fetched only when you
press the button for them, as others could see that. CSV and TSV are tables: a click on the name of a column sorts them, and columns can be made wider. Only the part in view is read, so
a file of several GB opens at once. The letters of a file are found by themselves, also old Farsi ones, and can be chosen when that goes wrong. Nothing is ever run or changed.

**Office files** open to be read, also without Office: letters of Word (DOCX, DOCM, ODT, RTF), tables of Excel (XLSX, XLSM, XLSB, XLS, ODS) and slides of PowerPoint (PPTX, PPTM, PPSX, ODP).
Letters and slides become one long page with headings, lists, tables, pictures, notes and links. The exact places and line breaks are not those of Office; a line above the page says so and has a button for
the real program. Tables have the names of all sheets below them, and can be sorted, searched and copied. They show the results that were saved in the file; nothing is calculated, no macro is run, and nothing is changed.
A file with a password can only be opened in its own program.

**Books** (EPUB, FB2, MOBI, AZW3) open as one long page with their chapters, pictures, notes and links. The list of the chapters has a mark where you are, and the bar tells how much you have read. Letters can be
larger or smaller, and the paper as the window, light, sepia or dark; both stay for the next book. The place where you stopped is kept, as with PDFs. A book with copy protection says so and stays closed. The Viewer does not print books.

**Comics** (CBZ, CBR, CB7, CBT) are seen page by page, with small pages at the side, and strips that go on from picture to picture are rolled down. One with a password asks for it.
Their list of files is still a click away in **Archives**, which unpacks them.

**Web pages** (HTML, MHTML) open as a page to read, from their beginning on while the rest is still being read. No scripts run, and nothing is fetched from the web: pictures and styles come from beside the file or out of it,
and pictures of the web only after you press the button for them. A page that a script has to build stays nearly empty here; a button opens it in the browser.

**Mails** (EML, and MSG of Outlook) show who wrote, to whom, when, the text and the names of the files that came along. A click on such a file asks where to save it, and Windows is told that it came from somebody else.
Nothing is fetched, so nobody learns that you read the mail.

**Fonts** (TTF, OTF, TTC, WOFF, WOFF2) show a text in seven sizes, one of your own if you like, and below it all signs they have. A click on a sign copies it. **Install** asks first, and Windows does it.

**3D models** (STL, OBJ, GLB, GLTF, PLY, 3MF) can be turned, moved and made larger, with their colours and pictures. The width, depth and height stand below, with the unit when the file says it. The buttons show the model
from each side, put it upright, and draw the edges of its triangles. A model that moves stands still here. The Viewer does not print models.

| Keys and mouse in a 3D model | What they do |
|---|---|
| Drag, or the arrows | Turn it |
| Drag with the right button, or with `Shift` | Move it |
| Wheel, `+`, `-` | Larger and smaller, at the place under the pointer |
| `0`, or a double click | All of it |
| `1` to `6` | From the front, from behind, from the left, the right, above and below |
| `E`, `U` | The edges of its triangles, and upright or down again |

**Databases** of SQLite (DB, DB3, SQLITE, SQLITE3) show their tables below, and the rows of the chosen one, which can be sorted, searched and copied. They are only opened for reading, so nothing in them can change.

Of the **old Office files** DOC and PPT only the text is shown, without pictures and without the look on paper.

**To open files with it from Windows**, turn on **Offer the Viewer for its files** in the settings. Windows then lists **Power Viewer** in **Open with**, with an icon of its own, and **Choose** opens the
settings of Windows, where you can make it the usual program for a kind of file. That choice is always yours. It is not offered for files that Windows runs, such as BAT, REG and PS1, nor for films and music, which belong to the players.
It is only for your own user, and turning it off or removing the program takes it all back. A file opened this way has a window of its own.

In the file explorer texts, Office files, books, web pages, mails, fonts, 3D models and databases show beside the list and with `Space`. A double click still opens texts and Office files in the program you use for them, as you may want to write in them.
Office files, books, mails, fonts, 3D models and databases open in the Viewer when Windows knows no program for them, and comics always do;
**Show in the Viewer** in the menu of the right button brings them here.

| Keys in a text or table | What they do |
|---|---|
| `Up`, `Down`, `Page Up`, `Page Down`, `Home`, `End` | Go through the text, or from cell to cell |
| `Ctrl+F`, `F3`, `Shift+F3` | Find words, the next place, the one before |
| `Ctrl+Page Down`, `Ctrl+Page Up` | The next chapter of a book, the one before |
| `Ctrl+G` | Go to a line |
| `Alt+Z` | Long lines go on in the next one, or not |
| `Ctrl` and the wheel, `+`, `-`, `0` | Larger, smaller, the usual size |
| `Ctrl+A`, `Ctrl+C`, `Ctrl+P` | Choose all, copy, print |
| `Backspace` | Back to where you were before a link |

**Island** is off until you turn it on. It shows the song that plays in any program, your downloads, a timer
and the battery, and grows for a moment when something happens. A film in our own player moves in it, also while the window is
minimized. When several things play at once, it shows the one that was started last, and a button goes to the others. Each
download has a circle of its own, and the open Island lists them with their speed. Point at it to open it, and pull it left or right along the top edge to where you want it. Drag a link onto it
to play or download it, or files to keep them at hand until you drag them out again. Over a window that
reaches the top of the screen it is a thin line, and in full screen it is gone.

**Wallpapers** shows free pictures from the internet: the pictures of the day from Bing, the best photos of Wikimedia Commons, space from NASA, and
paintings from the Cleveland Museum of Art. Open one, and press **Set as wallpaper**, or let a new one come by itself every hour or every day.
The heart keeps a picture in a list of your own. **My own one back** brings back the wallpaper that you had before.

**Search** is off until you turn it on. From then on **Alt+Space** (or Ctrl+Space, or Ctrl+Shift+Space)
opens a bar over whatever you do. Type part of a name, in any order of words, and Enter opens it: apps,
files and folders of all fixed drives, sums (`1250 * 12%`), units (`25 km to mi`), and things the computer
can do (`shut down`, which asks once more). Ctrl+Enter shows a file in its folder, Ctrl+C copies its path,
Ctrl+K has more, Esc closes. What you open often comes first.

Turning it on makes the background service read the **names** on your drives once, and afterwards only what
changes. It never opens a file. Names stay on this computer, in a folder that only Windows and
administrators can open, and each user finds only what they may open themselves. For this the service runs
with the rights of Windows itself (LocalSystem), as nothing less may read the names of an NTFS drive.
Turning it off deletes the names, for everyone at the computer.

**Big files** finds the biggest files on a drive you choose, and **Repeated files** the files that
are on it more than once. Only one of the two searches at a time. For repeated files you pick
how sure to be: by name and size (seconds), by start and end, by spot checks, or every byte (proof,
but up to an hour on a big hard disk), or step by step, deciding after each step whether to go on.
It only reads, at low priority, and on a hard disk in the order the files lie on it. Tick what you no longer need, or press **Choose extra
copies**, and move them to the Recycle Bin in one go. One copy of each file is always kept, and
files of Windows and programs cannot be deleted from there.

**Music player** and **Video player** play nearly everything, through FFmpeg, which comes with the
program. Nothing from the Microsoft Store is needed. Video: MP4, MKV, WebM, MOV, AVI, WMV, FLV, TS, DVD
and Blu-ray files, RealMedia and more, in H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, ProRes and
hundreds of older kinds. Sound: MP3, AAC, FLAC, Opus, Ogg, WMA, ALAC, WavPack, Dolby, DTS and more. The
graphics card does the decoding where it can, and the processor the rest. HDR films are fitted to an
ordinary screen, films from a phone stand upright, and interlaced ones are smoothed. Films
copy-protected by a shop or on a disc do not play.
Open files or a folder, drop them on the window, or open a file with the program from Explorer.
Music shows its cover beside the queue and library. A video fills the window under the top bar; its
controls hide when the mouse is still, L opens the queue and library beside it, and the mouse wheel
changes the volume. The volume goes to 200%. Films are mixed quietly, so quiet sound is made louder by
itself, without cutting off loud scenes; **Make quiet sound louder** under the three dots turns that off.
Hold the picture or the cover and pull to move the window. The pin in the top bar keeps the window above the others while you work, and lets it be smaller. Only one of the two plays at a time.
It remembers, for each file, where you stopped, the audio track, subtitles and speed, and takes
it up from there the next time, even after the file was moved or renamed. **Continue watching**
lists what you stopped half way. There are also the queue with shuffle and repeat, playlists
(M3U in and out), subtitles inside the film (text, DVD, Blu-ray and broadcast ones) or from SRT, VTT, ASS
and other files beside it, A-B repeat, and saving a still. Keys: Space plays and pauses, Enter is full screen, ←/→ jump 5 seconds (with Ctrl 30, with Shift a minute),
↑/↓ change the volume, T pins the window, and F1 shows all the others. Each player keeps its memory in `%LOCALAPPDATA%\Windows Toolbox`; **Clear history**, under
the three dots, forgets it.

**Links and torrents.** In the field **Play a link or torrent** under All apps or in each player, or with Ctrl+V, paste the link of a film, song or
stream, a magnet link, or open a `.torrent` file. It plays while it downloads, the part you are watching
first, and when you jump, that part comes next. In the end you have the whole file, in
`Downloads\Power Explorer` or a folder you choose, until you delete it in the same list. If you stop half
way, it goes on from there the next time, and nothing is downloaded twice; the arrow button downloads the
rest without playing. **Pause download** beside the name of the film, and in the list **Downloads**, stops
the download until you resume it, also after the program was closed. What is here still plays. The memory works for links as for files. A stream of many pieces (HLS, DASH) becomes
one MKV file. Live broadcasts have no end, so they are only played. While a torrent is open, up to 100 KB a second is sent to others, as torrents work; it stops when
the film is closed. A small picture shows above the
time bar where you point, also for the part of a link or torrent that is here already. That part of the bar is
solid and grows while the file comes; the rest is dashed. At the end, **Play** begins from the start unless something follows.

**Watch together at home.** Two switches in the room, both off at first. **Others at home can find this room** shows it, with your name, to devices in the same network:
they see it under **Rooms at home** and press **Join**, and you decide about each of them (compare the number). **Send it to devices at home** passes the film that you play
to them inside your network: they press **Get it from …** and need neither a copy nor the internet. Windows may ask once whether the program may use the network; for this it has to be allowed.

**Watch together.** In the video player, press the button with the two people, or W. **Open a room** gives a link; send it to
your friends in any messenger. Whoever opens it, or pastes it under **Join a room**, sees the same film at the same moment: play, pause,
jumps and speed go to everyone. The film itself is not sent. For a file each person needs an own copy (it says when the copies differ),
a web link is opened by each, and of a torrent everyone gets the same file while it downloads. Nothing opens before the friend has agreed. When
someone's download is behind, the film waits, or goes on with **Go on without them**. The chat is at the side, and over the film when the panel is
closed. Up to eight people. There is no server and no account: the computers find each other through the public network of torrents and speak directly,
encrypted. They see each other's internet address, as in a video call. Behind some strict routers, company networks and VPNs that does not work, and it says so. The
app for Android is `dist\WatchTogether.apk`; it and the one for iPhone and Mac are in [apps/watch_together](apps/watch_together/README.md), and how it all works in
[WATCH-TOGETHER-PLAN.md](WATCH-TOGETHER-PLAN.md).

**Talk while you watch.** In a room, turn on your microphone or camera; both are off at first. The faces are small tiles at the bottom of the
film. The grid button puts them beside it, a click on a face makes it large and the film small, and the eye hides them all, while you still hear everyone.
A click with the right button on a face silences that person for you. On the phone this works on Android.

**Downloads** takes links, magnet links and `.torrent` files, one or many at once. Drop them on the page,
paste them, or copy a link anywhere and it asks. Each download is asked about in a window of its own, so the program and other
downloads go on beside it. A torrent that nobody offers right now can be added too: it waits in the list and
begins with all its files when somebody has it. A file comes over several connections, goes on after a
pause, a lost connection or a restart, and can be compared with a checksum. The list is also the queue:
drag to change the order. A playlist, a post with several files, or several links that you add at once can stay together as a
group; **Put in a group** in the menu of the right mouse button does the same with any others. Tick **In a folder of its own**
below the folder, and what you add gets a new folder there. A group shows how far all of it is, and folds. Details show the connections, the speed and a log, and of a torrent the pieces,
people, files and trackers; choose there which files you want. Settings has folders for each kind of file,
limits of speed, other limits at some hours, hours for the queue, a proxy, and what happens when all is
done. A finished torrent is sent to others until as much was sent as it is large, or for 24 hours. What the
players fetch is in the same list. You can open as many windows as you like (New window under All apps,
or Ctrl+Shift+N in any of them). The downloads stay in the first one; when a film plays there, the list opens in a window beside it. Closing the window lets downloads go on: the icon near the clock brings
it back, and **Quit** there ends it.

**YouTube and Instagram.** Paste the link of a video, a short, a playlist, a post or a reel in the same places.
Choose the quality or only the sound, and subtitles if there are any; of a playlist or a post with several
videos, tick the ones you want. **Play while downloading** opens it in the video player, where **Quality** is
under the three dots. Live broadcasts are only played. For posts on Instagram that ask for a sign-in, open the
post in the browser where you are signed in, and press the button of the extension there: the browser looks up
where the film lies, and only that goes to the program, never your password or cookies. It works for posts that
you can see yourself. Videos on YouTube with an age limit, and others that ask for a sign-in, are not given, and the program says so. These sites change now and
then, and then this part needs a new version. Download only what you may.

**The posts of a profile.** Open the profile on Instagram and press **Download all posts of this profile** in the extension. The
page then scrolls down by itself to its end, without hurry, and shows in a corner how many posts it has found. The small window
lists them as they come. Press Download whenever you like: the rest follows by itself, into a folder and a group with the name of
the profile. Keep the tab in front, as it waits otherwise. It stops when Instagram does not want to show more. Posts that you have
already are not fetched again. The other button takes only the posts seen so far. The extension only reads along what the page
gets, and asks Instagram for nothing by itself.

**Archives** opens nearly every archive: RAR (old and new), 7z, ZIP and ZIPX, TAR, GZ, BZ2, XZ, ZST, LZ4, BR, LZMA, CAB,
ISO, WIM, ARJ, LZH, CPIO, DEB, RPM, DMG, VHD, JAR, APK and comic books, also in several parts, as a program that unpacks
itself, and with a password or hidden names. It looks at the content, so a wrong ending does not matter. An archive is
like a folder: search, sort, look at pictures and texts at the side, and open one file without unpacking the rest. In 7z,
ZIP, TAR and WIM you can add, replace, rename and delete files. Drag files out to Explorer or in from there.

It packs 7z, ZIP, TAR, GZ, BZ2, XZ, ZST and WIM, with a password, in parts, or as a program that unpacks itself. Options that you
use often are saved as a preset. **RAR archives** are opened here, but only WinRAR may make or change them. When WinRAR is
installed, the choice RAR shows, and its own `Rar.exe` does the work. WIM files are stored without packing them, and a password
for ZIP or RAR can only have English letters, digits and signs.

What you unpack stays inside the folder you chose, whatever the archive says. Links that lead elsewhere are left out, an archive that becomes
very large is asked about first, and files from the internet keep their mark. When you change an archive, the new one is written beside the old
one and takes its place only when it is whole; the old one goes to the Recycle Bin. **Look for the password among mine** tries the
passwords you saved, and no others.

From the right-click menu of Explorer the program itself does not open. One small window asks how to pack or unpack, shows how far
it is, asks its questions, and closes by itself when all went well. What is done in a moment needs no window at all.

Several archives are worked on at once, with the speed and the time left, and each can be paused. The Island shows them as one entry.
The settings of the archives have three switches, all off at first: **entries in the right-click menu**, **this program for
archives** (Windows then asks you which program opens them), and **unpack finished downloads**. For the first part of the menu of
Windows 11, Windows asks for the permission of an administrator. Without it the entries are under **Show more options**.

For **Firefox, Chrome, Edge and Brave** there is an extension that hands over what you download in the browser, also
from sites where you are signed in. **Download with Power Explorer** is in the menu of the right mouse button on every page. It opens a small window
with what you clicked (on Instagram the post under the mouse, also in the feed) and with the films, sounds and streams that the page has loaded: choose some, its quality, name and folder. The main window need
not be open. If nothing was found, play the film for a moment first. A song without a link of its own, which a page puts together while it plays, is listed as well. The button of the extension shows the same list. Films with
copy protection, as those of Netflix, cannot be downloaded. For pages of YouTube and Instagram nothing of your account goes along. It is not in their stores, so you add it once by hand: **Downloads >
Settings > Browser** shows the steps. Firefox forgets it when it closes, until Mozilla has signed it:
`package.ps1` writes `dist/FirefoxExtension.zip` for that.

**Language and colours:** use the buttons at the top, or Settings. At first, Power Explorer follows
the language and the light or dark theme of Windows. Your choice is kept in the same folder. Settings
and history of the older portable version, or of LapCheck, are taken over when they lie beside the
setup.

| Group | Checks |
|---|---|
| Automatic, at the start | Specs, battery wear, drive health, ownership locks |
| Automatic, after a click | Wi-Fi and Bluetooth, speakers, microphone, camera |
| Automatic, under load | Processor, graphics, memory, drive speed |
| Try it yourself | Screen, keyboard, touchpad, touchscreen, ports, body |

For speakers and microphone, it plays tones on each side and the laptop's own microphone has
to hear them. If the volume is low or muted, it turns it up for this and then puts it back.
For the camera, it watches the picture for a few seconds. Nothing is saved.

Bring a USB stick, headphones, and an HDMI cable if there is a screen to plug into.

## What it cannot tell you

- **Fan speed and the temperature of each core.** Those need a kernel driver, which
  antivirus programs flag. It measures the loss of speed that overheating causes.
- **Memory that Windows is using.** Only free memory is tested. Close other programs
  first. The result says how much was covered.
- **A company lock hidden by a reinstall.** Ownership shows what this Windows knows. Ask
  for the invoice as well.
- **Rattling speakers, and a blurred or scratched camera.** The self-tests only show that these
  parts work. Listen and look for yourself too.
- **Wi-Fi networks, when Windows location access is off.** The page has a button that
  opens the setting.

## Build it

Needs Rust with the MSVC tools, on Windows 10 or 11.

```powershell
.\package.ps1
```

This writes `dist\PowerExplorerSetup.exe`, with the libraries of `ffmpeg\bin` and `7zip\bin` and the one of `preview\` for File Explorer packed in.
`assets\menu\make.ps1` is only needed after a change to the entry for the menu of Windows 11. To try a change, `cargo build --profile quick` is much
faster.

Tests:

```powershell
cargo test --profile quick
```

With `$env:SEVEN_ZIP` set to a `7z.exe`, the tests of the archives also compare what they make and read with it.

The library for File Explorer is a small crate of its own in `preview\`. This test loads the finished one as Windows does, with few rights and without the registry,
shows every file of a folder and saves what is seen as pictures. The library lies beside a copy of the program:

```powershell
$env:TOOLBOX_LIBRARY = 'C:\path\to\ToolboxPreview.dll'; $env:TOOLBOX_FILES = 'C:\path\to\files'; $env:TOOLBOX_SEEN = 'C:\path\to\pictures'
cargo test --release --manifest-path preview\Cargo.toml --target-dir target\preview -- --ignored --nocapture
```

These also use the real keyboard hook, sound output, USB, Wi-Fi and camera:

```powershell
cargo test --profile quick device:: -- --ignored --nocapture --test-threads=1
```

These play a folder of your own files without a sound, and say for each one what was wrong, if
anything. The second is for one heavy film, and tells how many of its pictures came in time:

```powershell
$env:TOOLBOX_MEDIA = 'C:\path\to\files'; cargo test --profile quick plays_every_file -- --ignored --nocapture
$env:TOOLBOX_FILM = 'C:\path\to\film.mkv'; cargo test --profile quick keeps_up -- --ignored --nocapture
```

Ways to run it without clicking:

| Command | What it does |
|---|---|
| `windows-toolbox --probe out.json` | Automatic checks, saved as JSON |
| `windows-toolbox --stress out.json` | Short load tests, saved as JSON |
| `windows-toolbox --tour folder [words]` | A picture of every page. Words: a width and a height, `fa`, `dark`, `quick` to leave out the automatic checks, `downloads` for that page only, `archives` for that one with the archive in `TOOLBOX_MEDIA`, `explorer` for the folder in `TOOLBOX_FILES` in all its views, `viewer` for the pictures and PDFs in the folder `TOOLBOX_PICTURES`, where the first PDF is searched for `TOOLBOX_WORDS`, `together` for the panel of a room with made-up friends, and `apps` for the launcher, the apps and the overview only, without any search or check that reads the drive. With `TOOLBOX_MEDIA` set to a folder of short test files, it also plays them, with `TOOLBOX_LINK` a link too, and with `TOOLBOX_MEMORY` to one with a `music.json` and `video.json`, the players start with that memory |
| `windows-toolbox --setup-tour folder [words]` | A picture of each stage of the setup, without installing anything. Words: `remove`, `fa`, `dark` |
| `windows-toolbox --pack setup.exe` | Writes the setup: this program with the libraries beside it packed in. `package.ps1` does it |
| `windows-toolbox --download link` | Adds a download. When the program runs already, it goes there |
| `windows-toolbox --view files` | Opens pictures and PDFs in a window of their own. The files alone do the same |
| `windows-toolbox --view-tour folder [words]` | A picture of that window, with the first file in `TOOLBOX_PICTURES`. Words: `fa`, `dark` |
| `windows-toolbox --view-pane` | Draws files for the preview of File Explorer. Only its library starts this |
| `windows-toolbox --open-archive file` | Opens an archive in the window |
| `windows-toolbox --extract files` | Asks in a small window how to unpack them. `--extract-here`, `--extract-own` (each into its own folder) and `--extract-to folder files` do not ask |
| `windows-toolbox --pack-files files` | Asks in a small window how to pack them. `--pack-7z` and `--pack-zip` do not ask |
| `windows-toolbox --test-archive files` | Tests them, and shows the result in a small window |
| `windows-toolbox --archives-tour folder [words]` | A picture of each state of that small window. Words: `fa`, `dark` |
| `windows-toolbox --archive list\|test\|unpack\|pack\|sums …` | The same without a window, for scripts. Alone it lists its words. Ends with 0 when all is well, 1 when something was damaged, 2 when it did not work |
| `windows-toolbox --search` | Starts the search bar, which waits for its keys. When it runs already, it opens |
| `windows-toolbox --search-tour folder [words]` | A picture of each state of the bar, with made-up files. Words: `fa`, `dark` |
| `windows-toolbox --island` | Starts the Island, unless it runs already |
| `windows-toolbox --island-tour folder [fa]` | A picture of each shape of the Island, with made-up things, and how long each took to paint |
| `windows-toolbox --join link` | Opens the video player with the link of a room filled in |
| `windows-toolbox --catch-tour folder [words]` | A picture of the small download window. Words: `fa`, `dark` |
| `windows-toolbox --wallpaper` | Waits in the background and gets a new wallpaper when it is time, while that is turned on |
| `windows-toolbox --open word` | Opens an app: `search`, `island`, `wallpaper`, `music`, `video`, `downloads`, `archives`, `big`, `copies` or `check` |
| `windows-toolbox --background` | Starts near the clock, without its window |
| `windows-toolbox --new` | Opens one more window |
| `windows-toolbox --apart folder …` | A program of its own beside the one you use, with its data in that folder. For tests |
| `windows-toolbox file.mp4 …` | Opens the video player with these files or links, or the music player when there is no video among them |

All Farsi texts are in `src/fa.rs`. A test fails when a text has no translation. The icons come
from `assets/make_icons.py`, and the logo and those of the apps are drawings of their own in `assets/icons` (`logo.svg`, `app-*.svg`). The Farsi font is [Vazirmatn](https://github.com/rastikerdar/vazirmatn),
built in under the SIL Open Font License (`assets/fonts/OFL.txt`). The players use
[FFmpeg](https://ffmpeg.org) under the LGPL 3, as separate files that can be replaced
([ffmpeg/README.md](ffmpeg/README.md)).

Archives use [7-Zip](https://www.7-zip.org) 26.06 under the LGPL 2.1 with the unRAR restriction, unchanged and as separate files
([7zip/README.md](7zip/README.md)); ZST, LZ4 and BR use the crates `zstd`, `lz4_flex` and `brotli-decompressor`.

Torrents use [librqbit](https://github.com/ikatson/rqbit) under the Apache License 2.0.

The Viewer reads pictures with FFmpeg and the codecs of Windows, SVG with [resvg](https://github.com/linebender/resvg) and PDF with [hayro](https://github.com/LaurenzV/hayro), both under the Apache License 2.0 or MIT.
Fonts are read with [skrifa](https://github.com/googlefonts/fontations) and [harfrust](https://github.com/harfbuzz/harfrust), both under MIT, or MIT or the Apache License 2.0. Those of web pages are unpacked with `woff2-patched` (Apache License 2.0) and `brotli` (MIT and BSD).
Markdown is read with [pulldown-cmark](https://github.com/raphlinus/pulldown-cmark), and tables of Excel with [calamine](https://github.com/tafia/calamine). The colours of code come from [syntect](https://github.com/trishume/syntect) and
[two-face](https://codeberg.org/CosmicHarper/two-face), under MIT or the Apache License 2.0. The descriptions of the languages in it are by many people, under MIT, BSD and Apache 2.0:
[their names and licences](https://codeberg.org/CosmicHarper/two-face/src/branch/main/generated/acknowledgements_full.md).

The design and its reasons are in [PLAN.md](PLAN.md), that of the archives in [ARCHIVES-PLAN.md](ARCHIVES-PLAN.md) and that of the Viewer in [VIEWER-PLAN.md](VIEWER-PLAN.md).

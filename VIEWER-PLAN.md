# Viewer: plan

Steps 1 to 10 are built: the app, pictures, PDF, texts with code, Markdown and tables, films, music and archives in the preview, Office files, books with comics, web pages, mails and fonts, 3D models, databases and old Office files, the preview of Windows' File Explorer, and its place in Open with.
What differs from this plan stands under "State".

## State

**Step 1, the Viewer and pictures: built (December 2026).** The app with its tab, its card in the launcher and a small window of its own
(`--view files`), the pane of our explorer, `Space`, the small pictures in the list, and the pictures inside archives all read through one process of its own.

What came out differently:

- **Windows reads JPG, PNG, BMP, TIFF and icons first**, and FFmpeg what is left of them, as only the codecs of Windows keep to the colour profile in the
  file and give all pages of a TIFF. All other kinds go through FFmpeg first.
- **RAW:** when the camera put a JPG of 1600 points or more inside, that is shown, as it is there at once. The facts say so. The codec of Windows is for the others.
- **The process that reads has fewer rights than planned for:** it can write nothing that belongs to the user, may start nothing, has a limit
  of memory, and is stopped after 40 seconds.
- **15 small libraries** came with the parts of `resvg` for text and pictures in drawings: `color_quant`, `fontconfig-parser`, `fontdb`, `gif`, `harfrust`,
  `image-webp`, `quick-error`, `read-fonts`, `skrifa`, `unicode-script`, `unicode-vo`, `weezl`, `xmlwriter`, `zune-core`, `zune-jpeg`. All are under MIT, or MIT or
  Apache 2.0. The program became 2.5 MB larger with all of step 1, measured with the profile `quick`.

Measured on one computer (aims in brackets): a JPG of 12 million points is there after 60 ms, or 100 ms when no process waits for it (200 ms). One of 200 million
points takes 0.4 s, and 1 s with all the points that are shown at most.

**The first picture after the program was copied anew took 38 s**, and every later one 0.2 s. It is most likely the virus scanner of Windows, which looks at each new
library once; that was not proven. It would then concern the first film as well. The setup does this once while it installs, since step 10.

**The preview of File Explorer was tried** with `preview/`, a library of 0.3 MB. Loaded into a process with as few rights as Windows gives it, it may start our program,
and shows the picture after 80 ms. It paints the points itself, so our program needs no place in the window of another one, and the views can stay as they are built now.
Step 9 is built on it.

**Step 2, PDF: built (December 2026).** Pages below each other, small pages and chapters at the side, going to a page, links, choosing and copying text,
finding words, the password, turning, printing, and the place where you stopped. The pane of our explorer and `Space` show the same view, the list shows the first page
as a small picture, and so does the preview of an archive.

What came out differently:

- **The PDF part of Windows is not used, not even as a second way.** Of 13 pages in 6 files that were compared, 12 looked the same as ours. On the other one, a drawing with
  shades of colour, Windows painted nothing at all and `hayro` all of it. A process that has used that part of Windows may also hang when it ends, with
  one core busy. It is only used by a test, in a process that is stopped.
- **`Left` and `Right` go to the next file** as with pictures, and `Up`, `Down`, `Page Up`, `Page Down`, `Space`, `Home` and `End` go through the pages. In the quick look the arrows
  stay with the list.
- **Farsi words are found however they are written:** with a space, half of one or none between their parts, and with the letters and digits of Farsi or Arabic.
- **Printing** gives Windows a picture of each page, so a file of more than 100 pages is not printed at all, and a note says so.
- **Pages that are only pictures**, as from a scanner, have no text to find. The search says so.
- **Notes, forms and signatures** are shown as they are painted, and cannot be filled in or opened.
- **19 small libraries** came with `hayro`: `hayro-ccitt`, `hayro-cmap`, `hayro-font`, `hayro-interpret`, `hayro-jbig2`, `hayro-jpeg2000`, `hayro-postscript`, `hayro-syntax`, `ab_glyph_rasterizer`,
  `alloc-no-stdlib`, `alloc-stdlib`, `brotli`, `brotli-decompressor` (a newer one beside that of the archives), `phf` with three parts, and `pic-scale`. All are under MIT, Apache 2.0 or BSD-3.
  The program became 6.5 MB larger with all of step 2 (44.0 to 50.6 MB), measured with the profile `quick`.

Measured on one computer (aims in brackets): the first page of a file of 2,000 pages is there after 0.1 s (0.3 s), any other page of it 20 ms after it was asked for, and
a page of a paper is drawn in about 10 ms. A word that is hundreds of pages away was found after 0.7 s, and in an earlier run after 2.2 s.

**Step 3, text, code, Markdown and tables: built (December 2026).** Texts of any size with colours, numbers of the lines, folding, wrap on or off and the choice of letters;
JSON and XML put in order; Markdown as a page with headings, lists, tables, code, notes, pictures and links; CSV and TSV as tables that can be sorted, searched and copied.
The pane of our explorer and `Space` show the same views.

What came out differently:

- **A double click in our explorer still opens a text in the program of the user**, and not in the Viewer as with pictures, as texts are often opened to write in them.
  The pane, `Space` and **Show in the Viewer** in the menu show them.
- **The order of JSON and XML** is for files of up to 128 MB. Larger ones are shown as they are written. Every other text and table has no limit in size;
  tables of more than 5 million rows are not sorted, and at most 1,000 columns are shown.
- **Folding goes by how far a line is moved in**, for all languages in the same way.
- **Colours in the middle of a very large file** are guessed from a little above the part in view, so a comment of many pages may have wrong colours there.
- **A Markdown file of more than 8 MB** is shown as text.
- **Printing** hands texts of up to 8 MB to the program that Windows prints them with, without colours.
- **Files whose name says nothing** are tried as a text, and then as a picture.
- **8 small libraries** came with `syntect` and `two-face`: these two, `pulldown-cmark`, `bincode`, `bit-set`, `bit-vec`, `fancy-regex` and `fnv`, all under MIT, or MIT or Apache 2.0.
  `chardetng` and `encoding_rs`, which find and read the letters, were here before. The descriptions of the languages are under MIT, BSD and Apache 2.0.
  The program became 2.9 MB larger with all of step 3 (50.6 to 53.4 MB), measured with the profile `quick`.

Measured on one computer (aims in brackets), only the part that reads: a text of 2 GB with 29 million lines is open after 0.04 s with its first lines (0.3 s), all its lines are known after 2 s,
and a word at its end is found after 1 s. A table of a million rows is open at once, sorted by numbers after 0.8 s and by words after 2.2 s, and searched in 3.7 s.

**Step 4, films, music and archives in the preview: built (December 2026).** The pane of our explorer and `Space` have a small player with a time bar and a button for
the sound, and the list of what is in an archive, in which folders open with a click. A button below each goes on in the real app.

What came out differently:

- **Nothing of a film or song is decoded by our program before you press play.** Until then it only reads both ends of the file, by which the players know it again, and
  the picture, the length and the names come from Windows. A kind that Windows
  does not know shows its icon and no length until it plays.
- **The place in a film or song is the one that the players remember.** The preview begins there, writes down where it stopped, and the player goes on from there. So what was
  played in the preview also stands under **Continue** in the players. When remembering is turned off there, nothing is written.
- **There is one small player for each window.** What plays in the pane goes on when `Space` makes it large. Closing the quick look pauses it. When it is no longer in view, because
  something else was chosen or another app opened, the film and its memory are let go of.
- **One sound at a time:** when the preview begins, the players pause, and the other way round. A film that is watched together with others is not paused.
- **In the quick look** `K` plays and pauses, `M` turns the sound off, `Shift` and `Ctrl` with the arrows jump a minute and 30 seconds. The arrows alone stay with the list.
- **No subtitles, speeds, or small pictures on the time bar** in the preview; these are in the player. The bar would need a second decoder with its memory.
- **An archive whose names are hidden** says that it has a password, which is asked for in Archives. Passwords that were saved there are tried.
- **Packed streams of more than 64 MB**, such as `tar.gz`, have to be read to their end to know what is in them. That only happens after a button is pressed.
- **`.ts` and `.mts`** may be films or code. They are tried as a text first.

No new library came with it. The program became 0.2 MB larger (53.4 to 53.6 MB), measured with the profile `quick`.

Measured on one computer: a film in 4K runs 0.15 s after play was pressed, and 0.3 s the first time. While it plays the process holds about 740 MB more, and that is let go of
within 1.5 s after another file was chosen, for which the window waited 7 ms at most. An archive with 300,000 files shows its list after 2 to 3 s.

**Step 5, Office: built (December 2026).** Letters of Word and slides of PowerPoint as one page with headings, lists, tables, pictures, notes and links; tables of Excel with a tab for each
sheet, that can be sorted, searched and copied. Also the files of LibreOffice, and RTF. The pane of our explorer and `Space` show the same views.

What came out differently:

- **`roxmltree` reads Word and PowerPoint**, and not `quick-xml`, as their parts point to each other all the time. `quick-xml` reads the tables of LibreOffice, and `calamine` those of Excel.
- **ODS shows what LibreOffice wrote for each cell**, so dates and money look as they do there. For XLSX the number formats of Excel are followed here, also the Persian calendar.
  **XLS and XLSB** show plain numbers and dates as 2024-01-01, without signs of money and percent, as `calamine` does not tell their formats.
- **A double click in our explorer opens an Office file in the program of the user**, as with texts, and in the Viewer when Windows knows none.
- **Not shown:** charts, pictures and colours of Excel sheets; old drawings (EMF, WMF), which leave a place with their name; words that were deleted while changes are tracked, and hidden words. Hidden sheets are only counted.
  Charts in Word and PowerPoint are shown as a table of their numbers.
- **A file with a password** is told of, and can only be opened in its own program.
- **Printing** is left to the program that Windows has for the file. Without one, a note says so.
- **Limits:** a part of a file may become 512 MB when it is unpacked, a sheet has at most 2 million rows and 1,000 columns, and a page 50,000 pieces. After that a line says that the rest is not shown, or the file is too large.
- **12 small libraries** came with it: `calamine`, `atoi_simd`, `cfb`, `codepage`, `constant_time_eq`, `debug_unsafe`, `fast-float2`, `quick-xml` (a newer one beside the one that was here), `typed-path`,
  `zeroize_derive`, `zip` and `zopfli`, all under MIT, Apache 2.0, or both. The program became 1.4 MB larger with all of step 5 (53.6 to 55.0 MB), measured with the profile `quick`.

Measured on one computer, only the part that reads: a sheet of 200,000 rows and 8 columns (6 MB) is open after 2.1 s, sorted 0.5 s after a click, and the reader held at most 128 MB. A letter of 8,000 pieces is open after 0.04 s.
These files were made here and repeat themselves, so real ones may take longer.

**Step 6, books and comics: built (December 2026).** EPUB, FB2, MOBI and AZW3 as one long page with chapters, links, notes and pictures, on a ground like the window, light, sepia or dark,
with a size of the letters that is kept for all books, and the place where you stopped. CBZ, CBR, CB7 and CBT show page by page. The pane of our explorer and `Space` show the same views,
and the list shows the cover as a small picture.

What came out differently:

- **MOBI and AZW3 are read by our own code**, and not by the library `mobi`. No new library came with this step.
- **Comics use the view of a PDF**, with its small pages, turning and jumping, one whole page at a time as they open. A password is asked for as with a PDF. The names of the pages are put in the order in which
  people count, so page 10 comes after page 9. There is nothing to search in them, as their words are part of the pictures.
- **A comic without any picture** shows as a list of what is in it.
- **A double click in our explorer** opens a book in the program that the user has for it, and in the Viewer when Windows knows none. Comics, and `.fb2.zip`, open in the Viewer.
- **`Ctrl` and `Page Down` or `Page Up`** go to the next and the last chapter.
- **The look is ours:** the fonts, columns, borders and grounds that a book asks for are not used. Bold, italic, headings, larger and smaller words, their colours, the side on which a line stands and the direction of writing are.
- **Books cannot be printed.** A note says so.
- **A book with copy protection** is told of and not opened.
- **Limits:** the text of a book may be 64 MB, in 200,000 pieces. A page of a comic may be 256 MB, and all pages together 16 GB.
- **The program became 0.4 MB larger** with all of step 6 (55.0 to 55.4 MB), measured with the profile `quick`.

Measured on one computer, only the part that reads: a book of 4 MB with 6,660 paragraphs is read after 0.02 s. A comic of 556 MB with 160 pages is open after 0.6 s, any of its pages 0.02 s after it was asked for,
and its small picture is there after 0.05 s. These files were made here, and the comic is packed as CBZ; one that is packed as a whole, as CB7 and CBR may be, takes longer.

**Step 7, web pages, mail and fonts: built (December 2026).** HTML and MHTML as a page to read, EML and MSG with who wrote, when, the text and the files that came along, and TTF, OTF, TTC, WOFF and WOFF2
with a text in seven sizes and all their signs. The pane of our explorer and `Space` show the same views, and the list shows fonts as small pictures.

What came out differently:

- **Web pages are read by our own code**, the one that reads books, and not by `html5ever`. Mails are read by our own code too, and not by `mail-parser`; only the container of MSG is opened with `cfb`.
- **A long page comes in two steps:** its beginning is shown at once, and the rest is put below it as soon as it is read.
- **It is a page to read, and not a browser.** Of the styles the colours, sizes, bold, sides and what is hidden are used, from the page itself and from `.css` files that lie beside it. Columns, menus and places are not.
  No scripts run, so a page that a script has to build stays nearly empty. A button opens the browser.
- **Pictures of the web** are fetched only after the button for them, as with Markdown. Mails say so above their text.
- **The files of a mail** are saved one at a time after a click, to where you choose. A mail inside a mail is one of them.
- **Fonts are installed by Windows itself**, after a question. That its menu offers this for TTF and TTC was looked at; nothing was installed to try it.
- **An `.xls` that is a web page inside**, as many websites hand out, shows its table.
- **Limits:** a web page may be 64 MB, in 200,000 pieces, its styles 8 MB and its pictures 128 MB. A mail of Outlook and a font may be 256 MB, and a collection may have 64 fonts.
- **New libraries:** `woff2-patched` with `brotli`, `four-cc`, `safer-bytes` and `paste`. `skrifa`, `harfrust`, `cfb`, `url` and `flate2` were in the program already.
- **The program became 1.0 MB larger** with step 7 and the new columns of the explorer (55.4 to 56.5 MB), measured with the profile `quick`.

Measured on one computer, from opening a page to its first words, and to all of it. Five real pages were opened several times in each. The browsers ran without a window, with a new empty profile, and their own start is
not counted. Ours is counted until the page is laid out, without the painting by the graphics card.

| Page | The Viewer | Firefox |
|---|---|---|
| Four pages of 280 to 500 KB, first words | 22 to 50 ms | 60 to 173 ms |
| The same, all of it | 32 to 50 ms | 61 to 192 ms |
| One of 5.7 MB, first words | 28 ms | 563 ms |
| The same, all of it | 248 ms | 1,073 ms |

The very first page after the start takes 23 to 84 ms until its first words. Edge and Chrome gave no first words for most pages; all of the large one took them 3.9 and 1.8 s. This compares unlike things: a browser also runs
scripts and puts everything in its exact place, which the Viewer does not.

**Step 8, 3D models, databases and old Office files: built (December 2026).** STL, OBJ, PLY, GLB, GLTF and 3MF can be turned, moved, made larger and seen from each side, with their colours and pictures, their edges, and how large they are.
SQLite files show their tables and rows. DOC and PPT show their text. The pane of our explorer and `Space` show the same views, and the list shows models as small pictures.

What came out differently:

- **Databases are read by our own code**, and not by `rusqlite`. That library needs the name of a file, or a file that it can write to, and the process that reads has neither. Our code can only read. What a program has written but not yet put into
  the database (the file `-wal` beside it) is shown too.
- **3D models are read by our own code** for all six kinds, and not by `gltf`. No new library came with this step.
- **The graphics card draws the model**, and only when something has changed. A model that nobody touches costs nothing.
- **Files that belong to a model** (its colours, pictures and numbers) are opened by the window and handed over, as the process that reads may open nothing. Only pictures, `.mtl` and `.bin` files are, from this computer. What is missing is said below the model.
- **Names are not believed:** `.obj` is also what compilers write, and `.stl` is also a list of certificates. Those are not taken for models. OBJ, GLTF and the written kinds of STL and PLY can also be seen as lines of text.
- **The unit** is said only by 3MF and glTF. For the others the size stands without one.
- **Not shown of models:** movement (they stand as they begin), metal and shine, light and cameras of a scene, and parts that are packed with Draco or Meshopt or pictures in KTX2, which a note says.
- **Not shown of databases:** columns that are worked out when they are read, and the rows of views, which are only counted. Nothing and an empty text look the same. Pictures and other data stand as their kind and size.
- **Not shown of DOC and PPT:** pictures, and the head and foot of pages. Text boxes stand at the end. Lists with numbers in PPT have dots. Of Word 6 and 95 only the words are shown, and PowerPoint 95 is not known.
- **A double click in our explorer** opens these files in the program that the user has for them, and in the Viewer when Windows knows none.
- **Limits:** a model may have 15 million triangles and 9 million corners and be 800 MB large, and its pictures together 100 million points. Edges are drawn up to 3 million triangles. The small picture in the list is made for models of up to 96 MB, without the colours and pictures that lie in other files.
- **The program became 0.8 MB larger** with all of step 8 (56.5 to 57.2 MB), measured with the profile `quick`.

Measured on one computer: an STL of 95 MB with 2 million triangles is there after 0.6 to 0.8 s, turning it takes about 5 ms for each picture, and its edges come after 0.3 s.

**Step 9, the preview of Windows' File Explorer: built (December 2026).** Its preview pane (`Alt+P`) shows the views of the Viewer, with the wheel, the mouse, the keys, searching and copying, in the colours of File Explorer and the language of the
program. A switch in the settings turns it on for files that have no preview there yet, and a second one also for those that have. Both are off at first.

- **How it works:** the library (0.3 MB) gives the content of the file, the mouse and the keys to our program through a pipe. That runs without a window (`--view-pane`), draws, and sends pictures back. Both have only the few rights that Windows gives to a
  preview. It stays for a minute after the last file, so that the next one comes quickly, and ends with the process of Windows in any case.
- **The file is copied** to a folder of our own below `AppData\LocalLow` while it is looked at, as Windows gives only what is in it and not where it lies. Windows deletes the copy when it is closed. Files of more than 1 GB are not shown.
- **What was there before is noted** in the registry of the user and put back when it is turned off or the program is removed, but not where another program has changed it meanwhile.
- **Films and music are left to Windows**, which plays them there itself. What is in ZIP and other archives is not shown there.
- **Links do not open from there**, as another program would start with too few rights. A note says so. What belongs to a file but lies beside it (the pictures of a web page, the colours of an OBJ model) is missing, as only the file itself is given.
- **The program became 0.2 MB larger** (57.2 to 57.4 MB), measured with the profile `quick`, and the library comes beside it. It is in the setup.

Measured on one computer with 23 files of all kinds, through the finished library and with few rights: the first to be seen of a file is there after 0.05 to 0.2 s. After the program was copied anew the first one took 24 s, as with the first picture
of the Viewer: it was 1.2 s when the program had been started before, which it has when somebody turns the switch on. The libraries of FFmpeg and 7-Zip still made the first file wait then. The setup starts all of it once, since step 10.

**Step 10, to finish: built (December 2026).** The program is called Power Explorer now, and its setup is `dist\PowerExplorerSetup.exe` (92.7 MB).

- **Open with:** a switch in the settings of the files offers the Viewer to Windows for its kinds of files, as Power Viewer. It is off until somebody turns it on. Which program opens a file stays the choice of the user, and a button opens the
  page of Windows for that. Files that Windows runs, such as scripts, and films and music are not offered.
- **The logo** is the folder of a file explorer that lifts off on two engines, without a ground behind it. Each of the 12 apps has a coloured tile with a picture of its own. They are drawings in `assets/icons`; the ones that were not chosen are in `logo-choices`.
- **What keeps the old name:** `WindowsToolbox.exe`, its folder, the folders of its data and its keys in the registry. The setup would otherwise find neither the program that is there nor what the user has chosen. The way in the Start menu gets the new name.
- **The setup starts the program once** when it is done, so that the first picture and the first film do not wait.
- **All views were gone over with a list of rules for good interfaces**, within the design that was there: whatever has the keys shows a ring, also in menus, chapters and small pages; the figures between Larger and Smaller are real buttons with
  names for screen readers; a file that cannot be shown leads to another program, or to another try; nothing moves by itself when the animations of Windows are off; a pale accent colour of Windows is made strong enough to be read.
  In Farsi a name such as "1 letter" stands as it is written in the list of files, and no longer as "letter 1".
- **Two faults in tests** were found on the way: tests that ran beside each other shared their colours, so that one wrote white on white; and the circle that turns while a file is read was taken for its text.
- **A fault that was only possible:** one preview of File Explorer could take away the empty folder of another one just before the file was put there. Folders that are new stay now.

**Not tried yet, of step 9:** File Explorer itself with the switch turned on, as that changes the registry of the user. The entries were tried in a corner of the registry of their own, and the library in a process that gave up its rights
as the one of Windows has none. Also not tried: Outlook, which uses the same previews.

**Not tried yet, of step 8:** models and databases of other people. None was at hand, so the models were made here by hand after the published descriptions, whole, cut and damaged, and the databases by the SQLite of Windows. Figures with bones
in glTF and the parts of 3MF that lie in several files were written after the descriptions and not tried. Of old Office files there were two real ones of Windows, one DOC and one PPT; the others were made here.

**Not tried yet, of step 7:** MHTML, EML and MSG of other people; all were made here by hand after the published descriptions, whole, cut and damaged. The emoji font of Windows opens, but its coloured signs
were not looked at one by one; they are drawn without colours. Fonts whose signs are made of points were not tried. The file `winmail.dat` of some Outlook mails is not unpacked.

**Not tried yet, of step 6: books and comics of other people.** None was at hand, so all of them were made here by hand after the published descriptions, also in Farsi and Russian, whole, cut and damaged.
MOBI with the tighter of its two ways to pack (HUFF/CDIC) and AZW3 from Amazon itself were not tried at all. CBR was tried with one small file of the older kind of RAR, that packs nothing; it goes through the same engine as the RAR files of Archives.

**Not tried yet, of step 5: DOCX, XLSX, PPTX, XLS, XLSB, ODT, ODS and ODP that Office or LibreOffice made themselves.** Neither is on this computer, and no sample was at hand. Only for RTF there were real ones: five files of
Windows, of which two were made by its own small editor. All other kinds were tried with files made here by hand after the published
descriptions, also in Farsi, whole, cut and damaged. XLS and XLSB were tried with one small table each. DOCM, XLSM, PPTM, PPSX and the templates are the same inside as DOCX, XLSX and PPTX, and were not tried by themselves.

**Not tried yet, of step 4:** songs with covers and films of other people; the tests use a tone and films made here, and one short film of Windows.

**Not tried yet, of texts:** files of other people in rare old letters, and a text of 5 GB; the largest was 2 GB.

**Not tried yet:** PDFs of scanners, very large plans, files with the newer kinds of passwords (only the oldest kind was made here; `hayro` says it knows the others),
and paper from a printer. Farsi was tried with one file that Edge made. In old Farsi files whose fonts do not name their letters, words can probably not be found; none was at hand to try.

**Not tried yet, of pictures:** real files of phones and cameras. HEIC and DNG were tried with files made here, CR2, CR3, NEF, ARW, RAF, ORF, RW2, PEF and SRW with none.
All other kinds of step 1 were read from files made here, except for a few of the oldest.

## What it is

An app in the launcher, **Viewer**. It shows pictures, PDF, text, Office files, books, fonts, mails, 3D models and
databases, so that no other program has to be opened to look at a file. It only shows. It never changes a file.

The same views stand in three places:

| Place | What it shows |
|---|---|
| **The Viewer** | The whole file, in a tab of the toolbox, or in a window of its own when the file is opened from Windows |
| **The preview of our explorer** | The same view, small, beside the list. `Space` shows it large over the window, and `Space` again closes it |
| **The preview of Windows' File Explorer** (`Alt+P`) | The same view, only if turned on |

Each kind of file is therefore read and drawn by one piece of code, and never by three.

## The formats

**Step** says when it comes, see "Order of work".

| Kind | Formats | Read by | Step |
|---|---|---|---|
| Pictures | JPG, PNG, APNG, GIF, WebP, BMP, TIFF, ICO, CUR, AVIF, JPEG XL, JPEG 2000, PSD, TGA, DDS, EXR, HDR, QOI, PCX, PNM | FFmpeg, which is here already | 1 |
| Pictures of phones | HEIC, HEIF, JXR | The codecs of Windows | 1 |
| Drawings | SVG, SVGZ | `resvg`, which is here already | 1 |
| Camera RAW | CR2, CR3, NEF, ARW, DNG, RAF, ORF, RW2, PEF, SRW and others | The RAW codec of Windows. Without it, the JPG that most cameras put inside | 1 |
| PDF | PDF, also with a password | `hayro` | 2 |
| Text and code | TXT, LOG, INI, JSON, XML, YAML, TOML, SQL, the usual programming languages, subtitles, NFO, REG, and any file that turns out to be text | Own, with colours from `syntect` and `two-face` | 3 |
| Markdown | MD | `pulldown-cmark` | 3 |
| Tables | CSV, TSV | Own | 3 |
| Films and music | The 53 and 55 kinds of the players | The engine of the players | 4 |
| Archives | All that Archives opens: a list of what is inside | The engine of Archives | 4 |
| Word | DOCX, DOCM, ODT, RTF | Own, with `roxmltree` | 5 |
| Excel | XLSX, XLSM, XLSB, XLS, ODS | `calamine`, and own for ODS | 5 |
| PowerPoint | PPTX, PPTM, PPSX, ODP | Own, with `roxmltree` | 5 |
| Books | EPUB, FB2, MOBI, AZW3 without copy protection | Own | 6 |
| Comics | CBZ, CBR, CB7, CBT | The engine of Archives, then as pictures | 6 |
| Web pages | HTML, HTM, MHTML, as a page to read | Own | 7 |
| Mail | EML, MSG | Own, with `cfb` | 7 |
| Fonts | TTF, OTF, TTC, WOFF, WOFF2 | `skrifa`, `harfrust`, `woff2-patched` | 7 |
| 3D models | STL, OBJ, GLB, GLTF, PLY, 3MF | Own | 8 |
| Databases | SQLite: DB, DB3, SQLITE, SQLITE3 | Own | 8 |
| Old Office | DOC and PPT, their text only | Own, with `cfb` | 8 |

The kind is found by what is in the file. The name only helps where the content says nothing.

This list comes from what the libraries say of themselves. What was tried of steps 1 to 8 stands under "State". Least certain are MOBI and AZW3 of other people,
and pictures of phones and RAW on computers that lack the add-ons of Windows for them. Each format is tried with a real file
before it is promised.

## Decisions

| Question | Answer | Why |
|---|---|---|
| Who draws a PDF? | `hayro` (Apache 2.0 or MIT, all Rust) | It gives the place and the letter of each sign, so text can be chosen, copied and searched. The PDF part of Windows only paints pages, without any text. Its author says some rare kinds of transparency are missing |
| Who draws Office, books, mail, web pages and Markdown? | One **page** of our own: headings, paragraphs, lists, tables, pictures, links | Six kinds of file need the same thing. So Farsi, dark colours, zoom, search and choosing text are made once |
| Will Word and PowerPoint look as in Office? | No. Text, tables, pictures, headings and simple formats are there; the exact places and line breaks are not. A note says so, with a button that opens the real program | Only Office itself can do that |
| Is a browser built in for web pages? | No | A page could then run scripts and go on the internet. It is shown to be read, with a button for the browser |
| One big library for all? | No | Small ones for each kind can be added one at a time, and a hole in one of them does not concern the others. The market for big ones was not searched |

All new libraries named here are under MIT, Apache 2.0, or both, and SQLite is in the public domain. One came along with WOFF2: `brotli`, which is under BSD and MIT. `two-face` also brings
descriptions of languages by many people, whose licences are looked at before it is taken. Two rules hold for each: it is added only in the step that needs it, and how much larger it makes the program is written here.

## What the Viewer does

**In every view:** zoom with `Ctrl` and the wheel, fit, whole screen (`F11`), the next and previous file of the folder
with the arrow keys, copy, find (`Ctrl+F`) where there is text, print through Windows, "Open with", "Show in
folder", and the facts of the file at the side.

- **Pictures:** turn, mirror and a slide show; GIF, APNG and WebP move; the facts of the camera and the place it was taken;
  a chequered ground behind what is transparent; the pages of a TIFF; colours by the profile in the file. Turning changes only
  the view and not the file.
- **PDF:** pages below each other, small pages at the side, the list of chapters, go to a page, links, text to choose and find,
  the password.
- **Text:** colours, numbers of the lines, wrap on or off, the encoding found by itself or chosen. Files of several GB open at
  once, as only the part in view is read. JSON and XML can be folded.
- **Tables:** the first line stays in view, columns can be made wider and sorted. Excel files have a tab for each sheet. It shows
  the results that are saved in the file, and calculates nothing.
- **Books:** chapters, size of the letters, light, sepia and dark, and where you stopped.
- **Fonts:** the name, all signs, and a text of your own in several sizes. Installing asks first.
- **3D:** turn, move, zoom, the edges, and how large it is.
- **Databases:** the list of tables and their rows. It is opened so that nothing can be written.
- **Films, music and archives:** a small player and a list. A button opens the real app.

Where you stopped in a book or a PDF is kept like the place in a film, and follows the setting of the player that turns
remembering off.

## The preview of our explorer

- The view takes the place of the still picture that is there now. The facts of the file stay below.
- It starts when a file has been chosen for a moment (about 150 ms), so that running through a list with the arrow keys stays quick.
- Films and music are silent until you press play. They stop when another file is chosen.
- What lies in the cloud is not fetched for this, as now.
- `Space` shows it large, and the arrow keys then go through the folder. While a name is typed, `Space` stays a letter.
- The rows and the pictures of the list get small pictures for more kinds: SVG, PSD, PDF, books and fonts.

## In Windows

All of it only if turned on, for this user, and taken away again when it is turned off or the program is removed.

- **Kinds of files.** The Viewer is offered for its formats. Which program opens them stays the choice of the user in Windows.
- **The preview of File Explorer.** Windows wants a DLL for this, which it runs in a process of its own with very few rights. The DLL
  stays very small: it hands the content of the file to our program, and that draws into the place that Windows gives.
- **What was there before comes back.** If another program had the preview of a kind of file, it is noted and put back.

**To be tried before anything is built on it:** whether our program may be started and may draw there with so few rights, and
whether Windows takes the entry for a single user. Its documentation leaves the second open. If the first does not work, the
reading and drawing have to go into the DLL. If the second does not, turning it on asks for an administrator once.

## Safety

Files come from strangers, and code that reads thirty formats will have holes.

- **Reading happens in a process of its own**, as with archives. If a file brings it down, the view says that the file cannot be shown,
  and the window, the downloads and the players go on.
- **Limits.** Points of a picture, files inside a DOCX or EPUB, memory and time all have an upper limit. A small file that
  unpacks into something enormous is stopped.
- **Nothing goes over the internet.** Pictures from the web in mails, web pages, Markdown and books are not fetched, so that nobody learns
  that a mail was read. A button fetches them for this one file.
- **Nothing runs.** No scripts, no macros, nothing in a PDF that wants to start something.
- **Links** show where they lead and open only after a click. Links to programs do not open.
- **Files are opened to read** and are not locked, so that other programs can go on writing, moving and deleting them.

## Where it will be

- `src/viewer/`: no window. `kind` (what a file is), `picture`, `raw`, `pdf`, `text`, `page` (the page of our own), `word`, `slides`,
  `sheet`, `book`, `mail`, `web`, `font`, `model`, `base`, `worker` (the process of its own), `pane` (the side of our program for Windows' preview).
- `src/pages/viewer/`: what is seen: `mod` (the app), `stage` (one view, for all three places), and one file for each view.
- `src/pages/explorer/preview.rs`: calls `stage`.
- `src/pages/archives/look.rs`: its lists of endings move to `viewer/kind`, so that there is one list.
- `preview/`: the small DLL, as a crate of its own.

## Order of work

After each step the program works as a whole, has its tests, Farsi and pictures in light and dark, and can be put into a setup.

1. **The Viewer and pictures.** Built. The app, the tab, the window, the process of its own, the preview in our explorer, `Space`,
   and all kinds of pictures.
2. **PDF.** Built.
3. **Text**, code, Markdown and tables. Built. The page of our own starts here.
4. **Films, music and archives** in the preview. Built.
5. **Office:** Word, Excel, PowerPoint. Built.
6. **Books and comics.** Built.
7. **Web pages, mail and fonts.** Built.
8. **3D models, databases and old Office files.** Built.
9. **The preview of Windows' File Explorer.** Built. To be tried in File Explorer itself.
10. **To finish:** kinds of files, settings, README, pictures of everything in both languages, setup. Built.

## Tests

- For each format small files made for it, whole and damaged. A damaged file must give a message, and never a crash or an endless wait.
- Large ones: a text of 5 GB, a picture of 200 million points, a PDF of 2,000 pages, a table of a million rows.
- Compared with others: PDF pages with those that Windows paints; the tables of Excel files with values that are known.
- What must stay quick: a photo of 12 million points in less than 200 ms, the first page of a PDF or a text in less than 300 ms, and
  the list of the explorer without a stutter meanwhile. These are aims and not yet measured.
- Files in Farsi for text, Word, PDF and books, as the direction of writing goes wrong most easily there.

Real files from cameras, phones and Office are needed beside the made-up ones. Without a sample a format is listed under "Not tried yet".

## What it will not do

- Change files. A picture editor or an Office of its own is another program.
- Open books with copy protection, or guess passwords.
- Show DWG, DjVu, Illustrator, InDesign, Publisher or Visio. AI files that hold a PDF are shown as one.
- Calculate the formulas of tables, or run macros.
- Show DOC and PPT with their layout.

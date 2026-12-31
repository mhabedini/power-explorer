# Build and change Power Explorer

Needs Rust with the MSVC tools, on Windows 10 or 11.

```powershell
.\package.ps1
```

This writes `dist\PowerExplorerSetup.exe`, with the libraries of `ffmpeg\bin` and `7zip\bin` and the one of `preview\` for File Explorer packed in.
`assets\menu\make.ps1` is only needed after a change to the entry for the menu of Windows 11. To try a change, `cargo build --profile quick` is much
faster.

## Make a release

GitHub builds the setup itself (`.github/workflows/release.yml`):

1. Write what is new in this version at the top of `CHANGELOG.md`. Write it for people: what they can do now, not what changed in the code. Only the lists below **New**, **Better** and **Fixed** are shown, and
   an entry begins with a few words in bold. Everyone who has an older version is shown these lines before updating.
2. Change `version` in `Cargo.toml`, and run `cargo check` so that `Cargo.lock` follows.
3. Commit all three, and push a tag with the same number.

The setup is in a release of that name when it is done. The website offers it from then on, and every installed Power Explorer finds it within
a day. Without the lines in `CHANGELOG.md`, or with another number in `Cargo.toml`, the build stops and says so.

```powershell
git tag v0.2.0
git push origin main v0.2.0
```

## The website and the film

The website is the folder `website/`. Each push to `main` that changes it puts it online (`.github/workflows/website.yml`). The English pages are
edited by hand. After any change to them, to a script or to a translation, run this from the root of the repository in Git Bash. It needs nothing but the Perl that comes with Git:

```bash
perl tools/website/make.pl
```

It makes the pages of the other languages (`website/de/`, `website/fa/`) from the English ones and the tables in `tools/website/texts/`, so nothing is edited in those
folders. It also brings the links between the languages, the previews and the sitemap up to date. If a translation is missing, it says so and writes nothing.

- **To correct a translation,** edit `tools/website/texts/<code>.txt`: a line of English, and below it, behind a tab, its translation. `=` leaves the text as it is.
- **After a change of English texts,** `perl tools/website/make.pl --lacks de` lists what is missing, with numbers. Write lines such as `12 Datei` into a file, and
  `perl tools/website/make.pl --fill de file.txt` puts them into the table.
- **To add a language,** make `tools/website/texts/<code>.txt` with the first lines `name: Italiano` and `locale: it_IT` (also `dir: rtl` for one that runs from right to left), and fill it in the same way.
- **To move to another address,** `perl tools/website/make.pl https://www.example.org/`.

The film is drawn and scored by code in `video/source/`; the first lines of `make.js` tell how to make it again. The website has it in `website/film/`; the full one of 48 MB is not kept here.

## Test it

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

## Run it without clicking

| Command | What it does |
|---|---|
| `windows-toolbox --probe out.json` | Automatic checks, saved as JSON |
| `windows-toolbox --stress out.json` | Short load tests, saved as JSON |
| `windows-toolbox --tour folder [words]` | A picture of every page. Words: a width and a height, a language such as `fa` or `de`, `dark`, `quick` to leave out the automatic checks, `downloads` for that page only, `archives` for that one with the archive in `TOOLBOX_MEDIA`, `explorer` for the folder in `TOOLBOX_FILES` in all its views, `viewer` for the pictures and PDFs in the folder `TOOLBOX_PICTURES`, where the first PDF is searched for `TOOLBOX_WORDS`, `together` for the panel of a room with made-up friends, `update` for a made-up new version in the settings, `cards` for the cards that come once in the corner, and `apps` for the launcher, the apps and the overview only, without any search or check that reads the drive. With `TOOLBOX_MEDIA` set to a folder of short test files, it also plays them, with `TOOLBOX_LINK` a link too, and with `TOOLBOX_MEMORY` to one with a `music.json` and `video.json`, the players start with that memory. `TOOLBOX_POINT` set to a place such as `190,20` holds the mouse there. `untranslated.txt` and `cut.txt` in the folder then list texts without a translation, and texts too long for their place |
| `windows-toolbox --setup-tour folder [words]` | A picture of each stage of the setup, without installing anything. Words: `remove`, `update`, `fa`, `dark` |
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
| `windows-toolbox --open word` | Opens an app: `search`, `island`, `wallpaper`, `music`, `video`, `downloads`, `archives`, `space` or `check` |
| `windows-toolbox --background` | Starts near the clock, without its window |
| `windows-toolbox --new` | Opens one more window |
| `windows-toolbox --apart folder …` | A program of its own beside the one you use, with its data in that folder. For tests |
| `windows-toolbox file.mp4 …` | Opens the video player with these files or links, or the music player when there is no video among them |

## Texts, icons and libraries

The texts are English in the code. Farsi is in `src/fa.rs`, and each other language has a file in `src/langs`. A test fails when a text has no translation. The icons come
from `assets/make_icons.py`, and the logo and those of the apps are drawings of their own in `assets/icons` (`logo.svg`, `app-*.svg`). The Farsi font is [Vazirmatn](https://github.com/rastikerdar/vazirmatn),
built in under the SIL Open Font License (`assets/fonts/OFL.txt`). The players use
[FFmpeg](https://ffmpeg.org) under the LGPL 3, as separate files that can be replaced
([ffmpeg/README.md](../ffmpeg/README.md)).

Archives use [7-Zip](https://www.7-zip.org) 26.06 under the LGPL 2.1 with the unRAR restriction, unchanged and as separate files
([7zip/README.md](../7zip/README.md)); ZST, LZ4 and BR use the crates `zstd`, `lz4_flex` and `brotli-decompressor`.

Torrents use [librqbit](https://github.com/ikatson/rqbit) under the Apache License 2.0.

The Viewer reads pictures with FFmpeg and the codecs of Windows, SVG with [resvg](https://github.com/linebender/resvg) and PDF with [hayro](https://github.com/LaurenzV/hayro), both under the Apache License 2.0 or MIT.
Fonts are read with [skrifa](https://github.com/googlefonts/fontations) and [harfrust](https://github.com/harfbuzz/harfrust), both under MIT, or MIT or the Apache License 2.0. Those of web pages are unpacked with `woff2-patched` (Apache License 2.0) and `brotli` (MIT and BSD).
Markdown is read with [pulldown-cmark](https://github.com/raphlinus/pulldown-cmark), and tables of Excel with [calamine](https://github.com/tafia/calamine). The colours of code come from [syntect](https://github.com/trishume/syntect) and
[two-face](https://codeberg.org/CosmicHarper/two-face), under MIT or the Apache License 2.0. The descriptions of the languages in it are by many people, under MIT, BSD and Apache 2.0:
[their names and licences](https://codeberg.org/CosmicHarper/two-face/src/branch/main/generated/acknowledgements_full.md).

All libraries that are compiled in are listed with their licence texts in [third-party-licences.txt](../third-party-licences.txt), which the setup puts beside the program. `src/licences.rs`
writes it from the crates on this computer. After a dependency came, went or changed (or when a test says that the file is out of date), make it again:

```powershell
cargo test --profile quick writes_the_licences -- --ignored
```

It stops and names a crate whose licence text it cannot find, or whose licence needs a look first, also because it may not go together with the GPL 3.
The setup puts the licence of the program itself there too, as `PowerExplorer-LICENSE.txt`: the words at the top of `src/main.rs`, and `LICENSE`.

## The design

Why things are as they are, one part at a time: [the whole program](design/overview.md), [Files](design/explorer.md), [Viewer](design/viewer.md),
[Download manager](design/downloads.md) and [its sites](design/sites.md), [Archives](design/archives.md), [Search](design/search.md), [Island](design/island.md),
[Wallpapers](design/wallpapers.md) and [Watch Together, with its protocol](design/watch-together.md).

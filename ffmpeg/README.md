# FFmpeg for the players

| | |
|---|---|
| Version | FFmpeg n9.1-55-g7b14643730, shared, LGPL 3 |
| From | [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds), `ffmpeg-n9.1-55-g7b14643730-win64-lgpl-shared-9.1.zip` |
| SHA-256 of the zip | `05e6a1318a8074f6e37cb4b83d0d45e09e4d21ee8156691c471da3a4f5cb7743` |
| Source code | [FFmpeg/FFmpeg](https://github.com/FFmpeg/FFmpeg), revision `7b14643730` |

- `bin/`: the five libraries the players use, unchanged. `avfilter` and `avdevice` are not needed.
- `LICENSE.txt`: goes with them into every installation. LGPL 3 with GPL 3, and where the source is.
- `layout.c`: writes `src/media/ffmpeg/layout.rs`, the structs and numbers of FFmpeg's headers.

The build script puts links to the libraries beside the program in `target`, and `package.ps1` packs
them into the setup.

## To take a newer version

1. Download a `win64-lgpl-shared` zip and compare its SHA-256 with the published one. Not a `gpl` one:
   its licence would then hold for the whole program.
2. Replace the files in `bin/`, and the version, revision and numbers here and in `LICENSE.txt`.
3. If the number in the name of a library changed, change `FILES` in `src/media/ffmpeg/mod.rs`.
4. Write the layouts again, in a Visual Studio x64 command prompt. The program compares the number of
   each library with them and does not load any other.

   ```bat
   cl /I <zip>\include ffmpeg\layout.c
   layout.exe > src\media\ffmpeg\layout.rs
   ```

   In that file, `AVERROR(EAGAIN)` and `AVERROR(ENOENT)` become `AVERROR_EAGAIN` and `AVERROR_ENOENT`.
5. Run the tests, and `plays_every_file` with a folder of files of many kinds (see the README of the
   project).

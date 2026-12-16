# 7-Zip for Archives

| | |
|---|---|
| Version | 7-Zip 26.06 (2026-11-06), x64 |
| From | [ip7z/7zip, release 26.06](https://github.com/ip7z/7zip/releases/tag/26.06), `7z2606-x64.msi` |
| SHA-256 of the msi | `6dc822569e777d9a3ecd5ffcbc22b55600af87e6c5d9810a64e8566cf5a4af9f` |
| SHA-256 of `7z.dll` | `500db9eb17f3c21b729ba41dd02ecfe1823da05028c7e4ba129084cc74cc364e` |
| Source code | `7z2606-src.tar.xz` of the same release, SHA-256 `a4e374c8f864f51df48c2cfd0e1413ec3b2ea030deae852d6a655402ebb61ac4` |

- `bin/7z.dll`: the engine, unchanged.
- `bin/7z.sfx`: the start of an archive that unpacks itself, unchanged.
- `LICENSE.txt`: 7-Zip's own licence text. It goes with them into every installation.

**RAR.** The code in `7z.dll` that opens RAR archives was developed from the source code of unRAR, whose
copyright is Alexander Roshal's. That code may not be used to develop a RAR (WinRAR) compatible archiver. This
program only opens RAR with it. New RAR archives are made by WinRAR's own `Rar.exe`, when it is installed.

The build script puts links to the files beside the program in `target`, and `package.ps1` packs them into the
setup.

## To take a newer version

Do it soon after each release: archives come from strangers, and 7-Zip closes holes in most versions.

1. Download the `x64.msi` of the new release and compare its SHA-256 with the one GitHub shows.
2. Take the files out without installing: `msiexec /a 7z<version>-x64.msi /qn TARGETDIR=<empty folder>`.
3. Replace the files here, and the version and numbers above. The line about it in `src/app.rs` (Settings, About) and `src/fa.rs`, too.
4. Run the tests. `SEVEN_ZIP=<folder>\7z.exe cargo test archives` also compares with 7-Zip's own program.

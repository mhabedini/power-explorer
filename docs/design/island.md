# The Island

A small live pill at the top of the screen, or anywhere else it was pulled to. It shows what is going on, grows when
something happens or when it is pointed at, and stays out of the way otherwise.

It can stand at any place on any monitor (`src/island/place.rs`). At the upper and the lower edge it is held a little,
and only there it becomes a thin line over a window. Near the lower edge it opens upwards. It is kept as a share of
the screen, so another resolution or scale changes nothing, and while its monitor is gone it waits on the main one.

## How it looks

From ui-ux-pro-max (dark for OLED, spring movement that can be interrupted, closing faster than opening, one
or two moving things at a time, reduced motion, 4.5:1 contrast, errors that stay until they are dismissed),
in the fonts and icons of Windows 11.

- **Deep black in both themes**, with a hair line and a soft shadow, so that it reads on any wallpaper.
- **One colour at a time**, taken from the cover of the song and lightened until it is easy to read.
- The cover, the ring of a download and the ring of a timer are the same thing in every size: they grow out
  of the pill into the card.

| Shape | When | Shows |
|---|---|---|
| Line | The window in use lies under it | A thin line at the edge, filled as far as the song, download or timer |
| Clock | Nothing is going on | The time |
| Pill | Music, downloads or a timer | Cover, title and beats, or a ring and a figure. A second one gets a bubble beside it |
| Peek | Something happened | For four seconds: a finished download, a new song, the charger, the volume when the wheel is turned over it. Failures and a timer that is up stay |
| Open | Pointed at or clicked | Buttons of the song, the downloads, the timer, parked files, and four quick actions |
| Drop | Something is dragged over it | Play, download, or keep here |
| Gone | A game, film or presentation fills the screen | Nothing |

## How it stays light

It is a program of its own, without the graphics card: the pages' own drawing code is painted into plain
memory by `paint.rs` and given to Windows as a picture with transparency. Nothing is drawn while nothing
changes. Clicks beside the pill go to what is below it.

## Where it gets what it shows

- Music and videos of any program: what Windows itself shows for the media keys. Our players tell it too.
- A film in our own video player moves in the place of its cover, 12 pictures a second (`src/media/tile.rs`): the graphics card makes
  it 144 pixels small, and a piece of shared memory carries it over. The player makes none unless the Island said within the last
  second that it shows it. Films of other programs stay a still picture, as Windows gives nothing else.
- What is paused stays for 20 minutes, with a button to play it. Spotify does not always tell Windows what it plays; then its own window is asked for the
  title, and its buttons are the media keys sent to that window (`src/island/spotify.rs`).
- Files that come together (a playlist, a post, a profile) are one entry with one ring and "37 / 214", and are told once at the end.
  Single files that finish quickly one after another are told together, at most once a minute.
- Other programs can push it behind their windows. It puts itself on top again within a second, and starts anew if it stops answering, which is checked every
  30 seconds.
- Volume and charge: Windows. The volume keys are left to Windows, which shows them itself. Downloads: the main window tells it once a second, without a file.
- Nothing is saved but its settings, a running timer and the paths of parked files. Nothing is sent anywhere.

## Measured

On an i5-12600K at 150 %: nothing measurable at rest, as a line and with a download; 0.16 % of the
processor with a song playing (its beats move 15 times a second); about 13 MB of memory of its own. A
picture takes 0.2 ms as a pill and 2 to 11 ms open.

With a film moving in it: 0.7 % of one core for the Island (it has 16 threads), and about 2 % of one core more for the player. The film
alone takes 39 %, or 8 % while its window is minimized.

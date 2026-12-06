# YouTube and Instagram in the download manager

No helper program (yt-dlp, a JavaScript engine) is taken along. The setup stays as small as it is,
and everything is asked for with our own code, as a visitor who is not signed in.

## What works, and what does not

| | |
|---|---|
| YouTube videos, Shorts, playlists | up to 4K, or the sound alone, with subtitles |
| Live YouTube | plays; can be saved once it is over |
| Public Instagram posts and reels | films and pictures, also several in one post |
| Private, age-restricted, members only | not possible without signing in; it says so |

Nothing is done to get past a sign-in, an age check, a lock or a check for robots.

## How

* `src/media/sites/` turns the link of a page into its title, picture, choices and the addresses of
  the files (`youtube.rs`, `insta.rs`). Links are brought to one form, with the choice at the end:
  `https://www.youtube.com/watch?v=ID#1080p`, `…#sound`, `https://www.instagram.com/p/CODE/#2`.
* YouTube keeps the picture and the sound in two files. Both are fetched as parts of one download
  (`Saved::parts` in `web.rs`), in pieces of at most 10 MB, since more is refused. When both are
  here they are put together without changing them (`join::pair`): MP4 up to 1080p, WebM above.
* The addresses run out after some hours, or when the internet connection changes (a VPN).
  They are then asked for anew and the download goes on (`Fetch::renew`).
* To play while it downloads, FFmpeg reads the two files side by side (`Input::beside`). The part
  being watched comes first.
* Instagram gives whole files, so those are ordinary downloads whose address is looked up.

## Where the user meets it

* Add downloads: picture, title, length, quality with its size, sound only, subtitles. Playlists
  and posts with several items become a list with ticks.
* The players: paste a YouTube link. The quality can be changed in the menu. The music player takes
  the sound alone.
* The browser extension: a button and a menu entry on YouTube and Instagram pages.
* A copied link is offered, as other links are.

## When the files are cut short

YouTube gives some visitors only about the first minute of the files of some videos (answer 403 after that),
unless their browser proves itself. The program does not try to get around that proof. The same answer also
names the stream that Apple's player shows (HLS), and that one is given to its end. So a small part from the
middle of the sound is asked for first; when it is refused, the stream is taken: `Page::cut` and
`Parts::Stream` in `src/media/web.rs`. Its pieces are kept, a few are fetched ahead, and at the end they
become one file, as with every other stream. Opening and jumping are slower than with the files.

## Posts that need a sign-in

The program has no account and asks for none. On a post of Instagram, the browser extension asks the open page
for that one post, as the page itself does (`lookAtPost` in `assets/browser/background.js`), and hands over its
name and the addresses of its files (`Handed::post`, `sites::take_given`). Only addresses of Instagram's own
file servers are taken. They hold for some days; after a restart of the program, press the button again to go
on with a download that was not complete.

# Wallpapers: plan

Free pictures from the internet for the desktop. By hand, or a new one every hour, every 6 hours or every day.

## The sources

Only places that let a program show their pictures without an account, checked on 25 December 2026:

| Tab | From | What is allowed | How it is asked |
|---|---|---|---|
| Daily | Bing | only as a wallpaper, so there is no button to save | `HPImageArchive.aspx`, 15 days |
| Nature and cities | Wikimedia Commons, only pictures that its members chose | free, mostly with the name of the maker, which is always shown | the categories "Featured pictures of …"; its search also takes quality images |
| Space | NASA | free; those that name another owner are left out | `images-api.nasa.gov` |
| Paintings | Cleveland Museum of Art | CC0 | `openaccess-api.clevelandart.org` |

Left out, and why:

* **Unsplash** and **Pexels** forbid wallpaper apps in the rules of their interfaces.
* **Wallhaven**: the pictures belong to others, and nobody says that they are free.
* **Openverse**: only 10 searches a day without an account.
* **Lorem Picsum** hands out pictures of Unsplash, so it would be a way around the rules of Unsplash.

Only pictures that are wide enough (1900 points) and neither upright nor a narrow strip are shown.

## How

* `src/wallpaper/sources.rs` asks the sources. Small pictures stay in memory only; nothing goes to the drive until one is chosen.
* `src/wallpaper/desktop.rs` sets the wallpaper (`IDesktopWallpaper`, filling the screen). The file is in `wallpapers` in the data of the
  program, and only the last one stays. What the user had before is written down for each screen, so **My own one back** brings it back. When Windows
  has the only copy of it, that is copied first. A slide show of Windows does not start again by itself.
* `src/wallpaper/turns.rs` is `--wallpaper`: a program without a window that sleeps, looks at the clock once a minute, and gets
  another picture when it is time. It starts with Windows only while this is turned on. When somebody chooses another wallpaper in Windows, it stops.

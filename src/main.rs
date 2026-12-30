// Power Explorer
// Copyright (C) 2026 Mohammad Hosein Abedini
//
// This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License, version 3, as published by the Free Software Foundation. It is distributed in the hope that it will be
// useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR
// PURPOSE. See the file LICENSE for more details.
//
// Additional permission under GNU GPL version 3 section 7: If you modify this Program, or any covered work, by linking
// or combining it with 7-Zip (or a modified version of it), containing parts covered by the terms of the GNU LGPL with
// the unRAR license restriction, the licensors of this Program grant you additional permission to convey the resulting
// work.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod archives;
mod browser;
mod catch;
mod device;
mod downloads;
mod explorer;
mod fa;
mod files;
mod fluent;
mod frame;
mod gather;
mod guide;
mod headless;
mod i18n;
mod icons;
mod langs;
mod install;
mod island;
mod job;
#[cfg(test)]
mod licences;
mod media;
mod model;
mod pages;
mod payload;
mod places;
mod prefs;
mod probe;
mod report;
mod scratch;
mod search;
mod service;
mod setup;
mod songs;
mod stress;
mod together;
mod tour;
mod tray;
mod ui;
mod update;
mod viewer;
mod wallpaper;
mod widths;
mod win;

use eframe::{egui, egui_wgpu, wgpu};

/// Below this the pages do not fit.
const SMALLEST: egui::Vec2 = egui::vec2(880.0, 540.0);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    // A program of its own beside the user's, for tests.
    if let ["--apart", folder, ref rest @ ..] = args[..] {
        places::keep_apart(std::path::Path::new(folder));
        media::engine::SILENT.store(true, std::sync::atomic::Ordering::Relaxed);
        args = rest.to_vec();
    }
    if browser::is_call(&args) {
        browser::serve(&args);
        return Ok(());
    }
    if args[..] == [archives::worker::WORD] {
        archives::worker::serve();
        return Ok(());
    }
    if args[..] == [viewer::worker::WORD] {
        viewer::worker::serve();
        return Ok(());
    }
    // The pane of Windows' own File Explorer.
    if args[..] == [pages::viewer::pane::WORD] {
        pages::viewer::pane::serve();
        return Ok(());
    }
    // The right-click menu of Windows 11, which Explorer asks for.
    if matches!(args[..], ["--menu-server", ..]) {
        archives::menu::serve();
        return Ok(());
    }
    if let ["--archive", ref words @ ..] = args[..] {
        std::process::exit(archives::cli::serve(words));
    }
    let mut size = egui::vec2(1180.0, 800.0);
    let (mut resume, mut tour, mut behind, mut beside) = (false, None, false, false);
    let mut first = None;
    match args[..] {
        ["--probe", path] => return Ok(headless::probe(path)?),
        ["--stress", path] => return Ok(headless::stress(path)?),
        ["--tour", folder, ref words @ ..] => {
            places::keep_apart(std::path::Path::new(folder));
            let t = tour::Tour::new(folder, words);
            size = t.size.map_or(size, Into::into);
            tour = Some(t);
            media::engine::SILENT.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // Writes the setup: this program with the libraries beside it packed in.
        ["--pack", to] => return Ok(payload::pack(std::path::Path::new(to))?),
        // The search bar, which waits for its keys.
        ["--search"] => return search::bar::run(None),
        ["--search-tour", folder, ref words @ ..] => {
            places::keep_apart(std::path::Path::new(folder));
            return search::bar::run(Some((folder, words)));
        }
        // A video as the background of the desktop.
        ["--wallpaper"] => return wallpaper::run(),
        // The Island at the top of the screen.
        ["--island"] => return island::run(),
        ["--island-tour", folder, ref words @ ..] => {
            places::keep_apart(std::path::Path::new(folder));
            return island::tour(folder, words);
        }
        ["--service"] => return Ok(service::run()?),
        // Right after installing. The virus scanner looks at each new library when it is first loaded, which takes many seconds:
        // better now than when the first film or picture is opened.
        [install::WARM] => {
            media::ffmpeg::find();
            archives::seven::find();
            return Ok(());
        }
        ["--install", ..] | ["--remove"] => std::process::exit(install::run(&args)),
        ["--uninstall"] => return set_up(setup::What::Remove, None),
        ["--setup"] => return set_up(setup::What::Install, None),
        // The setup of a new version, started by the old one.
        [update::WORD] => return set_up(setup::What::Update, None),
        ["--setup-tour", folder, ref words @ ..] => {
            let what = match () {
                _ if words.contains(&"remove") => setup::What::Remove,
                _ if words.contains(&"update") => setup::What::Update,
                _ => setup::What::Install,
            };
            return set_up(what, Some((folder, words)));
        }
        [] if setup::is_named_so() => return set_up(setup::What::Install, None),
        // The program from the setup file, without installing it.
        ["--run"] => {}
        ["--resume"] => resume = true,
        ["--resume", "beside"] => (resume, beside) = (true, true),
        // One more window, whatever the others do.
        ["--new"] => beside = true,
        ["--new", "--folder", path] => {
            beside = true;
            first = Some(tray::Ask::Folder(folder_of_call(path), false));
        }
        // In the place of Explorer: a folder, a new window of it, or a file to show.
        ["--folder"] => first = Some(tray::Ask::Folder(String::new(), false)),
        ["--folder", path] => first = Some(tray::Ask::Folder(folder_of_call(path), false)),
        ["--select", path] => first = Some(tray::Ask::Folder(whole(path), true)),
        // The small window for what a browser found on a page. It is told through its input.
        ["--catch"] => return catch::run(None),
        ["--catch-tour", folder, ref words @ ..] => {
            places::keep_apart(std::path::Path::new(folder));
            return catch::run(Some((folder, words)));
        }
        // Started with Windows, near the clock.
        ["--background"] => behind = true,
        // A magnet link or torrent file that was clicked.
        ["--download", what] => first = Some(tray::Ask::Download(tray::Handed { link: whole(what), ..Default::default() })),
        // The link of a room to watch together, that was clicked.
        ["--join", link] => first = Some(tray::Ask::Join(link.to_owned())),
        ["--menu", word] => std::process::exit(archives::shell::run(word)),
        // From the right-click menu, or a command line. All but looking into one is done in a small window.
        ["--archive-window"] => {
            let (act, files): (archives::shell::Act, Vec<std::path::PathBuf>) = serde_json::from_reader(std::io::stdin().lock())?;
            return pages::archives::small::run(act, files, None);
        }
        ["--archives-tour", folder, ref words @ ..] => {
            places::keep_apart(std::path::Path::new(folder));
            return pages::archives::small::tour(folder, words);
        }
        ["--extract-to", folder, ref files @ ..] if !files.is_empty() => {
            let to = std::path::absolute(folder)?;
            return pages::archives::small::run(archives::shell::Act::To(to), all_whole(files), None);
        }
        ["--open-archive", file] => first = Some(tray::Ask::Archive(whole(file).into())),
        [word, ref files @ ..] if !files.is_empty() && archives::shell::Act::of(word).is_some() => {
            let act = archives::shell::Act::of(word).unwrap_or(archives::shell::Act::Ask);
            return pages::archives::small::run(act, all_whole(files), Some(word));
        }
        // Comics and packed books are archives too, but are there to be read.
        [_, ..] if args.iter().all(|a| pages::archives::is_archive(a) && std::path::Path::new(a).is_file()) && !args.iter().all(|a| viewer::is_for_viewer(a)) => match args[..] {
            [one] => first = Some(tray::Ask::Archive(whole(one).into())),
            _ => return pages::archives::small::run(archives::shell::Act::Ask, all_whole(&args), None),
        },
        // A window for pictures, PDFs and texts alone.
        ["--view", ref files @ ..] => {
            places::adopt();
            return pages::viewer::small::run(all_whole(files));
        }
        ["--view-tour", folder, ref words @ ..] => {
            places::keep_apart(std::path::Path::new(folder));
            return pages::viewer::small::tour(folder, words);
        }
        [_, ..] if args.iter().all(|a| viewer::is_for_viewer(a) && std::path::Path::new(a).is_file()) => {
            places::adopt();
            return pages::viewer::small::run(all_whole(&args));
        }
        ["--open", word] => first = Some(tray::Ask::Open(word.to_owned())),
        _ => {}
    }
    if tour.is_none() {
        places::adopt();
    }
    // Files to play, as when Windows opens a video with this program.
    let open: Vec<String> = args
        .iter()
        .filter(|a| first.is_none() && !a.starts_with("--") && (std::path::Path::new(a).exists() || media::links::read(a).is_some()))
        .map(|a| whole(a))
        .collect();
    // The first window has the downloads. It may take what this one was given.
    let mut guest = false;
    if tour.is_none() {
        let what = match &first {
            Some(what) => what.clone(),
            None if !open.is_empty() => tray::Ask::Play(open.clone()),
            None if behind => tray::Ask::Nothing,
            None => tray::Ask::Show,
        };
        match tray::begin(&what, resume, beside) {
            tray::Start::First => {}
            tray::Start::Guest => guest = true,
            tray::Start::HandedOver => return Ok(()),
        }
    }
    if let Some(what) = first {
        tray::ask(what);
    }
    if tour.is_none() && !guest {
        std::thread::spawn(browser::refresh);
        std::thread::spawn(archives::shell::adopt);
        std::thread::spawn(search::bar::start);
        update::start();
        std::thread::spawn(|| {
            wallpaper::start();
            island::start();
            island::feed();
        });
    } else if tour.is_none() {
        // It may become the first one later.
        std::thread::spawn(island::feed);
    }

    let window = egui::ViewportBuilder::default()
        .with_title("Power Explorer")
        .with_inner_size(size)
        .with_min_inner_size(SMALLEST)
        // The program draws its own top bar.
        .with_decorations(false);
    let started = eframe::run_native(
        "Power Explorer",
        // Not right on top of the other window.
        eframe::NativeOptions { centered: !guest, ..options(window) },
        Box::new(move |cc| {
            use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(window)) = cc.window_handle().map(|h| h.as_raw()) {
                frame::take_over(window.hwnd.get(), &cc.egui_ctx);
                tray::take_over(window.hwnd.get(), &cc.egui_ctx, behind);
                explorer::drag::take_over(window.hwnd.get(), &cc.egui_ctx);
                explorer::HAS_TABS.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            Ok(Box::new(app::App::new(&cc.egui_ctx, resume, tour, cc.wgpu_render_state.clone(), open)))
        }),
    );
    if let Err(e) = &started {
        cannot_open(e);
    }
    tray::set_icon(false, "", false);
    downloads::manager().note_all();
    Ok(started?)
}

/// A path that means the same in another folder. Links stay as they are.
fn whole(what: &str) -> String {
    let path = std::path::Path::new(what);
    if media::links::is_link(what) || !path.exists() {
        return what.to_owned();
    }
    std::path::absolute(path).map_or_else(|_| what.to_owned(), |p| p.to_string_lossy().into_owned())
}

/// A folder as Windows writes it, where the top of a drive ends in a quote.
fn folder_of_call(path: &str) -> String {
    let path = explorer::place::tidy(path);
    std::path::absolute(&path).map_or(path, |p| p.to_string_lossy().into_owned())
}

fn all_whole(files: &[&str]) -> Vec<std::path::PathBuf> {
    files.iter().map(|f| whole(f).into()).collect()
}

/// The window of the setup, which installs the program or removes it.
fn set_up(what: setup::What, tour: Option<(&str, &[&str])>) -> Result<(), Box<dyn std::error::Error>> {
    if tour.is_none() {
        places::adopt();
    }
    let window = egui::ViewportBuilder::default()
        .with_title("Power Explorer")
        .with_inner_size(setup::SIZE)
        .with_resizable(false)
        .with_maximize_button(false);
    let tour = tour.map(|(folder, words)| (folder.to_owned(), words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>()));
    let started = eframe::run_native(
        "Power Explorer Setup",
        options(window),
        Box::new(move |cc| {
            let words: Vec<&str> = tour.iter().flat_map(|(_, w)| w).map(String::as_str).collect();
            Ok(Box::new(setup::Setup::new(&cc.egui_ctx, what, tour.as_ref().map(|(f, _)| (f.as_str(), &words[..])))))
        }),
    );
    if let Err(e) = &started {
        cannot_open(e);
    }
    Ok(started?)
}

/// Without a window there is only the plain message of Windows.
pub fn cannot_open(e: &eframe::Error) {
    win::show_error(&format!(
        "Power Explorer could not open its window. Install the graphics driver, then try again.\n\n{e}"
    ));
}

pub fn options(window: egui::ViewportBuilder) -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions {
        viewport: window.with_clamp_size_to_monitor_size(true).with_icon(icons::for_window()),
        centered: true,
        ..Default::default()
    };
    // DirectX 12 also works on the basic display driver of a fresh Windows, through its
    // software renderer. OpenGL would not start there.
    if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = wgpu::Backends::DX12;
        setup.power_preference = wgpu::PowerPreference::LowPower;
    }
    options
}

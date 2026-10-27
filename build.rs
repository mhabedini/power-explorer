fn main() {
    for icon in ["logo", "app-music", "app-video", "app-archives", "app-viewer"] {
        println!("cargo:rerun-if-changed=assets/{icon}.ico");
    }
    println!("cargo:rerun-if-changed=assets/toolbox.manifest");
    let mut res = winresource::WindowsResource::new();
    res.set("ProductName", "Power Explorer");
    res.set("FileDescription", "Power Explorer");
    res.set_manifest_file("assets/toolbox.manifest");
    if std::path::Path::new("assets/logo.ico").exists() {
        // Windows takes the first for the program itself. The others are for the files that the
        // players open, and `install.rs` names them by their numbers.
        res.set_icon_with_id("assets/logo.ico", "1");
        res.set_icon_with_id("assets/app-music.ico", "2");
        res.set_icon_with_id("assets/app-video.ico", "3");
        res.set_icon_with_id("assets/app-archives.ico", "4");
        res.set_icon_with_id("assets/app-viewer.ico", "5");
    }
    res.compile().expect("embedding Windows resources");
    libraries("ffmpeg");
    libraries("7zip");
}

/// Puts FFmpeg or 7-Zip beside the program that is built. They are links to the same files, so nothing is
/// copied on the drive.
fn libraries(name: &str) {
    println!("cargo:rerun-if-changed={name}/bin");
    println!("cargo:rerun-if-changed={name}/LICENSE.txt");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // It is somewhere in target/<profile>/build, as deep as this Cargo likes.
    let build = out.ancestors().filter(|p| p.ends_with("build")).last().expect("the build folder");
    let folder = build.parent().unwrap().join(name);
    let _ = std::fs::create_dir_all(&folder);
    let Ok(files) = std::fs::read_dir(format!("{name}/bin")) else { return };
    let files = files.flatten().map(|f| f.path()).chain([format!("{name}/LICENSE.txt").into()]);
    for from in files {
        let to = folder.join(from.file_name().unwrap());
        // A program that runs keeps its libraries open, and they are the right ones then.
        if std::fs::remove_file(&to).is_ok() || !to.exists() {
            std::fs::hard_link(&from, &to).or_else(|_| std::fs::copy(&from, &to).map(drop)).expect("the libraries beside the program");
        }
    }
}

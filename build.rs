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
    let licences = "third-party-licences.txt";
    println!("cargo:rerun-if-changed={licences}");
    // When it is not there, a test writes it. Without it, no setup can be packed.
    if std::path::Path::new(licences).exists() {
        beside(licences.as_ref(), &program_folder().join(licences));
    }
    println!("cargo:rerun-if-changed=LICENSE");
    println!("cargo:rerun-if-changed=src/main.rs");
    let own = own_licence();
    std::fs::write(program_folder().join("PowerExplorer-LICENSE.txt"), &own).expect("the licence beside the program");
    // And in it, for the setup.
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("own-licence.txt"), own).expect("the licence in the program");
}

/// The licence of the program as every installation has it: the words at the top of `src/main.rs`, with the permission for
/// 7-Zip, and below them the whole GPL.
fn own_licence() -> String {
    let read = |file: &str| std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}")).replace("\r\n", "\n");
    let main = read("src/main.rs");
    let words: Vec<&str> = main.lines().map_while(|l| l.strip_prefix("//")).map(|l| l.strip_prefix(' ').unwrap_or(l)).collect();
    let words = words.join("\n").replace("See the file LICENSE for more details.", "See the licence below for more details.");
    assert!(words.contains("Additional permission"), "the words on the licence are not at the top of src/main.rs");
    format!("{words}\n\n{}\n\n{}", "=".repeat(80), read("LICENSE"))
}

/// Where the program is built to.
fn program_folder() -> std::path::PathBuf {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // It is somewhere in target/<profile>/build, as deep as this Cargo likes.
    let build = out.ancestors().filter(|p| p.ends_with("build")).last().expect("the build folder");
    build.parent().unwrap().to_owned()
}

/// Puts FFmpeg or 7-Zip beside the program that is built. They are links to the same files, so nothing is
/// copied on the drive.
fn libraries(name: &str) {
    println!("cargo:rerun-if-changed={name}/bin");
    println!("cargo:rerun-if-changed={name}/LICENSE.txt");
    let folder = program_folder().join(name);
    let _ = std::fs::create_dir_all(&folder);
    let Ok(files) = std::fs::read_dir(format!("{name}/bin")) else { return };
    let files = files.flatten().map(|f| f.path()).chain([format!("{name}/LICENSE.txt").into()]);
    for from in files {
        beside(&from, &folder.join(from.file_name().unwrap()));
    }
}

fn beside(from: &std::path::Path, to: &std::path::Path) {
    // A program that runs keeps its libraries open, and they are the right ones then.
    if std::fs::remove_file(to).is_ok() || !to.exists() {
        std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(drop)).expect("the files beside the program");
    }
}

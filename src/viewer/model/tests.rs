use super::*;
use crate::scratch::Scratch;
use crate::viewer::reader::{Answer, How, Want, Wish};
use crate::viewer::writing::{Came, Writing};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

/// The corners of a box, and its sides. Each side goes around so that it looks outwards.
const SIDES: [[usize; 4]; 6] = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
const LOOKS: [[f32; 3]; 6] = [[0.0, 0.0, -1.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]];

fn boxed([w, d, h]: [f32; 3]) -> [[f32; 3]; 8] {
    std::array::from_fn(|n| [if n & 1 > 0 { w } else { 0.0 }, if n & 2 > 0 { d } else { 0.0 }, if n & 4 > 0 { h } else { 0.0 }])
}

fn threes() -> impl Iterator<Item = (usize, [usize; 3])> {
    SIDES.iter().enumerate().flat_map(|(n, s)| [(n, [s[0], s[1], s[2]]), (n, [s[0], s[2], s[3]])])
}

pub fn stl(size: [f32; 3]) -> Vec<u8> {
    let at = boxed(size);
    let mut out = vec![b' '; 80];
    out.extend(12u32.to_le_bytes());
    for (n, three) in threes() {
        LOOKS[n].iter().chain(three.iter().flat_map(|c| &at[*c])).for_each(|f| out.extend(f.to_le_bytes()));
        out.extend([0, 0]);
    }
    out
}

fn stl_text(size: [f32; 3]) -> Vec<u8> {
    let at = boxed(size);
    let mut out = "solid a box\n".to_owned();
    for (n, three) in threes() {
        let [x, y, z] = LOOKS[n];
        out += &format!("  facet normal {x} {y} {z}\n    outer loop\n");
        three.iter().for_each(|c| out += &format!("      vertex {:e} {:e} {:e}\n", at[*c][0], at[*c][1], at[*c][2]));
        out += "    endloop\n  endfacet\n";
    }
    (out + "endsolid a box\n").into_bytes()
}

/// With four corners to each side, a list of colours, and a picture on two of them.
pub fn obj() -> [(&'static str, Vec<u8>); 3] {
    let mut out = "# a box\nmtllib the\\colours of it.mtl\no box\n".to_owned();
    boxed([2.0, 1.0, 1.0]).iter().for_each(|c| out += &format!("v {} {} {}\n", c[0], c[1], c[2]));
    out += "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n";
    for (n, s) in SIDES.iter().enumerate() {
        match n {
            0 => out += "usemtl red\n",
            2 => out += "usemtl painted\n",
            4 => out += "usemtl glass\n",
            _ => {}
        }
        // Some count from the end.
        if n == 5 { out += &format!("f {} {} {} {}\n", s[0] as i32 - 8, s[1] as i32 - 8, s[2] as i32 - 8, s[3] as i32 - 8) } else { out += &format!("f {}/1 {}/2 {}/3 {}/4\n", s[0] + 1, s[1] + 1, s[2] + 1, s[3] + 1) }
    }
    let colours = "newmtl red\nKd 0.8 0.1 0.1\nnewmtl painted\nKd 1 1 1\nmap_Kd -s 1 1 1 wood.png\nnewmtl glass\nKd 0.2 0.4 0.9\nd 0.4\n";
    [("box.obj", out.into_bytes()), ("the/colours of it.mtl", colours.into()), ("the/wood.png", png(8, |x, y| if (x + y) % 2 == 0 { [230, 180, 60] } else { [110, 60, 20] }))]
}

fn png(side: u32, color: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, side, side);
    encoder.set_color(png::ColorType::Rgb);
    let points: Vec<u8> = (0..side * side).flat_map(|n| color(n % side, n / side)).collect();
    encoder.write_header().unwrap().write_image_data(&points).unwrap();
    out
}

pub fn ply_text() -> Vec<u8> {
    let mut out = "ply\nformat ascii 1.0\ncomment by hand\nelement vertex 8\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face 6\nproperty list uchar int vertex_indices\nend_header\n".to_owned();
    boxed([1.0; 3]).iter().for_each(|c| out += &format!("{} {} {} {} {} {}\n", c[0], c[1], c[2], c[0] * 255.0, c[1] * 255.0, c[2] * 255.0));
    SIDES.iter().for_each(|s| out += &format!("4 {} {} {} {}\n", s[0], s[1], s[2], s[3]));
    out.into_bytes()
}

/// A cloud on a ball.
pub fn cloud(count: u32) -> Vec<u8> {
    let mut out = format!("ply\nformat binary_little_endian 1.0\nelement vertex {count}\nproperty double x\nproperty double y\nproperty double z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n").into_bytes();
    for n in 0..count {
        let (high, turn) = (1.0 - 2.0 * (f64::from(n) + 0.5) / f64::from(count), f64::from(n) * 2.399_963);
        let wide = (1.0 - high * high).sqrt();
        let at = [wide * turn.cos(), wide * turn.sin(), high];
        at.iter().for_each(|v| out.extend((500_000.0 + v).to_le_bytes()));
        out.extend(at.map(|v| ((v * 0.5 + 0.5) * 220.0) as u8));
    }
    out
}

/// A scene: a painted box that is moved and made larger by a node above it, and a clear one beside it.
fn scene(picture: &str, uri: Option<&str>) -> (String, Vec<u8>) {
    let mut behind = Vec::new();
    let at = boxed([1.0; 3]);
    let mut views = String::new();
    let mut add = |bytes: Vec<u8>| {
        views += &format!("{}{{\"buffer\":0,\"byteOffset\":{},\"byteLength\":{}}}", if views.is_empty() { "" } else { "," }, behind.len(), bytes.len());
        behind.extend(bytes);
        while behind.len() % 4 != 0 {
            behind.push(0);
        }
    };
    let floats = |all: Vec<f32>| all.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
    add(floats(SIDES.iter().flatten().flat_map(|c| at[*c]).collect()));
    add(floats(LOOKS.iter().flat_map(|l| [*l; 4]).flatten().collect()));
    add((0..6).flat_map(|_| [[0u8, 0], [255, 0], [255, 255], [0, 255]]).flatten().collect());
    add((0..6u16).flat_map(|n| [0, 1, 2, 0, 2, 3].map(|c| (n * 4 + c).to_le_bytes())).flatten().collect());
    add(png(16, |x, y| if (x / 4 + y / 4) % 2 == 0 { [250, 250, 250] } else { [30, 110, 200] }));
    let buffer = format!("{{\"byteLength\":{}{}}}", behind.len(), uri.map(|u| format!(",\"uri\":\"{u}\"")).unwrap_or_default());
    let text = format!(
        r#"{{"asset":{{"version":"2.0","copyright":"Somebody"}},"scene":0,"scenes":[{{"name":"Two boxes","nodes":[0]}}],
        "nodes":[{{"children":[1,2],"translation":[10,0,0],"scale":[2,2,2]}},{{"mesh":0}},{{"mesh":1,"matrix":[1,0,0,0,0,1,0,0,0,0,1,0,2,0,0,1]}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}},{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"indices":3,"material":1}}]}}],
        "materials":[{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}},{{"alphaMode":"BLEND","pbrMetallicRoughness":{{"baseColorFactor":[1,0.2,0.1,0.35]}}}}],
        "textures":[{{"source":0}}],"images":[{picture}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":24,"type":"VEC3"}},{{"bufferView":1,"componentType":5126,"count":24,"type":"VEC3"}},{{"bufferView":2,"componentType":5121,"normalized":true,"count":24,"type":"VEC2"}},{{"bufferView":3,"componentType":5123,"count":36,"type":"SCALAR"}}],
        "bufferViews":[{views}],"buffers":[{buffer}]}}"#
    );
    (text, behind)
}

pub fn glb() -> Vec<u8> {
    let (mut text, behind) = scene(r#"{"bufferView":4,"mimeType":"image/png"}"#, None);
    while text.len() % 4 != 0 {
        text.push(' ');
    }
    let mut out = b"glTF\x02\0\0\0".to_vec();
    out.extend((28 + text.len() as u32 + behind.len() as u32).to_le_bytes());
    for (kind, bytes) in [(b"JSON", text.as_bytes()), (b"BIN\0", &behind)] {
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(kind);
        out.extend(bytes);
    }
    out
}

pub fn threes_of_print() -> Vec<u8> {
    let at = boxed([10.0, 20.0, 5.0]);
    let corners: String = at.iter().map(|c| format!("<vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", c[0], c[1], c[2])).collect();
    let triangles: String = threes().map(|(n, t)| format!("<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"{}/>", t[0], t[1], t[2], if n == 1 { " pid=\"5\" p1=\"1\"" } else { "" })).collect();
    let model = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\"><metadata name=\"Title\">Nuts &amp; bolts</metadata><metadata name=\"Designer\">Somebody</metadata><resources><basematerials id=\"5\"><base name=\"a\" displaycolor=\"#FF8000\"/><base name=\"b\" displaycolor=\"#2060C0FF\"/></basematerials><object id=\"1\" pid=\"5\" pindex=\"0\"><mesh><vertices>{corners}</vertices><triangles>{triangles}</triangles></mesh></object><object id=\"2\"><components><component objectid=\"1\"/><component objectid=\"1\" transform=\"1 0 0 0 1 0 0 0 1 0 0 5\"/></components></object></resources><build><item objectid=\"2\" transform=\"0 1 0 -1 0 0 0 0 1 100 50 0\"/></build></model>"
    );
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let usual = zip::write::SimpleFileOptions::default();
    zip.start_file("_rels/.rels", usual).unwrap();
    zip.write_all(b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Target=\"/3D/3dmodel.model\" Id=\"r\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/></Relationships>").unwrap();
    zip.start_file("3D/3dmodel.model", usual).unwrap();
    zip.write_all(model.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn made(name: &str, bytes: &[u8]) -> Result<Made> {
    let format = Format::of(&bytes[..bytes.len().min(4096)], bytes.len() as u64, name).ok_or(Trouble::Unknown)?;
    build(format, bytes.to_vec(), &Files::default())
}

fn sides_of(known: &Known) -> [f32; 3] {
    std::array::from_fn(|n| (known.high[n] - known.low[n]) * 1000.0).map(|n: f32| n.round() / 1000.0)
}

#[test]
fn both_kinds_of_stl_are_the_same_box() {
    for bytes in [stl([10.0, 20.0, 5.0]), stl_text([10.0, 20.0, 5.0])] {
        let made = made("a.STL", &bytes).unwrap();
        assert_eq!((made.known.triangles, sides_of(&made.known), made.known.stands), (12, [10.0, 20.0, 5.0], true));
        assert_eq!(made.corners.len(), 8, "each corner only once");
        assert_eq!(made.edges().len(), 18 * 2);
        assert!(made.corners.iter().all(|c| c.face[3] == 0), "a box is not round");
        assert!(made.pack().is_sound());
    }
}

#[test]
fn others_with_the_same_ending_are_none() {
    let of = |bytes: &[u8], name| Format::of(bytes, bytes.len() as u64, name);
    assert_eq!(of(b"0\x82\x01\x0a\x06\x09*\x86H\x86\xf7\x0d\x01\x07\x02", "driver.stl"), None, "a list of certificates");
    assert_eq!(of(b"\x64\x86\x03\0\0\0\0\0", "main.obj"), None, "of a compiler");
    assert_eq!(of(b"STL and other words", "a.stl"), None);
    assert_eq!(of(b"glTF\x02\0\0\0", "a.bin"), Some(Format::Gltf));
    assert_eq!(made("a.obj", b"these are only words\nand more\n").err(), Some(Trouble::Unknown));
}

#[test]
fn obj_brings_its_colours_and_pictures() {
    let [(_, bytes), (colours, mtl), (_, wood)] = obj();
    let mut model = Model::new(Format::Obj, bytes.clone());
    let Ok(Step::Needs(names)) = model.shape() else { panic!() };
    assert_eq!(names.len(), 1);
    assert!(names[0].ends_with("colours of it.mtl"), "{names:?} {colours}");
    model.given(vec![Some(mtl)]);
    let Ok(Step::Needs(names)) = model.shape() else { panic!() };
    assert!(names[0].ends_with("wood.png"), "{names:?}");
    model.given(vec![Some(wood)]);
    let Ok(Step::Shape(shape)) = model.shape() else { panic!() };
    assert!(shape.is_sound() && shape.known.missing.is_empty());
    assert_eq!((shape.known.triangles, shape.parts.len(), &shape.pictures[..]), (12, 3, &[[8, 8]][..]));
    let last = shape.parts.last().unwrap().paint;
    assert_eq!((last.solid, last.color[3]), (Solid::Clear, 0.4), "what shines through comes last");
    // Its sides have four corners, so the line across them is none of it.
    assert_eq!(model.edges().unwrap().len(), 12 * 2 * 4, "each edge once, though two colours meet there");

    let mut model = Model::new(Format::Obj, bytes);
    assert!(matches!(model.shape(), Ok(Step::Needs(_))));
    model.given(vec![None]);
    let Ok(Step::Shape(shape)) = model.shape() else { panic!() };
    assert_eq!((shape.known.triangles, shape.known.missing.len()), (12, 1));
}

#[test]
fn ply_has_colours_or_is_a_cloud() {
    let made_ = made("a.ply", &ply_text()).unwrap();
    assert_eq!((made_.known.triangles, sides_of(&made_.known)), (12, [1.0; 3]));
    assert!(made_.corners.iter().any(|c| c.color == [255, 0, 0, 255]) && made_.corners.iter().any(|c| c.color == [255; 4]));
    let cloud = made("a.ply", &cloud(5000)).unwrap();
    assert_eq!((cloud.known.triangles, cloud.known.points, cloud.known.can_edge), (0, 5000, false));
    let [w, d, h] = sides_of(&cloud.known);
    assert!([w, d, h].iter().all(|n| (n - 2.0).abs() < 0.02), "far from the middle of the world it is still fine: {w} {d} {h}");
}

#[test]
fn scenes_stand_where_their_nodes_say() {
    let made_ = made("a.glb", &glb()).unwrap();
    let known = &made_.known;
    assert_eq!((known.title.as_str(), known.author.as_str(), known.format.as_str(), known.triangles), ("Two boxes", "Somebody", "GLB", 24));
    assert_eq!((known.low, known.high, known.stands), ([10.0, 0.0, 0.0], [16.0, 2.0, 2.0], false));
    assert_eq!((made_.parts.len(), made_.pictures.len(), made_.parts[1].paint.solid), (2, 1, Solid::Clear));
    let green = made_.parts[1].paint.color[1];
    assert!((green - 0.485).abs() < 0.01, "it counts light: {green}");
    assert!(made_.pack().is_sound());

    // With its numbers and its picture in other files.
    let (text, behind) = scene(r#"{"uri":"pictures/a%20b.png"}"#, Some("numbers.bin"));
    let mut model = Model::new(Format::Gltf, text.clone().into_bytes());
    let Ok(Step::Needs(names)) = model.shape() else { panic!() };
    assert_eq!(names, ["numbers.bin", "pictures/a%20b.png"]);
    model.given(vec![Some(behind), None]);
    let Ok(Step::Shape(shape)) = model.shape() else { panic!() };
    assert_eq!((shape.known.triangles, &shape.known.missing[..]), (24, &["pictures/a%20b.png".to_owned()][..]));
    let mut model = Model::new(Format::Gltf, text.into_bytes());
    let _ = model.shape();
    model.given(vec![None, None]);
    assert_eq!(model.shape().err(), Some(Trouble::Parts));
}

#[test]
fn prints_are_put_together() {
    let made_ = made("a.3mf", &threes_of_print()).unwrap();
    let known = &made_.known;
    assert_eq!((known.title.as_str(), known.author.as_str(), known.unit.as_deref(), known.stands), ("Nuts & bolts", "Somebody", Some("mm"), true));
    assert_eq!((known.triangles, known.low, known.high), (24, [80.0, 50.0, 0.0], [100.0, 60.0, 10.0]), "turned and moved");
    let colors: std::collections::HashSet<[u8; 4]> = made_.corners.iter().map(|c| c.color).collect();
    assert_eq!(colors, [[255, 128, 0, 255], [32, 96, 192, 255]].into());
}

#[test]
fn a_face_with_a_bay_is_cut_well() {
    // An L on the ground. Its surface tells whether something was filled that is none of it.
    let text = "v 0 0 0\nv 3 0 0\nv 3 1 0\nv 1 1 0\nv 1 3 0\nv 0 3 0\nf 1 2 3 4 5 6\n";
    let made_ = made("a.obj", text.as_bytes()).unwrap();
    let size: f32 = made_.triangles.chunks_exact(3).map(|t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|n| made_.corners[n as usize].at);
        cross(minus(b, a), minus(c, a))[2] / 2.0
    }).sum();
    assert_eq!((made_.triangles.len() / 3, size, made_.edges().len()), (4, 5.0, 12));
}

/// Nothing that a file says may bring it down, or make what is not sound.
#[test]
fn damaged_ones_do_no_harm() {
    let [(_, obj), (_, mtl), _] = obj();
    let (text, _) = scene(r#"{"uri":"data:image/png;base64,AAAA"}"#, Some("data:,"));
    let all = [("a.stl", stl([1.0, 2.0, 3.0])), ("b.stl", stl_text([1.0; 3])), ("a.obj", obj), ("a.ply", ply_text()), ("b.ply", cloud(40)), ("a.glb", glb()), ("a.gltf", text.into_bytes()), ("a.3mf", threes_of_print())];
    let since = Instant::now();
    let mut seed = 7u64;
    let mut next = |most: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % most.max(1)
    };
    let (mut good, mut bad) = (0, 0);
    let mut try_one = |name: &str, bytes: &[u8]| {
        let head = &bytes[..bytes.len().min(4096)];
        let Some(format) = Format::of(head, bytes.len() as u64, name) else { return };
        let mut model = Model::new(format, bytes.to_vec());
        for _ in 0..4 {
            match model.shape() {
                Ok(Step::Needs(names)) => model.given(names.iter().map(|n| n.ends_with("mtl").then(|| mtl.clone())).collect()),
                Ok(Step::Shape(shape)) => {
                    assert!(shape.is_sound(), "{name}");
                    let _ = model.edges();
                    good += 1;
                    break;
                }
                Err(_) => {
                    bad += 1;
                    break;
                }
            }
        }
    };
    for (name, bytes) in &all {
        for n in 0..60 {
            try_one(name, &bytes[..bytes.len() * n / 60]);
        }
        for _ in 0..250 {
            let mut other = bytes.clone();
            for _ in 0..=next(4) {
                let at = next(other.len());
                other[at] = next(256) as u8;
            }
            try_one(name, &other);
        }
    }
    // One that says that it is endless.
    try_one("a.ply", b"ply\nformat ascii 1.0\nelement vertex 4000000000\nproperty float x\nproperty float y\nproperty float z\nend_header\n1 2 3\n");
    try_one("a.gltf", br#"{"nodes":[{"children":[0,0,0]}],"scenes":[{"nodes":[0]}]}"#);
    assert!(good > 300 && bad > 300, "{good} {bad}");
    assert!(since.elapsed() < Duration::from_secs(20), "{:?}", since.elapsed());
}

#[test]
fn the_small_picture_shows_it() {
    let point = |all: &[u8], x: usize, y: usize| -> [u8; 4] { all[(y * 64 + x) * 4..][..4].try_into().unwrap() };
    let made_ = made("a.3mf", &threes_of_print()).unwrap();
    let all = cover::draw(&made_, 64);
    assert_eq!(point(&all, 1, 1)[3], 0, "nothing around it");
    let [r, g, b, a] = point(&all, 32, 40);
    assert!(a == 255 && r > g && g > b, "orange in front: {r} {g} {b} {a}");
    let seen = |name, bytes: &[u8]| cover::draw(&made(name, bytes).unwrap(), 64).chunks_exact(4).filter(|p| p[3] > 0).count();
    assert!(seen("a.ply", &cloud(5000)) > 1000 && seen("a.glb", &glb()) > 500);
    assert!(cover::cover(stl([1.0; 3]), "a.stl").unwrap().starts_with(b"\x89PNG"));
}

pub fn write(folder: &Path, files: &[(&str, Vec<u8>)]) {
    for (name, bytes) in files {
        let file = folder.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
}

fn answer(writing: &Writing) -> Came {
    let since = Instant::now();
    loop {
        if let Some(came) = writing.take().pop() {
            return came;
        }
        assert!(since.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_other_process_reads_one_with_its_files() {
    let folder = Scratch::new("viewer models");
    write(&folder, &obj());
    let writing = Writing::open(folder.join("box.obj"), Wish::default(), || ());
    assert!(matches!(answer(&writing), Came::Open(Ok(f)) if (f.how, f.other) == (How::Model, Some(How::Model))));
    writing.ask(Want::Shape, false);
    let Came::Answer(_, Ok(Answer::Shape(shape))) = answer(&writing) else { panic!() };
    assert_eq!((shape.known.triangles, shape.pictures.len(), shape.known.missing.len(), shape.bytes.len() as u64), (12, 1, 0, shape.long()));
    writing.ask(Want::Edges, false);
    assert!(matches!(answer(&writing), Came::Answer(_, Ok(Answer::Edges { bytes, .. })) if bytes.len() == 96));
    let lines = Writing::open(folder.join("box.obj"), Wish { how: Some(How::Lines), ..Default::default() }, || ());
    assert!(matches!(answer(&lines), Came::Open(Ok(f)) if (f.how, f.other) == (How::Lines, Some(How::Model))));
}

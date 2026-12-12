//! The fingerprint of a film: the same on every device for the same file, from three small pieces of it.

use super::keys::hex;
use ring::digest::{Context, SHA256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const PIECE: u64 = 64 << 10;

/// Its size and fingerprint.
pub fn of(path: &Path) -> std::io::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut sum = Context::new(&SHA256);
    sum.update(&size.to_be_bytes());
    let places: &[(u64, u64)] = &if size < 3 * PIECE { vec![(0, size)] } else { vec![(0, PIECE), (size / 2, PIECE), (size - PIECE, PIECE)] };
    let mut piece = Vec::new();
    for (at, length) in places {
        piece.clear();
        file.seek(SeekFrom::Start(*at))?;
        (&file).take(*length).read_to_end(&mut piece)?;
        sum.update(&piece);
    }
    Ok((size, hex(&sum.finish().as_ref()[..16])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_file_has_the_same_print() {
        let folder = crate::scratch::Scratch::new("print");
        let path = folder.join("film");
        let print = |bytes: &[u8]| {
            std::fs::write(&path, bytes).unwrap();
            of(&path).unwrap()
        };
        let film: Vec<u8> = (0..300_000u32).map(|i| (i * 7 / 5) as u8).collect();
        let whole = print(&film);
        // The phone app has the same number in its test.
        assert_eq!(whole, (300_000, "b8933735c8127110287c5a3e439d4d41".into()));
        assert_eq!(print(b"short").1, "942f80361978b31a49115f581f7c3a83");
        let mut other = film.clone();
        other[150_010] ^= 1;
        assert_ne!(print(&other), whole);
        assert_ne!(print(&film[..299_999]), whole);
    }
}

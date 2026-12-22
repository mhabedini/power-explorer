//! How somebody likes to read books: how large the letters are, and on which ground. It stays for all of them.

use crate::places;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Ground {
    /// As everything else in the window.
    #[default]
    Window,
    Light,
    Sepia,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reading {
    pub size: f32,
    pub ground: Ground,
}

impl Default for Reading {
    fn default() -> Self {
        Self { size: 16.0, ground: Ground::Window }
    }
}

fn list() -> PathBuf {
    // Tests do not touch what the user has.
    #[cfg(test)]
    if let Some(folder) = crate::scratch::home("viewer reading") {
        let _ = std::fs::create_dir_all(&folder);
        return folder.join("reading.json");
    }
    places::data().join("reading.json")
}

fn all() -> MutexGuard<'static, Option<Reading>> {
    static ALL: Mutex<Option<Reading>> = Mutex::new(None);
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

fn read(text: &[u8]) -> Reading {
    let read: Reading = serde_json::from_slice(text).unwrap_or_default();
    if (6.0..=80.0).contains(&read.size) { read } else { Reading { size: Reading::default().size, ..read } }
}

/// A small file, which is read once.
pub fn get() -> Reading {
    *all().get_or_insert_with(|| std::fs::read(list()).map(|t| read(&t)).unwrap_or_default())
}

pub fn change(does: impl FnOnce(&mut Reading)) {
    let before = get();
    let mut now = before;
    does(&mut now);
    if now == before {
        return;
    }
    *all() = Some(now);
    std::thread::spawn(|| {
        // The last one that writes has what is wanted by then.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(text) = serde_json::to_vec(&get()) {
            let _ = places::write_safely(&list(), &text);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_files_do_no_harm() {
        assert_eq!(read(b""), Reading::default());
        assert_eq!(read(b"{\"ground\":\"Sepia\"}"), Reading { ground: Ground::Sepia, ..Default::default() });
        assert_eq!(read(b"{\"size\":1e9,\"ground\":\"Dark\"}"), Reading { size: 16.0, ground: Ground::Dark });
    }
}

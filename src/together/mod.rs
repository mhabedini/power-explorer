//! Watch Together: a room in which friends see the same film at the same time, each on their own
//! computer. What goes between them, and why, is in docs/design/watch-together.md.

pub mod call;
mod dht;
pub mod door;
pub mod give;
pub mod keys;
mod net;
mod pipe;
pub mod print;
pub mod room;

pub use keys::{Secret, random as random_bytes};
pub use net::Search;
use room::Room;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

/// Rooms reach only as far as the network at home. Over the internet two people often cannot connect without a server that
/// passes everything on, and there is none. With `true` they search for each other in the public network of torrents, too.
pub const INTERNET: bool = false;

pub(crate) fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// Milliseconds of a clock that only goes forward.
pub fn clock() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    // Not from zero, so that what was a while ago has a time too.
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1_000_000_000
}

/// A room that one is in. Dropping it leaves.
pub struct Together {
    room: Arc<Mutex<Room>>,
    search: Arc<Mutex<Search>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub since: Instant,
}

impl Together {
    /// Opens a room, or joins the one of a link. `near` is where that says that the friend is at home.
    pub fn new(name: &str, secret: Option<Secret>, near: Vec<SocketAddr>, wake: impl Fn() + Send + 'static) -> Self {
        // A program of its own beside the user's, for tests, stays on this computer.
        Self::with(name, secret, near, crate::places::is_apart(), wake)
    }

    fn with(name: &str, secret: Option<Secret>, near: Vec<SocketAddr>, local: bool, wake: impl Fn() + Send + 'static) -> Self {
        let room = Arc::new(Mutex::new(Room::new(secret.unwrap_or_else(Secret::new), name, local)));
        let (search, stop) = (Arc::default(), Arc::new(AtomicBool::new(false)));
        let thread = std::thread::spawn({
            let (room, search, stop) = (room.clone(), Arc::clone(&search), stop.clone());
            move || net::run(room, search, stop, local, near, wake)
        });
        Self { room, search, stop, thread: Some(thread), since: Instant::now() }
    }

    /// Held only for a moment, as the network waits meanwhile.
    pub fn room(&self) -> MutexGuard<'_, Room> {
        lock(&self.room)
    }

    pub fn search(&self) -> Search {
        *lock(&self.search)
    }

    /// The talk of the people in it.
    pub fn call(&self, wake: impl Fn() + Send + Sync + 'static) -> call::Call {
        call::Call::new(self.room.clone(), wake)
    }

    #[cfg(test)]
    pub fn secret(&self) -> Secret {
        self.room().secret.clone()
    }
}

impl Drop for Together {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

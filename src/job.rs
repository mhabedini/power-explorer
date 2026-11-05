//! A cancellable background task that publishes live progress and one final result.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

pub struct Job<L, R> {
    live: Arc<Mutex<L>>,
    stop: Arc<AtomicBool>,
    result: Receiver<R>,
}

/// The task's side of a [`Job`].
pub struct Progress<L> {
    live: Arc<Mutex<L>>,
    stop: Arc<AtomicBool>,
}

impl<L: Default + Clone + Send + 'static, R: Send + 'static> Job<L, R> {
    pub fn start(task: impl FnOnce(&Progress<L>) -> R + Send + 'static) -> Self {
        let live = Arc::new(Mutex::new(L::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, result) = channel();
        let progress = Progress { live: live.clone(), stop: stop.clone() };
        std::thread::spawn(move || {
            let _ = tx.send(task(&progress));
        });
        Self { live, stop, result }
    }

    pub fn live(&self) -> L {
        self.live.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// `None` while running. `Some(Err)` if the task crashed.
    pub fn poll(&self) -> Option<Result<R, &'static str>> {
        use std::sync::mpsc::TryRecvError::*;
        match self.result.try_recv() {
            Ok(r) => Some(Ok(r)),
            Err(Empty) => None,
            Err(Disconnected) => Some(Err("The test stopped unexpectedly.")),
        }
    }

    pub fn wait(&self) -> Option<R> {
        self.result.recv().ok()
    }
}

impl<L, R> Job<L, R> {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl<L, R> Drop for Job<L, R> {
    fn drop(&mut self) {
        self.stop();
    }
}

impl<L> Progress<L> {
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn update(&self, change: impl FnOnce(&mut L)) {
        change(&mut self.live.lock().unwrap_or_else(|e| e.into_inner()));
    }
}

/// Something looked up on a thread of its own, because the answer can take seconds: a drive that
/// sleeps, a service that hangs.
#[derive(Default)]
pub struct Later<T> {
    value: T,
    coming: Option<Receiver<T>>,
}

impl<T: Send + 'static> Later<T> {
    pub fn look(&mut self, ctx: &eframe::egui::Context, find: impl FnOnce() -> T + Send + 'static) {
        if self.coming.is_none() {
            let (tell, coming) = channel();
            let wake = ctx.clone();
            std::thread::spawn(move || {
                let _ = tell.send(find());
                wake.request_repaint();
            });
            self.coming = Some(coming);
        }
    }

    /// The answer, once, and what there was before in its place.
    pub fn take(&mut self) -> T
    where
        T: Default,
    {
        self.get();
        std::mem::take(&mut self.value)
    }

    pub fn is_coming(&self) -> bool {
        self.coming.is_some()
    }

    /// The last answer.
    pub fn get(&mut self) -> &T {
        if let Some(found) = self.coming.as_ref().and_then(|c| c.try_recv().ok()) {
            self.value = found;
            self.coming = None;
        }
        &self.value
    }
}

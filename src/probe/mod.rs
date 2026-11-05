//! Reads what the machine says about itself. Nothing here changes the laptop.

pub mod battery;
pub mod ownership;
pub mod sensors;
pub mod specs;
pub mod storage;
pub mod wmi;

use crate::model::{Outcome, TestId};
use serde::Serialize;
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone, Debug, Serialize)]
pub enum Probe {
    Specs(Box<specs::Specs>),
    Battery(Vec<battery::Battery>),
    Storage(Vec<storage::Drive>),
    Ownership(ownership::Ownership),
}

impl Probe {
    pub fn id(&self) -> TestId {
        match self {
            Probe::Specs(_) => TestId::Specs,
            Probe::Battery(_) => TestId::Battery,
            Probe::Storage(_) => TestId::Storage,
            Probe::Ownership(_) => TestId::Ownership,
        }
    }

    pub fn outcome(&self) -> Outcome {
        match self {
            Probe::Specs(s) => s.outcome(),
            Probe::Battery(b) => battery::outcome(b, crate::win::is_portable()),
            Probe::Storage(d) => storage::outcome(d),
            Probe::Ownership(o) => o.outcome(),
        }
    }
}

/// Runs every probe on its own thread, so one slow WMI class does not hold up the rest.
pub fn start(wake: impl Fn() + Clone + Send + 'static) -> Receiver<Probe> {
    let (tx, rx) = channel();
    let probes: [fn() -> Probe; 4] = [
        || Probe::Specs(Box::new(specs::read())),
        || Probe::Battery(battery::read()),
        || Probe::Storage(storage::read()),
        || Probe::Ownership(ownership::read()),
    ];
    for probe in probes {
        let (tx, wake) = (tx.clone(), wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send(probe());
            wake();
        });
    }
    rx
}

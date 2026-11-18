//! Runs without a window, for automated checks: `windows-toolbox --probe out.json` and
//! `windows-toolbox --stress out.json`.

use crate::model::{Outcome, Results, Status};
use crate::{probe, stress};
use serde::Serialize;

pub fn probe(path: &str) -> std::io::Result<()> {
    #[derive(Serialize)]
    struct Dump {
        probes: Vec<probe::Probe>,
        results: Results,
    }
    let mut dump = Dump { probes: Vec::new(), results: Results::default() };
    for p in probe::start(|| ()) {
        dump.results.set(p.id(), p.outcome());
        dump.probes.push(p);
    }
    write(path, &dump)
}

/// One load at a time, so that they do not slow each other down.
pub fn stress(path: &str) -> std::io::Result<()> {
    let crashed = || Outcome::new(Status::Fail, "crashed");
    let outcomes = [
        ("cpu", stress::cpu::start(15).wait().unwrap_or_else(crashed)),
        ("ram", stress::ram::start(1).wait().unwrap_or_else(crashed)),
        ("drive", stress::drive::start(None).wait().unwrap_or_else(crashed)),
        ("gpu", stress::gpu::start(15).wait().unwrap_or_else(crashed)),
    ];
    write(path, &outcomes)
}

fn write(path: &str, value: &impl Serialize) -> std::io::Result<()> {
    std::fs::write(path, serde_json::to_string_pretty(value)?)
}

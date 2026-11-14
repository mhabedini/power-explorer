//! Ports, tried by plugging things in.

use super::body::{Answer, Checklist, Item};
use super::{Cx, Evidence, Page, small};
use crate::device::ports::{Snapshot, UsbDevice, short_port, watch};
use crate::job::Job;
use crate::ui;
use eframe::egui::{self, Ui};
use std::collections::BTreeMap;
use std::time::Duration;

const BY_HAND: [Item; 4] = [
    ("Headphone socket", "Sound in both ears, no crackle when you turn the plug"),
    ("HDMI or DisplayPort", "Picture on another screen"),
    ("Network socket", "Lights up with a cable"),
    ("Memory card slot", "Card appears as a drive"),
];

#[derive(Default)]
pub struct Ports {
    job: Option<Job<Snapshot, ()>>,
    previous: Option<Snapshot>,
    /// Physical port to the last device seen in it.
    used: BTreeMap<String, UsbDevice>,
    log: Vec<String>,
    charger_on: bool,
    charger_off: bool,
    by_hand: Checklist,
}

impl Ports {
    fn compare(&mut self, now: Snapshot) {
        let Some(before) = self.previous.replace(now.clone()) else { return };
        for d in now.usb.iter().filter(|d| !before.usb.contains(d)) {
            // Parts inside a plugged-in hub or dock share the socket of the hub itself.
            let nested = now.usb.iter().any(|other| d.port.starts_with(&format!("{}#", other.port)));
            if !nested {
                self.log.push(format!("{} in USB port {}", d.name, short_port(&d.port)));
                self.used.insert(d.port.clone(), d.clone());
            }
        }
        for d in before.usb.iter().filter(|d| !now.usb.contains(d)) {
            if self.used.contains_key(&d.port) {
                self.log.push(format!("{} removed from USB port {}", d.name, short_port(&d.port)));
            }
        }
        for bit in 0..26 {
            let mask = 1 << bit;
            if now.drives & mask != 0 && before.drives & mask == 0 {
                self.log.push(format!("Drive {}: appeared", (b'A' + bit as u8) as char));
            }
        }
        if now.screens > before.screens {
            self.log.push("Another screen was connected".into());
            self.by_hand.set(1, Answer::Good);
        }
        match (before.charger, now.charger) {
            (Some(false), Some(true)) => self.log.push("Charger connected".into()),
            (Some(true), Some(false)) => self.log.push("Charger disconnected".into()),
            _ => {}
        }
    }
}

impl Page for Ports {
    fn show(&mut self, ui: &mut Ui, _cx: &mut Cx) {
        ui::title(
            ui,
            "Ports",
            "Move one USB stick through every USB port, and wait for each to show up here. Then plug the charger in and out.",
        );
        let Some(job) = &self.job else { return };
        let now = job.live();
        ui.ctx().request_repaint_after(Duration::from_millis(300));
        if now.ready {
            self.charger_on |= now.charger == Some(true);
            self.charger_off |= now.charger == Some(false);
            self.compare(now);
        }
        ui::panel(ui, |ui| {
            let count = self.used.len();
            let text = if count == 1 { "1 USB port works".to_owned() } else { format!("{count} USB ports work") };
            ui::text(ui, &text, 20.0, true, ui::c().ink);
            small(ui, "Count the ports on the case. The numbers should match. Wiggle the plug gently: it should not disconnect.");
            for (port, d) in &self.used {
                ui::step(ui, true, &format!("Port {}: {}", short_port(port), d.name));
            }
            let charger = match (self.charger_on, self.charger_off) {
                (true, true) => "Charger: seen both plugged in and unplugged",
                (true, false) => "Charger: plugged in. Unplug it to test the switch to battery",
                (false, true) => "Charger: not plugged in yet",
                _ => "Charger: not known yet",
            };
            ui::step(ui, self.charger_on && self.charger_off, charger);
        });
        if !self.log.is_empty() {
            for line in self.log.iter().rev().take(4) {
                small(ui, line);
            }
        }
        ui::section(ui, "The other sockets");
        self.by_hand.show(ui, &BY_HAND);
    }

    fn enter(&mut self, _ctx: &egui::Context) {
        self.previous = None;
        self.job = Some(watch());
    }

    fn leave(&mut self) {
        self.job = None;
    }

    fn evidence(&self) -> Option<Evidence> {
        let seen = match (self.charger_on, self.charger_off) {
            (true, true) => "plugging and unplugging seen",
            (true, false) => "seen plugged in",
            _ => "not seen",
        };
        let mut details = vec![
            ("USB ports that worked".to_owned(), self.used.len().to_string()),
            ("Charger".to_owned(), seen.to_owned()),
        ];
        details.extend(self.by_hand.details(&BY_HAND));
        Some(Evidence {
            tried: !self.used.is_empty(),
            good: format!("{} USB ports worked, and no socket had a fault.", self.used.len()),
            problems: self.by_hand.problems(&BY_HAND),
            details,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(port: &str) -> UsbDevice {
        UsbDevice { id: format!("USB\\{port}"), name: "Stick".into(), port: port.into() }
    }
    fn snapshot(ports: &[&str]) -> Snapshot {
        Snapshot { ready: true, usb: ports.iter().map(|p| device(p)).collect(), ..Default::default() }
    }

    #[test]
    fn only_sockets_used_during_the_test_count() {
        let mut p = Ports::default();
        p.compare(snapshot(&["A#USB(1)"])); // The built-in camera, say.
        p.compare(snapshot(&["A#USB(1)", "A#USB(2)"]));
        p.compare(snapshot(&["A#USB(1)"]));
        p.compare(snapshot(&["A#USB(1)", "A#USB(2)"])); // Same socket again.
        p.compare(snapshot(&["A#USB(1)", "A#USB(3)"]));
        assert_eq!(p.used.len(), 2);
    }

    #[test]
    fn a_hub_is_one_socket() {
        let mut p = Ports::default();
        p.compare(snapshot(&[]));
        p.compare(snapshot(&["A#USB(4)", "A#USB(4)#USB(1)", "A#USB(4)#USB(2)"]));
        assert_eq!(p.used.len(), 1);
    }
}

//! How to reach the developer: a part of the settings. Power Explorer sends nothing itself. It opens an email in the program
//! that the user has for that, with all that it says to be read and changed first.

use crate::icons::Icon;
use crate::{tray, ui, win};
use eframe::egui::Ui;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const ADDRESS: &str = "mhaabedini@gmail.com";
pub const CODE: &str = "https://github.com/mhabedini/power-explorer";
const ISSUES: &str = "https://github.com/mhabedini/power-explorer/issues";

/// Windows had no program for emails when it was asked for one.
static NO_PROGRAM: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub struct Page {
    copied: Option<Instant>,
}

/// In English, as the developer reads all of them.
pub const OWN_APP: &str = "Hello,\n\nWhat the app should do: \n\nWho will use it: \n\nWhere it should run: \n\nWhen I need it: \n\nWhat I can spend: \n\n";
pub const CLAUDE: &str = "Hello,\n\nI like Power Explorer and would like to buy you a Claude. How can I pay?\n\n";

/// With what is needed to look into a mistake.
fn letter() -> String {
    let build = win::reg_string(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").unwrap_or_default();
    let windows = if build.parse().is_ok_and(|b: u32| b >= 22_000) { "11" } else { "10" };
    format!("Hello,\n\n\n\nPower Explorer {}, Windows {windows} ({build})\n", env!("CARGO_PKG_VERSION"))
}

fn link(subject: &str, text: &str) -> String {
    let safe = |t: &str| -> String {
        let one = |b: u8| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") };
        t.replace('\n', "\r\n").bytes().map(one).collect()
    };
    format!("mailto:{ADDRESS}?subject={}&body={}", safe(subject), safe(text))
}

/// Finding the program may take a moment.
fn write(subject: &str, text: &str) {
    let link = link(subject, text);
    std::thread::spawn(move || {
        NO_PROGRAM.store(win::with_shell(|| win::shell_open(&link)).is_err(), Relaxed);
        tray::wake();
    });
}

impl Page {
    pub fn settings(&mut self, ui: &mut Ui) {
        ui::section(ui, "Contact");
        let note = match NO_PROGRAM.load(Relaxed) {
            true => "Windows found no program for emails. Copy the address, and write from where you like.".to_owned(),
            false => format!("Mistakes, ideas and questions are welcome: {ADDRESS}"),
        };
        ui::setting(ui, Some(Icon::Contact), "Write to the developer", &note, 320.0, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui::secondary(ui, "Write an email").clicked() {
                write("Power Explorer", &letter());
            }
            const SAYS: Duration = Duration::from_secs(2);
            let copied = self.copied.is_some_and(|t| t.elapsed() < SAYS);
            if copied {
                ui.ctx().request_repaint_after(SAYS / 4);
            }
            if ui::secondary(ui, if copied { "Copied" } else { "Copy the address" }).clicked() {
                win::copy_text(ADDRESS);
                self.copied = Some(Instant::now());
            }
        });
        let note = "The developer makes an app for you, as paid work. Write what it should do.";
        ui::setting(ui, Some(Icon::OwnApp), "Have your own app built", note, 220.0, |ui| {
            if ui::secondary(ui, "Write about your app").clicked() {
                write("A new app", OWN_APP);
            }
        });
        let note = "Power Explorer costs nothing. If you like it, buy the developer a Claude, the way others buy a coffee.";
        ui::setting(ui, Some(Icon::Cup), "Buy me a Claude", note, 180.0, |ui| {
            if ui::secondary(ui, "Write an email").clicked() {
                write("A Claude for the developer", CLAUDE);
            }
        });
        let note = "It is open source. If you like it, give it a star at the top of the page, so that others find it too.";
        ui::setting(ui, Some(Icon::Logo), "Power Explorer on GitHub", note, 180.0, |ui| {
            if ui::secondary(ui, "Give it a star").clicked() {
                super::cards::no_star();
                std::thread::spawn(|| win::with_shell(|| win::shell_open(CODE)));
            }
        });
        ui::setting(ui, Some(Icon::Guide), "Ask on GitHub", "Everybody can read the question and the answer there.", 180.0, |ui| {
            if ui::secondary(ui, "Open the page").clicked() {
                std::thread::spawn(|| win::with_shell(|| win::shell_open(ISSUES)));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_is_a_link_that_every_program_reads() {
        assert_eq!(link("A new app", "Hi & bye?\nپ"), "mailto:mhaabedini@gmail.com?subject=A%20new%20app&body=Hi%20%26%20bye%3F%0D%0A%D9%BE");
        let text = letter();
        assert!(text.contains(env!("CARGO_PKG_VERSION")) && text.contains("Windows 1") && !text.contains("()"), "{text}");
        // Windows takes no longer ones.
        for text in [&text, OWN_APP, CLAUDE] {
            assert!(link("A Claude for the developer", text).len() < 2000);
        }
    }
}

//! In the place of Explorer: folders and drives that are opened anywhere in Windows, and the keys
//! Windows+E, open here. Only when the user turns it on, and only for that user. What was there before
//! comes back when it is turned off.

use crate::win;
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

/// The windows that Explorer opens by itself, as with Windows+E.
const OPENER: &str = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow";
const KINDS: [&str; 2] = ["Directory", "Drive"];
const BEFORE: &str = r"Windows Toolbox Explorer\Before";

fn exe() -> Result<String, String> {
    std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}

/// Whether it is this program, wherever it lies now.
pub fn is_on() -> bool {
    exe().is_ok_and(|exe| on_in("", &exe))
}

fn on_in(corner: &str, exe: &str) -> bool {
    win::own_string(&format!(r"{corner}Classes\Directory\shell\open\command"), "").is_some_and(|c| c.to_lowercase().starts_with(&format!("\"{}\"", exe.to_lowercase())))
}

pub fn turn(on: bool) -> Result<(), String> {
    if on {
        let exe = exe()?;
        // Half of it would leave folders that open nothing.
        if let Err(why) = put_in("", &exe) {
            take_out("", &exe);
            return Err(why);
        }
    } else {
        take_out("", &exe()?);
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

/// When the program is removed. Without it no folder would open any more.
pub fn forget() {
    if is_on() {
        let _ = turn(false);
    }
}

/// Every text that is changed: its key, its name, and what it says then.
fn entries(exe: &str) -> Vec<(String, &'static str, String)> {
    let mut all = Vec::new();
    for kind in KINDS {
        let shell = format!(r"Classes\{kind}\shell");
        let command = format!(r"{shell}\open\command");
        all.push((command.clone(), "", format!("\"{exe}\" --folder \"%1\"")));
        // Otherwise the part of Explorer would answer instead of the command.
        all.push((command, "DelegateExecute", String::new()));
        // Last, so that nothing points to a command that is not there.
        all.push((shell, "", "open".to_owned()));
    }
    let command = format!(r"Classes\{OPENER}\command");
    all.push((command.clone(), "", format!("\"{exe}\" --folder")));
    all.push((command, "DelegateExecute", String::new()));
    all
}

fn put_in(corner: &str, exe: &str) -> Result<(), String> {
    let fresh = !on_in(corner, exe);
    for (n, (key, name, value)) in entries(exe).into_iter().enumerate() {
        let key = format!("{corner}{key}");
        // Another file manager may have had the place.
        if fresh && let Some(old) = win::own_string(&key, name) {
            win::set_own_string(&format!("{corner}{BEFORE}"), &n.to_string(), Some(&old));
        }
        if !win::set_own_string(&key, name, Some(&value)) {
            return Err("Windows did not allow the change.".into());
        }
    }
    Ok(())
}

fn take_out(corner: &str, exe: &str) {
    let all = entries(exe);
    // First what points to the commands.
    for (n, (key, name, value)) in all.iter().enumerate().rev() {
        let key = format!("{corner}{key}");
        let old = win::own_string(&format!("{corner}{BEFORE}"), &n.to_string());
        // What someone else has written meanwhile stays.
        if win::own_string(&key, name).as_ref() == Some(value) {
            win::set_own_string(&key, name, old.as_deref());
        }
    }
    // Then the empty keys. One with something in it stays.
    for key in KINDS.iter().map(|k| format!(r"Classes\{k}\shell\open")).chain([format!(r"Classes\{OPENER}")]) {
        let command = format!(r"{corner}{key}\command");
        if win::own_string(&command, "").is_none() {
            win::drop_empty_own_key(&command);
            win::drop_empty_own_key(&format!("{corner}{key}"));
        }
    }
    win::drop_own_key(&format!("{corner}Windows Toolbox Explorer"));
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\x y\WindowsToolbox.exe";

    /// In a corner of the registry of its own.
    #[test]
    fn the_place_is_taken_and_given_back() {
        let corner = format!(r"Power Explorer test explorer {}\", std::process::id());
        let read = |key: &str, name: &str| win::own_string(&format!("{corner}{key}"), name);
        let command = r"Classes\Directory\shell\open\command";
        assert!(!on_in(&corner, EXE));
        put_in(&corner, EXE).unwrap();
        // Twice is the same as once.
        put_in(&corner, EXE).unwrap();
        assert!(on_in(&corner, EXE) && !on_in(&corner, r"C:\other.exe"));
        assert_eq!(read(command, "").as_deref(), Some(r#""C:\x y\WindowsToolbox.exe" --folder "%1""#));
        assert_eq!(read(command, "DelegateExecute").as_deref(), Some(""));
        assert_eq!(read(r"Classes\Drive\shell", "").as_deref(), Some("open"));
        assert!(read(&format!(r"Classes\{OPENER}\command"), "").is_some());
        take_out(&corner, EXE);
        assert!(!on_in(&corner, EXE));
        for (key, name, _) in entries(EXE) {
            assert_eq!(read(&key, name), None, "{key} {name}");
        }
        assert!(!win::has_own_key(&format!(r"{corner}Classes\Directory\shell\open")));

        // The choice from before comes back.
        win::set_own_string(&format!(r"{corner}Classes\Directory\shell"), "", Some("other"));
        win::set_own_string(&format!(r"{corner}Classes\Directory\shell\other\command"), "", Some("other.exe"));
        put_in(&corner, EXE).unwrap();
        assert_eq!(read(r"Classes\Directory\shell", "").as_deref(), Some("open"));
        take_out(&corner, EXE);
        assert_eq!(read(r"Classes\Directory\shell", "").as_deref(), Some("other"));
        assert_eq!(read(r"Classes\Directory\shell\other\command", "").as_deref(), Some("other.exe"));
        win::drop_own_key(corner.trim_end_matches('\\'));
    }
}

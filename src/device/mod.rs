//! Talks to the parts that the buyer tries by hand.

pub mod audio;
pub mod brightness;
pub mod camera;
pub mod keyboard;
pub mod listen;
pub mod ports;
pub mod wireless;

/// These use the real devices of the machine they run on: `cargo test -- --ignored`.
#[cfg(test)]
mod hardware {
    use super::*;
    use std::time::Duration;

    #[test]
    #[ignore]
    fn the_key_hook_sees_a_key_and_lets_go_afterwards() {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        // F24 is on no keyboard and does nothing in any program.
        let press = |up: bool| unsafe {
            let mut input = INPUT { r#type: INPUT_KEYBOARD, ..Default::default() };
            input.Anonymous.ki = KEYBDINPUT {
                wVk: VK_F24,
                wScan: 0x76,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                ..Default::default()
            };
            SendInput(&[input], size_of::<INPUT>() as i32);
        };
        let hook = keyboard::KeyHook::install(Default::default()).expect("hook");
        press(false);
        press(true);
        std::thread::sleep(Duration::from_millis(100));
        assert!(hook.take().is_empty(), "must ignore keys until told to capture");
        hook.capture(true);
        press(false);
        press(true);
        std::thread::sleep(Duration::from_millis(100));
        let seen: Vec<_> =
            hook.take().iter().filter(|e| e.vk == VK_F24.0).map(|e| (e.key, e.down)).collect();
        assert_eq!(seen, [(0x76, true), (0x76, false)]);
        drop(hook);

        // As in the program: its own window is in front, and the window library has asked for raw keys. That kept every key from the hook.
        use windows::Win32::UI::Input::RIDEV_DEVNOTIFY;
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::w;
        unsafe {
            let before = GetForegroundWindow();
            let window = CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP | WS_VISIBLE, 0, 0, 1, 1, None, None, None, None).unwrap();
            let _ = SetForegroundWindow(window);
            let pump = || {
                for _ in 0..10 {
                    let mut message = MSG::default();
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&message);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            };
            pump();
            let in_front = GetForegroundWindow() == window;
            keyboard::raw_keys(RIDEV_DEVNOTIFY, window).unwrap();
            let hook = keyboard::KeyHook::install(Default::default()).expect("hook");
            hook.capture(true);
            press(false);
            press(true);
            pump();
            let seen = hook.take().iter().filter(|e| e.vk == VK_F24.0).count();
            let _ = SetForegroundWindow(before);
            let _ = DestroyWindow(window);
            assert!(in_front, "the window did not come to the front, so this shows nothing");
            assert_eq!(seen, 2);
        }
    }

    #[test]
    #[ignore]
    fn the_speakers_open_and_play_silence() {
        let player = audio::Player::recording(vec![0.0; 2400], 48_000).expect("output");
        assert!(!player.finished());
        std::thread::sleep(Duration::from_millis(300));
        assert!(player.finished());
        println!("played on {}", player.device);
    }

    /// Says which devices the self-test would use, without playing or recording anything.
    #[test]
    #[ignore]
    fn sound_devices_are_classified() {
        println!("output: {:?}\ninput: {:?}", audio::external_output(), audio::external_input());
    }

    #[test]
    #[ignore]
    fn the_volume_comes_back() {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
        let before = audio::volume().expect("volume");
        // Always a real change, whatever the volume is now.
        let wanted = (before.0 + 0.1).min(1.0);
        let loud = audio::Loud::at_least(wanted);
        let during = audio::volume().unwrap();
        drop(loud);
        let after = audio::volume().unwrap();
        println!("{before:?} -> {during:?} -> {after:?}");
        assert!((during.0 - wanted).abs() < 0.02 && !during.1);
        assert!((before.0 - after.0).abs() < 0.005 && before.1 == after.1);
    }

    #[test]
    #[ignore]
    fn usb_devices_have_names_and_ports() {
        let found = ports::usb_devices();
        assert!(!found.is_empty());
        for d in &found {
            println!("{:6} {}", ports::short_port(&d.port), d.name);
            assert!(d.port.contains("USB"), "{d:?}");
        }
    }

    #[test]
    #[ignore]
    fn the_wireless_scan_finishes() {
        let s = wireless::scan().wait().expect("scan");
        println!(
            "adapter {:?}, blocked {}, {} networks ({}), bluetooth {}, {} nearby",
            s.adapter, s.blocked, s.networks.len(), s.bands(), s.bluetooth, s.nearby
        );
    }

    #[test]
    #[ignore]
    fn the_camera_list_answers() {
        // Only counts as a failure if the Media Foundation calls themselves break.
        let job = camera::start(0);
        std::thread::sleep(Duration::from_secs(2));
        job.stop();
        println!("{:?}, {} frames", job.wait(), job.live().frames);
    }
}

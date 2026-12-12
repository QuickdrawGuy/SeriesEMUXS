use super::*;

fn ks(vk: u8) -> KeyState {
    KeyState {
        virtual_key: vk,
        ..Default::default()
    }
}

#[test]
fn ini_parses_with_utf8_bom_comments_and_sections() {
    let raw = "\u{FEFF}sensitivity = 2.5 ; fast\r\n[Controls]\r\njump = E # remap jump\r\nsprint = LSHIFT\r\n";
    let map = parse_ini_text(raw);
    assert_eq!(map.get("sensitivity").map(String::as_str), Some("2.5"));
    assert_eq!(map.get("jump").map(String::as_str), Some("E"));
    assert_eq!(map.get("sprint").map(String::as_str), Some("LSHIFT"));
}

#[test]
fn modifier_vks_match_left_and_right_host_keys() {
    let keys = [ks(0xA0), ks(0xA3), ks(0xA4)];
    assert!(key_held(&keys, 0x10), "generic SHIFT must match VK_LSHIFT");
    assert!(
        key_held(&keys, 0xA0),
        "explicit LSHIFT must match VK_LSHIFT"
    );
    assert!(
        !key_held(&keys, 0xA1),
        "explicit RSHIFT must not match VK_LSHIFT"
    );
    assert!(key_held(&keys, 0x11), "generic CTRL must match VK_RCONTROL");
    assert!(key_held(&keys, 0x12), "generic ALT must match VK_LMENU");
}

fn default_bindings() -> Bindings {
    Bindings {
        buttons: vec![
            (0x1B, MENU),
            (b'V', VIEW),
            (0x10, A),
            (0x0D, A),
            (0x20, X),
            (b'R', B),
            (0x08, B),
            (b'F', Y),
            (b'E', RIGHT),
            (0x27, RIGHT),
            (0x09, LEFT_SHOULDER),
            (b'Q', RIGHT_SHOULDER),
            (0x11, LEFT_STICK),
            (b'C', RIGHT_STICK),
        ],
        left_trigger_vks: vec![b'Z'],
        right_trigger_vks: vec![b'X'],
        move_up: vec![b'W'],
        move_down: vec![b'S'],
        move_left: vec![b'A'],
        move_right: vec![b'D'],
        explicit_mouse_binds: false,
    }
}

fn keys_of(
    bound: &[(crate::System::Pad::PadControl, Vec<u8>)],
    control: crate::System::Pad::PadControl,
) -> Vec<u8> {
    bound
        .iter()
        .find(|(c, _)| *c == control)
        .map(|(_, keys)| keys.clone())
        .unwrap_or_default()
}

#[test]
fn prompts_get_the_keys_that_drive_each_control() {
    use crate::System::Pad::PadControl as C;
    let bound = bound_keys_of(&default_bindings());
    assert_eq!(keys_of(&bound, C::Y), vec![b'F']);
    assert_eq!(keys_of(&bound, C::X), vec![0x20]);
    assert_eq!(keys_of(&bound, C::A), vec![0x10, 0x0D]);
    assert_eq!(keys_of(&bound, C::Right), vec![b'E', 0x27]);
    assert_eq!(keys_of(&bound, C::LeftStick), vec![0x11]);
    assert_eq!(keys_of(&bound, C::RightStick), vec![b'C', 0x04]);
    assert_eq!(keys_of(&bound, C::LeftShoulder), vec![0x09, 0x05]);
    assert_eq!(keys_of(&bound, C::RightTrigger), vec![0x01, b'X']);
    assert_eq!(keys_of(&bound, C::LeftTrigger), vec![0x02, b'Z']);
    assert_eq!(keys_of(&bound, C::LeftStickUp), vec![b'W']);
    assert!(keys_of(&bound, C::RightStickUp).is_empty());
}

#[test]
fn a_key_bound_twice_to_one_control_is_listed_once() {
    use crate::System::Pad::PadControl as C;
    let mut cfg = default_bindings();
    cfg.buttons.push((b'F', Y));
    cfg.right_trigger_vks = vec![0x01];
    let bound = bound_keys_of(&cfg);
    assert_eq!(keys_of(&bound, C::Y), vec![b'F']);
    assert_eq!(keys_of(&bound, C::RightTrigger), vec![0x01]);
}

#[test]
fn parse_vk_supports_extended_keys_and_mouse_buttons() {
    assert_eq!(parse_vk("SHIFT"), Some(0x10));
    assert_eq!(parse_vk("LSHIFT"), Some(0xA0));
    assert_eq!(parse_vk("RCTRL"), Some(0xA3));
    assert_eq!(parse_vk("F5"), Some(0x74));
    assert_eq!(parse_vk("NUM0"), Some(0x60));
    assert_eq!(parse_vk("0x45"), Some(0x45));
    assert_eq!(parse_vk("Mouse1"), Some(VK_LBUTTON));
    assert_eq!(parse_vk("Mouse2"), Some(VK_RBUTTON));
    assert_eq!(parse_vk("Mouse3"), Some(VK_MBUTTON));
    assert_eq!(parse_vk("Mouse4"), Some(VK_XBUTTON1));
    assert_eq!(parse_vk("Mouse5"), Some(VK_XBUTTON2));
    assert!(input_held(&[], MB_LEFT, VK_LBUTTON));
    assert!(input_held(&[], MB_RIGHT, VK_RBUTTON));
    assert!(input_held(&[], MB_MIDDLE, VK_MBUTTON));
}

#[test]
fn semu_mnk_resolves_mode_and_seeds_default_bindings() {
    assert_eq!(
        resolve_mnk_backend(Some("1"), None, None),
        MnkBackend::Standard
    );
    assert_eq!(
        resolve_mnk_backend(Some("semu_kbm"), None, None),
        MnkBackend::SemuKbm
    );
    assert_eq!(
        resolve_mnk_backend(Some("mapper"), None, None),
        MnkBackend::Mapper
    );
    assert_eq!(resolve_mnk_backend(Some("0"), None, None), MnkBackend::Off);
    assert_eq!(
        resolve_mnk_backend(Some("off"), None, None),
        MnkBackend::Off
    );
    assert_eq!(
        resolve_mnk_backend(Some("pad"), None, None),
        MnkBackend::Off
    );
    assert_eq!(resolve_mnk_backend(Some(""), None, None), MnkBackend::Off);
    assert_eq!(resolve_mnk_backend(None, None, None), MnkBackend::Off);
    assert_eq!(
        resolve_mnk_backend(None, Some("mnk"), None),
        MnkBackend::Standard
    );
    assert_eq!(
        resolve_mnk_backend(None, Some("semu_kbm"), None),
        MnkBackend::SemuKbm
    );
    assert_eq!(
        resolve_mnk_backend(None, Some("pad"), None),
        MnkBackend::Off
    );
    assert_eq!(
        resolve_mnk_backend(None, None, Some(OsStr::new("bindings.ini"))),
        MnkBackend::Standard
    );

    assert_eq!(
        resolve_mnk_backend(Some("0"), None, Some(OsStr::new("bindings.ini"))),
        MnkBackend::Off
    );
    assert_eq!(
        resolve_mnk_backend(Some("semu_kbm"), None, Some(OsStr::new("bindings.ini"))),
        MnkBackend::SemuKbm
    );

    let dir = std::env::temp_dir().join(format!("SeriesEmu-mnk-seed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        resolve_semu_bindings_path(None, None, Some(dir.as_os_str()), None),
        None
    );
    assert_eq!(
        resolve_semu_bindings_path(None, Some("semu_kbm"), Some(dir.as_os_str()), None),
        None
    );
    assert_eq!(
        resolve_semu_bindings_path(None, Some("mapper"), Some(dir.as_os_str()), None),
        None
    );
    let seeded = resolve_semu_bindings_path(None, Some("1"), Some(dir.as_os_str()), None)
        .expect("mnk=1 must resolve and seed bindings.ini");
    assert_eq!(seeded, dir.join("bindings.ini"));
    assert!(seeded.is_file());

    let parsed = parse_ini_text(&std::fs::read_to_string(&seeded).unwrap());
    let (cfg, sens, use_bindings_scale) = build_bindings(&parsed, true, 1.0, None);
    assert!(cfg.explicit_mouse_binds);
    assert!(use_bindings_scale);
    assert_eq!(cfg.right_trigger_vks, vec![VK_LBUTTON]);
    assert_eq!(cfg.left_trigger_vks, vec![VK_RBUTTON]);
    assert!(cfg.buttons.contains(&(VK_MBUTTON, RIGHT_STICK)));
    assert!(cfg.buttons.contains(&(b'F', Y)));

    assert!((sens - 0.135).abs() < 1e-4);

    assert!(
        !cfg.buttons
            .iter()
            .any(|&(vk, _)| matches!(vk, b'P' | b'M' | b'E' | b'1' | b'2' | b'3' | b'4'))
    );

    let local = dir.join("local");
    let local_file = resolve_semu_bindings_path(None, Some("1"), None, Some(local.as_os_str()))
        .expect("LOCALAPPDATA fallback");
    assert_eq!(local_file, local.join("SeriesEmu").join("config").join("bindings.ini"));
    assert!(local_file.is_file());

    let explicit = OsStr::new(r"C:\custom\bindings.ini");
    assert_eq!(
        resolve_semu_bindings_path(Some(explicit), Some("1"), Some(dir.as_os_str()), None),
        Some(PathBuf::from(explicit))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn borderless_edge_detection_handles_primary_and_secondary_monitors() {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    let main = RECT {
        left: 0,
        top: 0,
        right: 2560,
        bottom: 1440,
    };
    assert!(!cursor_near_edge(&main, POINT { x: 1280, y: 720 }, 64));
    assert!(cursor_near_edge(&main, POINT { x: 2559, y: 720 }, 64));
    assert!(cursor_near_edge(&main, POINT { x: 1280, y: 1439 }, 64));
    assert!(cursor_near_edge(&main, POINT { x: 10, y: 720 }, 64));
    let left_mon = RECT {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1080,
    };
    assert!(!cursor_near_edge(&left_mon, POINT { x: -960, y: 540 }, 64));
    assert!(cursor_near_edge(&left_mon, POINT { x: -10, y: 540 }, 64));
    assert!(cursor_near_edge(&left_mon, POINT { x: -1910, y: 540 }, 64));
}

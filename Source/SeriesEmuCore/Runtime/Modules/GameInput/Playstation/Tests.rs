#[test]
fn a_playstation_pad_is_found_by_its_device_path() {
    use super::{Sony, in_path};
    let usb = r"\\?\HID#VID_054C&PID_0CE6&MI_03#8&1a2b3c&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let bluetooth = r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let edge = r"\\?\HID#VID_054C&PID_0DF2#7&aa&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let ds4 = r"\\?\HID#VID_054C&PID_09CC#7&bb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let xbox =
        r"\\?\HID#VID_045E&PID_0B13&IG_00#7&cc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let sony_other =
        r"\\?\HID#VID_054C&PID_1234#7&dd&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    assert_eq!(in_path(usb), Some(Sony::DualSense));
    assert_eq!(in_path(bluetooth), Some(Sony::DualSense));
    assert_eq!(in_path(edge), Some(Sony::DualSense));
    assert_eq!(in_path(ds4), Some(Sony::DualShock4));
    assert_eq!(in_path(xbox), None);
    assert_eq!(in_path(sony_other), None);

    let headphones = r"\\?\hid#{0000111e-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0d58#a&2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    assert_eq!(in_path(headphones), None);
    assert_eq!(in_path("no ids here"), None);
}

use super::*;

#[test]
fn automatic_input_prefers_the_remapper_in_any_slot_and_falls_back_to_hid() {
    let physical = PadState {
        buttons: A,
        ..PadState::default()
    };
    let remapped = PadState {
        buttons: Y,
        ..PadState::default()
    };
    let mut assigned = [None; super::super::PADS];
    let none = [None; super::super::PADS];
    let xinput = [None, None, Some(remapped), None];

    assert_eq!(
        slots(Mode::Auto, none, &mut assigned, || vec![(1, physical)])[0],
        Some(physical)
    );
    assert_eq!(
        slots(Mode::Auto, xinput, &mut assigned, || panic!(
            "HID not needed"
        )),
        xinput
    );
    assert_eq!(
        slots(Mode::Off, none, &mut assigned, || panic!("HID disabled")),
        none
    );
    assert_eq!(
        slots(Mode::Auto, none, &mut assigned, || vec![(2, physical)])[0],
        Some(physical)
    );
}

#[test]
fn a_surviving_hid_pad_keeps_its_slot_through_disconnect_and_reconnect() {
    let a = PadState {
        buttons: A,
        ..PadState::default()
    };
    let b = PadState {
        buttons: B,
        ..PadState::default()
    };
    let x = PadState {
        buttons: X,
        ..PadState::default()
    };
    let xinput = [None, Some(x), None, None];
    let mut assigned = [None; super::super::PADS];
    assert_eq!(
        slots(Mode::Both, xinput, &mut assigned, || vec![(7, a), (8, b)]),
        [Some(a), Some(x), Some(b), None]
    );
    assert_eq!(
        slots(Mode::Both, xinput, &mut assigned, || vec![(8, b)]),
        [None, Some(x), Some(b), None]
    );
    assert_eq!(
        slots(Mode::Both, xinput, &mut assigned, || vec![(8, b), (9, a)]),
        [Some(a), Some(x), Some(b), None]
    );
}

#[test]
fn the_pairing_report_holds_the_address() {
    let mut pairing = [0u8; 20];
    pairing[0] = 0x09;
    pairing[1..7].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
    assert_eq!(mac(&pairing), Some([1, 2, 3, 4, 5, 6]));

    assert_eq!(mac(&[0x09; 1]), None);
    assert_eq!(mac(&[0x09, 0, 0, 0, 0, 0, 0]), None);
}

#[test]
fn a_usb_report_reads_as_a_pad() {
    let mut report = [0u8; 64];
    report[0] = 0x01;
    report[1..5].copy_from_slice(&[0, 255, 128, 128]);
    report[5] = 255;
    report[8] = 0x20 | 2;
    report[9] = 0x20 | 0x01;
    let pad = parse(Sony::DualSense, &report, false).unwrap();
    assert_eq!(pad.buttons, A | RIGHT | MENU | LEFT_SHOULDER);
    assert_eq!(
        (pad.left_x, pad.left_y, pad.left_trigger),
        (-1.0, -1.0, 1.0)
    );
    assert!(pad.right_x.abs() < 0.01 && pad.right_y.abs() < 0.01);
}

#[test]
fn bluetooth_reports_read_one_byte_further_in() {
    let mut report = [0u8; 78];
    report[0] = 0x31;
    report[2..6].copy_from_slice(&[128, 0, 255, 128]);
    report[7] = 255;
    report[9] = 0x80 | 8;
    let pad = parse(Sony::DualSense, &report, true).unwrap();
    assert_eq!(pad.buttons, Y);
    assert_eq!(
        (pad.left_y, pad.right_x, pad.right_trigger),
        (1.0, 1.0, 1.0)
    );

    assert_eq!(parse(Sony::DualSense, &report, false), None);
}

#[test]
fn the_short_bluetooth_report_reads_too() {
    let mut report = [0u8; 78];
    report[0] = 0x01;
    report[1..5].copy_from_slice(&[128; 4]);
    report[5] = 0x40 | 4;
    report[7] = 0x02;
    report[8] = 128;
    let pad = parse(Sony::DualSense, &report, true).unwrap();
    assert_eq!(pad.buttons, B | DOWN | VIEW);
    assert!((pad.left_trigger - 0.5).abs() < 0.01);
}

fn dualsense_usb(sticks: [u8; 4], triggers: [u8; 2], buttons: [u8; 3]) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[0] = 0x01;
    r[1..5].copy_from_slice(&sticks);
    r[5..7].copy_from_slice(&triggers);
    r[8..11].copy_from_slice(&buttons);
    r
}

fn at_rest(v: f32) -> bool {
    v.abs() < 0.01
}

#[test]
fn a_dualsense_on_usb_reads_as_a_console_pad() {
    let r = dualsense_usb([0, 0, 128, 128], [255, 0], [0x20 | 5, 0x02 | 0x20, 0]);
    let pad = parse(Sony::DualSense, &r, false).unwrap();
    assert_eq!(pad.buttons, A | RIGHT_SHOULDER | MENU | DOWN | LEFT);
    assert_eq!((pad.left_x, pad.left_y), (-1.0, 1.0));
    assert!(at_rest(pad.right_x) && at_rest(pad.right_y));
    assert_eq!((pad.left_trigger, pad.right_trigger), (1.0, 0.0));
}

#[test]
fn a_dualsense_on_bluetooth_reads_in_both_report_forms() {
    let usb = dualsense_usb([255, 255, 0, 255], [0, 128], [0x80 | 8, 0x40, 0x02]);
    let mut full = vec![0x31, 0x00];
    full.extend(&usb[1..]);
    full.resize(78, 0);
    let pad = parse(Sony::DualSense, &full, true).unwrap();
    assert_eq!(pad, parse(Sony::DualSense, &usb, false).unwrap());
    assert_eq!(pad.buttons, Y | LEFT_STICK | VIEW);
    assert_eq!(
        (pad.left_x, pad.left_y, pad.right_x, pad.right_y),
        (1.0, -1.0, -1.0, -1.0)
    );

    let short = [0x01, 128, 128, 128, 128, 0x10, 0x01, 0, 0, 255];
    let pad = parse(Sony::DualSense, &short, true).unwrap();
    assert_eq!(pad.buttons, X | UP | LEFT_SHOULDER);
    assert_eq!(pad.right_trigger, 1.0);
}

#[test]
fn a_dualshock_4_reads_on_usb_and_bluetooth() {
    let mut usb = vec![0u8; 64];
    usb[0] = 0x01;
    usb[1..5].copy_from_slice(&[128, 128, 255, 0]);
    usb[5] = 0x40 | 2;
    usb[6] = 0x10 | 0x80;
    usb[7] = 0x02;
    usb[8] = 0;
    usb[9] = 255;
    let pad = parse(Sony::DualShock4, &usb, false).unwrap();
    assert_eq!(pad.buttons, B | RIGHT | VIEW | RIGHT_STICK);
    assert_eq!(
        (pad.right_x, pad.right_y, pad.right_trigger),
        (1.0, 1.0, 1.0)
    );
    assert!(at_rest(pad.left_x) && at_rest(pad.left_y) && pad.left_trigger == 0.0);

    assert_eq!(parse(Sony::DualShock4, &usb[..10], true), Some(pad));

    let mut bt = vec![0x11, 0xC0, 0x00];
    bt.extend(&usb[1..]);
    bt.resize(547, 0);
    assert_eq!(parse(Sony::DualShock4, &bt, true), Some(pad));

    assert_eq!(parse(Sony::DualShock4, &[0x05, 0, 0], false), None);
    assert_eq!(parse(Sony::DualShock4, &usb[..9], false), None);
    assert_eq!(parse(Sony::DualSense, &[], false), None);

    assert_eq!(parse(Sony::DualSense, &bt, true), None);
    assert_eq!(parse(Sony::DualShock4, &[0x31; 78], true), None);
}

#[test]
fn the_adapter_without_a_pad_reads_as_no_pad() {
    let mut report = [0u8; 64];
    report[0] = 0x01;
    assert!(!dongle_empty(&report));
    report[31] = 0x04;
    assert!(dongle_empty(&report));

    assert!(!dongle_empty(&report[..32]));
}

#[test]
fn a_bluetooth_serial_number_holds_the_address_last_byte_first() {
    let pairing = Some([0x56, 0x34, 0x12, 0xEF, 0xCD, 0xAB]);
    assert_eq!(serial_mac("abcdef123456"), pairing);
    assert_eq!(serial_mac("AB:CD:EF:12:34:56"), pairing);
    assert_eq!(serial_mac("ab-cd-ef-12-34-56"), pairing);
    assert_eq!(serial_mac("000000000000"), None);
    assert_eq!(serial_mac("abcdef12345"), None);
    assert_eq!(serial_mac("abcdef1234567"), None);
    assert_eq!(serial_mac("Wireless Controller"), None);
    assert_eq!(serial_mac(""), None);
}

#[test]
fn the_crc_is_ieee_crc_32() {
    assert_eq!(crc32(&[b"1234", b"56789"]), 0xCBF4_3926);
}

#[test]
fn rumble_reports_put_the_motors_where_sony_reads_them() {
    let r = rumble_report(
        Sony::DualSense,
        false,
        48,
        0xFF00,
        0x8000,
        Triggers::default(),
    );
    assert_eq!(r.len(), 48);
    assert_eq!(&r[..5], &[0x02, 0x03, 0x00, 0x80, 0xFF]);
    let r = rumble_report(
        Sony::DualShock4,
        false,
        32,
        0x1000,
        0x2000,
        Triggers::default(),
    );
    assert_eq!(r.len(), 32);
    assert_eq!(&r[..6], &[0x05, 0x01, 0x00, 0x00, 0x20, 0x10]);

    for pad in [Sony::DualSense, Sony::DualShock4] {
        for length in [78, 547] {
            let r = rumble_report(pad, true, length, 0xFFFF, 0, Triggers::default());
            assert_eq!(r.len(), length);
            let crc = crc32(&[&[0xA2], &r[..74]]);
            assert_eq!(&r[74..78], &crc.to_le_bytes());
            assert!(r[78..].iter().all(|&b| b == 0));
        }
    }
    let r = rumble_report(Sony::DualSense, true, 547, 0xFFFF, 0, Triggers::default());
    assert_eq!(&r[..7], &[0x31, 0x00, 0x10, 0x03, 0x00, 0x00, 0xFF]);
    let r = rumble_report(Sony::DualShock4, true, 547, 0xFFFF, 0, Triggers::default());
    assert_eq!(&r[..8], &[0x11, 0xC0, 0x00, 0x01, 0x00, 0x00, 0x00, 0xFF]);
}

#[test]
fn dualsense_reports_carry_trigger_effects() {
    let triggers = Triggers {
        right: [0x06, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
        left: [0x03, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20],
    };

    let r = rumble_report(Sony::DualSense, false, 32, 0xCC00, 0x4400, triggers);
    assert_eq!(r.len(), 48);
    assert_eq!(r[1], 0x03 | 0x04 | 0x08);
    assert_eq!((r[3], r[4]), (0x44, 0xCC));
    assert_eq!(&r[11..22], &triggers.right);
    assert_eq!(&r[22..33], &triggers.left);

    let r = rumble_report(Sony::DualSense, true, 547, 0xCC00, 0x4400, triggers);
    assert_eq!(r[3], 0x03 | 0x04 | 0x08);
    assert_eq!((r[5], r[6]), (0x44, 0xCC));
    assert_eq!(&r[13..24], &triggers.right);
    assert_eq!(&r[24..35], &triggers.left);
    let expected_crc = crc32(&[&[0xA2], &r[..74]]);
    assert_eq!(&r[74..78], &expected_crc.to_le_bytes());

    let r = rumble_report(Sony::DualShock4, false, 32, 0, 0, triggers);
    assert_eq!(r[1], 0x01);
    assert!(r[2..].iter().all(|&b| b == 0));
}

#[test]
fn shutdown_releases_triggers_even_under_override_modes() {
    let hooked = Triggers {
        left: effect(6, [0.2, 0.8, 1.0]),
        right: [0; 11],
    };
    let levels = Triggers {
        left: [0; 11],
        right: vibration(0.75),
    };
    assert_eq!(
        effective_triggers(TriggerMode::Off, false, hooked, levels),
        Triggers::default()
    );
    assert_eq!(
        effective_triggers(TriggerMode::Active, false, hooked, levels),
        hooked
    );
    assert_eq!(
        effective_triggers(TriggerMode::Active, false, Triggers::default(), levels),
        levels
    );
    let fixed = effective_triggers(TriggerMode::Test, false, hooked, levels);
    assert!(fixed.any_active());
    let demo = effective_triggers(TriggerMode::Demo, false, hooked, levels);
    assert!(demo.any_active());

    for (mode, active) in [
        (TriggerMode::Test, fixed),
        (TriggerMode::Demo, demo),
        (TriggerMode::Active, hooked),
    ] {
        let wanted = effective_triggers(mode, true, active, levels);
        assert_eq!(wanted, Triggers::default());
        let release = resolve_trigger_transition(active, wanted);
        if active.left[0] != 0 {
            assert_eq!(release.left, effect_off());
        }
        if active.right[0] != 0 {
            assert_eq!(release.right, effect_off());
        }
        let bt = rumble_report(Sony::DualSense, true, 547, 0, 0, release);
        let crc = crc32(&[&[0xA2], &bt[..74]]);
        assert_eq!(&bt[74..78], &crc.to_le_bytes());
    }
}

#[test]
fn trigger_mode_and_icons_parse_semu_and_semu_values() {
    assert_eq!(parse_trigger_mode(None), TriggerMode::Off);
    assert_eq!(parse_trigger_mode(Some("0")), TriggerMode::Off);
    assert_eq!(parse_trigger_mode(Some("off")), TriggerMode::Off);
    assert_eq!(parse_trigger_mode(Some("1")), TriggerMode::Active);
    assert_eq!(parse_trigger_mode(Some("ON")), TriggerMode::Active);
    assert_eq!(parse_trigger_mode(Some("2")), TriggerMode::Test);
    assert_eq!(parse_trigger_mode(Some("TEST")), TriggerMode::Test);
    assert_eq!(parse_trigger_mode(Some("3")), TriggerMode::Demo);
    assert_eq!(parse_trigger_mode(Some("DEMO")), TriggerMode::Demo);

    assert!(icons_selected(Some("1"), || panic!("must not probe HID")));
    assert!(icons_selected(Some("on"), || panic!("must not probe HID")));
    assert!(icons_selected(Some("playstation"), || panic!(
        "must not probe HID"
    )));
    assert!(icons_selected(Some("dualsense"), || panic!(
        "must not probe HID"
    )));
    assert!(!icons_selected(Some("0"), || panic!("must not probe HID")));
    assert!(!icons_selected(Some("off"), || panic!(
        "must not probe HID"
    )));
    assert!(!icons_selected(Some("xbox"), || panic!(
        "must not probe HID"
    )));
    assert!(icons_selected(Some("auto"), || true));
    assert!(!icons_selected(Some("auto"), || false));
    assert!(icons_selected(None, || true));
    assert!(!icons_selected(None, || false));
}

#[test]
fn trigger_modes_map_the_title_effect_types() {
    assert_eq!(effect(3, [0.0, 1.0, 0.5])[0], 0x21);
    assert_eq!(effect(4, [0.5, 0.0, 0.0])[0], 0x26);
    assert_eq!(effect(6, [0.2, 0.8, 1.0])[0], 0x25);
    assert_eq!(effect(7, [0.2, 0.8, 1.0])[0], 0x21);
    assert_eq!(effect(59, [0.0, 0.0, 0.0])[0], 0x05);
    assert_eq!(effect(10, [0.0; 3])[0], 0);

    let weapon = effect(6, [0.5, 1.0, 1.0]);
    assert_eq!(weapon[0], 0x25);
    assert_eq!(&weapon[1..3], &[0xE0, 0x03]);
}

#[test]
fn trigger_levels_use_the_vibration_form_and_release_cleanly() {
    let eff = vibration(1.0);
    assert_eq!(eff[0], 0x26);
    assert_eq!(&eff[1..3], &[0xFF, 0x03]);
    assert_eq!(&eff[3..7], &[0xFF, 0xFF, 0xFF, 0x3F]);
    assert_eq!(eff[9], 80);
    assert_eq!(vibration(0.0), [0u8; 11]);

    let active = Triggers {
        left: eff,
        right: [0u8; 11],
    };
    let released = resolve_trigger_transition(active, Triggers::default());
    assert_eq!(released.left, effect_off());
    assert_eq!(released.right, [0u8; 11]);
}

#[test]
fn title_presets_encode_multi_position_and_lightbar() {
    let pistol = TitlePresets::resistance([1, 1, 1, 1, 1, 1, 1, 1, 2, 1]);
    assert_eq!(pistol[0], 0x21);
    assert_eq!(&pistol[1..3], &[0xFF, 0x03]);

    let packed = u32::from_le_bytes(pistol[3..7].try_into().unwrap());
    assert_eq!((packed >> (3 * 8)) & 0x7, 1);
    assert_eq!((packed >> (3 * 7)) & 0x7, 0);

    let brake = TitlePresets::resistance(TitlePresets::VEH_BRAKE_HEAVY);
    assert_eq!(brake[0], 0x21);

    assert_eq!(&brake[1..3], &[0xF8, 0x03]);

    let usb = rumble_report_with_lightbar(
        Sony::DualSense,
        false,
        48,
        0,
        0,
        Triggers::default(),
        Some(TitlePresets::LIGHTBAR_MAGENTA),
    );
    assert_eq!(usb[2] & 0x04, 0x04);
    assert_eq!(&usb[45..48], &[0xF3, 0x30, 0xD9]);

    let bt = rumble_report_with_lightbar(
        Sony::DualSense,
        true,
        547,
        0,
        0,
        Triggers::default(),
        Some(TitlePresets::LIGHTBAR_RED),
    );
    assert_eq!(bt[4] & 0x04, 0x04);
    assert_eq!(&bt[47..50], &[0xFF, 0x00, 0x00]);
}

#[test]
fn sony_pads_are_known_by_vendor_and_product() {
    assert_eq!(Sony::of(0x054C, 0x0CE6), Some(Sony::DualSense));
    assert_eq!(Sony::of(0x054C, 0x0DF2), Some(Sony::DualSense));
    assert_eq!(Sony::of(0x054C, 0x05C4), Some(Sony::DualShock4));
    assert_eq!(Sony::of(0x054C, 0x09CC), Some(Sony::DualShock4));
    assert_eq!(Sony::of(0x054C, 0x0BA0), Some(Sony::DualShock4));
    assert_eq!(Sony::of(0x054C, 0x0268), None);
    assert_eq!(Sony::of(0x045E, 0x0B12), None);
}

#[cfg(windows)]
#[test]
#[ignore = "needs a pad: cargo test -p SeriesEmu-hle connected_playstation_triggers -- --ignored --nocapture"]
fn connected_playstation_triggers() {
    use std::time::{Duration, Instant};

    let found = Instant::now();
    while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("sending the fixed trigger effect for 8 seconds");
    std::thread::sleep(Duration::from_secs(8));
    stop_rumble_and_wait();
}

#[cfg(windows)]
#[test]
#[ignore = "needs a pad: cargo test -p SeriesEmu-hle connected_playstation_pads -- --ignored --nocapture"]
fn connected_playstation_pads() {
    use std::time::{Duration, Instant};
    let found = Instant::now();
    while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let ids: Vec<u64> = pads().iter().map(|&(id, _)| id).collect();
    eprintln!("PlayStation pads: {ids:?}");
    for &id in &ids {
        rumble(id, 0xFFFF, 0x8000);
    }
    std::thread::sleep(Duration::from_secs(1));
    for &id in &ids {
        rumble(id, 0, 0);
    }
    let seconds = None::<String>
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut last = Vec::new();
    while Instant::now() < end {
        let now = pads();
        if now != last {
            for (id, pad) in &now {
                eprintln!(
                    "pad {id}: buttons {:#06x} lt {:.2} rt {:.2} left ({:.2}, {:.2}) right ({:.2}, {:.2})",
                    pad.buttons,
                    pad.left_trigger,
                    pad.right_trigger,
                    pad.left_x,
                    pad.left_y,
                    pad.right_x,
                    pad.right_y
                );
            }
            last = now;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

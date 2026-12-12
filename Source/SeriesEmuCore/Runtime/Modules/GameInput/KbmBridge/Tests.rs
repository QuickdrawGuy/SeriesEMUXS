use super::*;

#[test]
fn defaults_and_partial_profile() {
    let c = Controls::parse("a 41 42\ncurve nan\nfull_at 4\ndeadzone 9");
    assert_eq!(c.keys[2], [65, 66]);
    assert_eq!(c.keys[3], [8, 0]);
    assert_eq!((c.curve, c.full_at, c.deadzone), (1.0, 200.0, 0.9));
    assert_eq!(Controls::parse(&c.text()), c);
}

#[test]
fn mouse_stick_response_curve() {
    let c = Controls::default();
    assert_eq!(mouse_stick(600.0, 0.0, &c), (0.6, 0.0));
    assert_eq!(mouse_stick(0.0, 1200.0, &c), (0.0, -1.0));
    let c = Controls::parse("curve 2\nfull_at 2400\ninvert_y 1");
    assert_eq!(mouse_stick(0.0, 1200.0, &c), (0.0, 0.4));
}

#[test]
fn key_names_duplicates_paths_and_prompts() {
    assert_eq!(key_name(0), "-");
    assert_eq!(key_name(0x01), "MOUSE LEFT");
    assert_eq!(key_name(0x02), "MOUSE RIGHT");
    assert_eq!(key_name(0x04), "MOUSE MIDDLE");
    assert_eq!(key_name(0x05), "MOUSE SIDE 1");
    assert_eq!(key_name(0x06), "MOUSE SIDE 2");
    assert_eq!(key_name(0x1B), "ESC");
    assert_eq!(key_name(0x2E), "DELETE");
    assert_eq!(key_name(0x65), "NUM 5");
    assert_eq!(key_name(0x71), "F2");
    assert_eq!(key_name(b'W'), "W");

    let mut c = Controls::default();
    assert!(c.duplicate_labels(0, 0).is_empty());
    assert!(c.duplicate_labels(0, 0x1B).is_empty());
    c.keys[3][1] = 0x20;
    assert_eq!(c.duplicate_labels(7, 0x20), vec!["A"]);

    let parsed = Controls::parse(
        "\u{FEFF}a 20\r\nrt 43 02\r\nmouse 0\r\nsensitivity 2.5\r\ninvert_y 1\r\ncurve 1.5\r\nfull_at 2400\r\nnonsense 1\r\n",
    );
    assert_eq!(parsed.keys[2], [0x20, 0]);
    assert_eq!(parsed.keys[15], [0x43, 0x02]);
    assert!(!parsed.mouse && parsed.invert_y);
    assert_eq!(
        (parsed.sensitivity, parsed.curve, parsed.full_at),
        (2.5, 1.5, 2400.0)
    );
    assert_eq!(Controls::parse(&parsed.text()), parsed);

    let default_prompts = Controls::default().bound_keys();
    assert_eq!(default_prompts.len(), 20);
    assert_eq!(
        default_prompts
            .iter()
            .find(|(k, _)| *k == PadControl::A)
            .unwrap()
            .1,
        vec![0x0D, 0x20]
    );
    assert_eq!(
        default_prompts
            .iter()
            .find(|(k, _)| *k == PadControl::RightTrigger)
            .unwrap()
            .1,
        vec![b'C', 0x01]
    );

    assert_eq!(parsed.bound_keys().len(), 24);

    let p = controls_path(
        Some("".into()),
        Some(r"C:\Home".into()),
        Some(r"C:\AppData".into()),
    )
    .unwrap();
    assert_eq!(p, PathBuf::from(r"C:\Home\controls.txt"));
    let p = controls_path(None, Some("".into()), Some(r"C:\AppData".into())).unwrap();
    assert_eq!(p, PathBuf::from(r"C:\AppData\SeriesEmu\config\controls.txt"));
    let p = controls_path(
        Some(r"D:\custom\controls.txt".into()),
        Some(r"C:\Home".into()),
        Some(r"C:\AppData".into()),
    )
    .unwrap();
    assert_eq!(p, PathBuf::from(r"D:\custom\controls.txt"));
}

#[test]
fn ensure_file_seeds_default_controls_txt_once() {
    let dir = std::env::temp_dir().join(format!("SeriesEmu-semu_kbm-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("controls.txt");
    let created = ensure_file(path.clone()).unwrap();
    assert_eq!(created, path);
    let parsed = Controls::parse(&std::fs::read_to_string(&path).unwrap());
    assert_eq!(parsed, Controls::default());
    std::fs::write(&path, "sensitivity 2.25\n").unwrap();
    ensure_file(path.clone()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "sensitivity 2.25\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

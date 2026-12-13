use super::*;

#[test]
fn preset_parser_supports_k_e_f_auto_and_letters() {
    assert_eq!(parse_preset("k"), Some(PRESET_K));
    assert_eq!(parse_preset("K"), Some(PRESET_K));
    assert_eq!(parse_preset("e"), Some(PRESET_E));
    assert_eq!(parse_preset("f"), Some(PRESET_F));
    assert_eq!(parse_preset("j"), Some(PRESET_J));
    assert_eq!(parse_preset("l"), Some(PRESET_L));
    assert_eq!(parse_preset("m"), Some(PRESET_M));
    assert_eq!(parse_preset("auto"), Some(PRESET_AUTO));
    assert_eq!(parse_preset("default"), Some(PRESET_AUTO));
    assert_eq!(parse_preset("0"), Some(PRESET_AUTO));
    assert_eq!(parse_preset("11"), Some(PRESET_K));
    assert_eq!(parse_preset("16"), None);
    assert_eq!(parse_preset("bogus"), None);
    assert_eq!(preset_name(PRESET_AUTO), "auto (default)");
    assert_eq!(preset_name(PRESET_K), "K");
    assert_eq!(preset_name(PRESET_E), "E");
    assert_eq!(preset_name(PRESET_F), "F");
}

#[test]
fn auto_exposure_and_value_guards_behave_safely() {
    assert_eq!(parse_auto_exposure(None), None);
    assert_eq!(parse_auto_exposure(Some("0")), Some(false));
    assert_eq!(parse_auto_exposure(Some(" 1 ")), Some(true));
    assert_eq!(parse_auto_exposure(Some("auto")), None);

    assert_eq!(safe_mv_scale(0.0), 1.0);
    assert_eq!(safe_mv_scale(f32::NAN), 1.0);
    assert_eq!(safe_mv_scale(f32::INFINITY), 1.0);
    assert_eq!(safe_mv_scale(-1.0), -1.0);

    assert_eq!(safe_pre_exposure(0.0), 1.0);
    assert_eq!(safe_pre_exposure(-2.0), 1.0);
    assert_eq!(safe_pre_exposure(f32::NAN), 1.0);
    assert_eq!(safe_pre_exposure(0.5), 0.5);

    assert_eq!(safe_frame_ms(0.0), 16.667);
    assert_eq!(safe_frame_ms(f32::INFINITY), 16.667);
    assert_eq!(safe_frame_ms(8.33), 8.33);
}

#[test]
fn log_repeat_throttles_one_in_thousand_and_strips_brackets() {
    assert_eq!(
        message_key("[12:34:56][tid 7] repeated msg"),
        "repeated msg"
    );
    assert_eq!(message_key("plain line"), "plain line");
    assert_eq!(message_key("[unclosed"), "[unclosed");

    let mut seen = HashMap::new();
    let logged: Vec<u64> = (0..2500)
        .filter_map(|i| log_repeat_in(&mut seen, &format!("[00:00:{i:04}][tid 1] NGX warning")))
        .collect();
    assert_eq!(logged, [1, 1000, 2000]);

    let mut capped = HashMap::new();
    for i in 0..4096 {
        assert_eq!(log_repeat_in(&mut capped, &format!("unique-{i}")), Some(1));
    }
    assert_eq!(log_repeat_in(&mut capped, "beyond-cap"), Some(1));
    assert_eq!(log_repeat_in(&mut capped, "beyond-cap"), Some(1));
}

#[test]
fn fast_record_last_eval_key_tracks_every_field() {
    let base = LastEvalParams::from_frame(
        1,
        2,
        3,
        4,
        5,
        6,
        [0.25, -0.25],
        [1.0, 1.0],
        0,
        [1280, 720],
        1.0,
        16.667,
    );
    let same = LastEvalParams::from_frame(
        1,
        2,
        3,
        4,
        5,
        6,
        [0.25, -0.25],
        [1.0, 1.0],
        0,
        [1280, 720],
        1.0,
        16.667,
    );
    assert_eq!(base, same);
    let diff_reactive = LastEvalParams::from_frame(
        1,
        2,
        3,
        4,
        5,
        7,
        [0.25, -0.25],
        [1.0, 1.0],
        0,
        [1280, 720],
        1.0,
        16.667,
    );
    assert_ne!(base, diff_reactive);
    let diff_jitter = LastEvalParams::from_frame(
        1,
        2,
        3,
        4,
        5,
        6,
        [-0.25, -0.25],
        [1.0, 1.0],
        0,
        [1280, 720],
        1.0,
        16.667,
    );
    assert_ne!(base, diff_jitter);
}

#[test]
fn default_preset_is_m_and_reactive_and_exposure_helpers_behave_safely() {
    assert_eq!(DEFAULT_PRESET, PRESET_M);
    assert_eq!(PRESET_M, 13);
    assert_eq!(preset_name(DEFAULT_PRESET), "M");

    assert!(parse_reactive_enabled(None));
    assert!(parse_reactive_enabled(Some("1")));
    assert!(!parse_reactive_enabled(Some("0")));
    assert!(!parse_reactive_enabled(Some(" off ")));
    assert!(!parse_reactive_enabled(Some("false")));

    let dummy = 0x1234usize as *mut c_void;
    assert!(effective_exposure(true, Some(dummy)).is_null());
    assert!(effective_exposure(true, None).is_null());
    assert_eq!(effective_exposure(false, Some(dummy)), dummy);
    assert!(effective_exposure(false, None).is_null());

    assert_eq!(
        ffx_legacy_state(crate::Graphics::Ffx::STATE_UNORDERED_ACCESS),
        0x8
    );
    assert_eq!(ffx_legacy_state(crate::Graphics::Ffx::STATE_COMPUTE_READ), 0x40);
}

#[test]
fn default_preset_for_turing_rtx20_uses_cnn_preset_e_while_other_rtx_and_overrides_work() {
    assert!(is_turing_rtx20(PCI_VENDOR_NVIDIA, 0x1F08));
    assert!(is_turing_rtx20(PCI_VENDOR_NVIDIA, 0x1E07));
    assert!(is_turing_rtx20(PCI_VENDOR_NVIDIA, 0x2184));
    assert!(!is_turing_rtx20(0x1002, 0x1F08));
    assert!(!is_turing_rtx20(0x8086, 0x1F08));
    assert!(!is_turing_rtx20(PCI_VENDOR_NVIDIA, 0x2484));
    assert!(!is_turing_rtx20(PCI_VENDOR_NVIDIA, 0x2786));
    assert!(!is_turing_rtx20(PCI_VENDOR_NVIDIA, 0x2F04));

    let (p_2060, reason_2060) = default_preset_for(
        None,
        PCI_VENDOR_NVIDIA,
        0x1F08,
        Some("NVIDIA GeForce RTX 2060"),
    );
    assert_eq!(p_2060, PRESET_E);
    assert!(reason_2060.contains("Turing"));

    assert_eq!(
        default_preset_for(None, PCI_VENDOR_NVIDIA, 0x1F08, None).0,
        PRESET_E
    );

    assert_eq!(
        default_preset_for(
            None,
            PCI_VENDOR_NVIDIA,
            0,
            Some("NVIDIA GeForce RTX 2070 SUPER")
        )
        .0,
        PRESET_E
    );
    assert_eq!(
        default_preset_for(
            None,
            PCI_VENDOR_NVIDIA,
            0x28B8,
            Some("NVIDIA RTX 2000 Ada Generation")
        )
        .0,
        PRESET_M
    );

    assert!(is_ampere_rtx30(PCI_VENDOR_NVIDIA, 0x2484));
    assert!(is_ampere_rtx30(PCI_VENDOR_NVIDIA, 0x249D));
    assert!(is_ampere_rtx30(PCI_VENDOR_NVIDIA, 0x2504));
    assert!(!is_ampere_rtx30(PCI_VENDOR_NVIDIA, 0x2330));
    assert!(!is_ampere_rtx30(PCI_VENDOR_NVIDIA, 0x2786));
    assert!(!is_ampere_rtx30(PCI_VENDOR_NVIDIA, 0x2F04));

    assert_eq!(
        default_preset_for(
            None,
            PCI_VENDOR_NVIDIA,
            0x2484,
            Some("NVIDIA GeForce RTX 3070")
        )
        .0,
        PRESET_K
    );
    assert_eq!(
        default_preset_for(
            None,
            PCI_VENDOR_NVIDIA,
            0x249D,
            Some("NVIDIA GeForce RTX 3070 Laptop GPU")
        )
        .0,
        PRESET_E
    );
    assert_eq!(
        default_preset_for(
            None,
            PCI_VENDOR_NVIDIA,
            0x2582,
            Some("NVIDIA GeForce RTX 3050")
        )
        .0,
        PRESET_E
    );
    assert_eq!(
        default_preset_for(
            None,
            PCI_VENDOR_NVIDIA,
            0x27B0,
            Some("NVIDIA RTX 3000 Ada Generation Laptop GPU")
        )
        .0,
        PRESET_M
    );
    assert_eq!(
        default_preset_for(
            None,
            PCI_VENDOR_NVIDIA,
            0x2786,
            Some("NVIDIA GeForce RTX 4070")
        )
        .0,
        PRESET_M
    );
    assert_eq!(
        default_preset_for(
            None,
            PCI_VENDOR_NVIDIA,
            0x2F04,
            Some("NVIDIA GeForce RTX 5070 Laptop GPU")
        )
        .0,
        PRESET_M
    );

    assert_eq!(
        default_preset_for(
            Some("m"),
            PCI_VENDOR_NVIDIA,
            0x1F08,
            Some("NVIDIA GeForce RTX 2060")
        )
        .0,
        PRESET_M
    );
    assert_eq!(
        default_preset_for(
            Some("k"),
            PCI_VENDOR_NVIDIA,
            0x1F08,
            Some("NVIDIA GeForce RTX 2060")
        )
        .0,
        PRESET_K
    );
    assert_eq!(
        default_preset_for(
            Some("e"),
            PCI_VENDOR_NVIDIA,
            0x2786,
            Some("NVIDIA GeForce RTX 4070")
        )
        .0,
        PRESET_E
    );
    assert_eq!(
        default_preset_for(
            Some("auto"),
            PCI_VENDOR_NVIDIA,
            0x2F04,
            Some("NVIDIA GeForce RTX 5070")
        )
        .0,
        PRESET_AUTO
    );
}

#[test]
fn model_path_discovery_deduplicates_explicit_paths() {
    let explicit = vec![
        PathBuf::from(r"C:\NonExistent\nvidia-sdk\Streamline\bin\x64"),
        PathBuf::from(r"c:\nonexistent\nvidia-sdk\streamline\bin\x64\"),
    ];
    let found = discover_model_paths_from(&explicit, None, None, None);
    assert_eq!(found.len(), 1);
}

#[test]
fn render_sizes_keep_the_output_shape() {
    // 16:9 outputs step by 256x144.
    assert_eq!(same_shape_size(1920, 1080, 2.0 / 3.0), Some((1280, 720)));
    assert_eq!(same_shape_size(1920, 1080, 0.58), Some((1024, 576)));
    assert_eq!(same_shape_size(1920, 1080, 0.50), Some((1024, 576)));
    assert_eq!(same_shape_size(2560, 1440, 0.58), Some((1536, 864)));
    assert_eq!(same_shape_size(2560, 1440, 0.50), Some((1280, 720)));
    assert_eq!(same_shape_size(2560, 1440, 2.0 / 3.0), Some((1792, 1008)));
    for (w, h) in [(1920, 1080), (2560, 1440), (1600, 900), (1280, 720)] {
        for s in [0.33, 0.5, 0.58, 2.0 / 3.0] {
            let (rw, rh) = same_shape_size(w, h, s).unwrap();
            assert_eq!(rw % 16, 0);
            assert_eq!(rh % 16, 0);
            assert_eq!(i64::from(rw) * i64::from(h), i64::from(rh) * i64::from(w));
        }
    }
    // No step of an odd shape fits: the caller snaps each side.
    assert_eq!(same_shape_size(1366, 768, 0.5), None);
}

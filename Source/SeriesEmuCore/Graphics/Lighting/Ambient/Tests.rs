use super::*;

#[test]
fn rt_shadow_hashes_are_sorted_and_complete() {
    assert_eq!(RT_SHADOW_HASHES.len(), 34);
    assert!(RT_SHADOW_HASHES.windows(2).all(|w| w[0] < w[1]));
    for hash in RT_SHADOW_HASHES {
        assert_eq!(hash.len(), 16);
        assert!(is_rt_shadow_hash(hash));
    }
    assert!(!is_rt_shadow_hash("06bb6e728c7c99bf"));
    assert!(!is_rt_shadow_hash("0000000000000000"));
}

#[test]
fn roles_by_hash_and_container_name() {
    assert_eq!(
        role_by_hash_with_opts("2fc5d11ece80c884", false, false),
        Some(Role::Resolve)
    );
    assert_eq!(
        role_by_hash_with_opts("e6d8226a6870f577", false, false),
        Some(Role::Radiance)
    );
    assert_eq!(
        role_by_hash_with_opts("b7de1a805fbbac3c", false, false),
        Some(Role::Air)
    );
    assert_eq!(
        role_by_hash_with_opts("0b922bb75dab88ed", false, false),
        None
    );
    assert_eq!(
        role_by_hash_with_opts("0b922bb75dab88ed", true, false),
        Some(Role::Alpha)
    );
    assert_eq!(
        role_by_hash_with_opts("71883e40620a567a", false, false),
        None
    );
    assert_eq!(
        role_by_hash_with_opts("71883e40620a567a", false, true),
        Some(Role::Reflect)
    );
    assert_eq!(
        role_by_hash_with_opts("06bb6e728c7c99bf", false, false),
        Some(Role::Miss)
    );
    assert_eq!(role_by_hash_with_opts("47ab71a31354a7c6", true, true), None);

    assert_eq!(
        role_with_opts(
            b"..CS_ScreenProbes_TemporalResolve_a911b49c_Wrapped..",
            false,
            false
        ),
        Some(Role::Resolve)
    );
    assert_eq!(
        role_with_opts(b"..CS_CacheScreenSpaceRadiance_eed2fc35..", false, false),
        Some(Role::Radiance)
    );
    assert_eq!(
        role_with_opts(
            b"CS_AccumulateLocalLightInscatteringVolume_7e2f5eef",
            false,
            false
        ),
        Some(Role::Air)
    );
    assert_eq!(
        role_with_opts(b"..CS_SpatialFilterAlpha_08e7839f..", true, false),
        Some(Role::Alpha)
    );
    assert_eq!(
        role_with_opts(
            b"..CS_TemporalResolve2_Opaque_FrameStatistics_357e0818..",
            false,
            true
        ),
        Some(Role::Reflect)
    );
    assert_eq!(
        role_with_opts(b"..CS_RayMiss_de6b91a6_Wrapped..", false, false),
        Some(Role::Miss)
    );
    assert_eq!(
        role_with_opts(b"..CS_RayMiss_Volumetrics_3c5d8c00_Wrapped..", true, true),
        None
    );
    assert_eq!(
        role_with_opts(b"..CS_ScreenProbe_RayMiss_80a88544_Wrapped..", true, true),
        None
    );
}

#[test]
fn settings_and_hw_rt_gating() {
    let s = OsStr::new;

    assert_eq!(set_from(None, false), Set::Estimate(DEFAULT_AMBIENT_LEVEL));
    assert_eq!(set_from(Some("0"), false), Set::Off);
    assert_eq!(set_from(Some("off"), false), Set::Off);
    assert_eq!(set_from(Some("constant:0.3"), false), Set::Constant(0.3));
    assert_eq!(set_from(None, true), Set::Off);
    assert_eq!(set_from(Some("0.8"), true), Set::Off);

    assert!(indoor_bloom_fix_from(None, false));
    assert!(indoor_bloom_fix_from(Some(s("1")), false));
    assert!(!indoor_bloom_fix_from(Some(s("0")), false));
    assert!(!indoor_bloom_fix_from(Some(s("off")), false));
    assert!(!indoor_bloom_fix_from(None, true));
    assert!(!indoor_bloom_fix_from(Some(s("1")), true));

    assert!(rt_shadow_skip_from(None, false));
    assert!(!rt_shadow_skip_from(Some(s("0")), false));
    assert!(rt_shadow_skip_from(Some(s("1")), false));
    assert!(!rt_shadow_skip_from(Some(s("1")), true));

    assert!(fast_from(None));
    assert!(fast_from(Some(s("1"))));
    assert!(!fast_from(Some(s("0"))));
    assert!(!fast_from(Some(s("off"))));

    assert_eq!(hold_from(None, false), 0.0);
    assert_eq!(hold_from(None, true), 0.5);
    assert_eq!(hold_from(Some("0.6"), false), 0.6);
    assert_eq!(hold_from(Some("0"), true), 0.0);

    assert_eq!(reflect_cap_from(None, false), 0.0);
    assert_eq!(reflect_cap_from(None, true), 3.0);
    assert_eq!(reflect_cap_from(Some("2.5"), false), 2.5);
    assert_eq!(reflect_cap_from(Some("0"), true), 0.0);

    assert_eq!(alpha_from(None, false), 0.0);
    assert_eq!(alpha_from(Some("0"), false), 0.0);
    assert_eq!(alpha_from(Some("off"), false), 0.0);
    assert_eq!(alpha_from(Some("1.5"), false), 1.5);
    assert_eq!(alpha_from(Some("32"), false), 16.0);
    assert_eq!(alpha_from(Some("1.5"), true), 0.0);

    assert!(!raymiss_keep_from(None, false));
    assert!(!raymiss_keep_from(Some(s("rt")), false));
    assert!(!raymiss_keep_from(Some(s("0")), false));
    assert!(raymiss_keep_from(Some(s("1")), false));
    assert!(raymiss_keep_from(None, true));
    assert!(raymiss_keep_from(Some(s("rt")), true));
    assert!(raymiss_keep_from(Some(s("0")), true));

    assert_eq!(parse_specular(""), None);
    assert_eq!(parse_specular("0"), None);
    assert_eq!(
        parse_specular("1, 0.6, 1.5"),
        Some(Specular {
            share: 1.0,
            sky: 0.6,
            cap: 1.5
        })
    );

    assert_eq!(default_ambient_filter(false), 0);
    assert_eq!(default_ambient_filter(true), 2);
    assert_eq!(parse_ambient_filter(None, default_ambient_filter(false)), 0);
    assert_eq!(parse_ambient_filter(None, default_ambient_filter(true)), 2);
    assert_eq!(parse_ambient_filter(Some("0"), 2), 0);
    assert_eq!(parse_ambient_filter(Some("1"), 0), 1);
    assert_eq!(parse_ambient_filter(Some("2"), 0), 2);
    assert_eq!(probe_filter_flags(false, 1), 0);
    assert_eq!(probe_filter_flags(true, 1), 1);
    assert_eq!(probe_filter_flags(false, 2), 2);
    assert_eq!(probe_filter_flags(true, 2), 3);
    assert_eq!(probe_filter_flags(false, 0), 4);

    assert_eq!(most_from(None, false), 4.0);
    assert_eq!(most_from(None, true), 1.5);
    assert_eq!(most_from(Some("2.5"), true), 2.5);
    assert_eq!(point_bytes(false), POINT_BYTES);
    assert_eq!(point_bytes(true), POINT_BYTES_GUARDED);
    assert_eq!(gather_dispatch(false), (20, 45, 1));
    assert_eq!(gather_dispatch(true), (20, 12, 1));
    assert!(!chroma_scrub_for(None));
    assert!(chroma_scrub_for(Some(s("1"))));
}

#[test]
fn rt_off_lighting_defaults_and_boolean_options() {
    let enabled = ["1", "true", "on", "yes", " TRUE ", " On ", "YeS"];
    let disabled = ["0", "false", "off", "no", " FALSE ", " Off ", "nO"];
    let defaulted = [None, Some(""), Some(" "), Some("invalid"), Some("rt")];

    for hw_rt in [false, true] {
        for raw in defaulted {
            let raw = raw.map(OsStr::new);
            assert_eq!(indoor_bloom_fix_from(raw, hw_rt), !hw_rt, "{raw:?}");
            assert_eq!(rt_shadow_skip_from(raw, hw_rt), !hw_rt, "{raw:?}");
            assert_eq!(raymiss_keep_from(raw, hw_rt), hw_rt, "{raw:?}");
        }
        for value in enabled {
            let raw = Some(OsStr::new(value));
            assert_eq!(indoor_bloom_fix_from(raw, hw_rt), !hw_rt, "{value}");
            assert_eq!(rt_shadow_skip_from(raw, hw_rt), !hw_rt, "{value}");
            assert!(raymiss_keep_from(raw, hw_rt), "{value}");
        }
        for value in disabled {
            let raw = Some(OsStr::new(value));
            assert!(!indoor_bloom_fix_from(raw, hw_rt), "{value}");
            assert!(!rt_shadow_skip_from(raw, hw_rt), "{value}");
            assert_eq!(raymiss_keep_from(raw, hw_rt), hw_rt, "{value}");
        }
    }
}

#[test]
fn rt_off_defaults_select_existing_room_limits() {
    let fix = indoor_bloom_fix_from(None, false);
    assert_eq!(hold_from(None, fix), 0.5);
    assert_eq!(reflect_cap_from(None, fix), 3.0);
    assert_eq!(most_from(None, fix), 1.5);
    assert_eq!(default_ambient_filter(fix), 2);

    let fix = indoor_bloom_fix_from(None, true);
    assert_eq!(hold_from(None, fix), 0.0);
    assert_eq!(reflect_cap_from(None, fix), 0.0);
    assert_eq!(most_from(None, fix), 4.0);
    assert_eq!(default_ambient_filter(fix), 0);
}

#[test]
fn neutral_probe_settings_and_image_scope() {
    for value in ["", "0", "off", "-1", "nan", "inf", "constant:0.3"] {
        assert_eq!(parse_neutral(value), None, "{value}");
    }
    assert_eq!(parse_neutral(" 0.3 "), Some(0.3));
    assert_eq!(parse_neutral("100"), Some(2.0));
    assert!(neutral_uav(None));
    let mut view = [0u32; 10];
    view[0] = 42;
    view[1] = 4;
    assert!(neutral_uav(Some(&view)));
    for (word, value) in [(0, 26), (1, 5), (4, 1), (5, 1)] {
        let mut invalid = view;
        invalid[word] = value;
        assert!(!neutral_uav(Some(&invalid)));
    }
    let image = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_UINT,
        Width: 1280,
        Height: 720,
        DepthOrArraySize: 1,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    assert!(neutral_image(Role::Resolve, &image));
    for role in [
        Role::Radiance,
        Role::Air,
        Role::Alpha,
        Role::Reflect,
        Role::Miss,
    ] {
        assert!(!neutral_image(role, &image));
    }
}

#[test]
fn all_hlsl_passes_compile_in_legacy_and_bloom_fix_variants() {
    let passes = [
        ("KEEP", s!("keep")),
        ("KEEP", s!("mean")),
        ("PLACE", s!("place")),
        ("GATHER", s!("gather")),
        ("RAISE", s!("raise")),
        ("AIR", s!("clear_air")),
        ("REFLECT", s!("reflect_light")),
        ("BOUND", s!("bound_light")),
        ("CLAMP_REFLECT", s!("clamp_reflect")),
        ("CLAMP_REFLECT_F32", s!("clamp_reflect_f32")),
    ];
    let legacy = ShaderOpts {
        fast: false,
        guard: false,
        air_room: false,
        hold: 0.0,
        sky_cap: false,
        indoor_cap: false,
        clamp_reflect: true,
    };
    let bloom_fix = ShaderOpts {
        fast: true,
        guard: true,
        air_room: true,
        hold: 0.6,
        sky_cap: true,
        indoor_cap: true,
        clamp_reflect: true,
    };
    let fix = indoor_bloom_fix_from(None, false);
    let rt_off_defaults = ShaderOpts {
        fast: fast_from(None),
        guard: fix,
        air_room: fix,
        hold: hold_from(None, fix),
        sky_cap: false,
        indoor_cap: fix,
        clamp_reflect: reflect_cap_from(None, fix) > 0.0,
    };
    for opts in [legacy, bloom_fix, rt_off_defaults] {
        for (part, entry) in passes {
            let src = shader_source_for(part, opts);
            let code = crate::Graphics::Host::compile(&src, entry, s!("cs_5_1"));
            assert!(code.is_ok(), "part={part} opts={opts:?}: {:?}", code.err());
        }
    }
    assert!(crate::Graphics::Host::compile(NEUTRAL_SOURCE, s!("neutral"), s!("cs_5_1")).is_ok());
}

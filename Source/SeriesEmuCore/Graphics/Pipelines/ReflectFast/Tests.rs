use super::*;

#[test]
fn reflect_fast_switches_and_shaders() {
    assert_eq!(parse_fast_clear(None, false), FastClearMode::Off);
    assert_eq!(parse_fast_clear(Some(""), false), FastClearMode::Off);
    assert_eq!(parse_fast_clear(Some("0"), false), FastClearMode::Off);
    assert_eq!(parse_fast_clear(Some("off"), false), FastClearMode::Off);
    assert_eq!(parse_fast_clear(None, true), FastClearMode::Off);
    assert_eq!(parse_fast_clear(Some("0"), true), FastClearMode::Off);
    assert_eq!(parse_fast_clear(Some("off"), true), FastClearMode::Off);
    assert_eq!(parse_fast_clear(Some("zero"), false), FastClearMode::Zero);
    assert_eq!(parse_fast_clear(Some("clear"), false), FastClearMode::Zero);
    assert_eq!(
        parse_fast_clear(Some("room"), false),
        FastClearMode::Room(DEFAULT_ROOM_SCALE)
    );
    assert_eq!(
        parse_fast_clear(Some("room:0.4"), true),
        FastClearMode::Room(0.4)
    );
    assert_eq!(
        parse_fast_clear(Some("env"), false),
        FastClearMode::Env(DEFAULT_ENV_SCALE)
    );
    assert_eq!(
        parse_fast_clear(Some("env:0.6"), false),
        FastClearMode::Env(0.6)
    );

    let opaque = crate::Graphics::Ambient::MISS_OPAQUE;
    let alpha = crate::Graphics::Ambient::MISS_ALPHA;
    assert_eq!(
        parse_fast_clear_for_layer(None, false, opaque),
        FastClearMode::Off
    );
    assert_eq!(
        parse_fast_clear_for_layer(None, false, alpha),
        FastClearMode::Off
    );
    assert_eq!(
        parse_fast_clear_for_layer(None, true, opaque),
        FastClearMode::Zero
    );
    assert_eq!(
        parse_fast_clear_for_layer(None, true, alpha),
        FastClearMode::Off
    );
    assert_eq!(
        parse_fast_clear_for_layer(Some(""), true, alpha),
        FastClearMode::Off
    );
    assert_eq!(
        parse_fast_clear_for_layer(Some("0"), true, alpha),
        FastClearMode::Off
    );
    assert_eq!(
        parse_fast_clear_for_layer(Some("off"), true, alpha),
        FastClearMode::Off
    );
    assert_eq!(
        parse_fast_clear_for_layer(Some("zero"), true, opaque),
        FastClearMode::Zero
    );
    assert_eq!(
        parse_fast_clear_for_layer(Some("zero"), true, alpha),
        FastClearMode::Zero
    );
    assert_eq!(
        parse_fast_clear_for_layer(Some("1"), true, alpha),
        FastClearMode::Zero
    );
    assert_eq!(
        parse_fast_clear_for_layer(Some("room:0.3"), true, opaque),
        FastClearMode::Room(0.3)
    );
    assert_eq!(
        parse_fast_clear_for_layer(Some("room:0.3"), true, alpha),
        FastClearMode::Room(0.3)
    );
    assert_eq!(
        parse_fast_clear_for_layer(Some("env:0.6"), true, alpha),
        FastClearMode::Env(0.6)
    );

    assert_eq!(parse_water_clamp(None), None);
    assert_eq!(parse_water_clamp(Some("0")), None);
    assert_eq!(parse_water_clamp(Some("2.5")), Some(2.5));

    assert!(crate::Graphics::Host::compile(SOURCE, s!("room_clear"), s!("cs_5_1")).is_ok());
    assert!(crate::Graphics::Host::compile(SOURCE, s!("env_clear"), s!("cs_5_1")).is_ok());
    assert!(crate::Graphics::Host::compile(SOURCE, s!("room_clamp"), s!("cs_5_1")).is_ok());
}

#[test]
fn rt_off_default_initializes_only_opaque_reflection_output() {
    let opaque = crate::Graphics::Ambient::MISS_OPAQUE;
    let alpha = crate::Graphics::Ambient::MISS_ALPHA;
    for raw in [None, Some(""), Some(" ")] {
        assert_eq!(parse_fast_clear_for_layer(raw, true, opaque), FastClearMode::Zero);
        assert_eq!(parse_fast_clear_for_layer(raw, false, opaque), FastClearMode::Off);
        for layer in [alpha, 2, 3, u32::MAX] {
            assert_eq!(parse_fast_clear_for_layer(raw, true, layer), FastClearMode::Off);
        }
    }
    for value in ["0", "off", "false", " OFF ", "invalid"] {
        assert_eq!(parse_fast_clear_for_layer(Some(value), true, opaque), FastClearMode::Off);
    }
}

#[test]
fn unknown_reflection_layers_never_use_opaque_defaults() {
    let opaque = crate::Graphics::Ambient::MISS_OPAQUE;
    let alpha = crate::Graphics::Ambient::MISS_ALPHA;
    // Configured opaque fallbacks must never spill into an unrecognised layer.
    for opaque_mode in [FastClearMode::Zero, FastClearMode::Room(0.5), FastClearMode::Env(0.85)] {
        let cfg = ClearConfig { opaque: opaque_mode, alpha: FastClearMode::Off };
        assert_eq!(cfg.for_layer(opaque), opaque_mode);
        for layer in [alpha, 2, 3, u32::MAX] {
            assert_eq!(cfg.for_layer(layer), FastClearMode::Off);
        }
    }
}

#[test]
fn reflection_replacements_require_a_compatible_uav_and_mip() {
    let valid = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Format: DXGI_FORMAT(26),
        Width: 640,
        Height: 360,
        DepthOrArraySize: 1,
        MipLevels: 3,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    for mip in 0..3 {
        assert!(supports_reflection_uav(&valid, mip));
    }
    assert!(!supports_reflection_uav(&valid, 3));
    assert!(!supports_reflection_uav(&valid, u32::MAX));
    for invalid in [
        D3D12_RESOURCE_DESC { Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D, ..valid },
        D3D12_RESOURCE_DESC { Format: DXGI_FORMAT(42), ..valid },
        D3D12_RESOURCE_DESC { DepthOrArraySize: 2, ..valid },
        D3D12_RESOURCE_DESC { Width: 0, ..valid },
        D3D12_RESOURCE_DESC { Width: u64::from(u32::MAX) + 1, ..valid },
        D3D12_RESOURCE_DESC { Height: 0, ..valid },
        D3D12_RESOURCE_DESC { MipLevels: 0, ..valid },
        D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_NONE, ..valid },
        D3D12_RESOURCE_DESC {
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                Count: 2,
                Quality: 0,
            },
            ..valid
        },
    ] {
        assert!(!supports_reflection_uav(&invalid, 0), "{invalid:?}");
    }
}

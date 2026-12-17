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
        FastClearMode::Off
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

use super::*;

#[test]
fn parse_ms_and_fps_cap_validate_bounds() {
    assert_eq!(parse_ms("16.667"), Some(Duration::from_micros(16_667)));
    assert_eq!(parse_ms("0"), Some(Duration::ZERO));
    assert_eq!(parse_ms("-1"), None);
    assert_eq!(parse_ms("1001"), None);
    assert_eq!(parse_ms("NaN"), None);

    assert_eq!(parse_fps_cap("60"), Some(Duration::from_nanos(16_666_667)));
    assert_eq!(parse_fps_cap("120"), Some(Duration::from_nanos(8_333_333)));
    assert_eq!(parse_fps_cap("0"), None);
    assert_eq!(parse_fps_cap("-60"), None);
    assert_eq!(parse_fps_cap("2000"), None);
}

#[test]
fn pacing_swap_buffers_and_meter_worker() {
    assert_eq!(Pacing::parse_swap_buffers(None), 2);
    assert_eq!(Pacing::parse_swap_buffers(Some("1")), 2);
    assert_eq!(Pacing::parse_swap_buffers(Some("3")), 3);
    assert_eq!(Pacing::parse_swap_buffers(Some("8")), 4);
    assert!(!Pacing::parse_flag(None));
    assert!(!Pacing::parse_flag(Some("0")));
    assert!(Pacing::parse_flag(Some("1")));
    Pacing::test_worker_fifo_and_overflow();
}

#[test]
fn fg_loss_classifier_and_rescue_state_machine() {
    use FgTelemetry::*;

    assert_eq!(expected_shown(4, 3), 4);
    assert_eq!(expected_shown(4, 1), 2);
    assert_eq!(classify_fg_loss(0, 2, 2), (false, 0));
    assert_eq!(classify_fg_loss(0, 1, 2), (true, 1));
    assert_eq!(classify_fg_loss(39, 0, 4), (true, 3));
    assert_eq!(classify_fg_loss(0, 2, 4), (false, 2));
    assert_eq!(classify_fg_loss(3, 2, 4), (true, 3));

    let mut r = Rescue::new();
    for t in [0, 1_000, 2_000] {
        assert_eq!(r.note(t, true, true), None);
    }
    assert!(matches!(
        r.note(3_000, true, true),
        Some(RescueStep::Began {
            attempt: 1,
            off_ms: RESCUE_OFF_FIRST_MS,
            ..
        })
    ));
    assert_eq!(r.hold(3_400), (true, None));
    assert!(matches!(
        r.hold(3_500),
        (false, Some(RescueStep::OffOver { attempt: 1, .. }))
    ));
    r.switched(true, || 3_500);
    assert_eq!(
        r.watch(13_501, 0),
        vec![RescueStep::StayedAway { attempt: 1 }]
    );
    assert_eq!(r.phase, RescuePhase::Idle);
}

use super::*;

#[test]
fn rtx50_6x_mfg_and_8gb_2x_cap_behave_accurately() {
    assert_eq!(cap_dlssg_count(5, Some(32_768), false), (5, false));
    assert_eq!(cap_dlssg_count(5, Some(16_384), false), (5, false));
    assert_eq!(cap_dlssg_count(5, Some(12_288), false), (5, false));
    assert_eq!(cap_dlssg_count(5, Some(10_240), false), (5, false));
    assert_eq!(cap_dlssg_count(9, Some(32_768), false), (5, false));

    assert_eq!(cap_dlssg_count(1, Some(12_288), false), (1, false));

    assert_eq!(cap_dlssg_count(5, Some(8_151), false), (1, true));
    assert_eq!(cap_dlssg_count(3, Some(8_192), false), (1, true));
    assert_eq!(cap_dlssg_count(2, Some(6_144), false), (1, true));

    assert_eq!(cap_dlssg_count(1, Some(8_192), false), (1, false));

    assert_eq!(cap_dlssg_count(5, Some(8_151), true), (5, false));
}

#[test]
fn vram_headroom_guard_debounces_and_defaults_for_6gb_and_8gb() {
    let mb = 1u64 << 20;
    let headroom = 512 * mb;
    let budget = 7_500 * mb;

    assert_eq!(DEFAULT_FG_VRAM_HEADROOM_MB, 0);
    assert_eq!(DEFAULT_FG_VRAM_HEADROOM_8GB_MB, 384);
    assert_eq!(DEFAULT_FG_VRAM_HEADROOM_6GB_FSR_MB, 160);
    assert_eq!(parse_headroom_mb(None, None, None, Generator::Dlss), 0);
    assert_eq!(
        parse_headroom_mb(None, Some(11_200), Some(12_288), Generator::Dlss),
        0
    );
    assert_eq!(
        parse_headroom_mb(None, Some(11_200), Some(12_288), Generator::Fsr),
        0
    );
    assert_eq!(
        parse_headroom_mb(None, Some(8_704), Some(10_240), Generator::Dlss),
        0
    );

    assert_eq!(
        parse_headroom_mb(None, Some(7_500), Some(8_192), Generator::Dlss),
        384
    );
    assert_eq!(
        parse_headroom_mb(None, Some(7_500), Some(8_192), Generator::Fsr),
        384
    );
    assert_eq!(
        parse_headroom_mb(None, Some(6_400), Some(8_192), Generator::Fsr),
        384
    );
    assert_eq!(
        parse_headroom_mb(None, Some(8_192), None, Generator::Fsr),
        384
    );

    assert_eq!(
        parse_headroom_mb(None, Some(5_300), Some(5_980), Generator::Fsr),
        160
    );
    assert_eq!(
        parse_headroom_mb(None, Some(5_300), Some(6_144), Generator::Fsr),
        160
    );
    assert_eq!(
        parse_headroom_mb(None, Some(5_800), Some(6_656), Generator::Fsr),
        160
    );
    assert_eq!(
        parse_headroom_mb(None, Some(5_300), Some(6_144), Generator::Dlss),
        384
    );
    assert_eq!(
        parse_headroom_mb(None, Some(5_300), Some(6_144), Generator::Mvfg),
        384
    );

    assert_eq!(
        parse_headroom_mb(Some("0"), Some(7_500), Some(8_192), Generator::Dlss),
        0
    );
    assert_eq!(
        parse_headroom_mb(Some("0"), Some(5_300), Some(6_144), Generator::Fsr),
        0
    );
    assert_eq!(
        parse_headroom_mb(Some("256"), Some(5_300), Some(6_144), Generator::Fsr),
        256
    );
    assert_eq!(
        parse_headroom_mb(Some("512"), Some(16_384), Some(16_384), Generator::Dlss),
        512
    );

    assert!(vram_allows_fg_alloc(budget, 6_900 * mb, headroom));
    assert!(vram_allows_fg_alloc(budget, budget - headroom, headroom));
    assert!(!vram_allows_fg_alloc(budget, budget - 511 * mb, headroom));
    assert!(!vram_allows_fg_alloc(budget, budget + 100 * mb, headroom));
    assert!(vram_allows_fg_alloc(budget, budget + 100 * mb, 0));

    let mut streak = 0u32;
    assert!(!vram_steady_guard_step(
        false,
        &mut streak,
        budget,
        budget - 100 * mb,
        headroom
    ));
    assert_eq!(streak, 0);
    assert!(!vram_steady_guard_step(
        false,
        &mut streak,
        budget,
        budget - 48 * mb,
        headroom
    ));
    assert_eq!(streak, 1);
    assert!(!vram_steady_guard_step(
        false,
        &mut streak,
        budget,
        budget - 48 * mb,
        headroom
    ));
    assert_eq!(streak, 2);

    assert!(!vram_steady_guard_step(
        false,
        &mut streak,
        budget,
        budget - 128 * mb,
        headroom
    ));
    assert_eq!(streak, 0);

    assert!(!vram_steady_guard_step(
        false,
        &mut streak,
        budget,
        budget - 32 * mb,
        headroom
    ));
    assert!(!vram_steady_guard_step(
        false,
        &mut streak,
        budget,
        budget - 32 * mb,
        headroom
    ));
    assert!(vram_steady_guard_step(
        false,
        &mut streak,
        budget,
        budget,
        headroom
    ));

    assert!(vram_steady_guard_step(
        true,
        &mut streak,
        budget,
        budget - 300 * mb,
        headroom
    ));
    assert!(!vram_steady_guard_step(
        true,
        &mut streak,
        budget,
        budget - 512 * mb,
        headroom
    ));
    assert_eq!(streak, 0);
}

#[test]
fn interval_ewma_filter_clamps_hitches_and_bimodal_sawtooth() {
    let mut f = IntervalFilter::new();
    let ms = Duration::from_millis;
    let us = Duration::from_micros;
    for _ in 0..4 {
        assert_eq!(f.push(ms(33)), ms(33));
    }

    assert_eq!(f.push(ms(100)), us(37_125));

    let after_recover = f.push(ms(33));
    assert!(after_recover < us(37_125) && after_recover > ms(33));

    let mut cur = after_recover;
    for _ in 0..16 {
        cur = f.push(ms(16));
    }
    assert!(cur >= ms(16) && cur < ms(17));

    let mut bimodal = IntervalFilter::new();
    let mut prev = bimodal.push(ms(28));
    for _ in 0..10 {
        let hi = bimodal.push(ms(50));
        assert!(
            hi.abs_diff(prev) <= ms(5),
            "unexpected jump on 50 ms: {prev:?} -> {hi:?}"
        );
        assert!(hi >= ms(10) && hi <= ms(35));
        prev = hi;
        let lo = bimodal.push(ms(7));
        assert!(
            lo.abs_diff(prev) <= ms(5),
            "unexpected jump on 7 ms: {prev:?} -> {lo:?}"
        );
        assert!(lo >= ms(10) && lo <= ms(35));
        prev = lo;
    }

    let mut f2 = IntervalFilter::new();
    assert_eq!(f2.push(us(500)), ms(4));

    assert_eq!(f2.push(ms(500)), us(4_500));

    let mut f3 = IntervalFilter::new();
    assert_eq!(f3.push(ms(120)), ms(120));
    let mut f4 = IntervalFilter::new();
    assert_eq!(f4.push(ms(250)), ms(160));
}

#[test]
fn env_framegen_multiplier_supports_2x_through_6x() {
    assert_eq!(parse_env_framegen_count(None, None), None);
    assert_eq!(parse_env_framegen_count(Some("0"), Some("4")), None);
    assert_eq!(parse_env_framegen_count(Some("1"), None), Some(1));
    assert_eq!(parse_env_framegen_count(Some("1"), Some("2")), Some(1));
    assert_eq!(parse_env_framegen_count(Some("1"), Some("3")), Some(2));
    assert_eq!(parse_env_framegen_count(Some("1"), Some("4")), Some(3));
    assert_eq!(parse_env_framegen_count(Some("1"), Some("5")), Some(4));
    assert_eq!(parse_env_framegen_count(Some("1"), Some("6")), Some(5));
    assert_eq!(parse_env_framegen_count(Some("1"), Some("7")), None);
    assert_eq!(parse_env_framegen_count(Some("1"), Some("1")), None);
}

#[test]
fn camera_f64_analytic_inverse_and_finite_guard() {
    let m = [[f32::NAN; 4]; 4];
    assert_eq!(finite_or_identity(m), IDENTITY_F32);
    assert_eq!(parse_pair(None), [1.0, 1.0]);
    assert_eq!(parse_pair(Some("-1, 1")), [-1.0, 1.0]);
    assert_eq!(parse_pair(Some("0, 1")), [1.0, 1.0]);
    assert_eq!(
        parse_headroom_mb(None, None, None, Generator::Dlss),
        DEFAULT_FG_VRAM_HEADROOM_MB
    );
    assert_eq!(
        parse_headroom_mb(None, Some(7_500), Some(8_192), Generator::Dlss),
        DEFAULT_FG_VRAM_HEADROOM_8GB_MB
    );
    assert_eq!(
        parse_headroom_mb(None, Some(5_300), Some(6_144), Generator::Fsr),
        DEFAULT_FG_VRAM_HEADROOM_6GB_FSR_MB
    );
    assert_eq!(
        parse_headroom_mb(Some("0"), Some(7_500), Some(8_192), Generator::Dlss),
        0
    );
    assert_eq!(
        parse_headroom_mb(Some("768"), Some(16_384), Some(16_384), Generator::Dlss),
        768
    );
}

#[test]
fn pace_anchor_cap_keeps_kept_before_next_present_and_avoids_sub_ms_overshoot() {
    for interval in [
        Duration::from_millis(4),
        Duration::from_micros(16_667),
        Duration::from_micros(33_333),
        Duration::from_micros(66_667),
        Duration::from_millis(160),
    ] {
        for each in 1..=MOST_GENERATED {
            let step = interval / (each + 1);
            let cap = anchor_wait_cap(interval, each);
            let kept_at = step * each + cap;
            assert!(
                kept_at < interval,
                "each={each} interval={interval:?}: kept_at={kept_at:?} must stay < interval"
            );
            assert!(
                cap > Duration::ZERO,
                "each={each} interval={interval:?}: cap must be positive"
            );
        }
    }

    assert_eq!(
        anchor_wait_cap(Duration::from_millis(66), 1),
        Duration::from_millis(32)
    );
    assert_eq!(
        anchor_wait_cap(Duration::from_millis(34), 1),
        Duration::from_millis(16)
    );
    assert_eq!(
        anchor_wait_cap(Duration::from_millis(64), 3),
        Duration::from_millis(15)
    );
    assert_eq!(
        anchor_wait_cap(Duration::from_millis(60), 5),
        Duration::from_millis(9)
    );

    let base = Instant::now();
    let interval = Duration::from_millis(32);
    assert_eq!(anchor_shift(base, base, interval, 1), Duration::ZERO);
    assert_eq!(
        anchor_shift(base, base + Duration::from_millis(10), interval, 1),
        Duration::from_millis(10)
    );
    assert_eq!(
        anchor_shift(base, base + Duration::from_millis(25), interval, 1),
        Duration::from_millis(15)
    );
    assert_eq!(
        anchor_shift(base, base + Duration::from_millis(25), interval, 3),
        Duration::from_millis(7)
    );

    assert_eq!(pacer_wait_ms(Duration::ZERO), None);
    assert_eq!(pacer_wait_ms(Duration::from_micros(1)), None);
    assert_eq!(pacer_wait_ms(Duration::from_micros(999)), None);
    assert_eq!(pacer_wait_ms(Duration::from_millis(1)), Some(1));
    assert_eq!(pacer_wait_ms(Duration::from_micros(15_900)), Some(15));
    assert_eq!(pacer_wait_ms(Duration::from_millis(500)), Some(250));

    let mut waiting = VecDeque::from([
        (base + Duration::from_millis(8), Shown::Generated(1)),
        (base + Duration::from_millis(16), Shown::Kept),
    ]);
    shift_waiting(&mut waiting, Duration::from_millis(4));
    assert_eq!(
        waiting[0],
        (base + Duration::from_millis(12), Shown::Generated(1))
    );
    assert_eq!(waiting[1], (base + Duration::from_millis(20), Shown::Kept));

    assert!(parse_pace_made(None));
    assert!(parse_pace_made(Some("1")));
    assert!(!parse_pace_made(Some("0")));
    assert!(!parse_pace_made(Some("off")));
    assert!(!parse_pace_made(Some("false")));
}

#[test]
fn take_due_skips_superseded_generated_frames_but_never_skips_kept() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;

    let mut q = VecDeque::from([
        (t0 + ms(10), Shown::Generated(1)),
        (t0 + ms(20), Shown::Kept),
    ]);
    assert_eq!(take_due(&mut q, t0 + ms(5)), (None, 0));
    assert_eq!(q.len(), 2);

    assert_eq!(
        take_due(&mut q, t0 + ms(12)),
        (Some(Shown::Generated(1)), 0)
    );
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].1, Shown::Kept);

    let mut q2 = VecDeque::from([
        (t0 + ms(10), Shown::Generated(1)),
        (t0 + ms(15), Shown::Generated(2)),
        (t0 + ms(25), Shown::Kept),
    ]);
    assert_eq!(
        take_due(&mut q2, t0 + ms(18)),
        (Some(Shown::Generated(2)), 1)
    );
    assert_eq!(q2.len(), 1);
    assert_eq!(q2[0].1, Shown::Kept);

    let mut q3 = VecDeque::from([
        (t0 + ms(10), Shown::Generated(1)),
        (t0 + ms(15), Shown::Generated(2)),
        (t0 + ms(20), Shown::Kept),
    ]);
    assert_eq!(take_due(&mut q3, t0 + ms(30)), (Some(Shown::Kept), 2));
    assert!(q3.is_empty());

    let mut q4 = VecDeque::from([
        (t0 + ms(10), Shown::Kept),
        (t0 + ms(15), Shown::Generated(1)),
    ]);
    assert_eq!(take_due(&mut q4, t0 + ms(20)), (Some(Shown::Kept), 0));
    assert_eq!(q4.len(), 1);
    assert_eq!(q4[0].1, Shown::Generated(1));
}

#[test]
fn choose_generator_auto_upgrades_to_mvfg_for_gt_2x_and_preserves_rtx50_dlss_mfg() {
    assert_eq!(
        choose_generator(1, 3, Some(1), Some(1), Some(3)),
        (Generator::Dlss, false)
    );
    assert_eq!(
        choose_generator(2, 3, Some(3), Some(1), Some(3)),
        (Generator::Fsr, false)
    );
    assert_eq!(
        choose_generator(3, 1, Some(3), Some(1), Some(3)),
        (Generator::Mvfg, false)
    );

    assert_eq!(
        choose_generator(0, 1, Some(3), Some(1), Some(3)),
        (Generator::Dlss, false)
    );
    assert_eq!(
        choose_generator(0, 2, Some(3), Some(1), Some(3)),
        (Generator::Dlss, false)
    );
    assert_eq!(
        choose_generator(0, 3, Some(3), Some(1), Some(3)),
        (Generator::Dlss, false)
    );
    assert_eq!(
        choose_generator(0, 5, Some(5), Some(1), Some(3)),
        (Generator::Dlss, false)
    );

    assert_eq!(
        choose_generator(0, 1, Some(1), Some(1), Some(3)),
        (Generator::Dlss, false)
    );
    assert_eq!(
        choose_generator(0, 2, Some(1), Some(1), Some(3)),
        (Generator::Mvfg, true)
    );
    assert_eq!(
        choose_generator(0, 3, Some(1), Some(1), Some(3)),
        (Generator::Mvfg, true)
    );

    assert_eq!(
        choose_generator(0, 1, None, Some(1), Some(3)),
        (Generator::Fsr, false)
    );
    assert_eq!(
        choose_generator(0, 2, None, Some(1), Some(3)),
        (Generator::Mvfg, true)
    );
    assert_eq!(
        choose_generator(0, 3, None, Some(1), Some(3)),
        (Generator::Mvfg, true)
    );

    assert_eq!(
        choose_generator(0, 1, None, None, Some(3)),
        (Generator::Mvfg, false)
    );
    assert_eq!(
        choose_generator(0, 3, None, None, Some(3)),
        (Generator::Mvfg, false)
    );

    assert_eq!(
        choose_generator(0, 3, None, None, None),
        (Generator::Dlss, false)
    );
}

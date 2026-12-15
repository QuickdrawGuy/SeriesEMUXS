use super::*;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

#[test]
fn share_under_protects_up_to_10gb_and_avoids_12gb_plus() {
    assert_eq!(SHARE_UNDER, 10 * GIB);

    assert!(5 * GIB < SHARE_UNDER);
    assert!(7 * GIB < SHARE_UNDER);
    assert!(9 * GIB < SHARE_UNDER);

    assert!(!(11 * GIB < SHARE_UNDER));
    assert!(!(15 * GIB < SHARE_UNDER));
    assert!(!(22 * GIB < SHARE_UNDER));
}

#[test]
fn budget_smoother_averages_32_samples_and_ignores_zeros() {
    let mut s = BudgetSmoother::new();
    assert_eq!(s.push(0), 0);

    assert_eq!(s.push(5120 * MIB), 5120 * MIB);
    assert_eq!(s.push(5080 * MIB), 5100 * MIB);

    assert_eq!(s.push(0), 5100 * MIB);

    let mut s2 = BudgetSmoother::new();
    for _ in 0..STEADY_WINDOW {
        assert_eq!(s2.push(5000 * MIB), 5000 * MIB);
    }

    assert_eq!(s2.push(4968 * MIB), 4999 * MIB);

    let mut last = 0;
    for _ in 0..STEADY_WINDOW {
        last = s2.push(5064 * MIB);
    }
    assert_eq!(last, 5064 * MIB);
}

#[test]
fn small_card_targets_do_not_double_subtract_fg_and_leave_12gb_24gb_untouched() {
    let margin = MARGIN_LEAST;
    let overhead = SMALL_CARD_OVERHEAD_DEFAULT_MB * MIB;
    let fg_2x = fg_headroom_for(1);
    assert_eq!(fg_headroom_for(0), 0);
    assert_eq!(fg_2x, 512 * MIB);

    let b12 = 11_000 * MIB;
    let expected_12 = b12 - (b12 / 16).max(margin);
    assert_eq!(target_for(b12, margin, overhead, 0, false), expected_12);
    assert_eq!(target_for(b12, margin, overhead, fg_2x, false), expected_12);

    let b24 = 23_000 * MIB;
    let expected_24 = b24 - (b24 / 16).max(margin);
    assert_eq!(target_for(b24, margin, overhead, 0, false), expected_24);
    assert_eq!(target_for(b24, margin, overhead, fg_2x, false), expected_24);

    let b6 = 5_116 * MIB;
    let full_6 = b6 - (b6 / 16).max(margin);
    let t6_off = target_for(b6, margin, overhead, 0, false);
    assert_eq!(t6_off, b6 - overhead);
    assert!(
        b6 - t6_off >= 420 * MIB,
        "6 GB card must leave >= 420 MiB unaccounted headroom"
    );

    let t6_fg = target_for(b6, margin, overhead, fg_2x, false);
    assert_eq!(t6_fg, (b6 - overhead).min(full_6 - fg_2x));
    assert!(
        t6_fg > t6_off - fg_2x,
        "FG headroom must not double-subtract small-card overhead"
    );

    let big_oh = 1024 * MIB;
    assert_eq!(target_for(b6, margin, big_oh, fg_2x, false), b6 - big_oh);

    let b8 = 7_200 * MIB;
    let full_8 = b8 - (b8 / 16).max(margin);
    let t8_off = target_for(b8, margin, overhead, 0, false);
    assert_eq!(t8_off, b8 - overhead);
    assert!(
        t8_off > b8 * 70 / 100,
        "8 GB card must never be capped near 50%"
    );

    let t8_fg = target_for(b8, margin, overhead, fg_2x, false);
    assert_eq!(t8_fg, (b8 - overhead).min(full_8 - fg_2x));
    assert!(t8_fg > b8 * 70 / 100);

    assert_eq!(
        target_for(b6, margin, overhead, 0, true),
        (t6_off - TIGHT_TRIM_EXTRA).max(b6 / 2)
    );
}

#[test]
fn may_place_and_shared_commit_pressure_signal() {
    let margin = MARGIN_LEAST;
    let overhead = SMALL_CARD_OVERHEAD_DEFAULT_MB * MIB;
    let fg_2x = fg_headroom_for(1);

    let f12 = Figures {
        budget: 11_000 * MIB,
        system: 11_000 * MIB,
        used: 0,
    };
    assert_eq!(
        place_limit_for(f12, margin, overhead, 0, false),
        f12.budget / 10 * 8
    );
    assert_eq!(
        place_limit_for(f12, margin, overhead, fg_2x, false),
        f12.budget / 10 * 8
    );

    let f6 = Figures {
        budget: 5_116 * MIB,
        system: 5_116 * MIB,
        used: 0,
    };
    let overhead_6 = small_card_overhead_for(f6.budget);
    let lim6_off = place_limit_for(f6, margin, overhead_6, 0, false);
    let lim6_fg = place_limit_for(f6, margin, overhead_6, fg_2x, false);
    let lim6_tight = place_limit_for(f6, margin, overhead_6, 0, true);
    assert!(lim6_fg < lim6_off);
    assert!(lim6_tight >= lim6_off);

    let f4 = Figures {
        budget: 3_200 * MIB,
        system: 3_200 * MIB,
        used: 0,
    };
    let overhead_4 = small_card_overhead_for(f4.budget);
    assert_eq!(overhead_4, 512 * MIB);
    let lim4_off = place_limit_for(f4, margin, overhead_4, 0, false);
    let lim4_fg = place_limit_for(f4, margin, overhead_4, fg_2x, false);
    assert!(lim4_off > f4.budget / 2, "4 GB target must not collapse to half-budget floor");
    assert!(lim4_fg < lim4_off, "4 GB FG headroom must tighten limit");

    let shared_budget = 8_000 * MIB;
    assert!(!is_shared_or_commit_tight(
        shared_budget,
        shared_budget * 69 / 100,
        Some(4 * GIB)
    ));
    assert!(is_shared_or_commit_tight(
        shared_budget,
        shared_budget * 70 / 100,
        Some(4 * GIB)
    ));
    assert!(is_shared_or_commit_tight(
        shared_budget,
        0,
        Some(3 * GIB - 1)
    ));
    assert!(!is_shared_or_commit_tight(shared_budget, 0, Some(3 * GIB)));
    assert!(!is_shared_or_commit_tight(0, 0, None));
}

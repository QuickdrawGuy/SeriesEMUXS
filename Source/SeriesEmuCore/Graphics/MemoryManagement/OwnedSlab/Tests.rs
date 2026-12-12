
use super::*;

fn counts() -> &'static Counts {
    Box::leak(Box::default())
}

#[test]
fn copies_are_placed_one_after_another_on_64_kib() {
    assert_eq!(fit(0, 1), Some((0, ALIGN)));
    assert_eq!(fit(ALIGN, 3 * ALIGN), Some((ALIGN, 4 * ALIGN)));
    assert_eq!(fit(ALIGN + 1, ALIGN), Some((2 * ALIGN, 3 * ALIGN)));
}

#[test]
fn a_copy_that_does_not_fit_asks_for_a_new_heap() {
    assert_eq!(fit(HEAP - ALIGN, ALIGN), Some((HEAP - ALIGN, HEAP)));
    assert_eq!(fit(HEAP - ALIGN, ALIGN + 1), None);
    assert_eq!(fit(HEAP, 1), None);
    assert_eq!(fit(u64::MAX - 1, ALIGN), None);
}

#[test]
fn the_largest_copy_fits_a_fresh_heap_many_times() {
    const { assert!(LARGEST <= HEAP / 16) };
    assert_eq!(fit(0, LARGEST), Some((0, LARGEST)));
}

#[test]
fn copies_and_heaps_are_counted_until_let_go() {
    let c = counts();
    let mut slabs = Slabs::<u32> {
        counts: c,
        now: None,
    };
    let a = slabs.place(1, || Some(1)).unwrap();
    let b = slabs.place(ALIGN + 1, || unreachable!()).unwrap();
    assert_eq!((a.0, a.1, b.0, b.1), (1, 0, 1, ALIGN));
    assert_eq!(
        (c.live.load(Relaxed), c.kept.load(Relaxed)),
        (3 * ALIGN, HEAP)
    );
    assert!(slabs.place(LARGEST + 1, || unreachable!()).is_none());
    drop((a, b));
    assert_eq!(c.live.load(Relaxed), 0);
    // The heap placed in now is still kept.
    assert_eq!(c.kept.load(Relaxed), HEAP);
    slabs.now = None;
    assert_eq!(c.kept.load(Relaxed), 0);
}

/// Places 200,000 copies of 64 KiB, the `n`th let go `life(n)` copies
/// later (never for `None`), and checks after each that the heaps kept
/// stay within twice the most copies alive so far, the slack and the
/// heap being filled. Returns the copies placed, those left to commit,
/// and the bytes of copies alive and of heaps kept at the end.
fn churn(life: impl Fn(u32) -> Option<u32>) -> (u32, u32, u64, u64) {
    let c = counts();
    let mut slabs = Slabs::<u32> {
        counts: c,
        now: None,
    };
    let mut alive: std::collections::BTreeMap<u32, Vec<Placed>> = Default::default();
    let mut forever = Vec::new();
    let (mut placed, mut committed, mut most) = (0, 0, 0);
    for n in 0..200_000u32 {
        alive.remove(&n);
        match slabs.place(ALIGN, || Some(n)) {
            Some((_, _, p)) => {
                placed += 1;
                match life(n) {
                    Some(l) => alive.entry(n + l.max(1)).or_default().push(p),
                    None => forever.push(p),
                }
            }
            None => committed += 1,
        }
        let (live, kept) = (c.live.load(Relaxed), c.kept.load(Relaxed));
        most = most.max(live);
        assert!(
            kept <= 2 * most + SLACK + HEAP,
            "kept {kept} most alive {most} at {n}"
        );
    }
    (
        placed,
        committed,
        c.live.load(Relaxed),
        c.kept.load(Relaxed),
    )
}

/// Copies let go after a few hundred others, as a frame's are: all are
/// placed.
#[test]
fn short_lived_copies_are_all_placed() {
    let (placed, committed, _, kept) = churn(|n| Some(200 + n % 300));
    assert_eq!((placed, committed), (200_000, 0));
    // The copies of about two heaps alive at the end.
    assert!(kept <= 3 * HEAP, "kept {kept}");
}

/// Lifetimes from one copy to about 100,000, spread: the heaps kept stay
/// within the bound, and every copy is placed or committed.
#[test]
fn staggered_lifetimes_stay_within_the_bound() {
    let (placed, committed, _, _) = churn(|n| Some(n.wrapping_mul(2_654_435_761) % 100_000));
    assert_eq!(placed + committed, 200_000);
}

/// One copy in seven kept for good pins every heap: past the bound the
/// rest are committed on their own, and the heaps kept stay within it.
#[test]
fn copies_kept_for_good_fall_back_to_their_own_buffers() {
    let (placed, committed, _, _) = churn(|n| (n % 7 != 0).then_some(300));
    assert!(
        placed > 0 && committed > 0,
        "placed {placed} committed {committed}"
    );
}

#[test]
fn shared_heap_switch_defaults_on_and_zero_disables() {
    assert!(enabled_from(None));
    assert!(enabled_from(Some("")));
    assert!(enabled_from(Some("1")));
    assert!(!enabled_from(Some("0")));
    assert!(!enabled_from(Some(" 0 ")));
}

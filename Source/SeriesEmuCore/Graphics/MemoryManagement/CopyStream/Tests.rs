
use super::*;
fn sequence(v: &[Info], fast: bool, batch: bool) -> Vec<Vec<(usize, u64)>> {
    let fallback = || {
        let places: Vec<(usize, u64, u64)> = v.iter().map(|c| (c.0, c.2, c.4)).collect();
        crate::Graphics::Host::copy_runs(&places)
    };
    let mut p = if fast {
        prepare(v.len(), |i| v[i], fallback)
    } else {
        Runs::Indexed(fallback())
    };
    (0..p.len())
        .map(|k| {
            let mut ops = vec![];
            p.emit(k, |i| v[i], batch, |i, n| ops.push((i, n)));
            ops
        })
        .collect()
}

#[test]
fn direct_only_for_disjoint_writes_in_emission_order() {
    let mut v = vec![
        (1, 1, 0, 0, 4, 0),
        (1, 1, 4, 4, 4, 0),
        (1, 1, 8, 8, 4, 1),
        (2, 1, 0, 0, 4, 0),
    ];
    assert!(linear(v.len(), &|i| v[i]));
    assert_eq!(sequence(&v, true, true), [vec![(0, 8), (2, 4), (3, 4)]]);
    assert_eq!(sequence(&v, true, false), sequence(&v, false, false));
    for bad in [
        (1, 1, 3, 4, 4, 0),
        (1, 0, 4, 4, 4, 0),
        (0, 1, 4, 4, 4, 0),
        (1, 1, 4, 4, 0, 0),
        (1, 1, u64::MAX, 4, 4, 0),
    ] {
        v[1] = bad;
        assert!(!linear(v.len(), &|i| v[i]));
    }
    assert_eq!(prepare(0, |_| unreachable!(), Vec::new).len(), 0);
}

#[test]
fn direct_and_indexed_emission_agree() {
    let mut seed = 391u64;
    for trial in 0..1200 {
        let mut v = vec![];
        for i in 0..trial % 97 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let d = (seed >> 60) as usize % 3;
            let pos = match trial % 4 {
                0 => i * 8,
                1 => ((seed >> 30) % 4) * 7,
                2 => 0,
                _ => (seed >> 31) % 48,
            };
            let len = if trial % 4 == 3 { 1 + seed % 20 } else { 7 };
            v.push((d, 2, pos, i * 32, len, i as usize % 2));
        }
        for batch in [false, true] {
            assert_eq!(sequence(&v, true, batch), sequence(&v, false, batch));
        }
    }
}

#[test]
fn direct_emission_preserves_order_and_source_gaps() {
    let mut v = Vec::new();
    for i in 0..512u64 {
        v.push((
            (i / 128) as usize,
            (i / 32) as usize,
            i * 4,
            i * 4 + i / 7,
            4,
            (i / 9) as usize % 2,
        ));
    }
    assert!(linear(v.len(), &|i| v[i]));
    for batch in [false, true] {
        assert_eq!(sequence(&v, true, batch), sequence(&v, false, batch));
    }
    // A source change does not allow overlap in the same destination.
    v[32].2 = v[31].2;
    assert!(!linear(v.len(), &|i| v[i]));
}

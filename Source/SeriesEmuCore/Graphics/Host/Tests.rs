use super::*;

fn assert_copy_runs_equivalent(copies: &[(usize, u64, u64)], runs: &[Vec<usize>]) {
    use std::collections::{HashMap, HashSet};
    let mut expected: HashMap<(usize, u64), usize> = HashMap::new();
    for (i, &(to, at, len)) in copies.iter().enumerate() {
        for b in at..at + len {
            expected.insert((to, b), i);
        }
    }
    let mut actual: HashMap<(usize, u64), usize> = HashMap::new();
    for run in runs {
        assert!(!run.is_empty());
        assert!(
            run.windows(2).all(|w| w[0] < w[1]),
            "run indices not sorted: {run:?}"
        );
        let mut touched: HashSet<(usize, u64)> = HashSet::new();
        for &i in run {
            let (to, at, len) = copies[i];
            for b in at..at + len {
                assert!(
                    touched.insert((to, b)),
                    "intra-run overlap on buf {to} byte {b} in run {run:?} for copies {copies:?}"
                );
                actual.insert((to, b), i);
            }
        }
    }
    assert_eq!(
        actual, expected,
        "final bytes mismatch for copies {copies:?}, runs {runs:?}"
    );
}

#[test]
fn copy_runs_handles_disjoint_covering_overlapping_and_out_of_order() {
    assert!(copy_runs(&[]).is_empty());
    assert_eq!(copy_runs(&[(1, 0, 16)]), vec![vec![0]]);

    let disjoint = vec![(2, 16, 16), (1, 0, 8), (2, 0, 16), (1, 8, 8)];
    let runs = copy_runs(&disjoint);
    assert_eq!(runs, vec![vec![0, 1, 2, 3]]);
    assert_copy_runs_equivalent(&disjoint, &runs);

    let overwrite = vec![(1, 0, 16), (1, 0, 16)];
    let runs = copy_runs(&overwrite);
    assert_eq!(runs, vec![vec![1]]);
    assert_copy_runs_equivalent(&overwrite, &runs);

    let covered = vec![(1, 0, 20), (1, 0, 10), (1, 10, 10)];
    let runs = copy_runs(&covered);
    assert_eq!(runs, vec![vec![1, 2]]);
    assert_copy_runs_equivalent(&covered, &runs);

    let chain = vec![(1, 0, 10), (1, 5, 10), (1, 10, 10)];
    let runs = copy_runs(&chain);
    assert_eq!(runs, vec![vec![0], vec![1], vec![2]]);
    assert_copy_runs_equivalent(&chain, &runs);

    let two_bufs = vec![(1, 0, 10), (1, 5, 10), (2, 0, 10), (2, 5, 10)];
    let runs = copy_runs(&two_bufs);
    assert_eq!(runs, vec![vec![0, 2], vec![1, 3]]);
    assert_copy_runs_equivalent(&two_bufs, &runs);

    let mixed = vec![
        (1, 10, 10),
        (2, 0, 8),
        (1, 30, 5),
        (1, 15, 10),
        (2, 4, 4),
        (2, 0, 4),
        (3, 0, 6),
    ];
    let runs = copy_runs(&mixed);
    assert_copy_runs_equivalent(&mixed, &runs);

    assert!(!runs.iter().flatten().any(|&i| i == 1));

    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..64 {
        let count = (next() % 24) as usize;
        let copies: Vec<(usize, u64, u64)> = (0..count)
            .map(|_| {
                let to = (next() % 4) as usize + 1;
                let at = next() % 32;
                let len = (next() % 12) + 1;
                (to, at, len)
            })
            .collect();
        let runs = copy_runs(&copies);
        assert_copy_runs_equivalent(&copies, &runs);
    }
}

use super::*;

#[test]
fn memory_caps_scale_with_vram_and_ram() {
    const GIB: u64 = 1 << 30;
    assert_eq!(window_mapped_most_for(Some(8 * GIB)), 256 << 20);
    assert_eq!(window_mapped_most_for(Some(9 * GIB)), 256 << 20);
    assert_eq!(window_mapped_most_for(Some(12 * GIB)), 1024 << 20);
    assert_eq!(window_mapped_most_for(Some(13 * GIB)), 1024 << 20);
    assert_eq!(window_mapped_most_for(Some(16 * GIB)), 1536 << 20);
    assert_eq!(window_mapped_most_for(Some(18 * GIB)), 1536 << 20);
    assert_eq!(window_mapped_most_for(Some(24 * GIB)), 4096 << 20);
    assert_eq!(window_mapped_most_for(None), 1024 << 20);

    assert_eq!(card_most_for(16 * GIB, None), 384 << 20);
    assert_eq!(card_most_for(32 * GIB, None), 1024 << 20);
    assert_eq!(card_most_for(0, None), 1024 << 20);

    let gib_6_5 = 6 * GIB + (512 << 20);
    assert_eq!(card_most_for(32 * GIB, Some(6 * GIB)), 256 << 20);
    assert_eq!(card_most_for(32 * GIB, Some(gib_6_5)), 256 << 20);
    assert_eq!(card_most_for(16 * GIB, Some(6 * GIB)), 256 << 20);
    assert_eq!(card_most_for(32 * GIB, Some(7 * GIB)), 384 << 20);
    assert_eq!(card_most_for(32 * GIB, Some(8 * GIB)), 384 << 20);
    assert_eq!(card_most_for(32 * GIB, Some(9 * GIB)), 384 << 20);
    assert_eq!(card_most_for(32 * GIB, Some(12 * GIB)), 1024 << 20);
    assert_eq!(card_most_for(32 * GIB, Some(24 * GIB)), 1024 << 20);
    assert_eq!(card_most_for(16 * GIB, Some(12 * GIB)), 384 << 20);

    assert_eq!(snapshot_pool_kept_for(16 * GIB), 128 << 20);
    assert_eq!(snapshot_pool_kept_for(32 * GIB), 256 << 20);
    assert_eq!(snapshot_pool_kept_for(64 * GIB), 512 << 20);
    assert_eq!(snapshot_pool_kept_for(0), 256 << 20);

    assert_eq!(eviction_cap_for(Some(GIB)), 128);
    assert_eq!(eviction_cap_for(Some(2 * GIB)), 32);
    assert_eq!(eviction_cap_for(None), 32);
}

#[test]
fn wide_worker_count_caps_to_hybrid_fast_cores() {
    assert_eq!(wide_worker_count(8, None), 2);
    assert_eq!(wide_worker_count(16, None), 4);
    assert_eq!(wide_worker_count(32, None), 6);
    assert_eq!(wide_worker_count(24, Some(8)), 6);
    assert_eq!(wide_worker_count(20, Some(6)), 5);
    assert_eq!(wide_worker_count(16, Some(4)), 3);
    assert_eq!(wide_worker_count(16, Some(2)), 1);
    assert_eq!(wide_worker_count(16, Some(1)), 1);
}

fn make_test_entry(end: u64) -> Entry {
    Entry {
        end,
        shadow: None,
        taken: false,
        upload: false,
        object: None,
    }
}

fn walk_holding_span(
    map: &BTreeMap<(u64, usize), Entry>,
    address: u64,
    end: u64,
) -> Option<((u64, usize), u64, u64)> {
    let mut from = None;
    let mut passed = 0u64;
    for (k, e) in map.range(..=(address, usize::MAX)).rev() {
        let from = *from.get_or_insert(k.0);
        if e.end >= end {
            let until = map
                .range((
                    std::ops::Bound::Excluded((address, usize::MAX)),
                    std::ops::Bound::Unbounded,
                ))
                .next()
                .map_or(u64::MAX, |(k, _)| k.0);
            return Some((*k, from.max(passed), until));
        }
        passed = passed.max(e.end);
    }
    None
}

#[test]
fn buffer_index_finds_outer_past_100_nested_buffers_and_matches_walk() {
    let mut b = Buffers::new();
    assert_eq!(holding(&b, 0x1000, 0x1040), None);
    assert_eq!(holding_span(&b, 0x1000, 0x1040), None);

    let outer_start = 0x1_0000_0000_u64;
    let outer_end = outer_start + (16 << 20);
    b.insert((outer_start, 1), make_test_entry(outer_end));
    for i in 0..150usize {
        let s = outer_start + ((i as u64 + 1) * 0x1000);
        b.insert((s, 100 + i), make_test_entry(s + 0x800));
    }

    let query_addr = outer_start + 150 * 0x1000 + 0x900;
    let query_end = query_addr + 0x100;
    assert_eq!(holding(&b, query_addr, query_end), Some((outer_start, 1)));
    assert_eq!(
        holding_span(&b, query_addr, query_end),
        walk_holding_span(&b.map, query_addr, query_end)
    );

    let span_addr = outer_start + 150 * 0x1000 + 0x400;
    assert_eq!(
        holding(&b, span_addr, span_addr + 0x800),
        Some((outer_start, 1))
    );
    assert_eq!(
        holding_span(&b, span_addr, span_addr + 0x800),
        walk_holding_span(&b.map, span_addr, span_addr + 0x800)
    );

    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut state = Buffers::new();
    let base = 0x7d00_0000_0000_u64;
    let mut live: Vec<(u64, usize)> = Vec::new();
    for round in 0..20 {
        for _ in 0..40 {
            let id = 1 + (next() % 40) as usize;
            let start = base + (next() % 1024) * 64;
            let len = match next() % 8 {
                0 => 64 << 10,
                1 => 4 << 10,
                _ => 64 + (next() % 8) * 64,
            };
            state.insert((start, id), make_test_entry(start + len));
            live.push((start, id));
        }
        for _ in 0..(round % 3) * 15 {
            let key = live.swap_remove((next() % live.len() as u64) as usize);
            state.remove(&key);
        }
        for _ in 0..300 {
            let address = base - 512 + next() % (1024 * 64 + (80 << 10));
            let end = address + 1 + next() % 300;
            let want = walk_holding_span(&state.map, address, end);
            assert_eq!(
                holding_span(&state, address, end),
                want,
                "round {round}: {address:#x}..{end:#x}"
            );
            assert_eq!(holding(&state, address, end), want.map(|(k, _, _)| k));
        }
    }
}

#[test]
fn changed_runs_avx2_matches_scalar() {
    let check = |a: &[u8], b: &[u8]| {
        let scalar = changed_runs_scalar(a, b);
        assert_eq!(changed_runs(a, b), scalar);
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: runtime-verified AVX2 above.
            let vec_runs = unsafe { changed_runs_avx2(a, b) };
            assert_eq!(vec_runs, scalar);
        }
    };

    check(&[], &[]);
    for len in [
        1, 7, 8, 9, 31, 32, 33, 63, 64, 65, 127, 128, 129, 255, 256, 257, 513,
    ] {
        let zeros = vec![0u8; len];
        let ones = vec![0xAAu8; len];
        check(&zeros, &zeros);
        check(&zeros, &ones);
        check(&zeros[..len - 1], &ones);
    }

    let base = vec![0x42u8; 300];
    for pos in 0..270 {
        let mut mutated = base.clone();
        mutated[pos] ^= 0xFF;
        check(&mutated, &base);
    }

    let mut a = vec![0u8; 4096];
    let mut b = vec![0u8; 4096];
    for i in 0..a.len() {
        a[i] = (i.wrapping_mul(37) ^ (i >> 3)) as u8;
        b[i] = a[i];
    }

    for &(off, len) in &[
        (0, 1),
        (17, 3),
        (31, 2),
        (64, 32),
        (127, 33),
        (300, 130),
        (4090, 6),
    ] {
        for k in off..off + len {
            b[k] ^= 0x5A;
        }
    }
    for k in (1000..1120).step_by(2) {
        b[k] ^= 0x01;
    }
    check(&a, &b);
}

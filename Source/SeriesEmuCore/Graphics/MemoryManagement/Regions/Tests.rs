use super::*;

#[test]
fn taken_in_clamps_sorts_coalesces_and_ignores_pool() {
    let mut map = BTreeMap::new();
    map.insert(0x1000, (0x3000, Owner::Taken));
    map.insert(0x3000, (0x4000, Owner::Taken));
    map.insert(0x5000, (0x7000, Owner::Pool));
    map.insert(0x8000, (0xC000, Owner::Taken));

    assert_eq!(
        taken_in_map(&map, 0x2000, 0xA000),
        vec![(0x2000, 0x4000), (0x8000, 0xA000)]
    );
    assert_eq!(
        taken_in_map(&map, 0x4000, 0x8000),
        Vec::<(usize, usize)>::new()
    );
    assert_eq!(
        taken_in_map(&map, 0x9000, 0x9000),
        Vec::<(usize, usize)>::new()
    );
}

#[test]
fn clamp_outside_taken_aligns_inward_64k_then_4k_then_exact() {
    let start = 0x1000_0000usize;
    let window_end = start + (4 << 20);
    let mut map = BTreeMap::new();

    map.insert(start, (start + 0x100, Owner::Taken));
    map.insert(start + 0x3F_FF00, (window_end, Owner::Taken));

    map.insert(start + 0x20_0000, (start + 0x21_0000, Owner::Pool));

    assert_eq!(
        clamp_outside_taken_map(&map, start + 0x2_0000, start + 0x3_0000, start, window_end),
        Some((start + 0x1_0000, start + 0x3F_0000))
    );

    assert_eq!(
        clamp_outside_taken_map(&map, start + 0x2000, start + 0x3000, start, window_end),
        Some((start + 0x1000, start + 0x3F_0000))
    );

    assert_eq!(
        clamp_outside_taken_map(&map, start + 0x200, start + 0x400, start, window_end),
        Some((start + 0x100, start + 0x3F_0000))
    );

    assert_eq!(
        clamp_outside_taken_map(&map, start + 0x80, start + 0x200, start, window_end),
        None
    );
    assert_eq!(
        clamp_outside_taken_map(
            &map,
            start + 0x3F_FE00,
            start + 0x3F_FF80,
            start,
            window_end
        ),
        None
    );
}

#[test]
fn public_take_clamp_and_taken_in_roundtrip() {
    let base = 0x7000_0000_0000usize;
    let window_end = base + (4 << 20);
    let taken_start = base + (1 << 20);
    let taken_len = 256 << 10;
    assert!(take(taken_start, taken_len));

    assert_eq!(
        taken_in(base, window_end),
        vec![(taken_start, taken_start + taken_len)]
    );
    assert_eq!(
        clamp_outside_taken(base + 0x1_0000, base + 0x2_0000, base, window_end),
        Some((base, taken_start))
    );
    assert_eq!(
        clamp_outside_taken(taken_start + 0x100, taken_start + 0x200, base, window_end),
        None
    );

    assert!(untake(taken_start));
    assert_eq!(taken_in(base, window_end), Vec::<(usize, usize)>::new());
}

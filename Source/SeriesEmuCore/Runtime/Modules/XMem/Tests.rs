use super::*;

#[test]
fn first_fit_takes_first_aligned_room_in_window() {
    const M2: usize = 2 << 20;
    let sample = [
        (0x1_0000_0000, 0x1000_0000, false),
        (0x1_1000_0000, 0x10_0000, true),
        (0x1_1010_0000, 0x1000_0000, false),
        (0x1_2010_0000, 0x4000_0000, true),
    ];
    let fit = |from, highest, size, align| first_fit(sample, from, highest, size, align);
    assert_eq!(
        fit(0x1_0000_0000, usize::MAX, 0x2000_0000, PAGE),
        Some(0x1_2010_0000)
    );
    assert_eq!(
        fit(0x1_0000_0000, usize::MAX, 0x2000_0000, 0),
        Some(0x1_2010_0000)
    );
    assert_eq!(
        fit(0x1_0000_0000, usize::MAX, 0x2000_0000, M2),
        Some(0x1_2020_0000)
    );
    assert_eq!(
        fit(0x1_0000_0000, usize::MAX, 0x8_0000, PAGE),
        Some(0x1_1000_0000)
    );
    assert_eq!(fit(0x1_0000_0000, usize::MAX, 0x8000_0000, PAGE), None);
    assert_eq!(
        fit(
            0x1_0000_0000,
            0x1_2010_0000 + 0x2000_0000 - 1,
            0x2000_0000,
            PAGE
        ),
        Some(0x1_2010_0000)
    );
    assert_eq!(
        fit(
            0x1_0000_0000,
            0x1_2010_0000 + 0x1000_0000 - 1,
            0x2000_0000,
            PAGE
        ),
        None
    );
    assert_eq!(
        fit(0x1_2010_0000 + PAGE, usize::MAX, 0x2000_0000, PAGE),
        Some(0x1_2011_0000)
    );
}

#[test]
fn reserve_first_fit_places_aligned_reservations_in_window() {
    const M2: usize = 2 << 20;
    let (lowest, highest) = address_range(0);
    let release = |p: *mut c_void| {
        // SAFETY: reservation owned by this test.
        assert!(unsafe { VirtualFree(p, 0, MEM_RELEASE) } != 0);
    };
    let reserve =
        |size| reserve_first_fit(lowest, highest, size, M2, MEM_RESERVE, PAGE_NOACCESS);
    let a = reserve(8 * M2).expect("room in title window");
    let at = a as usize;
    assert!(
        at >= lowest && at + 8 * M2 - 1 <= highest && at.is_multiple_of(M2),
        "{at:#x}"
    );
    assert_eq!(regions(at, at).next(), Some((at, 8 * M2, false)));
    assert!(
        reserve_first_fit(at, at + 8 * M2 - 1, M2, M2, MEM_RESERVE, PAGE_NOACCESS).is_none()
    );
    let b = reserve(8 * M2).expect("more room in title window");
    assert!(
        b as usize >= at + 8 * M2 || (b as usize) + 8 * M2 <= at,
        "{b:p} overlaps {a:p}"
    );
    release(b);
    release(a);
}

#[test]
fn title_used_clamps_to_85_percent_unless_process_mode() {
    let limit = 13_824usize << 20;
    let cap = limit / 100 * 85;
    let under = 6_000usize << 20;
    let over = 32_000usize << 20;

    assert_eq!(
        clamped_title_used(over, limit, TitleMemoryMode::Capped),
        cap
    );
    assert_eq!(clamped_title_used(cap, limit, TitleMemoryMode::Capped), cap);
    assert_eq!(
        clamped_title_used(under, limit, TitleMemoryMode::Capped),
        under
    );

    assert_eq!(
        clamped_title_used(over, limit, TitleMemoryMode::Process),
        over
    );
    assert_eq!(
        clamped_title_used(under, limit, TitleMemoryMode::Process),
        under
    );

    assert_eq!(parse_title_memory_mode(None), TitleMemoryMode::Capped);
    assert_eq!(parse_title_memory_mode(Some("")), TitleMemoryMode::Capped);
    assert_eq!(
        parse_title_memory_mode(Some("capped")),
        TitleMemoryMode::Capped
    );
    assert_eq!(
        parse_title_memory_mode(Some("process")),
        TitleMemoryMode::Process
    );
    assert_eq!(
        parse_title_memory_mode(Some(" PROCESS ")),
        TitleMemoryMode::Process
    );

    assert!(parse_lazy_commit(None, 16 << 30));
    assert!(!parse_lazy_commit(None, 32 << 30));
    assert!(!parse_lazy_commit(Some("0"), 16 << 30));
    assert!(parse_lazy_commit(Some("1"), 32 << 30));
}

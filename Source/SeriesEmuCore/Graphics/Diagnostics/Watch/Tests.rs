use super::*;

fn empty_guards() -> Guards {
    Guards {
        protected: BTreeSet::new(),
        clean: BTreeSet::new(),
        absent: BTreeSet::new(),
        alias: BTreeMap::new(),
        alias_of: BTreeMap::new(),
        views: BTreeSet::new(),
        next_write: 1,
        writing: Vec::new(),
    }
}

#[test]
fn record_kernel_pages_deduplicates_4k_pages_into_64k_pages() {
    let mut written = BTreeMap::new();

    let mut found: Vec<usize> = (0..16).map(|i| 3 * PAGE + i * KERNEL_PAGE).collect();
    found.extend((0..4).map(|i| 7 * PAGE + i * KERNEL_PAGE));
    record_kernel_pages(&mut written, &found, 42);
    assert_eq!(written.len(), 2);
    assert_eq!(written.get(&3), Some(&42));
    assert_eq!(written.get(&7), Some(&42));
}

#[test]
fn guards_range_and_clean_helpers_are_exact() {
    let mut g = empty_guards();
    g.views.insert(12);
    g.protected.extend(20..25);
    g.clean.extend(20..25);
    g.absent.insert(30);

    assert!(!known_view_in_range(&g, 10, 10));
    assert!(!known_view_in_range(&g, 10, 12));
    assert!(known_view_in_range(&g, 10, 13));
    assert!(known_view_in_range(&g, 15, 21));
    assert!(known_view_in_range(&g, 29, 35));
    assert!(!known_view_in_range(&g, 31, 40));

    assert!(!is_all_clean(&g, 20, 20));
    assert!(is_all_clean(&g, 20, 25));
    assert!(is_all_clean(&g, 21, 24));
    assert!(!is_all_clean(&g, 19, 25));
    assert!(!is_all_clean(&g, 20, 26));

    assert!(guard_view_locked(&mut g, 20, 25).is_empty());

    g.clean.remove(&22);
    assert!(!is_all_clean(&g, 20, 25));
    assert!(is_all_clean(&g, 20, 22));
    assert!(is_all_clean(&g, 23, 25));
}

#[test]
fn journal_has_ahead_matches_enclosing_ranges() {
    let j = Journal {
        asked: 1,
        written: BTreeMap::new(),
        found: Vec::new(),
        ahead: vec![(10, 20), (30, 40)],
        ahead_asked: 1,
        kept: true,
    };
    assert!(j.has_ahead(10, 20));
    assert!(j.has_ahead(12, 18));
    assert!(!j.has_ahead(9, 20));
    assert!(!j.has_ahead(10, 21));
    assert!(j.has_ahead(35, 40));
}

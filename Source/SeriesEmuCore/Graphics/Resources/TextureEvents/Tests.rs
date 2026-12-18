use super::*;
use crate::Graphics::Mips::{HANDLE, MipIdentity};

fn shown(address: u64, mip_id: Option<MipIdentity>) -> Shown {
    Shown {
        address,
        key: [0; 14],
        view: [0; 10],
        mip_id,
    }
}

#[test]
fn same_mip_texture_matches_exact_identity_only() {
    let h1 = HANDLE | (1 << 24) | 10;
    let h2 = HANDLE | (2 << 24) | 11;
    let id_a = Some(MipIdentity::Content(0x1111, 5));
    let id_b = Some(MipIdentity::Content(0x1111, 6));
    let tex_a = Some(MipIdentity::Texinfo(0x5000));

    assert!(is_same_mip_texture(h2, id_a, &shown(h1, id_a)));

    assert!(is_same_mip_texture(h2, tex_a, &shown(h1, tex_a)));

    assert!(!is_same_mip_texture(h2, id_b, &shown(h1, id_a)));
    assert!(!is_same_mip_texture(h2, tex_a, &shown(h1, id_a)));

    assert!(!is_same_mip_texture(h2, None, &shown(h1, None)));
    assert!(is_same_mip_texture(h1, None, &shown(h1, None)));

    assert!(!is_same_mip_texture(
        0x1000_0000,
        id_a,
        &shown(0x1000_0000, id_a)
    ));
}

#[test]
fn upload_bound_scales_on_16gb_ram() {
    const GIB: u64 = 1 << 30;
    assert_eq!(upload_bound_for(16 * GIB), 128 << 20);
    assert_eq!(upload_bound_for(19 * GIB), 128 << 20);
    assert_eq!(upload_bound_for(20 * GIB), 256 << 20);
    assert_eq!(upload_bound_for(32 * GIB), 256 << 20);
    assert_eq!(upload_bound_for(0), 256 << 20);
}

#[test]
fn views_start_at_the_first_level_with_bytes() {
    assert_eq!(shown_from_levels(0, 0, 12), 0);
    assert_eq!(shown_from_levels(2, NEVER_READ, 12), 2);

    assert_eq!(shown_from_levels(0, NONE_THERE, 12), 0);
    assert_eq!(shown_from_levels(2, NONE_THERE, 12), 2);
    assert_eq!(shown_from_levels(3, NONE_THERE, 10), 3);
    assert_eq!(shown_from_levels(0, NONE_THERE, 1), 0);
    assert_eq!(shown_from_levels(4, NONE_THERE, 4), 4);
    assert_eq!(shown_from_levels(0, NONE_THERE, 0), 0);

    assert_eq!(shown_from_levels(0, 3, 12), 3);
    assert_eq!(shown_from_levels(2, 11, 12), 11);

    assert_eq!(shown_from_levels(2, 12, 12), 2);
}

#[test]
fn ours_spans_computes_subpage_aliases_and_deduplicates_window_b() {
    assert!(ours_spans(0x10_1000, 0, None, |_| vec![0x20_0000]).is_empty());

    let spans = ours_spans(0x10_1000, 0x2000, Some(0x20_1000), |page| {
        assert_eq!(page, 0x10_0000);
        vec![0x10_0000, 0x20_0000, 0x30_0000]
    });
    assert_eq!(
        spans,
        vec![
            (0x10_1000, 0x2000),
            (0x20_1000, 0x2000),
            (0x30_1000, 0x2000)
        ]
    );

    let multi = ours_spans(0x10_F000, 0x1_2000, Some(0x20_F000), |page| match page {
        0x10_0000 => vec![0x20_0000, 0x40_0000],
        0x11_0000 => vec![0x21_0000, 0x41_0000],
        0x12_0000 => vec![0x22_0000, 0x90_0000],
        _ => Vec::new(),
    });
    assert_eq!(
        multi,
        vec![
            (0x10_F000, 0x1_2000),
            (0x20_F000, 0x1_2000),
            (0x40_F000, 0x1_1000),
            (0x90_0000, 0x1000),
        ]
    );
}

#[test]
fn select_lacking_batch_rotates_without_starving_high_addresses() {
    use std::collections::BTreeSet;
    use std::sync::atomic::AtomicU64;

    let set: BTreeSet<u64> = (1..=7).map(|i| i * 0x1000).collect();
    let cursor = AtomicU64::new(0);

    assert_eq!(select_lacking_batch(&set, &cursor, 3), vec![0x1000, 0x2000, 0x3000]);
    assert_eq!(select_lacking_batch(&set, &cursor, 3), vec![0x4000, 0x5000, 0x6000]);
    assert_eq!(select_lacking_batch(&set, &cursor, 3), vec![0x7000, 0x1000, 0x2000]);
    assert_eq!(select_lacking_batch(&set, &cursor, 3), vec![0x3000, 0x4000, 0x5000]);

    // When the entire set fits inside one batch, no address is duplicated and cursor resets.
    assert_eq!(
        select_lacking_batch(&set, &cursor, 16),
        vec![0x6000, 0x7000, 0x1000, 0x2000, 0x3000, 0x4000, 0x5000]
    );
    assert_eq!(select_lacking_batch(&set, &cursor, 3), vec![0x1000, 0x2000, 0x3000]);

    let empty = BTreeSet::new();
    assert!(select_lacking_batch(&empty, &cursor, 3).is_empty());
}

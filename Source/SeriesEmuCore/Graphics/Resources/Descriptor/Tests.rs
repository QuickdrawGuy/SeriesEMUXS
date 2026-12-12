use super::*;

#[test]
fn shape_of_normalizes_srv_padding_union_tails_and_console_trailer() {
    let mut resource = [0u32; 14];
    for (i, w) in resource.iter_mut().enumerate() {
        *w = 0x200 + i as u32;
    }
    let mut resource_dirty = resource;
    resource_dirty[1] = 0xAAAA_BBBB;
    resource_dirty[13] = 0xCCCC_DDDD;

    let srv_cases: &[(u32, usize)] = &[
        (1, 9),
        (2, 7),
        (3, 9),
        (4, 8),
        (5, 10),
        (6, 4),
        (7, 6),
        (8, 7),
        (9, 7),
        (10, 9),
        (11, 6),
    ];
    for &(dim, live_end) in srv_cases {
        let mut d1 = [0u32; 16];
        for (i, w) in d1.iter_mut().enumerate() {
            *w = 0x300 + i as u32;
        }
        d1[1] = dim;
        d1[10] = 0x1234_5678;
        d1[11] = 0x0000_0001;

        let mut d2 = d1;
        d2[3] = 0xDEAD_BEEF;
        for w in &mut d2[live_end..10] {
            *w = 0xBAAD_F00D;
        }
        d2[12..16].fill(0xFEFE_FEFE);

        let (s1, a1) = shape_of(false, &resource, &d1);
        let (s2, a2) = shape_of(false, &resource_dirty, &d2);
        assert_eq!(
            s1, s2,
            "SRV dim {dim} shapes must match across garbage padding"
        );
        assert_eq!(a1, 0x0000_0001_1234_5678);
        assert_eq!(a1, a2);
        assert_eq!(s1.1[1], 0);
        assert_eq!(s1.1[13], 0);
        assert_eq!(s1.2[0], d1[0]);
        assert_eq!(s1.2[1], dim);
        assert_eq!(s1.2[2], d1[2]);
        assert_eq!(s1.2[3], 0, "SRV dim {dim} word 3 padding must be 0");
        for i in 4..live_end {
            assert_eq!(
                s1.2[i], d1[i],
                "SRV dim {dim} live word {i} must be preserved"
            );
        }
        for i in live_end..10 {
            assert_eq!(s1.2[i], 0, "SRV dim {dim} tail word {i} must be 0");
        }
    }
}

#[test]
fn shape_of_normalizes_uav_union_tails_without_touching_word3() {
    let resource = [1u32; 14];
    let uav_cases: &[(u32, usize)] = &[
        (1, 9),
        (2, 3),
        (3, 5),
        (4, 4),
        (5, 6),
        (6, 2),
        (7, 4),
        (8, 5),
    ];
    for &(dim, live_end) in uav_cases {
        let mut d1 = [0u32; 16];
        for (i, w) in d1.iter_mut().enumerate() {
            *w = 0x400 + i as u32;
        }
        d1[1] = dim;
        d1[10] = 0x8000_0000;
        d1[11] = 0;

        let mut d2 = d1;
        for w in &mut d2[live_end..10] {
            *w = 0xCAFE_1234;
        }
        d2[12..16].fill(0x7777_7777);

        let (s1, a1) = shape_of(true, &resource, &d1);
        let (s2, a2) = shape_of(true, &resource, &d2);
        assert_eq!(
            s1, s2,
            "UAV dim {dim} shapes must match across garbage tails"
        );
        assert_eq!(a1, 0x8000_0000);
        assert_eq!(a1, a2);
        assert_eq!(s1.2[0], d1[0]);
        assert_eq!(s1.2[1], dim);
        for i in 2..live_end {
            assert_eq!(
                s1.2[i], d1[i],
                "UAV dim {dim} live word {i} must be preserved"
            );
        }
        for i in live_end..10 {
            assert_eq!(s1.2[i], 0, "UAV dim {dim} tail word {i} must be 0");
        }
    }
}

#[test]
fn normalized_placed_srvs_share_record_key_requiring_remake() {
    let mut resource = [0u32; 14];
    resource[0] = 3;
    resource[4] = 512;
    resource[6] = 512;
    resource[8] = 71;
    let mut d1 = [0u32; 16];
    d1[0] = 71;
    d1[1] = 4;
    d1[2] = 0x1688;
    d1[4] = 0;
    d1[5] = 10;
    d1[10] = 0x2000_0000;
    d1[11] = 0x0000_0001;

    let mut d2 = d1;
    d2[3] = 0xDEAD_BEEF;
    d2[8] = 0x1234_5678;
    d2[12..16].fill(0xCAFE_BABE);

    let w1 = words_for(View::Placed(false, resource, d1));
    let w2 = words_for(View::Placed(false, resource, d2));
    assert_eq!(
        w1, w2,
        "normalized placed SRVs at the same address produce identical record keys"
    );
}

#[test]
fn increment_shift_matches_increment_sizes() {
    for kind in 0..8 {
        let inc = increment(kind);
        let shift = increment_shift(kind);
        assert_eq!(inc, shift.map(|s| 1u32 << s));
    }
}

#[test]
fn constant_words_round_trip() {
    for &(addr, size) in &[
        (0x1000_0000u64, 256u32),
        (0x0000_7fff_ffff_ff00u64, 16_383u32),
        (0x1234_5600u64, 65_536u32),
    ] {
        let [i, generation] = constant_words(addr, size).expect("encodable constant view");
        assert_eq!(constant_of(i, generation), View::Constant(addr, size));
    }
}

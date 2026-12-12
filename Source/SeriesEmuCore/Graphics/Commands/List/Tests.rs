use super::*;

#[test]
fn value_wait_applies_32bit_mask_and_64bit_full_width() {
    let flag_wait = ValueWait {
        address: 0x1000,
        comparison: 6,
        reference: 0,
        mask: 0x8000_0000,
        wide: false,
    };
    assert!(!flag_wait.holds_for(0x7FFF_FFFF));
    assert!(!flag_wait.holds_for(0xFFFF_FFFF_0000_1234));
    assert!(flag_wait.holds_for(0x8000_0000));
    assert!(flag_wait.holds_for(0x8000_1234));

    let counter_wait = ValueWait {
        address: 0x1000,
        comparison: 7,
        reference: 42,
        mask: 0x0000_FFFF,
        wide: false,
    };
    assert!(!counter_wait.holds_for(0x0001_0000));
    assert!(!counter_wait.holds_for(0xABCD_0029));
    assert!(counter_wait.holds_for(0x0001_002A));
    assert!(counter_wait.holds_for(0xFFFF_002A));

    let full32 = ValueWait {
        address: 0x1000,
        comparison: 3,
        reference: 0xDEAD_BEEF,
        mask: u64::from(u32::MAX),
        wide: false,
    };
    assert!(full32.holds_for(0x1234_5678_DEAD_BEEF));
    assert!(!full32.holds_for(0xDEAD_BEEF_0000_0000));

    let zero_mask = ValueWait {
        address: 0x1000,
        comparison: 3,
        reference: 0,
        mask: 0,
        wide: false,
    };
    assert!(zero_mask.holds_for(0xFFFF_FFFF));

    let wide_wait = ValueWait {
        address: 0x1000,
        comparison: 7,
        reference: 0x0000_0002_0000_0000,
        mask: u64::MAX,
        wide: true,
    };
    assert!(!wide_wait.holds_for(0x0000_0001_FFFF_FFFF));
    assert!(wide_wait.holds_for(0x0000_0002_0000_0000));

    let never = ValueWait {
        address: 0x1000,
        comparison: 1,
        reference: 0,
        mask: u64::MAX,
        wide: true,
    };
    let always = ValueWait {
        address: 0x1000,
        comparison: 8,
        reference: 0,
        mask: u64::MAX,
        wide: true,
    };
    assert!(!never.holds_for(0));
    assert!(always.holds_for(0));
}

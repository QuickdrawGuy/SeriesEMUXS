use super::*;

#[test]
fn compute_layouts_match_direct_counterparts() {
    assert!(written_layout(LAYOUT_COMPUTE_UNORDERED_ACCESS));
    assert!(written_layout(LAYOUT_COMPUTE_COPY_DEST));
    assert!(!written_layout(LAYOUT_COMPUTE_COMMON));
    assert!(!written_layout(LAYOUT_COMPUTE_SHADER_RESOURCE));

    assert!(holds(LAYOUT_COMPUTE_COMMON, ACCESS_COPY_SOURCE));
    assert!(holds(LAYOUT_COMPUTE_COMMON, ACCESS_COPY_DEST));
    assert!(holds(LAYOUT_COMPUTE_COMMON, ACCESS_SHADER_RESOURCE));
    assert!(holds(LAYOUT_COMPUTE_GENERIC_READ, ACCESS_COPY_SOURCE));
    assert!(holds(LAYOUT_COMPUTE_COPY_SOURCE, ACCESS_COPY_SOURCE));
    assert!(holds(LAYOUT_COMPUTE_COPY_DEST, ACCESS_COPY_DEST));
    assert!(!holds(LAYOUT_COMPUTE_UNORDERED_ACCESS, ACCESS_COPY_SOURCE));

    assert_eq!(
        side(
            LAYOUT_COMPUTE_COMMON,
            ACCESS_UNORDERED_ACCESS,
            SYNC_COMPUTE_SHADING,
            false
        ),
        (
            LAYOUT_DIRECT_COMMON,
            ACCESS_UNORDERED_ACCESS,
            SYNC_COMPUTE_SHADING
        )
    );
    assert_eq!(
        side(LAYOUT_COMPUTE_COMMON, ACCESS_COMMON, SYNC_ALL, false),
        (LAYOUT_DIRECT_COMMON, ACCESS_COMMON, SYNC_ALL)
    );
    assert_eq!(
        side(
            LAYOUT_COMPUTE_UNORDERED_ACCESS,
            ACCESS_UNORDERED_ACCESS,
            SYNC_COMPUTE_SHADING,
            false
        ),
        (
            LAYOUT_UNORDERED_ACCESS,
            ACCESS_UNORDERED_ACCESS,
            SYNC_COMPUTE_SHADING
        )
    );
    assert_eq!(
        side(
            LAYOUT_COMPUTE_SHADER_RESOURCE,
            ACCESS_SHADER_RESOURCE,
            SYNC_COMPUTE_SHADING,
            false
        ),
        (
            LAYOUT_GENERIC_READ,
            ACCESS_SHADER_RESOURCE | ACCESS_COPY_SOURCE,
            SYNC_COMPUTE_SHADING | SYNC_COPY
        )
    );
}

#[test]
fn read_take_keeps_single_sided_sync_none_barriers() {
    let mut r = Read::default();
    r.take(Global {
        sync: [SYNC_NONE, SYNC_NONE],
        access: [ACCESS_NO_ACCESS, ACCESS_NO_ACCESS],
    });
    assert!(r.kept.is_empty());
    assert_eq!(r.dropped, [1, 0]);

    r.take(Global {
        sync: [SYNC_NONE, SYNC_COMPUTE_SHADING],
        access: [ACCESS_NO_ACCESS, ACCESS_UNORDERED_ACCESS],
    });
    assert_eq!(r.kept.len(), 1);
    assert_eq!(r.kept[0].sync, [SYNC_ALL, SYNC_COMPUTE_SHADING]);
    assert_eq!(r.kept[0].access, [ACCESS_COMMON, ACCESS_COMMON]);
    assert_eq!(r.dropped, [1, 0]);

    r.take(Global {
        sync: [SYNC_COMPUTE_SHADING, SYNC_NONE],
        access: [ACCESS_UNORDERED_ACCESS, ACCESS_NO_ACCESS],
    });
    assert_eq!(r.kept.len(), 2);
    assert_eq!(r.kept[1].sync, [SYNC_COMPUTE_SHADING, SYNC_ALL]);
    assert_eq!(r.kept[1].access, [ACCESS_COMMON, ACCESS_COMMON]);
    assert_eq!(r.dropped, [1, 0]);
}

#[test]
fn global_takes_rejects_non_common_texture_access_to_common_and_sanitizes_in_host_access() {
    const ACCESS_RENDER_TARGET: u32 = 0x8;
    const ACCESS_DEPTH_STENCIL_READ: u32 = 0x40;
    const ACCESS_RESOLVE_DEST: u32 = 0x1000;
    const ACCESS_RESOLVE_SOURCE: u32 = 0x2000;
    const ACCESS_SHADING_RATE_SOURCE: u32 = 0x1_0000;

    for bad_before in [
        ACCESS_DEPTH_STENCIL_WRITE,
        ACCESS_DEPTH_STENCIL_READ,
        ACCESS_RENDER_TARGET,
        ACCESS_RESOLVE_DEST,
        ACCESS_RESOLVE_SOURCE,
        ACCESS_SHADING_RATE_SOURCE,
    ] {
        let g = Global {
            sync: [SYNC_ALL, SYNC_ALL],
            access: [bad_before, ACCESS_COMMON],
        };
        assert!(
            !g.global_takes(),
            "expected global_takes() == false for {bad_before:#x} -> COMMON"
        );

        let mut r = Read::default();
        r.take(g);
        r.host_access();
        assert_eq!(r.kept.len(), 1);
        assert_eq!(r.kept[0].access, [ACCESS_COMMON, ACCESS_COMMON]);
    }

    for w in [
        Wait::CopyBefore,
        Wait::CopyBetween,
        Wait::CopyAfter,
        Wait::ClampAfter,
    ] {
        assert!(w.global().global_takes());
    }
    assert!(FULL.global_takes());
    assert!(UAV_WAIT.global_takes());

    let mut r = Read::default();
    r.take(Global {
        sync: [SYNC_DEPTH_STENCIL | SYNC_ALL, SYNC_NONE],
        access: [ACCESS_DEPTH_STENCIL_WRITE, ACCESS_NO_ACCESS],
    });
    r.host_access();
    assert_eq!(r.kept.len(), 1);
    assert_eq!(r.kept[0].sync, [SYNC_ALL, SYNC_ALL]);
    assert_eq!(r.kept[0].access, [ACCESS_COMMON, ACCESS_COMMON]);
    assert!(r.kept[0].global_takes());
}

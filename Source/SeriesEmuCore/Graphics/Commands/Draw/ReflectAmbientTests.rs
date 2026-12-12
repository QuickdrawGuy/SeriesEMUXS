use super::*;
use crate::Graphics::ReflectFast::ClearEffect;

#[test]
fn sky_miss_only_skips_opaque_layer() {
    assert!(sky_miss_layer_left_out(crate::Graphics::Ambient::MISS_OPAQUE));
    assert!(!sky_miss_layer_left_out(crate::Graphics::Ambient::MISS_ALPHA));
    assert!(!sky_miss_layer_left_out(2));
    assert!(!sky_miss_layer_left_out(u32::MAX));
}

#[test]
fn ambient_depth_global_barriers_are_valid_enhanced_barriers() {
    let before = ambient_depth_barrier_before();
    assert!(before.SyncBefore.contains(D3D12_BARRIER_SYNC_DEPTH_STENCIL));
    assert!(
        before
            .SyncBefore
            .contains(D3D12_BARRIER_SYNC_COMPUTE_SHADING)
    );
    assert!(before.SyncBefore.contains(D3D12_BARRIER_SYNC_COPY));
    assert_eq!(before.SyncAfter, D3D12_BARRIER_SYNC_COMPUTE_SHADING);
    assert_eq!(before.AccessBefore, D3D12_BARRIER_ACCESS_COMMON);
    assert_eq!(before.AccessAfter, D3D12_BARRIER_ACCESS_COMMON);

    let after = ambient_depth_barrier_after();
    assert_eq!(after.SyncBefore, D3D12_BARRIER_SYNC_COMPUTE_SHADING);
    assert_eq!(after.SyncAfter, D3D12_BARRIER_SYNC_ALL);
    assert_eq!(after.AccessBefore, D3D12_BARRIER_ACCESS_COMMON);
    assert_eq!(after.AccessAfter, D3D12_BARRIER_ACCESS_COMMON);
}

#[test]
fn apply_reflect_effect_invalidation() {
    let mut s = State::default();
    s.host_heaps = [0x11, 0x22];
    s.host_roots = [0x33, 0x44];
    s.host_pipeline = 0x55;

    s.apply_reflect_effect(ClearEffect::Preserved);
    assert_eq!(s.host_heaps, [0x11, 0x22]);
    assert_eq!(s.host_roots, [0x33, 0x44]);
    assert_eq!(s.host_pipeline, 0x55);

    s.apply_reflect_effect(ClearEffect::ComputeState);
    assert_eq!(s.host_heaps, [0x11, 0x22]);
    assert_eq!(s.host_roots, [0x33, 0]);
    assert_eq!(s.host_pipeline, 0);

    s.host_roots = [0x33, 0x44];
    s.host_pipeline = 0x55;
    s.apply_reflect_effect(ClearEffect::HeapChanged);
    assert_eq!(s.host_heaps, [0, 0]);
    assert_eq!(s.host_roots, [0, 0]);
    assert_eq!(s.host_pipeline, 0);
}

#[test]
fn clear_uav_slots_reset_on_tables_done_and_clear() {
    let mut s = State::default();
    s.clear_uav_slots.push((0x100, 0x200, 26, 0, 7));
    s.tables_done();
    assert!(s.clear_uav_slots.is_empty());

    s.clear_uav_slots.push((0x100, 0x200, 26, 0, 9));
    s.clear();
    assert!(s.clear_uav_slots.is_empty());
}

#[test]
fn built_slot_word_filters_special_and_null_words() {
    let mut s = State::default();
    let mut built = Box::<Built>::default();
    built.made = true;
    built.words = vec![
        42,
        crate::ShaderIr::Emit::CONSTANTS_IN_HEAP | 1,
        crate::ShaderIr::Emit::BYTES_IN_HEAP | 2,
        99,
    ];
    s.table_slots[1].push(SlotTable {
        table: 0x1000,
        described: Described::Transient(1),
        built,
    });
    assert_eq!(s.built_slot_word(0, 0x1000, 0, 99), Some(42));
    assert_eq!(s.built_slot_word(0, 0x1000, 8, 99), None);
    assert_eq!(s.built_slot_word(0, 0x1000, 16, 99), None);
    assert_eq!(s.built_slot_word(0, 0x1000, 24, 99), None);
    assert_eq!(s.built_slot_word(0, 0x2000, 0, 99), None);
}

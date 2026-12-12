use super::*;

#[test]
fn zero_size_or_zero_address_cbv_is_null() {
    let zero_size = constant_view_desc(0x1000_0000, 0, 0x2000_0000);
    assert_eq!(zero_size.BufferLocation, 0);
    assert_eq!(zero_size.SizeInBytes, 0);

    let zero_addr = constant_view_desc(0, 512, 0x2000_0000);
    assert_eq!(zero_addr.BufferLocation, 0);
    assert_eq!(zero_addr.SizeInBytes, 0);

    let both_zero = constant_view_desc(0, 0, 0);
    assert_eq!(both_zero.BufferLocation, 0);
    assert_eq!(both_zero.SizeInBytes, 0);
}

#[test]
fn valid_cbv_rounds_to_256_and_caps_at_64k() {
    let small = constant_view_desc(0x1000_0000, 1, 0x2000_0100);
    assert_eq!(small.BufferLocation, 0x2000_0100);
    assert_eq!(small.SizeInBytes, 256);

    let exact = constant_view_desc(0x1000_0000, 512, 0x2000_0200);
    assert_eq!(exact.BufferLocation, 0x2000_0200);
    assert_eq!(exact.SizeInBytes, 512);

    let oversized = constant_view_desc(0x1000_0000, 128 << 10, 0x2000_0400);
    assert_eq!(oversized.BufferLocation, 0x2000_0400);
    assert_eq!(oversized.SizeInBytes, 64 << 10);
}

#[test]
fn null_buffer_uav_uses_raw_for_raw_and_structured_and_typed_for_typed() {
    let mut raw_words = [0u32; 10];
    raw_words[0] = DXGI_FORMAT_R32_TYPELESS.0 as u32;
    raw_words[1] = D3D12_UAV_DIMENSION_BUFFER.0 as u32;
    raw_words[8] = D3D12_BUFFER_UAV_FLAG_RAW.0 as u32;
    let d_raw = null_buffer_uav_desc(Some(&raw_words));
    assert_eq!(d_raw.Format, DXGI_FORMAT_R32_TYPELESS);
    assert_eq!(d_raw.ViewDimension, D3D12_UAV_DIMENSION_BUFFER);
    // SAFETY: buffer UAV union member.
    let b_raw = unsafe { d_raw.Anonymous.Buffer };
    assert_eq!(b_raw.Flags, D3D12_BUFFER_UAV_FLAG_RAW);
    assert_eq!(b_raw.NumElements, 1);

    let mut struct_words = [0u32; 10];
    struct_words[0] = DXGI_FORMAT_UNKNOWN.0 as u32;
    struct_words[1] = D3D12_UAV_DIMENSION_BUFFER.0 as u32;
    struct_words[5] = 16;
    let d_struct = null_buffer_uav_desc(Some(&struct_words));
    assert_eq!(d_struct.Format, DXGI_FORMAT_R32_TYPELESS);
    // SAFETY: buffer UAV union member.
    let b_struct = unsafe { d_struct.Anonymous.Buffer };
    assert_eq!(b_struct.Flags, D3D12_BUFFER_UAV_FLAG_RAW);
    assert_eq!(b_struct.NumElements, 1);

    let d_none = null_buffer_uav_desc(None);
    assert_eq!(d_none.Format, DXGI_FORMAT_R32_TYPELESS);
    // SAFETY: buffer UAV union member.
    assert_eq!(
        unsafe { d_none.Anonymous.Buffer }.Flags,
        D3D12_BUFFER_UAV_FLAG_RAW
    );

    let mut typed_words = [0u32; 10];
    typed_words[0] = DXGI_FORMAT_R32_FLOAT.0 as u32;
    typed_words[1] = D3D12_UAV_DIMENSION_BUFFER.0 as u32;
    let d_typed = null_buffer_uav_desc(Some(&typed_words));
    assert_eq!(d_typed.Format, DXGI_FORMAT_R32_UINT);
    assert_eq!(d_typed.ViewDimension, D3D12_UAV_DIMENSION_BUFFER);
    // SAFETY: buffer UAV union member.
    assert_eq!(
        unsafe { d_typed.Anonymous.Buffer }.Flags,
        D3D12_BUFFER_UAV_FLAG_NONE
    );
}

#[test]
fn srv_desc_promotes_texturecube_to_single_cube_array() {
    let min_lod_bits = 1.5_f32.to_bits();
    let mut words = [0u32; 10];
    words[0] = DXGI_FORMAT_R8G8B8A8_UNORM.0 as u32;
    words[1] = D3D12_SRV_DIMENSION_TEXTURECUBE.0 as u32;
    words[2] = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
    words[4] = 2;
    words[5] = 6;
    words[6] = min_lod_bits;

    let desc = srv_desc(&words);
    assert_eq!(desc.ViewDimension, D3D12_SRV_DIMENSION_TEXTURECUBEARRAY);
    // SAFETY: checked ViewDimension is TEXTURECUBEARRAY.
    let arr = unsafe { desc.Anonymous.TextureCubeArray };
    assert_eq!(arr.MostDetailedMip, 2);
    assert_eq!(arr.MipLevels, 6);
    assert_eq!(arr.First2DArrayFace, 0);
    assert_eq!(arr.NumCubes, 1);
    assert_eq!(arr.ResourceMinLODClamp.to_bits(), min_lod_bits);
}

#[test]
fn element_srv_4gib_guard_triggers_only_on_windows_without_options22() {
    assert!(!exceeds_element_srv_limit(0, 0x3FFF_FFF0, 4, false, false));
    assert!(exceeds_element_srv_limit(0, 0x3FFF_FFFC, 4, false, false));
    assert!(exceeds_element_srv_limit(1 << 30, 16, 4, false, false));

    assert!(!exceeds_element_srv_limit(1 << 30, 16, 4, true, false));
    assert!(!exceeds_element_srv_limit(1 << 30, 16, 4, false, true));
}

#[test]
fn release_drains_kept_before_freeing_slots_and_batch_deduplicates() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    let dynamic_base = 10u32;
    let dynamic = 8u32;
    let next = Mutex::new((0u32, Slots::new(dynamic as usize, dynamic as usize)));
    let free = AtomicU32::new(0);
    let too_long = AtomicU32::new(3);
    let kept: Vec<Mutex<Option<u32>>> = (0..(dynamic_base + dynamic) as usize)
        .map(|i| Mutex::new(Some(i as u32)))
        .collect();

    next.lock().unwrap().1.set(5, false);
    free.store(1, Relaxed);

    let retired = release_dynamic_range(
        &next,
        &free,
        &too_long,
        dynamic_base,
        dynamic,
        &kept,
        dynamic_base + 1,
        2,
    );
    assert_eq!(retired, vec![11, 12]);
    assert_eq!(free.load(Relaxed), 3);
    assert_eq!(too_long.load(Relaxed), u32::MAX);
    assert!(kept[11].lock().unwrap().is_none());
    assert!(kept[12].lock().unwrap().is_none());
    assert_eq!(*kept[10].lock().unwrap(), Some(10));
    assert_eq!(*kept[13].lock().unwrap(), Some(13));
    assert!(!next.lock().unwrap().1.get(1) && !next.lock().unwrap().1.get(2));

    let none =
        release_dynamic_range(&next, &free, &too_long, dynamic_base, dynamic, &kept, 4, 2);
    assert!(none.is_empty());
    assert_eq!(*kept[4].lock().unwrap(), Some(4));

    too_long.store(2, Relaxed);
    let batch = release_dynamic_batch(
        &next,
        &free,
        &too_long,
        dynamic_base,
        dynamic,
        &kept,
        [
            (dynamic_base + 3, 2),
            (dynamic_base + 4, 3),
            (dynamic_base + 3, 2),
        ],
    );
    assert_eq!(batch, vec![13, 14, 16]);
    assert_eq!(free.load(Relaxed), 6);
    assert_eq!(too_long.load(Relaxed), u32::MAX);
    assert!(kept[13].lock().unwrap().is_none());
    assert!(kept[14].lock().unwrap().is_none());
    assert_eq!(
        *kept[15].lock().unwrap(),
        Some(15),
        "already-free slot must not be wiped"
    );
    assert!(kept[16].lock().unwrap().is_none());
    assert_eq!(*kept[17].lock().unwrap(), Some(17));
    assert!(next.lock().unwrap().1.get(7));
}

#[test]
fn slot_bitmap_scans_runs_across_words_and_the_ring() {
    let mut slots = Slots::new(130, 0);
    for at in 0..65 {
        slots.take(at, 1);
    }
    assert!(slots.get(64) && !slots.get(65));
    assert_eq!(slots.find_run(0, 65), Some(65));
    assert_eq!(slots.find_run(120, 10), Some(120));
    assert_eq!(slots.find_run(125, 10), Some(65));
    assert_eq!(slots.find_run(0, 66), None);
    assert_eq!(slots.clear(60, 70), 5);
    assert_eq!(slots.find_run(0, 70), Some(60));
    assert_eq!(slots.clear(0, usize::MAX), 60);
    assert_eq!(slots.find_run(0, 130), Some(0));
}

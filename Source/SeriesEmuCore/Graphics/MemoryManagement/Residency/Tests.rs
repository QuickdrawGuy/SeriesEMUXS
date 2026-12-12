
use std::ffi::OsStr;

use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESIDENCY_PRIORITY_HIGH,
    D3D12_RESIDENCY_PRIORITY_LOW, D3D12_RESIDENCY_PRIORITY_MAXIMUM, D3D12_RESIDENCY_PRIORITY_MINIMUM,
    D3D12_RESIDENCY_PRIORITY_NORMAL, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON,
    D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, D3D12CreateDevice, ID3D12Device,
    ID3D12Heap, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

use super::{Priority, counts, flag_on, for_texture_flags, set_heap, set_resource};

#[test]
fn env_flag_defaults_on_and_respects_disable_values() {
    assert!(flag_on(None));
    assert!(flag_on(Some(OsStr::new(""))));
    assert!(flag_on(Some(OsStr::new("1"))));
    assert!(flag_on(Some(OsStr::new("on"))));
    assert!(flag_on(Some(OsStr::new("true"))));
    for off in ["0", "off", "OFF", "false", "FALSE", "no", "NO", " 0 ", "off\r\n", "\tfalse "] {
        assert!(!flag_on(Some(OsStr::new(off))), "{off:?} should disable residency priorities");
    }
}

#[test]
fn priority_ordering_stays_within_d3d12_guaranteed_range() {
    let min = D3D12_RESIDENCY_PRIORITY_MINIMUM.0 as u32;
    let low = Priority::Low.raw().0 as u32;
    let normal = D3D12_RESIDENCY_PRIORITY_NORMAL.0 as u32;
    let elevated = Priority::Elevated.raw().0 as u32;
    let critical = Priority::Critical.raw().0 as u32;
    let max = D3D12_RESIDENCY_PRIORITY_MAXIMUM.0 as u32;

    assert_eq!(low, D3D12_RESIDENCY_PRIORITY_LOW.0 as u32);
    assert_eq!(critical, D3D12_RESIDENCY_PRIORITY_HIGH.0 as u32);
    assert!(min < low);
    assert!(low < normal);
    assert!(normal < elevated);
    assert!(elevated < critical);
    assert!(critical < max);
}

#[test]
fn texture_flags_classify_targets_uavs_and_read_only_textures() {
    // Plain read-only / streamed texture -> untouched WDDM NORMAL.
    assert_eq!(for_texture_flags(0), None);
    // Deny-shader-resource (0x8) without RT/DS/UAV -> untouched NORMAL.
    assert_eq!(for_texture_flags(0x8), None);
    // Render target, depth-stencil, or combined with UAV -> Critical.
    assert_eq!(for_texture_flags(0x1), Some(Priority::Critical));
    assert_eq!(for_texture_flags(0x2), Some(Priority::Critical));
    assert_eq!(for_texture_flags(0x1 | 0x4), Some(Priority::Critical));
    assert_eq!(for_texture_flags(0x2 | 0x4), Some(Priority::Critical));
    // Compute UAV-only texture -> Elevated.
    assert_eq!(for_texture_flags(0x4), Some(Priority::Elevated));
}

#[test]
#[ignore = "requires a D3D12 device"]
fn set_residency_priority_succeeds_for_all_tiers_on_hardware() {
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: plain device creation on the default adapter.
    unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }
        .expect("D3D12CreateDevice failed");
    let device = device.expect("D3D12 device missing");

    let before = counts();

    // 1. Committed DEFAULT UAV buffer -> Elevated.
    let default_heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let uav_desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: 65536,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut uav_buf: Option<ID3D12Resource> = None;
    // SAFETY: plain committed buffer creation.
    unsafe {
        device.CreateCommittedResource(
            &default_heap,
            D3D12_HEAP_FLAG_NONE,
            &uav_desc,
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut uav_buf,
        )
    }
    .expect("CreateCommittedResource (default) failed");
    set_resource(&device, uav_buf.as_ref().unwrap(), Priority::Elevated);

    // 2. Committed UPLOAD buffer -> Low.
    let upload_heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
    let upload_desc = D3D12_RESOURCE_DESC { Flags: Default::default(), ..uav_desc };
    let mut upload_buf: Option<ID3D12Resource> = None;
    // SAFETY: plain committed upload buffer creation.
    unsafe {
        device.CreateCommittedResource(
            &upload_heap,
            D3D12_HEAP_FLAG_NONE,
            &upload_desc,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            None,
            &mut upload_buf,
        )
    }
    .expect("CreateCommittedResource (upload) failed");
    set_resource(&device, upload_buf.as_ref().unwrap(), Priority::Low);

    // 3. Card ID3D12Heap -> Critical.
    let heap_desc = D3D12_HEAP_DESC {
        SizeInBytes: 65536,
        Properties: default_heap,
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let mut card_heap: Option<ID3D12Heap> = None;
    // SAFETY: plain heap creation.
    unsafe { device.CreateHeap(&heap_desc, &mut card_heap) }.expect("CreateHeap failed");
    set_heap(&device, card_heap.as_ref().unwrap(), Priority::Critical);

    let after = counts();
    assert_eq!(after[0] - before[0], 1, "Critical heap priority should succeed");
    assert_eq!(after[1] - before[1], 1, "Elevated resource priority should succeed");
    assert_eq!(after[2] - before[2], 1, "Low resource priority should succeed");
    assert_eq!(after[3] - before[3], 0, "no SetResidencyPriority errors expected");
}

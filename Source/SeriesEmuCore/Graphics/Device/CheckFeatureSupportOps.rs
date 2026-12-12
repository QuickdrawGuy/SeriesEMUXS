use super::*;

pub(in crate::Graphics::Device) const UNSUPPORTED: HRESULT = 0x887A_0004_u32 as i32;

pub static IID: Iid = guid(
    0x189819f1,
    0x1db6,
    0x4b57,
    [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
);

pub(in crate::Graphics::Device) const LEVEL_IIDS: [Iid; 9] = [
    guid(
        0x77acce80,
        0x638e,
        0x4e65,
        [0x88, 0x95, 0xc1, 0xf2, 0x33, 0x86, 0x86, 0x3e],
    ),
    guid(
        0x30baa41e,
        0xb15b,
        0x475c,
        [0xa0, 0xbb, 0x1a, 0xf5, 0xc5, 0xb6, 0x43, 0x28],
    ),
    guid(
        0x81dadc15,
        0x2bad,
        0x4392,
        [0x93, 0xc5, 0x10, 0x13, 0x45, 0xc4, 0xaa, 0x98],
    ),
    guid(
        0xe865df17,
        0xa9ee,
        0x46f9,
        [0xa4, 0x63, 0x30, 0x98, 0x31, 0x5a, 0xa2, 0xe5],
    ),
    guid(
        0x8b4f173b,
        0x2fea,
        0x4b80,
        [0x8f, 0x58, 0x43, 0x07, 0x19, 0x1a, 0xb9, 0x5d],
    ),
    guid(
        0xc70b221b,
        0x40e4,
        0x4a17,
        [0x89, 0xaf, 0x02, 0x5a, 0x07, 0x27, 0xa6, 0xdc],
    ),
    guid(
        0x5c014b53,
        0x68a1,
        0x4b9b,
        [0x8b, 0xd1, 0xdd, 0x60, 0x46, 0xb9, 0x35, 0x8b],
    ),
    guid(
        0x728f1fa2,
        0xea11,
        0x4a9f,
        [0x9b, 0x52, 0x9b, 0x42, 0xa4, 0x84, 0xd5, 0xc9],
    ),
    guid(
        0x5405c344,
        0xd457,
        0x444e,
        [0xb4, 0xdd, 0x23, 0x66, 0xe4, 0x5a, 0xee, 0x39],
    ),
];

pub(crate) fn is_device(iid: *const Iid) -> bool {
    ComObjects::is(iid, &[IID]) || ComObjects::is(iid, &LEVEL_IIDS)
}

pub const CHECKED_VERSION: u32 = 0x0002_0004;

pub(in crate::Graphics::Device) const HIGHEST_FEATURE_LEVEL: u32 = 0xc200;

#[repr(C)]
pub struct Device {
    pub(in crate::Graphics::Device) object: Object,

    pub(in crate::Graphics::Device) null_constant_buffer: u64,

    pub(in crate::Graphics::Device) out_of_line: [u32; 16],
}

const _: () = assert!(size_of::<Device>() == 0x58);

pub(crate) static DEVICE: Device = Device {
    object: Object::new(&FUNCTIONS),
    null_constant_buffer: 0,
    out_of_line: [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
};

pub(crate) fn device() -> This {
    (&raw const DEVICE).cast()
}

pub extern "system" fn create(
    _adapter: *const c_void,
    parameters: *const u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    if parameters.is_null() || iid.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes its parameters and an id.
    let (version, iid) = unsafe { (parameters.read(), &*iid) };
    tracing::info!(
        version = format_args!("{version:#x}"),
        "device: D3D12.X device made"
    );
    if version != CHECKED_VERSION {
        tracing::warn!(
            version = format_args!("{version:#x}"),
            "device: its layouts were checked against version {CHECKED_VERSION:#x} only"
        );
    }
    if !is_device(iid) {
        tracing::warn!(iid = %guid_text(iid), "device: asked for as an unknown interface; refused");
        return E_NOINTERFACE;
    }
    if out.is_null() {
        return S_FALSE;
    }
    if *iid == LEVEL_IIDS[8] {
        NEWER.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    ComObjects::answer(ComObjects::DEVICE, iid, Some(device()), out)
}

pub(in crate::Graphics::Device) static NEWER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn newer() -> bool {
    NEWER.load(std::sync::atomic::Ordering::Relaxed)
}

pub(in crate::Graphics::Device) extern "system" fn query_interface(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = if is_device(iid) {
        Some(this)
    } else if ComObjects::is(iid, &Dxgi::DEVICE_IIDS) {
        Some(Dxgi::device())
    } else {
        None
    };
    ComObjects::answer(ComObjects::DEVICE, iid, found, out)
}

#[repr(C)]
pub struct VirtualMemory {
    pub(in crate::Graphics::Device) flags: u32,

    pub(in crate::Graphics::Device) page_table_pages: u32,

    pub(in crate::Graphics::Device) preserved_bytes: u32,

    pub(in crate::Graphics::Device) lowest: u64,
    pub(in crate::Graphics::Device) highest: u64,
}

const _: () = assert!(size_of::<VirtualMemory>() == 0x20);

pub extern "system" fn configure_virtual_memory(config: *mut VirtualMemory) -> HRESULT {
    // SAFETY: the title passes its configuration (null is tolerated).
    let Some(config) = (unsafe { config.as_mut() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(
        flags = config.flags,
        page_table_pages = config.page_table_pages,
        preserved_bytes = config.preserved_bytes,
        "device: app graphics virtual memory configuration"
    );
    (config.lowest, config.highest) = user_space();
    S_OK
}

pub(in crate::Graphics::Device) fn user_space() -> (u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
    // SAFETY: plain data, filled in by the call.
    let mut info: SYSTEM_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer.
    unsafe { GetSystemInfo(&mut info) };
    (
        info.lpMinimumApplicationAddress as u64,
        info.lpMaximumApplicationAddress as u64,
    )
}

pub(in crate::Graphics::Device) extern "system" fn node_count(_: This) -> u32 {
    1
}

#[repr(C)]
pub(in crate::Graphics::Device) struct FeatureLevels {
    pub(in crate::Graphics::Device) count: u32,
    pub(in crate::Graphics::Device) requested: *const u32,
    pub(in crate::Graphics::Device) highest: u32,
}

pub(in crate::Graphics::Device) const OPTIONS: [u32; 16] = [1, 1, 2, 3, 3, 1, 1, 1, 3, 40, 0, 0, 0, 0, 1, 2];

pub(in crate::Graphics::Device) extern "system" fn check_feature_support(
    _: This,
    feature: u32,
    data: *mut c_void,
    size: u32,
) -> HRESULT {
    const OPTIONS_QUERY: u32 = 0;
    const ARCHITECTURE: u32 = 1;
    const FEATURE_LEVELS: u32 = 2;
    const FORMAT_SUPPORT: u32 = 3;
    const MULTISAMPLE: u32 = 4;
    let expected = match feature {
        OPTIONS_QUERY => size_of_val(&OPTIONS),
        ARCHITECTURE => 16,
        FEATURE_LEVELS => size_of::<FeatureLevels>(),
        FORMAT_SUPPORT => 12,
        MULTISAMPLE => 16,
        _ => {
            tracing::warn!(
                feature,
                size,
                "device: a feature query not implemented; refused"
            );
            return E_NOTIMPL;
        }
    };
    if data.is_null() || size as usize != expected {
        return E_INVALIDARG;
    }
    match feature {
        OPTIONS_QUERY => {
            // SAFETY: checked size and non-null.
            unsafe { data.cast::<[u32; 16]>().write_unaligned(OPTIONS) };
            S_OK
        }
        ARCHITECTURE => {
            // SAFETY: checked size and non-null.
            let a = unsafe { &mut *data.cast::<[u32; 4]>() };
            if a[0] != 0 {
                return E_INVALIDARG;
            }

            a[1..].copy_from_slice(&[0, 1, 1]);
            S_OK
        }
        FORMAT_SUPPORT => {
            // SAFETY: checked size and non-null.
            let q = unsafe { &mut *data.cast::<[u32; 3]>() };

            q[1] = 0x7fff_ffff;
            q[2] = 0xffff;
            S_OK
        }
        MULTISAMPLE => {
            // SAFETY: checked size and non-null.
            let q = unsafe { &mut *data.cast::<[u32; 4]>() };

            q[3] = u32::from(matches!(q[1], 1 | 2 | 4 | 8));
            S_OK
        }
        _ => feature_levels(data),
    }
}

pub(in crate::Graphics::Device) fn feature_levels(data: *mut c_void) -> HRESULT {
    // SAFETY: the caller checked size and non-null.
    let query = unsafe { &mut *data.cast::<FeatureLevels>() };
    if query.requested.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the title passes `count` levels.
    let requested = unsafe { std::slice::from_raw_parts(query.requested, query.count as usize) };
    match requested
        .iter()
        .copied()
        .filter(|&l| l <= HIGHEST_FEATURE_LEVEL)
        .max()
    {
        Some(level) => {
            query.highest = level;
            S_OK
        }
        None => UNSUPPORTED,
    }
}

pub(in crate::Graphics::Device) extern "system" fn unknown_pipeline<const SLOT: usize>(
    _: This,
    _desc: *const u8,
    _iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    if !out.is_null() {
        // SAFETY: app out pointer (a local of its own).
        unsafe { *out = std::ptr::null() };
    }
    E_NOTIMPL
}

pub(in crate::Graphics::Device) static FUNCTIONS: Table<160> = {
    let mut f = ComObjects::d3d12_object(ComObjects::missing_table::<{ ComObjects::DEVICE }, 160>());
    f[0] = query_interface as *const ();
    f[7] = node_count as *const ();
    f[8] = Queue::create as *const ();
    f[9] = List::create_allocator as *const ();
    f[12] = List::create_list as *const ();
    f[10] = Pipeline::create_graphics as *const ();
    f[11] = Pipeline::create_compute as *const ();
    f[13] = check_feature_support as *const ();
    f[14] = Descriptor::create_heap as *const ();
    f[15] = Descriptor::increment_size as *const ();
    f[16] = Root::create as *const ();
    f[17] = Descriptor::create_cbv as *const ();
    f[18] = Descriptor::create_srv as *const ();
    f[19] = Descriptor::create_uav as *const ();
    f[20] = Descriptor::create_rtv as *const ();
    f[21] = Descriptor::create_dsv as *const ();
    f[22] = Descriptor::create_sampler as *const ();
    f[23] = Descriptor::copy as *const ();
    f[24] = Descriptor::copy_simple as *const ();
    f[25] = Resource::allocation_info as *const ();
    f[26] = Resource::custom_heap_properties as *const ();
    f[27] = Resource::create_committed as *const ();
    f[28] = Resource::create_heap as *const ();
    f[29] = Resource::create_placed as *const ();
    f[36] = Fence::create as *const ();
    f[38] = Resource::copyable_footprints as *const ();
    f[39] = Query::create as *const ();
    f[41] = Signature::create as *const ();
    f[48] = Queue::create_x as *const ();
    f[57] = unknown_pipeline::<0x1c8> as *const ();
    f[61] = Descriptor::create_sampler_x as *const ();
    f[62] = Pipeline::create_compute_x as *const ();
    f[67] = unknown_pipeline::<0x218> as *const ();
    f[69] = ComObjects::ignore as *const ();
    f[70] = Descriptor::create_placed_srv as *const ();
    f[71] = Descriptor::create_placed_uav as *const ();
    f[73] = List::create_list_x as *const ();

    f[76] = Resource::create_committed as *const ();
    f[78] = Frame::set_interval as *const ();
    f[79] = Frame::schedule as *const ();
    f[80] = Frame::wait as *const ();
    f[81] = Frame::statistics as *const ();
    f[86] = Pipeline::create_stream as *const ();
    f[108] = Resource::allocation_info2 as *const ();
    f[127] = Resource::create_committed3 as *const ();
    f[133] = Resource::create_at_address as *const ();
    Table(f)
};

pub(in crate::Graphics::Device) static ACTIVE_ADAPTER: std::sync::OnceLock<Dxgi::SelectedAdapterInfo> = std::sync::OnceLock::new();

pub(in crate::Graphics::Device) static ADAPTER_VENDOR_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(in crate::Graphics::Device) static ADAPTER_DEVICE_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(in crate::Graphics::Device) static ADAPTER_IS_SOFTWARE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(in crate::Graphics::Device) static WAVE_LANE_COUNT_MIN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(32);

pub(crate) fn adapter_vendor_id() -> u32 {
    ADAPTER_VENDOR_ID.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn adapter_device_id() -> u32 {
    ADAPTER_DEVICE_ID.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn is_intel_adapter() -> bool {
    adapter_vendor_id() == 0x8086
}

pub(crate) fn is_discrete_nvidia() -> bool {
    adapter_vendor_id() == 0x10DE && !ADAPTER_IS_SOFTWARE.load(std::sync::atomic::Ordering::Relaxed)
}

#[allow(dead_code)]
pub(crate) fn wave_lane_count_min() -> u32 {
    WAVE_LANE_COUNT_MIN.load(std::sync::atomic::Ordering::Relaxed)
}

pub(in crate::Graphics::Device) fn check_enhanced_barriers(
    device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
) -> windows::core::Result<()> {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_FEATURE_D3D12_OPTIONS12, D3D12_FEATURE_DATA_D3D12_OPTIONS12, ID3D12Device10,
        ID3D12GraphicsCommandList7,
    };
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_UNSUPPORTED;
    use windows::core::Interface;

    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
    // SAFETY: writes `options` of the given size.
    let ok = unsafe {
        device
            .CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS12,
                (&raw mut options).cast(),
                size_of_val(&options) as u32,
            )
            .is_ok()
    };
    if !ok || !options.EnhancedBarriersSupported.as_bool() {
        return Err(windows::core::Error::new(
            DXGI_ERROR_UNSUPPORTED,
            "the host device has no D3D12 enhanced barriers (D3D12_OPTIONS12.EnhancedBarriersSupported)",
        ));
    }
    device.cast::<ID3D12Device10>()?;
    crate::Graphics::Allocators::closed_list(crate::Graphics::Allocators::DIRECT, device)?
        .cast::<ID3D12GraphicsCommandList7>()
        .map(drop)
}

pub(in crate::Graphics::Device) fn record_adapter_metadata(
    device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
    adapter: Option<&windows::Win32::Graphics::Dxgi::IDXGIAdapter1>,
) -> (u32, u32, u32) {
    use std::sync::atomic::Ordering::Relaxed;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_FEATURE_D3D12_OPTIONS1, D3D12_FEATURE_DATA_D3D12_OPTIONS1,
    };
    use windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE;

    let (mut vendor_id, mut device_id, mut is_software) = (0u32, 0u32, false);
    if let Some(adapter) = adapter
        // SAFETY: plain DXGI descriptor query on a live adapter.
        && let Ok(desc) = unsafe { adapter.GetDesc1() }
    {
        vendor_id = desc.VendorId;
        device_id = desc.DeviceId;
        is_software = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
    }
    ADAPTER_VENDOR_ID.store(vendor_id, Relaxed);
    ADAPTER_DEVICE_ID.store(device_id, Relaxed);
    ADAPTER_IS_SOFTWARE.store(is_software, Relaxed);

    let mut options1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
    // SAFETY: plain D3D12 feature query into `options1`.
    let min_lanes = if unsafe {
        device
            .CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS1,
                (&raw mut options1).cast(),
                size_of_val(&options1) as u32,
            )
            .is_ok()
    } && options1.WaveLaneCountMin > 0
    {
        options1.WaveLaneCountMin
    } else {
        32
    };
    WAVE_LANE_COUNT_MIN.store(min_lanes, Relaxed);
    crate::ShaderIr::Emit::set_wave_lane_count_min(min_lanes);
    (vendor_id, device_id, min_lanes)
}

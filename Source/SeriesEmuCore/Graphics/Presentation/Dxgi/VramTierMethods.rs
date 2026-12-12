use super::*;

pub(crate) const DEVICE_IIDS: [Iid; 3] = [
    guid(
        0x54ec77fa,
        0x1377,
        0x44e6,
        [0x8c, 0x32, 0x88, 0xfd, 0x5f, 0x44, 0xc8, 0x4c],
    ),
    guid(
        0x77db970f,
        0x6276,
        0x48ba,
        [0xba, 0x28, 0x07, 0x01, 0x43, 0xb4, 0x39, 0x2c],
    ),
    guid(
        0x05008617,
        0xfbfd,
        0x4051,
        [0xa7, 0x90, 0x14, 0x48, 0x84, 0xb4, 0xf6, 0xa9],
    ),
];

pub(in crate::Graphics::Presentation::Dxgi) const ADAPTER_IIDS: [Iid; 3] = [
    guid(
        0x2411e7e1,
        0x12ac,
        0x4ccf,
        [0xbd, 0x14, 0x97, 0x98, 0xe8, 0x53, 0x4d, 0xc0],
    ),
    guid(
        0x29038f61,
        0x3839,
        0x4626,
        [0x91, 0xfd, 0x08, 0x68, 0x79, 0x01, 0x1a, 0x05],
    ),
    guid(
        0x0aa1ae0a,
        0xfa0e,
        0x4b84,
        [0x86, 0x44, 0xe0, 0x5f, 0xf8, 0xe5, 0xac, 0xb5],
    ),
];

pub(in crate::Graphics::Presentation::Dxgi) const FACTORY_IIDS: [Iid; 3] = [
    guid(
        0x7b7166ec,
        0x21c7,
        0x44ae,
        [0xb2, 0x1a, 0xc9, 0xae, 0x32, 0x1a, 0xe3, 0x69],
    ),
    guid(
        0x770aae78,
        0xf26f,
        0x4dba,
        [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
    ),
    guid(
        0x50c83a1c,
        0xe072,
        0x4c48,
        [0x87, 0xb0, 0x36, 0x30, 0xfa, 0x36, 0xa6, 0xd0],
    ),
];

pub(in crate::Graphics::Presentation::Dxgi) const OUTPUT_IIDS: [Iid; 1] = [guid(
    0xae02eedb,
    0xc735,
    0x4690,
    [0x8d, 0x52, 0x5a, 0x8d, 0xc2, 0x02, 0x13, 0xaa],
)];

pub(in crate::Graphics::Presentation::Dxgi) static DEVICE: Object = Object::new(&DEVICE_FUNCTIONS);

pub(in crate::Graphics::Presentation::Dxgi) static ADAPTER_OBJECT: Object = Object::new(&ADAPTER_FUNCTIONS);

pub(in crate::Graphics::Presentation::Dxgi) static FACTORY_OBJECT: Object = Object::new(&FACTORY_FUNCTIONS);

pub(in crate::Graphics::Presentation::Dxgi) static OUTPUT_OBJECT: Object = Object::new(&OUTPUT_FUNCTIONS);

pub(crate) fn device() -> This {
    &DEVICE
}

pub(in crate::Graphics::Presentation::Dxgi) fn query(kind: usize, iid: *const Iid, known: &[Iid], found: This, out: *mut This) -> HRESULT {
    ComObjects::answer(kind, iid, ComObjects::is(iid, known).then_some(found), out)
}

pub(in crate::Graphics::Presentation::Dxgi) fn enumeration_not_found(out: *mut This) -> HRESULT {
    if !out.is_null() {
        // SAFETY: the caller supplies a writable output slot when non-null.
        unsafe { out.write(std::ptr::null()) };
    }
    NOT_FOUND
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn device_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    if crate::Graphics::Device::is_device(iid) {
        return ComObjects::answer(DXGI_DEVICE, iid, Some(crate::Graphics::Device::device()), out);
    }
    query(DXGI_DEVICE, iid, &DEVICE_IIDS, this, out)
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn device_parent(_: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(DXGI_DEVICE, iid, &ADAPTER_IIDS, &ADAPTER_OBJECT, out)
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn device_adapter(_: This, out: *mut This) -> HRESULT {
    ComObjects::answer(DXGI_DEVICE, &ADAPTER_IIDS[0], Some(&ADAPTER_OBJECT), out)
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn adapter_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(ADAPTER, iid, &ADAPTER_IIDS, this, out)
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn adapter_parent(_: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(ADAPTER, iid, &FACTORY_IIDS, &FACTORY_OBJECT, out)
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn adapter_outputs(_: This, index: u32, out: *mut This) -> HRESULT {
    if index != 0 {
        return enumeration_not_found(out);
    }
    ComObjects::answer(ADAPTER, &OUTPUT_IIDS[0], Some(&OUTPUT_OBJECT), out)
}

#[repr(C)]
pub(in crate::Graphics::Presentation::Dxgi) struct AdapterDescription {
    pub(in crate::Graphics::Presentation::Dxgi) name: [u16; 128],
    pub(in crate::Graphics::Presentation::Dxgi) vendor: u32,
    pub(in crate::Graphics::Presentation::Dxgi) device: u32,
    pub(in crate::Graphics::Presentation::Dxgi) subsystem: u32,
    pub(in crate::Graphics::Presentation::Dxgi) revision: u32,
    pub(in crate::Graphics::Presentation::Dxgi) dedicated_video_memory: usize,
    pub(in crate::Graphics::Presentation::Dxgi) dedicated_system_memory: usize,
    pub(in crate::Graphics::Presentation::Dxgi) shared_system_memory: usize,
    pub(in crate::Graphics::Presentation::Dxgi) luid: [u32; 2],
}

const _: () = assert!(size_of::<AdapterDescription>() == 0x130);

pub(in crate::Graphics::Presentation::Dxgi) const AMD: u32 = 0x1002;

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn adapter_description(_: This, out: *mut AdapterDescription) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let mut name = [0; 128];
    for (slot, unit) in name.iter_mut().zip("SeriesEmu console GPU".encode_utf16()) {
        *slot = unit;
    }

    let (gpu_optimal, standard) = crate::Graphics::ConsoleModel::current().title_memory();
    let description = AdapterDescription {
        name,
        vendor: AMD,
        device: 0,
        subsystem: 0,
        revision: 0,
        dedicated_video_memory: gpu_optimal,
        dedicated_system_memory: 0,
        shared_system_memory: standard,
        luid: [1, 0],
    };
    // SAFETY: checked non-null; the title passes room for the description.
    unsafe { out.write(description) };
    S_OK
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn factory_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(FACTORY, iid, &FACTORY_IIDS, this, out)
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn factory_adapters(_: This, index: u32, out: *mut This) -> HRESULT {
    if index != 0 {
        return enumeration_not_found(out);
    }
    ComObjects::answer(FACTORY, &ADAPTER_IIDS[0], Some(&ADAPTER_OBJECT), out)
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn output_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(OUTPUT, iid, &OUTPUT_IIDS, this, out)
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn output_parent(_: This, iid: *const Iid, out: *mut This) -> HRESULT {
    query(OUTPUT, iid, &ADAPTER_IIDS, &ADAPTER_OBJECT, out)
}

pub(in crate::Graphics::Presentation::Dxgi) static DEVICE_FUNCTIONS: Table<32> = {
    let mut f = ComObjects::missing_table::<DXGI_DEVICE, 32>();
    f[0] = device_query as *const ();
    f[6] = device_parent as *const ();
    f[7] = device_adapter as *const ();
    Table(f)
};

pub(in crate::Graphics::Presentation::Dxgi) static ADAPTER_FUNCTIONS: Table<24> = {
    let mut f = ComObjects::missing_table::<ADAPTER, 24>();
    f[0] = adapter_query as *const ();
    f[6] = adapter_parent as *const ();
    f[7] = adapter_outputs as *const ();
    f[8] = adapter_description as *const ();
    Table(f)
};

pub(in crate::Graphics::Presentation::Dxgi) static FACTORY_FUNCTIONS: Table<32> = {
    let mut f = ComObjects::missing_table::<FACTORY, 32>();
    f[0] = factory_query as *const ();
    f[7] = factory_adapters as *const ();
    f[12] = factory_adapters as *const ();
    Table(f)
};

#[repr(C)]
pub(in crate::Graphics::Presentation::Dxgi) struct Mode {
    pub(in crate::Graphics::Presentation::Dxgi) width: u32,
    pub(in crate::Graphics::Presentation::Dxgi) height: u32,
    pub(in crate::Graphics::Presentation::Dxgi) refresh: [u32; 2],
    pub(in crate::Graphics::Presentation::Dxgi) format: u32,
    pub(in crate::Graphics::Presentation::Dxgi) scanlines: u32,
    pub(in crate::Graphics::Presentation::Dxgi) scaling: u32,
    pub(in crate::Graphics::Presentation::Dxgi) flags: u32,
}

const _: () = assert!(size_of::<Mode>() == 32);

pub(in crate::Graphics::Presentation::Dxgi) fn display_size() -> (u32, u32) {
    static SIZE: OnceLock<(u32, u32)> = OnceLock::new();
    *SIZE.get_or_init(|| {
        let asked = crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::DisplayMode)
            
            .ok()
            .and_then(|v| {
                let (w, h) = v.trim().split_once(['x', 'X'])?;
                Some((w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?))
            });
        let size = match asked {
            Some((w, h)) if (640..=7680).contains(&w) && (360..=4320).contains(&h) => (w, h),
            _ => (3840, 2160),
        };
        tracing::info!(
            width = size.0,
            height = size.1,
            "display: the mode reported to the title"
        );
        size
    })
}

pub(in crate::Graphics::Presentation::Dxgi) fn refresh_rates() -> &'static [u32] {
    static RATES: OnceLock<Vec<u32>> = OnceLock::new();
    RATES.get_or_init(|| {
        let mut rates = vec![60];
        if let Some(hz) = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
        {
            if (61..=240).contains(&hz) {
                rates.push(hz);
            } else {
                tracing::warn!(
                    hz,
                    "display refresh outside 61..=240: ignored"
                );
            }
        }
        tracing::info!(?rates, "display refresh rates reported to the title");
        rates
    })
}

pub(in crate::Graphics::Presentation::Dxgi) extern "system" fn modes(
    _: This,
    _format: u32,
    _flags: u32,
    count: *mut u32,
    out: *mut Mode,
) -> HRESULT {
    // SAFETY: the title passes its count (null is tolerated).
    let Some(count) = (unsafe { count.as_mut() }) else {
        return E_INVALIDARG;
    };
    let rates = refresh_rates();
    let n = rates.len() as u32;
    if out.is_null() {
        *count = n;
        return S_OK;
    }

    let fits = (*count).min(n) as usize;
    let (width, height) = display_size();
    for (i, &hz) in rates.iter().take(fits).enumerate() {
        let mode = Mode {
            width,
            height,
            refresh: [hz, 1],
            format: 0,
            scanlines: 1,
            scaling: 0,
            flags: 0,
        };
        // SAFETY: checked non-null; `i` < app `count`.
        unsafe { out.add(i).write(mode) };
    }
    if *count < n {
        return MORE_DATA;
    }
    *count = n;
    S_OK
}

pub(in crate::Graphics::Presentation::Dxgi) static OUTPUT_FUNCTIONS: Table<32> = {
    let mut f = ComObjects::missing_table::<OUTPUT, 32>();
    f[0] = output_query as *const ();
    f[6] = output_parent as *const ();
    f[21] = modes as *const ();
    Table(f)
};

pub const WINDOW_TITLE: &str = "SeriesEmu";

pub const WINDOW_TITLE_WIDE: PCWSTR = w!("SeriesEmu");

pub const WINDOW_CLASS_WIDE: PCWSTR = w!("SeriesEmu");

pub fn format_window_caption(
    _base_title: &str,
    fps: f64,
    _ms: f64,
    _draws: f64,
    fg_shown_fps: Option<f64>,
    _fg_why: Option<&str>,
) -> String {
    let shown = fg_shown_fps.unwrap_or(fps);
    format!("SeriesEmu | SeriesEmu {shown:.0} fps")
}

pub(in crate::Graphics::Presentation::Dxgi) const CARD_MEMORY: u64 = 2 << 30;

#[derive(Clone, Debug)]
pub struct AdapterCandidate<A> {
    pub adapter: A,
    pub name: String,
    pub dedicated_bytes: u64,
    pub has_monitor: bool,
    pub luid: LUID,
    pub high_perf_rank: usize,
}

#[derive(Clone, Debug)]
pub struct SelectedAdapter<A> {
    pub adapter: A,
    pub name: String,
    pub dedicated_bytes: u64,
    pub luid: LUID,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedAdapterInfo {
    pub name: String,
    pub dedicated_bytes: u64,
    pub luid_low: u32,
    pub luid_high: i32,
    pub tier: VramTier,
}

impl SelectedAdapterInfo {
    pub fn from_parts(name: String, dedicated_bytes: u64, luid: LUID) -> Self {
        let tier = VramTier::from_dedicated_bytes(dedicated_bytes);
        Self {
            name,
            dedicated_bytes,
            luid_low: luid.LowPart,
            luid_high: luid.HighPart,
            tier,
        }
    }

    pub fn dedicated_mb(&self) -> u64 {
        self.dedicated_bytes >> 20
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum VramTier {
    Tight8Gb,

    Mid10Gb,

    Standard12Gb,

    High16Gb,

    Ultra24GbPlus,
}

pub const TIER_8GB_MAX_MB: u64 = 8_704;

pub const TIER_10GB_MAX_MB: u64 = 10_752;

pub const TIER_12GB_MAX_MB: u64 = 12_800;

pub const TIER_16GB_MAX_MB: u64 = 17_408;

impl VramTier {
    pub const fn from_dedicated_bytes(bytes: u64) -> Self {
        Self::from_dedicated_mb(bytes >> 20)
    }

    pub const fn from_dedicated_mb(mb: u64) -> Self {
        if mb <= TIER_8GB_MAX_MB {
            Self::Tight8Gb
        } else if mb <= TIER_10GB_MAX_MB {
            Self::Mid10Gb
        } else if mb <= TIER_12GB_MAX_MB {
            Self::Standard12Gb
        } else if mb <= TIER_16GB_MAX_MB {
            Self::High16Gb
        } else {
            Self::Ultra24GbPlus
        }
    }

    pub const fn is_8gb_class(self) -> bool {
        matches!(self, Self::Tight8Gb)
    }

    pub const fn is_under_10gb(self) -> bool {
        matches!(self, Self::Tight8Gb)
    }

    pub const fn is_10gb_or_under(self) -> bool {
        matches!(self, Self::Tight8Gb | Self::Mid10Gb)
    }

    pub const fn recommended_fg_cap(self) -> u32 {
        match self {
            Self::Tight8Gb | Self::Mid10Gb => 2,
            Self::Standard12Gb | Self::High16Gb | Self::Ultra24GbPlus => 4,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Tight8Gb => "8GB",
            Self::Mid10Gb => "10GB",
            Self::Standard12Gb => "12GB",
            Self::High16Gb => "16GB",
            Self::Ultra24GbPlus => "24GB+",
        }
    }
}

pub fn vram_budget_override_mb() -> Option<u64> {
    static OVERRIDE: OnceLock<Option<u64>> = OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()?;
        let mb = raw.trim().parse::<u64>().ok()?;
        if mb < 2048 {
            tracing::warn!(
                mb,
                "vram budget mb below 2048 MiB: ignored"
            );
            return None;
        }
        tracing::info!(
            mb,
            "VRAM budget cap overridden"
        );
        Some(mb)
    })
}

pub fn detected_vram_tier() -> Option<(VramTier, u64)> {
    static TIER: OnceLock<Option<(VramTier, u64)>> = OnceLock::new();
    *TIER.get_or_init(|| {
        let (name, raw_mb) = selected_card()?;
        let effective_mb = vram_budget_override_mb().map_or(raw_mb, |cap| raw_mb.min(cap));
        let tier = VramTier::from_dedicated_mb(effective_mb);
        tracing::info!(
            adapter = %name,
            dedicated_mb = raw_mb,
            effective_mb,
            tier = tier.label(),
            fg_cap = tier.recommended_fg_cap(),
            "host adapter VRAM tier detected"
        );
        Some((tier, effective_mb))
    })
}

pub fn is_virtual_gpu(name: &str) -> bool {
    let u = name.to_ascii_uppercase();
    u.contains("MICROSOFT BASIC DISPLAY")
        || u.contains("MICROSOFT BASIC RENDER")
        || u.contains("VIRTUAL DISPLAY")
        || u.contains("PARSEC")
        || u.contains("CITRIX")
        || u.contains("VMWARE")
        || u.contains("REMOTE DISPLAY")
        || u.contains("IDDSAMPLE")
        || u.contains("RDPDD")
        || u.contains("META VIRTUAL")
        || u.contains("OCULUS VIRTUAL")
}

pub(in crate::Graphics::Presentation::Dxgi) fn is_known_discrete_name(upper: &str) -> bool {
    if upper.contains("NVIDIA")
        || upper.contains("GEFORCE")
        || upper.contains("QUADRO")
        || upper.contains("TITAN")
        || upper.contains("TESLA")
        || upper.contains("RADEON RX")
        || upper.contains("RADEON(TM) RX")
        || upper.contains("RADEON PRO")
        || upper.contains("RADEON(TM) PRO")
        || upper.contains("RADEON VII")
        || upper.contains("INSTINCT")
    {
        return true;
    }

    let mut search = upper;
    while let Some(at) = search.find("ARC") {
        let boundary_before = at == 0 || !search.as_bytes()[at - 1].is_ascii_alphanumeric();
        let after_arc = &search[at + 3..];
        let after_tm = after_arc.trim_start_matches("(TM)");
        let boundary_after = after_tm.is_empty() || after_tm.starts_with(char::is_whitespace);
        if boundary_before && boundary_after {
            let rest = after_tm.trim_start();
            let token = rest.split_whitespace().next().unwrap_or("");
            if matches!(token, "PRO" | "MOBILE") {
                return true;
            }
            if let Some(digits) = token.strip_prefix(['A', 'B']) {
                let digits = digits.strip_suffix('M').unwrap_or(digits);
                if (2..=3).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
                    return true;
                }
            }
        }
        search = after_arc;
    }
    false
}

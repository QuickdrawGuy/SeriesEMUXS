use super::*;

pub(in crate::Graphics::Lighting::Ambient) static KEPT: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Lighting::Ambient) static GATHERED: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Lighting::Ambient) fn bound_asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        None::<OsString>
            .is_some_and(|v| v == "1")
    })
}

pub(crate) struct Views {
    pub(crate) image: D3D12_GPU_DESCRIPTOR_HANDLE,

    pub(crate) depth: D3D12_GPU_DESCRIPTOR_HANDLE,

    pub(crate) size: [u32; 2],
    pub(crate) slices: u32,

    pub(crate) depth_size: [u32; 2],
}

pub(in crate::Graphics::Lighting::Ambient) struct Said {
    pub(in crate::Graphics::Lighting::Ambient) ran: AtomicU64,
    pub(in crate::Graphics::Lighting::Ambient) frames: AtomicU64,
    pub(in crate::Graphics::Lighting::Ambient) water: AtomicU64,
    pub(in crate::Graphics::Lighting::Ambient) not_ready: AtomicU64,
    pub(in crate::Graphics::Lighting::Ambient) bound: AtomicU64,
    pub(in crate::Graphics::Lighting::Ambient) last_frame: AtomicU64,
    pub(in crate::Graphics::Lighting::Ambient) layers: AtomicU64,
}

pub(in crate::Graphics::Lighting::Ambient) static SAID_MISS: Said = Said {
    ran: AtomicU64::new(0),
    frames: AtomicU64::new(0),
    water: AtomicU64::new(0),
    not_ready: AtomicU64::new(0),
    bound: AtomicU64::new(0),
    last_frame: AtomicU64::new(u64::MAX),
    layers: AtomicU64::new(0),
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum MissNote {
    Ran(u32),
    Water,
    NotReady,
    Bound,
}

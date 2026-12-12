use super::*;

pub(in crate::Graphics::Resources::TextureEvents) const BUFFER: u32 = 1;
pub(in crate::Graphics::Resources::TextureEvents) const BOUND: u64 = 256 << 20;

#[cold]
#[inline(never)]
fn query_total_physical_ram() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain POD struct zero-initialized with `dwLength` set.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: valid sized pointer.
    if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
        m.ullTotalPhys
    } else {
        0
    }
}

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) fn total_physical_ram() -> u64 {
    static TOTAL: OnceLock<u64> = OnceLock::new();
    *TOTAL.get_or_init(query_total_physical_ram)
}

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) const fn upload_bound_for(total_phys: u64) -> u64 {
    const LOW_RAM: u64 = 20 << 30;
    const LOW_BOUND: u64 = 128 << 20;
    if total_phys != 0 && total_phys < LOW_RAM {
        LOW_BOUND
    } else {
        BOUND
    }
}

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) fn upload_bound() -> u64 {
    upload_bound_for(total_physical_ram())
}

pub(in crate::Graphics::Resources::TextureEvents) const ARENA: u64 = 32 << 20;
pub(in crate::Graphics::Resources::TextureEvents) const OWN_UPLOAD: u64 = 8 << 20;
pub(in crate::Graphics::Resources::TextureEvents) const PLACEMENT: u64 = 512;

pub(in crate::Graphics::Resources::TextureEvents) const SHADER_READ: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(
        D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0
            | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0,
    );

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) fn address(desc: &[u32; 16]) -> u64 {
    u64::from(desc[10]) | (u64::from(desc[11]) << 32)
}

#[inline]
pub(crate) fn takes(view: &View) -> bool {
    matches!(view, View::Placed(false, r, d) if r[0] != BUFFER
        && (crate::Graphics::Mips::is_handle(address(d)) || crate::Graphics::Resource::object_at(address(d)).is_none()))
}

pub(crate) struct Shape {
    pub(in crate::Graphics::Resources::TextureEvents) layout: crate::Codecs::Texture::Layout,
    pub(in crate::Graphics::Resources::TextureEvents) base: u32,
    pub(in crate::Graphics::Resources::TextureEvents) held: u32,
    pub(in crate::Graphics::Resources::TextureEvents) levels: u32,
    pub(in crate::Graphics::Resources::TextureEvents) size: usize,
    pub(in crate::Graphics::Resources::TextureEvents) runs: Vec<(u64, u64)>,
    pub(in crate::Graphics::Resources::TextureEvents) len: u64,
    pub(in crate::Graphics::Resources::TextureEvents) desc: [u32; 14],
    pub(in crate::Graphics::Resources::TextureEvents) footprints: OnceLock<Option<Footprints>>,
}

pub(in crate::Graphics::Resources::TextureEvents) struct Footprints {
    pub(in crate::Graphics::Resources::TextureEvents) parts: Vec<crate::Graphics::Texture::Part>,
    pub(in crate::Graphics::Resources::TextureEvents) subresources: Vec<u32>,
    pub(in crate::Graphics::Resources::TextureEvents) total: u64,
}

impl Shape {
    #[inline(always)]
    pub(crate) fn layout(&self) -> &crate::Codecs::Texture::Layout {
        &self.layout
    }

    #[inline(always)]
    pub(crate) fn levels(&self) -> (u32, u32) {
        (self.base, self.held)
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn footprints(
        &self,
        host: &D3D12_RESOURCE_DESC,
    ) -> Option<&Footprints> {
        self.footprints
            .get_or_init(|| footprints(host, self.held - self.base, self.base))
            .as_ref()
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn meets(
        &self,
        start: u64,
        from: u64,
        to: u64,
    ) -> bool {
        if self.runs.len() > 1 {
            self.runs
                .iter()
                .any(|&(at, len)| start + at < to && start + at + len > from)
        } else {
            start < to && start + self.len.max(1) > from
        }
    }
}

pub(in crate::Graphics::Resources::TextureEvents) fn footprints(
    d: &D3D12_RESOURCE_DESC,
    first: u32,
    base: u32,
) -> Option<Footprints> {
    let host = crate::Graphics::Host::host()?;
    let mips = u32::from(d.MipLevels).max(1);
    let three_d = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
    let slices = if three_d {
        1
    } else {
        u32::from(d.DepthOrArraySize).max(1)
    };
    let subresources = mips * slices;

    let mut parts = Vec::with_capacity(subresources as usize);
    let mut subs = Vec::with_capacity(subresources as usize);
    let mut total = 0u64;
    let mut fp_buf = Vec::new();
    let mut row_buf = Vec::new();

    let mut append_range = |start: u32, count: u32| {
        total = total.next_multiple_of(PLACEMENT);
        let n = count as usize;
        fp_buf.clear();
        fp_buf.resize(n, D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default());
        row_buf.clear();
        row_buf.resize(n, 0u32);
        let mut bytes = 0u64;
        // SAFETY: valid output buffers sized for `count` subresources.
        unsafe {
            host.device.GetCopyableFootprints(
                d,
                start,
                count,
                0,
                Some(fp_buf.as_mut_ptr()),
                Some(row_buf.as_mut_ptr()),
                None,
                Some(&mut bytes),
            );
        }
        for i in 0..n {
            let mut footprint = fp_buf[i];
            footprint.Offset += total;
            let sub = start + i as u32;
            let (mip, slice) = if three_d {
                (sub, 0)
            } else {
                (sub % mips, sub / mips)
            };
            parts.push(crate::Graphics::Texture::Part {
                mip: base + mip,
                slice,
                footprint,
                rows: row_buf[i],
            });
            subs.push(sub);
        }
        total += bytes;
    };

    if first == 0 || slices == 1 {
        let first = first.min(subresources - 1);
        append_range(first, subresources - first);
    } else {
        let first = first.min(mips - 1);
        let count = mips - first;
        for s in 0..slices {
            append_range(s * mips + first, count);
        }
    }
    Some(Footprints {
        parts,
        subresources: subs,
        total,
    })
}

pub(in crate::Graphics::Resources::TextureEvents) fn runs(
    layout: &crate::Codecs::Texture::Layout,
    first: u32,
) -> Option<Vec<(u64, u64)>> {
    let d = &layout.desc;
    if first == 0 || first >= d.mips {
        return Some(vec![(0, layout.size)]);
    }
    if layout.slices == 1 {
        return Some(vec![(0, layout.bytes_from(first))]);
    }
    if layout.thick || d.dimension == crate::Codecs::Texture::Dimension::Tex3d || d.samples != 1 {
        return None;
    }
    let end = layout.mips[first as usize..]
        .iter()
        .map(|m| match m.tail {
            Some(_) => layout.alignment,
            None => m.offset + u64::from(m.pitch) * u64::from(m.rows) * u64::from(d.element_bytes),
        })
        .max()
        .unwrap_or(layout.slice_size)
        .min(layout.slice_size);
    Some(
        (0..u64::from(layout.slices))
            .map(|s| (s * layout.slice_size, end))
            .collect(),
    )
}

pub(crate) fn placed_in(base: u64, len: u64) -> (u64, u64, u64) {
    #[inline(always)]
    fn pages((start, end): (u64, u64)) -> u64 {
        (end & !0xFFF).saturating_sub((start + 0xFFF) & !0xFFF)
    }
    with_registry(|r| {
        let (mut textures, mut bytes, mut whole) = (0u64, 0u64, 0u64);
        let mut run: Option<(u64, u64)> = None;
        for (&at, e) in r.entries.range(base..base.saturating_add(len)) {
            let end = at + e.shape.size as u64;
            textures += 1;
            bytes += e.shape.size as u64;
            run = match run {
                Some((start, reached)) if at <= reached => Some((start, reached.max(end))),
                Some(closed) => {
                    whole += pages(closed);
                    Some((at, end))
                }
                None => Some((at, end)),
            };
        }
        whole += run.map_or(0, pages);
        (textures, bytes, whole)
    })
}

#[inline]
pub(crate) fn handle_shape(key: &[u32; 14], first: u32) -> Option<Arc<Shape>> {
    shape(key, first, true)
}

#[inline]
pub(in crate::Graphics::Resources::TextureEvents) fn union(
    mut all: Vec<(u64, u64)>,
) -> Vec<(u64, u64)> {
    if all.len() <= 1 {
        return all;
    }
    all.sort_unstable();
    let mut write = 0usize;
    for read in 1..all.len() {
        let (at, len) = all[read];
        let (cur_at, cur_len) = all[write];
        if cur_at + cur_len >= at {
            all[write].1 = cur_len.max(at + len - cur_at);
        } else {
            write += 1;
            all[write] = (at, len);
        }
    }
    all.truncate(write + 1);
    all
}

#[inline]
pub(in crate::Graphics::Resources::TextureEvents) fn hash_runs(
    bytes: &[u8],
    runs: &[(u64, u64)],
) -> blake3::Hash {
    if let [(0, len)] = runs {
        return blake3::hash(&bytes[..*len as usize]);
    }
    let mut h = blake3::Hasher::new();
    for &(at, len) in runs {
        h.update(&bytes[at as usize..(at + len) as usize]);
    }
    h.finalize()
}

#[cold]
#[inline(never)]
fn query_unaligned_blocks() -> bool {
    let Some(host) = crate::Graphics::Host::host() else {
        return false;
    };
    let mut o = D3D12_FEATURE_DATA_D3D12_OPTIONS8::default();
    // SAFETY: valid feature query buffer.
    let asked = unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS8,
            (&raw mut o).cast(),
            size_of_val(&o) as u32,
        )
    };
    let on = asked.is_ok() && o.UnalignedBlockTexturesSupported.as_bool();
    tracing::debug!(
        unaligned_blocks = on,
        "texture events: block-compressed host textures that start at a level smaller than the block{}",
        if on {
            " are made with that level on top"
        } else {
            " keep app top level"
        }
    );
    on
}

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) fn unaligned_blocks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(query_unaligned_blocks)
}

pub(in crate::Graphics::Resources::TextureEvents) static SHAPES: std::sync::RwLock<
    BTreeMap<([u32; 14], u32, bool), Option<Arc<Shape>>>,
> = std::sync::RwLock::new(BTreeMap::new());

pub(in crate::Graphics::Resources::TextureEvents) fn shape(
    key: &[u32; 14],
    first: u32,
    handle: bool,
) -> Option<Arc<Shape>> {
    let lookup = (*key, first, handle);
    if let Some(s) = SHAPES.read().unwrap_or_else(|e| e.into_inner()).get(&lookup) {
        return s.clone();
    }
    let made = make_shape(key, first, handle).map(Arc::new);
    SHAPES
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(lookup, made.clone());
    made
}

pub(in crate::Graphics::Resources::TextureEvents) fn make_shape(
    key: &[u32; 14],
    first: u32,
    handle: bool,
) -> Option<Shape> {
    let layout = crate::Graphics::Resource::placed_layout(key)?;
    let mips = layout.desc.mips;
    if layout.desc.swizzle.xor() || mips == 0 {
        return None;
    }
    let shown = first > 0 && first < mips;
    let held = if shown && (layout.bytes_from(first) < layout.size || handle) {
        first
    } else {
        0
    };
    let block = layout.desc.block.max(1);
    let top = |n: u32| (n >> held).max(1);
    let unaligned =
        block > 1 && (top(layout.desc.width) % block != 0 || top(layout.desc.height) % block != 0);
    let base = if held > 0 && unaligned && !unaligned_blocks() {
        0
    } else {
        held
    };
    let size = layout.bytes_from(held);
    let (size, runs) = (size as usize, vec![(0, size)]);
    let len = crate::Graphics::Resource::placed_bytes_from(key, first).unwrap_or(size as u64);
    Some(Shape {
        base,
        held,
        levels: mips - base,
        size,
        runs,
        len,
        desc: crate::Graphics::Resource::placed_desc_from(key, base, mips),
        footprints: OnceLock::new(),
        layout,
    })
}

pub(in crate::Graphics::Resources::TextureEvents) const NEW: usize = 0;
pub(in crate::Graphics::Resources::TextureEvents) const LEVELS: usize = 1;
pub(in crate::Graphics::Resources::TextureEvents) const OTHER: usize = 2;
pub(in crate::Graphics::Resources::TextureEvents) const AGAIN: usize = 3;
pub(in crate::Graphics::Resources::TextureEvents) const MIP_HANDLE: usize = 3;

pub(crate) struct Hosted {
    pub(in crate::Graphics::Resources::TextureEvents) desc: D3D12_RESOURCE_DESC,
    pub(in crate::Graphics::Resources::TextureEvents) title: [u32; 14],
    pub(in crate::Graphics::Resources::TextureEvents) made: OnceLock<Option<(ID3D12Resource, u64)>>,
    pub(in crate::Graphics::Resources::TextureEvents) kind: usize,
    pub(in crate::Graphics::Resources::TextureEvents) ready: AtomicBool,
    pub(in crate::Graphics::Resources::TextureEvents) sent: AtomicU64,
    pub(in crate::Graphics::Resources::TextureEvents) queued: std::sync::atomic::AtomicU32,
    pub(in crate::Graphics::Resources::TextureEvents) left: AtomicBool,
    pub(in crate::Graphics::Resources::TextureEvents) entries: std::sync::atomic::AtomicU32,
    pub(in crate::Graphics::Resources::TextureEvents) rest: D3D12_RESOURCE_STATES,
    pub(in crate::Graphics::Resources::TextureEvents) present: std::sync::atomic::AtomicU32,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Hosted {}
// SAFETY: as above.
unsafe impl Sync for Hosted {}

pub(in crate::Graphics::Resources::TextureEvents) static ALIVE: [AtomicU64; 2] =
    [const { AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Resources::TextureEvents) static ALIVE_BY: [[AtomicU64; 2];
    SIZES.len() + 1] = [const { [AtomicU64::new(0), AtomicU64::new(0)] }; SIZES.len() + 1];

pub(in crate::Graphics::Resources::TextureEvents) const SIZES: [u64; 7] = [
    16 << 10,
    32 << 10,
    64 << 10,
    128 << 10,
    256 << 10,
    1 << 20,
    4 << 20,
];

#[inline(always)]
pub(in crate::Graphics::Resources::TextureEvents) fn size_class(bytes: u64) -> usize {
    SIZES
        .iter()
        .position(|&most| bytes <= most)
        .unwrap_or(SIZES.len())
}

pub(in crate::Graphics::Resources::TextureEvents) static MADE: [AtomicU64; 4] =
    [const { AtomicU64::new(0) }; 4];

pub(in crate::Graphics::Resources::TextureEvents) static RETIRED: [AtomicU64; 4] =
    [const { AtomicU64::new(0) }; 4];

pub(in crate::Graphics::Resources::TextureEvents) static MADE_BY: [AtomicU64; 3] =
    [const { AtomicU64::new(0) }; 3];

pub(in crate::Graphics::Resources::TextureEvents) static NOT_MADE: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Resources::TextureEvents) static MADE_UNLIKE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
pub(crate) enum Maker {
    Thread = 0,
    Drain = 1,
    Slot = 2,
}

impl Hosted {
    pub(in crate::Graphics::Resources::TextureEvents) fn make(
        shape: &Shape,
        kind: usize,
    ) -> Option<Hosted> {
        crate::Graphics::Host::host()?;
        let desc = crate::Graphics::Resource::placed_host_desc(&shape.desc)?;
        Some(Hosted {
            desc,
            title: shape.desc,
            made: OnceLock::new(),
            kind,
            ready: AtomicBool::new(false),
            sent: AtomicU64::new(0),
            queued: Default::default(),
            left: AtomicBool::new(false),
            entries: Default::default(),
            rest: SHADER_READ,
            present: std::sync::atomic::AtomicU32::new(NEVER_READ),
        })
    }

    #[inline]
    pub(crate) fn for_handle(shape: &Shape) -> Option<Arc<Hosted>> {
        Hosted::make(shape, MIP_HANDLE).map(Arc::new)
    }

    #[inline]
    pub(crate) fn for_loaded(shape: &Shape) -> Option<Arc<Hosted>> {
        let mut hosted = Hosted::make(shape, MIP_HANDLE)?;
        hosted.rest = D3D12_RESOURCE_STATES(SHADER_READ.0 | D3D12_RESOURCE_STATE_COPY_SOURCE.0);
        Some(Arc::new(hosted))
    }

    #[inline(always)]
    pub(crate) fn rest(&self) -> D3D12_RESOURCE_STATES {
        self.rest
    }

    #[inline(always)]
    pub(crate) fn desc(&self) -> &D3D12_RESOURCE_DESC {
        &self.desc
    }

    #[inline(always)]
    pub(crate) fn drained(&self) {
        self.ready.store(true, Relaxed);
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn read_for_copy(
        &self,
        address: u64,
        shape: &Shape,
        missing: u64,
    ) -> u32 {
        let present = if missing == 0 {
            shape.held
        } else {
            complete_from(address, shape)
        };
        self.present.swap(present, Relaxed)
    }

    #[cold]
    #[inline(never)]
    fn make_texture_slow(&self, by: Maker) -> Option<(ID3D12Resource, u64)> {
        let _zone = crate::Profiling::zone!("texture events: a host texture for the placement");
        let host = crate::Graphics::Host::host()?;
        let Some(texture) = crate::Graphics::Resource::placed_host_texture(&self.title) else {
            NOT_MADE.fetch_add(1, Relaxed);
            return None;
        };
        // SAFETY: plain queries on live resource and device.
        let (made, bytes) = unsafe {
            let made = texture.GetDesc();
            (
                made,
                host.device
                    .GetResourceAllocationInfo(0, &[made])
                    .SizeInBytes,
            )
        };

        let d = &self.desc;
        let unlike = (
            made.Dimension,
            made.Width,
            made.Height,
            made.DepthOrArraySize,
            made.MipLevels,
        ) != (
            d.Dimension,
            d.Width,
            d.Height,
            d.DepthOrArraySize,
            d.MipLevels,
        ) || (made.Format, made.SampleDesc.Count) != (d.Format, d.SampleDesc.Count);
        if unlike && MADE_UNLIKE.fetch_add(1, Relaxed) == 0 {
            tracing::error!(
                ?made,
                described = ?d,
                "texture events: a host texture was made with another description than the one its levels' \
                 footprints were worked out from (said once; counted)"
            );
        }
        ALIVE[0].fetch_add(1, Relaxed);
        ALIVE[1].fetch_add(bytes, Relaxed);
        let sized = &ALIVE_BY[size_class(bytes)];
        sized[0].fetch_add(1, Relaxed);
        sized[1].fetch_add(bytes, Relaxed);
        MADE[self.kind].fetch_add(1, Relaxed);
        MADE_BY[by as usize].fetch_add(1, Relaxed);
        Some((texture, bytes))
    }

    #[inline(always)]
    pub(crate) fn texture(&self, by: Maker) -> Option<&ID3D12Resource> {
        if let Some(entry) = self.made.get() {
            return entry.as_ref().map(|(texture, _)| texture);
        }
        self.made
            .get_or_init(|| self.make_texture_slow(by))
            .as_ref()
            .map(|(texture, _)| texture)
    }

    #[inline(always)]
    pub(crate) fn made(&self) -> Option<&ID3D12Resource> {
        self.made.get()?.as_ref().map(|(texture, _)| texture)
    }

    #[inline(always)]
    pub(crate) fn bytes(&self) -> Option<u64> {
        self.made.get()?.as_ref().map(|(_, bytes)| *bytes)
    }

    #[inline(always)]
    pub(crate) fn unmade(&self) -> bool {
        matches!(self.made.get(), Some(None))
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::TextureEvents) fn enter(&self) {
        self.entries.fetch_add(1, Relaxed);
        self.left.store(false, Relaxed);
    }

    #[inline]
    pub(in crate::Graphics::Resources::TextureEvents) fn leave(&self) {
        if self.entries.fetch_sub(1, Relaxed) <= 1 {
            self.entries.store(0, Relaxed);
            self.left.store(true, Relaxed);
        }
    }

    #[inline(always)]
    pub(crate) fn ready(&self) -> bool {
        self.ready.load(Relaxed)
    }

    #[inline]
    pub(crate) fn set_sent(&self, number: u64) {
        if self.sent.load(Relaxed) == 0 {
            let _ = self.sent.compare_exchange(0, number, Relaxed, Relaxed);
        }
        self.ready.store(true, Relaxed);
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::TextureEvents) fn copied_before_any_reader(&self) -> bool {
        let sent = self.sent.load(Relaxed);
        sent != 0 && crate::Graphics::Host::finished() + 1 >= sent
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        let Some(Some((texture, bytes))) = self.made.take() else {
            return;
        };
        ALIVE[0].fetch_sub(1, Relaxed);
        ALIVE[1].fetch_sub(bytes, Relaxed);
        let by = &ALIVE_BY[size_class(bytes)];
        by[0].fetch_sub(1, Relaxed);
        by[1].fetch_sub(bytes, Relaxed);
        RETIRED[self.kind].fetch_add(1, Relaxed);
        crate::Graphics::Host::retire(texture);
    }
}

pub(in crate::Graphics::Resources::TextureEvents) static SERIAL: AtomicU64 = AtomicU64::new(1);

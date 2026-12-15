use super::*;

pub(in crate::Graphics::Lighting::RayTracing) fn pool_bytes() -> u64 {
    let mb = crate::System::LaunchOptions::Var(
        crate::System::LaunchOptions::LaunchOption::RtPositionsMb,
    )
    .ok()
    .and_then(|v| v.trim().parse::<u64>().ok())
    .filter(|&mb| (1..4096).contains(&mb))
    .unwrap_or(POOL_MB);
    mb << 20
}

pub(in crate::Graphics::Lighting::RayTracing) const POOL_MB: u64 = 512;
pub(in crate::Graphics::Lighting::RayTracing) const POOL_CHUNK: u64 = 1 << 20;
pub(in crate::Graphics::Lighting::RayTracing) const BLOCK_CHUNK: u64 = 64 << 10;

pub(crate) const SLOT_POOL: u8 = 254;
pub(crate) const SLOT_INSTANCES: u8 = crate::ShaderIr::Emit::Sites::SLOT_RTAS;

#[inline(always)]
pub(crate) fn instances_view(slot: u8) -> Option<usize> {
    let k = slot.checked_sub(SLOT_INSTANCES)?;
    (k < crate::ShaderIr::Emit::Sites::RTAS_VIEWS).then_some(usize::from(k))
}

#[inline(always)]
pub(crate) fn is_positions_slot(slot: u8) -> bool {
    slot == SLOT_POOL || instances_view(slot).is_some()
}

pub(in crate::Graphics::Lighting::RayTracing) const NONE: u32 = u32::MAX;

pub(in crate::Graphics::Lighting::RayTracing) struct Ready {
    pub(in crate::Graphics::Lighting::RayTracing) device: ID3D12Device5,
    pub(in crate::Graphics::Lighting::RayTracing) decode: Pass,
    pub(in crate::Graphics::Lighting::RayTracing) positions: Pass,
    pub(in crate::Graphics::Lighting::RayTracing) empty: ID3D12Resource,
    pub(in crate::Graphics::Lighting::RayTracing) counts: ID3D12Resource,
    pub(in crate::Graphics::Lighting::RayTracing) copies: Copies,
}

pub(in crate::Graphics::Lighting::RayTracing) struct Copies {
    pub(in crate::Graphics::Lighting::RayTracing) _pool: ID3D12Resource,
    pub(in crate::Graphics::Lighting::RayTracing) gpu: u64,
    pub(in crate::Graphics::Lighting::RayTracing) triangles: Pass,
    pub(in crate::Graphics::Lighting::RayTracing) copy: Pass,
    pub(in crate::Graphics::Lighting::RayTracing) instances: Pass,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Ready {}
// SAFETY: as above.
unsafe impl Sync for Ready {}

pub(in crate::Graphics::Lighting::RayTracing) static READY: OnceLock<Option<Ready>> =
    OnceLock::new();

#[cold]
#[inline(never)]
fn init_ready() -> Option<Ready> {
    let r = make_ready();
    if r.is_none() {
        tracing::warn!(
            "host ray tracing: off, app build, rehydrate and copy calls make no structures, and the \
             dispatches of the programs translated with host queries are dropped"
        );
    }
    r
}

#[inline(always)]
pub(in crate::Graphics::Lighting::RayTracing) fn ready() -> Option<&'static Ready> {
    if !crate::ShaderIr::Emit::hw_rt() || !crate::Graphics::Bvh::hooked() {
        return None;
    }
    READY.get_or_init(init_ready).as_ref()
}

#[inline(always)]
pub(in crate::Graphics::Lighting::RayTracing) fn made() -> Option<&'static Ready> {
    READY.get().and_then(Option::as_ref)
}

pub(in crate::Graphics::Lighting::RayTracing) fn make_ready() -> Option<Ready> {
    let _zone = crate::Profiling::zone!("ray tracing: set-up");
    let host = host()?;
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    // SAFETY: valid feature query struct.
    let asked = unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS5,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    };
    let tier = if asked.is_ok() {
        options.RaytracingTier.0
    } else {
        0
    };
    TIER.store(tier as u64, Ordering::Relaxed);
    tracing::info!(
        tier = format_args!("{}.{}", tier / 10, tier % 10),
        "host ray tracing: the device's ray-tracing tier"
    );
    if tier < D3D12_RAYTRACING_TIER_1_1.0 {
        tracing::warn!(
            "host ray tracing: needs tier 1.1 (inline ray queries, the tier-1.1 vertex formats)"
        );
        return None;
    }
    let device = host.device.cast::<ID3D12Device5>().ok()?;
    let decode = pass(&host.device, "packed indices", DECODE, &DECODE_ROOT)?;
    let positions = pass(&host.device, "quantised positions", POSITIONS, &DECODE_ROOT)?;
    let size = pool_bytes();
    let Some(copies) = make_copies(&host.device, size) else {
        tracing::warn!(
            mb = size >> 20,
            "host ray tracing: the positions' pool or passes could not be made"
        );
        return None;
    };
    tracing::info!(
        mb = size >> 20,
        "host ray tracing: on, the triangles' positions are copied into a pool"
    );
    let dwords = COUNTS_DWORDS;
    let (counts, data) =
        host.shared_buffer(crate::Graphics::HostMemory::Pool::RayTracing, u64::from(dwords) << 2)?;
    crate::Graphics::Host::name(&counts, || "host ray tracing counts".into());
    // SAFETY: fresh mapping sized for `dwords * 4` bytes.
    unsafe { std::ptr::write_bytes(data, 0, (dwords as usize) << 2) };
    let empty = make_empty(host, &device)?;
    Some(Ready {
        device,
        decode,
        positions,
        empty,
        counts,
        copies,
    })
}

pub(in crate::Graphics::Lighting::RayTracing) fn make_copies(
    device: &ID3D12Device,
    size: u64,
) -> Option<Copies> {
    let triangles = pass(device, "triangle positions", TRIANGLES, &TRIANGLES_ROOT)?;
    let copy = pass(device, "copies of positions", COPY, &COPY_ROOT)?;
    let instances = pass(
        device,
        "instances with their copies",
        INSTANCES,
        &INSTANCES_ROOT,
    )?;
    const WHAT: &str = "ray tracing positions' pool";
    let sparse = Sparse::new(
        size,
        POOL_CHUNK,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        Class::Positions,
    );
    let (pool, effective_size) = match &sparse {
        Some(s) => {
            crate::Graphics::Host::note_buffer(WHAT, s.resource(), size);
            (s.resource().clone(), size)
        }
        None => {
            crate::Graphics::Sparse::whole(Class::Positions);
            let small_vram = crate::Graphics::Host::host()
                .and_then(|h| h.dedicated_vram_mb())
                .is_some_and(|mb| mb <= 8192);
            let fallback_size = if small_vram {
                size.min(256 << 20)
            } else {
                size
            };
            (
                buffer(fallback_size, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, WHAT)?,
                fallback_size,
            )
        }
    };
    crate::Graphics::Host::name(&pool, || "host ray tracing: the positions' pool".into());
    // SAFETY: live D3D12 buffer.
    let gpu = unsafe { pool.GetGPUVirtualAddress() };
    *ranges() = Some(Pool::new(effective_size, sparse));
    Some(Copies {
        _pool: pool,
        gpu,
        triangles,
        copy,
        instances,
    })
}

pub(in crate::Graphics::Lighting::RayTracing) const COUNT_DWORDS: u32 =
    crate::ShaderIr::Emit::Sites::SAMPLES_AT + crate::ShaderIr::Emit::Sites::SAMPLES;
pub(crate) const POSITION_COUNTS_AT: u32 = 34000 / 4;
pub(in crate::Graphics::Lighting::RayTracing) const POSITION_COUNTS: u32 = 16;

const _: () = assert!(COUNT_DWORDS <= POSITION_COUNTS_AT);

pub(in crate::Graphics::Lighting::RayTracing) const COUNTS_DWORDS: u32 =
    POSITION_COUNTS_AT + POSITION_COUNTS;

pub(crate) struct Range {
    pub(in crate::Graphics::Lighting::RayTracing) at: u64,
    pub(in crate::Graphics::Lighting::RayTracing) len: u64,
    pub(in crate::Graphics::Lighting::RayTracing) triangles: u64,
    pub(in crate::Graphics::Lighting::RayTracing) array: bool,
    pub(in crate::Graphics::Lighting::RayTracing) span: Option<Span>,
}

impl Drop for Range {
    #[inline]
    fn drop(&mut self) {
        if let Some(p) = ranges().as_mut() {
            p.give(self);
        }
    }
}

pub(in crate::Graphics::Lighting::RayTracing) struct Runs(
    pub(in crate::Graphics::Lighting::RayTracing) BTreeMap<u64, u64>,
);

impl Runs {
    pub(in crate::Graphics::Lighting::RayTracing) fn new(len: u64) -> Runs {
        Runs(BTreeMap::from([(0, len)]))
    }

    #[inline]
    pub(in crate::Graphics::Lighting::RayTracing) fn take(&mut self, len: u64) -> Option<u64> {
        let (&at, &free) = self.0.iter().find(|e| *e.1 >= len)?;
        self.0.remove(&at);
        if free > len {
            self.0.insert(at + len, free - len);
        }
        Some(at)
    }

    #[inline]
    pub(in crate::Graphics::Lighting::RayTracing) fn give(&mut self, at: u64, len: u64) {
        let (mut from, mut n) = (at, len);
        if let Some((&before, &l)) = self.0.range(..at).next_back()
            && before + l == at
        {
            self.0.remove(&before);
            from = before;
            n += l;
        }
        if let Some(l) = self.0.remove(&(at + len)) {
            n += l;
        }
        self.0.insert(from, n);
    }
}

#[allow(dead_code)]
pub(in crate::Graphics::Lighting::RayTracing) struct Pool {
    pub(in crate::Graphics::Lighting::RayTracing) size: u64,
    pub(in crate::Graphics::Lighting::RayTracing) sparse: Option<Arc<Sparse>>,
    pub(in crate::Graphics::Lighting::RayTracing) free: Runs,
    pub(in crate::Graphics::Lighting::RayTracing) used: u64,
    pub(in crate::Graphics::Lighting::RayTracing) most: u64,
    pub(in crate::Graphics::Lighting::RayTracing) copies: u64,
    pub(in crate::Graphics::Lighting::RayTracing) copy_bytes: u64,
    pub(in crate::Graphics::Lighting::RayTracing) triangles: u64,
    pub(in crate::Graphics::Lighting::RayTracing) arrays: u64,
    pub(in crate::Graphics::Lighting::RayTracing) array_bytes: u64,
}

impl Pool {
    pub(in crate::Graphics::Lighting::RayTracing) fn new(
        size: u64,
        sparse: Option<Arc<Sparse>>,
    ) -> Pool {
        Pool {
            size,
            sparse,
            free: Runs::new(size),
            used: 0,
            most: 0,
            copies: 0,
            copy_bytes: 0,
            triangles: 0,
            arrays: 0,
            array_bytes: 0,
        }
    }

    #[inline]
    pub(in crate::Graphics::Lighting::RayTracing) fn take(
        &mut self,
        len: u64,
        triangles: u64,
        array: bool,
    ) -> Option<Range> {
        let at = self.free.take(len)?;
        self.used += len;
        self.most = self.most.max(self.used);
        if array {
            self.arrays += 1;
            self.array_bytes += len;
        } else {
            self.copies += 1;
            self.copy_bytes += len;
            self.triangles += triangles;
        }
        Some(Range {
            at,
            len,
            triangles,
            array,
            span: None,
        })
    }

    #[inline]
    pub(in crate::Graphics::Lighting::RayTracing) fn give(&mut self, r: &Range) {
        self.free.give(r.at, r.len);
        self.used -= r.len;
        if r.array {
            self.arrays -= 1;
            self.array_bytes -= r.len;
        } else {
            self.copies -= 1;
            self.copy_bytes -= r.len;
            self.triangles -= r.triangles;
        }
    }
}

pub(in crate::Graphics::Lighting::RayTracing) static POOL: Mutex<Option<Pool>> = Mutex::new(None);

#[inline(always)]
pub(in crate::Graphics::Lighting::RayTracing) fn ranges() -> std::sync::MutexGuard<'static, Option<Pool>>
{
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

#[inline]
pub(in crate::Graphics::Lighting::RayTracing) fn allocate(
    len: u64,
    triangles: u64,
    array: bool,
) -> Option<Arc<Range>> {
    let len = len.max(16).next_multiple_of(16);
    let (taken, sparse) = {
        let mut p = ranges();
        let p = p.as_mut()?;
        (p.take(len, triangles, array), p.sparse.clone())
    };

    let r = taken.and_then(|mut r| {
        if let Some(s) = &sparse {
            r.span = Some(s.span(r.at, r.len)?);
        }
        Some(Arc::new(r))
    });
    if r.is_none() {
        POS[if array { X_ARRAYS_REFUSED } else { X_REFUSED }].fetch_add(1, Ordering::Relaxed);
    }
    r
}

#[inline(always)]
pub(in crate::Graphics::Lighting::RayTracing) fn triangles_of(
    d: &D3D12_RAYTRACING_GEOMETRY_DESC,
) -> u32 {
    // SAFETY: triangle geometry union member.
    let t = unsafe { d.Anonymous.Triangles };
    if t.VertexCount == 0 || t.VertexBuffer.StartAddress == 0 {
        0
    } else if t.IndexFormat == DXGI_FORMAT_UNKNOWN {
        t.VertexCount / 3
    } else {
        t.IndexCount / 3
    }
}

#[inline]
pub(in crate::Graphics::Lighting::RayTracing) fn copy_len(
    geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC],
) -> (u64, u64) {
    let triangles: u64 = geometries.iter().map(|g| u64::from(triangles_of(g))).sum();
    (
        ((geometries.len() as u64 + 2) << 2) + 36 * triangles,
        triangles,
    )
}

pub(in crate::Graphics::Lighting::RayTracing) const X_WRITTEN: usize = 0;
pub(in crate::Graphics::Lighting::RayTracing) const X_IN_PLACE: usize = 1;
pub(in crate::Graphics::Lighting::RayTracing) const X_TRIANGLES: usize = 2;
pub(in crate::Graphics::Lighting::RayTracing) const X_REFUSED: usize = 3;
pub(in crate::Graphics::Lighting::RayTracing) const X_COPIED: usize = 4;
pub(in crate::Graphics::Lighting::RayTracing) const X_ARRAYS: usize = 5;
pub(in crate::Graphics::Lighting::RayTracing) const X_ARRAYS_REFUSED: usize = 6;
pub(in crate::Graphics::Lighting::RayTracing) const X_ARRAYS_MOVED: usize = 9;

pub(in crate::Graphics::Lighting::RayTracing) static POS: [AtomicU64; 10] =
    [const { AtomicU64::new(0) }; 10];

pub(in crate::Graphics::Lighting::RayTracing) fn make_empty(
    host: &'static crate::Graphics::Host::Host,
    device: &ID3D12Device5,
) -> Option<ID3D12Resource> {
    let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        ..Default::default()
    };
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: plain prebuild query with empty inputs.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
    let structure = buffer(
        info.ResultDataMaxSizeInBytes,
        D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        "ray tracing structure",
    )?;
    let scratch = buffer(
        info.ScratchDataSizeInBytes.max(256),
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        "ray tracing scratch",
    )?;
    crate::Graphics::Host::name(&structure, || {
        "host ray tracing: the empty top level".into()
    });
    let list = host.new_list().ok()?;
    let l4 = list.list.cast::<ID3D12GraphicsCommandList4>().ok()?;
    // SAFETY: open command list and live buffers.
    unsafe {
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: structure.GetGPUVirtualAddress(),
            Inputs: inputs,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        l4.BuildRaytracingAccelerationStructure(&desc, None);
    }
    list.keep(&scratch);
    list.close();
    host.execute(&[&list]);
    Some(structure)
}

#[track_caller]
pub(in crate::Graphics::Lighting::RayTracing) fn buffer(
    size: u64,
    state: D3D12_RESOURCE_STATES,
    what: &'static str,
) -> Option<ID3D12Resource> {
    let host = host()?;
    let aligned = size.max(256).next_multiple_of(256);

    if let Some(made) = crate::Graphics::Heaps::buffer(
        &host.device,
        crate::Graphics::Heaps::Kind::Card,
        crate::Graphics::HostMemory::Pool::RayTracing,
        aligned,
        state,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    ) {
        crate::Graphics::Host::note_buffer(what, &made, size);
        return Some(made);
    }
    crate::Graphics::Made::at(what, size);
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: aligned,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain committed buffer creation.
    let r = unsafe {
        host.device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            None,
            &mut made,
        )
    };
    match r {
        Ok(()) => made.inspect(|b| {
            crate::Graphics::HostMemory::committed(
                crate::Graphics::HostMemory::Pool::RayTracing,
                &heap,
                b,
            );
            crate::Graphics::Host::note_buffer(what, b, size);
        }),
        Err(e) => {
            C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
            tracing::warn!(error = %e, size, "host ray tracing: no buffer");
            None
        }
    }
}

pub(in crate::Graphics::Lighting::RayTracing) static TIER: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Lighting::RayTracing) const C_BUILDS: usize = 0;
pub(in crate::Graphics::Lighting::RayTracing) const C_UPDATES: usize = 1;
pub(in crate::Graphics::Lighting::RayTracing) const C_REHYDRATES: usize = 2;
pub(in crate::Graphics::Lighting::RayTracing) const C_COPIES: usize = 3;
pub(in crate::Graphics::Lighting::RayTracing) const C_UPDATE_WITHOUT: usize = 4;
pub(in crate::Graphics::Lighting::RayTracing) const C_TOPS: usize = 5;
pub(in crate::Graphics::Lighting::RayTracing) const C_FREED: usize = 6;
pub(in crate::Graphics::Lighting::RayTracing) const C_FREED_OTHER: usize = 7;
pub(in crate::Graphics::Lighting::RayTracing) const C_COPY_WITHOUT: usize = 8;
pub(in crate::Graphics::Lighting::RayTracing) const C_NO_MEMORY: usize = 9;
pub(in crate::Graphics::Lighting::RayTracing) const C_NO_LIST: usize = 10;
pub(in crate::Graphics::Lighting::RayTracing) const C_IN_PLACE: usize = 11;
pub(in crate::Graphics::Lighting::RayTracing) const C_DECODED: usize = 12;
pub(in crate::Graphics::Lighting::RayTracing) const C_POSITIONS: usize = 13;
pub(in crate::Graphics::Lighting::RayTracing) const C_POSITION_VERTICES: usize = 14;
pub(in crate::Graphics::Lighting::RayTracing) const C_CALL_BUILDS: usize = 15;
pub(in crate::Graphics::Lighting::RayTracing) const C_CALL_REHYDRATES: usize = 16;
pub(in crate::Graphics::Lighting::RayTracing) const C_CALL_COPIES: usize = 17;
pub(in crate::Graphics::Lighting::RayTracing) const C_COMPACTED: usize = 18;
pub(in crate::Graphics::Lighting::RayTracing) const C_COMPACTED_FROM: usize = 19;
pub(in crate::Graphics::Lighting::RayTracing) const C_COMPACTED_TO: usize = 20;
pub(in crate::Graphics::Lighting::RayTracing) const C_COMPACT_UNFLAGGED: usize = 21;
pub(in crate::Graphics::Lighting::RayTracing) const C_COMPACT_UNREAD: usize = 22;
pub(in crate::Graphics::Lighting::RayTracing) const C_COPY_OTHER_MODE: usize = 23;
pub(in crate::Graphics::Lighting::RayTracing) const C_POST_ASKED: usize = 24;
pub(in crate::Graphics::Lighting::RayTracing) const C_POST_GIVEN: usize = 25;
pub(in crate::Graphics::Lighting::RayTracing) const C_POST_UNFLAGGED: usize = 26;
pub(in crate::Graphics::Lighting::RayTracing) const C_POST_NO_COPY: usize = 27;
pub(in crate::Graphics::Lighting::RayTracing) const C_POST_OTHER_TYPE: usize = 28;
pub(in crate::Graphics::Lighting::RayTracing) const C_POST_NO_BUFFER: usize = 29;
pub(in crate::Graphics::Lighting::RayTracing) const C_TRANSFORMS: usize = 30;
pub(in crate::Graphics::Lighting::RayTracing) const C_PREBUILD_BOTTOM: usize = 31;
pub(in crate::Graphics::Lighting::RayTracing) const C_PREBUILD_TOP: usize = 32;
pub(in crate::Graphics::Lighting::RayTracing) const C_PREBUILD_CONSOLE: usize = 33;
pub(in crate::Graphics::Lighting::RayTracing) const C_PREBUILD_STREAM: usize = 34;
pub(in crate::Graphics::Lighting::RayTracing) const C_ENDED_WITH_MEMORY: usize = 35;
pub(in crate::Graphics::Lighting::RayTracing) const C_ENDED_UNLEASED: usize = 36;
pub(in crate::Graphics::Lighting::RayTracing) const C_REHYDRATE_OVER: usize = 37;
pub(in crate::Graphics::Lighting::RayTracing) const C_SLABS_MADE: usize = 39;
pub(in crate::Graphics::Lighting::RayTracing) const C_SLABS_RELEASED: usize = 40;
pub(in crate::Graphics::Lighting::RayTracing) const C_BLOCKS_MADE: usize = 41;
pub(in crate::Graphics::Lighting::RayTracing) const C_BLOCKS_RELEASED: usize = 42;
pub(in crate::Graphics::Lighting::RayTracing) const C_BLOCKS_TITLE: usize = 43;
pub(in crate::Graphics::Lighting::RayTracing) const C_LARGER: usize = 44;
pub(in crate::Graphics::Lighting::RayTracing) const C_UNPLACED: usize = 45;
pub(in crate::Graphics::Lighting::RayTracing) const C_FREED_NEITHER: usize = 46;
pub(in crate::Graphics::Lighting::RayTracing) const C_ASIDE: usize = 47;
pub(in crate::Graphics::Lighting::RayTracing) const C_SCRATCH_NONE: usize = 48;
pub(in crate::Graphics::Lighting::RayTracing) const C_SCRATCH_NOT_OWNED: usize = 49;
pub(in crate::Graphics::Lighting::RayTracing) const C_SCRATCH_SHORT: usize = 50;
pub(in crate::Graphics::Lighting::RayTracing) const C_SCRATCH_UNALIGNED: usize = 51;
pub(in crate::Graphics::Lighting::RayTracing) const C_UPDATE_RESIZED: usize = 52;
pub(in crate::Graphics::Lighting::RayTracing) const C_REFUSED: usize = 53;

pub(in crate::Graphics::Lighting::RayTracing) static MET_AT_OPEN: AtomicU64 = AtomicU64::new(0);
pub(in crate::Graphics::Lighting::RayTracing) const C_PREBUILD_ZERO: usize =
    C_REFUSED + Refusal::ALL.len();
pub(in crate::Graphics::Lighting::RayTracing) static C: [AtomicU64;
    C_PREBUILD_ZERO + Refusal::ALL.len()] =
    [const { AtomicU64::new(0) }; C_PREBUILD_ZERO + Refusal::ALL.len()];

pub(in crate::Graphics::Lighting::RayTracing) const P_BOUND_HOST: usize = 0;
pub(in crate::Graphics::Lighting::RayTracing) const P_BOUND_EMPTY: usize = 1;
pub(in crate::Graphics::Lighting::RayTracing) const P_DROPPED: usize = 2;
pub(in crate::Graphics::Lighting::RayTracing) const P_WALKS_BOUND: usize = 3;

pub(in crate::Graphics::Lighting::RayTracing) static P: [[AtomicU64; 4];
    crate::ShaderIr::Emit::Sites::PROGRAMS] =
    [const { [const { AtomicU64::new(0) }; 4] }; crate::ShaderIr::Emit::Sites::PROGRAMS];

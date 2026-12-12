use super::*;

pub(in crate::Graphics::MemoryManagement::Sparse) const TILE: u64 = D3D12_TILED_RESOURCE_TILE_SIZE_IN_BYTES as u64;

pub(in crate::Graphics::MemoryManagement::Sparse) fn resolve_idle_us(
    env_raw: Option<&str>,
    vram_mb: Option<u64>,
    usage_and_budget: Option<(u64, u64)>,
) -> u64 {
    if let Some(ms) = env_raw.and_then(|s| s.trim().parse::<u64>().ok()) {
        return ms.min(3_600_000) * 1_000;
    }
    let gib = vram_mb.map_or(0, |mb| (mb + 512) / 1024);
    match gib {
        0..=10 => match usage_and_budget {
            Some((used, budget)) if budget > 0 => {
                if u128::from(used) * 10 < u128::from(budget) * 9 {
                    6_000_000
                } else {
                    2_000_000
                }
            }
            _ => 5_000_000,
        },
        11..=14 => 15_000_000,
        15..=20 => 60_000_000,
        _ => 300_000_000,
    }
}

pub(in crate::Graphics::MemoryManagement::Sparse) fn resolve_max_unmaps_per_submit(vram_mb: Option<u64>) -> usize {
    let gib = vram_mb.map_or(0, |mb| (mb + 512) / 1024);
    match gib {
        0..=10 => 4,
        11..=14 => 6,
        _ => 8,
    }
}

pub(in crate::Graphics::MemoryManagement::Sparse) struct IdleConfig {
    pub(in crate::Graphics::MemoryManagement::Sparse) env_override_us: Option<u64>,
    pub(in crate::Graphics::MemoryManagement::Sparse) vram_mb: Option<u64>,
    pub(in crate::Graphics::MemoryManagement::Sparse) max_unmaps: usize,
}

pub(in crate::Graphics::MemoryManagement::Sparse) fn idle_config(host: &crate::Graphics::Host::Host) -> &'static IdleConfig {
    static CONFIG: OnceLock<IdleConfig> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let env = Ok::<String, std::env::VarError>("1000".to_owned())
            .or_else(|_| Ok::<String, std::env::VarError>("1000".to_owned()))
            .ok();
        let env_override_us = env
            .as_deref()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|ms| ms.min(3_600_000) * 1_000);
        let dedicated = host.dedicated_vram_mb();
        let figures = crate::Graphics::CardMemory::figures();
        let vram_mb = match (dedicated, figures) {
            (Some(d), Some(f)) if f.budget < f.system => Some(d.min(f.budget >> 20)),
            (Some(d), _) => Some(d),
            (None, Some(f)) if f.budget > 0 => Some(f.budget >> 20),
            _ => None,
        };
        let max_unmaps = resolve_max_unmaps_per_submit(vram_mb);
        let initial_us = resolve_idle_us(
            env.as_deref(),
            vram_mb,
            figures.map(|f| (f.used, f.budget)),
        );
        tracing::info!(
            idle_s = format_args!("{:.1}", initial_us as f64 / 1_000_000.0),
            max_unmaps,
            vram_mb = vram_mb.unwrap_or(0),
            override_env = env_override_us.is_some(),
            "sparse buffers: idle tile-unmap timeout and per-submit unmap cap configured"
        );
        IdleConfig {
            env_override_us,
            vram_mb,
            max_unmaps,
        }
    })
}

pub(in crate::Graphics::MemoryManagement::Sparse) fn idle_us(host: &crate::Graphics::Host::Host) -> u64 {
    let cfg = idle_config(host);
    if let Some(us) = cfg.env_override_us {
        return us;
    }
    let gib = cfg.vram_mb.map_or(0, |mb| (mb + 512) / 1024);
    let usage_and_budget = if gib <= 10 {
        crate::Graphics::CardMemory::figures().map(|f| (f.used, f.budget))
    } else {
        None
    };
    resolve_idle_us(None, cfg.vram_mb, usage_and_budget)
}

pub(in crate::Graphics::MemoryManagement::Sparse) fn max_unmaps_per_submit(host: &crate::Graphics::Host::Host) -> usize {
    idle_config(host).max_unmaps
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    Positions = 0,

    Structures = 1,

    Geometry = 2,
}

pub(in crate::Graphics::MemoryManagement::Sparse) const CLASSES: usize = 3;

impl Class {
    pub(in crate::Graphics::MemoryManagement::Sparse) fn pool(self) -> crate::Graphics::HostMemory::Pool {
        match self {
            Class::Positions | Class::Structures => crate::Graphics::HostMemory::Pool::RayTracing,
            Class::Geometry => crate::Graphics::HostMemory::Pool::Geometry,
        }
    }

    pub(in crate::Graphics::MemoryManagement::Sparse) fn tier(self) -> i32 {
        match self {
            Class::Positions | Class::Structures => D3D12_TILED_RESOURCES_TIER_1.0,
            Class::Geometry => D3D12_TILED_RESOURCES_TIER_2.0,
        }
    }
}

pub(crate) struct Sparse {
    pub(in crate::Graphics::MemoryManagement::Sparse) id: u64,
    pub(in crate::Graphics::MemoryManagement::Sparse) resource: ID3D12Resource,
    pub(in crate::Graphics::MemoryManagement::Sparse) width: u64,

    pub(in crate::Graphics::MemoryManagement::Sparse) chunk: u64,
    pub(in crate::Graphics::MemoryManagement::Sparse) class: Class,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Sparse {}

// SAFETY: as above.
unsafe impl Sync for Sparse {}

pub(crate) struct Span {
    pub(in crate::Graphics::MemoryManagement::Sparse) sparse: Arc<Sparse>,
    pub(in crate::Graphics::MemoryManagement::Sparse) first: u32,
    pub(in crate::Graphics::MemoryManagement::Sparse) last: u32,
}

pub(in crate::Graphics::MemoryManagement::Sparse) struct Chunk {
    pub(in crate::Graphics::MemoryManagement::Sparse) users: u32,
    pub(in crate::Graphics::MemoryManagement::Sparse) tiles: crate::Graphics::Heaps::Tiles,
    pub(in crate::Graphics::MemoryManagement::Sparse) mapped: bool,
    pub(in crate::Graphics::MemoryManagement::Sparse) idle_at: Option<u64>,
}

pub(in crate::Graphics::MemoryManagement::Sparse) struct Entry {
    pub(in crate::Graphics::MemoryManagement::Sparse) resource: ID3D12Resource,
    pub(in crate::Graphics::MemoryManagement::Sparse) chunk: u64,
    pub(in crate::Graphics::MemoryManagement::Sparse) width: u64,
    pub(in crate::Graphics::MemoryManagement::Sparse) class: Class,
    pub(in crate::Graphics::MemoryManagement::Sparse) chunks: BTreeMap<u32, Chunk>,
    pub(in crate::Graphics::MemoryManagement::Sparse) dead: bool,
}

pub(in crate::Graphics::MemoryManagement::Sparse) struct Registry {
    pub(in crate::Graphics::MemoryManagement::Sparse) buffers: BTreeMap<u64, Entry>,
    pub(in crate::Graphics::MemoryManagement::Sparse) next: u64,
    pub(in crate::Graphics::MemoryManagement::Sparse) to_map: BTreeSet<(u64, u32)>,
    pub(in crate::Graphics::MemoryManagement::Sparse) idle: VecDeque<(u64, u64, u32)>,
    pub(in crate::Graphics::MemoryManagement::Sparse) dead: Vec<u64>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Registry {}

pub(in crate::Graphics::MemoryManagement::Sparse) static SPARSE: Mutex<Registry> = Mutex::new(Registry {
    buffers: BTreeMap::new(),
    next: 0,
    to_map: BTreeSet::new(),
    idle: VecDeque::new(),
    dead: Vec::new(),
});

pub(in crate::Graphics::MemoryManagement::Sparse) fn registry() -> std::sync::MutexGuard<'static, Registry> {
    SPARSE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::MemoryManagement::Sparse) static PENDING: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::MemoryManagement::Sparse) static TIER: AtomicI32 = AtomicI32::new(-1);

pub(in crate::Graphics::MemoryManagement::Sparse) static BUFFERS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

pub(in crate::Graphics::MemoryManagement::Sparse) static RESERVED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

pub(in crate::Graphics::MemoryManagement::Sparse) static HELD: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

pub(in crate::Graphics::MemoryManagement::Sparse) static MAPPED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

pub(in crate::Graphics::MemoryManagement::Sparse) static WHOLE: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

pub(in crate::Graphics::MemoryManagement::Sparse) static REFUSED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

pub(in crate::Graphics::MemoryManagement::Sparse) static MAPS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

pub(in crate::Graphics::MemoryManagement::Sparse) static UNMAPS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

pub(in crate::Graphics::MemoryManagement::Sparse) fn tier(device: &ID3D12Device) -> i32 {
    let known = TIER.load(Ordering::Relaxed);
    if known >= 0 {
        return known;
    }
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    };
    let mut tier = if asked.is_ok() {
        options.TiledResourcesTier.0
    } else {
        0
    };

    if tier >= D3D12_TILED_RESOURCES_TIER_1.0 && None::<std::ffi::OsString>.is_some() {
        tracing::info!(
            tier,
            "rt whole: ray tracing's structure memory and positions' pool are made whole although the host \
             device has tiled resources"
        );
        tier = 0;
        TIER.store(tier, Ordering::Relaxed);
        return tier;
    }
    TIER.store(tier, Ordering::Relaxed);
    if tier < D3D12_TILED_RESOURCES_TIER_1.0 {
        tracing::warn!(
            tier,
            "no tiled resources on the host device: ray tracing's structure memory and positions' pool and the buffers of \
             streamed geometry are made whole"
        );
    } else {
        tracing::info!(
            tier,
            "tiled resources on the host device: ray tracing's structure memory and positions' pool are reserved buffers, \
             mapped where they are used; the buffers of streamed geometry too from tier 2"
        );
    }
    tier
}

pub(crate) fn whole(class: Class) {
    WHOLE[class as usize].fetch_add(1, Ordering::Relaxed);
}

impl Sparse {
    pub(crate) fn new(
        size: u64,
        chunk: u64,
        state: D3D12_RESOURCE_STATES,
        class: Class,
    ) -> Option<Arc<Sparse>> {
        let host = crate::Graphics::Host::host()?;
        if tier(&host.device) < class.tier() || chunk == 0 || !chunk.is_multiple_of(TILE) {
            return None;
        }
        let width = size.max(1).next_multiple_of(chunk);
        if width / chunk > u64::from(u32::MAX) {
            return None;
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: width,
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
        // SAFETY: plain creation of a buffer.
        let r = unsafe {
            host.device
                .CreateReservedResource(&desc, state, None, &mut made)
        };
        let Some(resource) = r.as_ref().ok().and(made) else {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(error = ?r.err(), size, "a reserved buffer could not be made: made whole instead (said once)");
            });
            return None;
        };
        let id = {
            let mut r = registry();
            let id = r.next;
            r.next += 1;
            r.buffers.insert(
                id,
                Entry {
                    resource: resource.clone(),
                    chunk,
                    width,
                    class,
                    chunks: BTreeMap::new(),
                    dead: false,
                },
            );
            id
        };
        BUFFERS[class as usize].fetch_add(1, Ordering::Relaxed);
        RESERVED[class as usize].fetch_add(width, Ordering::Relaxed);
        Some(Arc::new(Sparse {
            id,
            resource,
            width,
            chunk,
            class,
        }))
    }

    pub(crate) fn resource(&self) -> &ID3D12Resource {
        &self.resource
    }

    pub(crate) fn span(self: &Arc<Self>, at: u64, len: u64) -> Option<Span> {
        if at >= self.width {
            return None;
        }
        let end = (at + len.max(1)).min(self.width);
        let (first, last) = ((at / self.chunk) as u32, ((end - 1) / self.chunk) as u32);
        let host = crate::Graphics::Host::host()?;
        let mut r = registry();
        let Registry {
            buffers, to_map, ..
        } = &mut *r;
        let entry = buffers.get_mut(&self.id)?;
        for c in first..=last {
            if let Some(k) = entry.chunks.get_mut(&c) {
                k.users += 1;
                k.idle_at = None;
                continue;
            }
            match crate::Graphics::Heaps::tiles(
                &host.device,
                crate::Graphics::Heaps::Kind::Card,
                self.class.pool(),
                self.chunk,
            ) {
                Some(tiles) => {
                    entry.chunks.insert(
                        c,
                        Chunk {
                            users: 1,
                            tiles,
                            mapped: false,
                            idle_at: None,
                        },
                    );
                    to_map.insert((self.id, c));
                    HELD[self.class as usize].fetch_add(self.chunk, Ordering::Relaxed);
                }
                None => {
                    if c > first {
                        release(&mut r, self.id, first, c - 1);
                    }
                    REFUSED[self.class as usize].fetch_add(1, Ordering::Relaxed);
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| {
                        tracing::warn!(
                            bytes = self.chunk,
                            "no heap memory for a chunk of a reserved buffer: what would use it is refused (said once, \
                             counted)"
                        );
                    });
                    return None;
                }
            }
        }
        if !r.to_map.is_empty() {
            PENDING.store(true, Ordering::Release);
        }
        Some(Span {
            sparse: self.clone(),
            first,
            last,
        })
    }
}

impl Drop for Sparse {
    fn drop(&mut self) {
        let ended = {
            let mut r = registry();
            let Some(entry) = r.buffers.get_mut(&self.id) else {
                return;
            };
            let before = entry.chunks.len() as u64;
            entry.chunks.retain(|_, k| k.mapped);
            let freed = before - entry.chunks.len() as u64;
            HELD[self.class as usize].fetch_sub(freed * self.chunk, Ordering::Relaxed);
            if entry.chunks.is_empty() {
                RESERVED[self.class as usize].fetch_sub(self.width, Ordering::Relaxed);
                BUFFERS[self.class as usize].fetch_sub(1, Ordering::Relaxed);
                r.buffers.remove(&self.id).map(|e| e.resource)
            } else {
                entry.dead = true;
                r.dead.push(self.id);
                PENDING.store(true, Ordering::Release);
                None
            }
        };

        if let Some(resource) = ended {
            crate::Graphics::Host::retire(resource);
        }
    }
}

impl Span {
    pub(crate) fn chunks(&self) -> (u64, u32, u32) {
        (self.sparse.id, self.first, self.last)
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        release(&mut registry(), self.sparse.id, self.first, self.last);
    }
}

pub(in crate::Graphics::MemoryManagement::Sparse) fn release(r: &mut Registry, id: u64, first: u32, last: u32) {
    let Registry {
        buffers,
        to_map,
        idle,
        ..
    } = r;
    let Some(entry) = buffers.get_mut(&id) else {
        return;
    };
    let now = crate::Graphics::Host::now_us();
    for c in first..=last {
        let Some(k) = entry.chunks.get_mut(&c) else {
            continue;
        };
        k.users = k.users.saturating_sub(1);
        if k.users > 0 {
            continue;
        }
        if k.mapped {
            k.idle_at = Some(now);
            idle.push_back((now, id, c));
            PENDING.store(true, Ordering::Release);
        } else {
            entry.chunks.remove(&c);
            to_map.remove(&(id, c));
            HELD[entry.class as usize].fetch_sub(entry.chunk, Ordering::Relaxed);
        }
    }
}

pub(in crate::Graphics::MemoryManagement::Sparse) struct Op {
    pub(in crate::Graphics::MemoryManagement::Sparse) resource: ID3D12Resource,
    pub(in crate::Graphics::MemoryManagement::Sparse) tile: u32,
    pub(in crate::Graphics::MemoryManagement::Sparse) tiles: u32,
    pub(in crate::Graphics::MemoryManagement::Sparse) heap: Option<(ID3D12Heap, u32)>,
}

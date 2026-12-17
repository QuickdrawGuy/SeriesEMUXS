use super::*;

pub(in crate::Graphics::Lighting::RayTracing) fn count(hash: &str, what: usize) {
    if let Some(k) = u64::from_str_radix(hash, 16)
        .ok()
        .and_then(crate::ShaderIr::Emit::Sites::program)
    {
        P[k][what].fetch_add(1, Ordering::Relaxed);
        return;
    }
}

pub(in crate::Graphics::Lighting::RayTracing) static SCRATCH_MOST: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::Graphics::Lighting::RayTracing) enum Refusal {
    VertexFormat,
    IndexFormat,

    Alignment,

    NoCopy,
    Procedural,

    Layout,

    Unreadable,

    Header,
}

impl Refusal {
    pub(in crate::Graphics::Lighting::RayTracing) const ALL: [Refusal; 8] = [
        Refusal::VertexFormat,
        Refusal::IndexFormat,
        Refusal::Alignment,
        Refusal::NoCopy,
        Refusal::Procedural,
        Refusal::Layout,
        Refusal::Unreadable,
        Refusal::Header,
    ];


    pub(in crate::Graphics::Lighting::RayTracing) fn index(self) -> usize {
        Refusal::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }

    pub(in crate::Graphics::Lighting::RayTracing) fn count(self) {
        C[C_REFUSED + self.index()].fetch_add(1, Ordering::Relaxed);
    }

    pub(in crate::Graphics::Lighting::RayTracing) fn zero(self) {
        C[C_PREBUILD_ZERO + self.index()].fetch_add(1, Ordering::Relaxed);
    }
}

pub(in crate::Graphics::Lighting::RayTracing) struct Structure {
    pub(in crate::Graphics::Lighting::RayTracing) resource: ID3D12Resource,

    pub(in crate::Graphics::Lighting::RayTracing) gpu: u64,

    pub(in crate::Graphics::Lighting::RayTracing) size: u64,

    pub(in crate::Graphics::Lighting::RayTracing) lease: Option<Arc<Lease>>,

    pub(in crate::Graphics::Lighting::RayTracing) span: Option<Arc<Span>>,
    pub(in crate::Graphics::Lighting::RayTracing) top: bool,

    pub(in crate::Graphics::Lighting::RayTracing) updatable: bool,

    pub(in crate::Graphics::Lighting::RayTracing) build_flags: u32,

    pub(in crate::Graphics::Lighting::RayTracing) geom_sig: u64,

    pub(in crate::Graphics::Lighting::RayTracing) holds: Option<Arc<Holds>>,

    pub(in crate::Graphics::Lighting::RayTracing) range: Option<Arc<Range>>,

    pub(in crate::Graphics::Lighting::RayTracing) ranges: Option<Arc<Vec<Arc<Range>>>>,

    pub(in crate::Graphics::Lighting::RayTracing) compactable: bool,

    pub(in crate::Graphics::Lighting::RayTracing) compacted: Option<(Arc<PostBuild>, u32)>,

    pub(in crate::Graphics::Lighting::RayTracing) updated: Option<(Arc<PostBuild>, u32)>,
}

impl Structure {
    pub(in crate::Graphics::Lighting::RayTracing) fn qword(slot: &(Arc<PostBuild>, u32)) -> u64 {
        // SAFETY: the mapping of a buffer of at least `slot + 1` qwords, alive while `post` is;

        unsafe { std::ptr::read_volatile(slot.0.data.cast::<u64>().add(slot.1 as usize)) }
    }

    pub(in crate::Graphics::Lighting::RayTracing) fn compacted_size(&self) -> Option<u64> {
        let n = [&self.updated, &self.compacted]
            .into_iter()
            .flatten()
            .map(Self::qword)
            .find(|&n| n != 0)?;
        (n <= self.size).then_some(n)
    }

    pub(in crate::Graphics::Lighting::RayTracing) fn resized(&self) -> bool {
        let written = |slot: &Option<(Arc<PostBuild>, u32)>| {
            slot.as_ref().map(Self::qword).filter(|&n| n != 0)
        };
        matches!((written(&self.updated), written(&self.compacted)), (Some(update), Some(build)) if update != build)
    }
}

pub(in crate::Graphics::Lighting::RayTracing) struct PostBuild {
    pub(in crate::Graphics::Lighting::RayTracing) resource: ID3D12Resource,
    pub(in crate::Graphics::Lighting::RayTracing) data: *mut u8,
}

// SAFETY: D3D12 objects are free-threaded; `data` is a persistent mapping only read.
unsafe impl Send for PostBuild {}

// SAFETY: as above.
unsafe impl Sync for PostBuild {}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Structure {}

pub(in crate::Graphics::Lighting::RayTracing) static MAP: Mutex<Option<BTreeMap<u64, Structure>>> = Mutex::new(None);

pub(in crate::Graphics::Lighting::RayTracing) static SLOTS: Mutex<BTreeMap<u64, (Arc<PostBuild>, usize)>> = Mutex::new(BTreeMap::new());

pub(crate) fn size_copied(l: &HostList, to: usize, from: usize, len: u64) -> bool {
    if len != 8 || made().is_none() {
        return false;
    }
    let Some((post, at)) = SLOTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(from as u64))
        .cloned()
    else {
        return false;
    };
    l.defer_write(to as *mut u8, crate::Graphics::Queue::Written::Mapped(at), 8);
    l.hold(Box::new(post));
    C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
    true
}

pub(in crate::Graphics::Lighting::RayTracing) fn map() -> std::sync::MutexGuard<'static, Option<BTreeMap<u64, Structure>>> {
    MAP.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Lighting::RayTracing) static BOTTOMS: AtomicU64 = AtomicU64::new(1);

#[allow(clippy::type_complexity)]
pub(in crate::Graphics::Lighting::RayTracing) fn bottom(s: &Structure) -> Option<(u64, usize, usize, Option<(u64, u32, u32)>)> {
    use windows::core::Interface;
    (!s.top).then(|| {
        (
            s.gpu,
            s.resource.as_raw() as usize,
            s.range.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize),
            s.span.as_ref().map(|p| p.chunks()),
        )
    })
}

pub(in crate::Graphics::Lighting::RayTracing) fn put(m: &mut BTreeMap<u64, Structure>, at: u64, s: Structure) {
    let new = bottom(&s);
    let old = m.insert(at, s);
    if new != old.as_ref().and_then(bottom) {
        BOTTOMS.fetch_add(1, Ordering::Relaxed);
    }
}

pub(in crate::Graphics::Lighting::RayTracing) fn gone(m: &mut BTreeMap<u64, Structure>, at: u64) -> Option<Structure> {
    let old = m.remove(&at);
    if old.as_ref().is_some_and(|s| !s.top) {
        BOTTOMS.fetch_add(1, Ordering::Relaxed);
    }
    old
}

pub(in crate::Graphics::Lighting::RayTracing) struct Live {
    pub(in crate::Graphics::Lighting::RayTracing) table: Vec<u64>,
    pub(in crate::Graphics::Lighting::RayTracing) offsets: Vec<u32>,
    pub(in crate::Graphics::Lighting::RayTracing) holds: Arc<Holds>,
    pub(in crate::Graphics::Lighting::RayTracing) ranges: Arc<Vec<Arc<Range>>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Live {}

// SAFETY: as above.
unsafe impl Sync for Live {}

pub(in crate::Graphics::Lighting::RayTracing) static TABLES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Lighting::RayTracing) static LIVE: Mutex<Option<(u64, Arc<Live>)>> = Mutex::new(None);

pub(in crate::Graphics::Lighting::RayTracing) fn live() -> Arc<Live> {
    let mut kept = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    #[allow(clippy::type_complexity)]
    let (at, live): (
        u64,
        Vec<(
            u64,
            u64,
            ID3D12Resource,
            Option<Arc<Range>>,
            Option<Arc<Lease>>,
            Option<Arc<Span>>,
        )>,
    ) = {
        let m = map();
        let at = BOTTOMS.load(Ordering::Relaxed);
        if let Some((made_at, live)) = kept.as_ref()
            && *made_at == at
        {
            return live.clone();
        }
        let live = m
            .as_ref()
            .map(|m| {
                m.iter()
                    .filter(|(_, s)| !s.top)
                    .map(|(&a, s)| {
                        (
                            a,
                            s.gpu,
                            s.resource.clone(),
                            s.range.clone(),
                            s.lease.clone(),
                            s.span.clone(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        (at, live)
    };

    let mut buffers: Vec<ID3D12Resource> = live.iter().map(|e| e.2.clone()).collect();
    buffers.sort_unstable_by_key(|r| r.as_raw() as usize);
    buffers.dedup_by_key(|r| r.as_raw() as usize);
    let leases = live.iter().filter_map(|e| e.4.clone()).collect();
    let spans = live.iter().filter_map(|e| e.5.clone()).collect();
    let live = Arc::new(Live {
        table: live.iter().flat_map(|e| [e.0, e.1]).collect(),
        offsets: live
            .iter()
            .map(|e| e.3.as_ref().map_or(NONE, |r| r.at as u32))
            .collect(),
        ranges: Arc::new(live.iter().filter_map(|e| e.3.clone()).collect()),
        holds: Arc::new(Holds {
            buffers,
            leases,
            spans,
        }),
    });
    TABLES.fetch_add(1, Ordering::Relaxed);
    *kept = Some((at, live.clone()));
    live
}

pub(in crate::Graphics::Lighting::RayTracing) struct Holds {
    #[allow(dead_code)]
    pub(in crate::Graphics::Lighting::RayTracing) buffers: Vec<ID3D12Resource>,
    #[allow(dead_code)]
    pub(in crate::Graphics::Lighting::RayTracing) leases: Vec<Arc<Lease>>,
    #[allow(dead_code)]
    pub(in crate::Graphics::Lighting::RayTracing) spans: Vec<Arc<Span>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Holds {}

// SAFETY: as above.
unsafe impl Sync for Holds {}

pub(in crate::Graphics::Lighting::RayTracing) struct Held(#[allow(dead_code)] pub(in crate::Graphics::Lighting::RayTracing) Arc<Holds>);

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Held {}

pub(in crate::Graphics::Lighting::RayTracing) fn keep_holds(list: &HostList, holds: &Arc<Holds>) {
    if list.first(Arc::as_ptr(holds) as usize) {
        list.hold(Box::new(Held(holds.clone())));
    }
}

pub(in crate::Graphics::Lighting::RayTracing) fn keep_span(list: &HostList, span: &Option<Arc<Span>>) {
    if let Some(span) = span
        && list.first(Arc::as_ptr(span) as usize)
    {
        list.hold(Box::new(span.clone()));
    }
}

pub(in crate::Graphics::Lighting::RayTracing) fn end_at(at: u64) {
    let gone = map().as_mut().and_then(|m| gone(m, at));
    C[if gone.is_some() {
        C_FREED
    } else {
        C_FREED_OTHER
    }]
    .fetch_add(1, Ordering::Relaxed);
    ended(at, gone);
}

pub(in crate::Graphics::Lighting::RayTracing) fn ended(at: u64, gone: Option<Structure>) {
    if let Some(old) = heap_slots().as_mut().and_then(|s| s.built.remove(&at)) {
        crate::Graphics::Host::retire(old);
    }
    drop(gone);
}

pub(crate) fn released(at: usize, len: usize) {
    if made().is_none() || len == 0 {
        return;
    }
    let (from, to) = (at as u64, at as u64 + len as u64);
    let ended_here: Vec<(u64, Structure)> = {
        let mut m = map();
        let Some(m) = m.as_mut() else { return };
        let names: Vec<u64> = m.range(from..to).map(|(&a, _)| a).collect();
        names
            .into_iter()
            .filter_map(|a| gone(m, a).map(|s| (a, s)))
            .collect()
    };
    for (name, s) in ended_here {
        C[C_ENDED_WITH_MEMORY].fetch_add(1, Ordering::Relaxed);
        if s.lease.is_none() {
            C[C_ENDED_UNLEASED].fetch_add(1, Ordering::Relaxed);
        }
        ended(name, Some(s));
    }
}

pub(crate) fn structure(
    list: &HostList,
    title: Option<u64>,
    hash: &str,
    view: u32,
) -> Option<(u64, u64)> {
    let _ = view;
    let ready = made();
    let Some(ready) = ready else {
        count(hash, P_DROPPED);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "host ray tracing: a program translated with ray queries is dispatched before the host side is ready \
                 (no builder call yet, the builder not hooked, or the tier refused): its dispatches are dropped until it is"
            );
        });
        return None;
    };
    let pool = ready.copies.gpu;
    if let Some(title) = title
        && let Some(s) = map().as_ref().and_then(|m| m.get(&title)).filter(|s| s.top)
    {
        list.keep(&s.resource);
        keep_span(list, &s.span);
        if let Some(holds) = &s.holds {
            keep_holds(list, holds);
        }
        if let Some(r) = &s.ranges {
            list.hold(Box::new(r.clone()));
        }
        let array = match &s.range {
            Some(r) => {
                list.hold(Box::new(r.clone()));
                pool + r.at
            }
            None => pool,
        };
        count(hash, P_BOUND_HOST);
        return Some((s.gpu, array));
    }
    list.keep(&ready.empty);
    count(hash, P_BOUND_EMPTY);
    // SAFETY: a live buffer.
    Some((unsafe { ready.empty.GetGPUVirtualAddress() }, pool))
}

pub(in crate::Graphics::Lighting::RayTracing) const SLAB: u64 = 4 << 20;

pub(in crate::Graphics::Lighting::RayTracing) const SLAB_OWN: u64 = SLAB / 2;

pub(in crate::Graphics::Lighting::RayTracing) struct Slab {
    pub(in crate::Graphics::Lighting::RayTracing) resource: ID3D12Resource,
    pub(in crate::Graphics::Lighting::RayTracing) gpu: u64,
    pub(in crate::Graphics::Lighting::RayTracing) len: u64,
    pub(in crate::Graphics::Lighting::RayTracing) free: Runs,

    pub(in crate::Graphics::Lighting::RayTracing) used: u64,
}

pub(in crate::Graphics::Lighting::RayTracing) struct Slabs {
    pub(in crate::Graphics::Lighting::RayTracing) by_id: BTreeMap<u64, Slab>,
    pub(in crate::Graphics::Lighting::RayTracing) next: u64,

    #[allow(dead_code)]
    pub(in crate::Graphics::Lighting::RayTracing) leases: u64,
    #[allow(dead_code)]
    pub(in crate::Graphics::Lighting::RayTracing) leased: u64,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slabs {}

pub(in crate::Graphics::Lighting::RayTracing) static SLABS: Mutex<Slabs> = Mutex::new(Slabs {
    by_id: BTreeMap::new(),
    next: 0,
    leases: 0,
    leased: 0,
});

pub(in crate::Graphics::Lighting::RayTracing) fn slabs() -> std::sync::MutexGuard<'static, Slabs> {
    SLABS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Lighting::RayTracing) struct Lease {
    pub(in crate::Graphics::Lighting::RayTracing) slab: u64,
    pub(in crate::Graphics::Lighting::RayTracing) at: u64,
    pub(in crate::Graphics::Lighting::RayTracing) len: u64,
    pub(in crate::Graphics::Lighting::RayTracing) resource: ID3D12Resource,

    pub(in crate::Graphics::Lighting::RayTracing) gpu: u64,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Lease {}

impl Lease {
    pub(in crate::Graphics::Lighting::RayTracing) fn take(size: u64) -> Option<Lease> {
        let len = size.max(1).next_multiple_of(256);
        let mut s = slabs();
        let found = if len > SLAB_OWN {
            None
        } else {
            s.by_id
                .iter_mut()
                .find_map(|(&id, b)| b.free.take(len).map(|at| (id, at)))
        };
        let (id, at) = match found {
            Some(f) => f,
            None => {
                let whole = if len > SLAB_OWN { len } else { SLAB };
                let (resource, _) =
                    structure_buffer(whole, "ray tracing prebuilt structures", false)?;
                crate::Graphics::Host::name(&resource, || {
                    "host ray tracing: prebuilt structures".into()
                });
                // SAFETY: a live buffer.
                let gpu = unsafe { resource.GetGPUVirtualAddress() };
                let mut free = Runs::new(whole);
                let at = free.take(len)?;
                let id = s.next;
                s.next += 1;
                s.by_id.insert(
                    id,
                    Slab {
                        resource,
                        gpu,
                        len: whole,
                        free,
                        used: 0,
                    },
                );
                C[C_SLABS_MADE].fetch_add(1, Ordering::Relaxed);
                (id, at)
            }
        };
        let b = s.by_id.get_mut(&id)?;
        b.used += len;
        let (resource, gpu) = (b.resource.clone(), b.gpu + at);
        s.leases += 1;
        s.leased += len;
        Some(Lease {
            slab: id,
            at,
            len,
            resource,
            gpu,
        })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let emptied = {
            let mut s = slabs();
            s.leases -= 1;
            s.leased -= self.len;
            match s.by_id.get_mut(&self.slab) {
                Some(b) => {
                    b.free.give(self.at, self.len);
                    b.used -= self.len;
                    if b.used == 0 {
                        s.by_id.remove(&self.slab)
                    } else {
                        None
                    }
                }
                None => None,
            }
        };
        if let Some(b) = emptied {
            C[C_SLABS_RELEASED].fetch_add(1, Ordering::Relaxed);
            crate::Graphics::Host::retire(b.resource);
        }
    }
}

pub(in crate::Graphics::Lighting::RayTracing) struct Block {
    pub(in crate::Graphics::Lighting::RayTracing) resource: ID3D12Resource,

    pub(in crate::Graphics::Lighting::RayTracing) sparse: Option<Arc<Sparse>>,

    pub(in crate::Graphics::Lighting::RayTracing) len: u64,

    pub(in crate::Graphics::Lighting::RayTracing) width: u64,

    #[allow(dead_code)]
    pub(in crate::Graphics::Lighting::RayTracing) arena: bool,
}

pub(in crate::Graphics::Lighting::RayTracing) struct Blocks {
    pub(in crate::Graphics::Lighting::RayTracing) by_gpu: BTreeMap<u64, Block>,
    pub(in crate::Graphics::Lighting::RayTracing) title: BTreeSet<u64>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Blocks {}

pub(in crate::Graphics::Lighting::RayTracing) static BLOCKS: Mutex<Blocks> = Mutex::new(Blocks {
    by_gpu: BTreeMap::new(),
    title: BTreeSet::new(),
});

pub(in crate::Graphics::Lighting::RayTracing) fn blocks() -> std::sync::MutexGuard<'static, Blocks> {
    BLOCKS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Lighting::RayTracing) const ASIDE_MOST: usize = 16;

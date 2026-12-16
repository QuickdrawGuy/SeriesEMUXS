use super::*;

use std::cell::RefCell;

thread_local! {
    static HEAP_ENTRIES: RefCell<Vec<(u64, u64, bool)>> = const { RefCell::new(Vec::new()) };
    static HEAP_STALE: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static HEAP_UNMADE: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static HEAP_TITLES: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

pub(in crate::Graphics::Lighting::RayTracing) fn structure_buffer(
    size: u64,
    what: &'static str,
    reserved: bool,
) -> Option<(ID3D12Resource, Option<Arc<Sparse>>)>
{
    const STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
    let mut aside = Vec::new();
    loop
    {
        let sparse = if reserved
        {
            Sparse::new(size, BLOCK_CHUNK, STATE, Class::Structures)
        }
        else
        {
            None
        };
        let made = match sparse
        {
            Some(s) =>
            {
                crate::Graphics::Host::note_buffer(what, s.resource(), size);
                (s.resource().clone(), Some(s))
            }
            None =>
            {
                if reserved
                {
                    crate::Graphics::Sparse::whole(Class::Structures);
                }
                (buffer(size, STATE, what)?, None)
            }
        };
        let (gpu, width) = unsafe { (made.0.GetGPUVirtualAddress(), made.0.GetDesc().Width) };
        if !crate::Graphics::Pager::meets_window(gpu, width)
        {
            return Some(made);
        }
        C[C_ASIDE].fetch_add(1, Ordering::Relaxed);
        if aside.len() >= ASIDE_MOST
        {
            tracing::warn!(
                tries = ASIDE_MOST + 1,
                size,
                "host ray tracing: every structure buffer made met streamed memory's address range; none is made"
            );
            return None;
        }
        aside.push(made);
    }
}

pub(crate) fn block(size: u64, title: impl FnOnce(u64) -> u64) -> u64
{
    if ready().is_none()
    {
        return title(size);
    }
    let Some((resource, sparse)) = structure_buffer(size, "ray tracing structure memory", true)
    else
    {
        C[C_BLOCKS_TITLE].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                size,
                "host ray tracing: no buffer for a block of app structure memory; app function makes it \
                 in title memory, and no structure is built in it"
            );
        });
        let at = title(size);
        if at != 0
        {
            blocks().title.insert(at);
        }
        return at;
    };
    crate::Graphics::Host::name(&resource, || {
        format!("host ray tracing: structure memory, {size} bytes")
    });
    let (gpu, width) = unsafe { (resource.GetGPUVirtualAddress(), resource.GetDesc().Width) };
    blocks().by_gpu.insert(
        gpu,
        Block {
            resource,
            sparse,
            len: size,
            width,
            arena: false,
        },
    );
    C[C_BLOCKS_MADE].fetch_add(1, Ordering::Relaxed);
    gpu
}

pub(crate) fn freed(at: u64) -> bool
{
    if at == 0 || made().is_none()
    {
        return true;
    }

    if crate::Graphics::Bvh::in_arena(at) && crate::Graphics::Bvh::handed_out(at) != 0
    {
        end_at(at);
        arrays_end(at, 1);
        return true;
    }
    let (block, title) = {
        let mut b = blocks();
        match b.by_gpu.remove(&at)
        {
            Some(block) => (Some(block), false),
            None => (None, b.title.remove(&at)),
        }
    };
    if let Some(block) = block
    {
        let endedHere: Vec<(u64, Structure)> = {
            let mut m = map();
            m.as_mut().map_or_else(Vec::new, |m| {
                let names: Vec<u64> = m.range(at..at + block.len).map(|(&a, _)| a).collect();
                names
                    .into_iter()
                    .filter_map(|a| gone(m, a).map(|s| (a, s)))
                    .collect()
            })
        };
        for (name, s) in endedHere
        {
            ended(name, Some(s));
        }
        arrays_end(at, block.len);
        C[C_BLOCKS_RELEASED].fetch_add(1, Ordering::Relaxed);
        crate::Graphics::Host::retire((block.resource, block.sparse));
        return false;
    }
    if !title
    {
        C[C_FREED_NEITHER].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8
        {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: the title frees structure memory at an address that is neither a range its arena \
                 handed out nor a block; app function frees it (the first 8 are said)"
            );
        }
        end_at(at);
        arrays_end(at, 1);
    }
    true
}

#[allow(clippy::type_complexity)]
pub(in crate::Graphics::Lighting::RayTracing) fn range_at(
    dest: u64,
) -> Option<(ID3D12Resource, u64, Option<(Arc<Sparse>, u64)>)>
{
    let inArena = crate::Graphics::Bvh::in_arena(dest);
    let handed = if inArena
    {
        crate::Graphics::Bvh::handed_out(dest)
    }
    else
    {
        0
    };
    let mut b = blocks();
    let (&base, block) = b.by_gpu.range_mut(..=dest).next_back()?;
    if dest >= base + block.len
    {
        return None;
    }
    let range = if inArena
    {
        block.arena = true;
        handed
    }
    else if dest == base
    {
        block.len
    }
    else
    {
        0
    };
    Some((
        block.resource.clone(),
        range,
        block.sparse.clone().map(|s| (s, dest - base)),
    ))
}

pub(in crate::Graphics::Lighting::RayTracing) fn placed(
    dest: u64,
    need: u64,
    what: &'static str,
) -> Option<(ID3D12Resource, Option<Arc<Span>>)>
{
    let refuse = |why: Option<usize>| {
        if let Some(why) = why
        {
            C[why].fetch_add(1, Ordering::Relaxed);
        }
        map().as_mut().and_then(|m| gone(m, dest));
        None
    };
    match range_at(dest)
    {
        None | Some((_, 0, _)) => refuse(Some(C_UNPLACED)),
        Some((_, range, _)) if need > range =>
        {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8
            {
                tracing::warn!(
                    at = format_args!("{dest:#x}"),
                    host = need,
                    range,
                    what,
                    "host ray tracing: a structure's host size is larger than the range the title gave it; refused \
                     (the first 8 are said)"
                );
            }
            refuse(Some(C_LARGER))
        }
        Some((block, _, None)) => Some((block, None)),
        Some((block, _, Some((sparse, at)))) => match sparse.span(at, need)
        {
            Some(span) => Some((block, Some(Arc::new(span)))),
            None => refuse(None),
        },
    }
}

pub(crate) fn window_opened(base: u64, len: u64)
{
    let meets = |gpu: u64, width: u64| gpu < base + len && base < gpu + width;
    let blocks = blocks()
        .by_gpu
        .iter()
        .filter(|(g, b)| meets(**g, b.width))
        .count();
    let slabs = slabs()
        .by_id
        .values()
        .filter(|b| meets(b.gpu, b.len))
        .count();
    let n = (blocks + slabs) as u64;
    if n > 0
    {
        MET_AT_OPEN.fetch_add(n, Ordering::Relaxed);
        tracing::warn!(
            n,
            "host ray tracing: structure buffers made before streamed memory's range was reserved meet it"
        );
    }
}

#[derive(Clone)]
pub(in crate::Graphics::Lighting::RayTracing) struct Shown
{
    pub(in crate::Graphics::Lighting::RayTracing) resource: ID3D12Resource,
    pub(in crate::Graphics::Lighting::RayTracing) gpu: u64,
    pub(in crate::Graphics::Lighting::RayTracing) span: Option<Arc<Span>>,
    pub(in crate::Graphics::Lighting::RayTracing) holds: Option<Arc<Holds>>,
}

#[derive(Default)]
pub(in crate::Graphics::Lighting::RayTracing) struct Slots
{
    pub(in crate::Graphics::Lighting::RayTracing) by_handle: HashMap<u64, (u64, Option<Shown>)>,
    pub(in crate::Graphics::Lighting::RayTracing) built: HashMap<u64, Shown>,
}

/*D3D12 objects are free-threaded*/
unsafe impl Send for Slots {}

pub(in crate::Graphics::Lighting::RayTracing) static HEAP_SLOTS: Mutex<Option<Slots>> =
    Mutex::new(None);

#[inline]
pub(in crate::Graphics::Lighting::RayTracing) fn heap_slots()
-> std::sync::MutexGuard<'static, Option<Slots>>
{
    HEAP_SLOTS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Lighting::RayTracing) const H_RETIRED: usize = 0;
pub(in crate::Graphics::Lighting::RayTracing) const H_RUN: usize = 1;
pub(in crate::Graphics::Lighting::RayTracing) const H_UNREADY: usize = 2;
pub(in crate::Graphics::Lighting::RayTracing) const H_DISPATCHES: usize = 3;
pub(in crate::Graphics::Lighting::RayTracing) const H_NONE_SHOWN: usize = 4;

pub(in crate::Graphics::Lighting::RayTracing) static H: [AtomicU64; 5] =
    [const { AtomicU64::new(0) }; 5];

pub(crate) fn show(
    handle: u64,
    title: u64,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<ID3D12Resource>
{
    if !crate::ShaderIr::Emit::hw_rt()
    {
        return None;
    }
    let mut s = heap_slots();
    let s = s.get_or_insert_with(Slots::default);
    let shown = s.built.get(&title).cloned().or_else(|| {
        made().map(|r| Shown {
            resource: r.empty.clone(),
            gpu: unsafe { r.empty.GetGPUVirtualAddress() },
            span: None,
            holds: None,
        })
    });
    let Some(shown) = shown else
    {
        H[H_UNREADY].fetch_add(1, Ordering::Relaxed);
        s.by_handle.insert(handle, (title, None));
        return None;
    };
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV {
                Location: shown.gpu,
            },
        },
    };
    let host = host()?;
    unsafe {
        host.device
            .CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at)
    };
    crate::Graphics::Shows::wrote(at, None, "as a structure's view");
    let resource = shown.resource.clone();

    if let Some((_, Some(old))) = s.by_handle.insert(handle, (title, Some(shown)))
    {
        crate::Graphics::Host::retire(old);
    }
    Some(resource)
}

pub(in crate::Graphics::Lighting::RayTracing) fn shown_built(
    l: &HostList,
    dest: u64,
    resource: &ID3D12Resource,
    gpu: u64,
    span: &Option<Arc<Span>>,
    holds: &Option<Arc<Holds>>,
)
{
    {
        let mut s = heap_slots();
        if let Some(s) = s.as_mut()
            && s.built.get(&dest).is_some_and(|b| b.gpu == gpu)
        {
            let shown = s.built.get_mut(&dest).into_iter().chain(
                s.by_handle
                    .values_mut()
                    .filter(|(t, _)| *t == dest)
                    .filter_map(|(_, now)| now.as_mut()),
            );
            for now in shown.filter(|n| n.gpu == gpu)
            {
                if let Some(old) = std::mem::replace(&mut now.holds, holds.clone())
                {
                    crate::Graphics::Host::retire(old);
                }
                if let Some(old) = std::mem::replace(&mut now.span, span.clone())
                {
                    crate::Graphics::Host::retire(old);
                }
            }
            return;
        }
    }
    let shown = Shown {
        resource: resource.clone(),
        gpu,
        span: span.clone(),
        holds: holds.clone(),
    };
    l.defer_host(move || {
        H[H_RETIRED].fetch_add(1, Ordering::Relaxed);
        crate::Graphics::Host::retire(Remake {
            dest,
            shown: Some(shown.clone()),
        });
    });
}

pub(in crate::Graphics::Lighting::RayTracing) struct Remake
{
    pub(in crate::Graphics::Lighting::RayTracing) dest: u64,
    pub(in crate::Graphics::Lighting::RayTracing) shown: Option<Shown>,
}

impl Drop for Remake
{
    fn drop(&mut self)
    {
        let Some(shown) = self.shown.take() else
        {
            return;
        };
        H[H_RUN].fetch_add(1, Ordering::Relaxed);
        let handles: Vec<u64> = {
            let mut s = heap_slots();
            let s = s.get_or_insert_with(Slots::default);
            let gpu = shown.gpu;
            if let Some(old) = s.built.insert(self.dest, shown)
            {
                crate::Graphics::Host::retire(old);
            }
            s.by_handle
                .iter()
                .filter(|(_, (title, now))| {
                    *title == self.dest && now.as_ref().is_none_or(|n| n.gpu != gpu)
                })
                .map(|(&h, _)| h)
                .collect()
        };

        let (now, stale): (Vec<u64>, Vec<u64>) = handles
            .into_iter()
            .partition(|&h| crate::Graphics::Descriptor::structure_view_at(h) == Some(self.dest));
        if !stale.is_empty()
        {
            let mut s = heap_slots();
            if let Some(s) = s.as_mut()
            {
                for h in &stale
                {
                    if let Some((_, Some(old))) = s.by_handle.remove(h)
                    {
                        crate::Graphics::Host::retire(old);
                    }
                }
            }
        }
        for handle in now
        {
            crate::Graphics::Descriptor::remake(
                handle,
                crate::Graphics::Descriptor::Host::By::Write,
            );
        }
    }
}

pub(crate) fn heap_structures(list: &HostList, hash: &str) -> bool
{
    if made().is_none()
    {
        count(hash, P_DROPPED);
        return false;
    }
    H[H_DISPATCHES].fetch_add(1, Ordering::Relaxed);

    let mut shown = 0usize;
    HEAP_ENTRIES.with_borrow_mut(|entries| {
        HEAP_STALE.with_borrow_mut(|stale| {
            HEAP_UNMADE.with_borrow_mut(|unmade| {
                HEAP_TITLES.with_borrow_mut(|titles| {
                    entries.clear();
                    stale.clear();
                    unmade.clear();
                    titles.clear();

                    if let Some(s) = heap_slots().as_ref()
                    {
                        entries.extend(
                            s.by_handle
                                .iter()
                                .map(|(&h, &(t, ref now))| (h, t, now.is_none())),
                        );
                    }

                    for &(h, t, isNone) in entries.iter()
                    {
                        if crate::Graphics::Descriptor::structure_view_at(h) != Some(t)
                        {
                            stale.push(h);
                        }
                        else if isNone
                        {
                            unmade.push(h);
                        }
                    }

                    if unmade.is_empty()
                    {
                        /*Fast path: remove stale and collect live structures in one lock*/
                        let mut guard = heap_slots();
                        if let Some(s) = guard.as_mut()
                        {
                            for &h in stale.iter()
                            {
                                if let Some((_, Some(old))) = s.by_handle.remove(&h)
                                {
                                    crate::Graphics::Host::retire(old);
                                }
                            }
                            for &(title, ref now) in s.by_handle.values()
                            {
                                if let Some(now) = now
                                {
                                    shown += 1;
                                    list.keep(&now.resource);
                                    keep_span(list, &now.span);
                                    if let Some(holds) = &now.holds
                                    {
                                        keep_holds(list, holds);
                                    }
                                }
                                titles.push(title);
                            }
                        }
                    }
                    else
                    {
                        if !stale.is_empty()
                        {
                            let mut guard = heap_slots();
                            if let Some(s) = guard.as_mut()
                            {
                                for &h in stale.iter()
                                {
                                    if let Some((_, Some(old))) = s.by_handle.remove(&h)
                                    {
                                        crate::Graphics::Host::retire(old);
                                    }
                                }
                            }
                        }
                        for &handle in unmade.iter()
                        {
                            crate::Graphics::Descriptor::remake(
                                handle,
                                crate::Graphics::Descriptor::Host::By::Write,
                            );
                        }
                        if let Some(s) = heap_slots().as_ref()
                        {
                            for &(title, ref now) in s.by_handle.values()
                            {
                                if let Some(now) = now
                                {
                                    shown += 1;
                                    list.keep(&now.resource);
                                    keep_span(list, &now.span);
                                    if let Some(holds) = &now.holds
                                    {
                                        keep_holds(list, holds);
                                    }
                                }
                                titles.push(title);
                            }
                        }
                    }

                    if !titles.is_empty()
                    {
                        titles.sort_unstable();
                        titles.dedup();
                        if let Some(m) = map().as_ref()
                        {
                            for &title in titles.iter()
                            {
                                if let Some(s) = m.get(&title).filter(|s| s.top)
                                {
                                    list.keep(&s.resource);
                                    keep_span(list, &s.span);
                                    if let Some(holds) = &s.holds
                                    {
                                        keep_holds(list, holds);
                                    }
                                }
                            }
                        }
                    }
                });
            });
        });
    });

    if shown == 0
    {
        H[H_NONE_SHOWN].fetch_add(1, Ordering::Relaxed);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                hash,
                "host ray tracing: a program that picks structures from the view heap is dispatched while no heap slot \
                 shows a structure: a slot its records name holds no structure view of the layer's"
            );
        });
    }
    true
}

#[inline(always)]
pub(crate) fn pool() -> Option<u64>
{
    Some(made()?.copies.gpu)
}

#[inline(always)]
pub(crate) fn counters() -> Option<u64>
{
    made().map(|r| unsafe { r.counts.GetGPUVirtualAddress() })
}

pub(crate) fn walks_bound(hash: &str)
{
    if !crate::ShaderIr::Emit::hw_rt()
    {
        return;
    }
    count(hash, P_WALKS_BOUND);
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash)
    {
        said.push(hash.to_owned());
        tracing::warn!(
            hash,
            "host ray tracing: a program with query sites runs with its walks (its translation says why)"
        );
    }
}

pub(crate) fn walks_unbuilt(hash: &str)
{
    if !crate::ShaderIr::Emit::hw_rt()
    {
        return;
    }
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash)
    {
        said.push(hash.to_owned());
        tracing::warn!(
            hash,
            "host ray tracing: a program runs with its walks of guest structures, which nothing builds"
        );
    }
}

pub(in crate::Graphics::Lighting::RayTracing) fn read<T: Copy + Default>(at: u64) -> Option<T>
{
    if at == 0
    {
        return None;
    }
    let mut v = T::default();
    let bytes =
        unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::Graphics::Host::read_into(at as *const u8, bytes).then_some(v)
}

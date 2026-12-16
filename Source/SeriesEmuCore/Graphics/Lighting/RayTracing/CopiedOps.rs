use super::*;

pub(in crate::Graphics::Lighting::RayTracing) struct Job {
    pub(in crate::Graphics::Lighting::RayTracing) dest: u64,
    pub(in crate::Graphics::Lighting::RayTracing) top: bool,
    pub(in crate::Graphics::Lighting::RayTracing) flags: u32,
    pub(in crate::Graphics::Lighting::RayTracing) count: u32,

    pub(in crate::Graphics::Lighting::RayTracing) geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC>,

    pub(in crate::Graphics::Lighting::RayTracing) decodes: Vec<(usize, (u64, u64), u32, bool, u32)>,

    pub(in crate::Graphics::Lighting::RayTracing) positions: Vec<(usize, (u64, u64), u32, u32)>,

    pub(in crate::Graphics::Lighting::RayTracing) transforms: Vec<(usize, u64, [u32; 12])>,

    pub(in crate::Graphics::Lighting::RayTracing) instances: Option<(u64, u32)>,

    pub(in crate::Graphics::Lighting::RayTracing) array: Option<Arc<Range>>,

    pub(in crate::Graphics::Lighting::RayTracing) info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,

    pub(in crate::Graphics::Lighting::RayTracing) block: Option<ID3D12Resource>,

    pub(in crate::Graphics::Lighting::RayTracing) span: Option<(Arc<Span>, u64)>,

    pub(in crate::Graphics::Lighting::RayTracing) scratch: Option<(u64, u64)>,

    pub(in crate::Graphics::Lighting::RayTracing) posts: Vec<u64>,


}

pub(crate) fn built(list: usize, count: u32, descs: *const u8) {
    let Some(ready) = ready() else { return };
    C[C_CALL_BUILDS].fetch_add(1, Ordering::Relaxed);
    let count = u64::from(count.min(4096));

    let scratches: Vec<u64> = (0..count)
        .map(|i| read::<u64>(descs as u64 + i * 80 + 0x28).unwrap_or(0))
        .collect();
    let mut jobs = Vec::new();
    for i in 0..count {
        let d = descs as u64 + i * 80;
        let Some(dest) = read::<u64>(d).filter(|&a| a != 0) else {
            continue;
        };
        let posts = post_asks(d);
        if let Some(mut job) = job(dest, d + 8) {
            job.posts = posts;
            size_job(ready, &mut job);

            let standing = (job.flags & 0x20 != 0)
                .then(|| {
                    map()
                        .as_ref()
                        .and_then(|m| m.get(&dest))
                        .filter(|s| s.top == job.top && s.updatable)
                        .map(|s| s.size)
                })
                .flatten();
            let (need, what) = match standing {
                Some(size) => (size, "an update"),
                None if job.flags & 0x20 != 0 => (
                    job.info.ResultDataMaxSizeInBytes,
                    "an update with no structure, a full build",
                ),
                None => (job.info.ResultDataMaxSizeInBytes, "a build"),
            };
            let Some((block, span)) = placed(dest, need, what) else {
                continue;
            };
            let Some(scratch) = title_scratch(dest, scratches[i as usize], &scratches) else {
                continue;
            };
            job.block = Some(block);
            job.span = span.map(|s| (s, need));
            job.scratch = Some(scratch);
            jobs.push(job);
        }
    }
    record(list, jobs, false);
}

pub(in crate::Graphics::Lighting::RayTracing) fn title_scratch(dest: u64, at: u64, all: &[u64]) -> Option<(u64, u64)> {
    let refuse = |why: usize| {
        C[why].fetch_add(1, Ordering::Relaxed);
        map().as_mut().and_then(|m| gone(m, dest));
        None
    };
    if at == 0 {
        return refuse(C_SCRATCH_NONE);
    }
    let Some(copy) = crate::Graphics::Shadow::find(at, 1).filter(|c| c.owned()) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: a build's scratch is not in memory the card owns; refused"
            );
        });
        return refuse(C_SCRATCH_NOT_OWNED);
    };
    let left = copy.left(at);
    let range = all
        .iter()
        .filter(|&&s| s > at)
        .min()
        .map_or(left, |&next| (next - at).min(left));
    let gpu = copy.gpu(at);

    if !gpu.is_multiple_of(256) {
        return refuse(C_SCRATCH_UNALIGNED);
    }
    COPIES.with(|c| c.borrow_mut().push((copy, at, range)));
    Some((gpu, range))
}

pub(in crate::Graphics::Lighting::RayTracing) fn post_asks(d: u64) -> Vec<u64> {
    let (Some(n), Some(at)) = (read::<u32>(d + 0x30), read::<u64>(d + 0x38)) else {
        return Vec::new();
    };
    let mut asks = Vec::new();
    for p in 0..u64::from(n.min(16)) {
        let (Some(dest), Some(kind)) = (read::<u64>(at + p * 16), read::<u32>(at + p * 16 + 8))
        else {
            continue;
        };
        if dest == 0 {
            continue;
        }
        if kind == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE.0 as u32 {
            C[C_POST_ASKED].fetch_add(1, Ordering::Relaxed);
            asks.push(dest);
            continue;
        }
        C[C_POST_OTHER_TYPE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&kind) {
            said.push(kind);
            tracing::warn!(
                kind,
                dest = format_args!("{dest:#x}"),
                "host ray tracing: the title asks for post-build information of a type other \
                 than the compacted size; not answered"
            );
        }
    }
    asks
}

pub(crate) fn rehydrated(list: usize, count: u32, descs: *const u8, cpu: *const u64) {
    let Some(ready) = ready() else { return };
    C[C_CALL_REHYDRATES].fetch_add(1, Ordering::Relaxed);
    let _ = cpu;
    let mut jobs = Vec::new();

    let dests: Vec<(u64, u64, u64)> = (0..u64::from(count.min(4096)))
        .filter_map(|i| {
            let d = descs as u64 + i * 48;
            read::<u64>(d).filter(|&a| a != 0).map(|dest| (i, d, dest))
        })
        .collect();

    let over = map()
        .as_ref()
        .map_or(0, |m| dests.iter().filter(|e| m.contains_key(&e.2)).count());
    C[C_REHYDRATE_OVER].fetch_add(over as u64, Ordering::Relaxed);
    for (i, d, dest) in dests {
        let _ = i;
        if let Some(mut job) = job(dest, d + 8) {
            job.flags &= !0x20;
            size_job(ready, &mut job);
            jobs.push(job);
        }
    }
    record(list, jobs, true);
}

pub(crate) fn copied(list: usize, dest: u64, source: u64, mode: u32) {
    let Some(ready) = ready() else { return };
    const COMPACT: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT.0 as u32;
    C[C_CALL_COPIES].fetch_add(1, Ordering::Relaxed);
    if mode != COMPACT && mode != D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE.0 as u32 {
        C[C_COPY_OTHER_MODE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&mode) {
            said.push(mode);
            tracing::warn!(
                mode,
                "host ray tracing: a structure copy of a mode other than clone and compact; made as a clone"
            );
        }
    }

    let sized = map().as_ref().and_then(|m| m.get(&source)).map(|from| {
        let compact = (mode == COMPACT)
            .then(|| {
                if !from.compactable {
                    C[C_COMPACT_UNFLAGGED].fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                let n = from.compacted_size();
                if n.is_none() {
                    C[C_COMPACT_UNREAD].fetch_add(1, Ordering::Relaxed);
                }
                n
            })
            .flatten();
        (compact, compact.unwrap_or(from.size))
    });
    let Some((compact, size)) = sized else {
        C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
        map().as_mut().and_then(|m| gone(m, dest));
        return;
    };

    let Some((block, span)) = placed(
        dest,
        size,
        if compact.is_some() {
            "a compaction copy"
        } else {
            "a copy"
        },
    ) else {
        return;
    };
    let done = crate::Graphics::List::with_recording(list as crate::Graphics::ComObjects::This, |l, state| {
        let mut m = map();
        let m = m.get_or_insert_with(BTreeMap::new);
        let Some(from) = m.get(&source) else {
            C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
            gone(m, dest);
            return;
        };
        let (from_gpu, top, holds, build_flags, geom_sig) = (
            from.gpu,
            from.top,
            from.holds.clone(),
            from.build_flags,
            from.geom_sig,
        );

        let (updatable, compactable, compacted, updated) = match compact {
            Some(_) => (from.updatable, false, None, None),
            None => (
                from.updatable,
                from.compactable,
                from.compacted.clone(),
                from.updated.clone(),
            ),
        };
        if let Some(n) = compact {
            C[C_COMPACTED].fetch_add(1, Ordering::Relaxed);
            C[C_COMPACTED_FROM].fetch_add(from.size, Ordering::Relaxed);
            C[C_COMPACTED_TO].fetch_add(n, Ordering::Relaxed);
        }
        let (from_resource, from_span) = (from.resource.clone(), from.span.clone());
        let (from_range, ranges) = (from.range.clone(), from.ranges.clone());
        let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else {
            gone(m, dest);
            return;
        };
        let (resource, gpu) = (block, dest);

        let fits = |s: &Structure| {
            s.range
                .as_ref()
                .zip(from_range.as_ref())
                .is_some_and(|(d, f)| d.len >= f.len)
        };
        let range = from_range.as_ref().and_then(|f| {
            let own = m
                .get(&dest)
                .filter(|s| s.top == top && fits(s))
                .and_then(|s| s.range.clone());
            own.or_else(|| allocate(f.len, f.triangles, f.array))
        });
        if top && from_range.is_some() && range.is_none() {
            gone(m, dest);
            return;
        }
        let how = if compact.is_some() {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE
        };
        // SAFETY: an open list; both structures live while the list holds them.
        unsafe {
            l4.ResourceBarrier(&[uav_barrier()]);
            l4.CopyRaytracingAccelerationStructure(gpu, from_gpu, how);
        }
        if let (Some(f), Some(r)) = (&from_range, &range) {
            let copies = &ready.copies;
            copies.copy.bind(l);
            let quads = (f.len / 16) as u32;
            let groups = quads.div_ceil(64).clamp(1, MOST_GROUPS);
            // SAFETY: an open list; the pool lives as long as the process, both ranges while

            unsafe {
                let constants = [f.at as u32, r.at as u32, quads, groups * 64];
                l.list
                    .SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootUnorderedAccessView(1, copies.gpu);
                l.list.Dispatch(groups, 1, 1);
            }
            l.hold(Box::new([f.clone(), r.clone()]));
            state.host_compute_lost();
            POS[X_COPIED].fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: an open list.
        unsafe { l4.ResourceBarrier(&[uav_barrier()]) };
        l.keep(&from_resource);
        l.keep(&resource);
        keep_span(l, &from_span);
        keep_span(l, &span);
        put(
            m,
            dest,
            Structure {
                resource,
                gpu,
                size,
                lease: None,
                span,
                top,
                updatable,
                build_flags,
                geom_sig,
                holds,
                range,
                ranges,
                compactable,
                compacted,
                updated,
            },
        );
        C[C_COPIES].fetch_add(1, Ordering::Relaxed);
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

pub(in crate::Graphics::Lighting::RayTracing) fn job(dest: u64, inputs: u64) -> Option<Job> {
    let refuse = |r: Refusal| -> Option<Job> {
        r.count();
        map().as_mut().and_then(|m| gone(m, dest));
        None
    };
    let Header {
        top,
        flags,
        count,
        descs: at,
    } = match header(inputs) {
        Ok(h) => h,
        Err(r) => return refuse(r),
    };
    let mut job = Job {
        dest,
        top,
        flags,
        count,
        geometries: Vec::new(),
        decodes: Vec::new(),
        positions: Vec::new(),
        transforms: Vec::new(),
        instances: None,
        array: None,
        info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default(),
        block: None,
        span: None,
        scratch: None,
        posts: Vec::new(),
    };
    if count == 0 {
        return Some(job);
    }
    if top {
        let len = u64::from(count) * 64;
        let Some(copy) = crate::Graphics::Shadow::find(at, len).filter(|c| c.left(at) >= len) else {
            return refuse(Refusal::NoCopy);
        };
        let gpu = copy.gpu(at);
        if gpu % 4 != 0 {
            return refuse(Refusal::Alignment);
        }
        job.instances = Some((gpu, (gpu & 15) as u32));
        COPIES.with(|c| c.borrow_mut().push((copy, at, len)));
        return Some(job);
    }
    let mut copies = Vec::new();
    for i in 0..u64::from(count.min(MOST_GEOMETRIES)) {
        match geometry(at + i * 56, &mut copies) {
            Ok((g, decode, positions, transform, seen)) => {
                if let Some((source, triangles, swap, ib_bytes)) = decode {
                    job.decodes
                        .push((job.geometries.len(), source, triangles, swap, ib_bytes));
                }
                if let Some((source, stride)) = positions {
                    // SAFETY: triangle descriptions (`geometry` makes only those).
                    let vertices = unsafe { g.Anonymous.Triangles.VertexCount };
                    job.positions
                        .push((job.geometries.len(), source, vertices, stride));
                }
                if let Some((at, bytes)) = transform {
                    job.transforms.push((job.geometries.len(), at, bytes));
                }
                job.geometries.push(g);
                let () = seen;
            }
            Err(r) => return refuse(r),
        }
    }
    COPIES.with(|c| c.borrow_mut().extend(copies));
    Some(job)
}

pub(in crate::Graphics::Lighting::RayTracing) fn size_job(ready: &Ready, job: &mut Job) {
    // SAFETY: a live buffer of ours; its address is only compared with null by the prebuild.
    let stand_in = unsafe { ready.empty.GetGPUVirtualAddress() };
    let mut geometries = job.geometries.clone();
    for g in job.transforms.iter().map(|t| t.0) {
        geometries[g].Anonymous.Triangles.Transform3x4 = stand_in;
    }
    for g in job.decodes.iter().map(|d| d.0) {
        geometries[g].Anonymous.Triangles.IndexBuffer = stand_in;
    }
    for g in job.positions.iter().map(|p| p.0) {
        geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = stand_in;
    }
    let instances = if job.top && job.count > 0 {
        stand_in
    } else {
        0
    };
    let inputs = host_inputs(
        job.top,
        job.flags & !0x20,
        job.count,
        &geometries,
        instances,
    );
    // SAFETY: inputs whose descriptions live through the call; D3D12 reads no address.
    unsafe {
        ready
            .device
            .GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut job.info)
    };
}

pub(in crate::Graphics::Lighting::RayTracing) fn component(format: u32) -> Option<u64> {
    match format {
        6 | 16 | 24 => Some(4),
        10 | 34 | 13 | 37 | 11 | 35 => Some(2),
        28 | 31 | 49 | 51 => Some(1),
        _ => None,
    }
}

pub(in crate::Graphics::Lighting::RayTracing) fn vertex_bytes(format: u32) -> u64 {
    match format {
        6 => 12,
        16 | 10 | 13 | 11 => 8,
        34 | 37 | 35 | 24 | 28 | 31 => 4,
        _ => 2,
    }
}

pub(in crate::Graphics::Lighting::RayTracing) type Seen = ();

pub(in crate::Graphics::Lighting::RayTracing) const MOST_GEOMETRIES: u32 = 1 << 16;

pub(in crate::Graphics::Lighting::RayTracing) struct Header {
    pub(in crate::Graphics::Lighting::RayTracing) top: bool,
    pub(in crate::Graphics::Lighting::RayTracing) flags: u32,
    pub(in crate::Graphics::Lighting::RayTracing) count: u32,
    pub(in crate::Graphics::Lighting::RayTracing) descs: u64,
}

pub(in crate::Graphics::Lighting::RayTracing) fn header(at: u64) -> Result<Header, Refusal> {
    let (Some(kind), Some(flags), Some(count), Some(layout), Some(descs)) = (
        read::<u32>(at),
        read::<u32>(at + 4),
        read::<u32>(at + 8),
        read::<u32>(at + 12),
        read::<u64>(at + 16),
    ) else {
        return Err(Refusal::Unreadable);
    };
    if count > 0 && layout != 0 {
        return Err(Refusal::Layout);
    }
    Ok(Header {
        top: kind == 0,
        flags: flags & 0x3F,
        count,
        descs,
    })
}

pub(in crate::Graphics::Lighting::RayTracing) struct Described {
    pub(in crate::Graphics::Lighting::RayTracing) desc: D3D12_RAYTRACING_GEOMETRY_DESC,

    pub(in crate::Graphics::Lighting::RayTracing) index_format: u32,
    pub(in crate::Graphics::Lighting::RayTracing) vertex_format: u32,
    pub(in crate::Graphics::Lighting::RayTracing) transform: u64,
    pub(in crate::Graphics::Lighting::RayTracing) indices: u32,
    pub(in crate::Graphics::Lighting::RayTracing) vertices: u32,
    pub(in crate::Graphics::Lighting::RayTracing) ib: u64,
    pub(in crate::Graphics::Lighting::RayTracing) vb: u64,
    pub(in crate::Graphics::Lighting::RayTracing) stride: u64,
    pub(in crate::Graphics::Lighting::RayTracing) swap: bool,
}

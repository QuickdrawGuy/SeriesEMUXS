use super::*;

pub(in crate::Graphics::Lighting::RayTracing) const ALLOW_COMPACTION: u32 =
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION.0 as u32;

pub(in crate::Graphics::Lighting::RayTracing) fn record_jobs(
    ready: &Ready,
    l: &HostList,
    mut jobs: Vec<Job>,
    rehydrate: bool,
) -> bool
{
    let _zone = crate::Profiling::zone!("ray tracing: host structure builds recorded");
    let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else
    {
        return false;
    };
    place_transforms(l, &mut jobs);
    if jobs.is_empty()
    {
        return false;
    }

    let mut decoded = 0u64;
    let mut hasDecodes = false;
    let mut hasPositions = false;
    for j in &jobs
    {
        if !j.decodes.is_empty()
        {
            hasDecodes = true;
            for d in &j.decodes
            {
                decoded += decoded_indices(d.2);
            }
        }
        if !j.positions.is_empty()
        {
            hasPositions = true;
            for p in &j.positions
            {
                decoded += (u64::from(p.2) * 12).next_multiple_of(256);
            }
        }
    }

    let mut passes = false;
    let mut written: Vec<ID3D12Resource> = Vec::new();
    if decoded > 0
        && let Some(out) = buffer(
            decoded,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            "ray tracing decoded inputs",
        )
    {
        let base = unsafe { out.GetGPUVirtualAddress() };
        let mut at = 0u64;

        if hasDecodes
        {
            ready.decode.bind(l);
            let mut decodedCount = 0u64;
            for job in &mut jobs
            {
                for &(g, (source, bias), triangles, swap, ibBytes) in &job.decodes
                {
                    unsafe {
                        let vertexCount = job.geometries[g].Anonymous.Triangles.VertexCount;
                        let constants =
                            [triangles, u32::from(swap), bias as u32, vertexCount, ibBytes];
                        l.list
                            .SetComputeRoot32BitConstants(0, 5, constants.as_ptr().cast(), 0);
                        l.list.SetComputeRootShaderResourceView(1, source);
                        l.list.SetComputeRootUnorderedAccessView(2, base + at);
                        l.list
                            .Dispatch(triangles.div_ceil(2).div_ceil(64).max(1), 1, 1);
                        job.geometries[g].Anonymous.Triangles.IndexBuffer = base + at;
                    }
                    at += decoded_indices(triangles);
                    decodedCount += 1;
                }
            }
            if decodedCount > 0
            {
                C[C_DECODED].fetch_add(decodedCount, Ordering::Relaxed);
            }
        }

        if hasPositions
        {
            ready.positions.bind(l);
            let mut posCount = 0u64;
            let mut posVertices = 0u64;
            for job in &mut jobs
            {
                for &(g, (source, bias), vertices, stride) in &job.positions
                {
                    unsafe {
                        let constants = [vertices, stride, bias as u32, 0];
                        l.list
                            .SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                        l.list.SetComputeRootShaderResourceView(1, source);
                        l.list.SetComputeRootUnorderedAccessView(2, base + at);
                        l.list.Dispatch(vertices.div_ceil(64).max(1), 1, 1);
                        job.geometries[g]
                            .Anonymous
                            .Triangles
                            .VertexBuffer
                            .StartAddress = base + at;
                    }
                    at += (u64::from(vertices) * 12).next_multiple_of(256);
                    posCount += 1;
                    posVertices += u64::from(vertices);
                }
            }
            if posCount > 0
            {
                C[C_POSITIONS].fetch_add(posCount, Ordering::Relaxed);
                C[C_POSITION_VERTICES].fetch_add(posVertices, Ordering::Relaxed);
            }
        }

        passes = true;
        written.push(out);
    }
    else if decoded > 0
    {
        jobs.retain(|j| {
            if j.decodes.is_empty() && j.positions.is_empty()
            {
                return true;
            }
            map().as_mut().and_then(|m| gone(m, j.dest));
            false
        });
    }

    let mut tables: Vec<(usize, ID3D12Resource, Arc<Holds>, Arc<Vec<Arc<Range>>>)> = Vec::new();
    let mut instancesBound = false;
    let mut arraysCount = 0u64;
    for (k, job) in jobs.iter_mut().enumerate()
    {
        if job.top
        {
            job.array = instance_array(job);
        }
        let Some((source, bias)) = job.instances else
        {
            continue;
        };
        let Some(array) = job.array.clone() else
        {
            continue;
        };
        let Some(out) = buffer(
            u64::from(job.count) * 64,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            "ray tracing instances",
        )
        else
        {
            continue;
        };

        let live = live();
        let (table, offsets, holds) = (&live.table, &live.offsets, live.holds.clone());
        let ranges = live.ranges.clone();
        let tableBytes = (table.len() as u64 * 8).max(16);
        let Some((tableGpu, data)) = l.scratch(tableBytes) else
        {
            continue;
        };
        unsafe {
            std::ptr::copy_nonoverlapping(table.as_ptr().cast::<u8>(), data, table.len() * 8)
        };
        let offsetBytes = (offsets.len() as u64 * 4).max(16);
        let Some((offsetsGpu, data)) = l.scratch(offsetBytes) else
        {
            continue;
        };
        unsafe {
            std::ptr::copy_nonoverlapping(offsets.as_ptr().cast::<u8>(), data, offsets.len() * 4)
        };

        if !instancesBound
        {
            ready.copies.instances.bind(l);
            instancesBound = true;
        }
        l.hold(Box::new(array.clone()));
        let arrayGpu = ready.copies.gpu + array.at;
        unsafe {
            let constants = [job.count, (table.len() / 2) as u32, bias, 0];
            l.list
                .SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            l.list
                .SetComputeRootShaderResourceView(1, source - u64::from(bias));
            l.list.SetComputeRootShaderResourceView(2, tableGpu);
            l.list.SetComputeRootShaderResourceView(3, offsetsGpu);
            l.list
                .SetComputeRootUnorderedAccessView(4, out.GetGPUVirtualAddress());
            l.list.SetComputeRootUnorderedAccessView(
                5,
                ready.counts.GetGPUVirtualAddress()
                    + u64::from(crate::ShaderIr::Emit::Sites::RT_COUNTS) * 4,
            );
            l.list.SetComputeRootUnorderedAccessView(6, arrayGpu);

            l.list.ResourceBarrier(&[uav_barrier()]);
            l.list.Dispatch(job.count.div_ceil(64), 1, 1);
        }
        l.keep(&ready.counts);
        arraysCount += 1;
        passes = true;
        tables.push((k, out.clone(), holds, ranges));
        written.push(out);
    }
    if arraysCount > 0
    {
        POS[X_ARRAYS].fetch_add(arraysCount, Ordering::Relaxed);
    }

    if !written.is_empty()
    {
        let mut barriers = Vec::with_capacity(written.len() + 1);
        barriers.push(uav_barrier());
        barriers.extend(written.iter().map(|w| {
            transition(
                w,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )
        }));
        unsafe { l.list.ResourceBarrier(&barriers) };
        for w in &written
        {
            l.keep(w);
        }
    }

    let jobCount = jobs.len();
    let mut descs = Vec::with_capacity(jobCount);
    let mut scratchAt: Vec<(Result<u64, u64>, u64, u64)> = Vec::with_capacity(jobCount);
    let mut scratchLen = 0u64;
    let mut writes: Vec<(usize, Arc<Range>)> = Vec::new();

    let post = {
        let compactable = jobs
            .iter()
            .filter(|j| j.flags & ALLOW_COMPACTION != 0)
            .count() as u64;
        (compactable > 0).then(|| post_build(compactable)).flatten()
    };
    let mut slots = 0u32;

    #[allow(clippy::type_complexity)]
    let mut tops: Vec<(
        u64,
        ID3D12Resource,
        u64,
        Option<Arc<Span>>,
        Option<Arc<Holds>>,
    )> = Vec::new();

    let mut buildCounts = [0u64; 4]; /*rehydrate, top, update, build*/
    {
        let mut tc = 0usize;
        for (k, job) in jobs.iter_mut().enumerate()
        {
            while tc < tables.len() && tables[tc].0 < k
            {
                tc += 1;
            }
            let instances = tables.get(tc).filter(|t| t.0 == k);
            if job.top && job.count > 0 && job.array.is_none()
            {
                /*Keep the previous valid TLAS on a transient positions-pool miss*/
                continue;
            }
            if job.top && job.count > 0 && instances.is_none()
            {
                Refusal::NoCopy.count();
                continue;
            }

            let mapped = map().as_ref().and_then(|m| m.get(&job.dest)).map(|s| {
                (
                    s.top,
                    s.updatable,
                    s.build_flags,
                    s.geom_sig,
                    s.size,
                    s.resource.clone(),
                    s.gpu,
                    s.lease.clone(),
                )
            });
            let geomSig = job_geometry_signature(job);
            let mut flags = job.flags;
            let baseFlags = flags & !0x20;
            let update = flags & 0x20 != 0;
            if update
                && !mapped.as_ref().is_some_and(|s| {
                    s.0 == job.top && s.1 && s.2 == baseFlags && s.3 == geomSig
                })
            {
                C[C_UPDATE_WITHOUT].fetch_add(1, Ordering::Relaxed);
                flags &= !0x20;
            }
            if (flags & 0x20) != 0 && (flags & ALLOW_COMPACTION) != 0
            {
                flags &= !ALLOW_COMPACTION;
            }

            let instanceDescs = instances.map_or(0, |t| unsafe { t.1.GetGPUVirtualAddress() });
            let inputs = host_inputs(job.top, flags, job.count, &job.geometries, instanceDescs);
            let info = job.info;
            let updating = flags & 0x20 != 0;
            let compactable = flags & ALLOW_COMPACTION != 0;

            let placed = match &job.block
            {
                Some(block) => Some((block.clone(), job.dest, None)),
                None => match mapped.filter(|s| {
                    s.0 == job.top && s.4 >= info.ResultDataMaxSizeInBytes && s.7.is_some()
                })
                {
                    Some(s) =>
                    {
                        C[C_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                        Some((s.5, s.6, s.7))
                    }
                    None => Lease::take(info.ResultDataMaxSizeInBytes)
                        .map(|l| (l.resource.clone(), l.gpu, Some(Arc::new(l)))),
                },
            };

            let mut m = map();
            let m = m.get_or_insert_with(BTreeMap::new);
            let Some((resource, gpu, lease)) = placed else
            {
                gone(m, job.dest);
                continue;
            };

            let existing = m.get(&job.dest);
            if let Some((_, spanned)) = &job.span
            {
                let full = info.ResultDataMaxSizeInBytes;
                let writesLen = if updating
                {
                    existing.map_or(full, |s| s.size)
                }
                else
                {
                    full
                };
                if writesLen > *spanned
                {
                    C[C_LARGER].fetch_add(1, Ordering::Relaxed);
                    gone(m, job.dest);
                    continue;
                }
            }

            let need = if updating
            {
                info.UpdateScratchDataSizeInBytes
            }
            else
            {
                info.ScratchDataSizeInBytes
            };
            let resultBytes = info.ResultDataMaxSizeInBytes.max(1);
            let scratchBytes = need.max(1).next_multiple_of(256);
            match job.scratch
            {
                Some((_, range)) if need > range =>
                {
                    C[C_SCRATCH_SHORT].fetch_add(1, Ordering::Relaxed);
                    gone(m, job.dest);
                    continue;
                }
                Some((at, _)) => scratchAt.push((Ok(at), scratchBytes, resultBytes)),
                None =>
                {
                    scratchAt.push((Err(scratchLen), scratchBytes, resultBytes));
                    scratchLen += scratchBytes;
                }
            }

            let size = match &lease
            {
                Some(l) => l.len,
                None if updating => existing.map_or(info.ResultDataMaxSizeInBytes, |s| s.size),
                None => info.ResultDataMaxSizeInBytes,
            };
            l.keep(&resource);
            let span = job.span.as_ref().map(|s| s.0.clone());
            keep_span(l, &span);

            if let Some(lease) = &lease
            {
                l.hold(Box::new(lease.clone()));
            }
            let holds = instances.map(|t| t.2.clone());
            if let Some(h) = &holds
            {
                keep_holds(l, h);
            }
            let ranges = instances.map(|t| t.3.clone());
            if let Some(r) = &ranges
            {
                l.hold(Box::new(r.clone()));
            }

            let range = if job.top
            {
                job.array.clone()
            }
            else
            {
                let (len, triangles) = copy_len(&job.geometries);
                let own = existing
                    .filter(|s| s.gpu == gpu)
                    .and_then(|s| s.range.clone())
                    .filter(|r| r.len >= len);
                let range = if triangles == 0
                {
                    None
                }
                else if let Some(own) = own
                {
                    POS[X_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                    Some(own)
                }
                else
                {
                    allocate(len, triangles, false)
                };
                if let Some(r) = &range
                {
                    writes.push((k, r.clone()));
                }
                range
            };

            let slot = post.as_ref().filter(|_| compactable).map(|p| {
                slots += 1;
                (p.clone(), slots - 1)
            });
            let at = slot.as_ref().map(|s| s.1);
            if job.top
            {
                tops.push((job.dest, resource.clone(), gpu, span.clone(), holds.clone()));
            }

            if updating && existing.is_some_and(Structure::resized)
            {
                C[C_UPDATE_RESIZED].fetch_add(1, Ordering::Relaxed);
            }
            let (compacted, updated) = if updating
            {
                (existing.and_then(|s| s.compacted.clone()), slot)
            }
            else
            {
                (slot, None)
            };

            put(
                m,
                job.dest,
                Structure {
                    resource,
                    gpu,
                    size,
                    lease,
                    span,
                    top: job.top,
                    updatable: flags & 0x1 != 0,
                    build_flags: flags & !0x20,
                    geom_sig: geomSig,
                    holds,
                    range,
                    ranges,
                    compactable,
                    compacted,
                    updated,
                },
            );
            descs.push((
                D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: gpu,
                    Inputs: inputs,
                    SourceAccelerationStructureData: if updating { gpu } else { 0 },
                    ScratchAccelerationStructureData: 0,
                },
                k,
                at,
            ));

            let bucket = match (rehydrate, job.top, updating)
            {
                (true, ..) => 0,
                (_, true, _) => 1,
                (_, _, true) => 2,
                _ => 3,
            };
            buildCounts[bucket] += 1;
        }
    }

    for (idx, &delta) in [C_REHYDRATES, C_TOPS, C_UPDATES, C_BUILDS]
        .into_iter()
        .zip(&buildCounts)
    {
        if delta != 0
        {
            C[idx].fetch_add(delta, Ordering::Relaxed);
        }
    }

    if descs.is_empty()
    {
        return passes;
    }

    SCRATCH_MOST.fetch_max(scratchLen, Ordering::Relaxed);
    let scratch = if scratchLen == 0
    {
        None
    }
    else
    {
        let Some(scratch) = buffer(
            scratchLen,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            "ray tracing scratch",
        )
        else
        {
            let mut m = map();
            for (_, k, _) in &descs
            {
                m.as_mut().and_then(|m| gone(m, jobs[*k].dest));
            }
            return passes;
        };
        Some(scratch)
    };
    let base = scratch
        .as_ref()
        .map_or(0, |s| unsafe { s.GetGPUVirtualAddress() });

    unsafe {
        if let Some(p) = &post
        {
            let before = [
                uav_barrier(),
                transition(
                    &p.resource,
                    D3D12_RESOURCE_STATE_COMMON,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
            ];
            l4.ResourceBarrier(&before);
        }
        else
        {
            l4.ResourceBarrier(&[uav_barrier()]);
        }
    }

    static RT_BUILD_NAME: std::sync::OnceLock<std::sync::Arc<str>> = std::sync::OnceLock::new();
    l.used_pipeline(
        RT_BUILD_NAME.get_or_init(|| std::sync::Arc::from("[layer: host ray-tracing builds]")),
    );

    if !writes.is_empty()
    {
        write_copies(&ready.copies, l, &jobs, &writes);
        passes = true;
    }
    crate::Graphics::CardZones::own(l, "layer: ray-tracing structure builds");

    unsafe {
        let postGpu = post
            .as_ref()
            .map_or(0, |p| p.resource.GetGPUVirtualAddress());
        let mut builtBlas = false;
        let mut seenDests: Vec<(u64, u64)> = Vec::with_capacity(descs.len());
        let mut seenScratches: Vec<(u64, u64)> = Vec::with_capacity(descs.len());
        let overlaps = |ranges: &[(u64, u64)], start: u64, len: u64| -> bool {
            let end = start.saturating_add(len);
            ranges.iter().any(|&(s, e)| start < e && s < end)
        };

        for ((desc, k, slot), &(at, scratchBytes, resultBytes)) in
            descs.iter_mut().zip(&scratchAt)
        {
            let mut needBarrier = false;
            let mut tlasBarrier = false;
            let mut scratchBarrier = false;
            let scratchGpu = match at
            {
                Ok(title) => title,
                Err(offset) => base + offset,
            };
            desc.ScratchAccelerationStructureData = scratchGpu;

            if jobs[*k].top && builtBlas
            {
                needBarrier = true;
                tlasBarrier = true;
            }
            if overlaps(&seenScratches, scratchGpu, scratchBytes)
                || overlaps(&seenDests, desc.DestAccelerationStructureData, resultBytes)
            {
                needBarrier = true;
                scratchBarrier = true;
            }
            if needBarrier
            {
                l4.ResourceBarrier(&[uav_barrier()]);
                crate::System::DebugMode::record_rt_barrier(tlasBarrier, scratchBarrier);
                builtBlas = false;
                seenDests.clear();
                seenScratches.clear();
            }

            seenDests.push((
                desc.DestAccelerationStructureData,
                desc.DestAccelerationStructureData.saturating_add(resultBytes),
            ));
            seenScratches.push((scratchGpu, scratchGpu.saturating_add(scratchBytes)));

            let info = slot.map(|s| {
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                    DestBuffer: postGpu + 8 * u64::from(s),
                    InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                }
            });
            l4.BuildRaytracingAccelerationStructure(desc, info.as_ref().map(std::slice::from_ref));
            if !jobs[*k].top
            {
                builtBlas = true;
            }
        }
        l4.ResourceBarrier(&[uav_barrier()]);
    }

    for (dest, resource, gpu, span, holds) in &tops
    {
        shown_built(l, *dest, resource, *gpu, span, holds);
    }
    give_sizes(l, post.as_ref(), &jobs, &descs);
    if let Some(scratch) = &scratch
    {
        l.keep(scratch);
    }
    drop(jobs);
    passes
}

#[inline]
fn job_geometry_signature(job: &Job) -> u64
{
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    mix(u64::from(job.top));
    if job.top
    {
        mix(u64::from(job.count));
        return h;
    }
    mix(job.geometries.len() as u64);
    for g in &job.geometries
    {
        mix(g.Type.0 as u64);
        mix(g.Flags.0 as u64);
        let t = unsafe { g.Anonymous.Triangles };
        mix(u64::from(t.VertexCount));
        mix(u64::from(t.IndexCount));
        mix(t.VertexFormat.0 as u64);
        mix(t.IndexFormat.0 as u64);
        mix(u64::from(t.Transform3x4 != 0));
    }
    h
}

pub(in crate::Graphics::Lighting::RayTracing) fn post_build(qwords: u64) -> Option<Arc<PostBuild>>
{
    let (resource, data) = host()?
        .shared_scratch(crate::Graphics::HostMemory::Pool::RayTracing, qwords * 8)
        .or_else(|| {
            C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
            None
        })?;
    crate::Graphics::Host::name(&resource, || "host ray tracing: compacted sizes".into());
    unsafe { std::ptr::write_bytes(data, 0, qwords as usize * 8) };
    Some(Arc::new(PostBuild { resource, data }))
}

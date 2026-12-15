use super::*;

pub(in crate::Graphics::Lighting::RayTracing) fn record_jobs(ready: &Ready, l: &HostList, mut jobs: Vec<Job>, rehydrate: bool) -> bool {
    let _zone = crate::Profiling::zone!("ray tracing: host structure builds recorded");
    let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else {
        return false;
    };
    place_transforms(l, &mut jobs);
    if jobs.is_empty() {
        return false;
    }

    let decoded: u64 = jobs
        .iter()
        .flat_map(|j| {
            let indices = j.decodes.iter().map(|d| decoded_indices(d.2));
            indices.chain(
                j.positions
                    .iter()
                    .map(|p| (u64::from(p.2) * 12).next_multiple_of(256)),
            )
        })
        .sum();
    let mut passes = false;
    let mut written: Vec<ID3D12Resource> = Vec::new();
    if decoded > 0
        && let Some(out) = buffer(
            decoded,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            "ray tracing decoded inputs",
        )
    {
        // SAFETY: a live buffer.
        let base = unsafe { out.GetGPUVirtualAddress() };
        let mut at = 0u64;
        if jobs.iter().any(|j| !j.decodes.is_empty()) {
            ready.decode.bind(l);
        }
        for job in &mut jobs {
            for &(g, (source, bias), triangles, swap) in &job.decodes {
                // SAFETY: an open list, live buffers (the copy is held by the list).
                unsafe {
                    let constants = [triangles, u32::from(swap), bias as u32, 0];
                    l.list
                        .SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                    l.list.SetComputeRootShaderResourceView(1, source);
                    l.list.SetComputeRootUnorderedAccessView(2, base + at);
                    l.list
                        .Dispatch(triangles.div_ceil(2).div_ceil(64).max(1), 1, 1);
                    job.geometries[g].Anonymous.Triangles.IndexBuffer = base + at;
                }
                at += decoded_indices(triangles);
                C[C_DECODED].fetch_add(1, Ordering::Relaxed);
            }
        }
        if jobs.iter().any(|j| !j.positions.is_empty()) {
            ready.positions.bind(l);
        }
        for job in &mut jobs {
            for &(g, (source, bias), vertices, stride) in &job.positions {
                // SAFETY: an open list, live buffers (the copy is held by the list).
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
                C[C_POSITIONS].fetch_add(1, Ordering::Relaxed);
                C[C_POSITION_VERTICES].fetch_add(u64::from(vertices), Ordering::Relaxed);
            }
        }
        passes = true;
        written.push(out);
    } else if decoded > 0 {
        jobs.retain(|j| {
            if j.decodes.is_empty() && j.positions.is_empty() {
                return true;
            }
            map().as_mut().and_then(|m| gone(m, j.dest));
            false
        });
    }

    let mut tables: Vec<(usize, ID3D12Resource, Arc<Holds>, Arc<Vec<Arc<Range>>>)> = Vec::new();
    for (k, job) in jobs.iter_mut().enumerate() {
        if job.top {
            job.array = instance_array(job);
        }
        let Some((source, bias)) = job.instances else {
            continue;
        };
        let Some(array) = job.array.clone() else {
            continue;
        };
        let Some(out) = buffer(
            u64::from(job.count) * 64,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            "ray tracing instances",
        ) else {
            continue;
        };
        let live = live();
        let (table, offsets, holds) = (&live.table, &live.offsets, live.holds.clone());
        let ranges = live.ranges.clone();
        let bytes = (table.len() as u64 * 8).max(16);
        let Some((table_gpu, data)) = l.scratch(bytes) else {
            continue;
        };
        // SAFETY: `bytes` of upload memory the list holds; the table fits.
        unsafe {
            std::ptr::copy_nonoverlapping(table.as_ptr().cast::<u8>(), data, table.len() * 8)
        };
        let bytes = (offsets.len() as u64 * 4).max(16);
        let Some((offsets_gpu, data)) = l.scratch(bytes) else {
            continue;
        };
        // SAFETY: `bytes` of upload memory the list holds; the offsets fit.
        unsafe {
            std::ptr::copy_nonoverlapping(offsets.as_ptr().cast::<u8>(), data, offsets.len() * 4)
        };
        ready.copies.instances.bind(l);
        l.hold(Box::new(array.clone()));
        let array_gpu = ready.copies.gpu + array.at;
        // SAFETY: an open list, live buffers.
        unsafe {
            let constants = [job.count, (table.len() / 2) as u32, bias, 0];
            l.list
                .SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            l.list
                .SetComputeRootShaderResourceView(1, source - u64::from(bias));
            l.list.SetComputeRootShaderResourceView(2, table_gpu);
            l.list.SetComputeRootShaderResourceView(3, offsets_gpu);
            l.list
                .SetComputeRootUnorderedAccessView(4, out.GetGPUVirtualAddress());
            l.list.SetComputeRootUnorderedAccessView(
                5,
                ready.counts.GetGPUVirtualAddress()
                    + u64::from(crate::ShaderIr::Emit::Sites::RT_COUNTS) * 4,
            );
            l.list.SetComputeRootUnorderedAccessView(6, array_gpu);

            l.list.ResourceBarrier(&[uav_barrier()]);
            l.list.Dispatch(job.count.div_ceil(64), 1, 1);
        }
        l.keep(&ready.counts);
        POS[X_ARRAYS].fetch_add(1, Ordering::Relaxed);
        passes = true;
        tables.push((k, out.clone(), holds, ranges));
        written.push(out);
    }
    if !written.is_empty() {
        let mut barriers = vec![uav_barrier()];
        barriers.extend(written.iter().map(|w| {
            transition(
                w,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )
        }));
        // SAFETY: an open list, live buffers in unordered access.
        unsafe { l.list.ResourceBarrier(&barriers) };
        for w in &written {
            l.keep(w);
        }
    }

    let mut descs = Vec::new();

    let mut scratch_at: Vec<Result<u64, u64>> = Vec::new();
    let mut scratch_len = 0u64;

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
    {
        let mut tc = 0usize;
        for (k, job) in jobs.iter_mut().enumerate() {
            while tc < tables.len() && tables[tc].0 < k {
                tc += 1;
            }
            let instances = tables.get(tc).filter(|t| t.0 == k);
            if job.top && job.count > 0 && job.array.is_none() {
                map().as_mut().and_then(|m| gone(m, job.dest));
                continue;
            }
            if job.top && job.count > 0 && instances.is_none() {
                Refusal::NoCopy.count();
                map().as_mut().and_then(|m| gone(m, job.dest));
                continue;
            }

            let mapped = map().as_ref().and_then(|m| m.get(&job.dest)).map(|s| {
                (
                    s.top,
                    s.updatable,
                    s.size,
                    s.resource.clone(),
                    s.gpu,
                    s.lease.clone(),
                )
            });
            let mut flags = job.flags;
            let update = flags & 0x20 != 0;
            if update && !mapped.as_ref().is_some_and(|s| s.0 == job.top && s.1) {
                C[C_UPDATE_WITHOUT].fetch_add(1, Ordering::Relaxed);
                flags &= !0x20;
            }
            // SAFETY: a live buffer.
            let instance_descs = instances.map_or(0, |t| unsafe { t.1.GetGPUVirtualAddress() });
            let inputs = host_inputs(job.top, flags, job.count, &job.geometries, instance_descs);
            let info = job.info;
            let updating = flags & 0x20 != 0;
            let compactable = flags & ALLOW_COMPACTION != 0;

            let placed = match &job.block {
                Some(block) => Some((block.clone(), job.dest, None)),
                None => match mapped.filter(|s| {
                    s.0 == job.top && s.2 >= info.ResultDataMaxSizeInBytes && s.5.is_some()
                }) {
                    Some(s) => {
                        C[C_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                        Some((s.3, s.4, s.5))
                    }
                    None => Lease::take(info.ResultDataMaxSizeInBytes)
                        .map(|l| (l.resource.clone(), l.gpu, Some(Arc::new(l)))),
                },
            };
            let mut m = map();
            let m = m.get_or_insert_with(BTreeMap::new);
            let Some((resource, gpu, lease)) = placed else {
                gone(m, job.dest);
                continue;
            };

            if let Some((_, spanned)) = &job.span {
                let full = info.ResultDataMaxSizeInBytes;
                let writes = if updating {
                    m.get(&job.dest).map_or(full, |s| s.size)
                } else {
                    full
                };
                if writes > *spanned {
                    C[C_LARGER].fetch_add(1, Ordering::Relaxed);
                    gone(m, job.dest);
                    continue;
                }
            }
            let need = if updating {
                info.UpdateScratchDataSizeInBytes
            } else {
                info.ScratchDataSizeInBytes
            };
            match job.scratch {
                Some((_, range)) if need > range => {
                    C[C_SCRATCH_SHORT].fetch_add(1, Ordering::Relaxed);
                    gone(m, job.dest);
                    continue;
                }
                Some((at, _)) => scratch_at.push(Ok(at)),
                None => {
                    scratch_at.push(Err(scratch_len));
                    scratch_len += need.max(1).next_multiple_of(256);
                }
            }

            let size = match &lease {
                Some(l) => l.len,
                None if updating => m
                    .get(&job.dest)
                    .map_or(info.ResultDataMaxSizeInBytes, |s| s.size),
                None => info.ResultDataMaxSizeInBytes,
            };
            l.keep(&resource);
            let span = job.span.as_ref().map(|s| s.0.clone());
            keep_span(l, &span);

            if let Some(lease) = &lease {
                l.hold(Box::new(lease.clone()));
            }
            let holds = instances.map(|t| t.2.clone());
            if let Some(h) = &holds {
                keep_holds(l, h);
            }
            let ranges = instances.map(|t| t.3.clone());
            if let Some(r) = &ranges {
                l.hold(Box::new(r.clone()));
            }

            let range = if job.top {
                job.array.clone()
            } else {
                let (len, triangles) = copy_len(&job.geometries);
                let own = m
                    .get(&job.dest)
                    .filter(|s| s.gpu == gpu)
                    .and_then(|s| s.range.clone())
                    .filter(|r| r.len >= len);
                let range = if triangles == 0 {
                    None
                } else if let Some(own) = own {
                    POS[X_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                    Some(own)
                } else {
                    allocate(len, triangles, false)
                };
                if let Some(r) = &range {
                    writes.push((k, r.clone()));
                }
                range
            };

            let slot = post.as_ref().filter(|_| compactable).map(|p| {
                slots += 1;
                (p.clone(), slots - 1)
            });
            let at = slot.as_ref().map(|s| s.1);
            if job.top {
                tops.push((job.dest, resource.clone(), gpu, span.clone(), holds.clone()));
            }

            if updating && m.get(&job.dest).is_some_and(Structure::resized) {
                C[C_UPDATE_RESIZED].fetch_add(1, Ordering::Relaxed);
            }
            let (compacted, updated) = if updating {
                (m.get(&job.dest).and_then(|s| s.compacted.clone()), slot)
            } else {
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
            let counter = match (rehydrate, job.top, updating) {
                (true, ..) => C_REHYDRATES,
                (_, true, _) => C_TOPS,
                (_, _, true) => C_UPDATES,
                _ => C_BUILDS,
            };
            C[counter].fetch_add(1, Ordering::Relaxed);
        }
    }
    if descs.is_empty() {
        return passes;
    }

    SCRATCH_MOST.fetch_max(scratch_len, Ordering::Relaxed);
    let scratch = if scratch_len == 0 {
        None
    } else {
        let Some(scratch) = buffer(
            scratch_len,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            "ray tracing scratch",
        ) else {
            let mut m = map();
            for (_, k, _) in &descs {
                m.as_mut().and_then(|m| gone(m, jobs[*k].dest));
            }
            return passes;
        };
        Some(scratch)
    };
    // SAFETY: a live buffer.
    let base = scratch
        .as_ref()
        .map_or(0, |s| unsafe { s.GetGPUVirtualAddress() });

    let mut before = vec![uav_barrier()];
    if let Some(p) = &post {
        before.push(transition(
            &p.resource,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        ));
    }
    // SAFETY: an open list; the post-build buffer is new, in the common state.
    unsafe { l4.ResourceBarrier(&before) };
    static RT_BUILD_NAME: std::sync::OnceLock<std::sync::Arc<str>> = std::sync::OnceLock::new();
    l.used_pipeline(
        RT_BUILD_NAME.get_or_init(|| std::sync::Arc::from("[layer: host ray-tracing builds]")),
    );

    if !writes.is_empty() {
        write_copies(&ready.copies, l, &jobs, &writes);
        passes = true;
    }
    crate::Graphics::CardZones::own(l, "layer: ray-tracing structure builds");
    // SAFETY: an open list; the structures, scratch and inputs live while the list holds

    unsafe {
        let post_gpu = post
            .as_ref()
            .map_or(0, |p| p.resource.GetGPUVirtualAddress());
        let mut built_blas = false;
        let mut seen_scratch_inline = [0u64; 16];
        let mut seen_scratch_len = 0usize;
        let mut seen_scratch_overflow: Vec<u64> = Vec::new();
        for ((desc, k, slot), at) in descs.iter_mut().zip(&scratch_at) {
            let mut need_barrier = false;
            let mut tlas_barrier = false;
            let mut scratch_barrier = false;
            if jobs[*k].top && built_blas {
                need_barrier = true;
                tlas_barrier = true;
                built_blas = false;
            }
            desc.ScratchAccelerationStructureData = match *at {
                Ok(title) => {
                    let already_seen = seen_scratch_inline[..seen_scratch_len].contains(&title)
                        || seen_scratch_overflow.contains(&title);
                    if already_seen {
                        need_barrier = true;
                        scratch_barrier = true;
                        seen_scratch_len = 0;
                        seen_scratch_overflow.clear();
                    }
                    if seen_scratch_len < seen_scratch_inline.len() {
                        seen_scratch_inline[seen_scratch_len] = title;
                        seen_scratch_len += 1;
                    } else {
                        seen_scratch_overflow.push(title);
                    }
                    title
                }
                Err(offset) => base + offset,
            };
            if need_barrier {
                l4.ResourceBarrier(&[uav_barrier()]);
                crate::System::DebugMode::record_rt_barrier(tlas_barrier, scratch_barrier);
            }
            let info = slot.map(
                |s| D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                    DestBuffer: post_gpu + 8 * u64::from(s),
                    InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                },
            );
            l4.BuildRaytracingAccelerationStructure(desc, info.as_ref().map(std::slice::from_ref));
            if !jobs[*k].top {
                built_blas = true;
            }
        }
        l4.ResourceBarrier(&[uav_barrier()]);
    }
    for (dest, resource, gpu, span, holds) in &tops {
        shown_built(l, *dest, resource, *gpu, span, holds);
    }
    give_sizes(l, post.as_ref(), &jobs, &descs);
    if let Some(scratch) = &scratch {
        l.keep(scratch);
    }
    drop(jobs);
    passes
}

pub(in crate::Graphics::Lighting::RayTracing) const ALLOW_COMPACTION: u32 =
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION.0 as u32;

pub(in crate::Graphics::Lighting::RayTracing) fn post_build(qwords: u64) -> Option<Arc<PostBuild>> {
    let (resource, data) = host()?
        .shared_scratch(crate::Graphics::HostMemory::Pool::RayTracing, qwords * 8)
        .or_else(|| {
            C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
            None
        })?;
    crate::Graphics::Host::name(&resource, || "host ray tracing: compacted sizes".into());
    // SAFETY: the mapping of a buffer of that many bytes.
    unsafe { std::ptr::write_bytes(data, 0, qwords as usize * 8) };
    Some(Arc::new(PostBuild { resource, data }))
}

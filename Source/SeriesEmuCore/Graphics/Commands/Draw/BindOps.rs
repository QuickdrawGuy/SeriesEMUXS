use super::*;

impl State
{
    pub(crate) fn bind(&mut self, list: &HostList, p: &HostPipeline, compute: bool) -> bool
    {
        let _zone = crate::Profiling::zone_fine!("draw: bind (pipeline, roots, tables)");

        if list.pass_state_left()
        {
            self.set_again(list);
        }
        let pso = p.pso.as_raw() as usize;
        if compute || crate::Graphics::CardZones::draws_by_pipeline()
        {
            crate::Graphics::CardZones::mark(list, pso as u64, || {
                crate::Graphics::CardZones::pipeline(p)
            });
        }
        else
        {
            crate::Graphics::CardZones::mark(list, self.targets_key | 2, || self.targets_name());
        }

        let l = &list.list;
        self.ensure_heaps(list);

        let root = p.root.as_raw() as usize;
        if self.host_roots[usize::from(compute)] != root
        {
            unsafe {
                if compute
                {
                    l.SetComputeRootSignature(&p.root);
                }
                else
                {
                    l.SetGraphicsRootSignature(&p.root);
                }
            }
            self.host_roots[usize::from(compute)] = root;
            self.sent.begin(compute);
        }

        if self.host_pipeline != pso
        {
            unsafe { l.SetPipelineState(&p.pso) };
            self.host_pipeline = pso;
            list.used_pipeline(&p.name);
            list.keep(&p.pso);
            list.keep(&p.root);
        }

        for stage in &p.stages
        {
            let t = stage.translated();
            let meta = stage.meta();
            let plan = &stage.plan;

            if stage.walks_listed
            {
                crate::Graphics::RayTracing::walks_bound(&stage.shader.hash);
            }
            if stage.heap_structures
                && !crate::Graphics::RayTracing::heap_structures(list, &stage.shader.hash)
            {
                return false;
            }
            if plan.memory && !plan.structures
            {
                crate::Graphics::RayTracing::walks_unbuilt(&stage.shader.hash);
            }

            STORES.set(meta.stores);

            let mut made = if plan.lists
            {
                CAST_USE.with_borrow_mut(CastUse::clear);
                let mut m = std::mem::take(&mut self.scratch.made);
                m.clear();
                m
            }
            else
            {
                Vec::new()
            };
            let listView = if plan.lists
            {
                match self.table_lists(list, t, plan, compute, &mut made)
                {
                    Some(view) => Some(view),
                    None =>
                    {
                        made.clear();
                        made.push((0, u32::MAX));
                        None
                    }
                }
            }
            else
            {
                if !plan.table_used.is_empty()
                {
                    self.sampler_tables(list, &plan.table_used, compute);
                }
                None
            };
            STORES.set(true);

            if plan.lists && made.iter().any(|m| m.1 == u32::MAX)
            {
                self.scratch.made = made;
                once!(
                    "draw: dropped, its tables' lists could not be made (a table nothing described, no scratch memory or \
                     no free slot)"
                );
                return false;
            }

            let writes = meta.stores;
            let memory = if plan.memory
            {
                let writesAddr = writes && meta.stores_by_address;
                let Some(ready) = self.memory_ready(list, compute, writesAddr) else
                {
                    if plan.lists
                    {
                        self.scratch.made = made;
                    }
                    once!(
                        "draw: dropped, its shader reads title memory by address and no view heap holds its views"
                    );
                    return false;
                };
                Some(ready)
            }
            else
            {
                None
            };

            if let Some((param, dwords)) = stage.user_data
            {
                let count = dwords as usize;
                let hasLists = plan.lists && !made.is_empty();
                let mut stackVals = [0u32; 64];
                let mut heapVals = if count > 64
                {
                    let mut v = std::mem::take(&mut self.scratch.values);
                    v.clear();
                    v.resize(count, 0);
                    v
                }
                else
                {
                    Vec::new()
                };
                let values: &mut [u32] = if count <= 64
                {
                    &mut stackVals[..count]
                }
                else
                {
                    &mut heapVals
                };

                for u in &t.host.user_data
                {
                    if u.root == RootType::Other(crate::ShaderIr::Emit::USER_VIEW_BIAS)
                    {
                        let roots = if compute { &self.compute } else { &self.graphics };
                        values[u.index as usize] =
                            view_bias(roots, &self.upload_blocks, u.slot, |a| {
                                self.memo.find(a, 1, Asker::ViewBias)
                            });
                        continue;
                    }
                    if let RootType::Other(kind) = u.root
                    {
                        values[u.index as usize] =
                            self.host_word(compute, kind, u.slot, u.dword, memory.as_ref());
                        continue;
                    }
                    values[u.index as usize] = if hasLists && u.root == RootType::Table
                    {
                        match made.iter().find(|m| m.0 == u.slot)
                        {
                            Some(&(_, offset)) => offset,
                            None => self.user_value(compute, u.slot, u.root, u.dword),
                        }
                    }
                    else
                    {
                        self.user_value(compute, u.slot, u.root, u.dword)
                    };
                }

                unsafe { self.sent.constants(list, compute, param, values) };
                if count > 64
                {
                    self.scratch.values = heapVals;
                }
            }
            if plan.lists
            {
                self.scratch.made = made;
            }

            /*Root CBVs*/
            for &(slot, param) in &stage.root_cbvs
            {
                let Some(&Root::View(address, size)) =
                    self.roots_ref(compute).get(usize::from(slot))
                else
                {
                    once!(slot, "root view: a shader reads one the title did not set");
                    continue;
                };
                let block = self
                    .upload_view(list, address)
                    .map(|(_, _, gpu, _)| gpu)
                    .filter(|gpu| (gpu & 255) == 0);
                let Some(gpu) = block.or_else(|| root_view(list, &mut self.memo, address, size))
                else
                {
                    continue;
                };
                unsafe { self.sent.set(list, compute, param, Arg::Cbv, gpu) };
            }

            /*Root SRVs*/
            let mut arrays = [None; crate::ShaderIr::Emit::Sites::RTAS_VIEWS as usize];
            for &(slot, param) in &stage.root_srvs
            {
                if slot == crate::ShaderIr::Emit::SLOT_MEMORY
                {
                    if let Some(m) = &memory
                    {
                        unsafe { self.sent.set(list, compute, param, Arg::Srv, m.directory) };
                    }
                    continue;
                }
                if crate::ShaderIr::Emit::Sites::is_rtas_slot(slot)
                {
                    let k = u32::from(slot - crate::ShaderIr::Emit::Sites::SLOT_RTAS);
                    let title = plan.structure_user[k as usize]
                        .and_then(|(s, dword)| self.structure_view_address(compute, s, dword));
                    let Some((gpu, array)) =
                        crate::Graphics::RayTracing::structure(list, title, &stage.shader.hash, k)
                    else
                    {
                        return false;
                    };
                    arrays[k as usize] = Some(array);
                    unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) };
                    continue;
                }
                if slot == crate::ShaderIr::Emit::SLOT_TABLES
                {
                    if let Some(handle) = listView
                    {
                        unsafe { self.sent.set(list, compute, param, Arg::Table, handle.ptr) };
                    }
                    continue;
                }
                if slot == crate::ShaderIr::Emit::SLOT_STRIDES
                {
                    match self.heap_buffers(list)
                    {
                        Some(gpu) => unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) },
                        None => once!("view heap: a shader picks buffers from one that is not set"),
                    }
                    continue;
                }
                if slot == crate::ShaderIr::Emit::SLOT_SHIFTS
                {
                    match self.view_shifts(list)
                    {
                        Some(gpu) => unsafe { self.sent.set(list, compute, param, Arg::Srv, gpu) },
                        None => once!("view heap: a shader reads buffers through one that is not set"),
                    }
                    continue;
                }
                let Some(&Root::View(address, size)) =
                    self.roots_ref(compute).get(usize::from(slot))
                else
                {
                    once!(slot, "root view: a shader reads one the title did not set");
                    if !root_srv_at(&mut self.sent, list, None, param, compute)
                    {
                        return false;
                    }
                    continue;
                };
                let gpu = self.root_srv(list, address, size, plan.biased(slot));
                if !root_srv_at(&mut self.sent, list, gpu, param, compute)
                {
                    return false;
                }
            }

            /*Root UAVs*/
            for &(slot, param) in &stage.root_uavs
            {
                if crate::Graphics::RayTracing::is_positions_slot(slot)
                {
                    let gpu = match crate::Graphics::RayTracing::instances_view(slot)
                    {
                        Some(k) => arrays[k],
                        None => crate::Graphics::RayTracing::pool(),
                    };
                    let Some(gpu) = gpu else
                    {
                        once!(
                            slot,
                            "dispatch: dropped, its shader reads positions the host side does not have (or its structure view is not bound)"
                        );
                        return false;
                    };
                    unsafe { self.sent.set(list, compute, param, Arg::Uav, gpu) };
                    continue;
                }
                if slot == crate::ShaderIr::Emit::Sites::SLOT_RT_COUNTS
                {
                    let Some(gpu) = crate::Graphics::RayTracing::counters() else
                    {
                        return false;
                    };
                    unsafe { self.sent.set(list, compute, param, Arg::Uav, gpu) };
                    continue;
                }
                if slot == crate::ShaderIr::Emit::SLOT_FAULTS
                {
                    if let Some(m) = &memory
                    {
                        unsafe { self.sent.set(list, compute, param, Arg::Uav, m.faults) };
                    }
                    continue;
                }
                let address = match self.roots_ref(compute).get(usize::from(slot))
                {
                    Some(&Root::View(address, _)) => Some(address),
                    _ =>
                    {
                        once!(
                            slot,
                            "root view: a shader writes through one the title did not set"
                        );
                        None
                    }
                };
                if !self.root_uav(list, address, param, compute, writes)
                {
                    return false;
                }
            }
        }
        true
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn root_uav(
        &mut self,
        list: &HostList,
        address: Option<u64>,
        param: u32,
        compute: bool,
        writes: bool,
    ) -> bool
    {
        const UNORDERED: i32 = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0;
        let ready = |a: u64, s: &std::sync::Arc<crate::Graphics::Shadow::Shadow>| {
            let len = s.left(a);
            s.refresh(list, a, len, Ask::sizeless(Who::RootUav));
            if writes
            {
                s.gpu_writes(list, a, len);
            }
        };

        let heap = match self.heaps[0]
        {
            0 => None,
            h => Some(crate::Graphics::Descriptor::heap(h as This)),
        };
        let Some((heap, host)) = heap.and_then(|h| Some((h, h.host()?))) else
        {
            once!("draw: dropped, a root UAV without a bound view heap");
            return false;
        };

        let key = (std::ptr::from_ref(heap) as usize, address.unwrap_or(0), 0);
        if let Some(&(index, ref shadow)) = self.root_uav_slots.get(&key)
        {
            if let (Some(a), Some(s)) = (address, shadow)
            {
                ready(a, s);
            }
            let handle = host.gpu_handle(index);
            unsafe { self.sent.set(list, compute, param, Arg::Table, handle.ptr) };
            return true;
        }

        let shadow = address.and_then(|a| {
            let s = crate::Graphics::Shadow::find(a, 1)?;
            if s.host_shape().1.0 & UNORDERED == 0
            {
                once!("root UAV: of a buffer whose host copy shaders cannot write");
                return None;
            }
            Some((a, s))
        });
        let Some(index) = host.dynamic(1) else
        {
            return false;
        };
        self.dynamic.push((key.0, index, 1));
        if let Some((a, s)) = &shadow
        {
            let base = unsafe { s.buffer.GetGPUVirtualAddress() };
            let offset = s.gpu(*a) - base;
            let bias = offset & 15;
            let len = s.left(*a);
            host.raw_uav_at(index, &s.buffer, offset - bias, len + bias);
            ready(*a, s);
        }
        else
        {
            host.null_raw_uav_at(index);
        }
        self.root_uav_slots
            .insert(key, (index, shadow.map(|(_, s)| s)));

        let handle = host.gpu_handle(index);
        unsafe { self.sent.set(list, compute, param, Arg::Table, handle.ptr) };
        true
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn root_srv(
        &mut self,
        list: &HostList,
        address: u64,
        size: u64,
        biased: bool,
    ) -> Option<u64>
    {
        if crate::Graphics::Shadow::in_null_page(address)
        {
            return None;
        }
        let (gpu, offset) = if self.in_upload_block(address)
        {
            let Some((_, offset, gpu, _)) = self.upload_view(list, address) else
            {
                return None;
            };
            (gpu, offset)
        }
        else
        {
            let Some(s) = self.memo.find(address, 1, Asker::RootSrv) else
            {
                return None;
            };
            refresh_root_srv(list, &s, address, size, s.left(address));
            let gpu = s.gpu(address);
            let base = unsafe { s.buffer.GetGPUVirtualAddress() };
            (gpu, gpu - base)
        };
        match (biased, offset & 15)
        {
            (true, bias) => Some(gpu - bias),
            (false, 0) => Some(gpu),
            (false, _) =>
            {
                once!(
                    address = format_args!("{address:#x}"),
                    "root SRV: not on 16 bytes, it reads zeros"
                );
                None
            }
        }
    }

    #[inline]
    pub(in crate::Graphics::Commands::Draw) fn view_shifts(
        &mut self,
        list: &HostList,
    ) -> Option<u64>
    {
        let fast =
            crate::Graphics::RenderFast::heap_table(&self.fast_tables[1], list.id(), self.heaps);
        if let crate::Graphics::RenderFast::Fast::Answer(gpu) = fast
        {
            return Some(gpu);
        }
        let heap = self
            .heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| crate::Graphics::Descriptor::heap(h as This))
            .find(|h| !h.samplers())?;
        let host = heap.host()?;
        let gpu = host.shifts_gpu()?;
        crate::Graphics::RenderFast::heap_table_fill(
            &mut self.fast_tables[1],
            fast,
            list.id(),
            self.heaps,
            gpu,
        );
        let asked = (list.id(), gpu);
        if self.heap_tables[1] == asked
        {
            return Some(gpu);
        }
        self.heap_tables[1] = asked;

        if let Some(buffer) = host.shifts_buffer()
            && list.first_use(buffer.as_raw() as usize)
        {
            list.keep(buffer);
        }
        Some(gpu)
    }
}

use super::*;

impl FastPass {
    pub(in crate::Graphics::Pipelines::ReflectFast) fn bind_cpu_uav(
        &self,
        device: &ID3D12Device,
        tex: &ID3D12Resource,
        format: DXGI_FORMAT,
        mip_slice: u32,
    ) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        let slot = self.next.fetch_add(1, Ordering::Relaxed) % SLOTS;
        let offset = (slot * self.step) as usize;
        let cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu_start + offset,
        };
        let desc = uav_desc_2d(format, mip_slice);
        // SAFETY: live device, texture, and dedicated non-shader-visible CPU heap slot.
        unsafe {
            device.CreateUnorderedAccessView(tex, None::<&ID3D12Resource>, Some(&desc), cpu);
        }
        cpu
    }

    pub(in crate::Graphics::Pipelines::ReflectFast) fn bind_uav(
        &self,
        device: &ID3D12Device,
        tex: &ID3D12Resource,
        format: DXGI_FORMAT,
        mip_slice: u32,
    ) -> (D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE) {
        let slot = self.next.fetch_add(1, Ordering::Relaxed) % SLOTS;
        let offset = (slot * self.step) as usize;
        let cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu_start + offset,
        };
        let gpu_cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.gpu_cpu_start + offset,
        };
        let gpu = D3D12_GPU_DESCRIPTOR_HANDLE {
            ptr: self.gpu_start + u64::from(slot * self.step),
        };
        let desc = uav_desc_2d(format, mip_slice);
        // SAFETY: live device, texture, and dedicated heap slots.
        unsafe {
            device.CreateUnorderedAccessView(tex, None::<&ID3D12Resource>, Some(&desc), cpu);
            device.CreateUnorderedAccessView(tex, None::<&ID3D12Resource>, Some(&desc), gpu_cpu);
        }
        (cpu, gpu)
    }

    pub(in crate::Graphics::Pipelines::ReflectFast) fn record_zero_clear(
        &self,
        device: &ID3D12Device,
        list: &HostList,
        tex: &ID3D12Resource,
        format: DXGI_FORMAT,
        mip_slice: u32,
        in_heap_gpu: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
    ) -> ClearEffect {
        let clear = [0.0f32; 4];
        if let Some(gpu) = in_heap_gpu {
            let cpu = self.bind_cpu_uav(device, tex, format, mip_slice);
            // SAFETY: open list, tex in UNORDERED_ACCESS layout, `gpu` resides

            unsafe {
                list.list
                    .ClearUnorderedAccessViewFloat(gpu, cpu, tex, &clear, &[]);
            }
            crate::Graphics::Barriers::uav_wait(list);
            ClearEffect::Preserved
        } else {
            let (cpu, gpu) = self.bind_uav(device, tex, format, mip_slice);
            // SAFETY: open list, tex in UNORDERED_ACCESS layout, `gpu` in bound `gpu_heap`.
            unsafe {
                list.list.SetDescriptorHeaps(&[Some(self.gpu_heap.clone())]);
                list.list
                    .ClearUnorderedAccessViewFloat(gpu, cpu, tex, &clear, &[]);
            }
            crate::Graphics::Barriers::uav_wait(list);
            ClearEffect::HeapChanged
        }
    }

    pub(in crate::Graphics::Pipelines::ReflectFast) fn compute(&self, device: &ID3D12Device) -> Option<&ComputePass> {
        self.compute
            .get_or_init(|| {
                make_compute(device)
                    .inspect_err(
                        |e| tracing::warn!(error = %e, "reflection fast compute pass unavailable"),
                    )
                    .ok()
            })
            .as_ref()
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::Graphics::Pipelines::ReflectFast) fn record_cells_fill(
        &self,
        device: &ID3D12Device,
        list: &HostList,
        tex: &ID3D12Resource,
        format: DXGI_FORMAT,
        mip_slice: u32,
        size: [u32; 2],
        cells: &ID3D12Resource,
        scale: f32,
        env: bool,
        in_heap_gpu: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
    ) -> ClearEffect {
        let Some(cp) = self.compute(device) else {
            return self.record_zero_clear(device, list, tex, format, mip_slice, in_heap_gpu);
        };
        let (gpu, effect) = if let Some(gpu) = in_heap_gpu {
            (gpu, ClearEffect::ComputeState)
        } else {
            let (_cpu, gpu) = self.bind_uav(device, tex, format, mip_slice);
            // SAFETY: open list and shader-visible fallback heap.
            unsafe { list.list.SetDescriptorHeaps(&[Some(self.gpu_heap.clone())]) };
            (gpu, ClearEffect::HeapChanged)
        };
        let words = [scale.to_bits(), size[0], size[1], 1u32];
        let pso = if env { &cp.env_clear } else { &cp.room_clear };
        // SAFETY: an open list, tex in UNORDERED_ACCESS layout, cells UAV buffer.
        unsafe {
            list.list.SetComputeRootSignature(&cp.root);
            list.list
                .SetComputeRoot32BitConstants(0, 4, words.as_ptr().cast(), 0);
            list.list.SetComputeRootDescriptorTable(1, gpu);
            list.list
                .SetComputeRootUnorderedAccessView(2, cells.GetGPUVirtualAddress());
            list.list.SetPipelineState(pso);
            list.list
                .Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
        }
        crate::Graphics::Barriers::uav_wait(list);
        effect
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::Graphics::Pipelines::ReflectFast) fn record_room_clamp(
        &self,
        device: &ID3D12Device,
        list: &HostList,
        tex: &ID3D12Resource,
        format: DXGI_FORMAT,
        mip_slice: u32,
        size: [u32; 2],
        cells: &ID3D12Resource,
        cap: f32,
        in_heap_gpu: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
    ) -> ClearEffect {
        let Some(cp) = self.compute(device) else {
            return ClearEffect::None;
        };
        let (gpu, effect) = if let Some(gpu) = in_heap_gpu {
            (gpu, ClearEffect::ComputeState)
        } else {
            let (_cpu, gpu) = self.bind_uav(device, tex, format, mip_slice);
            // SAFETY: open list and shader-visible fallback heap.
            unsafe { list.list.SetDescriptorHeaps(&[Some(self.gpu_heap.clone())]) };
            (gpu, ClearEffect::HeapChanged)
        };
        let words = [cap.to_bits(), size[0], size[1], 0u32];
        crate::Graphics::Barriers::uav_wait(list);
        // SAFETY: an open list, tex in UNORDERED_ACCESS layout, cells UAV buffer.
        unsafe {
            list.list.SetComputeRootSignature(&cp.root);
            list.list
                .SetComputeRoot32BitConstants(0, 4, words.as_ptr().cast(), 0);
            list.list.SetComputeRootDescriptorTable(1, gpu);
            list.list
                .SetComputeRootUnorderedAccessView(2, cells.GetGPUVirtualAddress());
            list.list.SetPipelineState(&cp.room_clamp);
            list.list
                .Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
        }
        crate::Graphics::Barriers::uav_wait(list);
        effect
    }
}

pub(in crate::Graphics::Pipelines::ReflectFast) const UNORDERED_ACCESS: u32 = 0x8;

pub(crate) fn clear_u31(
    list: &HostList,
    resource: This,
    mip_slice: u32,
    in_heap_gpu: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
    mode_override: Option<FastClearMode>,
) -> ClearEffect {
    let mode = mode_override.unwrap_or_else(fast_clear_mode);
    if mode == FastClearMode::Off {
        return ClearEffect::None;
    }
    let (Some(host), Some(pass)) = (host(), pass()) else {
        return ClearEffect::None;
    };
    let Some(tex) = crate::Graphics::Resource::host_resource(resource) else {
        return ClearEffect::None;
    };
    // SAFETY: live resource.
    let desc = unsafe { tex.GetDesc() };
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.Format.0 != 26
        || desc.SampleDesc.Count != 1
        || !desc
            .Flags
            .contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
        || desc.Width == 0
        || desc.Height == 0
        || mip_slice >= u32::from(desc.MipLevels)
    {
        return ClearEffect::None;
    }
    let w = ((desc.Width as u32) >> mip_slice).max(1);
    let h = (desc.Height >> mip_slice).max(1);
    crate::Graphics::List::uses(list, resource, UNORDERED_ACCESS);
    list.keep(tex);
    let (stat_idx, effect) = match mode {
        FastClearMode::Off => return ClearEffect::None,
        FastClearMode::Zero => (
            0,
            pass.record_zero_clear(&host.device, list, tex, desc.Format, mip_slice, in_heap_gpu),
        ),
        FastClearMode::Room(scale) => {
            if let Some(cells) = crate::Graphics::Ambient::cells_buffer() {
                list.keep(cells);
                (
                    1,
                    pass.record_cells_fill(
                        &host.device,
                        list,
                        tex,
                        desc.Format,
                        mip_slice,
                        [w, h],
                        cells,
                        scale,
                        false,
                        in_heap_gpu,
                    ),
                )
            } else {
                (
                    0,
                    pass.record_zero_clear(
                        &host.device,
                        list,
                        tex,
                        desc.Format,
                        mip_slice,
                        in_heap_gpu,
                    ),
                )
            }
        }
        FastClearMode::Env(scale) => {
            if let Some(cells) = crate::Graphics::Ambient::cells_buffer() {
                list.keep(cells);
                (
                    2,
                    pass.record_cells_fill(
                        &host.device,
                        list,
                        tex,
                        desc.Format,
                        mip_slice,
                        [w, h],
                        cells,
                        scale,
                        true,
                        in_heap_gpu,
                    ),
                )
            } else {
                (
                    0,
                    pass.record_zero_clear(
                        &host.device,
                        list,
                        tex,
                        desc.Format,
                        mip_slice,
                        in_heap_gpu,
                    ),
                )
            }
        }
    };
    note_stat(stat_idx, effect);
    effect
}

pub(crate) fn clamp_u31(
    list: &HostList,
    resource: This,
    mip_slice: u32,
    cap: f32,
    in_heap_gpu: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
) -> ClearEffect {
    if cap <= 0.0 {
        return ClearEffect::None;
    }
    let (Some(host), Some(pass), Some(cells)) =
        (host(), pass(), crate::Graphics::Ambient::cells_buffer())
    else {
        return ClearEffect::None;
    };
    let Some(tex) = crate::Graphics::Resource::host_resource(resource) else {
        return ClearEffect::None;
    };
    // SAFETY: live resource.
    let desc = unsafe { tex.GetDesc() };
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.Format.0 != 26
        || desc.SampleDesc.Count != 1
        || !desc
            .Flags
            .contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
        || desc.Width == 0
        || desc.Height == 0
        || mip_slice >= u32::from(desc.MipLevels)
    {
        return ClearEffect::None;
    }
    let w = ((desc.Width as u32) >> mip_slice).max(1);
    let h = (desc.Height >> mip_slice).max(1);
    crate::Graphics::List::uses(list, resource, UNORDERED_ACCESS);
    list.keep(tex);
    list.keep(cells);
    let effect = pass.record_room_clamp(
        &host.device,
        list,
        tex,
        desc.Format,
        mip_slice,
        [w, h],
        cells,
        cap,
        in_heap_gpu,
    );
    if effect != ClearEffect::None {
        note_stat(3, effect);
    }
    effect
}

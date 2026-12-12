use super::*;

impl State {
pub(in crate::Graphics::Commands::Draw) fn set_again(&mut self, list: &HostList) {
        self.host_pipeline = 0;
        self.host_roots = [0; 2];
        self.host_heaps = [0; 2];
        self.input_vertex = None;
        self.input_index = None;
        if self.targets_set {
            self.targets_viewed(list);
        } else {
            // SAFETY: an open list.
            unsafe { list.list.OMSetRenderTargets(0, None, false, None) };
        }
        if self.topology_set {
            emit_topology(list, self.topology);
        }
        if !self.viewports.is_empty() {
            crate::Graphics::Draw::viewports(list, &self.viewports);
        }
        if !self.scissors.is_empty() {
            crate::Graphics::Draw::scissors(list, &self.scissors);
        }
        if let Some(factor) = self.blend {
            crate::Graphics::Draw::blend_factor(list, Some(&factor));
        }
        if let Some(reference) = self.stencil {
            crate::Graphics::Draw::stencil_ref(list, reference);
        }
        if let Some([min, max]) = self.depth_bounds {
            crate::Graphics::Draw::depth_bounds(list, min, max);
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn user_value(&self, compute: bool, slot: u8, root: RootType, dword: u32) -> u32 {
        match (self.roots_ref(compute).get(usize::from(slot)), root) {
            (Some(Root::Table(handle)), RootType::Table) => match self.heap_of(*handle) {
                Some(heap) => (handle - heap.start) as u32,
                None => {
                    once!(
                        handle = format_args!("{handle:#x}"),
                        "descriptor table: outside the bound heaps, read as 0"
                    );
                    0
                }
            },
            (Some(Root::Constants(c)), RootType::Constants) => {
                c.get(dword as usize).copied().unwrap_or(0)
            }

            (_, RootType::Other(_)) => 0,
            _ => {
                once!(
                    slot,
                    ?root,
                    "root argument: a shader reads one the title did not set, it reads 0"
                );
                0
            }
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn structure_view_address(&self, compute: bool, slot: u8, dword: u32) -> Option<u64> {
        let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(slot)) else {
            return None;
        };
        crate::Graphics::Descriptor::view(table + u64::from(dword) * 4)
            .as_ref()
            .and_then(crate::Graphics::Bvh::structure_view)
    }

    pub(in crate::Graphics::Commands::Draw) fn host_word(
        &self,
        compute: bool,
        kind: u32,
        slot: u8,
        dword: u32,
        memory: Option<&crate::Graphics::Memory::Ready>,
    ) -> u32 {
        use crate::ShaderIr::Emit::{
            USER_GROUP_BASE, USER_MEMORY_BASE, USER_QUAD_MASK, USER_VIEW_ADDRESS, USER_VIEW_BIAS,
        };

        if kind == USER_GROUP_BASE {
            return 0;
        }

        if kind == USER_QUAD_MASK {
            return self.quad_bits;
        }
        if kind == USER_MEMORY_BASE {
            return memory.map_or(0, |m| m.base);
        }
        if kind == USER_VIEW_BIAS {
            return view_bias(self.roots_ref(compute), &self.upload_blocks, slot, |a| {
                crate::Graphics::Shadow::find(a, 1)
            });
        }
        if kind == crate::ShaderIr::Emit::Sites::USER_RTAS_HEAP
            || kind.wrapping_sub(crate::ShaderIr::Emit::Sites::USER_RTAS)
                < u32::from(crate::ShaderIr::Emit::Sites::RTAS_VIEWS)
        {
            return 0;
        }
        if kind != USER_VIEW_ADDRESS && kind != USER_VIEW_ADDRESS + 1 {
            once!(
                kind,
                "host value: a shader reads one this build does not know, it reads 0"
            );
            return 0;
        }

        let view = match self.roots_ref(compute).get(usize::from(slot)) {
            Some(&Root::Table(table)) => crate::Graphics::Descriptor::view(table + u64::from(dword) * 4),
            _ => None,
        };
        let address = view
            .as_ref()
            .and_then(|view| {
                crate::Graphics::Descriptor::Host::buffer_range(view)
                    .map(|range| range.0)
                    .or_else(|| crate::Graphics::Bvh::structure_view(view))
            })
            .unwrap_or(0);
        if address == 0 {
            once!(slot, dword, view = ?view, "buffer view address: a shader takes it of a view that is not there, it reads 0");
        }
        if kind == USER_VIEW_ADDRESS {
            address as u32
        } else {
            (address >> 32) as u32
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn memory_ready(
        &mut self,
        list: &HostList,
        compute: bool,
        writes: bool,
    ) -> Option<crate::Graphics::Memory::Ready> {
        let heap = match self.heaps[0] {
            0 => None,
            h => crate::Graphics::Descriptor::heap(h as This).host(),
        }?;
        let mut addresses = std::mem::take(&mut self.scratch.addresses);
        let mut constants = std::mem::take(&mut self.scratch.constants);
        addresses.clear();
        constants.clear();
        for root in self.roots_ref(compute) {
            match root {
                Root::View(address, _) => addresses.push(*address),
                Root::Constants(values) => constants.extend_from_slice(values),
                _ => {}
            }
        }
        let ready = crate::Graphics::CpuCost::timed(crate::Graphics::CpuCost::MEMORY, || {
            crate::Graphics::Memory::ready(list, heap, &addresses, &constants, writes)
        });
        self.scratch.addresses = addresses;
        self.scratch.constants = constants;
        ready
    }

    pub(in crate::Graphics::Commands::Draw) fn heap_of(&self, handle: u64) -> Option<&'static crate::Graphics::Descriptor::Heap> {
        self.heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| crate::Graphics::Descriptor::heap(h as This))
            .find(|h| h.index(handle).is_some())
    }

    pub(in crate::Graphics::Commands::Draw) fn prepare(&mut self, list: &HostList, indexed: bool) -> bool {
        self.prepare_for(list, indexed, false)
    }

    pub(in crate::Graphics::Commands::Draw) fn prepare_for(&mut self, list: &HostList, indexed: bool, mesh: bool) -> bool {
        if crate::Graphics::Pipeline::is_skipped(self.pipeline as This) {
            return false;
        }
        let Some(p) = crate::Graphics::Pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        if p.compute || p.mesh != mesh {
            once!(
                mesh,
                "draw: a draw or mesh dispatch with another kind of pipeline is dropped"
            );
            return false;
        }
        if p.rects && self.topology != RECTANGLES {
            once!("rectangle pipeline: drawn with another topology");
        }
        let p = self.quad_pipeline(p);
        if !self.bind(list, p, false) {
            return false;
        }
        if !self.input_buffers(list, p.slots, indexed) {
            return false;
        }
        self.targets_used(list);
        true
    }

    pub(in crate::Graphics::Commands::Draw) fn input_buffers(&mut self, list: &HostList, slots: u32, indexed: bool) -> bool {
        let l = &list.list;

        let at = (
            list.refresh_key(),
            crate::Graphics::Descriptor::Stage::seq(),
            crate::Graphics::Frame::current(),
        );
        let vertex_key = (at.0, at.1, at.2, slots);
        let index_key = (at.0, at.1, at.2, 0);
        let vertex_stands = self.input_vertex == Some(vertex_key);
        let index_stands = !indexed || self.input_index == Some(index_key);

        for (index, shadow, address, len) in &self.input_copies {
            let (stands, who) = if *index {
                (indexed && index_stands, Who::Index)
            } else {
                (vertex_stands, Who::Vertex)
            };
            if stands {
                shadow.used_by(list, *address, *len, Ask::sized(who, *len));
            }
        }
        if !vertex_stands {
            self.input_vertex = None;
            self.input_copies.retain(|c| c.0);

            let mut whole = true;
            let mut views = [D3D12_VERTEX_BUFFER_VIEW::default(); 32];
            let mut count = 0;
            for (slot, (view, &v)) in views.iter_mut().zip(&self.vertex).enumerate() {
                if slots & 1 << slot == 0 {
                    continue;
                }
                count = slot + 1;
                if v.address == 0 || v.size == 0 {
                    continue;
                }
                let Some(shadow) = self.memo.find(v.address, u64::from(v.size), Asker::Vertex)
                else {
                    whole = false;
                    continue;
                };
                shadow.refresh(
                    list,
                    v.address,
                    u64::from(v.size),
                    Ask::sized(Who::Vertex, u64::from(v.size)),
                );
                *view = D3D12_VERTEX_BUFFER_VIEW {
                    BufferLocation: shadow.gpu(v.address),
                    SizeInBytes: v.size,
                    StrideInBytes: v.stride,
                };
                self.input_copies
                    .push((false, shadow, v.address, u64::from(v.size)));
            }
            // SAFETY: an open list; the views name live host buffers.
            unsafe {
                if count > 0 {
                    l.IASetVertexBuffers(0, Some(&views[..count]));
                }
            }
            if whole {
                self.input_vertex = Some(vertex_key);
            }
        }
        if !index_stands {
            self.input_index = None;
            self.input_copies.retain(|c| !c.0);
            let v = self.index;
            let Some(shadow) = self.memo.find(v.address, u64::from(v.size), Asker::Index) else {
                return false;
            };
            shadow.refresh(
                list,
                v.address,
                u64::from(v.size),
                Ask::sized(Who::Index, u64::from(v.size)),
            );
            let view = D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: shadow.gpu(v.address),
                SizeInBytes: v.size,
                Format: DXGI_FORMAT(v.format as i32),
            };
            // SAFETY: an open list; the view names a live host buffer.
            unsafe { l.IASetIndexBuffer(Some(&view)) };
            self.input_copies
                .push((true, shadow, v.address, u64::from(v.size)));
            self.input_index = Some(index_key);
        }
        true
    }

    pub(in crate::Graphics::Commands::Draw) fn targets_used(&mut self, list: &HostList) {
        const RENDER_TARGET: u32 = 0x4;
        let depth_state = if self.depth == 0 { 0 } else { self.depth_state };
        if self.targets_noted == Some((list.uses_key(), depth_state)) {
            return;
        }
        for &t in &self.targets {
            crate::Graphics::List::uses(list, t as This, RENDER_TARGET);
        }
        if self.depth != 0 {
            crate::Graphics::List::uses(list, self.depth as This, depth_state);
        }
        self.targets_noted = Some((list.uses_key(), depth_state));
    }


    pub(in crate::Graphics::Commands::Draw) fn ensure_heaps(&mut self, list: &HostList) {
        if self.host_heaps != self.heaps {
            let heaps: Vec<Option<ID3D12DescriptorHeap>> = self
                .heaps
                .iter()
                .filter(|&&h| h != 0)
                .filter_map(|&h| crate::Graphics::Descriptor::heap(h as This).host())
                .map(|h| Some(h.heap.clone()))
                .collect();
            heaps.iter().flatten().for_each(|h| list.keep(h));
            // SAFETY: an open list and shader-visible heaps.
            unsafe { list.list.SetDescriptorHeaps(&heaps) };
            self.host_heaps = self.heaps;
            self.host_roots = [0; 2];
        }
    }

    
}

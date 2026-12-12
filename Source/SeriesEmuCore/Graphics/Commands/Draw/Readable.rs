use super::*;

pub(in crate::Graphics::Commands::Draw) fn readable(
    list: &HostList,
    kind: ResourceType,
    view: &View,
    staged: Option<&crate::Graphics::Descriptor::Stage::Taken>,
) -> Option<Steady> {

    const UNORDERED_ACCESS: u32 = 0x8;

    if crate::Graphics::Descriptor::Stage::of_nothing(view) {
        return Some(Steady::Any);
    }
    let mut steady = None;

    let kept = staged.and_then(crate::Graphics::Descriptor::Stage::Taken::texture);
    let fresh_placed;
    let placed = match kept {
        Some(kept) => kept.placed.as_ref(),
        None => {
            fresh_placed = crate::Graphics::Descriptor::Host::placed_texture(view);
            fresh_placed.as_ref()
        }
    };
    let view = placed.unwrap_or(view);

    let fresh;
    let copy = match staged.and_then(crate::Graphics::Descriptor::Stage::Taken::answer) {
        Some((resolved, _stamp, _range)) => {
            resolved.0.used_again();
            Some(resolved)
        }

        None if kept.is_some() => None,
        None => {
            fresh = crate::Graphics::Descriptor::Host::buffer_copy(view);
            fresh
                .as_ref()
                .map(|(copy, address, len)| (&**copy, *address, *len))
        }
    };
    if let Some((shadow, address, len)) = copy {
        let who = match kind {
            ResourceType::Srv => Who::TableSrv,
            ResourceType::Uav => Who::TableUav,
            ResourceType::Cbv => Who::TableCbv,
            _ => Who::TableOther,
        };

        let declared = kind == ResourceType::Uav && !shadow.writes_stay();
        if shadow.only_held() {
            let _first = shadow.owned_use(list, address, len, Ask::sized(who, len));
            steady = match (shadow.uploaded(), declared) {
                (_, true) => None,
                (true, false) => Some(Steady::Object),
                (false, false) => Some(Steady::Held {
                    writes: shadow.writes_stay(),
                }),
            };
        } else {
            shadow.refresh(list, address, len, Ask::sized(who, len));
            if !declared {
                steady = Some(Steady::Read);
            }
        }
        if kind == ResourceType::Uav {
            if STORES.get() {
                shadow.gpu_writes(list, address, len);
            } else {
            }
        }
    }

    let mut asked = None;
    match (view, kind) {
        (View::Shader(resource, _), ResourceType::Srv) => {
            let this = *resource as This;

            let side = match kept {
                Some(kept) => &kept.side,
                None => &*asked.insert(crate::Graphics::Descriptor::Host::TextureSide::of(
                    view,
                    placed.is_some(),
                )),
            };

            let alias = side.alias.map(|source| source as This);
            let aliased =
                alias.is_some_and(|source| crate::Graphics::Texture::alias(list, this, source));

            let _ = aliased;
            if let Some(copy) = &side.copy {
                let written_here = side.cast && CAST_USE.with_borrow_mut(|c| c.read(*resource));
                if !written_here {
                    const SHADER_READ: u32 = 0x40 | 0x80;
                    list.uses(this, copy, SHADER_READ);
                }

                const DEPTH_STENCIL: u32 = 0x2;
                if placed.is_none() && alias.is_none() && copy.flags() & DEPTH_STENCIL == 0 {
                    steady = Some(Steady::Texture);
                }
            }
        }
        (View::Unordered(resource, _, _), ResourceType::Uav) => {

            let side = match kept {
                Some(kept) => &kept.side,
                None => &*asked.insert(crate::Graphics::Descriptor::Host::TextureSide::of(
                    view,
                    placed.is_some(),
                )),
            };
            if let Some(copy) = &side.copy {
                list.uses(*resource as This, copy, UNORDERED_ACCESS);
                match &side.twin {
                    Some(twin) => list.holds_twin(twin),
                    None => CAST_USE.with_borrow_mut(|c| c.wrote(*resource)),
                }
            }
        }
        _ => {}
    }
    steady
}

pub(in crate::Graphics::Commands::Draw) fn bound_view_text(view: Option<&View>) -> String {
    match view {
        None => "no view".into(),
        Some(v @ (View::Shader(r, _) | View::Unordered(r, _, _))) => {
            let kind = match v {
                View::Unordered(..) => "uav",
                _ => "srv",
            };
            match crate::Graphics::Resource::texture_extent(*r as This) {
                Some((width, height, depth, format)) => format!(
                    "{kind} texture {width}x{height}x{depth} f{format} of {r:#x}"
                ),
                None => format!(
                    "{kind} buffer {:?} of {r:#x}",
                    crate::Graphics::Descriptor::Host::buffer_range(v)
                ),
            }
        }
        Some(View::Placed(u, r, _)) => format!(
            "placed uav={u} dim {} {}x{} f{}",
            r[0],
            u64::from(r[4]) | u64::from(r[5]) << 32,
            r[6],
            r[8]
        ),
        Some(other) => format!("{other:?}"),
    }
}

pub(in crate::Graphics::Commands::Draw) const TRIANGLE_FAN: u32 = 6;

pub(in crate::Graphics::Commands::Draw) const RECTANGLES: u32 = 17;

pub(in crate::Graphics::Commands::Draw) const LINE_LOOP: u32 = 18;

pub(in crate::Graphics::Commands::Draw) const QUADS: u32 = 19;

pub(in crate::Graphics::Commands::Draw) const QUAD_STRIP: u32 = 20;

pub(in crate::Graphics::Commands::Draw) struct CastUse {
    pub(in crate::Graphics::Commands::Draw) written: Vec<usize>,

}

impl CastUse {
    pub(in crate::Graphics::Commands::Draw) fn clear(&mut self) {
        self.written.clear();
    }

    pub(in crate::Graphics::Commands::Draw) fn read(&mut self, texture: usize) -> bool {
        let written = self.written.contains(&texture);
        written
    }

    pub(in crate::Graphics::Commands::Draw) fn wrote(&mut self, texture: usize) {
        self.written.push(texture);
    }
}

pub(crate) fn viewports(list: &HostList, viewports: &[D3D12_VIEWPORT]) {
    // SAFETY: an open list.
    unsafe { list.list.RSSetViewports(viewports) };
}

pub(crate) fn scissors(list: &HostList, rects: &[RECT]) {
    // SAFETY: an open list.
    unsafe { list.list.RSSetScissorRects(rects) };
}

pub(crate) fn blend_factor(list: &HostList, factor: Option<&[f32; 4]>) {
    // SAFETY: an open list.
    unsafe { list.list.OMSetBlendFactor(factor) };
}

pub(crate) fn stencil_ref(list: &HostList, reference: u32) {
    // SAFETY: an open list.
    unsafe { list.list.OMSetStencilRef(reference) };
}

pub(crate) fn depth_bounds(list: &HostList, min: f32, max: f32) {
    if crate::Graphics::Host::host().is_some_and(|h| h.depth_bounds()) {
        // SAFETY: an open list7 (which inherits list1) on a device that supports
        // depth bounds.
        unsafe { list.list7.OMSetDepthBounds(min, max) };
    }
}

pub(in crate::Graphics::Commands::Draw) fn emit_topology(list: &HostList, topology: u32) {
    let host = match topology {
        RECTANGLES => 4,
        TRIANGLE_FAN | LINE_LOOP | QUADS | QUAD_STRIP => {
            once!(
                topology,
                "topology: a console topology is drawn as a triangle list"
            );
            4
        }
        t => t,
    };
    // SAFETY: an open list.
    unsafe {
        list.list
            .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(host as i32))
    };
}

#[inline]
pub(in crate::Graphics::Commands::Draw) fn sky_miss_layer_left_out(layer: u32) -> bool {
    layer == crate::Graphics::Ambient::MISS_OPAQUE
}

#[inline]
pub(in crate::Graphics::Commands::Draw) fn ambient_depth_barrier_before() -> D3D12_GLOBAL_BARRIER {
    D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_DEPTH_STENCIL
            | D3D12_BARRIER_SYNC_COMPUTE_SHADING
            | D3D12_BARRIER_SYNC_COPY,
        SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
    }
}

#[inline]
pub(in crate::Graphics::Commands::Draw) fn ambient_depth_barrier_after() -> D3D12_GLOBAL_BARRIER {
    D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
    }
}

pub(in crate::Graphics::Commands::Draw) fn record_global_barrier(list: &HostList, barrier: D3D12_GLOBAL_BARRIER) {
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_GLOBAL,
        NumBarriers: 1,
        Anonymous: D3D12_BARRIER_GROUP_0 {
            pGlobalBarriers: &barrier,
        },
    };
    // SAFETY: `list.list7` is an open enhanced-barrier list and `barrier` outlives the call.
    unsafe { list.list7.Barrier(&[group]) };
}

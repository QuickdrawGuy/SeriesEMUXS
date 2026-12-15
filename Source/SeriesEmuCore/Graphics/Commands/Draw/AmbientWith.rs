use super::*;

impl State {
pub(in crate::Graphics::Commands::Draw) fn ambient_with(
        &mut self,
        list: &HostList,
        p: &HostPipeline,
        role: crate::Graphics::Ambient::Role,
        seed: bool,
    ) -> bool {
        use crate::Graphics::Ambient::{
            AIR, ALPHA, DEPTH, LIGHT, MISS_DEPTH, MISS_LIGHT, MissNote, RADIANCE, REFLECT_FLOAT,
            REFLECT_PACKED, Role, Views,
        };
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
            DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT,
            DXGI_FORMAT_R24G8_TYPELESS, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32_TYPELESS,
            DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G8X24_TYPELESS,
        };
        let Some(used) = p.stages.first().map(|s| &s.meta().used) else {
            return false;
        };
        let layer = match role {
            Role::Miss => self.miss_layer(p),
            _ => 0,
        };
        if role == Role::Miss
            && !(layer == crate::Graphics::Ambient::MISS_OPAQUE
                || (crate::Graphics::Ambient::specular_alpha()
                    && layer == crate::Graphics::Ambient::MISS_ALPHA))
        {
            crate::Graphics::Ambient::note_miss(MissNote::Water);
            return false;
        }
        let heap_key = self.heaps[0];
        if heap_key == 0 {
            return false;
        }
        let Some(host_heap) = crate::Graphics::Descriptor::heap(heap_key as This).host() else {
            return false;
        };
        self.ensure_heaps(list);

        if role == Role::Reflect {
            let fits_2d = |d: &D3D12_RESOURCE_DESC, fmt| {
                d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                    && d.Format == fmt
                    && d.DepthOrArraySize == 1
                    && d.SampleDesc.Count == 1
                    && d.Width >= 160
                    && d.Height >= 90
            };
            let mut ran = false;
            if let Some((desc, _, slot, table, off, raw)) =
                self.find_table_entry(used, ResourceType::Uav, REFLECT_PACKED)
                && fits_2d(&desc, DXGI_FORMAT_R32_UINT)
                && let Some(handle) =
                    self.resolve_ambient_handle(heap_key, host_heap, slot, table, off, &raw)
            {
                let size = [desc.Width as u32, desc.Height];
                ran |= crate::Graphics::Ambient::clamp_reflect_after(
                    list,
                    &Views {
                        image: handle,
                        depth: handle,
                        size,
                        slices: 1,
                        depth_size: size,
                    },
                    true,
                );
            }
            if let Some((desc, _, slot, table, off, raw)) =
                self.find_table_entry(used, ResourceType::Uav, REFLECT_FLOAT)
                && fits_2d(&desc, DXGI_FORMAT_R11G11B10_FLOAT)
                && let Some(handle) =
                    self.resolve_ambient_handle(heap_key, host_heap, slot, table, off, &raw)
            {
                let size = [desc.Width as u32, desc.Height];
                ran |= crate::Graphics::Ambient::clamp_reflect_after(
                    list,
                    &Views {
                        image: handle,
                        depth: handle,
                        size,
                        slices: 1,
                        depth_size: size,
                    },
                    false,
                );
            }
            return ran;
        }

        let at = match role {
            Role::Resolve => LIGHT,
            Role::Radiance => RADIANCE,
            Role::Air => AIR,
            Role::Alpha => ALPHA,
            Role::Reflect => unreachable!(),
            Role::Miss => MISS_LIGHT,
        };

        fn stencil_view(view: Option<&View>) -> bool {
            let resolved = view.map(|v| {
                crate::Graphics::Descriptor::Host::placed_texture(v).unwrap_or_else(|| v.clone())
            });
            match resolved {
                Some(View::Shader(_, Some(d))) => {
                    matches!(crate::Graphics::Resource::pc_format(d[0]), 22 | 47)
                        || (d[1] == 4 && d[6] == 1)
                }
                _ => false,
            }
        }
        let stencil_at = |state: &Self, (slot, offset): (u8, u32)| {
            let Some(Root::Table(table)) = state.roots_ref(true).get(usize::from(slot)) else {
                return false;
            };
            stencil_view(crate::Graphics::Descriptor::view(table + u64::from(offset) * 4).as_ref())
        };
        let depth_like = |d: &D3D12_RESOURCE_DESC| {
            d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                && matches!(
                    d.Format,
                    DXGI_FORMAT_R32_TYPELESS
                        | DXGI_FORMAT_D32_FLOAT
                        | DXGI_FORMAT_R32G8X24_TYPELESS
                        | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
                        | DXGI_FORMAT_R24G8_TYPELESS
                        | DXGI_FORMAT_D24_UNORM_S8_UINT
                )
        };
        let scan = |state: &Self,
                    kind: ResourceType,
                    fits: &dyn Fn(&D3D12_RESOURCE_DESC) -> bool| {
            used.iter()
                .filter(|u| u.kind == kind && u.root == RootType::Table)
                .filter(|u| {
                    kind != ResourceType::Srv || !stencil_at(state, (u.slot, u.table_offset_dwords))
                })
                .filter_map(|u| state.find_table_entry(used, kind, (u.slot, u.table_offset_dwords)))
                .find(|(desc, ..)| fits(desc))
        };

        let image_entry = match role {
            Role::Miss => self
                .find_table_entry(used, ResourceType::Uav, at)
                .or_else(|| {
                    scan(self, ResourceType::Uav, &|d| {
                        d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && d.Format.0 == 26
                    })
                }),
            Role::Alpha => self
                .find_table_entry(used, ResourceType::Uav, at)
                .filter(|(d, ..)| {
                    d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D
                        && matches!(
                            d.Format,
                            DXGI_FORMAT_R11G11B10_FLOAT | DXGI_FORMAT_R16G16B16A16_FLOAT
                        )
                }),
            _ => self.find_table_entry(used, ResourceType::Uav, at),
        };

        let image = image_entry.and_then(|(desc, res, slot, table, off, raw)| {
            let handle =
                self.resolve_ambient_handle(heap_key, host_heap, slot, table, off, &raw)?;
            Some((desc, res, handle, raw))
        });

        if role == Role::Resolve
            && crate::Graphics::Ambient::neutral_level().is_some()
            && let Some((ref desc, _, handle, ref raw)) = image
        {
            let neutral_view = match crate::Graphics::Descriptor::Host::placed_texture(raw)
                .unwrap_or_else(|| raw.clone())
            {
                View::Unordered(_, _, words) => crate::Graphics::Ambient::neutral_uav(words.as_ref()),
                _ => false,
            };
            if neutral_view && crate::Graphics::Ambient::neutral_after(list, role, desc, handle) {
                return true;
            }
        }

        let usual_depth = |state: &Self, at: (u8, u32)| {
            if stencil_at(state, at) {
                static STENCIL: AtomicU64 = AtomicU64::new(0);
                if STENCIL.fetch_add(1, Ordering::Relaxed) == 0 {
                    tracing::info!(
                        ?role,
                        ?at,
                        "stand-in: the depth place names a stencil plane; another depth view of the tables is taken (counted once)"
                    );
                }
                None
            } else {
                state.find_table_entry(used, ResourceType::Srv, at)
            }
        };

        let depth = match role {
            Role::Resolve => {
                let found = usual_depth(self, DEPTH).or_else(|| {
                    let size = image.as_ref().map(|(d, ..)| (d.Width, d.Height));
                    scan(self, ResourceType::Srv, &|d| {
                        depth_like(d) && size == Some((d.Width, d.Height))
                    })
                });
                found.and_then(|(desc, res, slot, table, off, raw)| {
                    let handle =
                        self.resolve_ambient_handle(heap_key, host_heap, slot, table, off, &raw)?;
                    Some((desc, Some(res), handle))
                })
            }
            Role::Miss => {
                let found = usual_depth(self, MISS_DEPTH)
                    .filter(|(d, ..)| {
                        image.as_ref().is_some_and(|(i, ..)| {
                            d.Width.abs_diff(i.Width * 2) <= 1
                                && u64::from(d.Height).abs_diff(u64::from(i.Height) * 2) <= 1
                        })
                    })
                    .or_else(|| {
                        let half = image.as_ref().map(|(d, ..)| (d.Width, d.Height));
                        scan(self, ResourceType::Srv, &|d| {
                            depth_like(d)
                                && matches!(
                                    d.Format,
                                    DXGI_FORMAT_R32_TYPELESS
                                        | DXGI_FORMAT_D32_FLOAT
                                        | DXGI_FORMAT_R32G8X24_TYPELESS
                                        | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
                                )
                                && half.is_some_and(|(w, h)| {
                                    d.Width.abs_diff(w * 2) <= 1
                                        && u64::from(d.Height).abs_diff(u64::from(h) * 2) <= 1
                                })
                        })
                    })
                    .or_else(|| {
                        let (w, h) = image.as_ref().map(|(d, ..)| (d.Width, d.Height))?;
                        let Some(Root::Table(table)) = self.roots_ref(true).first() else {
                            return None;
                        };
                        let mut plain = None;
                        for offset in (0..1600u32).step_by(8) {
                            let Some(raw) = crate::Graphics::Descriptor::view(table + u64::from(offset) * 4) else {
                                continue;
                            };
                            if stencil_view(Some(&raw)) {
                                continue;
                            }
                            let resolved = crate::Graphics::Descriptor::Host::placed_texture(&raw).unwrap_or_else(|| raw.clone());
                            let View::Shader(resource, _) = resolved else {
                                continue;
                            };
                            let Some(host) = crate::Graphics::Resource::host_resource(resource as This) else {
                                continue;
                            };
                            // SAFETY: live resource.
                            let d = unsafe { host.GetDesc() };
                            let fits = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                                && d.Width.abs_diff(w * 2) <= 1
                                && u64::from(d.Height).abs_diff(u64::from(h) * 2) <= 1;
                            if !fits {
                                continue;
                            }
                            match d.Format {
                                DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => {
                                    static WIDE: AtomicU64 = AtomicU64::new(0);
                                    if WIDE.fetch_add(1, Ordering::Relaxed) == 0 {
                                        tracing::info!(
                                            offset,
                                            "reflections stand-in: the picture's depth taken from the frame's table (counted once)"
                                        );
                                    }
                                    return Some((d, resource, 0, *table, offset, raw));
                                }
                                DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT if plain.is_none() => {
                                    plain = Some((d, resource, 0, *table, offset, raw));
                                }
                                _ => {}
                            }
                        }
                        plain
                    });
                found.and_then(|(desc, res, slot, table, off, raw)| {
                    let handle =
                        self.resolve_ambient_handle(heap_key, host_heap, slot, table, off, &raw)?;
                    Some((desc, Some(res), handle))
                })
            }
            Role::Radiance | Role::Air | Role::Alpha | Role::Reflect => image
                .as_ref()
                .map(|(desc, _, handle, _)| (*desc, None, *handle)),
        };

        let without_depth = |of: &D3D12_RESOURCE_DESC, image: D3D12_GPU_DESCRIPTOR_HANDLE| {
            role == Role::Miss
                && of.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                && of.Format.0 == 26
                && crate::Graphics::Ambient::without_depth_with(
                    list,
                    &Views {
                        image,
                        depth: image,
                        size: [of.Width as u32, of.Height],
                        slices: 1,
                        depth_size: [of.Width as u32, of.Height],
                    },
                    seed,
                )
        };

        let (of, image, seen, depth_title, depth) = match (image, depth) {
            (Some((of, _, image, _)), Some((seen, depth_title, depth))) => {
                (of, image, seen, depth_title, depth)
            }
            (image, _) => {
                once!(?role, "no stand-in for the indirect light: other tables");
                let bound = image.is_some_and(|(of, _, image, _)| without_depth(&of, image));
                if role == Role::Miss {
                    crate::Graphics::Ambient::note_miss(if bound {
                        MissNote::Bound
                    } else {
                        MissNote::NotReady
                    });
                }
                return bound;
            }
        };

        let format_ok = match role {
            Role::Resolve | Role::Reflect => of.Format.0 == 42,
            Role::Alpha => matches!(of.Format.0, 26 | 10),
            _ => of.Format.0 == 26,
        };
        let volume = of.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
        let sizes = match role {
            Role::Miss => {
                matches!(
                    seen.Format,
                    DXGI_FORMAT_R32_TYPELESS
                        | DXGI_FORMAT_R32_FLOAT
                        | DXGI_FORMAT_D32_FLOAT
                        | DXGI_FORMAT_R32G8X24_TYPELESS
                        | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
                ) && seen.Width >= of.Width
                    && seen.Height >= of.Height
                    && seen.Width <= of.Width * 4
            }
            _ => (seen.Width, seen.Height) == (of.Width, of.Height),
        };
        if !format_ok || !sizes || volume != matches!(role, Role::Air | Role::Alpha) {
            once!(
                ?role,
                format = of.Format.0,
                "no stand-in for the indirect light: another image"
            );
            if without_depth(&of, image) {
                crate::Graphics::Ambient::note_miss(MissNote::Bound);
                return true;
            }
            if role == Role::Miss {
                crate::Graphics::Ambient::note_miss(MissNote::NotReady);
            }
            return false;
        }

        if let Some(resource) = depth_title {
            const SHADER_READ: u32 = 0x40 | 0x80;
            let state = if seen.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL) {
                DEPTH_READ | SHADER_READ
            } else {
                SHADER_READ
            };
            crate::Graphics::List::uses(list, resource as This, state);
            record_global_barrier(list, ambient_depth_barrier_before());
            self.targets_noted = None;
        }

        let ran = crate::Graphics::Ambient::after_with(
            list,
            role,
            &Views {
                image,
                depth,
                size: [of.Width as u32, of.Height],
                slices: u32::from(of.DepthOrArraySize),
                depth_size: [seen.Width as u32, seen.Height],
            },
            seed,
            false,
        );
        if ran && depth_title.is_some() {
            record_global_barrier(list, ambient_depth_barrier_after());
        }
        if ran && role == Role::Miss {
            crate::Graphics::Ambient::note_miss(MissNote::Ran(layer));
        }
        ran
    }







    pub(in crate::Graphics::Commands::Draw) fn program_text(&self, kind: &str) -> String {
        match crate::Graphics::Pipeline::host_pipeline(self.pipeline as This) {
            Some(p) => format!("{kind} {}", p.name),
            None => kind.to_owned(),
        }
    }






    pub(crate) fn dispatch_mesh(&mut self, list: &HostList, x: u32) {
        if self.masked_out() {
            return;
        }
        let ran = self.prepare_for(list, false, true)
            && match list.list.cast::<ID3D12GraphicsCommandList6>() {
                Ok(l6) => {
                    list.note_program(|| self.program_text("mesh"));
                    if x > crate::Graphics::Indirect::PART {
                        once!(
                            asked = x,
                            "mesh dispatch: group count exceeds D3D12 65,535 limit, clamping"
                        );
                    }
                    // SAFETY: an open list with everything set; D3D12 caps mesh

                    unsafe { l6.DispatchMesh(x.min(crate::Graphics::Indirect::PART), 1, 1) };
                    crate::System::DebugMode::record_draw();
                    DRAWN.fetch_add(1, Ordering::Relaxed);
                    true
                }
                Err(_) => false,
            };
        self.queried(list, ran);
        if !ran {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn roots_ref(&self, compute: bool) -> &Vec<Root> {
        if compute {
            &self.compute
        } else {
            &self.graphics
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn table_entry(&self, list: &HostList, u: &UsedResource, compute: bool) {
        let Some(Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
            return;
        };
        let handle = table + u64::from(u.table_offset_dwords) * 4;
        let Some(heap) = self.heap_of(handle) else {
            return;
        };
        let (Some(host), Some(index)) = (heap.host(), heap.index(handle)) else {
            return;
        };
        if let Some(view) = host.mirror(index, handle, true) {
            readable(list, u.kind, &view, None);
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn past_host(&self, u: &UsedResource, compute: bool) -> bool {
        let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
            return false;
        };
        let end = table + u64::from(u.table_offset_dwords) * 4;
        let Some(heap) = self.heap_of(table) else {
            return false;
        };
        let (Some(host), Some(index)) = (heap.host(), heap.index(end)) else {
            return false;
        };
        index >= host.count()
    }

    pub(in crate::Graphics::Commands::Draw) fn sampler_tables(&self, list: &HostList, used: &[UsedResource], compute: bool) {

        for u in used {
            let Some(&Root::Table(table)) = self.roots_ref(compute).get(usize::from(u.slot)) else {
                continue;
            };
            if self.heap_of(table).is_some_and(|h| h.samplers()) && !self.past_host(u, compute) {
                self.table_entry(list, u, compute);
            }
        }
    }

    pub(in crate::Graphics::Commands::Draw) fn table_lists(
        &mut self,
        list: &HostList,
        t: &crate::Graphics::Pipeline::Translated,
        plan: &crate::Graphics::Pipeline::Host::Plan,
        compute: bool,
        made: &mut Vec<(u8, u32)>,
    ) -> Option<D3D12_GPU_DESCRIPTOR_HANDLE> {
        let mut words = std::mem::take(&mut self.scratch.words);
        let mut starts = std::mem::take(&mut self.scratch.starts);
        let mut selected = std::mem::take(&mut self.scratch.selected);
        let mut twins = std::mem::take(&mut self.scratch.twins);
        let mut viewed = std::mem::take(&mut self.scratch.viewed);
        let mut kinds = std::mem::take(&mut self.scratch.kinds);
        words.clear();
        starts.clear();
        let lists = Lists {
            words: &mut words,
            starts: &mut starts,
            selected: &mut selected,
            twins: &mut twins,
            viewed: &mut viewed,
            kinds: &mut kinds,
        };
        let handle = crate::Graphics::CpuCost::timed(crate::Graphics::CpuCost::VIEWS, || {
            self.stage_lists(list, t, plan, compute, made, lists)
        });
        self.scratch.words = words;
        self.scratch.starts = starts;
        self.scratch.selected = selected;
        self.scratch.twins = twins;
        self.scratch.viewed = viewed;
        self.scratch.kinds = kinds;
        handle
    }

    
}

use super::*;

impl Read {
    pub(in crate::Graphics::Commands::Barriers) fn widen(&mut self) {
        for g in &mut self.kept {
            let before = *g;
            if g.sync[1] & SYNC_ALL == 0 && g.sync[1] & SYNC_EXECUTE_INDIRECT != 0 {
                g.sync[1] |= SYNC_COMPUTE_SHADING;
            }
            if g.access[1] != ACCESS_COMMON
                && g.access[1] != ACCESS_NO_ACCESS
                && g.access[1] & ACCESS_INDIRECT_ARGUMENT != 0
            {
                g.access[1] |= ACCESS_SHADER_RESOURCE;
            }
            self.widened += u32::from(*g != before);
        }
    }

    pub(in crate::Graphics::Commands::Barriers) fn host_access(&mut self) {
        for g in &mut self.kept {
            if !g.global_takes() {
                g.access = [ACCESS_COMMON, ACCESS_COMMON];
                self.any_access += 1;
            }
        }
    }

    pub(in crate::Graphics::Commands::Barriers) fn texture(&mut self, r: &TextureRecord) {
        use windows::core::Interface;
        let resource = r.resource as crate::Graphics::ComObjects::This;
        let Some((copy, twin)) = (!resource.is_null())
            .then(|| crate::Graphics::Resource::host_side(resource))
            .flatten()
        else {
            self.refused += 1;
            return;
        };

        if copy.rest().is_some() {
            return;
        }
        let depth_unordered = crate::Graphics::Resource::depth_and_unordered(resource);
        let [before, after] =
            [0, 1].map(|i| side(r.layout[i], r.access[i], r.sync[i], depth_unordered));
        let at = match self
            .copies
            .iter()
            .position(|c| std::sync::Arc::ptr_eq(c, &copy))
        {
            Some(at) => at,
            None => {
                self.copies.push(copy.clone());
                self.copies.len() - 1
            }
        };
        if let Some(twin) = twin {
            self.take(Global {
                sync: r.sync,
                access: r.access,
            });
            let unordered = |layout| {
                matches!(
                    layout,
                    LAYOUT_UNORDERED_ACCESS
                        | LAYOUT_DIRECT_UNORDERED_ACCESS
                        | LAYOUT_COMPUTE_UNORDERED_ACCESS
                )
            };
            let discard = (r.flags
                & windows::Win32::Graphics::Direct3D12::D3D12_TEXTURE_BARRIER_FLAG_DISCARD.0 as u32)
                != 0;
            if !discard {
                let [from, to] = r.layout;
                if unordered(to) && !unordered(from) && from != LAYOUT_UNDEFINED {
                    self.twins.push((true, at, twin, r.sub));
                } else if unordered(from) && !unordered(to) && to != LAYOUT_UNDEFINED {
                    self.twins.push((false, at, twin, r.sub));
                }
            }
        }
        self.textures.push(Texture {
            sync: [before.2, after.2],
            access: [before.1, after.1],
            layout: [before.0, after.0],
            resource: copy.texture.as_raw(),
            sub: r.sub,
            flags: r.flags,
        });
        self.says.push((at, written_layout(r.layout[1])));
    }

    pub(in crate::Graphics::Commands::Barriers) fn keep(&mut self, g: Global) {
        self.orders_indirect |= g.orders_indirect();
        self.kept.push(g);
    }

    pub(in crate::Graphics::Commands::Barriers) fn take(&mut self, g: Global) {
        let norm_sync = |s: u32| if s & SYNC_ALL != 0 { SYNC_ALL } else { s };
        if !g.known() {
            self.keep(FULL);
        } else if g.sync[0] == SYNC_NONE && g.sync[1] == SYNC_NONE {
            self.dropped[0] += 1;
        } else if g.sync[0] == SYNC_NONE {
            self.keep(Global {
                sync: [SYNC_ALL, norm_sync(g.sync[1])],
                access: [ACCESS_COMMON, ACCESS_COMMON],
            });
        } else if g.sync[1] == SYNC_NONE {
            self.keep(Global {
                sync: [norm_sync(g.sync[0]), SYNC_ALL],
                access: [ACCESS_COMMON, ACCESS_COMMON],
            });
        } else {
            self.keep(Global {
                sync: [norm_sync(g.sync[0]), norm_sync(g.sync[1])],
                access: g.access,
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    ClampAfter,

    CopyBefore,

    CopyBetween,

    CopyAfter,

}

impl Wait {
    pub(in crate::Graphics::Commands::Barriers) fn global(self) -> Global {
        match self {
            Wait::ClampAfter => Global {
                sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT],
                access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT],
            },
            Wait::CopyBefore => Global {
                sync: [SYNC_ALL, SYNC_COPY],
                access: [ACCESS_COMMON, ACCESS_COMMON],
            },
            Wait::CopyBetween => Global {
                sync: [SYNC_COPY, SYNC_COPY],
                access: [ACCESS_COPY_SOURCE, ACCESS_COPY_DEST],
            },
            Wait::CopyAfter => Global {
                sync: [SYNC_COPY, SYNC_ALL],
                access: [ACCESS_COPY_SOURCE | ACCESS_COPY_DEST, ACCESS_COMMON],
            },
        }
    }


}

pub(crate) fn wait(list: &HostList, wait: Wait) {
    record(&list.list7, &[wait.global()], &[]);
}

pub(in crate::Graphics::Commands::Barriers) fn record(list7: &ID3D12GraphicsCommandList7, globals: &[Global], textures: &[Texture]) {
    let mut groups = [
        D3D12_BARRIER_GROUP::default(),
        D3D12_BARRIER_GROUP::default(),
    ];
    let mut count = 0;
    if !globals.is_empty() {
        groups[count] = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: globals.len() as u32,
            Anonymous: D3D12_BARRIER_GROUP_0 {
                pGlobalBarriers: globals.as_ptr().cast(),
            },
        };
        count += 1;
    }
    if !textures.is_empty() {
        groups[count] = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_TEXTURE,
            NumBarriers: textures.len() as u32,
            Anonymous: D3D12_BARRIER_GROUP_0 {
                pTextureBarriers: textures.as_ptr().cast(),
            },
        };
        count += 1;
    }
    if crate::System::DebugMode::is_enabled() {
        if !globals.is_empty() {
            crate::System::DebugMode::record_global_barrier();
        }
        if !textures.is_empty() {
            crate::System::DebugMode::record_tex_barrier(textures.len() as u64);
            for t in textures {
                if t.flags
                    & windows::Win32::Graphics::Direct3D12::D3D12_TEXTURE_BARRIER_FLAG_DISCARD.0
                        as u32
                    != 0
                {
                    crate::System::DebugMode::record_discard_barrier();
                }
            }
        }
    }
    // SAFETY: an open list; `Global` has `D3D12_GLOBAL_BARRIER`'s layout

    unsafe { list7.Barrier(&groups[..count]) };
}

pub(crate) fn title_groups(list: &HostList, count: u32, groups: *const u8) -> bool {
    thread_local! {
        static READ: std::cell::RefCell<Read> = Default::default();
    }
    READ.with_borrow_mut(|read| {
        super::read(count, groups, read);
        read.widen();
        read.host_access();
        /*Promote SyncBefore/SyncAfter=SYNC_NONE so resources accessed earlier or later in the same ExecuteCommandLists scope remain synchronized (fixes D3D12 ERROR ID=1417).*/
        let access_for_layout = |layout: u32| -> u32 {
            match layout {
                LAYOUT_RENDER_TARGET => 0x8,
                LAYOUT_UNORDERED_ACCESS
                | LAYOUT_DIRECT_UNORDERED_ACCESS
                | LAYOUT_COMPUTE_UNORDERED_ACCESS => ACCESS_UNORDERED_ACCESS,
                LAYOUT_DEPTH_STENCIL_WRITE => ACCESS_DEPTH_STENCIL_WRITE,
                LAYOUT_DEPTH_STENCIL_READ => 0x40,
                LAYOUT_SHADER_RESOURCE
                | LAYOUT_DIRECT_SHADER_RESOURCE
                | LAYOUT_COMPUTE_SHADER_RESOURCE => ACCESS_SHADER_RESOURCE,
                LAYOUT_COPY_SOURCE | 22 | LAYOUT_COMPUTE_COPY_SOURCE => ACCESS_COPY_SOURCE,
                LAYOUT_COPY_DEST | 23 | LAYOUT_COMPUTE_COPY_DEST => ACCESS_COPY_DEST,
                LAYOUT_RESOLVE_DEST => 0x1000,
                LAYOUT_RESOLVE_SOURCE => 0x2000,
                LAYOUT_SHADING_RATE_SOURCE => 0x10000,
                _ => ACCESS_COMMON,
            }
        };
        for t in &mut read.textures {
            if t.sync[0] == SYNC_NONE {
                t.sync[0] = SYNC_ALL;
                if t.layout[0] != LAYOUT_UNDEFINED && t.access[0] == ACCESS_NO_ACCESS {
                    t.access[0] = access_for_layout(t.layout[0]);
                }
            }
            if t.sync[1] == SYNC_NONE {
                if t.layout[1] == LAYOUT_UNDEFINED {
                    t.layout[1] = LAYOUT_COMMON;
                    t.sync[1] = SYNC_ALL;
                    t.access[1] = ACCESS_COMMON;
                } else {
                    t.sync[1] = SYNC_ALL;
                    if t.access[1] == ACCESS_NO_ACCESS {
                        t.access[1] = access_for_layout(t.layout[1]);
                    }
                }
            }
        }
        for (texture, &(at, says)) in read.textures.iter().zip(&read.says) {
            list.stated(&read.copies[at], texture.sub, texture.layout[1], says);
        }
        for (_, at, twin, sub) in read.twins.iter().filter(|t| !t.0) {
            list.twin_out(&read.copies[*at], twin, *sub);
        }
        if !(read.kept.is_empty() && read.textures.is_empty()) {
            record(&list.list7, &read.kept, &read.textures);
        }
        for (_, at, twin, sub) in read.twins.iter().filter(|t| t.0) {
            list.twin_in(&read.copies[*at], twin, *sub);
        }

        read.textures.clear();
        read.copies.clear();
        read.twins.clear();
        read.orders_indirect
    })
}

pub(crate) fn title_transition(
    list: &HostList,
    resource: usize,
    subresource: u32,
    before: u32,
    after: u32,
) {
    let record = TextureRecord {
        sync: [SYNC_ALL, SYNC_ALL],
        access: [ACCESS_COMMON, ACCESS_COMMON],
        layout: [state_layout(before), state_layout(after)],
        resource,
        sub: [subresource, 0, 0, 0, 0, 0],
        flags: 0,
        _pad: 0,
    };
    let group = Group {
        kind: GROUP_TEXTURE,
        count: 1,
        records: std::ptr::from_ref(&record).cast(),
    };
    title_groups(list, 1, std::ptr::from_ref(&group).cast());
}

pub(crate) fn sync_wait(list: &HostList) {
    record(&list.list7, &[FULL], &[]);
}

pub(crate) fn uav_wait(list: &HostList) {
    record(&list.list7, &[UAV_WAIT], &[]);
}

pub(in crate::Graphics::Commands::Barriers) const UAV_WAIT: Global = Global {
    sync: [SYNC_ALL, SYNC_ALL],
    access: [ACCESS_UNORDERED_ACCESS, ACCESS_COMMON],
};

pub(crate) fn sync_on(list: &ID3D12GraphicsCommandList) -> windows::core::Result<()> {
    record(&list.cast()?, &[FULL], &[]);
    Ok(())
}

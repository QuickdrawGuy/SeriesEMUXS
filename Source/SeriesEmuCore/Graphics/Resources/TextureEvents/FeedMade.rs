use super::*;

#[cold]
#[inline(never)]
fn log_lock_excluded(resource: crate::Graphics::ComObjects::This, why: &str, mode: u8) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.load(Relaxed) < 16 && SAID.fetch_add(1, Relaxed) < 16 {
        tracing::debug!(
            resource = ?resource,
            shape = %crate::Graphics::Resource::shape(resource),
            mode,
            "texture events: a lock wrote a {why} texture the host writes; not uploaded (left out by design)"
        );
    }
}

#[cold]
#[inline(never)]
fn log_first_lock_write(
    resource: crate::Graphics::ComObjects::This,
    address: u64,
    flagged: bool,
    wrote: bool,
    mode: u8,
    host: &Option<Arc<crate::Graphics::Resource::HostTexture>>,
) {
    static NAMED: AtomicU64 = AtomicU64::new(0);
    if NAMED.load(Relaxed) < 64 && NAMED.fetch_add(1, Relaxed) < 64 {
        let seen = "(its creation chain: diagnostics builds)";
        tracing::debug!(
            resource = ?resource,
            at = format_args!("{address:#x}"),
            shape = %crate::Graphics::Resource::shape(resource),
            condition = match (flagged, wrote) {
                (true, true) => "its flags (target or unordered access) and a host copy or resolve into it",
                (true, false) => "its flags (target or unordered access)",
                _ => "a host copy or resolve into it (host_wrote)",
            },
            mode,
            host_copy = %host.as_ref().map_or_else(
                || "none yet (its making fills it)".to_string(),
                |h| format!("made, in host layouts {:?}", h.layouts())
            ),
            seen = %seen,
            "texture events: the first lock that writes a texture the host writes or wrote: its lock writes go into \
             its host copy from now on"
        );
    }
}

pub(in crate::Graphics::Resources::TextureEvents) fn lock_written(
    resource: crate::Graphics::ComObjects::This,
    mode: u8,
    flagged: bool,
    wrote: bool,
) {
    let Some((memory, desc)) = crate::Graphics::Resource::texture_memory(resource) else {
        return;
    };
    if let Some(why) = crate::Graphics::Resource::lock_excluded(resource) {
        add(LOCK_EXCLUDED, 1);
        log_lock_excluded(resource, why, mode);
        return;
    }
    let first = crate::Graphics::Resource::follow_locks(resource);
    let address = memory as u64;

    with_objects(|o| {
        let p = o.filled.entry(address).or_default();
        p.fill = Fill::Unmap;
        p.told = true;
    });
    let host = crate::Graphics::Resource::host_copy_made(resource);
    if wrote {
        add(LOCK_OF_HOST_WROTE, 1);
    }
    if first {
        log_first_lock_write(resource, address, flagged, wrote, mode, &host);
    }
    let Some(host) = host else {
        add(LOCK_NO_HOST, 1);
        return;
    };
    let t = crate::Graphics::Resource::AtAddress {
        resource,
        placed: false,
        desc,
        host: Some(host),
    };
    feed(address, vec![t], Fill::Unmap, &LOCK_COUNTS, 0);
}

pub(crate) fn object_made(
    resource: crate::Graphics::ComObjects::This,
    host: &Arc<crate::Graphics::Resource::HostTexture>,
) {
    if crate::Graphics::Texture::host_wrote(resource as usize) {
        add(MADE_HOST_WROTE, 1);
        return;
    }
    let Some((memory, desc)) = crate::Graphics::Resource::texture_memory(resource) else {
        return;
    };

    let Some(from) = with_objects(|o| {
        o.filled
            .get(&(memory as u64))
            .filter(|p| p.told)
            .map(|p| p.from)
    }) else {
        return;
    };
    let kind = crate::Graphics::Resource::creation(resource);
    add(OBJECT_MADE + kind.index(), 1);
    let t = crate::Graphics::Resource::AtAddress {
        resource,
        placed: kind == crate::Graphics::Resource::Creation::PlacedView,
        desc,
        host: Some(Arc::clone(host)),
    };
    feed(memory as u64, vec![t], Fill::Made, &MADE_COUNTS, from);
}

pub(in crate::Graphics::Resources::TextureEvents) struct Counts {
    pub(in crate::Graphics::Resources::TextureEvents) textures: usize,
    pub(in crate::Graphics::Resources::TextureEvents) bytes: usize,
    pub(in crate::Graphics::Resources::TextureEvents) left: usize,
    pub(in crate::Graphics::Resources::TextureEvents) host_wrote: bool,
}

pub(in crate::Graphics::Resources::TextureEvents) const VIDEO_COUNTS: Counts = Counts {
    textures: VIDEO_TEXTURES,
    bytes: VIDEO_BYTES,
    left: VIDEO_LEFT,
    host_wrote: false,
};

pub(in crate::Graphics::Resources::TextureEvents) const UNMAP_COUNTS: Counts = Counts {
    textures: UNMAP_TEXTURES,
    bytes: UNMAP_BYTES,
    left: UNMAP_LEFT,
    host_wrote: false,
};

pub(in crate::Graphics::Resources::TextureEvents) const MADE_COUNTS: Counts = Counts {
    textures: MADE_TEXTURES,
    bytes: MADE_BYTES,
    left: MADE_LEFT,
    host_wrote: false,
};

pub(in crate::Graphics::Resources::TextureEvents) const LOCK_COUNTS: Counts = Counts {
    textures: LOCK_TEXTURES,
    bytes: LOCK_BYTES,
    left: LOCK_LEFT,
    host_wrote: true,
};

pub(in crate::Graphics::Resources::TextureEvents) fn feed(
    address: u64,
    found: Vec<crate::Graphics::Resource::AtAddress>,
    fill: Fill,
    counts: &Counts,
    from: u32,
) -> usize {
    let mut unmade = Vec::new();
    let uploaded = feed_made(address, found, fill, counts, from, &mut unmade);
    for resource in unmade {
        let _ = crate::Graphics::Resource::host_copy_stated(resource);
    }
    uploaded
}

pub(in crate::Graphics::Resources::TextureEvents) fn feed_made(
    address: u64,
    found: Vec<crate::Graphics::Resource::AtAddress>,
    fill: Fill,
    counts: &Counts,
    from: u32,
    unmade: &mut Vec<crate::Graphics::ComObjects::This>,
) -> usize {
    let mut jobs = Vec::with_capacity(found.len());
    for t in found {
        let kind = usize::from(!t.placed);
        let Some(host) = t.host else {
            add(counts.left + kind, 1);
            unmade.push(t.resource);
            continue;
        };
        if !counts.host_wrote && crate::Graphics::Texture::host_wrote(t.resource as usize)
            || t.placed && !crate::Graphics::Resource::evented(t.resource)
        {
            add(counts.left + kind, 1);
            continue;
        }
        let key = t.resource as usize;
        // Single-lock lookup for both cached layout and footprints (avoids double mutex lock per video plane).
        let (known_layout, cached_fp) = with_objects(|o| {
            o.fed
                .get(&key)
                .filter(|f| std::ptr::eq(f.host.as_ptr(), Arc::as_ptr(&host)))
                .map_or((None, None), |f| {
                    let fp = f
                        .footprints
                        .iter()
                        .find(|(at, _)| *at == from)
                        .map(|(_, fp)| Arc::clone(fp));
                    (Some(f.layout.clone()), fp)
                })
        });
        let layout = known_layout.or_else(|| {
            let layout = crate::Graphics::Resource::texture_layout(&t.desc)?
                .planes
                .first()?
                .layout
                .clone();
            if layout.desc.swizzle.xor() {
                return None;
            }
            with_objects(|o| {
                o.fed.insert(
                    key,
                    Fed {
                        host: Arc::downgrade(&host),
                        layout: layout.clone(),
                        footprints: Vec::new(),
                    },
                )
            });
            Some(layout)
        });
        let Some(layout) = layout else {
            add(counts.left + kind, 1);
            continue;
        };
        if from >= layout.desc.mips {
            add(counts.left + kind, 1);
            continue;
        }

        let (first, runs) = match runs(&layout, from) {
            Some(r) => (from, r),
            None => (0, vec![(0, layout.size)]),
        };
        let cached = if first == from {
            cached_fp
        } else {
            with_objects(|o| {
                o.fed.get(&key).and_then(|f| {
                    f.footprints
                        .iter()
                        .find(|(at, _)| *at == first)
                        .map(|(_, f)| Arc::clone(f))
                })
            })
        };
        let footprints = cached.or_else(|| {
            // SAFETY: live D3D12 texture resource.
            let f = Arc::new(footprints(&unsafe { host.texture.GetDesc() }, first, 0)?);
            with_objects(|o| {
                if let Some(fed) = o.fed.get_mut(&key) {
                    fed.footprints.push((first, Arc::clone(&f)));
                }
            });
            Some(f)
        });
        let Some(footprints) = footprints else {
            add(counts.left + kind, 1);
            continue;
        };
        jobs.push((t.resource, kind, host, layout, footprints, runs));
    }
    if jobs.is_empty() {
        stated(address, fill, from);
        return 0;
    }
    let size = jobs
        .iter()
        .map(|(_, _, _, layout, _, _)| layout.size as usize)
        .max()
        .unwrap_or(0);
    let runs = if jobs.len() == 1 {
        std::mem::take(&mut jobs[0].5)
    } else {
        union(
            jobs.iter()
                .flat_map(|(.., runs)| runs.iter().copied())
                .collect(),
        )
    };
    let mut hash = None;
    let mut fed = Vec::with_capacity(jobs.len());
    let ((), _missing) = with_runs(address, size, &runs, Reader::Object, |tiled| {
        if check_on() {
            hash = Some(hash_runs(tiled, &runs));
        }
        for (resource, kind, host, layout, f, _) in jobs {
            let Some((buffer, offset, data)) = upload_then(f.total, |_| true, |_, cut| cut) else {
                add(
                    if host.fed() {
                        EVENT_LOST
                    } else {
                        counts.left + kind
                    },
                    1,
                );
                continue;
            };
            if !crate::Graphics::Texture::detile_into(
                &layout,
                &tiled[..layout.size as usize],
                data,
                &f.parts,
            ) {
                add(NOT_DETILED, 1);
                if host.fed() {
                    add(EVENT_LOST, 1);
                }
                continue;
            }
            let copies = f
                .parts
                .iter()
                .zip(&f.subresources)
                .map(|(p, &sub)| {
                    let mut footprint = p.footprint;
                    footprint.Offset += offset;
                    (sub, footprint)
                })
                .collect();
            add(counts.textures + kind, 1);
            add(counts.bytes + kind, f.total);

            with_queue(|q| {
                q.objects.push(ObjectUpload {
                    host: Arc::clone(&host),
                    buffer,
                    copies,
                })
            });
            fed.push((resource, host));
        }
    });
    let uploaded = fed.len();
    if uploaded == 0 {
        stated(address, fill, from);
        return 0;
    }
    for (_resource, host) in fed {
        if !host.feed() {
            ANY_FED.store(true, Relaxed);
        }
    }
    let frame = crate::Graphics::Frame::current();
    with_objects(|o| {
        let p = o.filled.entry(address).or_default();
        p.fill = fill;
        p.told |= !matches!(fill, Fill::Made);
        p.from = from;
        p.runs = runs;
        p.events += 1;
        p.size = size;
        p.hash = hash;
        p.frame = frame;
        p.checked = 0;
    });
    uploaded
}

#[inline]
pub(crate) fn object_told(resource: crate::Graphics::ComObjects::This) -> bool {
    crate::Graphics::Resource::texture_memory(resource).is_some_and(|(memory, _)| {
        with_objects(|o| o.filled.get(&(memory as u64)).is_some_and(|p| p.told))
    })
}

pub(in crate::Graphics::Resources::TextureEvents) fn stated(address: u64, fill: Fill, from: u32) {
    if matches!(fill, Fill::Made) {
        return;
    }
    let frame = crate::Graphics::Frame::current();
    with_objects(|o| {
        let p = o.filled.entry(address).or_default();
        p.fill = fill;
        p.told = true;
        p.from = from;
        p.runs.clear();
        p.events += 1;
        p.size = 0;
        p.hash = None;
        p.frame = frame;
        p.checked = 0;
    });
}

pub fn video_written(
    windows: crate::Graphics::Streamed::Windows,
    player: usize,
    set: u32,
    planes: &[(u32, usize)],
) {
    let _zone = crate::Profiling::zone!("texture events: video planes written back");
    add(VIDEO_WRITEBACKS, 1);
    if with_objects(|o| o.last_set.insert(player, set)) == Some(set) {
        add(VIDEO_SAME_SET, 1);
    }
    for &(plane, at) in planes {
        let address = windows.bound(at) as u64;
        video_plane(address, at, plane, set);
    }
}

#[cold]
#[inline(never)]
fn warn_video_no_texture(address: u64, at: usize, plane: u32, set: u32) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.load(Relaxed) < 16 && SAID.fetch_add(1, Relaxed) < 16 {
        tracing::warn!(
            window_b = format_args!("{address:#x}"),
            window_a = format_args!("{at:#x}"),
            plane,
            set,
            object_at_window_a = !crate::Graphics::Resource::textures_at(at as u64).is_empty(),
            "texture events: a video plane written back with no texture the title fills at its address"
        );
    }
}

pub(in crate::Graphics::Resources::TextureEvents) fn video_plane(
    address: u64,
    at: usize,
    plane: u32,
    set: u32,
) {
    let found = crate::Graphics::Resource::textures_at(address);
    if found.is_empty() {
        add(VIDEO_NO_TEXTURE, 1);
        warn_video_no_texture(address, at, plane, set);
        return;
    }
    if feed(address, found, Fill::Video { plane, set }, &VIDEO_COUNTS, 0) > 0 {
        add(VIDEO_PLANES, 1);
    }
}

#[inline]
pub(crate) fn take_objects() -> Vec<ObjectUpload> {
    with_queue(|q| {
        if q.objects.is_empty() {
            Vec::new()
        } else {
            std::mem::take(&mut q.objects)
        }
    })
}

pub(crate) struct Upload {
    pub(crate) hosted: Arc<Hosted>,
    pub(in crate::Graphics::Resources::TextureEvents) from:
        Option<(ID3D12Resource, u64, Arc<Shape>)>,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Upload {}

impl Upload {
    #[inline]
    pub(crate) fn buffer(&self) -> Option<ID3D12Resource> {
        self.from.as_ref().map(|(buffer, _, _)| buffer.clone())
    }

    pub(crate) fn copies(
        &self,
    ) -> Option<(
        &ID3D12Resource,
        Vec<(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
    )> {
        let (buffer, offset, shape) = self.from.as_ref()?;
        let f = shape.footprints.get()?.as_ref()?;
        let copies = f
            .parts
            .iter()
            .zip(&f.subresources)
            .map(|(p, &sub)| {
                let mut footprint = p.footprint;
                footprint.Offset += offset;
                (sub, footprint)
            })
            .collect();
        Some((buffer, copies))
    }
}

pub(crate) struct Drained {
    pub(crate) unbind: Vec<(u64, Arc<Hosted>)>,
    pub(crate) uploads: Vec<Upload>,
    pub(crate) mirrors: Vec<u64>,
}

pub(crate) fn take() -> Option<Drained> {
    let _zone = crate::Profiling::zone!("texture events: take for a submission");

    if filled_on() {
        filled_watch();
    }
    let (pending, mut mirrors, unbind, remakes) = loop {
        enum Step {
            Empty,
            Ready(
                (
                    Vec<Pending>,
                    Vec<u64>,
                    Vec<(u64, Arc<Hosted>)>,
                    Vec<u64>,
                ),
            ),
            Unread(Vec<Arc<Late>>),
        }
        let step = with_queue(|q| {
            if q.uploads.is_empty()
                && q.mirrors.is_empty()
                && q.unbind.is_empty()
                && q.remakes.is_empty()
            {
                return Step::Empty;
            }
            let unread: Vec<Arc<Late>> = q
                .uploads
                .iter()
                .filter(|p| matches!(*p.late.state(), Bytes::Waiting | Bytes::Reading))
                .map(|p| Arc::clone(&p.late))
                .collect();
            if !unread.is_empty() {
                return Step::Unread(unread);
            }
            q.bytes = 0;
            Step::Ready((
                std::mem::take(&mut q.uploads),
                std::mem::take(&mut q.mirrors),
                std::mem::take(&mut q.unbind),
                std::mem::take(&mut q.remakes),
            ))
        });
        match step {
            Step::Empty => return None,
            Step::Ready(taken) => break taken,
            Step::Unread(unread) => {
                let _drain =
                    crate::Profiling::zone!("texture events: take drain", "{}", unread.len());
                for late in &unread {
                    read_late(late, true);
                }
            }
        }
    };
    if !remakes.is_empty() {
        let mut pending_remakes = FILLED_REMAKES.lock().unwrap_or_else(|e| e.into_inner());
        mirrors.reserve(remakes.len());
        for handle in remakes {
            pending_remakes.insert(handle);
            mirrors.push(handle);
        }
        FILLED_REMAKES_COUNT.store(pending_remakes.len(), Relaxed);
    }
    add(DRAINS, 1);
    let mut uploads = Vec::with_capacity(pending.len());
    let mut total_copies = 0u64;
    for p in pending {
        let late = p.late;
        late.hosted.queued.fetch_sub(1, Relaxed);
        let from = match std::mem::replace(&mut *late.state(), Bytes::Dropped) {
            Bytes::Read(Some((buffer, offset)), _) => Some((buffer, offset, Arc::clone(&late.shape))),
            _ => None,
        };
        if let Some((_, _, shape)) = &from
            && let Some(Some(f)) = shape.footprints.get()
        {
            total_copies += f.parts.len() as u64;
        }
        uploads.push(Upload {
            hosted: Arc::clone(&late.hosted),
            from,
        });
    }
    if total_copies != 0 {
        add(COPIES, total_copies);
    }
    Some(Drained {
        unbind,
        uploads,
        mirrors,
    })
}

#[inline(always)]
pub(crate) const fn shader_read() -> D3D12_RESOURCE_STATES {
    SHADER_READ
}

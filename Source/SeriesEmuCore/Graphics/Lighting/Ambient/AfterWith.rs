use super::*;

pub(crate) fn note_miss(note: MissNote) {
    use AtomicOrdering::Relaxed;
    if specular().is_none() {
        return;
    }
    let s = &SAID_MISS;
    match note {
        MissNote::Ran(layer) => {
            s.ran.fetch_add(1, Relaxed);
            s.layers.fetch_or(1 << layer.min(3), Relaxed);
            let frame = crate::Graphics::Frame::current();
            if s.last_frame.swap(frame, Relaxed) != frame {
                s.frames.fetch_add(1, Relaxed);
            }
        }
        MissNote::Water => {
            s.water.fetch_add(1, Relaxed);
        }
        MissNote::NotReady => {
            s.not_ready.fetch_add(1, Relaxed);
        }
        MissNote::Bound => {
            s.bound.fetch_add(1, Relaxed);
        }
    }
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let Some(since) = *last else {
        *last = Some(now);
        return;
    };
    if now.duration_since(since).as_secs_f32() < 10.0 {
        return;
    }
    *last = Some(now);
    let layers = s.layers.swap(0, Relaxed);
    let named: Vec<&str> = [(1, "opaque"), (2, "alpha"), (4, "water"), (8, "other")]
        .iter()
        .filter(|(bit, _)| layers & bit != 0)
        .map(|(_, name)| *name)
        .collect();
    let Specular { share, sky, cap } = specular().unwrap_or(Specular {
        share: 0.0,
        sky: 0.0,
        cap: 1.0,
    });
    tracing::info!(
        "a stand-in for reflections (ambient specular={share},{sky},{cap}) in the last {:.0} s: \
         {} frames, {} dispatches of CS_RayMiss followed (surfaces: {}); {} of water/alpha, \
         {} before a frame's light was kept, {} without a depth (ambient specular bound=1: {})",
        now.duration_since(since).as_secs_f32(),
        s.frames.swap(0, Relaxed),
        s.ran.swap(0, Relaxed),
        if named.is_empty() {
            "none".to_owned()
        } else {
            named.join(", ")
        },
        s.water.swap(0, Relaxed),
        s.not_ready.swap(0, Relaxed),
        s.bound.swap(0, Relaxed),
        if bound_asked() { "on" } else { "off" },
    );
}

pub(crate) fn without_depth_with(list: &HostList, views: &Views, seed: bool) -> bool {
    use AtomicOrdering::Relaxed;
    let Some((share, sky, cap)) = miss_params(specular(), seed) else {
        return false;
    };
    let guarded = guard();
    if (!seed && !bound_asked()) || (!guarded && !KEPT.load(Relaxed)) {
        return false;
    }
    let Some(pass) = pass() else {
        return false;
    };
    let Some(bound) = &pass.bound else {
        return false;
    };
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::info!(
            size = ?views.size,
            share,
            sky,
            cap,
            seed,
            "a stand-in for reflections without the scene's depth"
        );
    });
    list.keep(&pass.cells);
    list.keep(&pass.points);
    let gathered = if GATHERED.load(Relaxed) { 1.0f32 } else { 0.0 };
    let mut words = [0u32; 13];
    for (to, v) in words.iter_mut().zip([share, sky, gathered]) {
        *to = v.to_bits();
    }
    words[9] = cap.to_bits();
    words[12] = probe_filter_flags(chroma_scrub(), ambient_filter());
    let l = &list.list;
    crate::Graphics::CardZones::own(list, "layer: ambient reflections");
    crate::Graphics::Barriers::uav_wait(list);
    // SAFETY: an open list with the heap of the view set; buffers the list keeps.
    unsafe {
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, 13, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, views.image);
        l.SetComputeRootDescriptorTable(2, views.image);
        l.SetComputeRootUnorderedAccessView(3, pass.cells.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(4, pass.points.GetGPUVirtualAddress());
        l.SetPipelineState(bound);
        l.Dispatch(views.size[0].div_ceil(8), views.size[1].div_ceil(8), 1);
    }
    crate::Graphics::Barriers::uav_wait(list);
    true
}

pub(crate) fn clamp_reflect_after(list: &HostList, views: &Views, packed: bool) -> bool {
    use AtomicOrdering::Relaxed;
    let cap = reflect_cap();
    if cap <= 0.0 {
        return false;
    }
    let level = match set() {
        Set::Estimate(level) => level,
        _ => return false,
    };
    if !guard() && !KEPT.load(Relaxed) {
        return false;
    }
    let Some(pass) = pass() else {
        return false;
    };
    let Some(pso) = (if packed {
        pass.clamp_reflect.as_ref()
    } else {
        pass.clamp_reflect_f32.as_ref()
    }) else {
        return false;
    };
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::info!(
            size = ?views.size,
            packed,
            cap,
            "opaque glossy reflection luminance clamp enabled"
        );
    });
    list.keep(&pass.cells);
    list.keep(&pass.points);
    let mut words = [0u32; 13];
    words[0] = level.to_bits();
    words[10] = cap.to_bits();
    words[12] = probe_filter_flags(chroma_scrub(), ambient_filter());
    let l = &list.list;
    crate::Graphics::CardZones::own(list, "layer: ambient reflect clamp");
    crate::Graphics::Barriers::uav_wait(list);
    // SAFETY: an open list with the program's view heap set; the title's

    unsafe {
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, 13, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, views.image);
        l.SetComputeRootDescriptorTable(2, views.image);
        l.SetComputeRootUnorderedAccessView(3, pass.cells.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(4, pass.points.GetGPUVirtualAddress());
        l.SetPipelineState(pso);
        l.Dispatch(views.size[0].div_ceil(8), views.size[1].div_ceil(8), 1);
    }
    crate::Graphics::Barriers::uav_wait(list);
    true
}

pub(crate) fn after_with(
    list: &HostList,
    role: Role,
    views: &Views,
    force_zero_sky: bool,
    skip_gather: bool,
) -> bool {
    if role == Role::Reflect {
        return clamp_reflect_after(list, views, true);
    }
    use AtomicOrdering::Relaxed;
    let Some(pass) = pass() else {
        return false;
    };
    let (level, constant, sky_cap) = match (role, set(), miss_params(specular(), force_zero_sky)) {
        (Role::Miss, _, Some((share, sky, cap))) => (share, sky, cap),
        (Role::Miss, _, None) => return false,
        (Role::Radiance, Set::Off, Some(_)) => (0.0, 0.0, 1.0),
        (_, Set::Off, _) => return false,
        (_, Set::Estimate(level), _) => (level, 0.0f32, 1.0),
        (_, Set::Constant(level), _) => (0.0, level, 1.0),
    };
    let estimate = role == Role::Miss || constant == 0.0;
    let guarded = guard();
    if role != Role::Radiance && estimate && !guarded && !KEPT.load(Relaxed) {
        if role == Role::Miss {
            note_miss(MissNote::NotReady);
        }
        return false;
    }
    if role == Role::Air && (constant > 0.0 || air() == 0.0) {
        return false;
    }
    if role == Role::Alpha && (constant > 0.0 || alpha() == 0.0) {
        return false;
    }
    static SAID: Mutex<u32> = Mutex::new(0);
    {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if *said < 8 {
            *said += 1;
            tracing::info!(?role, size = ?views.size, level, constant, sky_cap, "a stand-in for the indirect light");
        }
    }
    list.keep(&pass.cells);
    list.keep(&pass.points);
    let [strength, radius] = shade();
    let floats = [level, constant, strength, radius, 0.1, 0.45];
    let mut words = [0u32; 13];
    for (to, v) in words.iter_mut().zip(floats) {
        *to = v.to_bits();
    }
    words[6] = views.depth_size[0];
    words[7] = views.depth_size[1];
    words[8] = 0.04f32.to_bits();
    words[9] = if role == Role::Miss { sky_cap } else { most() }.to_bits();
    words[10] = match role {
        Role::Alpha => alpha(),
        Role::Reflect => reflect_cap(),
        _ => air(),
    }
    .to_bits();
    words[11] = if once() { 1.0f32 } else { 0.0 }.to_bits();
    words[12] = probe_filter_flags(chroma_scrub(), ambient_filter());
    let l = &list.list;
    crate::Graphics::CardZones::own(list, "layer: ambient stand-in");
    let (gx, gy, gz) = gather_dispatch(pass.fast);
    crate::Graphics::Barriers::uav_wait(list);
    // SAFETY: an open list with the heap of the views set; buffers the list keeps.
    unsafe {
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, 13, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, views.depth);
        l.SetComputeRootDescriptorTable(2, views.image);
        l.SetComputeRootUnorderedAccessView(3, pass.cells.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(4, pass.points.GetGPUVirtualAddress());
        let run = |pso: &ID3D12PipelineState, x, y, z| {
            l.SetPipelineState(pso);
            l.Dispatch(x, y, z);
            crate::Graphics::Barriers::uav_wait(list);
        };
        match role {
            Role::Radiance => {
                run(&pass.keep, 8, 9, 1);
                run(&pass.mean, 1, 1, 1);
                KEPT.store(true, Relaxed);
            }
            Role::Air | Role::Alpha => {
                run(
                    &pass.air,
                    views.size[0].div_ceil(8),
                    views.size[1].div_ceil(8),
                    views.slices.div_ceil(2),
                );
            }
            Role::Reflect => {}
            Role::Resolve => {
                if constant == 0.0 {
                    run(&pass.place, 8, 9, 1);
                    run(&pass.gather, gx, gy, gz);
                    GATHERED.store(true, Relaxed);
                }
                run(
                    &pass.raise,
                    views.size[0].div_ceil(8),
                    views.size[1].div_ceil(8),
                    1,
                );
            }
            Role::Miss => {
                let need_gather = should_gather_in_miss(
                    pass.fast,
                    skip_gather,
                    matches!(set(), Set::Estimate(_)),
                    guarded,
                    GATHERED.load(Relaxed),
                );
                if need_gather {
                    run(&pass.place, 8, 9, 1);
                    run(&pass.gather, gx, gy, gz);
                    GATHERED.store(true, Relaxed);
                }
                run(
                    &pass.reflect,
                    views.size[0].div_ceil(8),
                    views.size[1].div_ceil(8),
                    1,
                );
            }
        }
    }
    true
}

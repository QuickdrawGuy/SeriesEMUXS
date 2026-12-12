use super::*;

pub(in crate::Workers) fn place(s: &'static Subrender, base: usize, tls: u32, threads: usize) -> Result<usize, String> {
    let patch = |what: &str, rva: usize, old: &[u8], new: &[u8]| unsafe {
        SeriesEmuCore::Execution::patch(base + rva, old, new)
            .map_err(|e| format!("{what} at title+{rva:#x} not patched: {e}"))
    };
    let ends = |starts: &[usize]| -> Result<Vec<(usize, usize)>, String> {
        let rvas: Vec<u32> = starts.iter().map(|&f| f as u32).collect();
        unsafe { SeriesEmuCore::Execution::function_ends(base, &rvas) }
            .iter()
            .zip(starts)
            .map(|(end, &start)| {
                end.map(|end| (base + start, base + end as usize))
                    .ok_or(format!("title+{start:#x} is no function of the image"))
            })
            .collect()
    };
    let detour =
        |what: &str, rva: usize, hook: usize, original: &AtomicUsize| -> Result<(), String> {
            let (start, end) = ends(&[rva])?[0];
            unsafe { SeriesEmuCore::Execution::detour_found(start, end, hook, original) }
                .map_err(|e| format!("{what} at title+{rva:#x} not placed: {e}"))
        };
    let with_last = |site: &SeriesEmuCore::Title::SubRender::Site, last: &[u8]| -> Vec<u8> {
        let mut new = site.old.to_vec();
        let at = new.len() - last.len();
        new[at..].copy_from_slice(last);
        new
    };

    SeriesEmuCore::Execution::replay_bytes(tls, s.flag_at, s.index_at);
    let dirty = LIVE.get().map_or(0, |live| live.homes[s.dirty_words]);
    SeriesEmuCore::Execution::replay_dirty(std::array::from_fn(|row| {
        dirty + s.tables[s.dirty_words].rows[row]
    }));
    let starts: Vec<usize> = s.replay.iter().map(|&(start, _)| start).collect();
    let functions: Vec<(usize, usize, u32)> = ends(&starts)?
        .iter()
        .zip(s.replay)
        .map(|(&(start, end), &(_, dirty))| (start, end, dirty))
        .collect();
    let failed = unsafe { SeriesEmuCore::Execution::replay_install(&functions) };
    if let Some((at, e)) = failed.first() {
        return Err(format!(
            "{} of {} setters not detoured, the first at {at:#x}: {e}",
            failed.len(),
            s.replay.len()
        ));
    }

    let p = &s.particles;
    let (arrays, size) = particle_arrays(s);
    patch(
        "the particle manager's size",
        p.alloc.rva,
        p.alloc.old,
        &with_last(&p.alloc, &(size as u32).to_le_bytes()),
    )?;
    patch(
        "the particle manager's size",
        p.free.rva,
        p.free.old,
        &with_last(&p.free, &(size as u32).to_le_bytes()),
    )?;
    detour(
        "the particle manager's constructor",
        p.constructor,
        particles as *const () as usize,
        &PARTICLES,
    )?;
    for &(rva, array) in p.uses {
        patch(
            "a particle array's offset",
            rva,
            &(p.arrays[array].0 as u32).to_le_bytes(),
            &(arrays[array].0 as u32).to_le_bytes(),
        )?;
    }
    let q = &s.async_queue;
    let size = (async_queue_size(s) as u32).to_le_bytes();
    patch(
        "the async queue's size",
        q.alloc.rva,
        q.alloc.old,
        &with_last(&q.alloc, &size),
    )?;
    patch(
        "the async queue's size",
        q.free.rva,
        q.free.old,
        &with_last(&q.free, &size),
    )?;
    unsafe {
        SeriesEmuCore::Execution::call_site(
            base + q.construct.rva,
            &q.construct.bytes,
            async_queue as *const () as usize,
        )
    }
    .map_err(|e| format!("the async queue's constructor call not replaced: {e}"))?;
    for (k, b) in s.built.iter().enumerate() {
        unsafe { SeriesEmuCore::Execution::call_after(base + b.call.rva, &b.call.bytes, built, k) }
            .map_err(|e| format!("the call at title+{:#x} not replaced: {e}", b.call.rva))?;
    }
    for (site, size) in s.grown {
        patch(
            "an object's size",
            site.rva,
            site.old,
            &with_last(site, &size.to_le_bytes()),
        )?;
    }
    detour(
        "the slot viewports' maker",
        s.slot_viewports.create,
        viewports_create as *const () as usize,
        &VIEWPORTS_CREATE,
    )?;
    detour(
        "the slot viewports' refresh",
        s.slot_viewports.refresh,
        viewports_refresh as *const () as usize,
        &VIEWPORTS_REFRESH,
    )?;
    detour(
        "the reset of an array",
        s.reset.0,
        reset as *const () as usize,
        &RESET,
    )?;

    unsafe { SeriesEmuCore::Execution::call_stub(base + s.tag_index.rva, s.tag_index.old, &tag_stub(s)) }
        .map_err(|e| {
            format!(
                "the waiter's tag at title+{:#x} not patched: {e}",
                s.tag_index.rva
            )
        })?;
    unsafe {
        SeriesEmuCore::Execution::call_stub(
            base + s.index_store.rva,
            s.index_store.old,
            &index_store_stub(s),
        )
    }
    .map_err(|e| {
        format!(
            "the index byte's store at title+{:#x} not patched: {e}",
            s.index_store.rva
        )
    })?;

    for bound in &s.rank_bounds {
        patch(
            "a rank bound",
            bound.rva,
            bound.old,
            &with_last(bound, &[(BUILT + s.added.len() - 1) as u8]),
        )?;
    }
    let routines: [unsafe extern "C" fn(); 6] = [
        semu_track_load_first,
        semu_track_store_first,
        semu_track_clear_second,
        semu_track_load_second,
        semu_track_store_second,
        semu_track_clear_first,
    ];
    for (site, routine) in s.track_slots.iter().zip(routines) {
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { SeriesEmuCore::Execution::call_stub(base + site.rva, site.old, &stub) }.map_err(|e| {
            format!(
                "a state record's slot at title+{:#x} not patched: {e}",
                site.rva
            )
        })?;
    }
    let views: [unsafe extern "C" fn(); 2] = [semu_shadow_view_r12, semu_shadow_view_r15];
    for (site, routine) in s.shadow_views.iter().zip(views) {
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { SeriesEmuCore::Execution::call_stub(base + site.rva, site.old, &stub) }.map_err(|e| {
            format!(
                "a shadow map's view at title+{:#x} not patched: {e}",
                site.rva
            )
        })?;
    }
    unsafe {
        SeriesEmuCore::Execution::call_after(base + s.track_made.rva, &s.track_made.bytes, track_made, 0)
    }
    .map_err(|e| {
        format!(
            "the state record's clearing at title+{:#x} not replaced: {e}",
            s.track_made.rva
        )
    })?;
    patch(
        "the contexts' slot mask",
        s.context_slots.rva,
        s.context_slots.old,
        &with_last(&s.context_slots, &[((1u32 << threads) - 1) as u8]),
    )?;
    detour(
        "frame_run_render_phases",
        s.run_phases,
        run_phases as *const () as usize,
        &RUN_PHASES,
    )?;
    patch(
        "async compute's switch",
        s.async_compute.rva,
        s.async_compute.old,
        &with_last(&s.async_compute, &[0]),
    )?;
    patch(
        "the count",
        s.count.rva,
        s.count.old,
        &with_last(&s.count, &(threads as u32).to_le_bytes()),
    )?;
    Ok(s.replay.len())
}

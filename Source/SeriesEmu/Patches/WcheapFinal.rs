use super::*;

pub fn descriptor_tables(blake3_hex: &str, base: usize) {
    const WITHOUT: &str =
        "every draw or dispatch that reads a transient descriptor table is dropped";
    let Some(tables) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.descriptor_tables)
    else {
        tracing::error!("hook: none for this build (descriptor table fills): {WITHOUT}");
        return;
    };
    SeriesEmuCore::Runtime::TableFill::persistent_tables(
        base + tables.objects,
        tables.count,
        base + tables.made,
        tables.layout_at,
        tables.table_at,
    );
    let fills = [
        (
            "descriptor_table_fill",
            table_filled_gfx as *const () as usize,
        ),
        (
            "cctx_descriptor_table_fill_impl",
            table_filled_compute as *const () as usize,
        ),
    ];
    for (((name, hook), f), original) in fills.into_iter().zip(&tables.fills).zip(&TABLE_FILLS) {
        // SAFETY: the table is for this exact image (its hash), mapped at

        match unsafe {
            SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
        } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (descriptor tables)", f.rva),
            Err(e) => tracing::error!(
                "hook: {name} at title+{:#x} not placed: {e}; {WITHOUT}",
                f.rva
            ),
        }
    }
}

pub(in crate::Patches) static TEX_UNLOCK: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static RELEASE_PARTS: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static RING_FILL: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static BUFFER_RELEASE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static TAKEN_RINGS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

pub(in crate::Patches) static OBJECT_RINGS: [AtomicUsize; 1] = [const { AtomicUsize::new(0) }; 1];

pub(crate) unsafe fn resource_at(resource: *const u8) -> SeriesEmuCore::Runtime::Wcheap::Resource {
    // SAFETY: by the contract, the object's header.
    unsafe {
        let count = resource.add(8).cast::<u32>().read_unaligned() as usize;
        let stride = (resource.add(0xC).cast::<u16>().read_unaligned() & 0xFFF) as usize;
        SeriesEmuCore::Runtime::Wcheap::Resource {
            mem_flags: resource.add(0x10).cast::<u16>().read_unaligned(),
            bind: resource.add(0xE).cast::<u16>().read_unaligned(),
            memory: resource.add(0x18).cast::<u64>().read_unaligned() as usize,
            len: count * stride,
        }
    }
}

pub(crate) unsafe fn lock_at(lock: *const u8) -> SeriesEmuCore::Runtime::Wcheap::Lock {
    // SAFETY: by the contract, the lock's 64 bytes and its resource.
    unsafe {
        let resource = lock.add(0x30).cast::<u64>().read_unaligned() as *const u8;
        SeriesEmuCore::Runtime::Wcheap::Lock {
            ptr: lock.cast::<u64>().read_unaligned() as usize,
            size: lock.add(0x18).cast::<u32>().read_unaligned() as usize,
            mode: lock.add(0x3C).read(),
            resource: (!resource.is_null()).then(|| resource_at(resource)),
        }
    }
}

pub(in crate::Patches) extern "system" fn tex_unlocking(lock: *mut u8) -> u64 {
    // SAFETY: as above, one argument; `rax` is passed back as it comes.
    let original: extern "system" fn(*mut u8) -> u64 =
        unsafe { std::mem::transmute(TEX_UNLOCK.load(Ordering::Acquire)) };
    // SAFETY: the lock the title passed, alive for this call.
    let l = unsafe { lock_at(lock) };
    SeriesEmuCore::Runtime::Wcheap::unlocking(l);
    SeriesEmuCore::Runtime::TextureEvents::unlocking(Some(l.mode));
    let result = original(lock);
    SeriesEmuCore::Runtime::TextureEvents::unlocking(None);
    result
}

pub(in crate::Patches) extern "system" fn buffer_released(buffer: *const u8) -> u64 {
    // SAFETY: as above, one argument; `rax` passed back.
    let original: extern "system" fn(*const u8) -> u64 =
        unsafe { std::mem::transmute(BUFFER_RELEASE.load(Ordering::Acquire)) };
    // SAFETY: the buffer the title passed, alive for this call.
    let resource = unsafe { resource_at(buffer) };
    SeriesEmuCore::Runtime::Pieces::ended(buffer as usize, resource.memory);
    SeriesEmuCore::Runtime::Wcheap::buffer_releasing(resource);
    original(buffer)
}

pub(in crate::Patches) extern "system" fn ring_filled(ring: *mut u8, flags: u32, factory: *const u8) -> u64 {
    // SAFETY: as above, three arguments; `rax` passed back.
    let original: extern "system" fn(*mut u8, u32, *const u8) -> u64 =
        unsafe { std::mem::transmute(RING_FILL.load(Ordering::Acquire)) };
    SeriesEmuCore::Runtime::Wcheap::ring_filling(true);
    let result = original(ring, flags, factory);
    SeriesEmuCore::Runtime::Wcheap::ring_filling(false);
    result
}

pub(in crate::Patches) extern "system" fn taken_rings_made<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; `rax` passed back.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(TAKEN_RINGS[N].load(Ordering::Acquire)) };
    SeriesEmuCore::Runtime::Wcheap::taken_rings_making(true);
    let result = original(a, b, c, d);
    SeriesEmuCore::Runtime::Wcheap::taken_rings_making(false);
    result
}

pub(in crate::Patches) extern "system" fn object_rings_made<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; `rax` passed back.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(OBJECT_RINGS[N].load(Ordering::Acquire)) };
    SeriesEmuCore::Runtime::Wcheap::object_rings_making(true);
    let result = original(a, b, c, d);
    SeriesEmuCore::Runtime::Wcheap::object_rings_making(false);
    result
}

pub(in crate::Patches) extern "system" fn buffer_parts_released(parts: *const u8) -> u64 {
    // SAFETY: as above, one argument; `rax` passed back.
    let original: extern "system" fn(*const u8) -> u64 =
        unsafe { std::mem::transmute(RELEASE_PARTS.load(Ordering::Acquire)) };
    // SAFETY: the parts record the title passed, alive for this call.
    let (memory, cpu_kind) = unsafe {
        (
            parts.add(0x18).cast::<u64>().read_unaligned() as usize,
            parts.add(0x10).read(),
        )
    };
    SeriesEmuCore::Runtime::Wcheap::released(memory, cpu_kind);
    original(parts)
}

pub fn wcheap_final(blake3_hex: &str, base: usize) {
    let Some(writes) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.wcheap) else {
        tracing::warn!(
            "hook: none for this build (write-combined heap): nothing in the write-combined heap is final"
        );
        return;
    };

    let detours = [
        (
            "gbuf_release_parts",
            &writes.release,
            buffer_parts_released as *const () as usize,
            &RELEASE_PARTS,
        ),
        (
            "tex_unlock",
            &writes.unlock,
            tex_unlocking as *const () as usize,
            &TEX_UNLOCK,
        ),
        (
            "gbuf_ring_fill",
            &writes.ring_fill,
            ring_filled as *const () as usize,
            &RING_FILL,
        ),
    ];
    for (i, (name, f, hook, original)) in detours.into_iter().enumerate() {
        // SAFETY: the table is for this exact image (its hash), mapped at

        match unsafe {
            SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
        } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => {
                tracing::warn!(
                    "hook: {name} at title+{:#x} not placed: {e}; the hooks after it are not placed \
                     (write-combined heap)",
                    f.rva
                );
                if i == 2 {
                    crate::Pieces::wcheap_hooked(false);
                }
                return;
            }
        }
    }
    crate::Pieces::wcheap_hooked(true);

    let hooks = [
        taken_rings_made::<0> as *const () as usize,
        taken_rings_made::<1> as *const () as usize,
        taken_rings_made::<2> as *const () as usize,
        taken_rings_made::<3> as *const () as usize,
    ];
    for ((f, hook), original) in writes.taken_rings.iter().zip(hooks).zip(&TAKEN_RINGS) {
        // SAFETY: as above.
        match unsafe {
            SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
        } {
            Ok(()) => tracing::debug!(
                "hook: a creation of taken rings at title+{:#x} (write-combined heap)",
                f.rva
            ),
            Err(e) => tracing::warn!(
                "hook: a creation of taken rings at title+{:#x} not placed: {e}; its rings' members are \
                 mirrored (write-combined heap)",
                f.rva
            ),
        }
    }

    let hooks = [object_rings_made::<0> as *const () as usize];
    for ((f, hook), original) in writes.object_rings.iter().zip(hooks).zip(&OBJECT_RINGS) {
        // SAFETY: as above.
        match unsafe {
            SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
        } {
            Ok(()) => tracing::debug!(
                "hook: a creation of object rings at title+{:#x} (write-combined heap)",
                f.rva
            ),
            Err(e) => tracing::warn!(
                "hook: a creation of object rings at title+{:#x} not placed: {e}; its rings' members are \
                 mirrored (write-combined heap)",
                f.rva
            ),
        }
    }


    let f = &writes.buffer_release;
    let hook = buffer_released as *const () as usize;
    // SAFETY: as above.
    match unsafe {
        SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, &BUFFER_RELEASE)
    } {
        Ok(()) => {
            SeriesEmuCore::Runtime::Wcheap::borrowed_releases_seen();
            tracing::debug!(
                "hook: gbuf_release at title+{:#x} (write-combined heap; a piece's end)",
                f.rva
            );
        }
        Err(e) => tracing::warn!(
            "hook: gbuf_release at title+{:#x} not placed: {e}; no buffer on borrowed memory is registered \
             (write-combined heap), and no piece ends with its buffer object",
            f.rva
        ),
    }
}

pub(in crate::Patches) static PICK_MODE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static UPSCALER_CAPS: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn upscaler_mode_picked() -> u32 {
    // SAFETY: what the detour stored before this could be reached: the

    let original: extern "system" fn() -> u32 =
        unsafe { std::mem::transmute(PICK_MODE.load(Ordering::Acquire)) };
    let picked = original();
    // SAFETY: app global, a byte in its mapped image.
    let caps = unsafe { (UPSCALER_CAPS.load(Ordering::Relaxed) as *const u8).read_volatile() };
    let answered = if picked == 6 && caps & 0x40 != 0 && SeriesEmuCore::Runtime::Dlss::answers() {
        7
    } else {
        picked
    };
    SeriesEmuCore::Runtime::Dlss::mode_picked(picked, answered);
    answered
}

pub(in crate::Patches) static VIEWPORTS: std::sync::OnceLock<(SeriesEmuCore::Title::Hooks::Viewports, usize, u32)> =
    std::sync::OnceLock::new();

pub(crate) fn title_tls_block() -> usize {
    let array: usize;
    // SAFETY: reads the TEB's pointer to the calling thread's TLS array.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags))
    };
    let index = SeriesEmuCore::Execution::title_tls_index().unwrap_or(0) as usize;
    // SAFETY: the array has a slot for every TLS index of the process.
    unsafe { ((array + index * 8) as *const usize).read() }
}

pub(in crate::Patches) fn camera() -> Option<SeriesEmuCore::Runtime::DlssFrameGen::Camera> {
    let (v, base, tls_index) = VIEWPORTS.get()?;
    let array: usize;
    // SAFETY: reads the TEB's pointer to the calling thread's TLS array.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags))
    };
    if array == 0 {
        return None;
    }
    // SAFETY: the thread's TLS array and, if the thread has one, the

    unsafe {
        let block = ((array + 8 * *tls_index as usize) as *const usize).read();
        if block == 0 {
            return None;
        }
        let flags = ((block + v.thread_flags) as *const u32).read_unaligned();
        let index = ((base + v.index[usize::from(flags & v.thread_mask != 0)]) as *const i32)
            .read_volatile();
        if !(0..16).contains(&index) {
            return None;
        }
        let record = base + v.table + index as usize * v.record;
        let matrix = ((record + v.camera) as *const [[f32; 4]; 4]).read_volatile();
        let [near, far, fov_degrees, aspect] =
            ((record + v.perspective) as *const [f32; 4]).read_volatile();
        Some(SeriesEmuCore::Runtime::DlssFrameGen::Camera {
            matrix,
            near,
            far,
            fov_degrees,
            aspect,
        })
    }
}

pub fn camera_source(blake3_hex: &str, base: usize) -> bool {
    let Some(viewports) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.viewports)
    else {
        return false;
    };
    let Some(tls_index) = SeriesEmuCore::Execution::title_tls_index() else {
        return false;
    };
    let _ = VIEWPORTS.set((viewports, base, tls_index));
    SeriesEmuCore::Runtime::DlssFrameGen::set_camera_source(camera);
    true
}

pub(in crate::Patches) static FSR_RENDER_SIZE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static RESET_SIZES: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn reset_sizes() {
    SeriesEmuCore::Runtime::Dlss::resetting();
    // SAFETY: what the detour stored before this could be reached: the

    let original: extern "system" fn() =
        unsafe { std::mem::transmute(RESET_SIZES.load(Ordering::Acquire)) };
    original()
}

pub(in crate::Patches) extern "system" fn fsr_render_size(
    fsr: usize,
    width: *mut i32,
    height: *mut i32,
    out_width: i32,
    out_height: i32,
) -> i32 {
    type Original = extern "system" fn(usize, *mut i32, *mut i32, i32, i32) -> i32;
    // SAFETY: what the detour stored before this could be reached: the

    let original: Original =
        unsafe { std::mem::transmute(FSR_RENDER_SIZE.load(Ordering::Acquire)) };
    original(fsr, width, height, out_width, out_height);
    let (w, h) = SeriesEmuCore::Runtime::Dlss::render_size(out_width, out_height);
    // SAFETY: the two results app function has just written.
    unsafe {
        width.write(w);
        height.write(h);
    }
    h
}

pub fn upscaler_mode(base: usize, mode: &SeriesEmuCore::Title::Hooks::UpscalerMode) -> bool {
    UPSCALER_CAPS.store(base + mode.caps, Ordering::Relaxed);

    let f = &mode.render_size;
    let entry = fsr_render_size as *const () as usize;
    // SAFETY: the table is for this exact image (its hash), mapped at

    match unsafe {
        SeriesEmuCore::Execution::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            entry,
            &FSR_RENDER_SIZE,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: frame_upscaler_fsr_render_size at title+{:#x}: the settings' part of the output size",
            f.rva
        ),
        Err(e) => {
            println!(
                "dlss           not used: frame_upscaler_fsr_render_size at title+{:#x} not placed: {e}",
                f.rva
            );
            SeriesEmuCore::Runtime::Dlss::not_used("a hook of app upscaler was not placed");
            return false;
        }
    }
    let f = &mode.pick;
    let entry = upscaler_mode_picked as *const () as usize;
    // SAFETY: the table is for this exact image (its hash), mapped at

    match unsafe {
        SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, entry, &PICK_MODE)
    } {
        Ok(()) => {
            tracing::debug!(
                "hook: frame_upscaler_pick_mode at title+{:#x}: the FidelityFX path, answered by DLSS or FSR",
                f.rva
            );

            let f = &mode.reset_sizes;
            let entry = reset_sizes as *const () as usize;
            // SAFETY: as above.
            match unsafe {
                SeriesEmuCore::Execution::detour(
                    base + f.rva,
                    f.entry,
                    f.rip_relative,
                    entry,
                    &RESET_SIZES,
                )
            } {
                Ok(()) => {
                    SeriesEmuCore::Runtime::Dlss::reset_hooked(base + mode.reset_request);
                    tracing::debug!(
                        "hook: frame_reset_cb_output_render_size at title+{:#x}: the settings' \
                         upscaler and render size taken at app frame reset",
                        f.rva
                    );
                }
                Err(e) => tracing::warn!(
                    "upscaler: frame_reset_cb_output_render_size at title+{:#x} not placed: {e}; a change of upscaler \
                     or its render size waits for the next start",
                    f.rva
                ),
            }
            true
        }
        Err(e) => {
            println!(
                "dlss           not used: frame_upscaler_pick_mode at title+{:#x} not placed: {e}",
                f.rva
            );
            SeriesEmuCore::Runtime::Dlss::not_used("a hook of app upscaler was not placed");
            false
        }
    }
}

pub(in crate::Patches) static BVH_ALLOC: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static BVH_FREE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn bvh_alloc(size: u64) -> u64 {
    SeriesEmuCore::Runtime::Bvh::structure_block(size, |size| {
        // SAFETY: the function as it was, which takes the size and returns the address.
        let original: extern "system" fn(u64) -> u64 =
            unsafe { std::mem::transmute(BVH_ALLOC.load(Ordering::Acquire)) };
        original(size)
    })
}

pub(in crate::Patches) extern "system" fn bvh_freed(memory: u64) -> u64 {
    if !SeriesEmuCore::Runtime::Bvh::structure_freed(memory) {
        return 0;
    }
    // SAFETY: the function as it was, which takes the address; its `rax` is passed back.
    let original: extern "system" fn(u64) -> u64 =
        unsafe { std::mem::transmute(BVH_FREE.load(Ordering::Acquire)) };
    original(memory)
}

pub fn bvh_memory(blake3_hex: &str, base: usize) -> bool {
    let hooks = SeriesEmuCore::Title::Hooks::hooks(blake3_hex);
    let (Some(alloc), Some(free), Some(arena)) = (
        hooks.and_then(|h| h.bvh_alloc),
        hooks.and_then(|h| h.bvh_free),
        hooks.and_then(|h| h.bvh_arena),
    ) else {
        tracing::warn!(
            "hook: none for this build (xmem_alloc_wc_256_or_break, xmem_free_bvh, g_mem_bvh_arena_q)"
        );
        return false;
    };
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = [("xmem_alloc_wc_256_or_break", alloc), ("xmem_free_bvh", free)]
        .into_iter()
        .find(|(_, f)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f)) = differs {
        tracing::warn!(
            "hook: {name} at title+{:#x} is not the code the table names",
            f.rva
        );
        return false;
    }
    SeriesEmuCore::Runtime::Bvh::arena_at(
        base + arena,
        hooks.and_then(|h| h.bvh_alloc_fail).map(|rva| base + rva),
    );
    let placed = [
        (
            "xmem_alloc_wc_256_or_break",
            alloc,
            bvh_alloc as *const () as usize,
            &BVH_ALLOC,
        ),
        (
            "xmem_free_bvh",
            free,
            bvh_freed as *const () as usize,
            &BVH_FREE,
        ),
    ];
    for (name, f, hook, original) in placed {
        // SAFETY: the table is for this exact image (its hash), mapped at `base`, its entry

        match unsafe {
            SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
        } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (host ray tracing)", f.rva),
            Err(e) => {
                tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                return false;
            }
        }
    }
    true
}

pub(in crate::Patches) static VIEW_POOL_FREE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn view_pool_freed(slot: u64) -> u64 {
    SeriesEmuCore::Runtime::view_slot_freeing(slot);
    SeriesEmuCore::Runtime::SlotFree::defer(slot);
    SeriesEmuCore::Runtime::view_slot_freed(slot);
    0
}

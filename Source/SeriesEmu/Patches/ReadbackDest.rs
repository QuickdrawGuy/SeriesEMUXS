use super::*;

pub(in crate::Patches) extern "system" fn pager_init(window_size: u64, _pool_size: u64) -> u64 {
    let g = pager_globals();
    // SAFETY: app globals, eight bytes each, in its mapped image.
    let read = |at: usize| unsafe { (at as *const u64).read_volatile() };
    if read(g.window_a) != 0 {
        return 0;
    }
    let (pre, pre_size) = (read(g.prereserved), read(g.prereserved_size));
    let size = if pre != 0 && pre_size != 0 {
        pre_size
    } else {
        window_size
    } as usize;
    const MEM_RESERVE: u32 = 0x2000;
    const PAGE_READWRITE: u32 = 4;
    let arena = SeriesEmuCore::Runtime::Modules::XMem::XMemVirtualAlloc(
        std::ptr::null_mut(),
        size,
        MEM_RESERVE,
        0x21,
        PAGE_READWRITE,
    );
    if arena.is_null() {
        SeriesEmuCore::Runtime::Pager::not_reserved(size);
        return 0;
    }
    SeriesEmuCore::Runtime::Pager::open(arena as usize, size);
    let pieces = SeriesEmuCore::Runtime::Modules::XMem::XMemVirtualAlloc(
        std::ptr::null_mut(),
        size,
        MEM_RESERVE,
        0x21,
        PAGE_READWRITE,
    );
    if pieces.is_null() {
        SeriesEmuCore::Runtime::Pieces::not_reserved(size);
    } else {
        SeriesEmuCore::Runtime::Pieces::open(pieces as usize, size);
    }
    // SAFETY: app globals, as above; no title thread reads them

    unsafe {
        (g.window_size as *mut u64).write_volatile(size as u64);
        (g.window_b as *mut u64).write_volatile(arena as u64);
        (g.window_a as *mut u64).write_volatile(arena as u64);
    }
    1
}

pub(in crate::Patches) extern "system" fn pager_alloc_map(_cmds: usize, map: *mut u8) -> u64 {
    // SAFETY: app resource map, alive for the call.
    u64::from(unsafe { SeriesEmuCore::Runtime::Pager::alloc_map(map) })
}

pub(in crate::Patches) extern "system" fn pager_free_map(_cmds: usize, map: *mut u8) {
    // SAFETY: as above.
    unsafe { SeriesEmuCore::Runtime::Pager::free_map(map) }
}

pub(in crate::Patches) extern "system" fn pager_span_encode(_address: u64, _size: u64) -> u64 {
    0
}

pub(in crate::Patches) extern "system" fn readback_dest(item: *mut u8) -> u64 {
    let g = pager_globals();
    let calls = &g.readback;
    let at = |rva: usize| g.base + rva;
    // SAFETY: app functions at their offsets in this build, with

    let (substitute, blocks, bits, getter, set_getter, copy_wanted, new16, plain_size) = unsafe {
        (
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(at(calls.substitute)),
            std::mem::transmute::<usize, extern "system" fn(u32, u32, u32) -> u32>(
                at(calls.blocks),
            ),
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(at(calls.bits)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> usize>(at(calls.getter)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8, usize)>(at(calls.set_getter)),
            std::mem::transmute::<usize, extern "system" fn(usize, u8) -> u64>(at(
                calls.copy_wanted
            )),
            std::mem::transmute::<usize, extern "system" fn(u64) -> u64>(at(calls.new16)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> u32>(at(calls.plain_size)),
        )
    };
    // SAFETY: the item the title passed and its texture, alive for the call,

    unsafe {
        let mut format = u32::from(item.add(0xF).read());
        if (format <= 0x37 && (0x0080_0100_0010_0000u64 >> format) & 1 != 0) || format == 0x76 {
            format = substitute(format);
            item.add(0xF).write(format as u8);
        }
        let texture = item.add(0x30).cast::<*mut u8>().read_unaligned();

        let bc = (format.wrapping_sub(0x46) as u8) < 0xF
            || (format.wrapping_sub(0x5E) as u8) < 6
            || (format.wrapping_sub(0x79) as u8) < 4;
        let shift = u32::from(bc) * 2;
        let width = blocks(
            u32::from(item.add(8).cast::<u16>().read_unaligned()),
            format,
            0,
        );
        let height = blocks(
            u32::from(item.add(0xA).cast::<u16>().read_unaligned()),
            format,
            0,
        );

        let row = (bits(format).wrapping_mul(width) >> ((shift ^ 3) & 31)).wrapping_add(0xFF)
            & 0xFFFF_FF00;
        let pitch = if row >= 0x101 { row } else { 0x100 };
        item.add(0x58).cast::<u32>().write_unaligned(pitch);
        let depth = if item.add(0xE).read() == 3 {
            u32::from(item.add(0xC).cast::<u16>().read_unaligned())
        } else {
            1
        };
        item.add(0x24)
            .cast::<u32>()
            .write_unaligned(depth.wrapping_mul(height).wrapping_mul(pitch >> shift));
        item.add(0x50).cast::<u64>().write_unaligned(0);

        let resource = texture.add(0x20).cast::<usize>().read_unaligned();
        if crate::CopyBack::card_written(resource) {
            let mut block = [0u64; 4];
            let b = block.as_mut_ptr().cast::<u8>();
            std::ptr::copy_nonoverlapping(item.add(8).cast_const(), b, 14);
            b.add(8).write(0);
            b.add(0xC).write(b.add(0xC).read() & !0x10);
            b.add(0xE).write(texture.add(0x10).read() & 3);
            b.add(0x18)
                .cast::<u32>()
                .write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
            b.add(0x1C).write(item.add(0x48).read());
            let layout = getter(b);
            set_getter(item, layout);
            return crate::CopyBack::item_block(item as usize, resource, layout);
        }

        let mut block = [0u64; 4];
        let b = block.as_mut_ptr().cast::<u8>();
        b.cast::<u64>()
            .write_unaligned(texture.add(0x38).cast::<u64>().read_unaligned());
        b.add(6)
            .cast::<u64>()
            .write_unaligned(texture.add(0x3E).cast::<u64>().read_unaligned());
        b.add(0xE).write(texture.add(0x10).read() & 3);
        b.add(0x10)
            .cast::<u64>()
            .write_unaligned(item.add(0x40).cast::<u64>().read_unaligned());
        b.add(0x18)
            .cast::<u32>()
            .write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
        b.add(0x1C).write(item.add(0x48).read());
        set_getter(item, getter(b));
        let mut memory = texture.add(0x18).cast::<u64>().read_unaligned();
        if memory == 0 {
            let resource = texture.add(0x20).cast::<*mut usize>().read_unaligned();
            let vtable = resource.read() as *const usize;
            let gpu_address: extern "system" fn(*mut usize) -> u64 =
                std::mem::transmute(vtable.add(11).read());
            memory = gpu_address(resource);
        }
        let bytes = u32::from(texture.add(0xC).cast::<u16>().read_unaligned() & 0xFFF)
            .wrapping_mul(texture.add(8).cast::<u32>().read_unaligned());
        if copy_wanted(
            texture.add(0x30).cast::<usize>().read_unaligned(),
            texture.add(0x44).read(),
        ) != 0
        {
            memory = new16(u64::from(bytes));
            item.add(0x50).cast::<u64>().write_unaligned(memory);
        }
        item.add(0x18).cast::<u64>().write_unaligned(memory);
        let size = if bytes != 0 {
            bytes
        } else {
            plain_size(item.add(8))
        };
        item.add(0x24).cast::<u32>().write_unaligned(size);
        u64::from(size)
    }
}

pub fn stream_pager(blake3_hex: &str, base: usize, budget: Option<u64>) -> Result<(), String> {
    let Some(p) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.stream_pager) else {
        return Err("no table of the streaming pager's entry points for this build (stream pager): the layer serves \
                    streamed memory only through its allocator in the pager's place"
            .into());
    };
    let replacements = [
        ("xmem_pager_init", p.init, pager_init as *const () as usize),
        (
            "xmem_pager_alloc_resource_map",
            p.alloc_map,
            pager_alloc_map as *const () as usize,
        ),
        (
            "xmem_pager_free_resource_map",
            p.free_map,
            pager_free_map as *const () as usize,
        ),
        (
            "xmem_pager_span_encode",
            p.span_encode,
            pager_span_encode as *const () as usize,
        ),
        (
            "xmem_readback_item_alloc_dest_q",
            p.readback_dest,
            readback_dest as *const () as usize,
        ),
    ];
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = replacements
        .iter()
        .find(|(_, f, _)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f, _)) = differs {
        return Err(format!(
            "{name} at title+{:#x} is not the code the table names (stream pager): the layer serves streamed memory \
             only through its allocator in the pager's place",
            f.rva
        ));
    }
    let _ = PAGER_GLOBALS.set(PagerGlobals {
        window_a: base + p.window_a,
        window_size: base + p.window_size,
        window_b: base + p.window_b,
        prereserved: base + p.prereserved,
        prereserved_size: base + p.prereserved_size,
        readback: p.readback_calls,
        base,
    });
    SeriesEmuCore::Runtime::Pager::install(
        SeriesEmuCore::Runtime::Pager::Title {
            lock: base + p.lock,
            lock_fn: base + p.lock_fn,
            unlock_fn: base + p.unlock_fn,
            used: base + p.used,
            budget: base + p.budget,
            starved: base + p.starved,
            peak: base + p.peak,
            categories: base + p.categories,
        },
        SeriesEmuCore::Runtime::Modules::DirectStorage::destination_in_flight,
        budget,
    );
    for (name, f, hook) in replacements {
        // SAFETY: the table is for this exact image (its hash), mapped at

        match unsafe { SeriesEmuCore::Execution::replace(base + f.rva, f.entry, hook) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} replaced (stream pager)", f.rva),

            Err(e) => panic!(
                "{name} at title+{:#x} not replaced after its entry was compared: {e}; the pager would be \
                              half replaced",
                f.rva
            ),
        }
    }
    Ok(())
}

pub(in crate::Patches) static PHASE_INVOKE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static PHASE_ID: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static PHASE_NAMES: std::sync::OnceLock<Vec<(&'static str, &'static str)>> =
    std::sync::OnceLock::new();

pub(in crate::Patches) extern "system" fn phase_invoke(phase: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize) -> u64 =
        unsafe { std::mem::transmute(PHASE_INVOKE.load(Ordering::Acquire)) };
    // SAFETY: app record of the phase, which it is about to read.
    let id = unsafe { ((phase + PHASE_ID.load(Ordering::Relaxed)) as *const u32).read_unaligned() };
    let names = PHASE_NAMES
        .get()
        .and_then(|names| names.get(id as usize))
        .copied();
    let _zone = SeriesEmuCore::Profiling::Zone::named(names.map_or("title records a phase", |n| n.1));
    let before = SeriesEmuCore::Runtime::CardZones::title_records(names.map(|n| n.0));
    let result = original(phase);
    SeriesEmuCore::Runtime::CardZones::title_records(before);
    result
}

pub fn render_phases(blake3_hex: &str, base: usize) {
    if !SeriesEmuCore::Profiling::ON {
        return;
    }
    const WITHOUT: &str = "the zones of the card's time are not grouped by app phases";
    let Some(phases) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.render_phases)
    else {
        tracing::warn!("hook: none for this build (render phases): {WITHOUT}");
        return;
    };
    PHASE_ID.store(phases.id, Ordering::Relaxed);
    let _ = PHASE_NAMES.set(
        (0..256u32)
            .map(|id| -> (&'static str, &'static str) {
                let text = match phases.names.iter().find(|(n, _)| *n == id) {
                    Some((_, name)) => format!("phase {id}: {name}"),
                    None => format!("phase {id}"),
                };
                let recorded = format!("title records {text}");
                (
                    Box::leak(text.into_boxed_str()),
                    Box::leak(recorded.into_boxed_str()),
                )
            })
            .collect(),
    );
    let f = phases.invoke;
    // SAFETY: the table is for this exact image (its hash), mapped at

    match unsafe {
        SeriesEmuCore::Execution::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            phase_invoke as *const () as usize,
            &PHASE_INVOKE,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: frame_render_phase_invoke at title+{:#x} (render phases)",
            f.rva
        ),
        Err(e) => tracing::warn!(
            "hook: frame_render_phase_invoke at title+{:#x} not placed: {e}; {WITHOUT} (render phases)",
            f.rva
        ),
    }
}

pub(in crate::Patches) static PHASES_CREATE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn phases_created() -> u64 {
    // SAFETY: the function as it was; it takes no argument.
    let original: extern "system" fn() -> u64 =
        unsafe { std::mem::transmute(PHASES_CREATE.load(Ordering::Acquire)) };
    let result = original();
    SeriesEmuCore::Runtime::Modules::D3D12x::wait_until_all_made();
    result
}

pub fn render_phases_create(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "a first run's world starts while its pipelines are still being made";
    let Some(f) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.render_phases_create)
    else {
        tracing::warn!("hook: none for this build (frame_render_phases_create): {WITHOUT}");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at

    match unsafe {
        SeriesEmuCore::Execution::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            phases_created as *const () as usize,
            &PHASES_CREATE,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: frame_render_phases_create at title+{:#x} (held until every pipeline is made)",
            f.rva
        ),
        Err(e) => tracing::warn!(
            "hook: frame_render_phases_create at title+{:#x} not placed: {e}; {WITHOUT}",
            f.rva
        ),
    }
}

pub(in crate::Patches) static INGAME_TICK: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn ingame_ticking(state: usize) -> usize {
    // SAFETY: the function as it was; its caller passes the state alone.
    let original: extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(INGAME_TICK.load(Ordering::Acquire)) };
    SeriesEmuCore::Runtime::Reflex::tick_begin();
    let result = original(state);
    SeriesEmuCore::Runtime::Reflex::tick_end();
    result
}

pub(in crate::Patches) static POST_FRAME_TOKEN: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn frame_token_posting(token: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64) -> u64 =
        unsafe { std::mem::transmute(POST_FRAME_TOKEN.load(Ordering::Acquire)) };
    SeriesEmuCore::Runtime::Reflex::frame_posted(token);
    SeriesEmuCore::Runtime::Dlss::render_frame_begins();
    original(token)
}

pub fn reflex(blake3_hex: &str, base: usize) {
    let hooks = SeriesEmuCore::Title::Hooks::hooks(blake3_hex);
    const NO_TICK: &str = "Reflex's markers have no simulation and its sleep is not called";
    const NO_POST: &str = "no present carries its tick's frame number, and a change of upscaler waits for the next start";
    let places = [
        (
            "frame_game_state_ingame_tick_q",
            hooks.and_then(|h| h.ingame_tick),
            ingame_ticking as *const () as usize,
            &INGAME_TICK,
            NO_TICK,
        ),
        (
            "frame_post_frame_token",
            hooks.and_then(|h| h.post_frame_token),
            frame_token_posting as *const () as usize,
            &POST_FRAME_TOKEN,
            NO_POST,
        ),
    ];
    for (name, function, replacement, original, without) in places {
        let Some(f) = function else {
            tracing::warn!("hook: none for this build ({name}): {without}");
            continue;
        };
        // SAFETY: the table is for this exact image (its hash), mapped at

        match unsafe {
            SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, replacement, original)
        } {
            Ok(()) => {
                tracing::debug!("hook: {name} at title+{:#x} (Reflex)", f.rva);
                if std::ptr::eq(original, &POST_FRAME_TOKEN) {
                    SeriesEmuCore::Runtime::Dlss::render_thread_hooked();
                }
            }
            Err(e) => tracing::warn!(
                "hook: {name} at title+{:#x} not placed: {e}; {without}",
                f.rva
            ),
        }
    }
}

pub(in crate::Patches) static GLOBAL_TABLE_BINDS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

pub(in crate::Patches) static GLOBAL_TABLE_WRITTEN: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

pub(in crate::Patches) static GLOBAL_TABLE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(in crate::Patches) static GLOBAL_TABLE_COUNTS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

pub(in crate::Patches) fn global_table_bound<const N: usize>(context: u64, block: u64) -> u64 {
    // SAFETY: the function as it was, two integer arguments.
    let original: extern "system" fn(u64, u64) -> u64 =
        unsafe { std::mem::transmute(GLOBAL_TABLE_BINDS[N].load(Ordering::Acquire)) };
    let index = block as u32 as usize;
    let written = index < GLOBAL_TABLE_WRITTEN[1].load(Ordering::Relaxed)
        // SAFETY: app array of a byte per block, in its image.
        && unsafe { ((GLOBAL_TABLE_WRITTEN[0].load(Ordering::Relaxed) + index) as *const u8).read_volatile() } & 1 != 0;
    if written || GLOBAL_TABLE_INSIDE.get() {
        return original(context, block);
    }
    let held = match GLOBAL_TABLE_LOCK.try_lock() {
        Ok(held) => held,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            let waited = GLOBAL_TABLE_COUNTS[1].fetch_add(1, Ordering::Relaxed) + 1;
            if waited.is_power_of_two() {
                tracing::debug!(
                    "global tables: a frame's first bind found another thread in one {waited} times so far, of {} \
                     first binds",
                    GLOBAL_TABLE_COUNTS[0].load(Ordering::Relaxed) + 1
                );
            }
            GLOBAL_TABLE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
        }
    };
    GLOBAL_TABLE_COUNTS[0].fetch_add(1, Ordering::Relaxed);
    GLOBAL_TABLE_INSIDE.set(true);
    let result = original(context, block);
    GLOBAL_TABLE_INSIDE.set(false);
    drop(held);
    result
}

pub(in crate::Patches) extern "system" fn global_table_bound_gfx(context: u64, block: u64) -> u64 {
    global_table_bound::<0>(context, block)
}

pub(in crate::Patches) extern "system" fn global_table_bound_compute(context: u64, block: u64) -> u64 {
    global_table_bound::<1>(context, block)
}

pub fn global_tables(blake3_hex: &str, base: usize) {
    const WITHOUT: &str =
        "threads that record may rewrite a shared table of views while another reads it";
    let Some(tables) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.global_tables)
    else {
        tracing::warn!("hook: none for this build (global tables): {WITHOUT}");
        return;
    };
    GLOBAL_TABLE_WRITTEN[0].store(base + tables.written, Ordering::Relaxed);
    GLOBAL_TABLE_WRITTEN[1].store(tables.blocks, Ordering::Relaxed);
    let binds = [
        (
            "desc_global_table_bind_gfx_q",
            global_table_bound_gfx as *const () as usize,
        ),
        (
            "desc_global_table_bind_compute_q",
            global_table_bound_compute as *const () as usize,
        ),
    ];
    for (((name, hook), f), original) in binds
        .into_iter()
        .zip(&tables.binds)
        .zip(&GLOBAL_TABLE_BINDS)
    {
        // SAFETY: the table is for this exact image (its hash), mapped at

        match unsafe {
            SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
        } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (global tables)", f.rva),
            Err(e) => tracing::warn!(
                "hook: {name} at title+{:#x} not placed: {e}; {WITHOUT} (global tables)",
                f.rva
            ),
        }
    }
}

pub(in crate::Patches) static TABLE_FILLS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

pub(in crate::Patches) fn table_filled<const N: usize>(block: u64, layout: u64, table: u64) -> u64 {
    // SAFETY: the function as it was, three integer arguments; it returns

    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(TABLE_FILLS[N].load(Ordering::Acquire)) };
    let result = original(block, layout, table);
    SeriesEmuCore::Runtime::TableFill::filled(table, layout);
    result
}

pub(in crate::Patches) extern "system" fn table_filled_gfx(block: u64, layout: u64, table: u64) -> u64 {
    table_filled::<0>(block, layout, table)
}

pub(in crate::Patches) extern "system" fn table_filled_compute(block: u64, layout: u64, table: u64) -> u64 {
    table_filled::<1>(block, layout, table)
}

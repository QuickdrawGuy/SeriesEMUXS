use super::*;

pub fn constant_uploads(blake3_hex: &str, base: usize) {
    let Some(hooks) =
        SeriesEmuCore::Title::Hooks::hooks(blake3_hex).filter(|h| !h.constant_alignments.is_empty())
    else {
        tracing::warn!(
            "hook: none for this build (constant buffer uploads): tables' constant views are copied"
        );
        return;
    };
    let placed = hooks
        .constant_alignments
        .iter()
        // SAFETY: the table is for this exact image (its hash), mapped at
        .filter(|&&rva| {
            match unsafe {
                SeriesEmuCore::Execution::patch(
                    base + rva,
                    &[0x41, 0xB8, 0x10, 0, 0, 0],
                    &[0x41, 0xB8, 0, 1, 0, 0],
                )
            } {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("hook: constant alignment at title+{rva:#x} not patched: {e}");
                    false
                }
            }
        })
        .count();
    tracing::debug!(
        "hook: {placed} of {} constant buffer uploads allocate on 256 bytes of the transient pool (bound in place)",
        hooks.constant_alignments.len()
    );
}

pub fn ui_pool_bytes_for(w: u32, h: u32) -> u32 {
    let surface_64k = |sw: u32, sh: u32| -> u64 {
        u64::from(sw.div_ceil(128)) * u64::from(sh.div_ceil(128)) * 65_536
    };
    let total = surface_64k(3840, 2160) * 2 + surface_64k(w, h) * 2;
    total.next_multiple_of(2 << 20) as u32
}

pub fn ui_pool_for_resolution(blake3_hex: &str, base: usize, series_s: bool, (w, h): (u32, u32)) {
    const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
    const UI_POOL_X: usize = 0x0247_AD4A;
    const UI_POOL_S: usize = 0x0247_AD45;
    if blake3_hex != RETAIL_BUILD {
        return;
    }

    if (!series_s && (w, h) == (3840, 2160)) || (series_s && (w, h) == (1920, 1080)) {
        return;
    }
    let pool = ui_pool_bytes_for(w, h);
    let bytes = pool.to_le_bytes();
    let (rva, expected, replacement) = if series_s {
        (
            UI_POOL_S,
            [0xB8, 0x00, 0x00, 0x20, 0x05],
            [0xB8, bytes[0], bytes[1], bytes[2], bytes[3]],
        )
    } else {
        (
            UI_POOL_X,
            [0xB9, 0x00, 0x00, 0x00, 0x04],
            [0xB9, bytes[0], bytes[1], bytes[2], bytes[3]],
        )
    };
    // SAFETY: verified retail build hash and exact stock opcode bytes before patching.
    match unsafe { SeriesEmuCore::Execution::patch(base + rva, &expected, &replacement) } {
        Ok(()) => {
            tracing::info!(
                width = w,
                height = h,
                pool_mb = pool >> 20,
                "hook: UI memory pool patched for custom resolution"
            );
            println!(
                "resolution     UI memory pool adjusted to {} MiB for {w}x{h}",
                pool >> 20
            );
        }
        Err(e) => {
            tracing::warn!("hook: UI pool at title+{rva:#x} not patched: {e}");
        }
    }
}

#[cfg(test)]
pub(in crate::Patches) mod UiPoolTests {
    use super::ui_pool_bytes_for;

    #[test]
    fn ui_pool_matches_known_console_and_1440p_sizes() {
        assert_eq!(ui_pool_bytes_for(1920, 1080), 0x0520_0000);
        assert_eq!(ui_pool_bytes_for(2560, 1440), 0x05E0_0000);
        assert_eq!(ui_pool_bytes_for(3840, 2160), 0x0800_0000);
        assert_eq!(ui_pool_bytes_for(1664, 936), 0x04E0_0000);
        assert_eq!(ui_pool_bytes_for(1280, 720), 0x0480_0000);
    }
}

pub(in crate::Patches) const WC_HEAP: u64 = 0xF000_0000;

pub(in crate::Patches) const ALIAS_PAGES: u32 = 0x8000;

pub(in crate::Patches) static WC_HEAP_ALLOC: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static WC_HEAP_FREE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn wc_heap_alloc(allocator: u64, size: u64, align: u64) -> u64 {
    // SAFETY: the function as it was, with its arguments.
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(WC_HEAP_ALLOC.load(Ordering::Acquire)) };
    let at = original(allocator, size, align);
    SeriesEmuCore::Runtime::Wcdemand::allocated(allocator as usize, at as usize, size as usize);
    at
}

pub(in crate::Patches) extern "system" fn wc_heap_free(allocator: u64, at: u64) -> u64 {
    SeriesEmuCore::Runtime::Wcdemand::freeing(allocator as usize, at as usize);
    // SAFETY: the function as it was, with its arguments; its `rax` is passed back.
    let original: extern "system" fn(u64, u64) -> u64 =
        unsafe { std::mem::transmute(WC_HEAP_FREE.load(Ordering::Acquire)) };
    original(allocator, at)
}

pub fn capacities(blake3_hex: &str, base: usize) {
    let Some(c) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.capacities.as_ref())
    else {
        tracing::warn!(
            "hook: none for this build (capacities): the write-combined heap and the alias pool are the console's"
        );
        return;
    };
    SeriesEmuCore::Runtime::title_wc_heap(base + c.wc_heap_allocator);

    let entries = [
        (
            "xmem_extheap_alloc_vfn",
            c.wc_heap_alloc,
            wc_heap_alloc as *const () as usize,
            &WC_HEAP_ALLOC,
        ),
        (
            "xmem_extheap_free_vfn",
            c.wc_heap_free,
            wc_heap_free as *const () as usize,
            &WC_HEAP_FREE,
        ),
    ];
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = entries
        .iter()
        .find(|(_, f, ..)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    match differs {
        Some((name, f, ..)) => tracing::warn!(
            "hook: {name} at title+{:#x} is not the code the table names",
            f.rva
        ),
        None => {
            // SAFETY: the table is for this exact image (its hash), mapped at `base`, its

            let placed = entries.iter().all(|&(name, f, hook, original)| {
                match unsafe {
                    SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
                } {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                        false
                    }
                }
            });
            if placed {
                SeriesEmuCore::Runtime::Wcdemand::arm(base + c.wc_heap_allocator);
                tracing::debug!(
                    "hook: write-combined heap reserved, committed as the title allocates from it"
                );
            }
        }
    }

    let heap = c
        .wc_heap
        .iter()
        .filter(|&&(rva, size)| {
            match unsafe {
                SeriesEmuCore::Execution::patch(base + rva, &size.to_le_bytes(), &WC_HEAP.to_le_bytes())
            } {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!(
                        "hook: write-combined heap size at title+{rva:#x} not patched: {e}"
                    );
                    false
                }
            }
        })
        .count();
    tracing::debug!(
        "hook: write-combined heap of {WC_HEAP:#x} bytes in {heap} of {} rows of app sizes",
        c.wc_heap.len()
    );

    let table =
        match SeriesEmuCore::Execution::near_data(base + c.alias_page_table, ALIAS_PAGES as usize * 8) {
            Ok(table) => table,
            Err(e) => {
                tracing::warn!("hook: alias pool not enlarged: {e}");
                return;
            }
        };

    let lea = |rva: usize, head: [u8; 3], to: usize| -> Option<[u8; 7]> {
        let disp = i32::try_from(to as i64 - (base + rva + 7) as i64).ok()?;
        let mut code = [0u8; 7];
        code[..3].copy_from_slice(&head);
        code[3..].copy_from_slice(&disp.to_le_bytes());
        Some(code)
    };
    let image = base + c.alias_page_table;
    let mut moved = 0;
    for &(rva, head) in &c.alias_page_table_uses {
        let done = match (lea(rva, head, image), lea(rva, head, table)) {
            (Some(old), Some(new)) => unsafe { SeriesEmuCore::Execution::patch(base + rva, &old, &new) }
                .map_err(|e| e.to_string()),
            _ => Err("the table of ours is out of reach".to_owned()),
        };
        if let Err(e) = done {
            tracing::warn!(
                "hook: alias pool not enlarged: its page table's use at title+{rva:#x}: {e}"
            );
            break;
        }
        moved += 1;
    }
    if moved < c.alias_page_table_uses.len() {
        for &(rva, head) in &c.alias_page_table_uses[..moved] {
            if let (Some(old), Some(new)) = (lea(rva, head, image), lea(rva, head, table)) {
                // SAFETY: as above; the bytes written a moment ago.
                let _ = unsafe { SeriesEmuCore::Execution::patch(base + rva, &new, &old) };
            }
        }
        return;
    }
    let pages = c
        .alias_pages
        .iter()
        .filter(|&&(rva, opcode, count)| {
            let code = |n: u32| {
                let mut code = [opcode; 5];
                code[1..].copy_from_slice(&n.to_le_bytes());
                code
            };
            match unsafe { SeriesEmuCore::Execution::patch(base + rva, &code(count), &code(ALIAS_PAGES)) }
            {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!(
                        "hook: alias pool page count at title+{rva:#x} not patched: {e}"
                    );
                    false
                }
            }
        })
        .count();
    if pages > 0 {
        SeriesEmuCore::Runtime::alias_pool_pages(ALIAS_PAGES as usize);
    }
    tracing::debug!(
        "hook: alias pool of {ALIAS_PAGES:#x} pages ({} MiB) in {pages} of {} console models' counts, its page table moved to {table:#x}",
        ALIAS_PAGES as usize >> 4,
        c.alias_pages.len()
    );
}

pub(in crate::Patches) static RELEASE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static RELEASE_MAP: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static VERTEX_FILLS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

pub(in crate::Patches) static WINDOW_GLOBALS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

pub(in crate::Patches) fn pager_windows() -> SeriesEmuCore::Runtime::Streamed::Windows {
    // SAFETY: app globals, eight bytes each, in its mapped image

    let read = |i: usize| unsafe {
        (WINDOW_GLOBALS[i].load(Ordering::Relaxed) as *const usize).read_volatile()
    };
    SeriesEmuCore::Runtime::Streamed::Windows {
        cpu: read(0),
        size: read(1),
        gpu: read(2),
    }
}

pub(in crate::Patches) unsafe fn physical_chunks(map: *const u8) -> Vec<(usize, usize)> {
    // SAFETY: by the contract, the header and the chunks it counts.
    unsafe {
        let (virtuals, physicals) = (usize::from(map.read()), usize::from(map.add(1).read()));
        (virtuals..virtuals + physicals)
            .map(|i| {
                let chunk = map.add(16 + 24 * i).cast::<u64>();
                (
                    chunk.add(1).read_unaligned() as usize,
                    chunk.add(2).read_unaligned() as usize,
                )
            })
            .collect()
    }
}

pub(in crate::Patches) extern "system" fn chunks_placed(map: *const u8) {
    // SAFETY: the map the title passed, alive for this call.
    let chunks = unsafe { physical_chunks(map) };
    SeriesEmuCore::Runtime::Streamed::placed(pager_windows(), &chunks);
}

pub(in crate::Patches) extern "system" fn chunk_released(address: u64, size: u64, is_physical: u64) -> u64 {
    // SAFETY: as above, three arguments.
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(RELEASE.load(Ordering::Acquire)) };

    if is_physical & 0xff != 0 {
        SeriesEmuCore::Runtime::Streamed::released(
            pager_windows(),
            address as usize,
            size as usize,
            SeriesEmuCore::Runtime::Streamed::Release::Chunk,
        );
    }
    original(address, size, is_physical)
}

pub(in crate::Patches) extern "system" fn map_released(manager: usize, map: *const u8) -> u64 {
    // SAFETY: as above, two arguments.
    let original: extern "system" fn(usize, *const u8) -> u64 =
        unsafe { std::mem::transmute(RELEASE_MAP.load(Ordering::Acquire)) };
    // SAFETY: the map the title passed, alive for this call.
    let (whole, chunks) = unsafe {
        (
            map.add(2).cast::<u16>().read_unaligned() != 0,
            physical_chunks(map),
        )
    };
    let windows = pager_windows();
    for (address, size) in chunks {
        if address != 0 && (whole || size < 0x801) {
            SeriesEmuCore::Runtime::Streamed::released(
                windows,
                address,
                size,
                SeriesEmuCore::Runtime::Streamed::Release::InMap,
            );
        }
    }
    original(manager, map)
}

pub(in crate::Patches) fn vertex_copy_filled<const N: usize>(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; it takes at most four integer

    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(VERTEX_FILLS[N].load(Ordering::Acquire)) };
    let result = original(owner, b, c, d);
    // SAFETY: the owner the title passed, alive for this call: its current

    let (memory, len) = unsafe {
        let copy = (owner as *const u8)
            .add(32)
            .cast::<usize>()
            .read_unaligned();
        let buffer = if copy == 0 {
            0
        } else {
            (copy as *const u8).add(32).cast::<usize>().read_unaligned()
        };
        if buffer == 0 {
            (0, 0)
        } else {
            let buffer = resource_at(buffer as *const u8);
            (buffer.memory, buffer.len)
        }
    };
    SeriesEmuCore::Runtime::Streamed::filled(pager_windows(), memory, len);
    result
}

pub(in crate::Patches) extern "system" fn vertex_copy_filled_0(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<0>(owner, b, c, d)
}

pub(in crate::Patches) extern "system" fn vertex_copy_filled_1(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<1>(owner, b, c, d)
}

pub(in crate::Patches) extern "system" fn vertex_copy_filled_2(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<2>(owner, b, c, d)
}

pub fn streamed_final(blake3_hex: &str, base: usize) {
    let Some(chunks) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.streamed) else {
        tracing::warn!("hook: none for this build (streamed chunks): no streamed chunk is final");
        return;
    };
    for (slot, rva) in
        WINDOW_GLOBALS
            .iter()
            .zip([chunks.window_a, chunks.window_size, chunks.window_b])
    {
        slot.store(base + rva, Ordering::Relaxed);
    }

    let fills = [
        (
            "gbuf_vertex_copy_fill_q",
            vertex_copy_filled_0 as *const () as usize,
        ),
        (
            "gbuf_vertex_copy_fill_from_editor_q",
            vertex_copy_filled_1 as *const () as usize,
        ),
        (
            "gbuf_vertex_copy_fill_b_q",
            vertex_copy_filled_2 as *const () as usize,
        ),
    ];
    for (((name, hook), f), original) in fills
        .into_iter()
        .zip(&chunks.vertex_copy_fills)
        .zip(&VERTEX_FILLS)
    {
        // SAFETY: the table is for this exact image (its hash), mapped at

        match unsafe {
            SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
        } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (streamed chunks)", f.rva),
            Err(e) => tracing::warn!(
                "hook: {name} at title+{:#x} not placed: {e}; vertex copies it fills keep the bytes \
                 they were made with (streamed chunks)",
                f.rva
            ),
        }
    }

    let detours = [
        (
            "xmem_stream_free_single_chunk_q",
            &chunks.release,
            chunk_released as *const () as usize,
            &RELEASE,
        ),
        (
            "xmem_resource_map_release_q",
            &chunks.release_map,
            map_released as *const () as usize,
            &RELEASE_MAP,
        ),
    ];
    for (name, f, hook, original) in detours {
        // SAFETY: the table is for this exact image (its hash), mapped at

        match unsafe {
            SeriesEmuCore::Execution::detour(base + f.rva, f.entry, f.rip_relative, hook, original)
        } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (streamed chunks)", f.rva),
            Err(e) => {
                tracing::warn!(
                    "hook: {name} at title+{:#x} not placed: {e}; no streamed chunk is final \
                     (streamed chunks)",
                    f.rva
                );
                return;
            }
        }
    }
    let f = &chunks.place;
    // SAFETY: as above; the function is replaced for good (its entry is

    match unsafe {
        SeriesEmuCore::Execution::replace(base + f.rva, f.entry, chunks_placed as *const () as usize)
    } {
        Ok(()) => tracing::debug!(
            "hook: xmem_pager_writeback_ranges_if_unaliased_q at title+{:#x} replaced (streamed chunks)",
            f.rva
        ),
        Err(e) => {
            tracing::warn!(
                "hook: xmem_pager_writeback_ranges_if_unaliased_q at title+{:#x} not replaced: {e}; no \
                 streamed chunk is final (streamed chunks)",
                f.rva
            );
            return;
        }
    }
}

pub(in crate::Patches) static PAGER_GLOBALS: std::sync::OnceLock<PagerGlobals> = std::sync::OnceLock::new();

pub(in crate::Patches) struct PagerGlobals {
    pub(in crate::Patches) window_a: usize,
    pub(in crate::Patches) window_size: usize,
    pub(in crate::Patches) window_b: usize,
    pub(in crate::Patches) prereserved: usize,
    pub(in crate::Patches) prereserved_size: usize,
    pub(in crate::Patches) readback: SeriesEmuCore::Title::Hooks::ReadbackCalls,
    pub(in crate::Patches) base: usize,
}

pub(in crate::Patches) fn pager_globals() -> &'static PagerGlobals {
    PAGER_GLOBALS
        .get()
        .expect("set before the replacements are placed")
}

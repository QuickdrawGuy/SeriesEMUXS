use super::*;

pub(in crate::Mips) unsafe fn give_image(t: &At, item: usize, handle: u64, site: u64) {
    let c = &t.m.calls;
    // SAFETY: by the caller; app layout object and functions.
    unsafe {
        if get::<u64>(item + 0x50) != 0 {
            warn(Warn::LoadedCopy, || {
                format!(
                    "readback item {item:#x} of loaded handle {handle:#x} has a GPU copy destination"
                )
            });
        }
        let layout = get::<usize>(item + 0x38);
        if layout == 0 || get::<usize>(layout) != t.g(t.m.globals.layout_vtable) {
            unreached(
                site,
                "a loaded texture's readback item has no layout object of the title's",
            );
        }

        let plain_size: extern "system" fn(usize) -> u32 =
            std::mem::transmute(get::<usize>(get::<usize>(layout) + 56));
        let size = plain_size(layout);
        put::<u32>(item + 0x24, size);

        let to = t.call1(c.new16, u64::from(size)) as usize;
        if to == 0 {
            unreached(
                site,
                "xmem_new16 gave no memory for a readback item's image",
            );
        }

        let level = get::<u32>(item + 0x40);
        let Some(image) = layer::level_image(handle, level) else {
            unreached(
                site,
                "a wind readback's texture has no plain image (runtime premise line says why)",
            );
        };
        let measures = Measures {
            row: get::<u32>(layout + 32),
            slice: get::<u32>(layout + 36),
            rows: get::<u32>(layout + 40),
            depth: get::<u32>(layout + 44),
        };
        lay_out(
            &image,
            measures,
            to as *mut u8,
            size as usize,
            "a wind readback item",
        );

        t.call1(c.item_free_source, item as u64);
        put::<u64>(item + 0x18, to as u64);
        let mut bytes = get::<u32>(item + 0x24);
        if bytes == 0 {
            bytes = t.call1(c.plain_size, (item + 8) as u64) as u32;
        }
        put::<u32>(item + 0x24, bytes);
        put::<u8>(item + 0x4A, 1);

        put::<u8>(item + 0x49, 1);
    }
}

pub(in crate::Mips) extern "system" fn bc_level0(texture: u64) -> u64 {
    let t = at();
    let tex = texture as usize;
    // SAFETY: app texture and its allocation of the cache.
    unsafe {
        let cache = t.call1(t.m.calls.new16, 0x4508) as usize;
        let handle = loaded_handle(tex);

        let item = readback_item(t, texture, 0, handle.is_none());
        if let Some(handle) = handle
            && item != 0
        {
            give_image(t, item, handle, 0x1_456E_19AE);
        }
        put::<u64>(cache, item as u64);

        if !block_format(get::<u8>(tex + 0x3F)) {
            unreached(
                0x1_456E_1A3C,
                "the wind's level 0 readback of a texture of no block format",
            );
        }

        std::ptr::write_bytes((cache + 0x4008) as *mut u8, 0xFF, 0x400);
        std::ptr::write_bytes((cache + 0x4408) as *mut u8, 0, 0x100);
        cache as u64
    }
}

pub(in crate::Mips) extern "system" fn wind_levels(entry: u64) -> u64 {
    let t = at();
    let c = &t.m.calls;
    let e = entry as usize;
    // SAFETY: app entry, its array {+0xD8 capacity, +0xDC count,

    unsafe {
        let texture = get::<u64>(e + 0xD0);
        if texture == 0 || get::<u32>(e + 0xDC) != 0 {
            return texture;
        }

        let mut levels = 1u32;
        if get::<u8>(e + 0xB9) == 1 {
            levels = u32::from(get::<u8>(texture as usize + 0x42));
            if levels == 0 {
                put::<u32>(e + 0xDC, 0);
                return texture;
            }
        }

        let count = if get::<u32>(e + 0xD8) >= levels {
            0
        } else {
            t.call2(c.array_reserve, (e + 0xD8) as u64, u64::from(levels));
            get::<u32>(e + 0xDC)
        };
        if count != levels {
            let items = get::<usize>(e + 0xE0);
            std::ptr::write_bytes(
                (items + 8 * count as usize) as *mut u8,
                0,
                8 * levels.wrapping_sub(count) as usize,
            );
        }
        put::<u32>(e + 0xDC, levels);
        let handle = loaded_handle(texture as usize);
        for level in 0..levels {
            let cache = t.call1(c.new16, 0x1010) as usize;
            if cache != 0 {
                let item = readback_item(t, get::<u64>(e + 0xD0), level, false);
                if let Some(handle) = handle
                    && item != 0
                {
                    give_image(t, item, handle, 0x1_4097_83AA);
                }

                for i in (0..0x1000).step_by(16) {
                    put::<u32>(cache + i, u32::MAX);
                    put::<u16>(cache + i + 12, 0);
                    put::<u64>(cache + i + 4, 0xDEAD_BEEF_DEAD_BEEF);
                }
                put::<u64>(cache + 0x1008, item as u64);
                put::<u32>(cache + 0x1000, 0x100);
            }

            put::<usize>(get::<usize>(e + 0xE0) + 8 * level as usize, cache);
        }
        get::<u64>(e + 0xE0)
    }
}

pub fn install(blake3_hex: &str, base: usize) -> Result<(), String> {
    let Some(m) = SeriesEmuCore::Title::Mips::mips(blake3_hex) else {
        return Err("no table of mip streaming's functions for this build (mips): the layer serves mip levels only \
                    under handles, through their replacements"
            .into());
    };
    let mut replacements: Vec<(&str, &Function, usize)> = vec![
        (
            "tex_mip_residency_update_q",
            &m.residency_update,
            residency_update as *const () as usize,
        ),
        (
            "tex_mip_release_levels_q",
            &m.release_levels,
            release_levels as *const () as usize,
        ),
        (
            "tex_mip_release_ready_q",
            &m.release_ready,
            release_ready as *const () as usize,
        ),
        (
            "tex_mip_drop_ready_q",
            &m.drop_ready,
            drop_ready as *const () as usize,
        ),
        (
            "tex_mip_swap_in_levels",
            &m.swap_in,
            swap_in as *const () as usize,
        ),
        (
            "tex_mip_slot_free_memory_q",
            &m.slot_free_memory,
            slot_free_memory as *const () as usize,
        ),
        (
            "tex_get_gpu_address",
            &m.gpu_address,
            gpu_address as *const () as usize,
        ),
        (
            "desc_write_texture_srv",
            &m.write_view,
            write_view as *const () as usize,
        ),
        (
            "desc_rewrite_texture_srv_mip_range",
            &m.rewrite_view,
            rewrite_view as *const () as usize,
        ),
        (
            "tex_hashed_texture_readback_once_q",
            &m.readback_once,
            readback_once as *const () as usize,
        ),
        (
            "tex_init_loaded_q",
            &m.init_loaded,
            init_loaded as *const () as usize,
        ),
        ("tex_release", &m.release, release as *const () as usize),
        (
            "tex_bc_readback_sync_level0_q",
            &m.bc_level0,
            bc_level0 as *const () as usize,
        ),
        (
            "tex_wind_entry_level_readbacks_create_q",
            &m.wind_levels,
            wind_levels as *const () as usize,
        ),
        (
            "tex_rows_u32_read_from_memory_q",
            &m.rows_from_memory,
            rows_from_memory as *const () as usize,
        ),
    ];
    for ((name, hook), f) in FILLS.iter().zip(&m.fills) {
        replacements.push((*name, &f.function, *hook as *const () as usize));
    }
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = replacements
        .iter()
        .find(|(_, f, _)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f, _)) = differs {
        return Err(format!(
            "{name} at title+{:#x} is not the code the table names (mips): the layer serves mip levels only under \
             handles, through their replacements",
            f.rva
        ));
    }
    let sites = [
        (
            "tex_cpu_address_of_q",
            &m.ramp_address,
            ramp_address as *const () as usize,
        ),
        (
            "tex_xg_layout_create_q",
            &m.ramp_layout,
            ramp_layout as *const () as usize,
        ),
    ];
    // SAFETY: as above.
    if let Some((name, site, _)) =
        sites.iter().find(|(_, s, _)| unsafe { std::slice::from_raw_parts((base + s.rva) as *const u8, 5) } != s.bytes)
    {
        return Err(format!(
            "the colour ramp's call of {name} at title+{:#x} is not the code the table names (mips): the layer serves \
             mip levels only under handles, through their replacements",
            site.rva
        ));
    }
    let _ = AT.set(At { m, base });
    for (name, site, hook) in sites {
        // SAFETY: a direct call of this exact image, compared above; the

        match unsafe { SeriesEmuCore::Execution::call_site(base + site.rva, &site.bytes, hook) } {
            Ok(()) => tracing::debug!(
                "hook: the colour ramp's call of {name} at title+{:#x} calls the layer (mips)",
                site.rva
            ),
            Err(e) => panic!(
                "the colour ramp's call of {name} at title+{:#x} not changed after it was compared: {e}",
                site.rva
            ),
        }
    }
    for (name, f, hook) in replacements {
        // SAFETY: the table is for this exact image (its hash), mapped at

        match unsafe { SeriesEmuCore::Execution::replace(base + f.rva, f.entry, hook) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} replaced (mips)", f.rva),

            Err(e) => panic!(
                "{name} at title+{:#x} not replaced after its entry was compared: {e}; mip streaming \
                              would be half replaced",
                f.rva
            ),
        }
    }
    Ok(())
}

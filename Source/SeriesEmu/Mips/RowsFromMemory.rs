use super::*;

pub(in crate::Mips) extern "system" fn layout_linear_offset(layout: *const PlainLayout, x: u32, y: u32, z: u32) -> u32 {
    // SAFETY: as above.
    let l = unsafe { &*layout };
    l.bytes_per_element
        .wrapping_mul(x)
        .wrapping_add(l.row.wrapping_mul(y))
        .wrapping_add(l.slice.wrapping_mul(z))
}

pub(in crate::Mips) extern "system" fn layout_copy(layout: *const PlainLayout, to: *mut u8, from: *const u8) -> u8 {
    // SAFETY: as above; app caller passes images of the plain size.
    unsafe {
        let bytes = (*layout).slice as usize * (*layout).depth as usize;
        if to as *const u8 != from && bytes != 0 {
            std::ptr::copy_nonoverlapping(from, to, bytes);
        }
    }
    1
}

pub(in crate::Mips) extern "system" fn layout_slice_size(layout: *const PlainLayout) -> u64 {
    // SAFETY: as above.
    unsafe { (*layout).slice_size }
}

pub(in crate::Mips) extern "system" fn layout_plain_size(layout: *const PlainLayout) -> u32 {
    // SAFETY: as above.
    unsafe { (*layout).slice.wrapping_mul((*layout).depth) }
}

pub unsafe fn plain_layout(block: usize) -> usize {
    let t = at();
    let c = &t.m.calls;
    // SAFETY: by the caller; app functions of these arguments.
    let layout = unsafe {
        let format = get::<u8>(block + 7);
        let level = get::<u32>(block + 16);
        let slice_index = get::<u32>(block + 20);
        let shift = if block_format(format) { 2 } else { 0 };
        let bits = t.call1(t.m.calls.bits_per_element, u64::from(format)) as u32;
        let (format, level64) = (u64::from(format), u64::from(level));

        let row =
            (t.call3(c.row_pitch, u64::from(get::<u16>(block)), format, level64) as u32) << shift;
        let slice = t.call2(c.slice_pitch, block as u64, level64) as u32;
        let rows = (t.call3(
            c.level_extent,
            u64::from(get::<u16>(block + 2)),
            format,
            level64,
        ) as u32)
            >> shift;
        let depth = t.call3(
            c.level_depth,
            u64::from(get::<u16>(block + 4)),
            u64::from(get::<u8>(block + 6)),
            level64,
        ) as u32;
        PlainLayout {
            vtable: &LAYOUT_VTABLE,
            computer: 0,
            tiled_row: row,
            level,
            subresource: level
                .wrapping_add(slice_index.wrapping_mul(u32::from(get::<u8>(block + 0xA)))),
            slice_index: 0,
            row,
            slice,
            rows,
            depth,
            bytes_per_element: bits >> 3,
            pad: 0,
            size: u64::from(slice) * u64::from(depth),
            slice_size: u64::from(slice),
            element: if shift != 0 {
                (2 * bits) & 0x1FFF_FFFE
            } else {
                bits >> 3
            },
        }
    };
    Box::leak(Box::new(layout)) as *mut PlainLayout as usize
}

pub(in crate::Mips) static VIEW_IMAGES: Mutex<Vec<Box<[u8]>>> = Mutex::new(Vec::new());

pub(in crate::Mips) fn fill(index: usize) {
    use SeriesEmuCore::Title::Mips::{ViewLayout, ViewTexture};
    let t = at();
    let f = &t.m.fills[index];
    let view = t.g(f.view);
    let function = 0x1_4000_0000 + f.function.rva as u64;
    // SAFETY: app view, globals, getters and texture.
    unsafe {
        if get::<u64>(view + 8) != 0 {
            return;
        }
        let (texture, swizzle_of) = match f.texture {
            ViewTexture::Global(at) => {
                let texture = get::<usize>(t.g(at));
                if texture == 0 {
                    return;
                }
                (texture, texture)
            }
            ViewTexture::Getter { call, thrice: true } => {
                if t.call0(call) == 0 {
                    return;
                }
                let texture = t.call0(call) as usize;
                let other = t.call0(call) as usize;
                if texture == 0 {
                    return;
                }
                (texture, other)
            }
            ViewTexture::Getter {
                call,
                thrice: false,
            } => {
                let texture = t.call0(call) as usize;
                if texture == 0 {
                    return;
                }
                (texture, texture)
            }
        };

        let swizzled = usize::from(get::<u8>(swizzle_of + 0x40) == 9);
        let (width, height) = (get::<u16>(texture + 0x38), get::<u16>(texture + 0x3A));
        let (entry, high) = match f.layout {
            ViewLayout::Fixed(entry) => (entry, height),
            ViewLayout::ByHeight {
                height: h,
                at,
                otherwise,
            } => {
                if height == h {
                    (at, h)
                } else {
                    (otherwise, height)
                }
            }
        };
        let title_layout =
            get::<usize>(t.g(t.m.globals.view_layouts) + 8 * (entry + 10 * swizzled));
        let size = u64::from(high) << 32 | u64::from(width);
        let (layout, texels) = match loaded_handle(texture) {
            Some(handle) => loaded_view(texture, handle, title_layout, function),
            None => (
                title_layout,
                t.call2(
                    t.m.calls.cpu_address_of,
                    get(texture + 0x18),
                    get(texture + 0x20),
                ),
            ),
        };
        put::<usize>(view + 24, layout);
        put::<u64>(view + 16, size);
        put::<u64>(view + 8, texels);
    }
}

pub(in crate::Mips) unsafe fn loaded_view(
    texture: usize,
    handle: u64,
    title_layout: usize,
    function: u64,
) -> (usize, u64) {
    // SAFETY: by the caller.
    unsafe {
        let level = if title_layout != 0 {
            get::<u32>(title_layout + 20)
        } else {
            warn(Warn::ViewLayout, || {
                format!(
                    "the view filled at {function:#x} has no layout of the title's: level 0 is read"
                )
            });
            0
        };

        let mut block = Block::<32>::new();
        block.0[..14].copy_from_slice(&get::<[u8; 14]>(texture + 0x38));
        block.0[14] = (get::<u16>(texture + 0x10) & 3) as u8;
        block.u32(16, level);
        block.u32(24, u32::from(get::<u16>(texture + 0xE)));
        let layout = plain_layout(block.at());
        let l = &*(layout as *const PlainLayout);
        let (title_row, title_rows) = if title_layout != 0 {
            (get::<u32>(title_layout + 32), get::<u32>(title_layout + 40))
        } else {
            (l.row, l.rows)
        };
        if (title_row, title_rows) != (l.row, l.rows) {
            let (row, rows) = (l.row, l.rows);
            warn(Warn::ViewLayout, || {
                format!(
                    "the view filled at {function:#x}: app layout is for rows of {title_row} bytes, {title_rows} \
                     rows; its texture's level {level} has {row}, {rows}"
                )
            });
        }
        let Some(image) = layer::level_image(handle, level) else {
            unreached(
                function,
                "a CPU sampler view's texture has no plain image (runtime premise line says why)",
            );
        };
        let mut plain = vec![0u8; l.size as usize].into_boxed_slice();
        lay_out(
            &image,
            l.measures(),
            plain.as_mut_ptr(),
            plain.len(),
            "a CPU sampler view",
        );
        let texels = plain.as_ptr() as u64;
        VIEW_IMAGES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(plain);
        (layout, texels)
    }
}

pub(in crate::Mips) static RAMP_IMAGES: LazyLock<std::sync::RwLock<HashMap<u64, Box<[u8]>>>> =
    LazyLock::new(Default::default);

pub(in crate::Mips) const RAMP_FORMAT: u64 = 0x1C;

pub(in crate::Mips) extern "system" fn ramp_address(memory: u64, resource: u64) -> u64 {
    let t = at();
    let handle = if resource != 0 {
        // SAFETY: app resource object; its address method (vt+0x58).
        unsafe {
            let address: extern "system" fn(u64) -> u64 =
                std::mem::transmute(get::<usize>(get::<usize>(resource as usize) + 0x58));
            address(resource)
        }
    } else {
        memory
    };
    if !layer::is_loaded(handle) {
        warn(Warn::RampTexture, || {
            format!(
                "the colour ramp's texture (memory {memory:#x}, resource {resource:#x}) has no loaded handle: read at its memory through a plain layout"
            )
        });
        // SAFETY: `tex_cpu_address_of_q(memory, resource)`.
        return unsafe { t.call2(t.m.calls.cpu_address_of, memory, resource) };
    }
    if let Some(image) = RAMP_IMAGES
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(&handle)
    {
        return image.as_ptr() as u64;
    }
    let Some(image) = layer::level_image(handle, 0) else {
        warn(Warn::RampTexture, || {
            format!(
                "the colour ramp's texture at handle {handle:#x} has no plain image: not sampled"
            )
        });
        return 0;
    };
    // SAFETY: `tex_level_row_pitch_q(width, format, level)`.
    let row =
        unsafe { t.call3(t.m.calls.row_pitch, u64::from(image.width), RAMP_FORMAT, 0) as u32 };
    let m = Measures {
        row,
        slice: row.wrapping_mul(image.rows),
        rows: image.rows,
        depth: 1,
    };
    let mut plain = vec![0u8; m.slice as usize].into_boxed_slice();
    // SAFETY: `plain`'s bytes.
    unsafe {
        lay_out(
            &image,
            m,
            plain.as_mut_ptr(),
            plain.len(),
            "the colour ramp",
        )
    };
    let mut images = RAMP_IMAGES.write().unwrap_or_else(|e| e.into_inner());
    images.entry(handle).or_insert(plain).as_ptr() as u64
}

pub(in crate::Mips) extern "system" fn ramp_layout(block: u64) -> u64 {
    // SAFETY: the ramp's description block (0x14077A7FE to 0x14077A873).
    unsafe { plain_layout(block as usize) as u64 }
}

pub(in crate::Mips) static ROWS_MEMORY: LazyLock<std::sync::RwLock<HashMap<u64, std::sync::Arc<[u8]>>>> =
    LazyLock::new(Default::default);

pub(in crate::Mips) const ROW_END: u32 = 0xFFFF_BBFF;

pub(in crate::Mips) extern "system" fn rows_from_memory(object: u64) {
    let t = at();
    let c = &t.m.calls;
    let o = object as usize;
    // SAFETY: app object, drawable, texture list and textures, as

    unsafe {
        let archetype = get::<u64>(o + 8);
        if archetype == 0 {
            return;
        }
        let drawable = t.call1(c.archetype_drawable, archetype) as usize;
        if drawable == 0 {
            return;
        }

        let mut list = (get::<u64>(get::<usize>(drawable + 0x10) + 0x30) & !7) as usize;

        let had = get::<u32>(o + 0x24) as usize;
        let rows_at = get::<usize>(o + 0x28);
        for e in (0..had).map(|i| rows_at + 16 * i) {
            put::<u32>(e + 4, 0);
            let values = get::<u64>(e + 8);
            if values != 0 {
                t.call1(c.free, values);
            }
            put::<u32>(e, 0);
            put::<u64>(e + 8, 0);
        }
        put::<u32>(o + 0x24, 0);
        if list == 0 {
            return;
        }

        let default = get::<u64>(t.g(t.m.globals.default_view));
        let (tex, width) = loop {
            let tex = get::<usize>(list);
            if tex == 0 {
                return;
            }
            list += 8;
            if get::<u64>(tex + 0x28) != default && get::<u64>(tex + 0x18) != 0 {
                let width = u32::from(get::<u16>(tex + 0x38));
                if width >> (8 - (width & 7)) != 0 {
                    break (tex, width);
                }
            }
        };

        let rows = width >> (8 - (width & 7));
        let row_len = 0x100u32 >> (width & 7);
        if get::<u32>(o + 0x20) < rows {
            let room = t.call2(c.alloc_aligned, 8, u64::from(rows << 4));
            if get::<u32>(o + 0x24) != 0 {
                unreached(0x1_4404_DA28, "the object has rows after they were cleared");
            }
            let old = get::<u64>(o + 0x28);
            if old != 0 {
                t.call1(c.free, old);
            }
            put::<u64>(o + 0x28, room);
            put::<u32>(o + 0x20, rows);
        }

        let rows_at = get::<usize>(o + 0x28);
        if rows_at == 0 {
            unreached(0x1_4404_D8FF, "no memory for the object's rows");
        }
        std::ptr::write_bytes(rows_at as *mut u8, 0, 16 * rows as usize);
        put::<u32>(o + 0x24, rows);

        let memory = get::<u64>(tex + 0x18);
        let placed = if layer::is_loaded(memory) {
            Some(rows_memory(memory, 4 * rows as usize * row_len as usize))
        } else if layer::is_handle(memory) {
            unreached(
                0x1_4404_D956,
                "the rows' texture is a mip texture, whose memory is a handle",
            )
        } else {
            None
        };
        let mut values = Vec::with_capacity(row_len as usize);
        for row in 0..rows {
            let at = (u64::from((0x100u32 >> (get::<u8>(tex + 0x38) & 7)).wrapping_mul(row)) << 2)
                as usize;
            values.clear();
            for i in 0..row_len as usize {
                let value = match &placed {
                    Some(bytes) => match bytes.get(at + 4 * i..at + 4 * i + 4) {
                        Some(b) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                        None => unreached(
                            0x1_4404_D956,
                            "a row read past the end of its loaded texture's memory",
                        ),
                    },
                    None => get::<u32>(get::<usize>(tex + 0x18) + at + 4 * i),
                };
                if value == ROW_END {
                    break;
                }
                values.push(value);
            }

            let count = values.len() as u32;
            let kept = if count == 0 {
                0
            } else {
                let kept = t.call2(c.alloc_aligned, 4, u64::from(count) << 2);
                if kept == 0 {
                    unreached(0x1_4404_DA0A, "no memory for a row's values");
                }
                std::ptr::copy_nonoverlapping(values.as_ptr(), kept as *mut u32, count as usize);
                kept
            };

            let e = get::<usize>(o + 0x28) + 16 * row as usize;
            put::<u32>(e + 4, 0);
            let old = get::<u64>(e + 8);
            if old != 0 {
                t.call1(c.free, old);
            }
            put::<u32>(e, count);
            put::<u32>(e + 4, count);
            put::<u64>(e + 8, kept);
        }
    }
}

pub(in crate::Mips) fn rows_memory(handle: u64, len: usize) -> std::sync::Arc<[u8]> {
    if let Some(bytes) = ROWS_MEMORY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(&handle)
        && bytes.len() >= len
    {
        return bytes.clone();
    }
    let Some(bytes) = layer::memory_start(handle, len) else {
        unreached(
            0x1_4404_D956,
            "the rows' loaded texture has no memory the layer can rebuild",
        )
    };
    let bytes: std::sync::Arc<[u8]> = bytes.into();
    ROWS_MEMORY
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(handle, bytes.clone());
    bytes
}

pub(in crate::Mips) extern "system" fn fill0() -> u64 {
    fill(0);
    0
}

pub(in crate::Mips) extern "system" fn fill1() -> u64 {
    fill(1);
    0
}

pub(in crate::Mips) extern "system" fn fill2() -> u64 {
    fill(2);
    0
}

pub(in crate::Mips) extern "system" fn fill3() -> u64 {
    fill(3);
    0
}

pub(in crate::Mips) extern "system" fn fill4() -> u64 {
    fill(4);
    0
}

pub(in crate::Mips) extern "system" fn fill5() -> u64 {
    fill(5);
    0
}

pub(in crate::Mips) extern "system" fn fill6() -> u64 {
    fill(6);
    0
}

pub(in crate::Mips) extern "system" fn fill7() -> u64 {
    fill(7);
    0
}

pub(in crate::Mips) const FILLS: [(&str, extern "system" fn() -> u64); 8] = [
    ("tex_cpu_view_fill_rgba8_256x128_q", fill0),
    ("tex_cpu_view_fill_heightmap_bc7_q", fill1),
    ("tex_cpu_view_fill_watersystemheightmap_q", fill2),
    ("tex_cpu_view_fill_efc05bbf_q", fill3),
    ("tex_cpu_view_fill_9eaefcc6_q", fill4),
    ("tex_cpu_view_fill_98d5b7cd_q", fill5),
    ("tex_cpu_view_fill_f8abfe2d_q", fill6),
    ("tex_cpu_view_fill_230beef4_q", fill7),
];

pub(in crate::Mips) fn readback_item(t: &At, texture: u64, level: u32, copy_out: bool) -> usize {
    // SAFETY: app function of these arguments.
    unsafe {
        t.call3(
            t.m.calls.readback_sync_level,
            texture,
            u64::from(level),
            u64::from(copy_out),
        ) as usize
    }
}

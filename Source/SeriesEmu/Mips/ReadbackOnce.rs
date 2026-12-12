use super::*;

pub(in crate::Mips) extern "system" fn readback_once() -> u64 {
    let t = at();
    let g = &t.m.globals;
    // SAFETY: app globals, dictionary, texture and readback item;

    unsafe {
        if get::<u8>(t.g(g.readback_done)) != 0 {
            return 0;
        }
        let dictionary = u64::from(get::<u32>(t.g(g.readback_dict)));

        if t.call1(t.m.calls.dict_ready, dictionary) as u8 == 0 {
            return 0;
        }
        let texture = t.call2(t.m.calls.texture_by_hash, dictionary, g.readback_hash);
        put::<u64>(t.g(g.readback_texture), texture);
        if texture == 0 {
            return 0;
        }
        let handle = memory(texture);
        if !layer::is_handle(handle) {
            warn(Warn::Reader, || {
                format!("the CPU reader's texture's memory is no handle ({handle:#x})")
            });
            return 0;
        }
        if !CPU_READ
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&handle)
        {
            warn(Warn::Reader, || {
                format!("the CPU reader's texture's handle {handle:#x} was not handed out for it")
            });
        }
        let Some(image) = layer::cpu_image(handle) else {
            if NO_IMAGE.fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::debug!(
                    "mips: the CPU reader's texture has no plain image yet; it is asked again at the next call"
                );
            }
            return 0;
        };

        let item = t.call1(t.m.calls.readback_item, texture) as usize;
        put::<u64>(t.g(g.readback_item), item as u64);
        if item == 0 {
            return 0;
        }
        tls_ready(t);
        let (width, height) = (
            u32::from(get::<u16>(item + 8)),
            u32::from(get::<u16>(item + 0xA)),
        );
        let depth = if get::<u8>(item + 0xE) == 3 {
            u32::from(get::<u16>(item + 0xC)).max(1)
        } else {
            1
        };
        let format = get::<u8>(item + 0xF);
        let blocks = format.wrapping_sub(70) < 15
            || format.wrapping_sub(94) < 6
            || format.wrapping_sub(121) < 4;

        let layout: Option<(u32, u32, u64, u64)> = if blocks {
            let block =
                (2 * t.call1(t.m.calls.bits_per_element, u64::from(format)) as u32) & 0x1FFF_FFFE;
            let (wide, high) = (((width + 3) & !3) >> 2, ((height + 3) & !3) >> 2);
            let row = block.wrapping_mul(wide);
            Some((row, high, u64::from(row), u64::from(row) * u64::from(high)))
        } else {
            let object = get::<usize>(item + 0x38);
            if object != 0
                && get::<usize>(get::<usize>(object) + 24) == t.f(t.m.calls.linear_offset)
            {
                let row = get::<u32>(object + 48).wrapping_mul(width);
                Some((
                    row,
                    height,
                    u64::from(get::<u32>(object + 32)),
                    u64::from(get::<u32>(object + 36)),
                ))
            } else {
                None
            }
        };
        let fits = image.width == width && image.height == height && image.depth == depth;
        let Some((row, rows, pitch, slice)) = layout.filter(|_| fits) else {
            warn(Warn::ReaderImage, || {
                format!(
                    "the CPU reader's image ({}x{}x{}) does not fit its item ({width}x{height}x{depth}, format {format}), \
                     or the item's layout is not app plain one: its table is left empty",
                    image.width, image.height, image.depth
                )
            });
            finish_readback(t, item);
            return 0;
        };
        if image.row_bytes != row || image.rows != rows || pitch < u64::from(row) {
            warn(Warn::ReaderImage, || {
                format!(
                    "the CPU reader's image has rows of {} bytes, {} a slice; its item reads {row}, {rows} at a pitch of {pitch}",
                    image.row_bytes, image.rows
                )
            });
        }
        let copy = u64::from(image.row_bytes.min(row));
        let length =
            slice * u64::from(depth - 1) + pitch * u64::from(rows.max(1) - 1) + u64::from(row);
        let mut plain = vec![0u8; length as usize];
        for z in 0..u64::from(depth) {
            for y in 0..u64::from(rows.min(image.rows)) {
                let from = ((z * u64::from(image.rows) + y) * u64::from(image.row_bytes)) as usize;
                let to = (slice * z + pitch * y) as usize;
                if let Some(bytes) = image.bytes.get(from..from + copy as usize) {
                    plain[to..to + copy as usize].copy_from_slice(bytes);
                }
            }
        }
        put::<u64>(item + 0x18, plain.as_ptr() as u64);
        put::<u8>(item + 0x4A, 1);

        put::<u8>(
            get::<usize>(crate::Patches::title_tls_block() + 0x12A8) + 0x121A4,
            1,
        );

        let texel: extern "system" fn(usize, usize, u64, u64, u64, u64, u64, u64, u64) -> u64 =
            std::mem::transmute(get::<usize>(get::<usize>(item)));
        let table = t.g(g.readback_table);
        let mut out = Block::<16>::new();
        let mut row_start = 0i32;
        for x in 0..width {
            for y in 0..height {
                texel(
                    item,
                    out.at_mut(),
                    u64::from(x),
                    u64::from(y),
                    0,
                    0,
                    0,
                    2,
                    0,
                );
                let index = row_start.wrapping_add(y as i32) as i64;
                put::<[u8; 16]>((table as i64 + 16 * index) as usize, out.0);
            }
            row_start = row_start.wrapping_add(height as i32);
        }
        drop(plain);
        finish_readback(t, item);
        tracing::debug!(
            "mips: the CPU reader's texture read ({width}x{height}) after {} calls with no image",
            NO_IMAGE.load(Ordering::Relaxed)
        );
    }
    0
}

pub(in crate::Mips) fn finish_readback(t: &At, item: usize) {
    let g = &t.m.globals;
    tls_ready(t);
    // SAFETY: app item and globals.
    unsafe {
        t.call1(t.m.calls.item_free_dest, item as u64);
        t.call1(t.m.calls.item_free, item as u64);
        put::<u64>(t.g(g.readback_item), 0);
        put::<u8>(t.g(g.readback_done), 1);
    }
}

pub(in crate::Mips) extern "system" fn init_loaded(texture: u64, map: u64) -> u64 {
    let t = at();
    let c = &t.m.calls;
    let tex = texture as usize;
    // SAFETY: app texture, being placed, and its map; the title's

    unsafe {
        t.call2(c.place_base, texture, map);

        put::<usize>(tex, t.g(t.m.globals.loaded_vtable));
        let bind = get::<u16>(tex + 0xE);

        if t.call1(c.needs_state_track, u64::from(bind)) as u8 != 0 {
            let slices = if get::<u8>(tex + 0x3E) != 3 {
                u32::from(get::<u16>(tex + 0x3C))
            } else {
                1
            };

            t.call4(
                c.alloc_state_track,
                texture,
                u64::from(get::<u8>(tex + 0x42)),
                u64::from(slices),
                u64::from(bind),
            );
        }

        let size = (u32::from(get::<u16>(tex + 0xC)) & 0xFFF).wrapping_mul(get::<u32>(tex + 8));
        let plain = || t.call1(c.plain_size, (tex + 0x38) as u64) as u32;

        if size < plain() {
            let mut levels = get::<u8>(tex + 0x42).wrapping_sub(1);
            loop {
                put::<u8>(tex + 0x42, levels);
                if levels < 2 {
                    break;
                }
                let bytes = plain();
                levels = levels.wrapping_sub(1);
                if size >= bytes {
                    break;
                }
            }
        }

        let memory = get::<u64>(tex + 0x18);
        let handle = if memory == 0 || layer::is_handle(memory) {
            warn(Warn::LoadedMemory, || {
                format!(
                    "loaded texture {tex:#x} placed with memory {memory:#x}: no handle is handed out for it"
                )
            });
            None
        } else {
            let mut desc = Block::<56>::new();
            t.d3d_desc(&mut desc, tex + 0x38, bind);
            Some(layer::hand_out_loaded(&layer::Loaded {
                texture: tex,
                desc: std::array::from_fn(|i| desc.get32(4 * i)),
                memory: memory as usize,
                size: u64::from(size),
            }))
        };

        let mut placement = Block::<48>::new();
        placement.u64(0x10, handle.unwrap_or(memory));
        placement.u64(0x18, u64::from(size));

        let created = t.call4(c.create_resource, texture, placement.at() as u64, 0, 0) as u8 != 0;
        if let Some(handle) = handle {
            layer::field_names(handle, get::<u64>(tex + 0x18) == handle);
        }
        if !created {
            unreached(
                0x1_4032_522D,
                "tex_create_d3d_resource failed for a loaded texture",
            );
        }

        t.call1(c.view_init, get::<u64>(tex + 0x28));
        let srv = get::<usize>(tex + 0x28);

        let (array, flags13) = (get::<u16>(tex + 0x3C), get::<i8>(tex + 0x45));
        let (dimension, kind) = match get::<u8>(tex + 0x3E) {
            0 => (
                0u8,
                if array <= 1 && flags13 >= 0 {
                    0x20u8
                } else {
                    0x30
                },
            ),

            1 if get::<u8>(tex + 0x41) != 0 => (
                1,
                if array <= 1 && flags13 >= 0 {
                    0x50
                } else {
                    0x70
                },
            ),

            1 => (
                1,
                if array <= 1 && flags13 >= 0 {
                    0x40
                } else {
                    0x60
                },
            ),

            2 => (
                2,
                if array <= 6 && flags13 >= 0 {
                    0x80
                } else {
                    0x90
                },
            ),

            3 => (3, 0xA0),

            _ => (4, 0x10),
        };

        put::<usize>(srv + 8, tex);
        put::<u8>(srv + 0x10, kind | dimension);
        put::<u32>(srv + 0x12, u32::MAX);
        put::<u16>(srv + 0x16, u16::MAX);

        let mut params = Block::<32>::new();
        params.copy16(4, t.g(t.m.globals.view_params_all));
        params.u64(0x14, 0);
        params.u32(0, u32::from(get::<u16>(tex + 0x4C)));
        let mut packed = Block::<16>::new();

        t.call3(
            c.view_params_clamp,
            texture,
            packed.at_mut() as u64,
            params.at_mut() as u64,
        );

        if write_view(srv as u64, texture, params.at() as u64) as u8 == 0 {
            unreached(
                0x1_4032_5233,
                "desc_write_texture_srv failed for a loaded texture",
            );
        }
    }
    texture
}

pub(in crate::Mips) extern "system" fn release(texture: u64) -> u64 {
    let t = at();
    let c = &t.m.calls;
    let tex = texture as usize;
    // SAFETY: app texture, its attribute list and functions; the

    unsafe {
        let memory = get::<u64>(tex + 0x18);

        if get::<u8>(tex + 0x44) & 0x40 != 0 && memory != 0 {
            unreached(
                0x1_44FB_0508,
                "tex_release of a texture with description flag 0x40 and memory",
            );
        }

        let mut parts = Block::<32>::new();
        parts.u64(0, get::<u64>(tex + 0x20));
        let mut flags = get::<u16>(tex + 0x10);
        let address = if flags & 4 != 0 {
            let address = gpu_address(texture);
            flags = get::<u16>(tex + 0x10);
            address
        } else {
            0
        };
        parts.u64(8, address);
        parts.u32(0x10, get::<u32>(tex + 0x14));
        parts.0[0x14] = (flags & 3) as u8;
        parts.0[0x15] = ((flags >> 6) & 1) as u8;
        if get::<u8>(tex + 0xE) & 0x40 != 0 {
            let private = flags & 4 != 0 || {
                let mut node = get::<u64>(tex + 0x30);
                let mut private = true;
                while node != 0 {
                    let word = get::<u64>(node as usize);
                    if word & 7 == 2 {
                        private = get::<u8>(node as usize + 0x11) == 0xFF;
                        break;
                    }
                    node = word & !7;
                }
                private
            };

            if private && get::<u8>(tex + 0x45) & 4 != 0 {
                let at = t.call2(c.cpu_address_of, memory, get::<u64>(tex + 0x20));
                let free: extern "system" fn(u64, u64, u32) -> i32 =
                    std::mem::transmute(get::<usize>(t.g(t.m.globals.virtual_free)));
                free(at, 0, 0x8000);
            }
        }

        t.call1(c.release_parts, parts.at() as u64);
        put::<u64>(tex + 0x20, 0);
        if layer::is_loaded(memory) {
            layer::field_names(memory, false);
            RAMP_IMAGES
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&memory);
            ROWS_MEMORY
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&memory);
        }
    }
    0
}

pub(in crate::Mips) fn loaded_handle(texture: usize) -> Option<u64> {
    if texture == 0 {
        return None;
    }
    let address = texture_address(texture);
    layer::is_loaded(address).then_some(address)
}

pub(in crate::Mips) fn block_format(format: u8) -> bool {
    format.wrapping_sub(70) < 15 || format.wrapping_sub(94) < 6 || format.wrapping_sub(121) < 4
}

#[derive(Clone, Copy)]
pub(in crate::Mips) struct Measures {
    pub(in crate::Mips) row: u32,
    pub(in crate::Mips) slice: u32,
    pub(in crate::Mips) rows: u32,
    pub(in crate::Mips) depth: u32,
}

pub(in crate::Mips) unsafe fn lay_out(image: &layer::CpuImage, m: Measures, to: *mut u8, len: usize, what: &str) {
    let slice = image.row_bytes as usize * image.rows as usize;
    let slices = if slice != 0 {
        image.bytes.len() / slice
    } else {
        0
    };
    if image.row_bytes != m.row || image.rows != m.rows || slices < m.depth as usize {
        warn(Warn::LoadedImage, || {
            format!(
                "{what}: the level's image has rows of {} bytes, {} a slice, {slices} slices; its layout {} bytes, {} \
                 rows, {} slices",
                image.row_bytes, image.rows, m.row, m.rows, m.depth
            )
        });
    }
    let copy = image.row_bytes.min(m.row) as usize;
    for z in 0..(m.depth as usize).min(slices) {
        for y in 0..m.rows.min(image.rows) as usize {
            let from = z * slice + y * image.row_bytes as usize;
            let at = z * m.slice as usize + y * m.row as usize;
            if at + copy <= len
                && let Some(bytes) = image.bytes.get(from..from + copy)
            {
                // SAFETY: inside the caller's `len` bytes.
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.add(at), copy) };
            }
        }
    }
}

#[allow(dead_code)]
#[repr(C)]
pub struct PlainLayout {
    pub(in crate::Mips) vtable: &'static LayoutVtable,

    pub(in crate::Mips) computer: u64,

    pub(in crate::Mips) tiled_row: u32,

    pub(in crate::Mips) level: u32,
    pub(in crate::Mips) subresource: u32,
    pub(in crate::Mips) slice_index: u32,

    pub(in crate::Mips) row: u32,
    pub(in crate::Mips) slice: u32,
    pub(in crate::Mips) rows: u32,
    pub(in crate::Mips) depth: u32,

    pub(in crate::Mips) bytes_per_element: u32,
    pub(in crate::Mips) pad: u32,

    pub(in crate::Mips) size: u64,
    pub(in crate::Mips) slice_size: u64,

    pub(in crate::Mips) element: u32,
}

const _: () = assert!(std::mem::offset_of!(PlainLayout, row) == 32);

const _: () = assert!(std::mem::offset_of!(PlainLayout, bytes_per_element) == 48);

const _: () = assert!(std::mem::offset_of!(PlainLayout, slice_size) == 64);

const _: () = assert!(std::mem::offset_of!(PlainLayout, element) == 72);

impl PlainLayout {
    pub(in crate::Mips) fn measures(&self) -> Measures {
        Measures {
            row: self.row,
            slice: self.slice,
            rows: self.rows,
            depth: self.depth,
        }
    }
}

#[allow(dead_code)]
#[repr(C)]
pub(in crate::Mips) struct LayoutVtable {
    pub(in crate::Mips) destroy: extern "system" fn(*mut PlainLayout, u32) -> *mut PlainLayout,

    pub(in crate::Mips) bytes_per_element: extern "system" fn(*const PlainLayout) -> u32,

    pub(in crate::Mips) texel_offset: extern "system" fn(*const PlainLayout, u32, u32, u32, u32) -> u64,

    pub(in crate::Mips) linear_offset: extern "system" fn(*const PlainLayout, u32, u32, u32) -> u32,

    pub(in crate::Mips) tile_copy: extern "system" fn(*const PlainLayout, *mut u8, *const u8) -> u8,

    pub(in crate::Mips) detile_copy: extern "system" fn(*const PlainLayout, *mut u8, *const u8) -> u8,

    pub(in crate::Mips) slice_size: extern "system" fn(*const PlainLayout) -> u64,

    pub(in crate::Mips) plain_size: extern "system" fn(*const PlainLayout) -> u32,
}

pub(in crate::Mips) static LAYOUT_VTABLE: LayoutVtable = LayoutVtable {
    destroy: layout_destroy,
    bytes_per_element: layout_bytes_per_element,
    texel_offset: layout_texel_offset,
    linear_offset: layout_linear_offset,
    tile_copy: layout_copy,
    detile_copy: layout_copy,
    slice_size: layout_slice_size,
    plain_size: layout_plain_size,
};

pub(in crate::Mips) extern "system" fn layout_destroy(layout: *mut PlainLayout, _delete: u32) -> *mut PlainLayout {
    layout
}

pub(in crate::Mips) extern "system" fn layout_bytes_per_element(layout: *const PlainLayout) -> u32 {
    // SAFETY: an object of this module's.
    unsafe { (*layout).bytes_per_element }
}

pub(in crate::Mips) extern "system" fn layout_texel_offset(
    layout: *const PlainLayout,
    x: u32,
    y: u32,
    z: u32,
    _sample: u32,
) -> u64 {
    // SAFETY: as above.
    let l = unsafe { &*layout };
    let z = if l.slice_index != 0 { l.slice_index } else { z };
    u64::from(x) * u64::from(l.element)
        + u64::from(y) * u64::from(l.row)
        + u64::from(z) * u64::from(l.slice)
}

use super::*;

pub(in crate::Mips) extern "system" fn slot_free_memory(texinfo: u64, at_texture: u64) -> u64 {
    let t = at();
    let texinfo = texinfo as usize;
    // SAFETY: app slot field.
    let texture = unsafe { get::<u64>(at_texture as usize) };
    if memory(texture) != 0 {
        let class = t.class(texinfo);
        // SAFETY: app texinfo.
        let index = unsafe { get::<u16>(texinfo + 6) };
        let slot = t.slot(texinfo);
        let requested = u32::from(slot.requested());
        let in_place = if requested != 0 {
            class.n() < requested
        } else {
            class.n() == 0
        };
        if in_place {
            free_texture_va(texture);
        } else {
            // SAFETY: app texinfo; `tex_mip_slot_requested_bytes_q(its

            let bytes = unsafe {
                t.call2(
                    t.m.calls.requested_bytes,
                    u64::from(get::<u32>(texinfo)),
                    u64::from(index),
                )
            } as u32;
            let size = t.round_size(bytes);

            let owner = slot.texture();
            let given = release_whole(memory(owner), size).or((!small(size)).then_some(size));
            set_memory(owner, 0);
            if let Some(bytes) = given {
                if bytes != 0 {
                    t.pool_release(u64::from(bytes));
                }
            }
        }
    }
    // SAFETY: as above; `tex_mip_slot_push_free_q(texinfo)`.
    unsafe {
        put::<u64>(at_texture as usize, 0);
        t.call1(t.m.calls.push_free, texinfo as u64);
    }
    texture
}

pub(in crate::Mips) fn texture_address(texture: usize) -> u64 {
    // SAFETY: app texture and, if it has one, its resource object.
    unsafe {
        let resource = get::<usize>(texture + 0x20);
        if resource != 0 {
            let address: extern "system" fn(usize) -> u64 =
                std::mem::transmute(get::<usize>(get::<usize>(resource) + 0x58));
            address(resource)
        } else {
            get(texture + 0x18)
        }
    }
}

pub(in crate::Mips) extern "system" fn gpu_address(texture: u64) -> u64 {
    let address = texture_address(texture as usize);
    if layer::is_handle(address) && !layer::is_loaded(address) {
        warn(Warn::AddressOfHandle, || {
            format!(
                "tex_get_gpu_address asked of texture {texture:#x}, whose memory is a handle ({address:#x})"
            )
        });
    }
    address
}

pub(in crate::Mips) fn placed_view(t: &At, texture: usize, resource: &Block<56>, view: &Block<64>, slot: u64) -> u64 {
    if layer::is_handle(texture_address(texture)) {
        // SAFETY: the two blocks live through the call; the slot is the

        unsafe {
            layer::view(
                resource.at() as *const [u32; 14],
                view.at() as *const [u32; 16],
                slot,
            );
            t.call2(t.m.calls.publish_record, slot, 0)
        }
    } else {
        // SAFETY: `desc_create_placed_srv(resource desc, view desc, slot)`.
        unsafe {
            t.call3(
                t.m.calls.create_placed_srv,
                resource.at() as u64,
                view.at() as u64,
                slot,
            )
        }
    }
}

pub(in crate::Mips) fn view_words(t: &At, texture: usize, srv: &Block<40>) -> Block<64> {
    let mut view = Block::<64>::new();
    // SAFETY: `sub_144ECC890(out, srv)`; the blocks live through the call.
    unsafe { t.call2(t.m.calls.view_desc, view.at_mut() as u64, srv.at() as u64) };
    view.u64(0x28, texture_address(texture));
    // SAFETY: app texture.
    let flags = unsafe { get::<u8>(texture + 0x45) };
    view.u32(0x3C, if flags & 0x40 != 0 { 0xFFFF_FFFC } else { 3 });
    view
}

pub(in crate::Mips) extern "system" fn write_view(view: u64, texture: u64, params: u64) -> u64 {
    let t = at();
    let (view, tex, p) = (view as usize, texture as usize, params as usize);
    let mut slot = 0u64;
    // SAFETY: `desc_view_pool_alloc_thunk(&slot)`; app view.
    unsafe {
        t.call1(t.m.calls.view_alloc, &mut slot as *mut u64 as u64);
        put::<u64>(view + 0x18, slot);
    }

    let pb = |o: usize| unsafe { get::<u8>(p + o) };
    let tb = |o: usize| unsafe { get::<u8>(tex + o) };
    let p32 = |o: usize| unsafe { get::<u32>(p + o) };
    let p64 = |o: usize| unsafe { get::<u64>(p + o) };
    let mut srv = Block::<40>::new();
    let texture_format = u32::from(tb(0x3F));
    let mut format = if pb(0x1A) != 0 {
        u32::from(pb(0x1A))
    } else {
        texture_format
    };
    let mapping = p32(0);
    srv.u32(
        8,
        if mapping == 2 {
            0x1688
        } else {
            (mapping & 0xFFFF_EFFF) ^ 0x1924
        },
    );
    let c = u32::from(pb(0x18));

    match texture_format {
        0x37 => {
            if c != 1 {
                return 0;
            }
            format = 0x38;
        }
        0x76 => {
            if c.wrapping_sub(1) as u8 > 1 {
                return 0;
            }
            format = 0x77 + u32::from(c == 2);
        }
        0x14 => {
            if c.wrapping_sub(1) as u8 > 1 {
                return 0;
            }
            format = 0x15 + u32::from(c == 2);
        }
        0x28 => {
            if c != 1 {
                return 0;
            }
            format = 0x29;
        }
        _ => {
            if c != 0 && !(c == 1 && texture_format == 0x38) {
                return 0;
            }
        }
    }
    srv.u32(0, format);
    let f14 = p32(0x14) as f32;
    // SAFETY: as above.
    let (array, dim, msaa, flags13) = unsafe {
        (
            get::<u16>(tex + 0x3C),
            tb(0x3E),
            tb(0x41),
            get::<i8>(tex + 0x45),
        )
    };

    let kind = match pb(0x19) {
        0 => match dim {
            1 if msaa != 0 => {
                if array > 1 || flags13 < 0 {
                    7
                } else {
                    6
                }
            }
            1 => {
                if array > 1 || flags13 < 0 {
                    5
                } else {
                    4
                }
            }
            0 => {
                if array > 1 || flags13 < 0 {
                    3
                } else {
                    2
                }
            }
            2 => {
                if array > 6 || flags13 < 0 {
                    10
                } else {
                    9
                }
            }
            3 => 8,
            _ => return 0,
        },
        1 | 12 => return 0,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 6,
        6 => 5,
        7 => 7,
        8 => 9,
        9 => 10,
        10 | 11 => 8,
        _ => 0,
    };
    match kind {
        4 => {
            srv.u32(4, 4);
            srv.f32(0x1C, f14);
            srv.u64(0x10, p64(4));
            srv.u32(0x18, u32::from(format == 0x16 || format == 0x78));
        }
        2 | 9 | 8 => {
            srv.u32(4, kind);
            srv.u64(0x10, p64(4));
            srv.f32(0x18, f14);
        }
        5 => {
            srv.u32(4, 5);
            // SAFETY: the parameters' 16 bytes from +4.
            unsafe { srv.copy16(0x10, p + 4) };
            srv.f32(0x24, f14);
        }
        10 => {
            srv.u32(4, 10);
            srv.u64(0x10, p64(4));
            srv.u32(0x18, p32(0xC).wrapping_mul(6));
            srv.u32(0x1C, p32(0x10));
            srv.f32(0x20, f14);
        }
        3 => {
            srv.u32(4, 3);
            // SAFETY: the parameters' 16 bytes from +4.
            unsafe { srv.copy16(0x10, p + 4) };
            srv.f32(0x20, f14);
        }
        6 => {
            srv.u32(4, 6);
            srv.u32(0x10, 0);
        }
        7 => {
            srv.u32(4, 7);
            srv.u64(0x10, p64(0xC));
        }
        _ => {}
    }

    let alias = if pb(0x1B) == 1 {
        u32::from(tb(0x4B))
    } else {
        0
    };
    if alias != 0 {
        srv.u32(0, alias);
    } else if t.tracked(tex) {
        // SAFETY: the texture's resource object; the block lives through it.
        unsafe {
            t.call3(
                t.m.calls.create_srv,
                get::<u64>(tex + 0x20),
                srv.at() as u64,
                slot,
            )
        };
        return 1;
    }

    let words = view_words(t, tex, &srv);
    let mut resource = Block::<56>::new();
    if alias != 0 {
        // SAFETY: the texture's resource object, which app path

        unsafe {
            let object = get::<usize>(tex + 0x20);
            if layer::is_handle(get::<u64>(tex + 0x18)) {
                warn(Warn::ViewOfHandle, || {
                    format!("an alias-format view of texture {tex:#x}, whose memory is a handle")
                });
            }
            let describe: extern "system" fn(usize, usize) -> u64 =
                std::mem::transmute(get::<usize>(get::<usize>(object) + 0x50));
            describe(object, resource.at_mut());
        }
        resource.u32(0x20, alias);
        resource.0[0x30] &= 0xFA;
    } else {
        // SAFETY: app texture: its bind flags (+0xE).
        t.d3d_desc(&mut resource, tex + 0x38, unsafe { get::<u16>(tex + 0xE) });
    }

    placed_view(t, tex, &resource, &words, slot);
    1
}

pub(in crate::Mips) extern "system" fn rewrite_view(view: u64, first: u64, mode: u64) -> u64 {
    let t = at();
    let view = view as usize;
    // SAFETY: app view and its texture.
    let tex = unsafe { get::<usize>(view + 8) };
    let slot = unsafe { get::<u64>(view + 0x18) };
    let tb = |o: usize| unsafe { get::<u8>(tex + o) };
    let format = u32::from(tb(0x3F));
    let levels = u32::from(tb(0x42));
    let mut first = first as u32;
    if first == 15 {
        first = levels.wrapping_sub(1);
    }
    let mut srv = Block::<40>::new();
    srv.u32(0, format);
    let mode = mode as u32;
    srv.u32(
        8,
        if mode == 2 {
            0x1688
        } else {
            (mode & 0xFFFF_EFFF) ^ 0x1924
        },
    );
    // SAFETY: as above.
    let (array, dim, flags12, flags13) = unsafe {
        (
            get::<u16>(tex + 0x3C),
            tb(0x3E),
            tb(0x44),
            get::<i8>(tex + 0x45),
        )
    };
    let mut shifted = false;
    if (dim < 2 && array >= 2) || (dim == 2 && array >= 7) || flags13 < 0 {
        srv.u32(4, 5);
        srv.u32(0x10, first);
        srv.u32(0x14, levels.wrapping_sub(first));
        srv.u32(0x18, 0);
        srv.u32(0x1C, if dim == 3 { 1 } else { u32::from(array) });
        srv.u32(0x20, u32::from(format == 0x16));
        srv.u32(0x24, 0);
    } else if dim == 2 {
        srv.u32(4, 9);
        srv.u32(0x10, first);
        srv.u32(0x14, levels.wrapping_sub(first));
        srv.u32(0x18, 0);
        // SAFETY: as above.
        let handle =
            unsafe { get::<usize>(tex + 0x20) == 0 && layer::is_handle(get::<u64>(tex + 0x18)) };
        shifted =
            flags12 & 0x10 == 0 && !t.tracked(tex) && first != levels.wrapping_sub(1) && !handle;
    } else if dim == 3 && array >= 2 {
        srv.u32(4, 8);
        srv.u32(0x10, first);
        srv.u32(0x14, levels.wrapping_sub(first));
        srv.u32(0x18, 0);
    } else {
        srv.u32(4, 4);
        srv.u32(0x10, first);
        srv.u32(0x14, levels.wrapping_sub(first));
        srv.u32(0x18, u32::from(format == 0x16));
        srv.u32(0x1C, 0);
    }
    if !shifted && t.tracked(tex) {
        // SAFETY: the texture's resource object; the block lives through it.
        return unsafe {
            t.call3(
                t.m.calls.create_srv,
                get::<u64>(tex + 0x20),
                srv.at() as u64,
                slot,
            )
        };
    }
    if shifted {
        srv.u32(0x10, 0);
    }
    let words = view_words(t, tex, &srv);
    let mut resource = Block::<56>::new();
    // SAFETY: app texture: its bind flags (+0xE).
    t.d3d_desc(&mut resource, tex + 0x38, unsafe { get::<u16>(tex + 0xE) });
    if shifted {
        let shift = first & 0x3F;
        resource.u64(0x10, resource.get64(0x10) >> shift);
        resource.u32(0x18, resource.get32(0x18) >> (first & 0x1F));
        resource.u16(0x1E, resource.get_u16(0x1E).wrapping_sub(first as u16));
    }

    placed_view(t, tex, &resource, &words, slot)
}

pub(in crate::Mips) static NO_IMAGE: AtomicU64 = AtomicU64::new(0);

pub(in crate::Mips) fn tls_ready(t: &At) {
    let array: usize;
    // SAFETY: reads the TEB's pointer to the calling thread's TLS array.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags))
    };
    // SAFETY: the thread's TLS array and app slot in it; the title's

    unsafe {
        let block = get::<usize>(array + 8 * get::<u32>(t.g(t.m.globals.tls_index)) as usize);
        if get::<u8>(block + 8) == 0 {
            t.call0(t.m.calls.tls_init);
        }
    }
}

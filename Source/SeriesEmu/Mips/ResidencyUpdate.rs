use super::*;

pub(in crate::Mips) fn release_whole(handle: u64, size: u32) -> Option<u32> {
    if !layer::is_handle(handle) {
        warn(Warn::NotHandle, || {
            format!("a whole range given back is no handle ({handle:#x})")
        });
        return None;
    }
    let counted = SMALL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&handle);
    CPU_READ
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&handle);
    layer::release(handle);
    match counted {
        Some(bytes) if bytes != size => {
            warn(Warn::SmallCount, || {
                format!("a small handle given back at {size:#x} bytes was counted at {bytes:#x}")
            });
            Some(bytes)
        }
        Some(bytes) => Some(bytes),
        None if small(size) => {
            warn(Warn::SmallCount, || {
                format!("a small handle given back at {size:#x} bytes was not counted")
            });
            Some(size)
        }
        None => None,
    }
}

pub(in crate::Mips) fn release_in_place(handle: u64) {
    if !layer::is_handle(handle) {
        warn(Warn::NotHandle, || {
            format!("an in-place range given back is no handle ({handle:#x})")
        });
        return;
    }
    CPU_READ
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&handle);
    layer::release(handle);
}

pub(in crate::Mips) fn set_levels(handle: u64, first: u32) {
    if layer::is_handle(handle) {
        layer::set_levels(handle, first);
    } else {
        warn(Warn::NotHandle, || {
            format!("an in-place texture's memory is no handle ({handle:#x})")
        });
    }
}

pub(in crate::Mips) extern "system" fn residency_update(job: u64) -> u64 {
    let t = at();
    let job = job as usize;
    let mut counter: i32 = 0;
    // SAFETY: app job, its ring and entries, its lists; under the

    unsafe {
        let (read_at, write_at) = (get::<u32>(job + 0x68), get::<u32>(job + 0x6C));
        if write_at != read_at {
            let ring = get::<usize>(job + 0x60);
            let (capacity, entries) = (get::<u32>(ring + 0x10), get::<usize>(ring));
            let mut i = read_at;
            loop {
                let entry = Entry(entries + 16 * i as usize);
                let levels = entry.levels();

                if (levels & 7) as u8 > (levels >> 61) as u8 {
                    let texinfo = entry.texinfo();
                    if levels < 1 << 61 || u64::from(t.class(texinfo).n()) < levels >> 61 {
                        drop_levels(t, texinfo, entry, &mut counter);
                    }
                }
                i += 1;
                if i == capacity {
                    i = 0;
                }
                if write_at == i {
                    break;
                }
            }
        }
        let out = get::<i32>(job + 0x7C);
        if out < 0 {
            t.pool_release(out.wrapping_mul(-65536) as i64 as u64);
        }
        let mut i = get::<u32>(job + 0x68);
        let write_at = get::<u32>(job + 0x6C);
        if write_at != i {
            let ring = get::<usize>(job + 0x60);
            let (capacity, entries) = (get::<u32>(ring + 0x10), get::<usize>(ring));
            loop {
                let entry = Entry(entries + 16 * i as usize);
                let texinfo = entry.texinfo();
                let class = t.class(texinfo);
                let (cur, w, n) = (entry.cur(), entry.wanted(), class.n());
                if cur >= w {
                    if w >= 1 && n >= w {
                        let first = class.first(w);
                        let bytes = u32::from(class.pages(first)) << 12;
                        let size = t.round_size(bytes);
                        let handle = hand_out_whole(
                            t,
                            texinfo,
                            class,
                            first,
                            size,
                            t.name_hash(texinfo),
                            &mut counter,
                        );
                        entry.set_memory(handle);

                        t.read_for(
                            handle,
                            layer::wants_reads(handle),
                            texinfo,
                            first,
                            0,
                            0,
                            bytes,
                        );
                        layer::issued(handle);
                        t.slot(texinfo).set_requested(entry.wanted());
                    }
                } else {
                    if cur == 0 {
                        let texture = if n >= w {
                            let size = t.round_size(u32::from(class.pages(class.first(w))) << 12);
                            fresh_range(
                                t,
                                texinfo,
                                class.first(w),
                                size,
                                class.size(),
                                &mut counter,
                            )
                        } else {
                            let hash = t.name_hash(texinfo);
                            let handle = hand_out(
                                t,
                                Kind::InPlace,
                                texinfo,
                                class,
                                class.first(w),
                                class.size(),
                                hash,
                            );
                            let view =
                                u64::from(class.size().wrapping_sub(u32::from(class.base())));

                            t.create_texture(hash, class, handle, view)
                        };
                        if texture == 0 {
                            unreached(0x1_4012_3060, "tex_create gave no texture for a mip slot");
                        }
                        entry.set_memory(texture);
                    } else if n >= w {
                        let size = t.round_size(u32::from(class.pages(class.first(w))) << 12);
                        let handle = hand_out_whole(
                            t,
                            texinfo,
                            class,
                            class.first(w),
                            size,
                            t.name_hash(texinfo),
                            &mut counter,
                        );
                        entry.set_memory(handle);
                    } else if n >= cur {
                        let hash = t.name_hash(texinfo);
                        let handle = hand_out(
                            t,
                            Kind::InPlace,
                            texinfo,
                            class,
                            class.first(w),
                            class.size(),
                            hash,
                        );
                        entry.set_memory(handle);
                    }

                    commit_levels(t, entry.texinfo(), entry);
                }
                i += 1;
                if i == capacity {
                    i = 0;
                }
                if write_at == i {
                    break;
                }
            }
        }

        let pages_in = get::<i32>(job + 0x78);
        t.pool_release(
            (i64::from(pages_in.wrapping_shl(16))).wrapping_sub(i64::from(counter)) as u64,
        );
        put::<u64>(job + 0x58, u64::MAX);
        let pending = t.g(t.m.globals.jobs_pending);
        put::<usize>(pending, get::<usize>(get::<usize>(pending)));
        put::<usize>(job, 0);
        let reading = t.g(t.m.globals.jobs_reading);
        let tail = t.g(t.m.globals.jobs_reading_tail);
        let last = if get::<usize>(reading) != 0 {
            get::<usize>(tail)
        } else {
            reading
        };
        put::<usize>(last, job);
        put::<usize>(tail, job);
        let seq = t.call0(t.m.calls.issued_seq);
        put::<u64>(job + 0x58, seq);
        seq
    }
}

pub(in crate::Mips) fn fresh_range(t: &At, texinfo: usize, first: u32, size: u32, view: u32, counter: &mut i32) -> u64 {
    let class = t.class(texinfo);
    let hash = t.name_hash(texinfo);
    let handle = hand_out_whole(t, texinfo, class, first, size, hash, counter);
    let view = if view != 0 { view } else { size };

    t.create_texture(hash, class, handle, u64::from(view))
}

pub(in crate::Mips) fn slot_takes(t: &At, slot: Slot, memory: u64) {
    if slot.texture() != 0 {
        t.take_storage(slot.texture(), memory);
    } else {
        slot.set_texture(memory);
        slot.set_resident(0);
    }
}

pub(in crate::Mips) fn commit_levels(t: &At, texinfo: usize, entry: Entry) {
    let slot = t.slot(texinfo);
    let (cur, w) = (entry.cur(), entry.wanted());
    if cur == 0 && w == 0 {
        slot.set_texture(entry.memory());
        slot.set_resident(0);
        return;
    }
    let class = t.class(texinfo);
    let n = class.n();
    if n >= w {
        let memory = entry.memory();
        let handle = if memory == 0 {
            super::memory(slot.texture())
        } else if cur != 0 {
            memory
        } else {
            let handle = super::memory(memory);
            slot_takes(t, slot, memory);
            handle
        };
        let first = class.first(entry.wanted());
        let bytes = u32::from(class.pages(first)) << 12;

        t.read_for(
            handle,
            layer::wants_reads(handle),
            texinfo,
            first,
            0,
            0,
            bytes,
        );
        layer::issued(handle);
        return;
    }
    let (handle, held) = if cur == 0 {
        slot_takes(t, slot, entry.memory());
        (super::memory(slot.texture()), 0)
    } else if n < cur {
        let handle = super::memory(slot.texture());
        set_levels(handle, class.first(w));
        (handle, cur)
    } else {
        (entry.memory(), 0)
    };

    let wants = layer::wants_reads(handle);

    let next = class.first(held + 1);
    let start = if held == 0 { 0 } else { class.offset(next) };
    let slices = class.slices();
    if slices != 0 {
        let to = u32::from(class.offset(next)) << 12;
        let last = class.first(w);
        let bytes = u32::from(
            class
                .pages(last)
                .wrapping_add(class.offset(last))
                .wrapping_sub(start),
        ) << 12;
        if slices == 1 {
            t.read_for(handle, wants, texinfo, next, 0, to, bytes);
            layer::issued(handle);
            return;
        }
    }
    if (held as u8) < (w as u8) {
        let mut k = held;
        loop {
            k += 1;
            let at = class.first(k);
            // SAFETY: app texinfo; `tex_mip_class_level_bytes(its

            let level = unsafe {
                t.call2(
                    t.m.calls.level_bytes,
                    u64::from(get::<u32>(texinfo)),
                    u64::from(at),
                )
            } as u32;
            if slices != 0 {
                let part = level & 0xFFF_0000;
                let mut from = 0u32;
                for slice in 0..u32::from(slices) {
                    let to = u32::from(class.offset(at))
                        .wrapping_add(slice.wrapping_mul(u32::from(class.stride())))
                        << 12;

                    t.read_for(handle, wants, texinfo, at, from, to, part);
                    from = from.wrapping_add(part);
                }
            }
            if k == w {
                break;
            }
        }
    }
    layer::issued(handle);
}

pub(in crate::Mips) fn drop_levels(t: &At, texinfo: usize, entry: Entry, counter: &mut i32) {
    SeriesEmuCore::System::DebugMode::record_mip_drop();
    let slot = t.slot(texinfo);
    let (cur, w) = (entry.cur(), entry.wanted());
    if cur == 0 && w == 0 {
        if slot.dword8() == 0 && slot.texture() != 0 {
            t.release_ref(slot.texture());
            slot.set_texture(0);
            slot.set_resident(0);
        }
        return;
    }
    let class = t.class(texinfo);
    let n = class.n();
    let keep = if n >= cur {
        if w != 0 {
            unreached(0x1_443C_4F4E, "a whole set dropped to some levels");
        }
        let size = t.round_size(u32::from(class.pages(class.first(cur))) << 12);

        let texture = slot.texture();
        if let Some(bytes) = release_whole(super::memory(texture), size) {
            *counter = counter.wrapping_sub(bytes as i32);
        }
        set_memory(texture, 0);
        entry.memory() != 0 || slot.dword8() != 0
    } else if w == 0 {
        let (dword8, memory) = (slot.dword8(), entry.memory());
        free_texture_va(slot.texture());
        memory != 0 || dword8 != 0
    } else {
        let handle = super::memory(slot.texture());
        set_levels(handle, class.first(w));
        layer::issued(handle);
        if u32::from(slot.resident()) > w {
            slot.set_resident(w);
        }
        /*Update descriptor min-LOD immediately so shaders never sample unmapped top mips (fixes mip/LOD flicker).*/
        t.set_min_mip(slot.texture(), slot.shown(class));
        return;
    };
    if keep {
        t.take_storage(slot.texture(), 0);
        t.set_min_mip(slot.texture(), 0);
    } else {
        t.release_ref(slot.texture());
        slot.set_texture(0);
    }
    slot.set_resident(0);
}

pub(in crate::Mips) fn free_texture_va(texture: u64) {
    let handle = memory(texture);
    if handle != 0 {
        release_in_place(handle);
        set_memory(texture, 0);
    }
}

pub(in crate::Mips) extern "system" fn release_levels(texinfo: u64, entry: u64) -> u64 {
    let t = at();
    let (texinfo, entry) = (texinfo as usize, Entry(entry as usize));
    let cur = entry.cur();
    if cur == 0 {
        return 0;
    }
    let w = entry.wanted();
    let slot = t.slot(texinfo);
    let class = t.class(texinfo);
    let n = class.n();
    if n >= cur {
        slot.set_requested(w);
        slot.pending().fetch_sub(1, Ordering::SeqCst);
        if slot.pending().load(Ordering::SeqCst) == 0 {
            slot.set_resident(entry.wanted());
            let first = slot.shown(class);
            if class.late_view() {
                t.set_min_mip(slot.texture(), first);
            } else {
                t.slot_set_min_mip(texinfo, first);
            }
        }
        let size = t.round_size(u32::from(class.pages(class.first(entry.cur()))) << 12);

        if let Some(bytes) = release_whole(entry.memory(), size).or((!small(size)).then_some(size))
        {
            if bytes != 0 {
                t.pool_release(u64::from(bytes));
            }
        }
    } else if n >= w {
        slot.set_requested(w);
        slot.pending().fetch_sub(1, Ordering::SeqCst);
        if slot.pending().load(Ordering::SeqCst) == 0 {
            slot.set_resident(entry.wanted());

            t.slot_set_min_mip(texinfo, slot.shown(class));
        }
        let at = class.first(entry.cur());
        let bytes = ((u32::from(class.offset(at)) + u32::from(class.pages(at))) << 12)
            .wrapping_add(0xFFFF)
            & 0x3FFF_0000;

        release_in_place(entry.memory());

        t.pool_release(u64::from(bytes));
    }
    0
}

pub(in crate::Mips) extern "system" fn release_ready(key: u64, levels: u64, old: u64) -> u64 {
    let t = at();
    let cur = (levels & 7) as u32;
    if cur == 0 {
        return 1;
    }
    let class = Class(t.g(t.m.globals.classes) + 56 * (key as usize & 0xFFF));
    let n = class.n();
    if n < cur && u64::from(n) < levels >> 61 {
        return 1;
    }

    if !layer::is_handle(old) {
        warn(Warn::NotHandle, || {
            format!("a releasing job's old memory is no handle ({old:#x})")
        });
        return 1;
    }
    u64::from(!layer::reads_pending(old))
}

pub(in crate::Mips) extern "system" fn drop_ready(texinfo: u64, levels: u64) -> u64 {
    let t = at();
    let texinfo = texinfo as usize;
    let (cur, w) = ((levels & 7) as u32, (levels >> 61) as u32);
    if cur == 0 && w == 0 {
        return 1;
    }
    let class = t.class(texinfo);
    if class.n() < cur {
        if class.slices() == 0 {
            return 1;
        }
    } else if w != 0 {
        return 1;
    }

    let handle = memory(t.slot(texinfo).texture());
    if !layer::is_handle(handle) {
        warn(Warn::NotHandle, || {
            format!("a dropping texture's memory is no handle ({handle:#x})")
        });
        return 1;
    }
    u64::from(!layer::reads_pending(handle))
}

pub(in crate::Mips) extern "system" fn swap_in(texinfo: u64, entry: u64) -> u64 {
    let (texinfo, entry) = (texinfo as usize, Entry(entry as usize));
    swap_levels(at(), texinfo, entry);
    0
}

pub(in crate::Mips) fn swap_levels(t: &At, texinfo: usize, entry: Entry) {
    SeriesEmuCore::System::DebugMode::record_mip_swap();
    let slot = t.slot(texinfo);
    let texture = slot.texture();
    if texture == 0 {
        return;
    }
    let (cur, w) = (entry.cur(), entry.wanted());
    let class = t.class(texinfo);
    let n = class.n();
    if cur != 0 && (n >= cur || n >= w) {
        let old = memory(texture);
        let pitch = if n >= cur {
            let bytes = if n >= w {
                u32::from(class.pages(class.first(w))) << 12
            } else {
                class.size().wrapping_sub(u32::from(class.base()))
            };
            bytes >> 10
        } else {
            4 * u32::from(class.pages(class.first(w)))
        };
        set_memory(texture, entry.memory());
        // SAFETY: app texture: the word +0xC and the dword +8.
        unsafe {
            let at = texture as usize;
            put::<u16>(at + 0xC, get::<u16>(at + 0xC) & 0xF000 | 0x400);
            put::<u32>(at + 8, pitch);
        }
        entry.set_memory(old);
        slot.pending().fetch_add(1, Ordering::SeqCst);
    } else {
        if slot.pending().load(Ordering::SeqCst) == 0 {
            slot.set_resident(entry.wanted());
        }
        entry.set_memory(0);
        slot.set_requested(entry.wanted());
    }

    if !class.late_view() || entry.memory() == 0 {
        t.set_min_mip(slot.texture(), slot.shown(class));
    }
}

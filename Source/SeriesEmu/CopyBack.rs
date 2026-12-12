use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use SeriesEmuCore::Title::Hooks::{CopyBack, Function};
use SeriesEmuCore::Runtime::CopyBack::Buffers::{self, Case};

struct At {
    c: CopyBack,
    base: usize,
}

static AT: OnceLock<At> = OnceLock::new();

fn at() -> &'static At {
    AT.get().expect("set before the replacements are placed")
}

unsafe fn get<T: Copy>(at: usize) -> T {
    unsafe { (at as *const T).read_unaligned() }
}

unsafe fn put<T>(at: usize, value: T) {
    unsafe { (at as *mut T).write_unaligned(value) }
}

fn stop(what: &str, why: &str) -> ! {
    tracing::error!("copies back: {what}: {why}; stopping");
    std::process::abort()
}

impl At {
    fn f(&self, rva: usize) -> usize {
        self.base + rva
    }
    fn g(&self, rva: usize) -> usize {
        self.base + rva
    }

    unsafe fn call0(&self, rva: usize) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn() -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f()
    }

    unsafe fn call1(&self, rva: usize, a: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f(a)
    }

    fn bits(&self, format: u8) -> u32 {
        // SAFETY: app function of one argument.
        unsafe { self.call1(self.c.calls.bits_per_element, u64::from(format)) as u32 }
    }

    fn thread_id(&self) -> u64 {
        let g = &self.c.globals;
        // SAFETY: the thread's block of app and its fields; the

        unsafe {
            let block = crate::Patches::title_tls_block();
            if get::<u8>(block + g.tls_thread_id_set) != 1 {
                put::<u8>(block + g.tls_thread_id_set, 1);
                let id = self.call0(self.c.calls.thread_id);
                put::<u64>(block + g.tls_thread_id, id);
            }
            get::<u64>(block + g.tls_thread_id)
        }
    }
}

fn buffer_of(resource: usize, case: Case) -> u64 {
    match Buffers::texture_buffer(resource, case) {
        Ok(address) => address as u64,
        Err(why) => stop(
            &format!("no readback buffer for a texture the CPU reads by address ({case:?})"),
            why,
        ),
    }
}

extern "system" fn view_init(view: u64, rtgt: u64, _c: u64) -> u64 {
    let t = at();
    let (view, rtgt) = (view as usize, rtgt as usize);
    let id = t.thread_id();
    if rtgt == 0 || id == u64::MAX {
        return id;
    }
    // SAFETY: app view, rtgt and texture, as the title reads them.
    unsafe {
        let texture = get::<usize>(rtgt + 8);
        put::<u64>(view, rtgt as u64);
        put::<u32>(view + 0x10, t.bits(get::<u8>(texture + 0x3F)) >> 3);
        let level = (get::<u8>(rtgt + 0x12) >> 1) & 0xF;
        put::<u32>(
            view + 0x14,
            (u32::from(get::<u16>(texture + 0x38)) >> level).max(1),
        );
        put::<u32>(
            view + 0x18,
            (u32::from(get::<u16>(texture + 0x3A)) >> level).max(1),
        );
        let address = buffer_of(get::<usize>(texture + 0x20), Case::RegionMap);
        put::<u64>(view + 8, address);
        address
    }
}

extern "system" fn views_setup(query: u64, slots: u64, a: f32, b: f32, c: f32) -> u64 {
    let t = at();
    let (calls, g) = (&t.c.calls, &t.c.globals);
    let (query, slots) = (query as usize, slots as usize);
    // SAFETY: app functions of no argument, its globals, query and

    unsafe {
        t.call0(calls.fill_watersystemheightmap);
        let first = get::<u64>(t.g(g.views[0])) != 0;
        t.call0(calls.fill_heightmap_bc7);
        let both = get::<u64>(t.g(g.views[1])) != 0 && first;
        t.call0(calls.fill_rgba8_256x128);
        put::<u32>(query + 0xC, 3);
        let mut ok = get::<u64>(t.g(g.views[2])) != 0 && both;
        let mut k = 0usize;
        loop {
            if !ok || get::<u32>(slots + 8 + 16 * k) == 0 {
                return 0;
            }
            let previous = get::<usize>(slots + 0x68 + 8 * k);
            let current = get::<usize>(slots + 0x50 + 8 * k);
            if current == 0 || previous == 0 {
                return 0;
            }
            let at = query + 32 * k;
            let texture = get::<usize>(get::<usize>(current + 0x10) + 8);
            if texture != 0 {
                put::<u64>(at + 0x28, get::<u64>(t.g(g.region_map_layout)));
                put::<u64>(
                    at + 0x20,
                    u64::from(get::<u16>(texture + 0x3A)) << 32
                        | u64::from(get::<u16>(texture + 0x38)),
                );
                let mut address = get::<u64>(current + 0x18);
                if address == 0 {
                    address = buffer_of(get::<usize>(texture + 0x20), Case::RegionMap);
                }
                put::<u64>(at + 0x18, address);
            }
            let texture = get::<usize>(get::<usize>(previous + 0x10) + 8);
            let address = if texture == 0 {
                get::<u64>(at + 0x78)
            } else {
                put::<u64>(at + 0x88, get::<u64>(t.g(g.region_map_layout)));
                put::<u64>(
                    at + 0x80,
                    u64::from(get::<u16>(texture + 0x3A)) << 32
                        | u64::from(get::<u16>(texture + 0x38)),
                );
                let mut address = get::<u64>(previous + 0x18);
                if address == 0 {
                    address = buffer_of(get::<usize>(texture + 0x20), Case::RegionMap);
                }
                put::<u64>(at + 0x78, address);
                address
            };
            ok = address != 0 && get::<u64>(at + 0x18) != 0;
            k += 1;
            if k >= get::<u32>(query + 0xC) as usize {
                break;
            }
        }
        if ok {
            put::<f32>(query + 4, a);
            put::<f32>(query + 8, b);
            put::<f32>(query, c);
            put::<u64>(query + 0xD0, t.g(g.query_sampler) as u64);
            put::<f32>(query + 0xD8, get::<f32>(t.g(g.query_scale)));
        }
        u64::from(ok)
    }
}

extern "system" fn target_create(
    object: u64,
    format: u64,
    width: u64,
    height: u64,
    cpu: u64,
) -> u64 {
    let t = at();
    // SAFETY: app function of seven arguments, the arguments as the

    unsafe {
        let f: extern "system" fn(u64, u64, u64, u64, u64, u64, u64) -> u64 =
            std::mem::transmute(t.f(t.c.calls.uav_target_create));
        f(object, format, width, height, 0, cpu & 0xFF, 0);
    }
    let object = object as usize;
    // SAFETY: app object and its texture, as the title reads them.
    unsafe {
        if get::<u64>(object + 0x10) != 0 {
            return 0;
        }
        if t.thread_id() == u64::MAX {
            return 0;
        }
        let texture = get::<usize>(get::<usize>(object) + 8);
        put::<u64>(
            object + 0x10,
            buffer_of(get::<usize>(texture + 0x20), Case::WaterTarget),
        );
    }
    0
}

extern "system" fn targets_a_clear() -> u64 {
    0
}

extern "system" fn query_item_create(item: u64, layout: u64) -> u64 {
    let t = at();
    let at = item as usize;
    // SAFETY: app item in its making; its functions of two and of

    unsafe {
        put::<u32>(at + 0x38, 0);
        put::<u32>(at + 0x30, 2);
        let buffer: extern "system" fn(u64, u64) -> u64 =
            std::mem::transmute(t.f(t.c.calls.query_item_buffer));
        buffer(item, layout);
        buffer(item + 0x18, layout);
        let create: extern "system" fn(u64, u64, u64, u64, u64) -> u64 =
            std::mem::transmute(t.f(t.c.calls.uav_target_create_square));
        create(item + 0x278, 0x32, 0x40, 0, 0);
        let texture = get::<usize>(get::<usize>(at + 0x278) + 8);
        put::<u64>(at + 0x288, texture as u64);
        buffer_of(get::<usize>(texture + 0x20), Case::QueryTarget);
        texture as u64
    }
}

extern "system" fn query_target(_memory: u64, resource: u64) -> u64 {
    let address = buffer_of(resource as usize, Case::QueryTarget);
    address
}

extern "system" fn copy_from_texture(context: u64, item: u64) -> u64 {
    let t = at();
    let g = &t.c.globals;
    let (context, item) = (context as usize, item as usize);
    // SAFETY: app context, item and list, as the title reads them;

    unsafe {
        let destination = get::<u64>(item + 0x50);
        if destination == 0 {
            return 0;
        }
        let mut list = get::<usize>(context + g.context_list);
        if list == 0 {
            t.call1(t.c.calls.cmdlist_begin, (context + g.context_begin) as u64);
            list = get::<usize>(context + g.context_list);
        }
        if Buffers::item_copy(list, destination as usize) {
            return 0;
        }
        let size = u64::from(get::<u32>(item + 0x24));
        let source = t.call1(t.c.calls.gpu_address, get::<u64>(item + 0x30));
        let destination = get::<u64>(item + 0x50);
        let method: extern "system" fn(usize, u64, u64, u64, u32) -> u64 =
            std::mem::transmute(get::<usize>(get::<usize>(list) + 0x1F0));
        method(list, destination, source, size, 0);
    }
    0
}

extern "system" fn free_copy_dest(item: u64) -> u64 {
    let t = at();
    let item = item as usize;
    // SAFETY: app item; app function of one argument.
    unsafe {
        let destination = get::<u64>(item + 0x50);
        if destination != 0 {
            if !Buffers::item_free(destination as usize) {
                t.call1(t.c.calls.free, destination);
            }
            put::<u64>(item + 0x50, 0);
        }
    }
    0
}

static ITEM_SAID: AtomicBool = AtomicBool::new(false);

pub(crate) fn card_written(resource: usize) -> bool {
    Buffers::card_written(resource)
}

pub(crate) unsafe fn item_block(item: usize, resource: usize, layout: usize) -> u64 {
    if layout == 0 {
        stop(
            "no block for a readback item of a texture the card writes",
            "the title made no layout for its description",
        );
    }
    // SAFETY: by the caller: the item's fields and the layout's methods.
    unsafe {
        let methods = get::<usize>(layout);
        let size: extern "system" fn(usize) -> u64 =
            std::mem::transmute(get::<usize>(methods + 56));
        let offset: extern "system" fn(usize, u32, u32, u32, u32) -> u64 =
            std::mem::transmute(get::<usize>(methods + 16));
        let pitch = get::<u32>(item + 0x58);
        let layout_size = size(layout) & 0xFFFF_FFFF;
        let row = offset(layout, 0, 1, 0, 0);
        if row != u64::from(pitch) {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "copies back: a readback item's plain layout has rows {row} bytes apart, its pitch is {pitch}; \
                     its reader finds texels where the block does not hold them"
                );
            }
        }
        let level = get::<u32>(item + 0x40);
        let slice = get::<u32>(item + 0x44);
        let rows = u64::from(get::<u32>(item + 0x24));
        let want = layout_size.max(rows) as u32;
        let block = match Buffers::item_block(resource, level, slice, pitch, want) {
            Ok(block) => block as u64,
            Err(why) => stop(
                "no block for a readback item of a texture the card writes",
                why,
            ),
        };
        put::<u64>(item + 0x50, block);
        put::<u64>(item + 0x18, block);
        put::<u32>(item + 0x24, layout_size as u32);
        if !ITEM_SAID.swap(true, Ordering::Relaxed) {
            tracing::debug!(
                "copies back: the first readback item of a texture the card writes: {}x{} format {:#x} level {level}, \
                 pitch {pitch}, {layout_size} bytes, in a block of the layer's",
                get::<u16>(item + 8),
                get::<u16>(item + 0xA),
                get::<u8>(item + 0xF),
            );
        }
        layout_size
    }
}





pub fn install(blake3_hex: &str, base: usize) -> Result<(), String> {
    let Some(c) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.copy_back) else {
        return Err("no table of the copies back's functions for this build (copies back): the textures the card \
                    writes and the CPU reads by address are served only through their readback buffers"
            .into());
    };
    let replacements: [(&str, &Function, usize); 7] = [
        (
            "tex_water_query_item_create",
            &c.query_item_create,
            query_item_create as *const () as usize,
        ),
        (
            "tex_rtgt_cpu_view_init_q",
            &c.view_init,
            view_init as *const () as usize,
        ),
        (
            "tex_water_query_cpu_views_setup_q",
            &c.views_setup,
            views_setup as *const () as usize,
        ),
        (
            "tex_water_uav_target_create_cpu_view_q",
            &c.target_create,
            target_create as *const () as usize,
        ),
        (
            "tex_water_targets_a_clear_cpu_q",
            &c.targets_a_clear,
            targets_a_clear as *const () as usize,
        ),
        (
            "gctx_copy_from_texture_memory_q",
            &c.copy_from_texture,
            copy_from_texture as *const () as usize,
        ),
        (
            "tex_readback_item_free_copy_dest_q",
            &c.free_copy_dest,
            free_copy_dest as *const () as usize,
        ),
    ];
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = replacements
        .iter()
        .find(|(_, f, _)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f, _)) = differs {
        return Err(format!(
            "{name} at title+{:#x} is not the code the table names (copies back): the textures the card writes and \
             the CPU reads by address are served only through their readback buffers",
            f.rva
        ));
    }
    let site = c.query_read;
    // SAFETY: as above.
    if unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, 5) } != site.bytes {
        return Err(format!(
            "the water query step's call of tex_cpu_address_of_q at title+{:#x} is not the code the table names \
             (copies back)",
            site.rva
        ));
    }
    let _ = AT.set(At { c, base });
    // SAFETY: a direct call of this exact image, compared above; the hook

    match unsafe {
        SeriesEmuCore::Execution::call_site(
            base + site.rva,
            &site.bytes,
            query_target as *const () as usize,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: the water query step's call of tex_cpu_address_of_q at title+{:#x} calls the layer (copies back)",
            site.rva
        ),
        Err(e) => panic!(
            "the water query step's call at title+{:#x} not changed after it was compared: {e}",
            site.rva
        ),
    }
    for (name, f, hook) in replacements {
        // SAFETY: the table is for this exact image (its hash), mapped at

        match unsafe { SeriesEmuCore::Execution::replace(base + f.rva, f.entry, hook) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} replaced (copies back)", f.rva),
            Err(e) => panic!(
                "{name} at title+{:#x} not replaced after its entry was compared: {e}; the copies back would be half \
                 replaced",
                f.rva
            ),
        }
    }

    Ok(())
}

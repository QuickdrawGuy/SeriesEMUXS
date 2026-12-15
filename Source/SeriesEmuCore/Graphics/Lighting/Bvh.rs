use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static HOOKED: AtomicBool = AtomicBool::new(false);

static CONSOLE_PREBUILD: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn hooked() -> bool {
    HOOKED.load(Ordering::Relaxed)
}

fn read<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    // SAFETY: `v` is plain data of that many bytes.
    let bytes =
        unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::Graphics::Host::read_into(at as *const u8, bytes).then_some(v)
}

pub(crate) fn packed_indices(ib: u64) -> u64 {
    let ib = crate::Graphics::Pieces::readable(ib, 12, crate::Graphics::Pieces::Reader::PackedIndices);
    let (Some(d0), Some(d1)) = (read::<u32>(ib), read::<u32>(ib + 4)) else {
        return 0;
    };
    let blocks = u64::from(d0 & 0x1FFFF);
    let triangles = 12 + 16 * blocks;
    let indices = triangles + 4 * u64::from(d1);
    let mut furthest = 0u64;
    if blocks == 0 {
        furthest = 0x1FFFF;
    } else {
        /*Scan all blocks in fixed 4 KiB stack chunks (256 records x 16 bytes), zero heap allocation.*/
        let mut chunk = [0u32; 1024];
        let mut offset = 0u64;
        let mut ok = true;
        while offset < blocks {
            let take = (blocks - offset).min(256) as usize;
            let byte_len = take * 16;
            // SAFETY: `chunk` is a valid `[u32; 1024]` (4096 bytes >= `byte_len`).
            let dst = unsafe {
                std::slice::from_raw_parts_mut(chunk.as_mut_ptr().cast::<u8>(), byte_len)
            };
            if !crate::Graphics::Host::read_into((ib + 12 + offset * 16) as *const u8, dst) {
                ok = false;
                break;
            }
            for r in chunk[..take * 4].chunks_exact(4) {
                let x = u32::from_le(r[0]);
                let y = u32::from_le(r[1]);
                furthest = furthest.max(u64::from(((x << 2) & 0x1_0000) | (y & 0xFFFF)));
            }
            offset += take as u64;
        }
        if !ok {
            furthest = 0x1FFFF;
        }
    }
    indices + 2 * furthest + 256 + 4
}

pub(crate) fn structure_view(view: &crate::Graphics::Descriptor::View) -> Option<u64> {
    if !hooked() || !crate::ShaderIr::Emit::hw_rt() {
        return None;
    }
    let crate::Graphics::Descriptor::View::Shader(_, Some(d)) = view else {
        return None;
    };
    if d[1] != 11 {
        return None;
    }
    let at = u64::from(d[4]) | u64::from(d[5]) << 32;
    (at != 0).then_some(at)
}

pub extern "system" fn prebuild(this: usize, inputs: *const u8, stream: *const u8, info: *mut u8) {
    let _zone = crate::Profiling::zone!("ray tracing: the title asks a structure's sizes");
    match crate::Graphics::RayTracing::prebuild(inputs as u64, stream as u64) {
        Some(sizes) if !info.is_null() => {
            // SAFETY: app out-parameter, 24 bytes it gave for the answer.
            unsafe { info.cast::<[u64; 3]>().write_unaligned(sizes) };
        }
        Some(_) => {}
        None => {
            // SAFETY: the DLL's function as app import was bound (set before any call

            let console: extern "system" fn(usize, *const u8, *const u8, *mut u8) =
                unsafe { std::mem::transmute(CONSOLE_PREBUILD.load(Ordering::Acquire)) };
            console(this, inputs, stream, info);
        }
    }
}

pub extern "system" fn build(_this: usize, list: usize, count: u32, descs: *const u8) {
    let _zone = crate::Profiling::zone!("ray tracing: the title builds structures");
    crate::Graphics::RayTracing::built(list, count, descs);
}

pub extern "system" fn rehydrate(
    _this: usize,
    list: usize,
    count: u32,
    descs: *const u8,
    cpu: *const u64,
) -> i32 {
    let _zone = crate::Profiling::zone!("ray tracing: the title rehydrates structures");
    crate::Graphics::RayTracing::rehydrated(list, count, descs, cpu);
    0
}

pub extern "system" fn copy(_this: usize, list: usize, dest: u64, source: u64, mode: u32) {
    let _zone = crate::Profiling::zone!("ray tracing: the title copies a structure");
    crate::Graphics::RayTracing::copied(list, dest, source, mode);
}

pub fn structure_block(size: u64, title: impl FnOnce(u64) -> u64) -> u64 {
    crate::Graphics::RayTracing::block(size, title)
}

pub fn structure_freed(at: u64) -> bool {
    crate::Graphics::RayTracing::freed(at)
}

pub fn now_hooked(console_prebuild: usize) {
    CONSOLE_PREBUILD.store(console_prebuild, Ordering::Release);
    HOOKED.store(true, Ordering::Release);
    if crate::ShaderIr::Emit::hw_rt() {
        tracing::info!(
            "ray-tracing structure builder: app calls into it are hooked (prebuild, build, rehydrate, copy), \
             and its structure memory's two functions (a block, a free); the host answers them while it has ray tracing"
        );
    } else {
        tracing::info!(
            "ray-tracing structure builder: hardware ray tracing is off; build, rehydrate and copy \
             are no-ops, prebuild uses the console library, and host structures / positions pool are skipped"
        );
    }
}

static ARENA: AtomicUsize = AtomicUsize::new(0);

static FAILURES: AtomicUsize = AtomicUsize::new(0);

pub fn arena_at(global: usize, failures: Option<usize>) {
    ARENA.store(global, Ordering::Release);
    FAILURES.store(failures.unwrap_or(0), Ordering::Release);
}

fn arena_entry(slot: u64) -> Option<(u64, u64)> {
    let global = ARENA.load(Ordering::Acquire) as u64;
    let arena = read::<u64>(global).filter(|&a| a != 0)?;
    let entry = read::<u64>(read::<u64>(arena)? + slot).filter(|&f| f != 0)?;
    Some((arena, entry))
}

pub(crate) fn handed_out(at: u64) -> u64 {
    let Some((arena, entry)) = arena_entry(0x48) else {
        return 0;
    };
    // SAFETY: app allocator's size entry, called as the title calls it.
    let size: extern "system" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(entry as usize) };
    size(arena, at)
}

pub(crate) fn in_arena(at: u64) -> bool {
    let Some((arena, entry)) = arena_entry(0xC0) else {
        return false;
    };
    // SAFETY: app allocator's owns entry, called as `xmem_free_bvh` calls it.
    let owns: extern "system" fn(u64, u64) -> u8 = unsafe { std::mem::transmute(entry as usize) };
    owns(arena, at) != 0
}







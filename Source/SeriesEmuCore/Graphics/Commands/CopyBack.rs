use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

use crate::Graphics::Host::{Host, HostList};

pub mod Buffers;
pub(crate) mod Readbacks;

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!($($arg)*));
    }};
}

pub(crate) fn writes(state: u32) -> bool {
    const WRITE_STATES: u32 = 0x4 | 0x8 | 0x10 | 0x400 | 0x1000;
    state & WRITE_STATES != 0
}

pub(crate) struct Back(Arc<Buffers::Kept>, u64);

const MAP_READ: usize = 0;
const MAP_READ_TITLE: usize = 1;
const MAP_WRITE: usize = 2;
const MAP_NO_LOCK: usize = 3;

const MAP_BUFFER: usize = 4;
const MAP_REFUSED: usize = 5;
const MAP_OFFSET: usize = 6;

const N: usize = 10;

static EVER: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

fn add(i: usize, n: u64) {
    EVER[i].fetch_add(n, Relaxed);
}

fn lock_mode(resource: crate::Graphics::ComObjects::This, out: *mut *mut u8) -> Option<u8> {
    let mut lock = [0u8; 64];
    if out.is_null() || !crate::Graphics::Host::read_title(out.cast_const().cast(), &mut lock) {
        return None;
    }
    let object = usize::from_le_bytes(lock[0x30..0x38].try_into().ok()?);
    if object == 0 {
        return None;
    }
    let mut d3d = [0u8; 8];
    if !crate::Graphics::Host::read_title(object.wrapping_add(0x20) as *const u8, &mut d3d)
        || usize::from_le_bytes(d3d) != resource as usize
    {
        return None;
    }
    Some(lock[0x3C])
}

pub(crate) fn mapped(
    resource: crate::Graphics::ComObjects::This,
    read: *const std::ffi::c_void,
    out: *mut *mut u8,
) -> Option<*mut u8> {
    const READ: u8 = 1;
    match lock_mode(resource, out) {
        None => {
            add(MAP_NO_LOCK, 1);
            return None;
        }
        Some(READ) => {}
        Some(_) => {
            add(MAP_WRITE, 1);
            return None;
        }
    }
    if crate::Graphics::Resource::title_fills(resource) && !crate::Graphics::Resource::host_wrote(resource) {
        add(MAP_READ_TITLE, 1);
        return None;
    }
    add(MAP_READ, 1);

    let mut begin = [0u8; 8];
    let offset = if read.is_null() || !crate::Graphics::Host::read_title(read.cast(), &mut begin) {
        0
    } else {
        usize::from_le_bytes(begin)
    };
    if offset != 0 {
        add(MAP_OFFSET, 1);
        once!(
            resource = resource as usize,
            offset,
            "a read Map of a texture the card writes adds an offset to its answer: answered with title memory, \
             which holds no copy of the card's"
        );
        return None;
    }
    match Buffers::texture_buffer(resource as usize, Buffers::Case::ReadMap) {
        Ok(address) => {
            add(MAP_BUFFER, 1);
            Some(address as *mut u8)
        }
        Err(why) => {
            add(MAP_REFUSED, 1);
            once!(
                resource = resource as usize,
                why,
                "a read Map of a texture the card writes has no readback buffer: answered with title memory, which \
                 holds no copy of the card's"
            );
            None
        }
    }
}

/// Whether the item at `index` is the first of its allocation in `items`.
fn first_pointer<T>(items: &[T], index: usize, pointer: impl Fn(&T) -> usize) -> bool {
    let current = pointer(&items[index]);
    !items[..index].iter().any(|item| pointer(item) == current)
}

pub(crate) fn behind(
    host: &Host,
    runs: &[&HostList],
    number: u64,
    moved: &mut Vec<usize>,
) -> Option<ID3D12CommandList> {
    let last = runs.last()?;

    let kept = Buffers::written(runs);

    let buffer_copies = Readbacks::copies(host, runs, number);
    if kept.is_empty() && buffer_copies.is_empty() {
        return None;
    }
    let frame = crate::Graphics::Frame::current();

    let mut to = Vec::new();
    let mut from = Vec::new();
    for (i, (_, copy)) in kept.iter().enumerate() {
        if !first_pointer(&kept, i, |(_, copy)| Arc::as_ptr(copy) as usize) {
            continue;
        }
        let (there, back) =
            crate::Graphics::Barriers::bracket(copy, crate::Graphics::Barriers::ACCESS_COPY_SOURCE);
        if !there.is_empty() {
            moved.push(Arc::as_ptr(copy) as usize);
        }
        to.extend(there);
        from.extend(back);
    }
    let list = last.record_behind(|list| {
        crate::Graphics::Barriers::record_textures(list, &to);
        Buffers::record(list, &kept);
        crate::Graphics::Barriers::record_textures(list, &from);
        Readbacks::record(list, &buffer_copies);
    });
    let Some(list) = list else {
        Buffers::not_recorded(&kept);
        Readbacks::not_recorded(&buffer_copies);
        return None;
    };
    Readbacks::recorded(last, buffer_copies, frame);
    Buffers::sent(&kept, frame);
    if !kept.is_empty() {
        last.defer_texture_backs(kept.into_iter().map(|(k, _)| Back(k, frame)).collect());
    }
    Some(list)
}

pub(crate) fn ran(backs: Vec<Back>) {
    for Back(k, sent) in backs {
        Buffers::ran(&k, sent);
    }
}



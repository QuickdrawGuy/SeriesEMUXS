use super::*;

use std::sync::atomic::Ordering::Relaxed;

pub(in crate::Graphics::Commands::List) extern "system" fn clear_dsv(
    this: This,
    handle: u64,
    flags: u32,
    depth: f32,
    stencil: u8,
    count: u32,
    rects: *const Rect,
) {
    let _zone = crate::Profiling::zone_fine!("list: clear");
    use windows::Win32::Graphics::Direct3D12::D3D12_CLEAR_FLAGS;
    let (Some(list), Some(record)) = (host_list(this), crate::Graphics::Descriptor::dsv_record(handle))
    else {
        return;
    };
    let (Some(texture), Some(host)) = (
        crate::Graphics::Resource::host_resource(record.resource),
        crate::Graphics::Host::host(),
    ) else {
        return;
    };
    let rects = (count > 0 && !rects.is_null()).then(|| {
        // SAFETY: title passes `count` valid rectangles matching `RECT`.
        unsafe { std::slice::from_raw_parts(rects.cast(), count as usize) }
    });
    const DEPTH_WRITE: u32 = 0x10;
    uses(list, record.resource, DEPTH_WRITE);
    if crate::Graphics::Resource::depth_and_unordered(record.resource) {
        crate::Graphics::Resource::DEPTH_UNORDERED[2].fetch_add(1, Relaxed);
    }
    let dsv = host.dsv(texture, record.depth_desc().as_ref());
    // SAFETY: open command list and fresh DSV of live texture.
    unsafe {
        list.list.ClearDepthStencilView(
            dsv,
            D3D12_CLEAR_FLAGS(flags as i32 & 3),
            depth,
            stencil,
            rects,
        );
    }
}

pub(in crate::Graphics::Commands::List) extern "system" fn copy_memory(
    this: This,
    dst: u64,
    src: u64,
    len: u64,
    _flags: u32,
) {
    let _zone = crate::Profiling::zone_fine!("list: copy memory");
    if let Some(list) = host_list(this)
        && dst != 0
        && src != 0
        && !copy_owned(list, dst, src, len)
    {
        let len = len as usize;
        list.defer(move || {
            if crate::Graphics::Texture::committed(src as *const u8, len)
                && crate::Graphics::Texture::committed(dst as *const u8, len)
            {
                // SAFETY: both ranges are verified committed title memory.
                unsafe { std::ptr::copy(src as *const u8, dst as *mut u8, len) };
            }
        });
    }
}

pub(in crate::Graphics::Commands::List) extern "system" fn driver_hint(
    _: This,
    _feature: u64,
    _value: u64,
) -> u64 {
    0
}

pub(in crate::Graphics::Commands::List) const USE_THREAD_DIMENSIONS: u32 = 1 << 5;

pub(in crate::Graphics::Commands::List) extern "system" fn dispatch_x(
    this: This,
    x: u32,
    y: u32,
    z: u32,
    flags: u32,
) {
    let _zone = crate::Profiling::zone_fine!("list: dispatch");
    State::dispatch_x(this, x, y, z, (flags & USE_THREAD_DIMENSIONS) != 0);
}

pub(in crate::Graphics::Commands::List) extern "system" fn begin_query(
    this: This,
    heap: This,
    kind: u32,
    index: u32,
) {
    if let Some(host) = host_list(this) {
        crate::Graphics::Query::begin(host, heap, kind, index);
    }
}

pub(in crate::Graphics::Commands::List) extern "system" fn end_query(
    this: This,
    heap: This,
    kind: u32,
    index: u32,
) {
    if let Some(host) = host_list(this) {
        crate::Graphics::Query::end(host, heap, kind, index);
    }
}

pub(in crate::Graphics::Commands::List) extern "system" fn resolve_queries(
    this: This,
    heap: This,
    kind: u32,
    first: u32,
    count: u32,
    buffer: This,
    offset: u64,
) {
    let _zone = crate::Profiling::zone_fine!("list: resolve queries");
    use crate::Graphics::Query::{
        BINARY_OCCLUSION as BINARY, OCCLUSION, PIPELINE_STATISTICS, TIMESTAMP,
    };
    let Some((data, size)) = crate::Graphics::Resource::buffer_bytes(buffer) else {
        return;
    };
    if let Some((answers, at)) = crate::Graphics::Query::resolved(heap, kind, first, count) {
        if offset + ((at.len() as u64) << 3) > size {
            return;
        }
        if let Some(list) = host_list(this) {
            list.queries().hold(answers);
        }
        for (i, &from) in at.iter().enumerate() {
            // SAFETY: within validated buffer bounds.
            let to = unsafe { data.add((offset + ((i as u64) << 3)) as usize) };
            defer_write(this, to as u64, Written::Answer(from), 8);
        }
        return;
    }
    let (what, bytes) = match kind {
        OCCLUSION => (Written::Value(1 << 20), 8),
        BINARY => (Written::Value(1), 8),
        TIMESTAMP => (Written::GpuTimestamp, 8),
        PIPELINE_STATISTICS => (Written::Value(0), 88),
        _ => (Written::Value(0), 16),
    };
    if offset + u64::from(count) * bytes > size {
        return;
    }
    let pieces = bytes >> 3;
    for i in 0..u64::from(count) {
        let base = offset + i * bytes;
        for piece in 0..pieces {
            // SAFETY: within validated buffer bounds.
            let at = unsafe { data.add((base + (piece << 3)) as usize) };
            let what = if piece == 0 { what } else { Written::Value(0) };
            defer_write(this, at as u64, what, 8);
        }
    }
}

pub(in crate::Graphics::Commands::List) static ALLOCATOR_FUNCTIONS: Table<24> = {
    let mut f = ComObjects::d3d12_object(ComObjects::missing_table::<ALLOCATOR, 24>());
    f[0] = allocator_query as *const ();
    f[2] = allocator_release as *const ();
    f[7] = ComObjects::parent_device as *const ();
    f[8] = allocator_reset as *const ();
    f[9] = ComObjects::ignore as *const ();
    Table(f)
};

pub(in crate::Graphics::Commands::List) extern "system" fn set_pipeline(
    this: This,
    pipeline: This,
) {
    let _zone = crate::Profiling::zone_fine!("list: set pipeline");
    crate::Graphics::Pipeline::bound(pipeline);
    with_state(this, |_, state| state.set_pipeline(pipeline));
}

pub(in crate::Graphics::Commands::List) extern "system" fn sync_cache(
    this: This,
    flags: u32,
    control: u32,
    _address: u64,
    _size: u64,
) {
    let _ = (this, flags, control);
}

pub(in crate::Graphics::Commands::List) extern "system" fn sync_wait(
    this: This,
    flags: u32,
    control: u32,
    _address: u64,
    _size: u64,
) {
    if !this.is_null() {
        // SAFETY: title passes one of our command lists.
        unsafe { &*this.cast::<List>() }.syncs.fetch_add(1, Relaxed);
    }
    if let Some(list) = host_list(this) {
        crate::Graphics::Barriers::sync_wait(list);
    }
    let _ = (this, flags, control);
}

pub(in crate::Graphics::Commands::List) extern "system" fn reset_x(
    this: This,
    allocator: This,
    pipeline: This,
    _flags: u32,
) -> HRESULT {
    reset(this, allocator, pipeline)
}

pub(in crate::Graphics::Commands::List) extern "system" fn allocate_upload(
    this: This,
    size: u32,
    alignment: u32,
) -> *mut u8 {
    let _zone = crate::Profiling::zone_fine!("list: allocate upload");

    let (size, align) = (u64::from(size), (alignment as usize).max(16));
    let Some(len) = usize::try_from(size)
        .ok()
        .and_then(|s| s.checked_add(align))
    else {
        return std::ptr::null_mut();
    };
    if this.is_null() || !align.is_power_of_two() {
        return std::ptr::null_mut();
    }
    let mut block = vec![0u8; len];
    let start = block.as_mut_ptr();
    // SAFETY: offset is `< align`, so `size` bytes fit within `len`.
    let at = unsafe { start.add(start.align_offset(align)) };
    // SAFETY: title passes one of our command lists.
    let uploads = unsafe { &(*this.cast::<List>()).uploads };
    uploads
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(block);
    with_state(this, |_, s| s.upload_block(at as u64, size));
    at
}

pub(in crate::Graphics::Commands::List) extern "system" fn ignored_state(_: This) {}

#[inline(always)]
pub(in crate::Graphics::Commands::List) fn count_draw() {
    crate::Graphics::FrameWaits::happened(crate::Graphics::FrameWaits::Then::Draw);
}

#[cold]
#[inline(never)]
fn log_indirect_dropped(
    signature: This,
    stride: u32,
    args: &[[u32; 4]],
    max: u32,
    address: Option<u64>,
    counted: bool,
) {
    INDIRECT.fetch_add(1, Relaxed);
    static SEEN: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let sig = signature as usize;
    if !seen.contains(&sig) {
        seen.push(sig);
        tracing::warn!(
            stride,
            ?args,
            max,
            address = ?address.map(|a| format!("{a:#x}")),
            counted,
            "indirect execution: dropped (said once per signature)"
        );
    }
}

pub(in crate::Graphics::Commands::List) extern "system" fn execute_indirect(
    this: This,
    signature: This,
    max: u32,
    arguments: This,
    offset: u64,
    count: This,
    count_offset: u64,
) {
    let _zone = crate::Profiling::zone_fine!("list: ExecuteIndirect");
    count_draw();
    let Some((stride, args)) = crate::Graphics::Signature::layout(signature) else {
        return;
    };
    let address =
        crate::Graphics::Resource::buffer_bytes(arguments).map(|(p, _)| p as u64 + offset);
    let counter =
        crate::Graphics::Resource::buffer_bytes(count).map(|(p, _)| p as u64 + count_offset);
    let mut ran = false;
    if let ([[kind, ..]], Some(address)) = (args, address)
        && (count.is_null() || counter.is_some())
    {
        const DISPATCH: u32 = 2;
        const DISPATCH_SINGLE: u32 = 105;
        let kind = if *kind == DISPATCH_SINGLE {
            DISPATCH
        } else {
            *kind
        };
        with_state(this, |list, s| {
            ran = s.execute_indirect(list, (kind, stride, max), address, counter);
            if kind != DISPATCH {
                s.queried(list, ran);
            }
        });
    }
    if !ran {
        log_indirect_dropped(signature, stride, args, max, address, !count.is_null());
    }
}

#[inline(always)]
pub(crate) fn take_indirect() -> u64 {
    INDIRECT.swap(0, Relaxed)
}

pub(in crate::Graphics::Commands::List) static INDIRECT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[inline(always)]
pub(in crate::Graphics::Commands::List) fn count_dispatch() {}

#[allow(dead_code)]
pub(in crate::Graphics::Commands::List) static DRAWS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[allow(dead_code)]
pub(in crate::Graphics::Commands::List) static DISPATCHES: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[derive(Clone, Copy, Debug)]
pub(crate) struct ValueWait {
    pub(in crate::Graphics::Commands::List) address: u64,
    pub(in crate::Graphics::Commands::List) comparison: u32,
    pub(in crate::Graphics::Commands::List) reference: u64,
    pub(in crate::Graphics::Commands::List) mask: u64,
    pub(in crate::Graphics::Commands::List) wide: bool,
}

impl ValueWait {
    #[inline(always)]
    pub(crate) fn met(&self) -> bool {
        self.holds()
    }

    #[inline]
    pub(in crate::Graphics::Commands::List) fn holds(&self) -> bool {
        let bytes = if self.wide { 8 } else { 4 };
        if self.address == 0 {
            return true;
        }
        let mut raw = [0u8; 8];
        if !crate::Graphics::Host::read_into(self.address as *const u8, &mut raw[..bytes]) {
            return true;
        }
        self.holds_for(u64::from_le_bytes(raw))
    }

    #[inline]
    pub(crate) fn now(&self) -> Option<u64> {
        let bytes = if self.wide { 8 } else { 4 };
        let mut raw = [0u8; 8];
        (self.address != 0
            && crate::Graphics::Host::read_into(self.address as *const u8, &mut raw[..bytes]))
        .then(|| u64::from_le_bytes(raw))
    }

    #[inline(always)]
    pub(crate) fn place(&self) -> (usize, usize) {
        (self.address as usize, if self.wide { 8 } else { 4 })
    }

    #[inline(always)]
    pub(crate) fn holds_for(&self, value: u64) -> bool {
        let (value, reference) = if self.wide {
            (value & self.mask, self.reference)
        } else {
            let mask = self.mask & 0xFFFF_FFFF;
            ((value & 0xFFFF_FFFF) & mask, self.reference & 0xFFFF_FFFF)
        };
        match self.comparison {
            1 => false,
            2 => value < reference,
            3 => value == reference,
            4 => value <= reference,
            5 => value > reference,
            6 => value != reference,
            7 => value >= reference,
            _ => true,
        }
    }
}

#[cold]
#[inline(never)]
fn log_wait_value(wait: &ValueWait) {
    static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if SEEN.load(Relaxed) < 12 && SEEN.fetch_add(1, Relaxed) < 12 {
        tracing::debug!(
            address = format_args!("{:#x}", wait.address),
            comparison = wait.comparison,
            reference = wait.reference,
            mask = format_args!("{:#x}", wait.mask),
            wide = wait.wide,
            met = wait.met(),
            "command lists: a list waits for a memory value"
        );
    }
}

#[inline]
pub(in crate::Graphics::Commands::List) fn wait_for(
    this: This,
    address: u64,
    comparison: u32,
    reference: u64,
    mask: u64,
    wide: bool,
) {
    let _zone = crate::Profiling::zone_fine!("list: wait for a memory value");
    let wait = ValueWait {
        address,
        comparison,
        reference,
        mask,
        wide,
    };
    log_wait_value(&wait);
    cut(this, wait);
}

pub(in crate::Graphics::Commands::List) extern "system" fn wait_value(
    this: This,
    address: u64,
    comparison: u32,
    reference: u32,
    mask: u32,
    _flags: u32,
) {
    wait_for(
        this,
        address,
        comparison,
        u64::from(reference),
        u64::from(mask),
        false,
    );
}

pub(in crate::Graphics::Commands::List) extern "system" fn wait_value64(
    this: This,
    address: u64,
    comparison: u32,
    reference: u64,
) {
    wait_for(this, address, comparison, reference, u64::MAX, true);
}

pub(in crate::Graphics::Commands::List) extern "system" fn barrier_groups(
    this: This,
    count: u32,
    groups: *const u8,
) {
    let _zone = crate::Profiling::zone_fine!("list: barrier groups");
    if count > 0
        && let Some(list) = host_list(this)
    {
        let _orders = crate::Graphics::Barriers::title_groups(list, count, groups);
    }
}

pub(in crate::Graphics::Commands::List) extern "system" fn write32(
    this: This,
    address: u64,
    value: u32,
    _flush: u32,
    _flags: u32,
) {
    crate::Graphics::Queues::write(crate::Graphics::Queues::WRITE_VALUE32);
    value_written(this, address, u64::from(value));
    write_value(this, address, Written::Value(u64::from(value)), 4);
}

pub(in crate::Graphics::Commands::List) extern "system" fn write64(
    this: This,
    address: u64,
    value: u64,
    _flush: u32,
    flags: u32,
) {
    const GPU_TIMESTAMP: u32 = 1;
    const SYSTEM_TIMESTAMP: u32 = 2;
    let what = match flags {
        GPU_TIMESTAMP => Written::GpuTimestamp,
        SYSTEM_TIMESTAMP => Written::SystemTimestamp,
        _ => Written::Value(value),
    };
    crate::Graphics::Queues::write(match what {
        Written::GpuTimestamp => crate::Graphics::Queues::WRITE_GPU_CLOCK,
        Written::SystemTimestamp => crate::Graphics::Queues::WRITE_SYSTEM_CLOCK,
        _ => crate::Graphics::Queues::WRITE_VALUE64,
    });
    if let Written::Value(value) = what {
        value_written(this, address, value);
        write_value(this, address, what, 8);
    } else {
        defer_write(this, address, what, 8);
    }
}

#[inline]
pub(in crate::Graphics::Commands::List) fn write_value(
    this: This,
    address: u64,
    what: Written,
    bytes: usize,
) {
    if address != 0
        && crate::Graphics::Host::late()
        && host_list(this).is_some()
        && waited(address, bytes)
    {
        crate::Graphics::Queues::write(crate::Graphics::Queues::WRITE_WAITED);
        end_at_write(this, address, what, bytes);
        return;
    }
    defer_write(this, address, what, bytes);
}

#[inline(always)]
pub(in crate::Graphics::Commands::List) fn value_written(this: This, address: u64, value: u64) {
    let _zone = crate::Profiling::zone_fine!("list: write a value");
    let _ = (this, address, value);
}

#[inline]
pub(in crate::Graphics::Commands::List) fn defer_write(
    this: This,
    address: u64,
    what: Written,
    bytes: usize,
) {
    if address == 0 {
        return;
    }
    if let Some(list) = host_list(this) {
        defer_write_on(list, address, what, bytes);
        return;
    }
    what.write(address as *mut u8, bytes);
}

#[inline]
pub(in crate::Graphics::Commands::List) fn defer_write_on(
    list: &crate::Graphics::Host::HostList,
    address: u64,
    what: Written,
    bytes: usize,
) {
    if crate::Graphics::Pieces::holds(address, bytes as u64) {
        crate::Graphics::Pieces::refused(
            crate::Graphics::Pieces::Refused::ListWrite,
            address,
            bytes as u64,
        );
        return;
    }

    crate::Graphics::BufferObjects::destination(address as usize, bytes);

    if crate::Graphics::Regions::touches_owned(address as usize, bytes) {
        crate::Graphics::Regions::refused(
            crate::Graphics::Regions::Refused::Write,
            address as usize,
            bytes,
        );
    }
    list.defer_write(address as *mut u8, what, bytes);
}

pub(in crate::Graphics::Commands::List) const METHODS: [(usize, *const ()); 52] = [
    (0, list_query as *const ()),
    (2, list_release as *const ()),
    (7, ComObjects::parent_device as *const ()),
    (8, list_type as *const ()),
    (9, close as *const ()),
    (10, reset as *const ()),
    (12, State::draw as *const ()),
    (13, State::draw_indexed as *const ()),
    (14, State::dispatch as *const ()),
    (15, copy_buffer_region as *const ()),
    (16, copy_texture_region as *const ()),
    (17, copy_resource as *const ()),
    (19, resolve as *const ()),
    (20, State::topology as *const ()),
    (21, State::viewports as *const ()),
    (22, State::scissors as *const ()),
    (23, State::blend_factor as *const ()),
    (24, State::stencil_ref as *const ()),
    (25, set_pipeline as *const ()),
    (26, barrier as *const ()),
    (32, State::heaps as *const ()),
    (33, ignored_state as *const ()),
    (34, ignored_state as *const ()),
    (35, State::compute_table as *const ()),
    (36, State::graphics_table as *const ()),
    (37, State::compute_constant as *const ()),
    (38, State::graphics_constant as *const ()),
    (39, State::compute_constants as *const ()),
    (40, State::graphics_constants as *const ()),
    (41, State::compute_view as *const ()),
    (42, State::graphics_view as *const ()),
    (43, State::compute_srv as *const ()),
    (44, State::graphics_srv as *const ()),
    (45, State::compute_uav as *const ()),
    (46, State::graphics_uav as *const ()),
    (47, State::index_buffer as *const ()),
    (48, State::vertex_buffers as *const ()),
    (50, State::targets as *const ()),
    (51, clear_dsv as *const ()),
    (52, clear_rtv as *const ()),
    (59, execute_indirect as *const ()),
    (60, copy_memory as *const ()),
    (68, State::depth_bounds as *const ()),
    (69, write32 as *const ()),
    (70, write64 as *const ()),
    (71, wait_value as *const ()),
    (72, wait_value64 as *const ()),
    (73, ignored_state as *const ()),
    (83, copy_texture_region_x as *const ()),
    (84, copy_resource_x as *const ()),
    (124, ignored_state as *const ()),
    (127, State::dispatch_mesh as *const ()),
];

pub(in crate::Graphics::Commands::List) const MORE_METHODS: [(usize, *const ()); 9] = [
    (28, begin_query as *const ()),
    (29, end_query as *const ()),
    (30, resolve_queries as *const ()),
    (78, dispatch_x as *const ()),
    (98, State::dispatch_mesh_x as *const ()),
    (99, driver_hint as *const ()),
    (129, sync_cache as *const ()),
    (130, sync_wait as *const ()),
    (137, reset_x as *const ()),
];

pub(in crate::Graphics::Commands::List) const fn newer_slot(slot: usize) -> usize {
    if slot >= 59 { slot + 2 } else { slot }
}

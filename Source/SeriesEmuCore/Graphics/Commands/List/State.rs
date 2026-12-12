use super::{This, with_state};
use crate::Graphics::Draw::{IndexView, VertexView};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

fn items<'a, T>(items: *const T, count: u32) -> &'a [T] {
    if items.is_null() || count == 0 {
        return &[];
    }
    // SAFETY: the title passes `count` items.
    unsafe { std::slice::from_raw_parts(items, count as usize) }
}

pub(super) extern "system" fn topology(this: This, topology: u32) {
    with_state(this, |list, s| s.set_topology(list, topology));
}
pub(super) extern "system" fn viewports(
    this: This,
    count: u32,
    viewports: *const D3D12_VIEWPORT,
) {
    with_state(this, |list, s| {
        s.set_viewports(list, items(viewports, count))
    });
}
pub(super) extern "system" fn scissors(this: This, count: u32, rects: *const RECT) {
    with_state(this, |list, s| s.set_scissors(list, items(rects, count)));
}
pub(super) extern "system" fn blend_factor(this: This, factor: *const [f32; 4]) {
    with_state(this, |list, s| {
        // SAFETY: the title passes four floats or null.
        s.set_blend_factor(list, unsafe { factor.as_ref() })
    });
}
pub(super) extern "system" fn stencil_ref(this: This, reference: u32) {
    with_state(this, |list, s| s.set_stencil_ref(list, reference));
}
pub(super) extern "system" fn depth_bounds(this: This, min: f32, max: f32) {
    with_state(this, |list, s| s.set_depth_bounds(list, min, max));
}
pub(super) extern "system" fn quad_mask(this: This, mask: u64) {
    with_state(this, |_, s| s.set_quad_mask(mask));
}
pub(super) extern "system" fn heaps(this: This, count: u32, heaps: *const This) {
    with_state(this, |_, s| s.set_heaps(items(heaps, count)));
}
pub(super) extern "system" fn compute_table(this: This, slot: u32, handle: u64) {
    let _zone = crate::Profiling::zone_fine!("list: table");
    with_state(this, |_, s| s.set_table(true, slot, handle));
}
pub(super) extern "system" fn graphics_table(this: This, slot: u32, handle: u64) {
    let _zone = crate::Profiling::zone_fine!("list: table");
    with_state(this, |_, s| s.set_table(false, slot, handle));
}
pub(super) extern "system" fn compute_constant(this: This, slot: u32, value: u32, offset: u32) {
    with_state(this, |_, s| s.set_constants(true, slot, &[value], offset));
}
pub(super) extern "system" fn graphics_constant(
    this: This,
    slot: u32,
    value: u32,
    offset: u32,
) {
    with_state(this, |_, s| s.set_constants(false, slot, &[value], offset));
}
pub(super) extern "system" fn compute_constants(
    this: This,
    slot: u32,
    count: u32,
    values: *const u32,
    offset: u32,
) {
    let _zone = crate::Profiling::zone_fine!("list: constants");
    with_state(this, |_, s| {
        s.set_constants(true, slot, items(values, count), offset)
    });
}
pub(super) extern "system" fn graphics_constants(
    this: This,
    slot: u32,
    count: u32,
    values: *const u32,
    offset: u32,
) {
    let _zone = crate::Profiling::zone_fine!("list: constants");
    with_state(this, |_, s| {
        s.set_constants(false, slot, items(values, count), offset)
    });
}

pub(super) extern "system" fn compute_view(this: This, slot: u32, address: u64) {
    let _zone = crate::Profiling::zone_fine!("list: root view");
    with_state(this, |_, s| s.set_view(true, slot, address, 0));
}
pub(super) extern "system" fn graphics_view(this: This, slot: u32, address: u64) {
    let _zone = crate::Profiling::zone_fine!("list: root view");
    with_state(this, |_, s| s.set_view(false, slot, address, 0));
}

fn root_size(compute: bool, uav: bool, slot: u32, address: u64) -> u64 {
    let size = crate::Graphics::RootSize::bound(compute, uav, slot, address);
    size.unwrap_or(0)
}

pub(super) extern "system" fn compute_srv(this: This, slot: u32, address: u64) {
    let _zone = crate::Profiling::zone_fine!("list: root view");
    let size = root_size(true, false, slot, address);
    with_state(this, |_, s| s.set_view(true, slot, address, size));
}
pub(super) extern "system" fn graphics_srv(this: This, slot: u32, address: u64) {
    let _zone = crate::Profiling::zone_fine!("list: root view");
    let size = root_size(false, false, slot, address);
    with_state(this, |_, s| s.set_view(false, slot, address, size));
}
pub(super) extern "system" fn compute_uav(this: This, slot: u32, address: u64) {
    let _zone = crate::Profiling::zone_fine!("list: root view");
    let size = root_size(true, true, slot, address);
    with_state(this, |_, s| s.set_view(true, slot, address, size));
}
pub(super) extern "system" fn graphics_uav(this: This, slot: u32, address: u64) {
    let _zone = crate::Profiling::zone_fine!("list: root view");
    let size = root_size(false, true, slot, address);
    with_state(this, |_, s| s.set_view(false, slot, address, size));
}
pub(super) extern "system" fn index_buffer(this: This, view: *const IndexView) {
    let _zone = crate::Profiling::zone_fine!("list: index buffer");
    // SAFETY: the title passes a view or null.
    with_state(this, |_, s| s.set_index_buffer(unsafe { view.as_ref() }));
}
pub(super) extern "system" fn vertex_buffers(
    this: This,
    start: u32,
    count: u32,
    views: *const VertexView,
) {
    let _zone = crate::Profiling::zone_fine!("list: vertex buffers");
    with_state(this, |_, s| {
        if views.is_null() {
            s.clear_vertex_buffers(start, count);
        } else {
            s.set_vertex_buffers(start, items(views, count));
        }
    });
}

pub(super) extern "system" fn targets(
    this: This,
    count: u32,
    handles: *const u64,
    one_range: i32,
    depth: *const u64,
) {
    let _zone = crate::Profiling::zone_fine!("list: targets");

    let mut fixed = [0u64; 8];
    let more: Vec<u64>;
    let handles: &[u64] = if one_range != 0 && !handles.is_null() {
        // SAFETY: the title passes the first handle.
        let first = unsafe { *handles };
        match fixed.get_mut(..count as usize) {
            Some(fixed) => {
                for (i, h) in fixed.iter_mut().enumerate() {
                    *h = first + 128 * i as u64;
                }
                fixed
            }
            None => {
                more = (0..u64::from(count)).map(|i| first + 128 * i).collect();
                &more
            }
        }
    } else {
        let given = items(handles, count);
        match fixed.get_mut(..given.len()) {
            Some(fixed) => {
                fixed.copy_from_slice(given);
                fixed
            }
            None => {
                more = given.to_vec();
                &more
            }
        }
    };
    // SAFETY: the title passes a handle or null.
    let depth = unsafe { depth.as_ref() }.copied().unwrap_or(0);
    with_state(this, |list, s| s.set_targets(list, &handles, depth));
}
pub(super) extern "system" fn draw(
    this: This,
    vertices: u32,
    instances: u32,
    first: u32,
    first_instance: u32,
) {
    let _zone = crate::Profiling::zone_fine!("list: draw");
    super::count_draw();
    let at = crate::Graphics::CpuCost::started();
    with_state(this, |list, s| {
        s.draw(list, vertices, instances, first, first_instance)
    });
    crate::Graphics::CpuCost::ended(crate::Graphics::CpuCost::DRAW, at);
}
pub(super) extern "system" fn dispatch(this: This, x: u32, y: u32, z: u32) {
    let _zone = crate::Profiling::zone_fine!("list: dispatch");
    super::count_dispatch();
    let at = crate::Graphics::CpuCost::started();
    with_state(this, |list, s| s.dispatch(list, x, y, z, false));
    crate::Graphics::CpuCost::ended(crate::Graphics::CpuCost::DISPATCH, at);
}

pub(super) fn dispatch_x(this: This, x: u32, y: u32, z: u32, threads: bool) {
    super::count_dispatch();
    with_state(this, |list, s| s.dispatch(list, x, y, z, threads));
}

pub(super) extern "system" fn dispatch_mesh(this: This, x: u32, y: u32, z: u32) {
    let _zone = crate::Profiling::zone_fine!("list: mesh dispatch");
    super::count_draw();
    if y * z != 1 {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                x,
                y,
                z,
                "mesh dispatches: one with y or z groups; only x is run (said once)"
            )
        });
    }
    with_state(this, |list, s| s.dispatch_mesh(list, x));
}

pub(super) extern "system" fn dispatch_mesh_x(
    this: This,
    x: u32,
    _flags: u64,
    indirect: u64,
    _payload: u64,
) {
    let _zone = crate::Profiling::zone_fine!("list: mesh dispatch");
    super::count_draw();
    if indirect != 0 {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!("mesh dispatches: an indirect one dropped (said once)")
        });
        return;
    }
    with_state(this, |list, s| s.dispatch_mesh(list, x));
}
pub(super) extern "system" fn draw_indexed(
    this: This,
    indices: u32,
    instances: u32,
    first: u32,
    base: i32,
    first_instance: u32,
) {
    let _zone = crate::Profiling::zone_fine!("list: draw");
    super::count_draw();
    with_state(this, |list, s| {
        s.draw_indexed(list, indices, instances, first, base, first_instance)
    });
}

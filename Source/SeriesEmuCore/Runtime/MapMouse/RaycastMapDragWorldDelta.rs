use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MapPad {
    pub a: bool,
    pub b: bool,
    pub x: bool,
    pub left_shoulder: bool,
    pub right_shoulder: bool,
    pub left_trigger: bool,
    pub right_trigger: bool,
}

pub(in crate::Runtime::MapMouse) const PREFERRED: usize = 0x1_4000_0000;

pub(in crate::Runtime::MapMouse) const MAP_MGR: usize = 0x074f_c260;

pub(in crate::Runtime::MapMouse) const MAP_INPUT_HANDLER_VTABLE: usize = 0x061b_ae50;

pub(in crate::Runtime::MapMouse) const MAP_UPDATE_ENTRY: usize = 0x0232_2ea0;

pub(in crate::Runtime::MapMouse) const MAP_UPDATE_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];

pub(in crate::Runtime::MapMouse) const MAP_BIND_INPUT: usize = 0x0232_3df0;

pub(in crate::Runtime::MapMouse) const MAP_BIND_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40];

pub(in crate::Runtime::MapMouse) const MAP_UNBIND_INPUT: usize = 0x0232_2a20;

pub(in crate::Runtime::MapMouse) const MAP_UNBIND_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x20];

pub(in crate::Runtime::MapMouse) const MAP_UNBIND_CHECK: [u8; 10] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x83, 0x79, 0x48, 0x00];

pub(in crate::Runtime::MapMouse) const MAP_DTOR_ENTRY: usize = 0x0232_2dc0;

pub(in crate::Runtime::MapMouse) const MAP_DTOR_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];

pub(in crate::Runtime::MapMouse) const MAP_GET_CAM_SITE: usize = 0x0232_2ec3;

pub(in crate::Runtime::MapMouse) const MAP_GET_CAM_TARGET: usize = 0x0232_4020;

pub(in crate::Runtime::MapMouse) const MAP_CENTER_CURSOR_SITE: usize = 0x0232_3392;

pub(in crate::Runtime::MapMouse) const MAP_ADD_TARGET_DELTA: usize = 0x022d_aac0;

pub(in crate::Runtime::MapMouse) const MAP_ADD_TARGET_DELTA_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x60];

pub(in crate::Runtime::MapMouse) const MAP_ZOOM_STEP_PIVOT: usize = 0x022d_af20;

pub(in crate::Runtime::MapMouse) const MAP_ZOOM_STEP_PIVOT_PROLOGUE: [u8; 12] = [
    0x48, 0x83, 0xec, 0x28, 0x48, 0x83, 0xb9, 0xc0, 0x01, 0x00, 0x00, 0x00,
];

pub(in crate::Runtime::MapMouse) const MAP_SCREEN_NORM_TO_WORLD: usize = 0x022d_a8c0;

pub(in crate::Runtime::MapMouse) const MAP_SCREEN_NORM_TO_WORLD_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x30, 0x48, 0x89, 0xce];

pub(in crate::Runtime::MapMouse) const MAP_SET_INTERIOR_MODE: usize = 0x022d_a980;

pub(in crate::Runtime::MapMouse) const MAP_SET_INTERIOR_MODE_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48];

pub(in crate::Runtime::MapMouse) const MAP_ON_DRAG_POST: usize = 0x022c_9be0;

pub(in crate::Runtime::MapMouse) const MAP_ON_DRAG_POST_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x40, 0xc4, 0xe2, 0x79];

pub(in crate::Runtime::MapMouse) const MAP_SET_CURSOR_NORM: usize = 0x0232_46d0;

pub(in crate::Runtime::MapMouse) const MAP_SET_CURSOR_NORM_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x50, 0xc5];

pub(in crate::Runtime::MapMouse) const MAP_INIT_CURSOR: usize = 0x0232_4060;

pub(in crate::Runtime::MapMouse) const MAP_INIT_CURSOR_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x48, 0x48, 0x89];

pub(in crate::Runtime::MapMouse) const MAP_SET_CURSOR_ACTIVE: usize = 0x0232_40c0;

pub(in crate::Runtime::MapMouse) const MAP_SET_CURSOR_ACTIVE_PROLOGUE: [u8; 8] = [0x48, 0x81, 0xc1, 0x59, 0x01, 0x00, 0x00, 0x45];

pub(in crate::Runtime::MapMouse) const MAP_MARK_PANNED: usize = 0x0232_4120;

pub(in crate::Runtime::MapMouse) const MAP_MARK_PANNED_PROLOGUE: [u8; 8] = [0x38, 0x91, 0x5b, 0x01, 0x00, 0x00, 0x75, 0x01];

pub(in crate::Runtime::MapMouse) const MAP_MGR_RESET_IDLE: usize = 0x022d_dfc0;

pub(in crate::Runtime::MapMouse) const MAP_MGR_RESET_IDLE_PROLOGUE: [u8; 8] = [0xc7, 0x81, 0xb8, 0x04, 0x00, 0x00, 0x00, 0x00];

pub(in crate::Runtime::MapMouse) const MAP_UPDATE_STALE_US: u64 = 250_000;

pub(in crate::Runtime::MapMouse) const DEFAULT_MAP_DRAG_SENS: f32 = 2.5;

pub(in crate::Runtime::MapMouse) const MIN_MAP_DRAG_SENS: f32 = 0.05;

pub(in crate::Runtime::MapMouse) const MAX_MAP_DRAG_SENS: f32 = 50.0;

pub(in crate::Runtime::MapMouse) const MAP_DRAG_THRESHOLD_SQ: i32 = 16;

pub(in crate::Runtime::MapMouse) const PULSE_MIN_US: u64 = 60_000;

pub(in crate::Runtime::MapMouse) const PULSE_MIN_POLLS: u32 = 2;

pub(in crate::Runtime::MapMouse) const PULSE_MAX_US: u64 = 150_000;

pub(in crate::Runtime::MapMouse) static ON: LazyLock<bool> = LazyLock::new(|| {
    crate::Runtime::Modules::GameInput::Mouse::mnk_enabled()
        && !false
});

pub(in crate::Runtime::MapMouse) static WHEEL_INVERT: LazyLock<bool> =
    LazyLock::new(|| false);

pub(in crate::Runtime::MapMouse) static DRAG_INVERT: LazyLock<bool> =
    LazyLock::new(|| false);

pub(in crate::Runtime::MapMouse) static DRAG_SENS: LazyLock<f32> = LazyLock::new(|| {
    None::<String>
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(DEFAULT_MAP_DRAG_SENS)
        .clamp(MIN_MAP_DRAG_SENS, MAX_MAP_DRAG_SENS)
});

pub(in crate::Runtime::MapMouse) static BASE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Runtime::MapMouse) static MAP_CAM_AFTER: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Runtime::MapMouse) static LIVE_MAP_HANDLER: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Runtime::MapMouse) static LIVE_MAP_CAM: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Runtime::MapMouse) static LAST_MAP_UPDATE_US: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::MapMouse) static ZOOM_OK: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::MapMouse) static HELPERS_OK: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::MapMouse) static RAYCAST_OK: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::MapMouse) static LOGGED_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::MapMouse) static LOGGED_DRAG: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::MapMouse) static LOGGED_ZOOM: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::MapMouse) static CURSOR_NX: AtomicU32 = AtomicU32::new(0x3f00_0000);

pub(in crate::Runtime::MapMouse) static CURSOR_NY: AtomicU32 = AtomicU32::new(0x3f00_0000);

pub(in crate::Runtime::MapMouse) static CURSOR_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::MapMouse) static WHEEL_DELTA: AtomicI32 = AtomicI32::new(0);

pub(in crate::Runtime::MapMouse) static DRAG_STEP: Mutex<Option<DragStep>> = Mutex::new(None);

pub(in crate::Runtime::MapMouse) static UI: Mutex<Ui> = Mutex::new(Ui::new());

pub(in crate::Runtime::MapMouse) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Runtime::MapMouse) fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as u64
}

pub(in crate::Runtime::MapMouse) fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

pub(in crate::Runtime::MapMouse) fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

pub(in crate::Runtime::MapMouse) fn bytes_match(base: usize, rva: usize, expected: &[u8]) -> bool {
    if rva.saturating_add(expected.len()) > image_size(base) {
        return false;
    }
    // SAFETY: inside the mapped image, whose headers gave its size.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
pub(in crate::Runtime::MapMouse) struct AlignedVec4(pub(in crate::Runtime::MapMouse) [f32; 4]);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::Runtime::MapMouse) struct DragStep {
    pub(in crate::Runtime::MapMouse) prev_norm: [f32; 2],
    pub(in crate::Runtime::MapMouse) cur_norm: [f32; 2],
    pub(in crate::Runtime::MapMouse) dx_px: i32,
    pub(in crate::Runtime::MapMouse) dy_px: i32,
}

pub(in crate::Runtime::MapMouse) fn cursor_norm() -> [f32; 2] {
    [
        f32::from_bits(CURSOR_NX.load(Ordering::Relaxed)),
        f32::from_bits(CURSOR_NY.load(Ordering::Relaxed)),
    ]
}

pub(in crate::Runtime::MapMouse) unsafe fn widget_from_holder(holder: u64) -> Option<u64> {
    if !ptr_ok(holder) {
        return None;
    }
    // SAFETY: a validated widget holder (`0x14530dc70` reads `+0x10`).
    let w = unsafe { ((holder + 0x10) as *const u64).read_unaligned() };
    ptr_ok(w).then_some(w)
}

pub(in crate::Runtime::MapMouse) unsafe fn is_widget_visible(w: u64) -> bool {
    if !ptr_ok(w) {
        return false;
    }
    // SAFETY: a validated `fwuiWidget*`: vtable pointer and visibility bytes

    unsafe {
        let vtbl = (w as *const u64).read_unaligned();
        if !ptr_ok(vtbl) {
            return false;
        }
        let flags = ((w + 0x148) as *const u32).read_unaligned();
        (flags & 0x400) == 0
            && ((w + 0x153) as *const u8).read() == 1
            && ((w + 0x155) as *const u8).read() == 1
    }
}

pub(in crate::Runtime::MapMouse) unsafe fn is_map_handler_bound(base: usize, handler: u64) -> bool {
    if base == 0 || !ptr_ok(handler) {
        return false;
    }
    // SAFETY: pointer-validated; vtable `0x1461bae50`, the root behaviour's

    unsafe {
        if (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64 {
            return false;
        }
        if ((handler + 0x3c) as *const u8).read() == 0 {
            return false;
        }
        ptr_ok(((handler + 0x48) as *const u64).read_unaligned())
    }
}

pub(in crate::Runtime::MapMouse) unsafe fn is_map_active_at(
    base: usize,
    handler: u64,
    map_cam_override: u64,
    recent_update: bool,
) -> bool {
    // SAFETY: the caller's base; pointers validated before each read.
    if !recent_update || !unsafe { is_map_handler_bound(base, handler) } {
        return false;
    }
    // SAFETY: `handler` was validated above, the `MapCam` is checked as a

    unsafe {
        let map_cam = if ptr_ok(map_cam_override) && (map_cam_override & 0x0f) == 0 {
            map_cam_override
        } else {
            match widget_from_holder(((handler + 0x30) as *const u64).read_unaligned()) {
                Some(cam) => cam,
                None => return false,
            }
        };
        is_widget_visible(map_cam) && ptr_ok(((map_cam + 0x1c0) as *const u64).read_unaligned())
    }
}

pub fn is_map_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || crate::Runtime::Settings::is_open() {
        return false;
    }
    let handler = LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64;
    let map_cam = LIVE_MAP_CAM.load(Ordering::Acquire) as u64;
    let last = LAST_MAP_UPDATE_US.load(Ordering::Acquire);
    let recent = last != 0 && now_us().saturating_sub(last) <= MAP_UPDATE_STALE_US;
    // SAFETY: `BASE` is set only for the matching build.
    unsafe { is_map_active_at(base, handler, map_cam, recent) }
}

pub(in crate::Runtime::MapMouse) fn forget_map() {
    LIVE_MAP_HANDLER.store(0, Ordering::Release);
    LIVE_MAP_CAM.store(0, Ordering::Release);
    LAST_MAP_UPDATE_US.store(0, Ordering::Release);
    CURSOR_ACTIVE.store(false, Ordering::Relaxed);
}

pub(in crate::Runtime::MapMouse) unsafe extern "C" fn map_update_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(handler) {
        return;
    }
    // SAFETY: pointer-validated; vtable checked before the binding.
    unsafe {
        if (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64 {
            return;
        }
        if is_map_handler_bound(base, handler) {
            LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
            LAST_MAP_UPDATE_US.store(now_us(), Ordering::Release);
        } else if LIVE_MAP_HANDLER.load(Ordering::Relaxed) == handler as usize {
            forget_map();
        }
    }
}

pub(in crate::Runtime::MapMouse) unsafe extern "C" fn map_bind_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(handler) {
        return;
    }
    // SAFETY: pointer-validated; vtable and live binding checked.
    unsafe {
        if (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64
            || !is_map_handler_bound(base, handler)
        {
            return;
        }
        LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
        LAST_MAP_UPDATE_US.store(now_us(), Ordering::Release);
        if let Some(cam) = widget_from_holder(((handler + 0x30) as *const u64).read_unaligned())
            && (cam & 0x0f) == 0
        {
            LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
        }
    }
}

pub(in crate::Runtime::MapMouse) unsafe extern "C" fn map_unbind_or_dtor_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers.
    let handler = unsafe { (*regs).rcx as usize };
    if handler != 0 && LIVE_MAP_HANDLER.load(Ordering::Acquire) == handler {
        forget_map();
    }
}

pub(in crate::Runtime::MapMouse) unsafe extern "C" fn map_center_cursor_before(regs: *mut Regs) {
    if crate::Runtime::Settings::is_open() || !CURSOR_ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: `callhook`'s saved volatile registers at `call MAP_SET_CURSOR_NORM`.
    let regs = unsafe { &*regs };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(regs.rcx) || !ptr_ok(regs.rdx) {
        return;
    }
    let norm = cursor_norm();
    // SAFETY: `rdx` points to the call's `[f32; 4]` cursor buffer on the stack.
    unsafe {
        (regs.rdx as *mut [f32; 2]).write_unaligned(norm);
        if HELPERS_OK.load(Ordering::Relaxed) && ((regs.rcx + 0x159) as *const u8).read() == 0 {
            type SetCursorActiveFn = unsafe extern "C" fn(u64, u8);
            let set_active: SetCursorActiveFn = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            set_active(regs.rcx, 1);
        }
    }
}

pub(in crate::Runtime::MapMouse) unsafe extern "C" fn map_get_cam_before(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers and stack return slot.
    let regs = unsafe { &mut *regs };
    let after = MAP_CAM_AFTER.load(Ordering::Relaxed);
    if after == 0 {
        return;
    }
    MAP_CAM_CALLS.with(|c| c.borrow_mut().push(regs.ret));
    regs.ret = after as u64;
}

pub(in crate::Runtime::MapMouse) fn map_drag_world_delta(
    dx_px: i32,
    dy_px: i32,
    heading_deg: f32,
    zoom: f32,
    sens: f32,
    invert: bool,
) -> [f32; 2] {
    if dx_px == 0 && dy_px == 0 {
        return [0.0, 0.0];
    }
    let sign = if invert { -1.0 } else { 1.0 };
    let u = -(dx_px as f32) * sign;
    let v = (dy_px as f32) * sign;
    let safe_zoom = if zoom.is_finite() && zoom > 0.05 {
        zoom
    } else {
        1.0
    };
    let scale = sens / safe_zoom;
    let rad = if heading_deg.is_finite() {
        heading_deg.to_radians()
    } else {
        0.0
    };
    let (sin_h, cos_h) = rad.sin_cos();
    [
        (u * cos_h + v * sin_h) * scale,
        (v * cos_h - u * sin_h) * scale,
    ]
}

pub(in crate::Runtime::MapMouse) fn clamp_drag_ray_pair(prev_norm: [f32; 2], cur_norm: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let in_safe_viewport =
        |p: [f32; 2]| (0.02..=0.98).contains(&p[0]) && (0.12..=0.98).contains(&p[1]);
    if in_safe_viewport(prev_norm) && in_safe_viewport(cur_norm) {
        return (prev_norm, cur_norm);
    }
    let dnx = (cur_norm[0] - prev_norm[0]).clamp(-0.8, 0.8);
    let dny = (cur_norm[1] - prev_norm[1]).clamp(-0.7, 0.7);
    (
        [0.5 - 0.5 * dnx, 0.5 - 0.5 * dny],
        [0.5 + 0.5 * dnx, 0.5 + 0.5 * dny],
    )
}

pub(in crate::Runtime::MapMouse) unsafe fn raycast_map_drag_world_delta(
    base: usize,
    map_cam: u64,
    prev_norm: [f32; 2],
    cur_norm: [f32; 2],
    sens: f32,
    invert: bool,
) -> Option<[f32; 2]> {
    if !RAYCAST_OK.load(Ordering::Relaxed)
        || prev_norm == cur_norm
        || !prev_norm
            .iter()
            .chain(cur_norm.iter())
            .all(|v| v.is_finite())
    {
        return None;
    }
    // SAFETY: `map_cam` is a live `MapCam*`; the call's prologue matched at install.
    unsafe {
        let vp_ctx = ((map_cam + 0x1c0) as *const u64).read_unaligned();
        if !ptr_ok(vp_ctx) {
            return None;
        }
        let z_plane = ((map_cam + 0x308) as *const f32).read_unaligned();
        if !z_plane.is_finite() {
            return None;
        }
        type NormToWorldFn = unsafe extern "C" fn(u64, *const [f32; 4], f32, *mut [f32; 4]) -> u8;
        let to_world: NormToWorldFn = std::mem::transmute(base + MAP_SCREEN_NORM_TO_WORLD);
        let (safe_prev, safe_cur) = clamp_drag_ray_pair(prev_norm, cur_norm);
        let a = AlignedVec4([safe_prev[0], safe_prev[1], 0.0, 0.0]);
        let b = AlignedVec4([safe_cur[0], safe_cur[1], 0.0, 0.0]);
        let mut wa = AlignedVec4([f32::NAN; 4]);
        let mut wb = AlignedVec4([f32::NAN; 4]);
        if to_world(vp_ctx, &a.0, z_plane, &mut wa.0) == 0
            || to_world(vp_ctx, &b.0, z_plane, &mut wb.0) == 0
        {
            return None;
        }
        let sign = if invert { -1.0 } else { 1.0 };
        let user_mul = (sens / DEFAULT_MAP_DRAG_SENS) * sign;
        let dx = (wa.0[0] - wb.0[0]) * user_mul;
        let dy = (wa.0[1] - wb.0[1]) * user_mul;
        if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) || dx.hypot(dy) > 8_000.0
        {
            return None;
        }
        Some([dx, dy])
    }
}

pub(in crate::Runtime::MapMouse) unsafe fn ensure_map_cursor_ready(base: usize, handler: u64) {
    if !HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: a live handler on the map's thread; prologues matched at install.
    unsafe {
        if ((handler + 0x159) as *const u8).read() == 0 {
            type InitCursorFn = unsafe extern "C" fn(u64);
            type SetCursorActiveFn = unsafe extern "C" fn(u64, u8);
            let init_cursor: InitCursorFn = std::mem::transmute(base + MAP_INIT_CURSOR);
            let set_active: SetCursorActiveFn = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            init_cursor(handler);
            set_active(handler, 1);
        }
    }
}

pub(in crate::Runtime::MapMouse) unsafe fn cancel_map_pan_lerp(map_cam: u64) {
    // SAFETY: a live `MapCam*` on the map's thread.
    unsafe {
        if ((map_cam + 0x350) as *const u32).read_unaligned() != 0 {
            ((map_cam + 0x350) as *mut u32).write_unaligned(0);
            ((map_cam + 0x478) as *mut u32).write_unaligned(0);
        }
    }
}

pub(in crate::Runtime::MapMouse) unsafe fn notify_map_pan_or_zoom(base: usize, handler: u64) {
    if !HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: pointers validated before each call; prologues matched at install.
    unsafe {
        let map_mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
        if ptr_ok(map_mgr) {
            type ResetIdleFn = unsafe extern "C" fn(u64);
            let reset_idle: ResetIdleFn = std::mem::transmute(base + MAP_MGR_RESET_IDLE);
            reset_idle(map_mgr);
        }
        type MarkPannedFn = unsafe extern "C" fn(u64, u8);
        let mark_panned: MarkPannedFn = std::mem::transmute(base + MAP_MARK_PANNED);
        mark_panned(handler, 1);
    }
}

pub(in crate::Runtime::MapMouse) unsafe fn after_pan_or_zoom(base: usize, map_cam: u64, handler: u64) {
    if !HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: the caller's live `MapCam*` and handler; prologues matched at install.
    unsafe {
        ((map_cam + 0x48b) as *mut u8).write(2);
        type OnDragPostFn = unsafe extern "C" fn(u64);
        let on_drag_post: OnDragPostFn = std::mem::transmute(base + MAP_ON_DRAG_POST);
        on_drag_post(map_cam);
        notify_map_pan_or_zoom(base, handler);
    }
}

pub(in crate::Runtime::MapMouse) fn take_map_inputs() -> (Option<DragStep>, i32) {
    (
        lock(&DRAG_STEP).take(),
        WHEEL_DELTA.swap(0, Ordering::AcqRel),
    )
}

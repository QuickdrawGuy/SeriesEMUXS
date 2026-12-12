use super::*;

pub(in crate::Runtime::MapMouse) unsafe extern "C" fn map_cam_returned(rax: u64, slot: *mut u64) {
    let Some(ret) = MAP_CAM_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: `after_code`'s return-address slot on the stack.
    unsafe { *slot = ret };

    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(rax) || (rax & 0x0f) != 0 {
        let _ = take_map_inputs();
        return;
    }
    LIVE_MAP_CAM.store(rax as usize, Ordering::Release);
    let handler = LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64;
    // SAFETY: both pointer-validated before the map's state is read.
    if !unsafe { is_map_active_at(base, handler, rax, true) } {
        let _ = take_map_inputs();
        return;
    }
    LAST_MAP_UPDATE_US.store(now_us(), Ordering::Release);
    if !LOGGED_ACTIVE.swap(true, Ordering::Relaxed) {
        tracing::info!(
            "mouse and keyboard: the world map is open (mouse cursor, click, drag and wheel on it)"
        );
    }

    // SAFETY: `rax` is a validated live `MapCam*`.
    if unsafe { ((rax + 0x450) as *const u32).read_unaligned() } != 0 {
        return;
    }
    let (drag_step, wheel_delta) = take_map_inputs();
    let mouse_cursor = CURSOR_ACTIVE.load(Ordering::Relaxed);
    if !mouse_cursor && drag_step.is_none() && wheel_delta == 0 {
        return;
    }

    let _ = std::panic::catch_unwind(|| {
        // SAFETY: `handler` and `rax` are validated this frame, and every

        unsafe {
            if HELPERS_OK.load(Ordering::Relaxed) && mouse_cursor {
                ensure_map_cursor_ready(base, handler);

                ((rax + 0x48b) as *mut u8).write(2);
                let norm = cursor_norm();
                type SetCursorNormFn = unsafe extern "C" fn(u64, *const [f32; 2]);
                type SetCursorActiveFn = unsafe extern "C" fn(u64, u8);
                let set_norm: SetCursorNormFn = std::mem::transmute(base + MAP_SET_CURSOR_NORM);
                let set_active: SetCursorActiveFn =
                    std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                set_norm(handler, &norm);
                set_active(handler, 1);
            }

            if let Some(drag) = drag_step {
                ensure_map_cursor_ready(base, handler);
                cancel_map_pan_lerp(rax);
                let (sens, invert) = (*DRAG_SENS, *DRAG_INVERT);
                let world = raycast_map_drag_world_delta(
                    base,
                    rax,
                    drag.prev_norm,
                    drag.cur_norm,
                    sens,
                    invert,
                )
                .unwrap_or_else(|| {
                    let heading = ((rax + 0x238) as *const f32).read_unaligned();
                    let zoom = ((rax + 0x314) as *const f32).read_unaligned();
                    map_drag_world_delta(drag.dx_px, drag.dy_px, heading, zoom, sens, invert)
                });
                if world[0].is_finite()
                    && world[1].is_finite()
                    && (world[0] != 0.0 || world[1] != 0.0)
                {
                    let delta = AlignedVec4([world[0], world[1], 0.0, 0.0]);
                    type AddTargetDeltaFn = unsafe extern "C" fn(u64, *const [f32; 4]) -> u8;
                    let add_delta: AddTargetDeltaFn =
                        std::mem::transmute(base + MAP_ADD_TARGET_DELTA);
                    let _ = add_delta(rax, &delta.0);
                    after_pan_or_zoom(base, rax, handler);
                    if !LOGGED_DRAG.swap(true, Ordering::Relaxed) {
                        tracing::info!(
                            dx_px = drag.dx_px,
                            dy_px = drag.dy_px,
                            world_dx = world[0],
                            world_dy = world[1],
                            "mouse and keyboard: map dragged"
                        );
                    }
                }
            }

            if wheel_delta != 0 && ZOOM_OK.load(Ordering::Relaxed) {
                ensure_map_cursor_ready(base, handler);
                cancel_map_pan_lerp(rax);
                let in_interior = ((rax + 0x3cc) as *const u8).read() != 0;
                if in_interior {
                    if wheel_delta < 0 && HELPERS_OK.load(Ordering::Relaxed) {
                        let map_mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
                        let locked =
                            ptr_ok(map_mgr) && ((map_mgr + 0x486) as *const u8).read() != 0;
                        if !locked {
                            type SetInteriorFn = unsafe extern "C" fn(u64, u8, u8);
                            type SetCursorActiveFn = unsafe extern "C" fn(u64, u8);
                            let set_interior: SetInteriorFn =
                                std::mem::transmute(base + MAP_SET_INTERIOR_MODE);
                            let set_active: SetCursorActiveFn =
                                std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                            set_interior(rax, 0, 1);
                            set_active(handler, 1);
                            notify_map_pan_or_zoom(base, handler);
                        }
                    }
                } else {
                    let steps = (wheel_delta as f32 / 120.0).clamp(-12.0, 12.0);
                    let factor = 1.24_f32.powf(steps);
                    if factor.is_finite() && factor > 0.0 {
                        let [nx, ny] = cursor_norm();
                        let pivot = AlignedVec4([nx, ny, 0.0, 0.0]);
                        type ZoomStepPivotFn =
                            unsafe extern "C" fn(u64, f32, *const [f32; 4]) -> u8;
                        let zoom_step: ZoomStepPivotFn =
                            std::mem::transmute(base + MAP_ZOOM_STEP_PIVOT);
                        let _ = zoom_step(rax, factor, &pivot.0);
                        after_pan_or_zoom(base, rax, handler);
                        if !LOGGED_ZOOM.swap(true, Ordering::Relaxed) {
                            tracing::info!(
                                wheel_delta,
                                factor,
                                nx,
                                ny,
                                "mouse and keyboard: map zoomed at the cursor"
                            );
                        }
                    }
                }
            }
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Runtime::MapMouse) enum Press {
    A,
    B,
    X,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::Runtime::MapMouse) struct Pulse {
    pub(in crate::Runtime::MapMouse) press: Press,
    pub(in crate::Runtime::MapMouse) start_us: u64,
    pub(in crate::Runtime::MapMouse) polls: u32,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::Runtime::MapMouse) struct Held {
    pub(in crate::Runtime::MapMouse) origin: (i32, i32),
    pub(in crate::Runtime::MapMouse) last: (i32, i32),
    pub(in crate::Runtime::MapMouse) last_norm: [f32; 2],
    pub(in crate::Runtime::MapMouse) dragged: bool,
}

#[derive(Debug)]
pub(in crate::Runtime::MapMouse) struct Ui {
    pub(in crate::Runtime::MapMouse) on_map: bool,
    pub(in crate::Runtime::MapMouse) lmb: Option<Held>,
    pub(in crate::Runtime::MapMouse) mmb: Option<Held>,

    pub(in crate::Runtime::MapMouse) swallow_lmb: bool,
    pub(in crate::Runtime::MapMouse) swallow_mmb: bool,
    pub(in crate::Runtime::MapMouse) swallow_rmb: bool,
    pub(in crate::Runtime::MapMouse) pulses: Vec<Pulse>,
}

impl Ui {
    pub(in crate::Runtime::MapMouse) const fn new() -> Self {
        Self {
            on_map: false,
            lmb: None,
            mmb: None,
            swallow_lmb: false,
            swallow_mmb: false,
            swallow_rmb: false,
            pulses: Vec::new(),
        }
    }

    pub(in crate::Runtime::MapMouse) fn push(&mut self, press: Press, now: u64) {
        self.pulses.retain(|p| p.press != press);
        self.pulses.push(Pulse {
            press,
            start_us: now,
            polls: 0,
        });
    }

    pub(in crate::Runtime::MapMouse) fn sync(&mut self, on_map: bool) -> bool {
        if on_map != self.on_map {
            *self = Self::new();
            self.on_map = on_map;
            if on_map {
                // SAFETY: plain key state queries.
                let down = |vk: u16| unsafe {
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(i32::from(vk))
                        < 0
                };
                self.swallow_lmb = down(0x01);
                self.swallow_rmb = down(0x02);
                self.swallow_mmb = down(0x04);
            }
        }
        on_map
    }

    pub(in crate::Runtime::MapMouse) fn moved(&mut self, x: i32, y: i32, norm: [f32; 2]) -> Option<(i32, i32, [f32; 2])> {
        let mut out = None;
        for held in [self.lmb.as_mut(), self.mmb.as_mut()].into_iter().flatten() {
            let step = if held.dragged {
                Some((x - held.last.0, y - held.last.1, held.last_norm))
            } else {
                let (dx, dy) = (x - held.origin.0, y - held.origin.1);
                (dx * dx + dy * dy >= MAP_DRAG_THRESHOLD_SQ).then(|| {
                    held.dragged = true;
                    (dx, dy, held.last_norm)
                })
            };
            if held.dragged {
                held.last = (x, y);
                held.last_norm = norm;
            }

            if out.is_none() {
                out = step;
            }
        }
        out
    }
}

pub(in crate::Runtime::MapMouse) fn client_norm(hwnd: HWND, x: i32, y: i32) -> Option<[f32; 2]> {
    let mut rect = RECT::default();
    // SAFETY: a plain query on a live window.
    if unsafe { wm::GetClientRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    (w > 0 && h > 0).then(|| {
        [
            (x as f32 / w as f32).clamp(0.0, 1.0),
            (y as f32 / h as f32).clamp(0.0, 1.0),
        ]
    })
}

pub(in crate::Runtime::MapMouse) fn queue_drag(dx: i32, dy: i32, prev_norm: [f32; 2], cur_norm: [f32; 2]) {
    let mut step = lock(&DRAG_STEP);
    match step.as_mut() {
        Some(s) => {
            s.cur_norm = cur_norm;
            s.dx_px = s.dx_px.saturating_add(dx);
            s.dy_px = s.dy_px.saturating_add(dy);
        }
        None => {
            *step = Some(DragStep {
                prev_norm,
                cur_norm,
                dx_px: dx,
                dy_px: dy,
            })
        }
    }
}

pub(crate) fn on_message(hwnd: HWND, message: u32, wparam: usize, lparam: isize) {
    if BASE.load(Ordering::Relaxed) == 0 {
        return;
    }
    let mut ui = lock(&UI);
    if !ui.sync(is_map_active()) {
        return;
    }
    let (x, y) = (
        (lparam & 0xffff) as i16 as i32,
        ((lparam >> 16) & 0xffff) as i16 as i32,
    );
    let now = now_us();
    match message {
        wm::WM_MOUSEMOVE => {
            let Some(norm) = client_norm(hwnd, x, y) else {
                return;
            };
            CURSOR_NX.store(norm[0].to_bits(), Ordering::Relaxed);
            CURSOR_NY.store(norm[1].to_bits(), Ordering::Relaxed);
            CURSOR_ACTIVE.store(true, Ordering::Relaxed);
            if let Some((dx, dy, prev_norm)) = ui.moved(x, y, norm)
                && (dx != 0 || dy != 0)
            {
                queue_drag(dx, dy, prev_norm, norm);
            }
        }
        wm::WM_LBUTTONDOWN | wm::WM_MBUTTONDOWN => {
            let norm = client_norm(hwnd, x, y).unwrap_or_else(cursor_norm);
            CURSOR_NX.store(norm[0].to_bits(), Ordering::Relaxed);
            CURSOR_NY.store(norm[1].to_bits(), Ordering::Relaxed);
            CURSOR_ACTIVE.store(true, Ordering::Relaxed);
            let held = Some(Held {
                origin: (x, y),
                last: (x, y),
                last_norm: norm,
                dragged: false,
            });
            if message == wm::WM_LBUTTONDOWN {
                if !ui.swallow_lmb {
                    ui.lmb = held;
                }
            } else if !ui.swallow_mmb {
                ui.mmb = held;
            }
        }
        wm::WM_LBUTTONUP => {
            ui.swallow_lmb = false;
            if let Some(held) = ui.lmb.take()
                && !held.dragged
            {
                ui.push(Press::A, now);
            }
        }
        wm::WM_MBUTTONUP => {
            ui.swallow_mmb = false;
            if let Some(held) = ui.mmb.take()
                && !held.dragged
            {
                ui.push(Press::X, now);
            }
        }
        wm::WM_RBUTTONDOWN => {
            if !ui.swallow_rmb {
                ui.push(Press::B, now);
            }
        }
        wm::WM_RBUTTONUP => ui.swallow_rmb = false,
        wm::WM_XBUTTONDOWN => match (wparam >> 16) & 0xffff {
            1 => ui.push(Press::LeftShoulder, now),
            2 => ui.push(Press::RightShoulder, now),
            _ => {}
        },
        wm::WM_MOUSEWHEEL => {
            let delta = i32::from(((wparam >> 16) & 0xffff) as i16);
            let delta = if *WHEEL_INVERT { -delta } else { delta };
            CURSOR_ACTIVE.store(true, Ordering::Relaxed);
            if ZOOM_OK.load(Ordering::Relaxed) {
                WHEEL_DELTA.fetch_add(delta, Ordering::Relaxed);
            } else if delta != 0 {
                ui.push(
                    if delta > 0 {
                        Press::RightTrigger
                    } else {
                        Press::LeftTrigger
                    },
                    now,
                );
            }
        }
        _ => {}
    }
}

pub(crate) fn on_focus_lost() {
    let mut ui = lock(&UI);
    let on_map = ui.on_map;
    *ui = Ui::new();
    ui.on_map = on_map;
    *lock(&DRAG_STEP) = None;
    WHEEL_DELTA.store(0, Ordering::Relaxed);
}

pub(crate) fn pad() -> MapPad {
    let mut pad = MapPad::default();
    if BASE.load(Ordering::Relaxed) == 0 {
        return pad;
    }
    let mut ui = lock(&UI);
    if !ui.sync(is_map_active()) {
        return pad;
    }
    let now = now_us();
    ui.pulses.retain(|p| {
        let age = now.saturating_sub(p.start_us);
        age < PULSE_MAX_US && (age < PULSE_MIN_US || p.polls < PULSE_MIN_POLLS)
    });
    for p in &mut ui.pulses {
        p.polls += 1;
        match p.press {
            Press::A => pad.a = true,
            Press::B => pad.b = true,
            Press::X => pad.x = true,
            Press::LeftShoulder => pad.left_shoulder = true,
            Press::RightShoulder => pad.right_shoulder = true,
            Press::LeftTrigger => pad.left_trigger = true,
            Press::RightTrigger => pad.right_trigger = true,
        }
    }
    pad
}

pub unsafe fn install(base: usize) {
    if !*ON {
        return;
    }
    if !bytes_match(base, MAP_UPDATE_ENTRY, &MAP_UPDATE_PROLOGUE)
        || !bytes_match(base, MAP_BIND_INPUT, &MAP_BIND_PROLOGUE)
        || !bytes_match(base, MAP_DTOR_ENTRY, &MAP_DTOR_PROLOGUE)
    {
        tracing::info!("mouse and keyboard: not build 1.0.2.1's map: no mouse on the map");
        return;
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; `hook_entry` checks the prologue.
    if let Err(e) = unsafe {
        CallHook::hook_entry(
            base + MAP_UPDATE_ENTRY,
            &MAP_UPDATE_PROLOGUE,
            map_update_entered,
        )
    } {
        BASE.store(0, Ordering::Release);
        tracing::warn!(error = %e, "mouse and keyboard: no mouse on the map (its update differs)");
        return;
    }
    // SAFETY: as above, each checked.
    unsafe {
        if let Err(e) =
            CallHook::hook_entry(base + MAP_BIND_INPUT, &MAP_BIND_PROLOGUE, map_bind_entered)
        {
            tracing::warn!(error = %e, "mouse and keyboard: map bind hook not placed");
        }
        if bytes_match(base, MAP_UNBIND_INPUT, &MAP_UNBIND_CHECK)
            && let Err(e) = CallHook::hook_entry(
                base + MAP_UNBIND_INPUT,
                &MAP_UNBIND_PROLOGUE,
                map_unbind_or_dtor_entered,
            )
        {
            tracing::warn!(error = %e, "mouse and keyboard: map unbind hook not placed");
        }
        if let Err(e) = CallHook::hook_entry(
            base + MAP_DTOR_ENTRY,
            &MAP_DTOR_PROLOGUE,
            map_unbind_or_dtor_entered,
        ) {
            tracing::warn!(error = %e, "mouse and keyboard: map destructor hook not placed");
        }
    }
    if !bytes_match(base, MAP_ADD_TARGET_DELTA, &MAP_ADD_TARGET_DELTA_PROLOGUE) {
        tracing::warn!(
            "mouse and keyboard: the map's pan call differs: clicks only, no cursor, drag or wheel zoom"
        );
        return;
    }
    let stub = match CallHook::after_stub(map_cam_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!(error = %e, "mouse and keyboard: map cursor, drag and zoom off (after_stub failed)");
            return;
        }
    };
    MAP_CAM_AFTER.store(stub, Ordering::Relaxed);
    // SAFETY: the caller's promise; `redirect_call` checks the call's target.
    if let Err(e) = unsafe {
        CallHook::redirect_call(
            base + MAP_GET_CAM_SITE,
            base + MAP_GET_CAM_TARGET,
            map_get_cam_before,
        )
    } {
        tracing::warn!(error = %e, "mouse and keyboard: map cursor, drag and zoom off (call site differs)");
        return;
    }
    let zoom_ok = bytes_match(base, MAP_ZOOM_STEP_PIVOT, &MAP_ZOOM_STEP_PIVOT_PROLOGUE);
    ZOOM_OK.store(zoom_ok, Ordering::Release);
    let raycast_ok = bytes_match(
        base,
        MAP_SCREEN_NORM_TO_WORLD,
        &MAP_SCREEN_NORM_TO_WORLD_PROLOGUE,
    );
    RAYCAST_OK.store(raycast_ok, Ordering::Release);
    let helpers_ok = bytes_match(base, MAP_SET_INTERIOR_MODE, &MAP_SET_INTERIOR_MODE_PROLOGUE)
        && bytes_match(base, MAP_ON_DRAG_POST, &MAP_ON_DRAG_POST_PROLOGUE)
        && bytes_match(base, MAP_SET_CURSOR_NORM, &MAP_SET_CURSOR_NORM_PROLOGUE)
        && bytes_match(base, MAP_INIT_CURSOR, &MAP_INIT_CURSOR_PROLOGUE)
        && bytes_match(base, MAP_SET_CURSOR_ACTIVE, &MAP_SET_CURSOR_ACTIVE_PROLOGUE)
        && bytes_match(base, MAP_MARK_PANNED, &MAP_MARK_PANNED_PROLOGUE)
        && bytes_match(base, MAP_MGR_RESET_IDLE, &MAP_MGR_RESET_IDLE_PROLOGUE);
    HELPERS_OK.store(helpers_ok, Ordering::Release);
    let cursor_kept = helpers_ok
        // SAFETY: the caller's promise; `redirect_call` checks the call's target.
        && match unsafe {
            CallHook::redirect_call(base + MAP_CENTER_CURSOR_SITE, base + MAP_SET_CURSOR_NORM, map_center_cursor_before)
        } {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, "mouse and keyboard: map cursor centring hook not placed");
                false
            }
        };
    tracing::info!(
        at = format_args!("{:#x}", PREFERRED + MAP_GET_CAM_SITE),
        zoom_ok,
        raycast_ok,
        helpers_ok,
        cursor_kept,
        drag_sens = *DRAG_SENS,
        "mouse and keyboard: map mouse hooks installed (click = A, drag pans, wheel zooms, right click = B)"
    );
}

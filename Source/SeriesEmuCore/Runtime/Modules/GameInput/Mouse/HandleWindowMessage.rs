use super::*;

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Mouse) extern "system" fn raw_input_window_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    if message == wm::WM_INPUT {
        handle_raw_input_lparam(lparam, true);
    }
    // SAFETY: standard default processing (also performs required WM_INPUT cleanup).
    unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Mouse) fn handle_raw_input_lparam(lparam: isize, check_foreground: bool) {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
    };
    if !mnk_enabled() || crate::Runtime::Settings::is_open() || crate::Runtime::MapMouse::is_map_active() {
        return;
    }
    if check_foreground && !foreground_is_ours_cached() {
        return;
    }
    if !semu_kbm_active() && !CAPTURED.load(Ordering::Relaxed) {
        return;
    }
    let mut raw = std::mem::MaybeUninit::<RAWINPUT>::zeroed();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: valid `HRAWINPUT` from `WM_INPUT` and properly sized output struct.
    let got = unsafe {
        GetRawInputData(
            lparam as HRAWINPUT,
            RID_INPUT,
            raw.as_mut_ptr().cast(),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if got == u32::MAX {
        return;
    }
    // SAFETY: `GetRawInputData` filled `raw`.
    let raw = unsafe { raw.assume_init() };
    if raw.header.dwType != RIM_TYPEMOUSE {
        return;
    }
    // SAFETY: `dwType == RIM_TYPEMOUSE` selects the mouse union arm.
    let m = unsafe { raw.data.mouse };

    if (m.usFlags & 1) != 0 {
        return;
    }
    if semu_kbm_active() {
        super::super::KbmInput::mouse_moved(m.lLastX, m.lLastY);
    } else {
        RAW_DX.fetch_add(m.lLastX, Ordering::Relaxed);
        RAW_DY.fetch_add(m.lLastY, Ordering::Relaxed);
    }
    crate::Runtime::MouseHook::add_motion(m.lLastX, m.lLastY);
}

#[cfg(windows)]
pub fn register_raw_mouse(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    if !mnk_enabled() || REGISTERED.load(Ordering::Relaxed) {
        return;
    }
    if semu_kbm_active() {
        let _ = super::super::KbmInput::current_controls();
    } else {
        let _ = load_config();
    }
    if super::super::fast_input() && ensure_raw_input_thread() {
        REGISTERED.store(true, Ordering::Relaxed);
        return;
    }
    let rid = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x02,
        dwFlags: 0,
        hwndTarget: hwnd,
    };
    // SAFETY: one device description of the size given.
    let ok = unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) };
    if ok == 0 {
        tracing::warn!("mouse: RegisterRawInputDevices failed (will retry on next activation)");
    } else {
        REGISTERED.store(true, Ordering::Relaxed);
        tracing::info!("mouse: Raw Input registered on title window for KB+M camera control");
    }
}

#[cfg(windows)]
pub(crate) fn on_window_created(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    if !mnk_enabled() {
        return;
    }
    // SAFETY: top-level title window just created on this thread.
    unsafe {
        if !wm::GetParent(hwnd).is_null() {
            return;
        }
        register_raw_mouse(hwnd);
        wm::SetTimer(hwnd, KBM_CAPTURE_TIMER, 250, None);
    }
    set_capture(hwnd, true);
}

#[cfg(windows)]
pub(crate) fn on_alt_enter(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    if !mnk_enabled() {
        return;
    }
    // SAFETY: plain parent check on this window thread.
    if !unsafe { wm::GetParent(hwnd) }.is_null() {
        return;
    }
    set_capture(hwnd, true);
}

#[cfg(windows)]
pub fn set_capture(hwnd: windows_sys::Win32::Foundation::HWND, capture: bool) {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    let want = capture && should_capture_now();
    let mut state = CAPTURE_STATE.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: runs on the window thread; local geometry, balanced ShowCursor count.
    unsafe {
        if want && !wm::GetParent(hwnd).is_null() {
            return;
        }
        let active = want && wm::GetForegroundWindow() == hwnd && wm::IsIconic(hwnd) == 0;
        if !active {
            if state.window == hwnd as usize {
                wm::ClipCursor(std::ptr::null());
                for _ in 0..state.hidden {
                    wm::ShowCursor(1);
                }
                *state = CaptureState::default();
                CAPTURED.store(false, Ordering::Relaxed);
                MOUSE_BUTTONS.store(0, Ordering::Relaxed);
                clear_motion();
                tracing::debug!("mouse: released");
            }
            return;
        }
        if state.window != 0 && state.window != hwnd as usize {
            return;
        }
        let mut area = RECT::default();
        let mut origin = POINT::default();
        if wm::GetClientRect(hwnd, &mut area) == 0
            || ClientToScreen(hwnd, &mut origin) == 0
            || area.right <= 0
            || area.bottom <= 0
        {
            return;
        }
        let center = (origin.x + area.right / 2, origin.y + area.bottom / 2);
        area.left += origin.x;
        area.right += origin.x;
        area.top += origin.y;
        area.bottom += origin.y;
        if wm::ClipCursor(&area) == 0 {
            return;
        }
        let newly_captured = state.window == 0;
        if newly_captured {
            state.hidden = 1 + (wm::ShowCursor(0) + 1).max(0);
            for _ in 1..state.hidden {
                wm::ShowCursor(0);
            }
            CAPTURED.store(true, Ordering::Relaxed);
            tracing::debug!("mouse: captured for camera look");
        }
        let center_changed = state.center != center;
        state.window = hwnd as usize;
        state.center = center;

        let mut pt = POINT::default();
        if newly_captured
            || center_changed
            || (wm::GetCursorPos(&mut pt) != 0 && cursor_near_edge(&area, pt, 64))
        {
            let _ = wm::SetCursorPos(center.0, center.1);
        }
    }
}

#[cfg(windows)]
pub(crate) fn handle_window_message(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> WindowAction {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    if !mnk_enabled() {
        return WindowAction::PassThrough;
    }

    if message == wm::WM_TIMER && wparam == KBM_CAPTURE_TIMER {
        set_capture(hwnd, true);
        return WindowAction::Handled(0);
    }

    // SAFETY: plain foreground check on the window thread.
    if message == wm::WM_SETCURSOR
        && (lparam as u16) == wm::HTCLIENT as u16
        && unsafe { wm::GetForegroundWindow() } == hwnd
    {
        let hide = should_capture_now();
        // SAFETY: window thread cursor update; null hides cursor, IDC_ARROW restores it.
        unsafe {
            wm::SetCursor(if hide {
                std::ptr::null_mut()
            } else {
                wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW)
            });
        }
        return WindowAction::Handled(1);
    }

    match message {
        wm::WM_NCDESTROY => {
            // SAFETY: window being destroyed on its owning thread.
            unsafe {
                wm::KillTimer(hwnd, KBM_CAPTURE_TIMER);
            }
            MAP_RELEASED.store(false, Ordering::Relaxed);
            crate::Runtime::MapMouse::on_focus_lost();
            set_capture(hwnd, false);
            return WindowAction::PassThrough;
        }
        wm::WM_KILLFOCUS => {
            MAP_RELEASED.store(false, Ordering::Relaxed);
            crate::Runtime::MapMouse::on_focus_lost();
            set_capture(hwnd, false);
            return WindowAction::PassThrough;
        }
        wm::WM_ACTIVATE => {
            let active = (wparam & 0xFFFF) != 0;
            if active {
                if !REGISTERED.load(Ordering::Relaxed) {
                    register_raw_mouse(hwnd);
                }
                // SAFETY: arm refresh timer on top-level window.
                unsafe {
                    if wm::GetParent(hwnd).is_null() {
                        wm::SetTimer(hwnd, KBM_CAPTURE_TIMER, 250, None);
                    }
                }
                set_capture(hwnd, true);
            } else {
                // SAFETY: stop refresh timer while inactive.
                unsafe {
                    wm::KillTimer(hwnd, KBM_CAPTURE_TIMER);
                }
                MAP_RELEASED.store(false, Ordering::Relaxed);
                crate::Runtime::MapMouse::on_focus_lost();
                set_capture(hwnd, false);
            }
            return WindowAction::PassThrough;
        }
        wm::WM_SETFOCUS | wm::WM_MOVE | wm::WM_SIZE => {
            set_capture(hwnd, true);
            return WindowAction::PassThrough;
        }
        _ => {}
    }

    if crate::Runtime::Settings::is_open() {
        if CAPTURED.load(Ordering::Relaxed) {
            set_capture(hwnd, false);
        }
        return WindowAction::PassThrough;
    }

    let on_map = crate::Runtime::MapMouse::is_map_active();
    if on_map {
        if CAPTURED.load(Ordering::Relaxed) {
            set_capture(hwnd, false);
            MAP_RELEASED.store(true, Ordering::Relaxed);
        }
        if matches!(
            message,
            wm::WM_MOUSEMOVE
                | wm::WM_LBUTTONDOWN
                | wm::WM_LBUTTONDBLCLK
                | wm::WM_LBUTTONUP
                | wm::WM_RBUTTONDOWN
                | wm::WM_RBUTTONDBLCLK
                | wm::WM_RBUTTONUP
                | wm::WM_MBUTTONDOWN
                | wm::WM_MBUTTONDBLCLK
                | wm::WM_MBUTTONUP
                | wm::WM_XBUTTONDOWN
                | wm::WM_XBUTTONDBLCLK
                | wm::WM_XBUTTONUP
                | wm::WM_MOUSEWHEEL
        ) {
            crate::Runtime::MapMouse::on_message(hwnd, message, wparam, lparam);
        }
        return WindowAction::PassThrough;
    } else if MAP_RELEASED.swap(false, Ordering::Relaxed) {
        set_capture(hwnd, true);
    }

    if !REGISTERED.load(Ordering::Relaxed) {
        register_raw_mouse(hwnd);
    }

    match message {
        wm::WM_MOUSEMOVE => {
            set_capture(hwnd, true);
            WindowAction::DefProc
        }
        wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK => {
            if !CAPTURED.load(Ordering::Relaxed) {
                set_capture(hwnd, true);
            }
            MOUSE_BUTTONS.fetch_or(MB_LEFT, Ordering::Relaxed);
            WindowAction::DefProc
        }
        wm::WM_LBUTTONUP => {
            MOUSE_BUTTONS.fetch_and(!MB_LEFT, Ordering::Relaxed);
            WindowAction::DefProc
        }
        wm::WM_RBUTTONDOWN | wm::WM_RBUTTONDBLCLK => {
            MOUSE_BUTTONS.fetch_or(MB_RIGHT, Ordering::Relaxed);
            WindowAction::DefProc
        }
        wm::WM_RBUTTONUP => {
            MOUSE_BUTTONS.fetch_and(!MB_RIGHT, Ordering::Relaxed);
            WindowAction::DefProc
        }
        wm::WM_MBUTTONDOWN | wm::WM_MBUTTONDBLCLK => {
            MOUSE_BUTTONS.fetch_or(MB_MIDDLE, Ordering::Relaxed);
            WindowAction::DefProc
        }
        wm::WM_MBUTTONUP => {
            MOUSE_BUTTONS.fetch_and(!MB_MIDDLE, Ordering::Relaxed);
            WindowAction::DefProc
        }
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONDBLCLK => {
            let hi = (wparam >> 16) as u16;
            if hi & 1 != 0 {
                MOUSE_BUTTONS.fetch_or(MB_X1, Ordering::Relaxed);
            }
            if hi & 2 != 0 {
                MOUSE_BUTTONS.fetch_or(MB_X2, Ordering::Relaxed);
            }
            WindowAction::DefProc
        }
        wm::WM_XBUTTONUP => {
            let hi = (wparam >> 16) as u16;
            if hi & 1 != 0 {
                MOUSE_BUTTONS.fetch_and(!MB_X1, Ordering::Relaxed);
            }
            if hi & 2 != 0 {
                MOUSE_BUTTONS.fetch_and(!MB_X2, Ordering::Relaxed);
            }
            WindowAction::DefProc
        }
        wm::WM_MOUSEWHEEL => {
            if !semu_kbm_active() && CAPTURED.load(Ordering::Relaxed) {
                let delta = ((wparam >> 16) as u16) as i16;
                let signed = if WHEEL_INVERT.load(Ordering::Relaxed) {
                    -i32::from(delta)
                } else {
                    i32::from(delta)
                };
                WHEEL_ACCUM.fetch_add(signed, Ordering::Relaxed);
            }
            WindowAction::DefProc
        }
        wm::WM_MOUSEHWHEEL => WindowAction::DefProc,
        wm::WM_INPUT => {
            handle_raw_input_lparam(lparam, false);
            WindowAction::DefProc
        }
        wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN => {
            if wparam == 0x70 || wparam == 0x79 {
                set_capture(hwnd, false);
            }
            WindowAction::DefProc
        }
        wm::WM_KEYUP
        | wm::WM_CHAR
        | wm::WM_DEADCHAR
        | wm::WM_SYSKEYUP
        | wm::WM_SYSCHAR
        | wm::WM_SYSDEADCHAR => WindowAction::DefProc,
        _ => WindowAction::PassThrough,
    }
}

pub(in crate::Runtime::Modules::GameInput::Mouse) struct LookFilter {
    pub(in crate::Runtime::Modules::GameInput::Mouse) vx: f32,
    pub(in crate::Runtime::Modules::GameInput::Mouse) vy: f32,
    pub(in crate::Runtime::Modules::GameInput::Mouse) last: Option<Instant>,
    pub(in crate::Runtime::Modules::GameInput::Mouse) last_motion: Option<Instant>,
}

pub(in crate::Runtime::Modules::GameInput::Mouse) static LOOK_FILTER: Mutex<LookFilter> = Mutex::new(LookFilter {
    vx: 0.0,
    vy: 0.0,
    last: None,
    last_motion: None,
});

pub(in crate::Runtime::Modules::GameInput::Mouse) fn smooth_mouse_stick(
    dx: f32,
    dy: f32,
    sens: f32,
    use_bindings_scale: bool,
    invert_y: bool,
) -> (f32, f32) {
    let now = Instant::now();
    let (vx, vy) = {
        let mut f = LOOK_FILTER.lock().unwrap_or_else(|e| e.into_inner());
        let dt = f
            .last
            .replace(now)
            .map(|t| now.duration_since(t).as_secs_f32())
            .unwrap_or(0.004)
            .clamp(0.001, 0.05);
        if dx != 0.0 || dy != 0.0 {
            f.last_motion = Some(now);
        }
        if f.last_motion
            .is_none_or(|t| now.duration_since(t) >= LOOK_IDLE)
        {
            f.vx = 0.0;
            f.vy = 0.0;
            return (0.0, 0.0);
        }
        // A short time constant: enough to even out the poll's uneven sample sizes,
        // without the stick trailing the hand (20 ms before).
        let weight = 1.0 - (-dt / LOOK_SMOOTH_SECONDS).exp();

        let scale = if use_bindings_scale {
            sens * 0.008 / dt
        } else {
            sens * 0.00125 / dt
        };
        let y_sign = if invert_y { 1.0 } else { -1.0 };
        let target_x = dx * scale;
        let target_y = dy * y_sign * scale;
        f.vx += weight * (target_x - f.vx);
        f.vy += weight * (target_y - f.vy);
        (f.vx, f.vy)
    };

    let length = vx.hypot(vy);
    if length <= 0.001 {
        return (0.0, 0.0);
    }
    let gain = (0.24 + 0.76 * length.min(1.0)) / length;
    ((vx * gain).clamp(-1.0, 1.0), (vy * gain).clamp(-1.0, 1.0))
}

/// The stick look's smoothing time constant.
const LOOK_SMOOTH_SECONDS: f32 = 0.010;

/// How long without motion before the stick look returns to centre.
const LOOK_IDLE: std::time::Duration = std::time::Duration::from_millis(25);

/// [`foreground_is_ours`], asked at most every few milliseconds: a high-rate mouse sends
/// thousands of reports a second, and each asked the window manager twice.
#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Mouse) fn foreground_is_ours_cached() -> bool {
    use std::sync::atomic::{AtomicBool, AtomicU64};
    static ASKED_AT: AtomicU64 = AtomicU64::new(0);
    static OURS: AtomicBool = AtomicBool::new(false);
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let now = START.get_or_init(Instant::now).elapsed().as_micros() as u64 + 1;
    let at = ASKED_AT.load(Ordering::Relaxed);
    if at != 0 && now.saturating_sub(at) < 5_000 {
        return OURS.load(Ordering::Relaxed);
    }
    let ours = foreground_is_ours();
    OURS.store(ours, Ordering::Relaxed);
    ASKED_AT.store(now, Ordering::Relaxed);
    ours
}

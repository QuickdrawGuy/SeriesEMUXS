use super::*;

pub(in crate::Runtime::Modules::GameInput::Mouse) fn build_bindings(
    custom: &HashMap<String, String>,
    is_semu_bindings: bool,
    base_sens: f32,
    semu_sens_override: Option<f32>,
) -> (Bindings, f32, bool) {
    let mut use_bindings_scale = is_semu_bindings;
    let mut sens = if is_semu_bindings { 0.135 } else { base_sens };
    if let Some(v) = custom
        .get("sensitivity")
        .or_else(|| custom.get("mouse_sensitivity"))
        .and_then(|s| s.parse::<f32>().ok())
        && v.is_finite()
        && v >= 0.005
    {
        sens = v.clamp(0.005, 10.0);
    }
    if let Some(v) = semu_sens_override {
        sens = v.clamp(0.05, 10.0);
        use_bindings_scale = false;
    }

    let parse_list = |names: &[&str]| -> Option<Vec<u8>> {
        for &name in names {
            if let Some(raw) = custom.get(name) {
                let parsed: Vec<u8> = raw
                    .split(',')
                    .filter_map(|part| parse_vk(part.trim()))
                    .collect();
                if !parsed.is_empty() {
                    return Some(parsed);
                }
            }
        }
        None
    };

    if is_semu_bindings && !custom.is_empty() {
        let mut buttons: Vec<(u8, u32)> = Vec::new();
        let push_explicit = |buttons: &mut Vec<(u8, u32)>, names: &[&str], bit: u32| {
            if let Some(vks) = parse_list(names) {
                for vk in vks {
                    buttons.push((vk, bit));
                }
            }
        };
        push_explicit(&mut buttons, &["menu", "start"], MENU);
        push_explicit(&mut buttons, &["view", "back", "select"], VIEW);
        push_explicit(&mut buttons, &["a"], A);
        push_explicit(&mut buttons, &["b"], B);
        push_explicit(&mut buttons, &["x"], X);
        push_explicit(&mut buttons, &["y"], Y);
        push_explicit(&mut buttons, &["lb"], LEFT_SHOULDER);
        push_explicit(&mut buttons, &["rb"], RIGHT_SHOULDER);
        push_explicit(&mut buttons, &["ls"], LEFT_STICK);
        push_explicit(&mut buttons, &["rs"], RIGHT_STICK);
        push_explicit(&mut buttons, &["dpadup", "dpad_up"], UP);
        push_explicit(&mut buttons, &["dpaddown", "dpad_down"], DOWN);
        push_explicit(&mut buttons, &["dpadleft", "dpad_left"], LEFT);
        push_explicit(&mut buttons, &["dpadright", "dpad_right"], RIGHT);

        let bindings = Bindings {
            buttons,
            left_trigger_vks: parse_list(&["lt", "aim_key"]).unwrap_or_default(),
            right_trigger_vks: parse_list(&["rt", "shoot_key"]).unwrap_or_default(),
            move_up: parse_list(&["moveup", "move_up"]).unwrap_or_default(),
            move_down: parse_list(&["movedown", "move_down"]).unwrap_or_default(),
            move_left: parse_list(&["moveleft", "move_left"]).unwrap_or_default(),
            move_right: parse_list(&["moveright", "move_right"]).unwrap_or_default(),
            explicit_mouse_binds: true,
        };
        return (bindings, sens, use_bindings_scale);
    }

    let mut explicit_vks: Vec<u8> = Vec::new();
    for raw in custom.values() {
        for part in raw.split(',') {
            if let Some(vk) = parse_vk(part.trim())
                && !explicit_vks.contains(&vk)
            {
                explicit_vks.push(vk);
            }
        }
    }
    let explicit_mouse_binds = explicit_vks.iter().copied().any(is_mouse_vk);

    let key_for = |names: &[&str], default: u8| -> Vec<u8> {
        parse_list(names).unwrap_or_else(|| vec![default])
    };

    let mut buttons: Vec<(u8, u32)> = Vec::new();
    let push_bind = |buttons: &mut Vec<(u8, u32)>, names: &[&str], default: u8, bit: u32| {
        for vk in key_for(names, default) {
            buttons.push((vk, bit));
        }
    };
    let push_secondary = |buttons: &mut Vec<(u8, u32)>, names: &[&str], default: u8, bit: u32| {
        if let Some(vks) = parse_list(names) {
            for vk in vks {
                buttons.push((vk, bit));
            }
        } else if !explicit_vks.contains(&default) {
            buttons.push((default, bit));
        }
    };

    push_bind(&mut buttons, &["menu", "start"], 0x1B, MENU);
    push_secondary(&mut buttons, &["pause"], b'P', MENU);
    push_bind(&mut buttons, &["view", "back", "select"], b'V', VIEW);
    push_secondary(&mut buttons, &["map"], b'M', MENU);
    push_bind(&mut buttons, &["a", "sprint"], 0x10, A);
    push_secondary(&mut buttons, &["confirm"], 0x0D, A);
    push_bind(&mut buttons, &["x", "jump"], 0x20, X);
    push_bind(&mut buttons, &["b", "reload"], b'R', B);
    push_secondary(&mut buttons, &["cancel"], 0x08, B);
    push_bind(&mut buttons, &["y", "enter_vehicle"], b'F', Y);
    push_secondary(&mut buttons, &["interact"], b'E', RIGHT);
    push_bind(&mut buttons, &["lb", "weapon_wheel"], 0x09, LEFT_SHOULDER);
    push_bind(&mut buttons, &["rb", "cover"], b'Q', RIGHT_SHOULDER);
    push_bind(&mut buttons, &["ls", "crouch"], 0x11, LEFT_STICK);
    push_bind(&mut buttons, &["rs", "look_behind"], b'C', RIGHT_STICK);
    push_bind(&mut buttons, &["dpadup", "dpad_up"], 0x26, UP);
    push_bind(&mut buttons, &["dpaddown", "dpad_down"], 0x28, DOWN);
    push_bind(&mut buttons, &["dpadleft", "dpad_left"], 0x25, LEFT);
    push_bind(&mut buttons, &["dpadright", "dpad_right"], 0x27, RIGHT);
    for (vk, bit) in [(b'1', UP), (b'2', DOWN), (b'3', LEFT), (b'4', RIGHT)] {
        if !explicit_vks.contains(&vk) {
            buttons.push((vk, bit));
        }
    }

    let bindings = Bindings {
        buttons,
        left_trigger_vks: key_for(&["lt", "aim_key"], b'Z'),
        right_trigger_vks: key_for(&["rt", "shoot_key"], b'X'),
        move_up: key_for(&["moveup", "move_up"], b'W'),
        move_down: key_for(&["movedown", "move_down"], b'S'),
        move_left: key_for(&["moveleft", "move_left"], b'A'),
        move_right: key_for(&["moveright", "move_right"], b'D'),
        explicit_mouse_binds,
    };
    (bindings, sens, use_bindings_scale)
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn load_config() -> &'static Bindings {
    static CONFIG: OnceLock<Bindings> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let semu_sens_override = crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::MouseSensitivity)
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.05);
        let base_sens = semu_sens_override
            .or_else(|| {
                crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::MouseSensitivity)
                    .or_else(|_| crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::MouseSensitivity))
                    .ok()
                    .and_then(|s| s.trim().parse::<f32>().ok())
                    .filter(|v| v.is_finite() && *v > 0.05)
            })
            .unwrap_or(1.0);
        let mut invert_y = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            
            .is_ok_and(|v| v.trim() == "1");
        let mut wheel_inv = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            
            .is_ok_and(|v| v.trim() == "1");
        let mut auto_center = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            
            .map_or(true, |v| v.trim() != "0");

        let explicit_semu = None::<std::ffi::OsString>;
        let mnk_env = Ok::<String, std::env::VarError>("semu_kbm".to_owned()).ok();
        let semu_home = None::<std::ffi::OsString>;
        let local_appdata = crate::System::LaunchOptions::LocalAppData();

        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(p) = resolve_semu_bindings_path(
            explicit_semu.as_deref(),
            mnk_env.as_deref(),
            semu_home.as_deref(),
            local_appdata.as_deref(),
        ) {
            candidates.push(p);
        }
        if let Ok(explicit) = Err::<String, std::env::VarError>(std::env::VarError::NotPresent) {
            let trimmed = explicit.trim();
            if !trimmed.is_empty() {
                candidates.push(PathBuf::from(trimmed));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(root) = exe.parent().and_then(|p| p.parent()) {
                candidates.push(root.join("controls.ini"));
                candidates.push(root.join("data").join("7952987A").join("controls.ini"));
            }
            if let Some(bin) = exe.parent() {
                candidates.push(bin.join("controls.ini"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("controls.ini"));
        }
        if let Some(existing) =
            existing_semu_bindings_path(semu_home.as_deref(), local_appdata.as_deref())
            && !candidates.contains(&existing)
        {
            candidates.push(existing);
        }

        let mut custom: HashMap<String, String> = HashMap::new();
        let mut is_semu_bindings = false;
        for path in candidates {
            if let Ok(text) = std::fs::read_to_string(&path) {
                custom = parse_ini_text(&text);
                is_semu_bindings = detect_bindings_ini(&path, &custom);
                tracing::info!(
                    path = %path.display(),
                    entries = custom.len(),
                    format = if is_semu_bindings { "bindings.ini" } else { "controls.ini" },
                    "loaded custom mouse & keyboard bindings"
                );
                break;
            }
        }

        if let Some(v) = custom.get("invert_y") {
            invert_y = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = custom.get("wheel_invert") {
            wheel_inv = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = custom.get("vehicle_auto_center") {
            auto_center = !(v == "0" || v.eq_ignore_ascii_case("false"));
        }

        let (bindings, sens, use_bindings_scale) =
            build_bindings(&custom, is_semu_bindings, base_sens, semu_sens_override);

        SENS_BITS.store(sens.to_bits(), Ordering::Relaxed);
        USE_BINDINGS_SCALE.store(use_bindings_scale, Ordering::Relaxed);
        INVERT_Y.store(invert_y, Ordering::Relaxed);
        WHEEL_INVERT.store(wheel_inv, Ordering::Relaxed);
        VEHICLE_AUTO_CENTER.store(auto_center, Ordering::Relaxed);

        tracing::info!(
            sensitivity = sens,
            bindings_scale = use_bindings_scale,
            invert_y,
            wheel_invert = wheel_inv,
            binds = bindings.buttons.len(),
            explicit_mouse_binds = bindings.explicit_mouse_binds,
            "mouse & keyboard config ready"
        );

        bindings
    })
}

pub fn bound_keys() -> Vec<(crate::System::Pad::PadControl, Vec<u8>)> {
    if semu_kbm_active() {
        return super::super::KbmBridge::bound_keys();
    }
    bound_keys_of(load_config())
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn bound_keys_of(cfg: &Bindings) -> Vec<(crate::System::Pad::PadControl, Vec<u8>)> {
    use crate::System::Pad::PadControl as C;

    let keys = |bit: u32| -> Vec<u8> {
        let mut found: Vec<u8> = Vec::new();
        for &(vk, bound) in &cfg.buttons {
            if bound == bit && !found.contains(&vk) {
                found.push(vk);
            }
        }
        found
    };
    let then = |mut first: Vec<u8>, more: &[u8]| -> Vec<u8> {
        for &vk in more {
            if !first.contains(&vk) {
                first.push(vk);
            }
        }
        first
    };
    let (ls_keys, rs_keys, rstick_keys, lt_keys, rt_keys) = if cfg.explicit_mouse_binds {
        (
            keys(LEFT_SHOULDER),
            keys(RIGHT_SHOULDER),
            keys(RIGHT_STICK),
            then(Vec::new(), &cfg.left_trigger_vks),
            then(Vec::new(), &cfg.right_trigger_vks),
        )
    } else {
        (
            then(keys(LEFT_SHOULDER), &[VK_XBUTTON1]),
            then(keys(RIGHT_SHOULDER), &[VK_XBUTTON2]),
            then(keys(RIGHT_STICK), &[VK_MBUTTON]),
            then(vec![VK_RBUTTON], &cfg.left_trigger_vks),
            then(vec![VK_LBUTTON], &cfg.right_trigger_vks),
        )
    };
    vec![
        (C::Menu, keys(MENU)),
        (C::View, keys(VIEW)),
        (C::A, keys(A)),
        (C::B, keys(B)),
        (C::X, keys(X)),
        (C::Y, keys(Y)),
        (C::Up, keys(UP)),
        (C::Down, keys(DOWN)),
        (C::Left, keys(LEFT)),
        (C::Right, keys(RIGHT)),
        (C::LeftShoulder, ls_keys),
        (C::RightShoulder, rs_keys),
        (C::LeftStick, keys(LEFT_STICK)),
        (C::RightStick, rstick_keys),
        (C::LeftTrigger, lt_keys),
        (C::RightTrigger, rt_keys),
        (C::LeftStickUp, cfg.move_up.clone()),
        (C::LeftStickDown, cfg.move_down.clone()),
        (C::LeftStickLeft, cfg.move_left.clone()),
        (C::LeftStickRight, cfg.move_right.clone()),
    ]
}

pub fn mouse_captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

pub fn look_sensitivity() -> f32 {
    if semu_kbm_active() {
        return super::super::KbmInput::current_controls().sensitivity.max(0.05);
    }
    let _ = load_config();
    let sens = f32::from_bits(SENS_BITS.load(Ordering::Relaxed)).max(0.005);
    if USE_BINDINGS_SCALE.load(Ordering::Relaxed) {
        (sens * BINDINGS_TO_CAMERA_SCALE).clamp(0.05, 10.0)
    } else {
        sens
    }
}

pub fn look_invert_y() -> bool {
    if semu_kbm_active() {
        return super::super::KbmInput::current_controls().invert_y;
    }
    let _ = load_config();
    INVERT_Y.load(Ordering::Relaxed)
}

pub(in crate::Runtime::Modules::GameInput) fn foreground_is_ours() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let mut pid = 0;
        // SAFETY: plain Win32 foreground query.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
        pid == std::process::id()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub(in crate::Runtime::Modules::GameInput) fn live_mouse_buttons() -> u32 {
    if !foreground_is_ours()
        || crate::Runtime::Settings::is_open()
        || crate::Runtime::MapMouse::is_map_active()
    {
        return 0;
    }
    let mut mb = MOUSE_BUTTONS.load(Ordering::Relaxed);
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        // SAFETY: plain synchronous hardware key-state queries.
        unsafe {
            if GetAsyncKeyState(i32::from(VK_LBUTTON)) < 0 {
                mb |= MB_LEFT;
            }
            if GetAsyncKeyState(i32::from(VK_RBUTTON)) < 0 {
                mb |= MB_RIGHT;
            }
            if GetAsyncKeyState(i32::from(VK_MBUTTON)) < 0 {
                mb |= MB_MIDDLE;
            }
            if GetAsyncKeyState(i32::from(VK_XBUTTON1)) < 0 {
                mb |= MB_X1;
            }
            if GetAsyncKeyState(i32::from(VK_XBUTTON2)) < 0 {
                mb |= MB_X2;
            }
        }
    }
    mb
}

pub(in crate::Runtime::Modules::GameInput) fn mouse_button_held(vk: u8) -> bool {
    let mb = live_mouse_buttons();
    match vk {
        VK_LBUTTON => mb & MB_LEFT != 0,
        VK_RBUTTON => mb & MB_RIGHT != 0,
        VK_MBUTTON => mb & MB_MIDDLE != 0,
        VK_XBUTTON1 => mb & MB_X1 != 0,
        VK_XBUTTON2 => mb & MB_X2 != 0,
        _ => false,
    }
}

pub(in crate::Runtime::Modules::GameInput) fn clear_motion() {
    RAW_DX.store(0, Ordering::Relaxed);
    RAW_DY.store(0, Ordering::Relaxed);
    WHEEL_ACCUM.store(0, Ordering::Relaxed);
    crate::Runtime::MouseHook::clear_motion();
    super::super::KbmInput::clear_motion();
    if let Ok(mut f) = LOOK_FILTER.lock() {
        f.vx = 0.0;
        f.vy = 0.0;
        f.last = None;
        f.last_motion = None;
    }
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Mouse) fn cursor_near_edge(
    area: &windows_sys::Win32::Foundation::RECT,
    point: windows_sys::Win32::Foundation::POINT,
    margin: i32,
) -> bool {
    let w = area.right - area.left;
    let h = area.bottom - area.top;
    if w <= 0 || h <= 0 {
        return false;
    }
    let mx = margin.min(w / 4);
    let my = margin.min(h / 4);
    point.x <= area.left + mx
        || point.x >= area.right - mx
        || point.y <= area.top + my
        || point.y >= area.bottom - my
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn should_capture_now() -> bool {
    if !mnk_enabled() || crate::Runtime::Settings::is_open() || crate::Runtime::MapMouse::is_map_active() {
        return false;
    }
    if semu_kbm_active() {
        return super::super::KbmInput::fox_capture();
    }
    true
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Mouse) fn ensure_raw_input_thread() -> bool {
    use std::time::Duration;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    use windows_sys::core::{PCWSTR, w};

    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<bool>(1);
        let spawned = std::thread::Builder::new()
            .name("SeriesEmu-rawinput".into())
            .spawn(move || {
                use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
                use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
                const CLASS_NAME: PCWSTR = w!("SeriesEmu.rawinput");
                const HWND_MESSAGE: HWND = (-3isize) as HWND;
                const RIDEV_INPUTSINK: u32 = 0x0000_0100;
                // SAFETY: message-only window and raw-input registration live on this thread.
                unsafe {
                    let hinst = GetModuleHandleW(std::ptr::null());
                    let wc = wm::WNDCLASSEXW {
                        cbSize: size_of::<wm::WNDCLASSEXW>() as u32,
                        style: 0,
                        lpfnWndProc: Some(raw_input_window_proc),
                        cbClsExtra: 0,
                        cbWndExtra: 0,
                        hInstance: hinst,
                        hIcon: std::ptr::null_mut(),
                        hCursor: std::ptr::null_mut(),
                        hbrBackground: std::ptr::null_mut(),
                        lpszMenuName: std::ptr::null(),
                        lpszClassName: CLASS_NAME,
                        hIconSm: std::ptr::null_mut(),
                    };
                    let _ = wm::RegisterClassExW(&wc);
                    let hwnd = wm::CreateWindowExW(
                        0,
                        CLASS_NAME,
                        w!(""),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        std::ptr::null_mut(),
                        hinst,
                        std::ptr::null(),
                    );
                    if hwnd.is_null() {
                        let _ = tx.send(false);
                        return;
                    }
                    let device = RAWINPUTDEVICE {
                        usUsagePage: 0x01,
                        usUsage: 0x02,
                        dwFlags: RIDEV_INPUTSINK,
                        hwndTarget: hwnd,
                    };
                    let ok =
                        RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32)
                            != 0;
                    if !ok {
                        wm::DestroyWindow(hwnd);
                        let _ = tx.send(false);
                        return;
                    }
                    // Mouse reports are handed to the camera the moment they arrive: this thread
                    // runs ahead of the game's own so a busy frame does not hold them back.
                    {
                        use windows_sys::Win32::System::Threading::{
                            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
                        };
                        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                    }
                    tracing::info!("mouse: dedicated SeriesEmu-rawinput thread started");
                    let _ = tx.send(true);
                    let mut msg = std::mem::zeroed::<wm::MSG>();
                    while wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        wm::TranslateMessage(&msg);
                        wm::DispatchMessageW(&msg);
                    }
                }
            });
        match spawned {
            Ok(_) => rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false),
            Err(error) => {
                tracing::warn!(%error, "mouse: could not spawn SeriesEmu-rawinput thread; falling back to title window");
                false
            }
        }
    })
}

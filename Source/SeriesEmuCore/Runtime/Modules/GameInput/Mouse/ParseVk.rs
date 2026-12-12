use super::*;

pub(in crate::Runtime::Modules::GameInput::Mouse) const DEFAULT_BINDINGS_INI: &str = "\
# SeriesEmu Mouse & Keyboard bindings
# Edit while the game is closed, or save for your next launch.
# Multiple keys for one button are separated by commas. Mouse1 = left, Mouse2 = right.
# A-Z, 0-9, named keys below, or Windows virtual key codes such as 0xA2.
# Sensitivity is stick deflection per cursor pixel over an 8 ms polling interval.
Sensitivity = 0.135
MoveUp = W
MoveDown = S
MoveLeft = A
MoveRight = D
RT = Mouse1
LT = Mouse2
A = Shift, Enter
B = R, Backspace
X = Space
Y = F
LB = Tab
RB = Q
LS = Ctrl
RS = Mouse3
Menu = Esc
View = V
DpadUp = Up
DpadDown = Down
DpadLeft = Left
DpadRight = Right
";

pub(in crate::Runtime::Modules::GameInput::Mouse) const BINDINGS_TO_CAMERA_SCALE: f32 = 0.008 / 0.00125;

pub(in crate::Runtime::Modules::GameInput::Mouse) const VK_LBUTTON: u8 = 0x01;

pub(in crate::Runtime::Modules::GameInput::Mouse) const VK_RBUTTON: u8 = 0x02;

pub(in crate::Runtime::Modules::GameInput::Mouse) const VK_MBUTTON: u8 = 0x04;

pub(in crate::Runtime::Modules::GameInput::Mouse) const VK_XBUTTON1: u8 = 0x05;

pub(in crate::Runtime::Modules::GameInput::Mouse) const VK_XBUTTON2: u8 = 0x06;

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Mouse) const KBM_CAPTURE_TIMER: usize = 0x464F_584D;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MnkBackend {
    Off,
    Standard,
    SemuKbm,
    Mapper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlsMode {
    Auto,
    Mnk,
    Pad,
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowAction {
    PassThrough,

    Handled(isize),

    DefProc,
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn is_standard_mnk(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "1" | "on" | "true" | "mnk" | "kbm" | "kb" | "mouse" | "keyboard" | "direct"
    )
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn is_mnk_falsy(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "0" | "off" | "false" | "pad" | "controller" | "gamepad"
    )
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn resolve_mnk_backend(
    semu_mnk: Option<&str>,
    controls: Option<&str>,
    semu_bindings: Option<&OsStr>,
) -> MnkBackend {
    if let Some(v) = semu_mnk.map(str::trim).filter(|s| !s.is_empty()) {
        match v.to_ascii_lowercase().as_str() {
            "semu_kbm" => return MnkBackend::SemuKbm,
            "mapper" => return MnkBackend::Mapper,
            s if is_standard_mnk(s) => return MnkBackend::Standard,
            s if is_mnk_falsy(s) => return MnkBackend::Off,
            _ => {}
        }
    }
    if let Some(v) = controls.map(str::trim).filter(|s| !s.is_empty()) {
        match v.to_ascii_lowercase().as_str() {
            "semu_kbm" => return MnkBackend::SemuKbm,
            "mapper" => return MnkBackend::Mapper,
            s if is_standard_mnk(s) => return MnkBackend::Standard,
            s if is_mnk_falsy(s) || s == "auto" => return MnkBackend::Off,
            _ => {}
        }
    }
    if semu_bindings.is_some_and(|p| !p.is_empty()) {
        return MnkBackend::Standard;
    }
    MnkBackend::Off
}

pub fn mnk_backend() -> MnkBackend {
    MnkBackend::SemuKbm
}

#[allow(dead_code)]
pub(in crate::Runtime::Modules::GameInput::Mouse) fn mnk_backend_legacy() -> MnkBackend {
    static BACKEND: OnceLock<MnkBackend> = OnceLock::new();
    *BACKEND.get_or_init(|| {
        let semu_mnk = Ok::<String, std::env::VarError>("semu_kbm".to_owned()).ok();
        let controls = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .or_else(|_| Err::<String, std::env::VarError>(std::env::VarError::NotPresent))
            .or_else(|_| Err::<String, std::env::VarError>(std::env::VarError::NotPresent))
            .ok();
        let bindings = None::<std::ffi::OsString>;
        let backend = resolve_mnk_backend(
            semu_mnk.as_deref(),
            controls.as_deref(),
            bindings.as_deref(),
        );
        if backend == MnkBackend::Mapper {
            tracing::info!(
                "mapper F4 profiles land in v3; using SeriesEmuKbm controls.txt backend for now"
            );
        }
        backend
    })
}

pub fn semu_kbm_active() -> bool {
    matches!(mnk_backend(), MnkBackend::SemuKbm | MnkBackend::Mapper)
}

pub fn controls_mode() -> ControlsMode {
    if mnk_enabled() {
        ControlsMode::Mnk
    } else {
        ControlsMode::Pad
    }
}

pub fn mnk_enabled() -> bool {
    mnk_backend() != MnkBackend::Off
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn resolve_semu_bindings_path(
    explicit: Option<&OsStr>,
    mnk: Option<&str>,
    semu_home: Option<&OsStr>,
    local_appdata: Option<&OsStr>,
) -> Option<PathBuf> {
    if let Some(v) = mnk.map(str::trim).filter(|s| !s.is_empty()) {
        let lc = v.to_ascii_lowercase();
        if lc == "semu_kbm" || lc == "mapper" || is_mnk_falsy(&lc) {
            return None;
        }
    }
    if let Some(file) = explicit.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(file));
    }
    if !mnk.is_some_and(is_standard_mnk) {
        return None;
    }
    let home = semu_home
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            local_appdata
                .filter(|v| !v.is_empty())
                .map(|d| PathBuf::from(d).join(crate::System::AppPaths::APP_DIR_NAME).join("config"))
        })?;
    let file = home.join("bindings.ini");
    if !file.is_file() {
        let _ = std::fs::create_dir_all(&home);
        let _ = std::fs::write(&file, DEFAULT_BINDINGS_INI);
    }
    Some(file)
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn existing_semu_bindings_path(
    semu_home: Option<&OsStr>,
    local_appdata: Option<&OsStr>,
) -> Option<PathBuf> {
    let home = semu_home
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            local_appdata
                .filter(|v| !v.is_empty())
                .map(|d| PathBuf::from(d).join(crate::System::AppPaths::APP_DIR_NAME).join("config"))
        })?;
    let file = home.join("bindings.ini");
    file.is_file().then_some(file)
}

pub(in crate::Runtime::Modules::GameInput::Mouse) static RAW_DX: AtomicI32 = AtomicI32::new(0);

pub(in crate::Runtime::Modules::GameInput::Mouse) static RAW_DY: AtomicI32 = AtomicI32::new(0);

pub(in crate::Runtime::Modules::GameInput::Mouse) static WHEEL_ACCUM: AtomicI32 = AtomicI32::new(0);

pub(in crate::Runtime::Modules::GameInput::Mouse) static MOUSE_BUTTONS: AtomicU32 = AtomicU32::new(0);

pub(in crate::Runtime::Modules::GameInput::Mouse) static CAPTURED: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::Modules::GameInput::Mouse) static REGISTERED: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::Modules::GameInput::Mouse) static SENS_BITS: AtomicU32 = AtomicU32::new(0);

pub(in crate::Runtime::Modules::GameInput::Mouse) static USE_BINDINGS_SCALE: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::Modules::GameInput::Mouse) static INVERT_Y: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::Modules::GameInput::Mouse) static WHEEL_INVERT: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::Modules::GameInput::Mouse) static VEHICLE_AUTO_CENTER: AtomicBool = AtomicBool::new(true);

pub(in crate::Runtime::Modules::GameInput::Mouse) static MAP_RELEASED: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::Modules::GameInput::Mouse) const MB_LEFT: u32 = 1 << 0;

pub(in crate::Runtime::Modules::GameInput::Mouse) const MB_RIGHT: u32 = 1 << 1;

pub(in crate::Runtime::Modules::GameInput::Mouse) const MB_MIDDLE: u32 = 1 << 2;

pub(in crate::Runtime::Modules::GameInput::Mouse) const MB_X1: u32 = 1 << 3;

pub(in crate::Runtime::Modules::GameInput::Mouse) const MB_X2: u32 = 1 << 4;

#[cfg(windows)]
#[derive(Default)]
pub(in crate::Runtime::Modules::GameInput::Mouse) struct CaptureState {
    pub(in crate::Runtime::Modules::GameInput::Mouse) window: usize,
    pub(in crate::Runtime::Modules::GameInput::Mouse) center: (i32, i32),
    pub(in crate::Runtime::Modules::GameInput::Mouse) hidden: i32,
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Mouse) static CAPTURE_STATE: Mutex<CaptureState> = Mutex::new(CaptureState {
    window: 0,
    center: (0, 0),
    hidden: 0,
});

pub(in crate::Runtime::Modules::GameInput::Mouse) struct Bindings {
    pub(in crate::Runtime::Modules::GameInput::Mouse) buttons: Vec<(u8, u32)>,
    pub(in crate::Runtime::Modules::GameInput::Mouse) left_trigger_vks: Vec<u8>,
    pub(in crate::Runtime::Modules::GameInput::Mouse) right_trigger_vks: Vec<u8>,
    pub(in crate::Runtime::Modules::GameInput::Mouse) move_up: Vec<u8>,
    pub(in crate::Runtime::Modules::GameInput::Mouse) move_down: Vec<u8>,
    pub(in crate::Runtime::Modules::GameInput::Mouse) move_left: Vec<u8>,
    pub(in crate::Runtime::Modules::GameInput::Mouse) move_right: Vec<u8>,

    pub(in crate::Runtime::Modules::GameInput::Mouse) explicit_mouse_binds: bool,
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn is_mouse_vk(vk: u8) -> bool {
    matches!(
        vk,
        VK_LBUTTON | VK_RBUTTON | VK_MBUTTON | VK_XBUTTON1 | VK_XBUTTON2
    )
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn detect_bindings_ini(path: &Path, custom: &HashMap<String, String>) -> bool {
    let has_controls_only = [
        "sprint",
        "jump",
        "reload",
        "enter_vehicle",
        "weapon_wheel",
        "cover",
        "crouch",
        "look_behind",
        "aim_key",
        "shoot_key",
        "mouse_sensitivity",
    ]
    .iter()
    .any(|k| custom.contains_key(*k));
    if has_controls_only {
        return false;
    }
    let has_bindings_keys = [
        "moveup",
        "movedown",
        "moveleft",
        "moveright",
        "rt",
        "lt",
        "dpadup",
        "dpaddown",
        "dpadleft",
        "dpadright",
        "lb",
        "rb",
        "ls",
        "rs",
    ]
    .iter()
    .any(|k| custom.contains_key(*k));
    if has_bindings_keys {
        return true;
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("bindings.ini"))
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn parse_vk(name: &str) -> Option<u8> {
    let s = name.trim().to_ascii_uppercase();
    if s.len() == 1 {
        let b = s.as_bytes()[0];
        if b.is_ascii_alphanumeric() {
            return Some(b);
        }
    }
    if let Some(hex) = s.strip_prefix("0X")
        && let Ok(v) = u8::from_str_radix(hex, 16)
    {
        return Some(v);
    }
    match s.as_str() {
        "MOUSE1" | "LMB" | "LBUTTON" => Some(VK_LBUTTON),
        "MOUSE2" | "RMB" | "RBUTTON" => Some(VK_RBUTTON),
        "MOUSE3" | "MMB" | "MBUTTON" => Some(VK_MBUTTON),
        "MOUSE4" | "XBUTTON1" | "MB4" => Some(VK_XBUTTON1),
        "MOUSE5" | "XBUTTON2" | "MB5" => Some(VK_XBUTTON2),
        "SPACE" | "SPACEBAR" => Some(0x20),
        "SHIFT" => Some(0x10),
        "LSHIFT" | "LEFT_SHIFT" | "LEFTSHIFT" => Some(0xA0),
        "RSHIFT" | "RIGHT_SHIFT" | "RIGHTSHIFT" => Some(0xA1),
        "CTRL" | "CONTROL" => Some(0x11),
        "LCTRL" | "LCONTROL" | "LEFT_CTRL" | "LEFTCTRL" => Some(0xA2),
        "RCTRL" | "RCONTROL" | "RIGHT_CTRL" | "RIGHTCTRL" => Some(0xA3),
        "ALT" | "MENU" => Some(0x12),
        "LALT" | "LMENU" | "LEFT_ALT" | "LEFTALT" => Some(0xA4),
        "RALT" | "RMENU" | "RIGHT_ALT" | "RIGHTALT" => Some(0xA5),
        "TAB" => Some(0x09),
        "ENTER" | "RETURN" => Some(0x0D),
        "ESC" | "ESCAPE" => Some(0x1B),
        "BACKSPACE" | "BACK" => Some(0x08),
        "UP" | "ARROW_UP" => Some(0x26),
        "DOWN" | "ARROW_DOWN" => Some(0x28),
        "LEFT" | "ARROW_LEFT" => Some(0x25),
        "RIGHT" | "ARROW_RIGHT" => Some(0x27),
        "CAPSLOCK" | "CAPS" => Some(0x14),
        "INSERT" | "INS" => Some(0x2D),
        "DELETE" | "DEL" => Some(0x2E),
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "PAGEUP" | "PGUP" => Some(0x21),
        "PAGEDOWN" | "PGDN" => Some(0x22),
        "F1" => Some(0x70),
        "F2" => Some(0x71),
        "F3" => Some(0x72),
        "F4" => Some(0x73),
        "F5" => Some(0x74),
        "F6" => Some(0x75),
        "F7" => Some(0x76),
        "F8" => Some(0x77),
        "F9" => Some(0x78),
        "F10" => Some(0x79),
        "F11" => Some(0x7A),
        "F12" => Some(0x7B),
        "NUM0" | "NUMPAD0" => Some(0x60),
        "NUM1" | "NUMPAD1" => Some(0x61),
        "NUM2" | "NUMPAD2" => Some(0x62),
        "NUM3" | "NUMPAD3" => Some(0x63),
        "NUM4" | "NUMPAD4" => Some(0x64),
        "NUM5" | "NUMPAD5" => Some(0x65),
        "NUM6" | "NUMPAD6" => Some(0x66),
        "NUM7" | "NUMPAD7" => Some(0x67),
        "NUM8" | "NUMPAD8" => Some(0x68),
        "NUM9" | "NUMPAD9" => Some(0x69),
        "MINUS" | "-" => Some(0xBD),
        "EQUALS" | "PLUS" | "=" => Some(0xBB),
        "COMMA" | "," => Some(0xBC),
        "PERIOD" | "DOT" | "." => Some(0xBE),
        "SLASH" | "/" => Some(0xBF),
        "SEMICOLON" | ";" => Some(0xBA),
        "LBRACKET" | "[" => Some(0xDB),
        "RBRACKET" | "]" => Some(0xDD),
        "BACKSLASH" | "\\" => Some(0xDC),
        "GRAVE" | "TILDE" | "`" => Some(0xC0),
        "QUOTE" | "'" => Some(0xDE),
        _ => None,
    }
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn parse_ini_text(text: &str) -> HashMap<String, String> {
    let mut custom = HashMap::new();
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let t = line.split([';', '#']).next().unwrap_or("").trim();
        if t.is_empty() || t.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            let key = k.trim().trim_start_matches('\u{FEFF}').to_ascii_lowercase();
            let val = v.trim().to_owned();
            if !key.is_empty() && !val.is_empty() {
                custom.insert(key, val);
            }
        }
    }
    custom
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn key_held(keys: &[KeyState], vk: u8) -> bool {
    match vk {
        0x10 => keys
            .iter()
            .any(|k| matches!(k.virtual_key, 0x10 | 0xA0 | 0xA1)),
        0x11 => keys
            .iter()
            .any(|k| matches!(k.virtual_key, 0x11 | 0xA2 | 0xA3)),
        0x12 => keys
            .iter()
            .any(|k| matches!(k.virtual_key, 0x12 | 0xA4 | 0xA5)),
        _ => keys.iter().any(|k| k.virtual_key == vk),
    }
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn input_held(keys: &[KeyState], mb: u32, vk: u8) -> bool {
    match vk {
        VK_LBUTTON => mb & MB_LEFT != 0,
        VK_RBUTTON => mb & MB_RIGHT != 0,
        VK_MBUTTON => mb & MB_MIDDLE != 0,
        VK_XBUTTON1 => mb & MB_X1 != 0,
        VK_XBUTTON2 => mb & MB_X2 != 0,
        _ => key_held(keys, vk),
    }
}

pub(in crate::Runtime::Modules::GameInput::Mouse) fn any_input_held(keys: &[KeyState], mb: u32, vks: &[u8]) -> bool {
    vks.iter().any(|&vk| input_held(keys, mb, vk))
}

use super::*;

pub(in crate::Runtime::Modules::GameInput::Playstation) const SONY: u16 = 0x054C;

pub(in crate::Runtime::Modules::GameInput::Playstation) const DONGLE: u16 = 0x0BA0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Runtime::Modules::GameInput) enum Sony {
    DualShock4,
    DualSense,
}

impl Sony {
    pub(in crate::Runtime::Modules::GameInput) fn of(vendor: u16, product: u16) -> Option<Sony> {
        match (vendor, product) {
            (SONY, 0x05C4 | 0x09CC | DONGLE) => Some(Sony::DualShock4),

            (SONY, 0x0CE6 | 0x0DF2) => Some(Sony::DualSense),
            _ => None,
        }
    }

    #[cfg(windows)]
    pub(in crate::Runtime::Modules::GameInput::Playstation) fn full_reports_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x02,
            Sony::DualSense => 0x05,
        }
    }

    #[cfg(windows)]
    pub(in crate::Runtime::Modules::GameInput::Playstation) fn pairing_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x12,
            Sony::DualSense => 0x09,
        }
    }

    #[cfg(windows)]
    pub(in crate::Runtime::Modules::GameInput::Playstation) fn name(self) -> &'static str {
        match self {
            Sony::DualShock4 => "DualShock 4",
            Sony::DualSense => "DualSense",
        }
    }
}

pub(in crate::Runtime::Modules::GameInput) type Trigger = [u8; 11];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::Runtime::Modules::GameInput) struct Triggers {
    pub left: Trigger,
    pub right: Trigger,
}

impl Triggers {
    pub(in crate::Runtime::Modules::GameInput) fn any_active(self) -> bool {
        let active = |t: Trigger| t[0] != 0 && t[0] != 0x05;
        active(self.left) || active(self.right)
    }
}

pub(in crate::Runtime::Modules::GameInput) mod TitlePresets {
    use super::{Trigger, encode_multi_position};

    pub const RIFLE_SHOTGUN_SNIPER: [u8; 10] = [1, 1, 1, 1, 1, 1, 1, 2, 2, 1];
    pub const VEH_BRAKE_HEAVY: [u8; 10] = [0, 0, 0, 2, 3, 5, 5, 3, 2, 2];

    pub const LIGHTBAR_MAGENTA: [u8; 3] = [0xF3, 0x30, 0xD9];
    pub const LIGHTBAR_RED: [u8; 3] = [0xFF, 0x00, 0x00];
    pub const LIGHTBAR_AMBER: [u8; 3] = [0x94, 0x4F, 0x00];
    pub const LIGHTBAR_WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

    pub fn resistance(strengths: [u8; 10]) -> Trigger {
        encode_multi_position(0x21, strengths, 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Runtime::Modules::GameInput) enum TriggerMode {
    Off,

    Active,

    Test,

    Demo,
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn parse_trigger_mode(raw: Option<&str>) -> TriggerMode {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return TriggerMode::Off;
    };
    if s.eq_ignore_ascii_case("1")
        || s.eq_ignore_ascii_case("on")
        || s.eq_ignore_ascii_case("true")
        || s.eq_ignore_ascii_case("active")
        || s.eq_ignore_ascii_case("auto")
    {
        TriggerMode::Active
    } else if s.eq_ignore_ascii_case("2") || s.eq_ignore_ascii_case("test") {
        TriggerMode::Test
    } else if s.eq_ignore_ascii_case("3") || s.eq_ignore_ascii_case("demo") {
        TriggerMode::Demo
    } else {
        TriggerMode::Off
    }
}

pub(in crate::Runtime::Modules::GameInput) fn configured_trigger_mode() -> TriggerMode {
    static MODE: std::sync::LazyLock<TriggerMode> = std::sync::LazyLock::new(|| {
        let raw = None::<String>;
        parse_trigger_mode(raw.as_deref())
    });
    *MODE
}

pub(in crate::Runtime::Modules::GameInput) fn enabled() -> bool {
    configured_trigger_mode() != TriggerMode::Off
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(in crate::Runtime::Modules::GameInput) fn configured_lightbar() -> Option<[u8; 3]> {
    static LIGHTBAR: std::sync::LazyLock<Option<[u8; 3]>> = std::sync::LazyLock::new(|| {
        let raw = None::<String>?;
        parse_lightbar_color(&raw)
    });
    *LIGHTBAR
}

pub(in crate::Runtime::Modules::GameInput) fn icons_selected(setting: Option<&str>, pad_connected: impl FnOnce() -> bool) -> bool {
    match setting.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v)
            if v.eq_ignore_ascii_case("1")
                || v.eq_ignore_ascii_case("on")
                || v.eq_ignore_ascii_case("true")
                || v.eq_ignore_ascii_case("playstation")
                || v.eq_ignore_ascii_case("ps")
                || v.eq_ignore_ascii_case("dualsense") =>
        {
            true
        }
        Some(v)
            if v.eq_ignore_ascii_case("0")
                || v.eq_ignore_ascii_case("off")
                || v.eq_ignore_ascii_case("false")
                || v.eq_ignore_ascii_case("xbox") =>
        {
            false
        }
        _ => pad_connected(),
    }
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput) fn icons_selected_from_env() -> bool {
    let raw = None::<String>;
    icons_selected(raw.as_deref(), present)
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn parse_lightbar_color(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("red") {
        return Some(TitlePresets::LIGHTBAR_RED);
    }
    if s.eq_ignore_ascii_case("amber") || s.eq_ignore_ascii_case("orange") {
        return Some(TitlePresets::LIGHTBAR_AMBER);
    }
    if s.eq_ignore_ascii_case("magenta") || s.eq_ignore_ascii_case("pink") {
        return Some(TitlePresets::LIGHTBAR_MAGENTA);
    }
    if s.eq_ignore_ascii_case("white") {
        return Some(TitlePresets::LIGHTBAR_WHITE);
    }
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn test_effect() -> Triggers {
    Triggers {
        left: zone_effect(0x21, 7, 0),
        right: zone_effect(0x21, 7, 0),
    }
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn title_demo_effect() -> Triggers {
    Triggers {
        left: TitlePresets::resistance(TitlePresets::VEH_BRAKE_HEAVY),
        right: TitlePresets::resistance(TitlePresets::RIFLE_SHOTGUN_SNIPER),
    }
}

pub(in crate::Runtime::Modules::GameInput) const fn effect_off() -> Trigger {
    [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

pub(in crate::Runtime::Modules::GameInput) fn encode_multi_position(mode: u8, strengths: [u8; 10], frequency_hz: u8) -> Trigger {
    let mut effect = [0u8; 11];
    let mut mask = 0u16;
    let mut packed = 0u32;
    for (zone, &strength) in strengths.iter().enumerate() {
        if strength == 0 {
            continue;
        }
        mask |= 1u16 << zone;
        let force = u32::from(strength.min(8) - 1);
        packed |= force << (3 * zone);
    }
    if mask == 0 {
        return effect_off();
    }
    effect[0] = mode;
    effect[1] = (mask & 0xFF) as u8;
    effect[2] = ((mask >> 8) & 0x03) as u8;
    effect[3..7].copy_from_slice(&packed.to_le_bytes());
    effect[9] = frequency_hz;
    effect
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn zone_effect(mode: u8, force: u8, frequency: u8) -> Trigger {
    let mut effect = [0u8; 11];
    effect[0] = mode;
    effect[1] = 0xFF;
    effect[2] = 0x03;
    let force = u32::from(force.min(7));
    let mut bits = 0u32;
    for zone in 0..10 {
        bits |= force << (3 * zone);
    }
    effect[3..7].copy_from_slice(&bits.to_le_bytes());
    effect[9] = frequency;
    effect
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn param_to_zone(pos: f32) -> usize {
    (pos.clamp(0.0, 1.0) * 9.0).round() as usize
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn param_to_strength(val: f32) -> u8 {
    if val <= 0.0 {
        0
    } else {
        (val.clamp(0.0, 1.0) * 7.0).round() as u8 + 1
    }
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn range_effect(mode: u8, start_pos: f32, end_pos: f32, strength: f32, frequency: u8) -> Trigger {
    let start = param_to_zone(start_pos);
    let end = param_to_zone(end_pos).max(start);
    let force = param_to_strength(strength);
    if force == 0 {
        return if mode == 0x26 {
            zone_effect(0x26, 0, frequency)
        } else {
            effect_off()
        };
    }
    let mut strengths = [0u8; 10];
    for s in &mut strengths[start..=end] {
        *s = force;
    }
    encode_multi_position(mode, strengths, frequency)
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn slope_effect(start_pos: f32, end_pos: f32, strength: f32) -> Trigger {
    let start = param_to_zone(start_pos);
    let end = param_to_zone(end_pos).max(start);
    let peak = param_to_strength(strength);
    if peak == 0 {
        return effect_off();
    }
    let span = (end - start).max(1) as f32;
    let mut strengths = [0u8; 10];
    for (idx, z) in (start..=end).enumerate() {
        let t = idx as f32 / span;
        let val = (1.0 + t * f32::from(peak - 1)).round() as u8;
        strengths[z] = val.clamp(1, 8);
    }
    encode_multi_position(0x21, strengths, 0)
}

pub(in crate::Runtime::Modules::GameInput::Playstation) static STOPPING: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::Modules::GameInput::Playstation) static HOOKED: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});

pub(in crate::Runtime::Modules::GameInput::Playstation) static LEVELS: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});

pub(in crate::Runtime::Modules::GameInput::Playstation) fn lock_triggers(slot: &'static std::sync::Mutex<Triggers>) -> Triggers {
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(in crate::Runtime::Modules::GameInput::Playstation) fn clear_triggers_for_exit() {
    STOPPING.store(true, Ordering::Release);
    *HOOKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Triggers::default();
    *LEVELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Triggers::default();
}

pub(in crate::Runtime::Modules::GameInput) fn reset_triggers() {
    *HOOKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Triggers::default();
    *LEVELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Triggers::default();
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn effective_triggers(
    mode: TriggerMode,
    stopping: bool,
    hooked: Triggers,
    levels: Triggers,
) -> Triggers {
    if mode == TriggerMode::Off || stopping {
        return Triggers::default();
    }
    match mode {
        TriggerMode::Off => return Triggers::default(),
        TriggerMode::Test => return test_effect(),
        TriggerMode::Demo => return title_demo_effect(),
        TriggerMode::Active => {}
    }
    if hooked != Triggers::default() {
        return hooked;
    }
    levels
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(in crate::Runtime::Modules::GameInput) fn triggers() -> Triggers {
    effective_triggers(
        configured_trigger_mode(),
        STOPPING.load(Ordering::Acquire),
        lock_triggers(&HOOKED),
        lock_triggers(&LEVELS),
    )
}

pub(in crate::Runtime::Modules::GameInput) fn resolve_trigger_transition(sent: Triggers, wanted: Triggers) -> Triggers {
    let transition = |prev: Trigger, next: Trigger| -> Trigger {
        if next[0] != 0 {
            next
        } else if prev[0] != 0 && prev[0] != 0x05 {
            effect_off()
        } else {
            [0u8; 11]
        }
    };
    Triggers {
        left: transition(sent.left, wanted.left),
        right: transition(sent.right, wanted.right),
    }
}

pub(in crate::Runtime::Modules::GameInput) fn set_levels(left: f32, right: f32) {
    if STOPPING.load(Ordering::Acquire) {
        return;
    }
    let mut levels = LEVELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *levels = Triggers {
        left: vibration(left),
        right: vibration(right),
    };
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn vibration(level: f32) -> Trigger {
    if level <= 0.0 {
        return [0u8; 11];
    }
    let clamped = level.clamp(0.0, 1.0);
    let force = (clamped * 7.0).round() as u8;
    let wall = None::<String>
    .is_some_and(|v| v.trim().eq_ignore_ascii_case("wall"));
    if wall {
        zone_effect(0x21, force, 0)
    } else {
        let freq = (28.0 + clamped * 52.0).round() as u8;
        zone_effect(0x26, force, freq)
    }
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn trigger_mode(ty: i32) -> u8 {
    match ty {
        1 => 0x01,
        3 => 0x03,
        4 => 0x04,
        5 => 0x05,
        6 => 0x06,
        7 => 0x21,
        8 => 0x08,
        9 => 0x09,
        11 => 0x0b,
        59 => 0x25,
        68 => 0x26,
        79 => 0x21,
        _ => 0,
    }
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn effect(ty: i32, params: [f32; 3]) -> Trigger {
    let start = params[0];
    let end = if params[1] > 0.0 { params[1] } else { 1.0 };
    let strength = params[2];
    match trigger_mode(ty) {
        0 | 0x12 => [0u8; 11],
        0x05 => effect_off(),
        0x03 => slope_effect(start, end, strength),
        0x04 | 0x26 => {
            let freq = if params[1] > 1.0 {
                params[1].clamp(1.0, 250.0).round() as u8
            } else {
                0x40
            };
            range_effect(0x26, start, 1.0, strength, freq)
        }
        0x06 | 0x25 => range_effect(0x25, start, end, strength, 0),
        _ => range_effect(0x21, start, end, strength, 0),
    }
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Playstation) const APPLY_RVA: usize = 0xc16250;

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Playstation) const APPLY_SLOT_RVA: usize = 0x65f1cf0;

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Playstation) const IMAGE_MAX: usize = 0xb06c200;

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput) fn install_hook() {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, PAGE_READWRITE,
        VirtualProtect, VirtualQuery,
    };

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let mode = configured_trigger_mode();
    if mode == TriggerMode::Off {
        return;
    }
    Host::register_exit_cleanup();
    let Some(base) = crate::Runtime::Runtime::main_image() else {
        return;
    };
    let slot = (base + APPLY_SLOT_RVA) as *mut usize;
    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: plain query on an address in our own process; guards against

    if unsafe { VirtualQuery(slot.cast(), &mut mbi, size_of_val(&mbi)) } == 0
        || mbi.State != MEM_COMMIT
        || (mbi.Protect & (PAGE_NOACCESS | PAGE_GUARD)) != 0
        || mbi.AllocationBase as usize != base
    {
        tracing::debug!("adaptive triggers: the pad apply slot is outside this image");
        return;
    }
    let original = base + APPLY_RVA;
    // SAFETY: the slot is in the mapped image's read-only data.
    if unsafe { std::ptr::read_volatile(slot) } != original {
        tracing::debug!("adaptive triggers: the pad apply slot is not this build's");
        return;
    }
    let mut old = 0;
    // SAFETY: the slot is inside the mapped image.
    if unsafe {
        VirtualProtect(
            slot.cast(),
            std::mem::size_of::<usize>(),
            PAGE_READWRITE,
            &mut old,
        )
    } == 0
    {
        tracing::warn!("adaptive triggers: could not make the pad apply slot writable");
        return;
    }
    // SAFETY: writable now, and the original is stored before it is replaced.
    ORIGINAL.store(original, Ordering::Release);
    unsafe { std::ptr::write_volatile(slot, apply_hook as *const () as usize) };
    // SAFETY: restore the page's protection.
    unsafe { VirtualProtect(slot.cast(), std::mem::size_of::<usize>(), old, &mut old) };
    tracing::info!(?mode, "adaptive triggers: forwarding app DualSense effects");
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Playstation) static ORIGINAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

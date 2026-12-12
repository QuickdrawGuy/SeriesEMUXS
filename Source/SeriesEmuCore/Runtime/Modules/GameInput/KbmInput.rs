use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use super::KbmBridge::{self as fox, Controls};
use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

static MOUSE_MOVED: [AtomicI32; 2] = [const { AtomicI32::new(0) }; 2];

pub(crate) fn mouse_moved(dx: i32, dy: i32) {
    MOUSE_MOVED[0].fetch_add(dx, Relaxed);
    MOUSE_MOVED[1].fetch_add(dy, Relaxed);
}

pub(crate) fn clear_motion() {
    MOUSE_MOVED[0].store(0, Relaxed);
    MOUSE_MOVED[1].store(0, Relaxed);
    if let Some(m) = MOTION.get()
        && let Ok(mut g) = m.lock()
    {
        *g = Motion::default();
    }
}

#[derive(Default)]
struct Motion {
    /// The mouse's speed through the first stage of the look filter (counts a second).
    eased: [f32; 2],
    /// The speed through both stages: what the stick follows.
    velocity: [f32; 2],
    last: Option<Instant>,
    drag_left: [f32; 2],
    drag_right: [f32; 2],
}

static MOTION: OnceLock<Mutex<Motion>> = OnceLock::new();

/// The launcher's mouse sensitivity slider (0.2 to 3).
pub(crate) fn env_mouse_sens() -> f32 {
    static SENS: OnceLock<f32> = OnceLock::new();
    *SENS.get_or_init(|| {
        crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::MouseSensitivity)
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.05)
            .unwrap_or(1.0)
    })
}

pub(crate) fn current_controls() -> Controls {
    #[derive(Default)]
    struct Cache {
        checked: Option<Instant>,
        stamp: Option<SystemTime>,
        reads: u64,
        controls: Controls,
    }
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let mut cache = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if cache
        .checked
        .is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
    {
        cache.checked = Some(Instant::now());
        if let Ok(path) = fox::file() {
            let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if (cache.reads == 0 || stamp != cache.stamp)
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                cache.controls = Controls::parse(&text);
                cache.stamp = stamp;
                cache.reads += 1;
                tracing::info!(
                    path = %path.display(),
                    reloads = cache.reads - 1,
                    mouse = cache.controls.mouse,
                    sensitivity = cache.controls.sensitivity,
                    deadzone = cache.controls.deadzone,
                    curve = cache.controls.curve,
                    full_at = cache.controls.full_at,
                    "semu_kbm controls.txt loaded"
                );
            }
        }
    }
    let mut out = cache.controls.clone();
    // The launcher's slider scales the stick's speed as it reads: 2 turns twice as fast as 1.
    out.sensitivity *= env_mouse_sens();
    out
}

static MOUSE_LOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static F8_WAS_DOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn ws_driving_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| None::<std::ffi::OsString>.is_none_or(|v| v != "0"))
}

pub(crate) fn fox_capture() -> bool {
    if crate::Runtime::Settings::is_open()
        || crate::Runtime::MapMouse::is_map_active()
        || !MOUSE_LOCKED.load(Relaxed)
    {
        return false;
    }
    current_controls().mouse
}

/// Time constant of each of the look filter's two stages. Two stages in a row give the
/// stick a controller's travel: it eases in when the hand starts and glides out when it
/// stops, instead of jumping with each report the mouse sends.
const LOOK_STAGE_SECONDS: f32 = 0.016;

/// Below this the filtered speed (counts a second) counts as still.
const LOOK_STILL: f32 = 1.0;

/// One step of the look filter: the counts the mouse sent over `dt` seconds go through
/// two first-order stages; returns the speed the stick follows.
fn look_filter(m: &mut Motion, counts: [i32; 2], dt: f32) -> [f32; 2] {
    let weight = 1.0 - (-dt / LOOK_STAGE_SECONDS).exp();
    for axis in 0..2 {
        let raw = counts[axis] as f32 / dt;
        m.eased[axis] += (raw - m.eased[axis]) * weight;
        m.velocity[axis] += (m.eased[axis] - m.velocity[axis]) * weight;
    }
    if counts == [0, 0] && m.velocity[0].hypot(m.velocity[1]) < LOOK_STILL {
        m.eased = [0.0; 2];
        m.velocity = [0.0; 2];
    }
    m.velocity
}

fn fox_pad(c: &Controls, held: impl Fn(u8) -> bool, stick: (f32, f32)) -> PadState {
    let pressed = c
        .keys
        .map(|keys| keys.into_iter().any(|vk| vk != 0 && held(vk)));
    let bits = [
        MENU,
        VIEW,
        A,
        B,
        X,
        Y,
        UP,
        DOWN,
        LEFT,
        RIGHT,
        LEFT_SHOULDER,
        RIGHT_SHOULDER,
        LEFT_STICK,
        RIGHT_STICK,
    ];
    let on = |i: usize| u8::from(pressed[i]) as f32;
    let look = (on(23) - on(22), on(20) - on(21));
    let (right_x, right_y) = if stick.0.hypot(stick.1) > look.0.hypot(look.1) {
        stick
    } else {
        look
    };
    PadState {
        buttons: bits
            .into_iter()
            .zip(pressed)
            .filter_map(|(b, p)| p.then_some(b))
            .fold(0, |a, b| a | b),
        left_trigger: on(14),
        right_trigger: on(15),
        left_x: on(19) - on(18),
        left_y: on(16) - on(17),
        right_x,
        right_y,
    }
}

fn sampled_pad(
    c: &Controls,
    keys: &[KeyState],
    stick: (f32, f32),
    mouse_held: impl Fn(u8) -> bool,
) -> PadState {
    let has = |vk| keys.iter().any(|k| k.virtual_key == vk);
    fox_pad(
        c,
        |vk| match vk {
            1 | 2 | 4..=6 => mouse_held(vk),
            0x10 => has(0x10) || has(0xA0) || has(0xA1),
            0x11 => has(0x11) || has(0xA2) || has(0xA3),
            0x12 => has(0x12) || has(0xA4) || has(0xA5),
            _ => has(vk),
        },
        stick,
    )
}

pub(super) fn sample(keys: &[KeyState]) -> PadState {
    let f8_down = keys.iter().any(|k| k.virtual_key == 0x77);
    let was_down = F8_WAS_DOWN.swap(f8_down, Relaxed);
    if f8_down && !was_down {
        let locked = !MOUSE_LOCKED.load(Relaxed);
        MOUSE_LOCKED.store(locked, Relaxed);
        clear_motion();
    }
    let locked = MOUSE_LOCKED.load(Relaxed);
    let c = current_controls();
    let [dx, dy] = MOUSE_MOVED.each_ref().map(|v| v.swap(0, Relaxed));
    let mut m = MOTION
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !super::Mouse::foreground_is_ours() || crate::Runtime::Settings::is_open() {
        *m = Motion::default();
        return PadState::default();
    }
    let on_map = crate::Runtime::MapMouse::is_map_active();
    let now = Instant::now();
    let dt = m
        .last
        .replace(now)
        .map_or(0.008, |t| now.duration_since(t).as_secs_f32())
        .clamp(0.001, 0.1);

    const STICK_DRAG_RANGE: f32 = 220.0;
    let alt_held = keys
        .iter()
        .any(|st| matches!(st.virtual_key, 0x12 | 0xA4 | 0xA5));
    let drag_l = !on_map && super::Mouse::mouse_button_held(0x05);
    let drag_r = !on_map && (super::Mouse::mouse_button_held(0x06) || alt_held);
    crate::Runtime::MouseHook::set_dragging(drag_l || drag_r);
    if drag_l {
        m.drag_left[0] = (m.drag_left[0] + dx as f32 / STICK_DRAG_RANGE).clamp(-1.0, 1.0);
        m.drag_left[1] = (m.drag_left[1] - dy as f32 / STICK_DRAG_RANGE).clamp(-1.0, 1.0);
    } else {
        m.drag_left = [0.0; 2];
    }
    if drag_r {
        let nx = m.drag_right[0] + dx as f32 / STICK_DRAG_RANGE;
        let ny = m.drag_right[1] - dy as f32 / STICK_DRAG_RANGE;
        let mag = nx.hypot(ny);
        if mag > 1.0 {
            m.drag_right = [nx / mag, ny / mag];
        } else {
            m.drag_right = [nx, ny];
        }
    } else {
        m.drag_right = [0.0; 2];
    }

    let stick = if drag_r {
        m.eased = [0.0; 2];
        m.velocity = [0.0; 2];
        (m.drag_right[0], m.drag_right[1])
    } else if !drag_l && locked && c.mouse && !on_map && !crate::Runtime::MouseHook::camera_live() {
        let [vx, vy] = look_filter(&mut m, [dx, dy], dt);
        fox::mouse_stick(vx, vy, &c)
    } else {
        m.eased = [0.0; 2];
        m.velocity = [0.0; 2];
        (0.0, 0.0)
    };
    let driving = !on_map
        && ws_driving_enabled()
        && crate::Runtime::MouseHook::vehicle_seat() == crate::Runtime::MouseHook::VehicleSeat::Driver;
    let mut pad = sampled_pad(&c, keys, stick, |vk| {
        if on_map {
            return false;
        }
        if driving && matches!(vk, 0x01 | 0x02) {
            return false;
        }
        super::Mouse::mouse_button_held(vk)
    });
    if driving {
        let lmb = super::Mouse::mouse_button_held(0x01);
        let rmb = super::Mouse::mouse_button_held(0x02);
        let w = keys.iter().any(|st| st.virtual_key == b'W');
        let s = keys.iter().any(|st| st.virtual_key == b'S');
        if w {
            pad.right_trigger = 1.0;
        }
        if s {
            pad.left_trigger = 1.0;
        }
        if w || s {
            pad.left_y = 0.0;
        }
        if lmb {
            // M1 (LMB) = RB (Fire while driving, works alone or while aiming with M2).
            pad.buttons |= RIGHT_SHOULDER;
        }
        if rmb {
            // M2 (RMB) = LB (Aim / Weapon wheel while driving).
            pad.buttons |= LEFT_SHOULDER;
        }
    }
    if !on_map && keys.iter().any(|st| st.virtual_key == b'C') {
        // Icon 25 ("C") is RIGHT_STICK (R3) — used for plumbing ("C USE PLUNGER") & Look Behind.
        pad.buttons |= RIGHT_STICK;
    }
    if drag_l {
        pad.left_x = m.drag_left[0];
        pad.left_y = m.drag_left[1];
    }

    if !on_map {
        let k = |vk: u8| keys.iter().any(|st| st.virtual_key == vk);
        let pitch = f32::from(u8::from(k(0x68))) - f32::from(u8::from(k(0x65)));
        let roll = f32::from(u8::from(k(0x66))) - f32::from(u8::from(k(0x64)));
        if pitch != 0.0 {
            pad.left_y = pitch;
        }
        if roll != 0.0 {
            pad.left_x = roll;
        }
        if k(0x67) {
            pad.buttons |= LEFT_SHOULDER;
        }
        if k(0x69) {
            pad.buttons |= RIGHT_SHOULDER;
        }
        if k(0x6B) {
            pad.right_trigger = 1.0;
        }
        if k(0x6D) {
            pad.left_trigger = 1.0;
        }
        if k(0x60) {
            pad.buttons |= RIGHT_SHOULDER;
        }
        if k(b'G') {
            pad.buttons |= LEFT_STICK;
        }
    }
    if on_map {
        let map = crate::Runtime::MapMouse::pad();
        for (pressed, bit) in [
            (map.a, A),
            (map.b, B),
            (map.x, X),
            (map.left_shoulder, LEFT_SHOULDER),
            (map.right_shoulder, RIGHT_SHOULDER),
        ] {
            if pressed {
                pad.buttons |= bit;
            }
        }
        if map.left_trigger {
            pad.left_trigger = 1.0;
        }
        if map.right_trigger {
            pad.right_trigger = 1.0;
        }
    }
    pad
}

#[cfg(test)]
mod Tests {
    use super::*;

    #[test]
    fn either_semu_kbm_key_presses_the_same_button() {
        let c = Controls::default();
        for key in [0x0D, 0x20] {
            assert_eq!(fox_pad(&c, |vk| vk == key, (0.0, 0.0)).buttons, A);
        }
    }

    #[test]
    fn look_keys_reach_pad_with_mouse_idle() {
        let keys = [KeyState {
            virtual_key: b'L',
            ..Default::default()
        }];
        let pad = sampled_pad(&Controls::default(), &keys, (0.0, 0.0), |_| false);
        assert_eq!(pad.right_x, 1.0);
    }

    #[test]
    fn mouse_buttons_drive_triggers_and_stick_click() {
        let c = Controls::default();
        let pad = sampled_pad(&c, &[], (0.0, 0.0), |vk| vk == 0x01 || vk == 0x04);
        assert_eq!(pad.right_trigger, 1.0);
        assert_eq!(pad.left_trigger, 0.0);
        assert_eq!(pad.buttons & RIGHT_STICK, RIGHT_STICK);
    }

    #[test]
    fn look_filter_eases_in_and_glides_to_a_stop() {
        let mut m = Motion::default();
        let first = look_filter(&mut m, [40, 0], 0.008)[0];
        let mut last = first;
        for _ in 0..20 {
            last = look_filter(&mut m, [40, 0], 0.008)[0];
        }
        assert!(first > 0.0 && first < last, "eases in: {first} then {last}");
        assert!((last - 5000.0).abs() < 500.0, "settles near 5000 counts/s: {last}");
        let stopping = look_filter(&mut m, [0, 0], 0.008)[0];
        assert!(stopping > 0.0 && stopping < last, "glides out: {stopping}");
        for _ in 0..200 {
            look_filter(&mut m, [0, 0], 0.008);
        }
        assert_eq!(m.velocity, [0.0; 2]);
    }
}

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;

use crate::System::Pad::PadControl;

pub const FUNCTIONS: [(&str, [u8; 2]); 24] = [
    ("menu", [0x1B, b'P']),
    ("view", [b'V', 0]),
    ("a", [0x10, 0x0D]),
    ("b", [b'R', 0x08]),
    ("x", [0x20, 0]),
    ("y", [b'F', 0]),
    ("up", [0x26, 0]),
    ("down", [0x28, 0]),
    ("left", [0x25, 0]),
    ("right", [0x27, b'E']),
    ("lb", [0x09, 0]),
    ("rb", [b'Q', 0]),
    ("ls", [0x11, 0]),
    ("rs", [0x04, 0]),
    ("lt", [0x02, 0]),
    ("rt", [0x01, 0]),
    ("move_up", [b'W', 0]),
    ("move_down", [b'S', 0]),
    ("move_left", [b'A', 0]),
    ("move_right", [b'D', 0]),
    ("look_up", [b'I', 0]),
    ("look_down", [b'K', 0]),
    ("look_left", [b'J', 0]),
    ("look_right", [b'L', 0]),
];

pub const FUNCTION_LABELS: [&str; 24] = [
    "MENU (START)",
    "VIEW (BACK)",
    "A",
    "B",
    "X",
    "Y",
    "D-PAD UP",
    "D-PAD DOWN",
    "D-PAD LEFT",
    "D-PAD RIGHT",
    "LEFT BUMPER (LB)",
    "RIGHT BUMPER (RB)",
    "LEFT STICK CLICK (LS)",
    "RIGHT STICK CLICK (RS)",
    "LEFT TRIGGER (LT)",
    "RIGHT TRIGGER (RT)",
    "MOVE FORWARD",
    "MOVE BACK",
    "MOVE LEFT",
    "MOVE RIGHT",
    "LOOK UP",
    "LOOK DOWN",
    "LOOK LEFT",
    "LOOK RIGHT",
];

const PAD_CONTROLS: [PadControl; 24] = [
    PadControl::Menu,
    PadControl::View,
    PadControl::A,
    PadControl::B,
    PadControl::X,
    PadControl::Y,
    PadControl::Up,
    PadControl::Down,
    PadControl::Left,
    PadControl::Right,
    PadControl::LeftShoulder,
    PadControl::RightShoulder,
    PadControl::LeftStick,
    PadControl::RightStick,
    PadControl::LeftTrigger,
    PadControl::RightTrigger,
    PadControl::LeftStickUp,
    PadControl::LeftStickDown,
    PadControl::LeftStickLeft,
    PadControl::LeftStickRight,
    PadControl::RightStickUp,
    PadControl::RightStickDown,
    PadControl::RightStickLeft,
    PadControl::RightStickRight,
];

pub fn key_name(vk: u8) -> String {
    match vk {
        0 => "-".into(),
        0x01 => "MOUSE LEFT".into(),
        0x02 => "MOUSE RIGHT".into(),
        0x04 => "MOUSE MIDDLE".into(),
        0x05 => "MOUSE SIDE 1".into(),
        0x06 => "MOUSE SIDE 2".into(),
        0x08 => "BACKSPACE".into(),
        0x09 => "TAB".into(),
        0x0D => "ENTER".into(),
        0x10 => "SHIFT".into(),
        0x11 => "CTRL".into(),
        0x12 => "ALT".into(),
        0x14 => "CAPS LOCK".into(),
        0x1B => "ESC".into(),
        0x20 => "SPACE".into(),
        0x21 => "PAGE UP".into(),
        0x22 => "PAGE DOWN".into(),
        0x23 => "END".into(),
        0x24 => "HOME".into(),
        0x25 => "LEFT".into(),
        0x26 => "UP".into(),
        0x27 => "RIGHT".into(),
        0x28 => "DOWN".into(),
        0x2D => "INSERT".into(),
        0x2E => "DELETE".into(),
        0x30..=0x39 | 0x41..=0x5A => (vk as char).to_string(),
        0x60..=0x69 => format!("NUM {}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0xA0 => "LSHIFT".into(),
        0xA1 => "RSHIFT".into(),
        0xA2 => "LCTRL".into(),
        0xA3 => "RCTRL".into(),
        0xA4 => "LALT".into(),
        0xA5 => "RALT".into(),
        _ => format!("0X{vk:02X}"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Controls {
    pub keys: [[u8; 2]; 24],

    pub mouse: bool,

    pub sensitivity: f32,
    pub invert_y: bool,

    pub deadzone: f32,

    pub curve: f32,

    pub full_at: f32,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            keys: FUNCTIONS.map(|(_, keys)| keys),
            mouse: true,
            sensitivity: 1.0,
            invert_y: false,
            deadzone: 0.2,
            curve: 1.0,
            full_at: 550.0,
        }
    }
}

impl Controls {
    pub fn parse(text: &str) -> Controls {
        let mut c = Controls::default();
        for line in text.trim_start_matches('\u{FEFF}').lines() {
            let trimmed = line.split(['#', ';']).next().unwrap_or("").trim();
            let mut words = trimmed.split_whitespace();
            let Some(name) = words.next() else { continue };
            let number = |w: Option<&str>| {
                w.and_then(|v| v.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
            };
            match name {
                "mouse" => c.mouse = words.next() != Some("0"),
                "invert_y" => c.invert_y = words.next() == Some("1"),
                "sensitivity" => {
                    c.sensitivity =
                        number(words.next()).map_or(c.sensitivity, |v| v.clamp(0.05, 20.0));
                }
                "deadzone" => {
                    c.deadzone = number(words.next()).map_or(c.deadzone, |v| v.clamp(0.0, 0.9));
                }
                "curve" => c.curve = number(words.next()).map_or(c.curve, |v| v.clamp(0.3, 3.0)),
                "full_at" => {
                    c.full_at = number(words.next()).map_or(c.full_at, |v| v.clamp(200.0, 20000.0));
                }
                _ => {
                    if let Some(i) = FUNCTIONS.iter().position(|(n, ..)| *n == name) {
                        let mut keys = [0u8; 2];
                        for (key, word) in keys.iter_mut().zip(words) {
                            let hex = word
                                .strip_prefix("0x")
                                .or_else(|| word.strip_prefix("0X"))
                                .unwrap_or(word);
                            *key = u8::from_str_radix(hex, 16).unwrap_or(0);
                        }
                        c.keys[i] = keys;
                    }
                }
            }
        }
        c
    }

    pub fn text(&self) -> String {
        let mut text = format!(
            "mouse {}\nsensitivity {}\ninvert_y {}\ndeadzone {}\ncurve {}\nfull_at {}\n",
            self.mouse as u8,
            self.sensitivity,
            self.invert_y as u8,
            self.deadzone,
            self.curve,
            self.full_at
        );
        for ((name, _), [a, b]) in FUNCTIONS.iter().zip(self.keys) {
            text.push_str(&format!("{name} {a:02X} {b:02X}\n"));
        }
        text
    }

    pub fn duplicate_labels(&self, slot: usize, vk: u8) -> Vec<&'static str> {
        if vk == 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for m in 0..FUNCTIONS.len() * 2 {
            if m != slot && self.keys[m / 2][m % 2] == vk {
                let label = FUNCTION_LABELS[m / 2];
                if !out.contains(&label) {
                    out.push(label);
                }
            }
        }
        out
    }

    pub fn bound_keys(&self) -> Vec<(PadControl, Vec<u8>)> {
        let count = if self.mouse { 20 } else { 24 };
        (0..count)
            .map(|i| {
                let mut vks = Vec::with_capacity(2);
                for vk in self.keys[i] {
                    if vk != 0 && !vks.contains(&vk) {
                        vks.push(vk);
                    }
                }
                (PAD_CONTROLS[i], vks)
            })
            .collect()
    }
}

pub fn mouse_stick(vx: f32, vy: f32, c: &Controls) -> (f32, f32) {
    let speed = vx.hypot(vy);
    let push = speed * c.sensitivity / c.full_at;
    if push < 0.01 {
        return (0.0, 0.0);
    }
    let shaped = if c.curve == 1.0 {
        push.min(1.0)
    } else {
        push.min(1.0).powf(c.curve)
    };
    let m = c.deadzone + (1.0 - c.deadzone) * shaped;
    let flip = if c.invert_y { 1.0 } else { -1.0 };
    (m * vx / speed, flip * m * vy / speed)
}

fn controls_path(
    controls_file: Option<OsString>,
    semu_home: Option<OsString>,
    local_app_data: Option<OsString>,
) -> io::Result<PathBuf> {
    let non_empty = |v: Option<OsString>| v.filter(|s| !s.is_empty()).map(PathBuf::from);
    non_empty(controls_file)
        .or_else(|| non_empty(semu_home).map(|p| p.join("controls.txt")))
        .or_else(|| non_empty(local_app_data).map(|p| p.join(crate::System::AppPaths::APP_DIR_NAME).join("config").join("controls.txt")))
        .ok_or_else(|| io::Error::other("no controls directory"))
}

pub fn file() -> io::Result<PathBuf> {
    let controls_file = None::<std::ffi::OsString>
        .filter(|s| !s.is_empty())
        .or_else(|| None::<std::ffi::OsString>.filter(|s| !s.is_empty()));
    let home = None::<std::ffi::OsString>
        .filter(|s| !s.is_empty())
        .or_else(|| None::<std::ffi::OsString>.filter(|s| !s.is_empty()));
    let path = controls_path(controls_file, home, crate::System::LaunchOptions::LocalAppData())?;
    ensure_file(path)
}

fn ensure_file(path: PathBuf) -> io::Result<PathBuf> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::File::create_new(&path) {
            Ok(mut f) => f.write_all(Controls::default().text().as_bytes())?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
    }
    Ok(path)
}

pub fn bound_keys() -> Vec<(PadControl, Vec<u8>)> {
    let controls = file()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|text| Controls::parse(&text))
        .unwrap_or_default();
    controls.bound_keys()
}

#[cfg(test)]
mod Tests;

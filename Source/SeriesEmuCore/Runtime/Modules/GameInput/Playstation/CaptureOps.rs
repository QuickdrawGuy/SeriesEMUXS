use super::*;

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Playstation) unsafe extern "system" fn apply_hook(
    pad: *mut std::ffi::c_void,
    list: *const std::ffi::c_void,
) -> u8 {
    let original = ORIGINAL.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    // SAFETY: the slot held this function until [`install_hook`] replaced it.
    let original: unsafe extern "system" fn(*mut std::ffi::c_void, *const std::ffi::c_void) -> u8 =
        unsafe { std::mem::transmute(original) };
    // SAFETY: forwarded from app call.
    let result = unsafe { original(pad, list) };
    if !STOPPING.load(Ordering::Acquire)
        && let Some(base) = crate::Runtime::Runtime::main_image()
    {
        // SAFETY: the list is the title's, and `capture` checks every pointer.
        unsafe { capture(base, list) };
    }
    result
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput::Playstation) unsafe fn capture(base: usize, list: *const std::ffi::c_void) {
    let empty = Triggers::default();
    if list.is_null() {
        *HOOKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = empty;
        return;
    }
    // SAFETY: the title passes this layout.
    let objects =
        unsafe { std::ptr::read_unaligned(list.cast::<*const *const std::ffi::c_void>()) };
    let count = unsafe { std::ptr::read_unaligned((list as *const u8).add(8).cast::<u32>()) };
    if objects.is_null() || count == 0 || count > 64 {
        *HOOKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = empty;
        return;
    }
    let in_image = |address: usize, size: usize| {
        address >= base && address.saturating_add(size) <= base.saturating_add(IMAGE_MAX)
    };
    let mut found = empty;
    for index in 0..count as usize {
        // SAFETY: checked pointer array.
        let object = unsafe { std::ptr::read_unaligned(objects.add(index)) };

        if object.is_null() {
            continue;
        }
        // SAFETY: the object starts with its vtable.
        let vtable = unsafe { std::ptr::read_unaligned(object.cast::<usize>()) };
        if !in_image(vtable, 16) {
            continue;
        }
        // SAFETY: the type getter is the object's second vtable method.
        let getter = unsafe { std::ptr::read_unaligned((vtable as *const usize).add(1)) };
        if !in_image(getter, 1) {
            continue;
        }
        let getter: unsafe extern "system" fn(*const std::ffi::c_void) -> i32 =
            unsafe { std::mem::transmute(getter) };
        // SAFETY: a method of this object's vtable.
        let ty = unsafe { getter(object) };
        // SAFETY: the object has a subtype and parameters at these offsets.
        let subtype =
            unsafe { std::ptr::read_unaligned((object as *const u8).add(8).cast::<u32>()) };
        let params = unsafe {
            let p = (object as *const u8).add(0x10);
            [
                f32::from_bits(std::ptr::read_unaligned(p.cast::<u32>())),
                f32::from_bits(std::ptr::read_unaligned(p.add(4).cast::<u32>())),
                f32::from_bits(std::ptr::read_unaligned(p.add(8).cast::<u32>())),
            ]
        };

        let built = match ty {
            0 => vibration(params[0]),
            10 => vibration(unsafe { *(object as *const u8).add(0x10) } as f32 / 255.0),
            2 => effect_off(),
            _ => effect(ty, params),
        };
        if built[0] == 0 {
            continue;
        }
        if subtype == 0 {
            found.left = built;
        } else {
            found.right = built;
        }
    }
    *HOOKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = found;
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn hat(value: u8) -> u32 {
    match value & 0xF {
        0 => UP,
        1 => UP | RIGHT,
        2 => RIGHT,
        3 => RIGHT | DOWN,
        4 => DOWN,
        5 => DOWN | LEFT,
        6 => LEFT,
        7 => LEFT | UP,
        _ => 0,
    }
}

pub(in crate::Runtime::Modules::GameInput::Playstation) const BUTTONS: [(usize, u8, u32); 11] = [
    (0, 0x10, X),
    (0, 0x20, A),
    (0, 0x40, B),
    (0, 0x80, Y),
    (1, 0x01, LEFT_SHOULDER),
    (1, 0x02, RIGHT_SHOULDER),
    (1, 0x10, VIEW),
    (1, 0x20, MENU),
    (1, 0x40, LEFT_STICK),
    (1, 0x80, RIGHT_STICK),
    (2, 0x02, VIEW),
];

pub(in crate::Runtime::Modules::GameInput) fn parse(pad: Sony, report: &[u8], bluetooth: bool) -> Option<PadState> {
    let (sticks, triggers, buttons) = match (pad, report.first()?, bluetooth) {
        (Sony::DualSense, 0x01, false) => (1, 5, 8),
        (Sony::DualSense, 0x31, true) => (2, 6, 9),
        (Sony::DualSense, 0x01, true) => (1, 8, 5),
        (Sony::DualShock4, 0x01, _) => (1, 8, 5),
        (Sony::DualShock4, 0x11, _) => (3, 10, 7),
        _ => return None,
    };
    if report.len() < sticks + 4 || report.len() < triggers + 2 || report.len() < buttons + 3 {
        return None;
    }
    let bytes = &report[buttons..buttons + 3];

    let axis = |v: u8| ((f32::from(v) - 127.5) / 127.5).clamp(-1.0, 1.0);
    Some(PadState {
        buttons: BUTTONS
            .iter()
            .filter(|&&(byte, mask, _)| bytes[byte] & mask != 0)
            .fold(hat(bytes[0]), |all, &(_, _, bit)| all | bit),
        left_trigger: f32::from(report[triggers]) / 255.0,
        right_trigger: f32::from(report[triggers + 1]) / 255.0,
        left_x: axis(report[sticks]),
        left_y: -axis(report[sticks + 1]),
        right_x: axis(report[sticks + 2]),
        right_y: -axis(report[sticks + 3]),
    })
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn mac(pairing: &[u8]) -> Option<[u8; 6]> {
    let mac: [u8; 6] = pairing.get(1..7)?.try_into().ok()?;
    (mac != [0; 6]).then_some(mac)
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn serial_mac(serial: &str) -> Option<[u8; 6]> {
    let digits: Vec<u8> = serial
        .bytes()
        .filter(|c| !matches!(c, b':' | b'-'))
        .map(|c| char::from(c).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    if digits.len() != 12 {
        return None;
    }
    let mut mac = [0u8; 6];

    for (byte, pair) in mac.iter_mut().rev().zip(digits.chunks(2)) {
        *byte = pair[0] << 4 | pair[1];
    }
    (mac != [0; 6]).then_some(mac)
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn dongle_empty(report: &[u8]) -> bool {
    report.len() >= 64 && report[0] == 0x01 && report[31] & 0x04 != 0
}

pub(in crate::Runtime::Modules::GameInput::Playstation) fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for byte in parts.iter().flat_map(|p| p.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

#[cfg(test)]
pub(in crate::Runtime::Modules::GameInput) fn rumble_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
) -> Vec<u8> {
    rumble_report_with_lightbar(pad, bluetooth, length, low, high, triggers, None)
}

pub(in crate::Runtime::Modules::GameInput) fn rumble_report_with_lightbar(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
) -> Vec<u8> {
    let (low, high) = ((low >> 8) as u8, (high >> 8) as u8);

    let min_usb = if pad == Sony::DualSense { 48 } else { 32 };
    let mut r = vec![0u8; if bluetooth { 78 } else { length.max(min_usb) }];

    let common = match (pad, bluetooth) {
        (Sony::DualSense, false) => {
            r[0] = 0x02;
            1
        }
        (Sony::DualSense, true) => {
            r[0] = 0x31;
            r[1] = 0x00;
            r[2] = 0x10;
            3
        }
        (Sony::DualShock4, false) => {
            r[0] = 0x05;
            1
        }
        (Sony::DualShock4, true) => {
            r[0] = 0x11;
            r[1] = 0xC0;
            3
        }
    };

    r[common] = match pad {
        Sony::DualSense => 0x03,
        Sony::DualShock4 => 0x01,
    };
    let motors = match pad {
        Sony::DualSense => common + 2,
        Sony::DualShock4 => common + 3,
    };
    r[motors] = high;
    r[motors + 1] = low;
    if pad == Sony::DualSense {
        if triggers.right[0] != 0 {
            r[common] |= 0x04;
            r[common + 10..common + 21].copy_from_slice(&triggers.right);
        }
        if triggers.left[0] != 0 {
            r[common] |= 0x08;
            r[common + 21..common + 32].copy_from_slice(&triggers.left);
        }
        if let Some([red, green, blue]) = lightbar
            && r.len() > common + 46
        {
            r[common + 1] |= 0x04;
            r[common + 38] |= 0x02;
            r[common + 41] = 0x02;
            r[common + 44] = red;
            r[common + 45] = green;
            r[common + 46] = blue;
        }
    }
    if bluetooth {
        let crc = crc32(&[&[0xA2], &r[..74]]);
        r[74..].copy_from_slice(&crc.to_le_bytes());
        r.resize(length.max(78), 0);
    }
    r
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::Runtime::Modules::GameInput) enum Mode {
    Off,
    Auto,
    Both,
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput) fn mode() -> Mode {
    static MODE: std::sync::LazyLock<Mode> = std::sync::LazyLock::new(|| {
        let raw = None::<String>;
        match raw.as_deref().map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("0") || v.eq_ignore_ascii_case("off") => Mode::Off,
            Some(v) if v.eq_ignore_ascii_case("1") || v.eq_ignore_ascii_case("both") => Mode::Both,
            _ => Mode::Auto,
        }
    });
    *MODE
}

#[cfg(windows)]
pub(in crate::Runtime::Modules::GameInput) fn present() -> bool {
    mode() != Mode::Off
        && hid_paths()
            .iter()
            .any(|path| in_path(&String::from_utf16_lossy(path)).is_some())
}

pub(in crate::Runtime::Modules::GameInput) fn in_path(path: &str) -> Option<Sony> {
    let path = path.to_ascii_lowercase();
    let hex = |key: &str| -> Option<u16> {
        let at = path.find(key)? + key.len();
        u16::from_str_radix(path.get(at..at + 4)?, 16).ok()
    };
    let vendor = hex("vid_").or_else(|| hex("vid&0002"))?;
    let product = hex("pid_").or_else(|| hex("pid&"))?;
    Sony::of(vendor, product)
}

pub(in crate::Runtime::Modules::GameInput) fn slots(
    mode: Mode,
    mut xinput: [Option<PadState>; super::super::PADS],
    assigned: &mut [Option<u64>; super::super::PADS],
    hid: impl FnOnce() -> Vec<(u64, PadState)>,
) -> [Option<PadState>; super::super::PADS] {
    if mode == Mode::Off || mode == Mode::Auto && xinput.iter().any(Option::is_some) {
        assigned.fill(None);
        return xinput;
    }
    let pads = hid();
    for (slot, owner) in xinput.iter_mut().zip(assigned.iter_mut()) {
        if slot.is_none()
            && let Some((_, state)) = pads.iter().find(|(id, _)| Some(*id) == *owner)
        {
            *slot = Some(*state);
        } else {
            *owner = None;
        }
    }
    for (id, state) in pads {
        if assigned.contains(&Some(id)) {
            continue;
        }
        let Some(slot) = xinput.iter().position(Option::is_none) else {
            break;
        };
        xinput[slot] = Some(state);
        assigned[slot] = Some(id);
    }
    xinput
}

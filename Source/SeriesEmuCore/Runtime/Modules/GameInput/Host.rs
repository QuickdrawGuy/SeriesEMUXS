use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
};
use windows_sys::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
    XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
    XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB,
    XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START,
    XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XINPUT_VIBRATION, XInputGetState,
    XInputSetState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId,
};

use super::*;

const EMPTY_SLOT_RECHECK: Duration = Duration::from_secs(1);

static CONNECTED: [std::sync::atomic::AtomicBool; PADS] =
    [const { std::sync::atomic::AtomicBool::new(false) }; PADS];

const TRIGGER_DOWN: u8 = 128;

fn empty_slots() {
    for (slot, connected) in CONNECTED.iter().enumerate() {
        if connected.load(Ordering::Relaxed) {
            continue;
        }
        let mut state = XINPUT_STATE::default();
        let asked = Instant::now();
        // SAFETY: room for the state.
        let found = unsafe { XInputGetState(slot as u32, &mut state) } == 0;
        Stats::get_state(asked.elapsed(), false);
        connected.store(found, Ordering::Relaxed);
    }
}

const BUTTONS: [(u16, u32); 14] = [
    (XINPUT_GAMEPAD_START, MENU),
    (XINPUT_GAMEPAD_BACK, VIEW),
    (XINPUT_GAMEPAD_A, A),
    (XINPUT_GAMEPAD_B, B),
    (XINPUT_GAMEPAD_X, X),
    (XINPUT_GAMEPAD_Y, Y),
    (XINPUT_GAMEPAD_DPAD_UP, UP),
    (XINPUT_GAMEPAD_DPAD_DOWN, DOWN),
    (XINPUT_GAMEPAD_DPAD_LEFT, LEFT),
    (XINPUT_GAMEPAD_DPAD_RIGHT, RIGHT),
    (XINPUT_GAMEPAD_LEFT_SHOULDER, LEFT_SHOULDER),
    (XINPUT_GAMEPAD_RIGHT_SHOULDER, RIGHT_SHOULDER),
    (XINPUT_GAMEPAD_LEFT_THUMB, LEFT_STICK),
    (XINPUT_GAMEPAD_RIGHT_THUMB, RIGHT_STICK),
];

pub(super) fn convert(pad: &XINPUT_GAMEPAD) -> PadState {
    let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
    PadState {
        buttons: BUTTONS
            .iter()
            .filter(|(host, _)| pad.wButtons & host != 0)
            .fold(0, |all, (_, bit)| all | bit),
        left_trigger: f32::from(pad.bLeftTrigger) / 255.0,
        right_trigger: f32::from(pad.bRightTrigger) / 255.0,
        left_x: stick(pad.sThumbLX),
        left_y: stick(pad.sThumbLY),
        right_x: stick(pad.sThumbRX),
        right_y: stick(pad.sThumbRY),
    }
}

pub(super) fn xinput_buttons(buttons: u32) -> u16 {
    BUTTONS
        .iter()
        .filter(|(_, bit)| buttons & bit != 0)
        .fold(0, |all, (host, _)| all | host)
}

static PS_SLOT_IDS: [AtomicU64; PADS] = [const { AtomicU64::new(u64::MAX) }; PADS];

#[derive(Default)]
pub(super) struct Host {
    packets: Packets,
    merged: [Option<PadState>; PADS],
    hid_slots: [Option<u64>; PADS],
    hid_prev: [Option<PadState>; PADS],
    hid_changes: [u32; PADS],
}

impl Source for Host {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        static EMPTY: std::sync::Once = std::sync::Once::new();
        EMPTY.call_once(|| {
            empty_slots();
            std::thread::spawn(|| {
                crate::Profiling::thread_name("gameinput: empty slots");
                loop {
                    std::thread::sleep(EMPTY_SLOT_RECHECK);
                    empty_slots();
                }
            });
        });
        if slot == 0 {
            let mut xinput = [None; PADS];
            for (i, out) in xinput.iter_mut().enumerate() {
                if !CONNECTED[i].load(Ordering::Relaxed) {
                    continue;
                }
                let mut state = XINPUT_STATE::default();
                let asked = Instant::now();
                // SAFETY: room for the state.
                let failed = unsafe { XInputGetState(i as u32, &mut state) } != 0;
                Stats::get_state(asked.elapsed(), !failed);
                if !failed {
                    let down = u32::from(state.Gamepad.wButtons)
                        | (u32::from(state.Gamepad.bLeftTrigger >= TRIGGER_DOWN) << 16)
                        | (u32::from(state.Gamepad.bRightTrigger >= TRIGGER_DOWN) << 17);
                    let pad = convert(&state.Gamepad);
                    self.packets.read(i, state.dwPacketNumber, down, &pad);
                    *out = Some(pad);
                } else {
                    CONNECTED[i].store(false, Ordering::Relaxed);
                    self.packets.gone(i);
                }
            }
            self.merged = super::Playstation::slots(
                super::Playstation::mode(),
                xinput,
                &mut self.hid_slots,
                super::Playstation::pads,
            );
            for i in 0..PADS {
                let ps_id = self.hid_slots[i];
                PS_SLOT_IDS[i].store(ps_id.unwrap_or(u64::MAX), Ordering::Relaxed);
                if ps_id.is_some() {
                    if let Some(pad) = self.merged[i] {
                        if self.hid_prev[i] != Some(pad) {
                            self.hid_prev[i] = Some(pad);
                            self.hid_changes[i] = self.hid_changes[i].wrapping_add(1);
                        }
                        let down = u32::from(xinput_buttons(pad.buttons))
                            | (u32::from(pad.left_trigger >= 0.5) << 16)
                            | (u32::from(pad.right_trigger >= 0.5) << 17);
                        self.packets.read(i, self.hid_changes[i], down, &pad);
                    }
                } else {
                    if self.hid_prev[i].take().is_some() && xinput[i].is_none() {
                        self.packets.gone(i);
                    }
                }
            }
        }
        self.merged[slot]
    }

    fn keys(&mut self) -> Vec<KeyState> {
        keys()
    }

    fn rumbler(&self) -> Rumbler {
        Box::new(|slot, low, high| {
            let ps_id = PS_SLOT_IDS[slot].load(Ordering::Relaxed);
            if ps_id != u64::MAX {
                super::Playstation::rumble(ps_id, low, high);
                return;
            }
            let speeds = XINPUT_VIBRATION {
                wLeftMotorSpeed: low,
                wRightMotorSpeed: high,
            };
            let asked = Instant::now();
            // SAFETY: a valid vibration; an empty slot just fails.
            unsafe { XInputSetState(slot as u32, &speeds) };
            Stats::set_state(asked.elapsed());
        })
    }
}

pub(super) fn keys() -> Vec<KeyState> {
    let mut down = Vec::new();
    if focused() {
        let held: Vec<u8> = (0x08..=0xFE_u8)
            .filter(|vk| !(0x10..=0x12).contains(vk) && !down.contains(vk))
            // SAFETY: plain queries.
            .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
            .collect();
        down.extend(held);
    }
    down.into_iter()
        .map(|vk| KeyState {
            // SAFETY: plain query.
            scan_code: unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) },
            virtual_key: vk,

            ..Default::default()
        })
        .collect()
}

fn focused() -> bool {
    let mut process = 0;
    // SAFETY: plain queries; a null window gives process 0.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
        process == GetCurrentProcessId()
    }
}

use super::*;

pub fn playstation_pad_present() -> bool {
    Playstation::icons_selected_from_env()
}

pub fn playstation_connected() -> bool {
    Playstation::present()
}

pub fn install_dualsense_triggers() {
    Playstation::install_hook();
}

pub fn stop_rumble() {
    Playstation::stop_rumble_and_wait();
}

pub fn reset_dualsense_triggers() {
    Playstation::reset_triggers();
}

pub const DEVICE_DISCONNECTED: HRESULT = 0x838A_0001_u32 as i32;

pub const DEVICE_NOT_FOUND: HRESULT = 0x838A_0002_u32 as i32;

pub const READING_NOT_FOUND: HRESULT = 0x838A_0003_u32 as i32;

pub const REFERENCE_TOO_OLD: HRESULT = 0x838A_0004_u32 as i32;

pub(in crate::Runtime::Modules::GameInput) const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;

pub(in crate::Runtime::Modules::GameInput) const KEYBOARD_KIND: u32 = 0x10;

pub(in crate::Runtime::Modules::GameInput) const GAMEPAD_KIND: u32 = 0x4_0000;

pub(in crate::Runtime::Modules::GameInput) const STATUS_CONNECTED: u32 = 0x3;

pub(in crate::Runtime::Modules::GameInput) const ASYNC_ENUMERATION: u32 = 1;

pub(in crate::Runtime::Modules::GameInput) const MENU: u32 = 0x1;

pub(in crate::Runtime::Modules::GameInput) const VIEW: u32 = 0x2;

pub(in crate::Runtime::Modules::GameInput) const A: u32 = 0x4;

pub(in crate::Runtime::Modules::GameInput) const B: u32 = 0x8;

pub(in crate::Runtime::Modules::GameInput) const X: u32 = 0x10;

pub(in crate::Runtime::Modules::GameInput) const Y: u32 = 0x20;

pub(in crate::Runtime::Modules::GameInput) const UP: u32 = 0x40;

pub(in crate::Runtime::Modules::GameInput) const DOWN: u32 = 0x80;

pub(in crate::Runtime::Modules::GameInput) const LEFT: u32 = 0x100;

pub(in crate::Runtime::Modules::GameInput) const RIGHT: u32 = 0x200;

pub(in crate::Runtime::Modules::GameInput) const LEFT_SHOULDER: u32 = 0x400;

pub(in crate::Runtime::Modules::GameInput) const RIGHT_SHOULDER: u32 = 0x800;

pub(in crate::Runtime::Modules::GameInput) const LEFT_STICK: u32 = 0x1000;

pub(in crate::Runtime::Modules::GameInput) const RIGHT_STICK: u32 = 0x2000;

pub(in crate::Runtime::Modules::GameInput) const PADS: usize = 4;

pub(in crate::Runtime::Modules::GameInput) const FALLBACK: usize = PADS;

pub(in crate::Runtime::Modules::GameInput) const KEYBOARD: usize = PADS + 1;

pub(in crate::Runtime::Modules::GameInput) const DEVICES: usize = PADS + 2;

pub(in crate::Runtime::Modules::GameInput) const HISTORY: usize = 256;

pub(in crate::Runtime::Modules::GameInput) const POLL: Duration = Duration::from_millis(8);

pub(in crate::Runtime::Modules::GameInput) const FAST_POLL: Duration = Duration::from_millis(4);

pub(in crate::Runtime::Modules::GameInput) const FRESH_FALLBACK_MIN_US: u64 = 4_000;

pub(in crate::Runtime::Modules) fn fast_input() -> bool {
    static FAST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FAST.get_or_init(|| None::<std::ffi::OsString>.is_none_or(|v| v != "0"))
}

pub(in crate::Runtime::Modules::GameInput) fn poll_interval_for(fast: bool) -> Duration {
    if fast { FAST_POLL } else { POLL }
}

pub(in crate::Runtime::Modules::GameInput) fn one_pad() -> bool {
    None::<std::ffi::OsString>.is_none_or(|v| v != "0")
}

pub(in crate::Runtime::Modules::GameInput) const FALLBACK_BUTTONS: [(u8, u32); 14] = [
    (0x1B, MENU),
    (0x09, VIEW),
    (0x0D, A),
    (0x08, B),
    (b'X', X),
    (b'Y', Y),
    (0x26, UP),
    (0x28, DOWN),
    (0x25, LEFT),
    (0x27, RIGHT),
    (b'Q', LEFT_SHOULDER),
    (b'E', RIGHT_SHOULDER),
    (b'F', LEFT_STICK),
    (b'H', RIGHT_STICK),
];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::Runtime::Modules::GameInput) struct PadState {
    pub(in crate::Runtime::Modules::GameInput) buttons: u32,
    pub(in crate::Runtime::Modules::GameInput) left_trigger: f32,
    pub(in crate::Runtime::Modules::GameInput) right_trigger: f32,
    pub(in crate::Runtime::Modules::GameInput) left_x: f32,
    pub(in crate::Runtime::Modules::GameInput) left_y: f32,
    pub(in crate::Runtime::Modules::GameInput) right_x: f32,
    pub(in crate::Runtime::Modules::GameInput) right_y: f32,
}

impl PadState {
    pub(in crate::Runtime::Modules::GameInput) fn pressed(&self) -> bool {
        self.buttons != 0
            || [
                self.left_trigger,
                self.right_trigger,
                self.left_x,
                self.left_y,
                self.right_x,
                self.right_y,
            ]
            .iter()
            .any(|v| v.abs() > 0.25)
    }
}

pub(in crate::Runtime::Modules::GameInput) static HOST_PAD_USED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(in crate::Runtime::Modules::GameInput) static HOST_PACKETS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];

pub(in crate::Runtime::Modules::GameInput) static HOST_PACKET_STEPS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];

#[derive(Default)]
pub(in crate::Runtime::Modules::GameInput) struct Packets {
    pub(in crate::Runtime::Modules::GameInput) packet: [Option<u32>; PADS],

    pub(in crate::Runtime::Modules::GameInput) down: [u32; PADS],
}

impl Packets {
    pub(in crate::Runtime::Modules::GameInput) fn read(&mut self, slot: usize, packet: u32, down: u32, pad: &PadState) {
        let steps = self.packet[slot].map_or(0, |before| packet.wrapping_sub(before));
        if self.packet[slot] != Some(packet) {
            self.packet[slot] = Some(packet);
            HOST_PACKETS[slot].fetch_add(1, Ordering::Relaxed);
            HOST_PACKET_STEPS[slot].fetch_add(u64::from(steps), Ordering::Relaxed);
        }

        if down != self.down[slot] {
            tracing::debug!(
                "input edge: host slot {slot} buttons {:#06x} -> {:#06x}, triggers down (left, right) {:?} -> {:?}, \
                 packet number up {steps}",
                self.down[slot] & 0xffff,
                down & 0xffff,
                (self.down[slot] >> 16 & 1, self.down[slot] >> 17 & 1),
                (down >> 16 & 1, down >> 17 & 1),
            );
            self.down[slot] = down;
        }
        if !HOST_PAD_USED.load(Ordering::Relaxed) && pad.pressed() {
            HOST_PAD_USED.store(true, Ordering::Relaxed);
            tracing::debug!(
                slot,
                "input: a host pad is in use, the keyboard no longer presses the pads"
            );
        }
    }

    pub(in crate::Runtime::Modules::GameInput) fn gone(&mut self, slot: usize) {
        self.packet[slot] = None;
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::Runtime::Modules::GameInput) struct KeyState {
    pub(in crate::Runtime::Modules::GameInput) scan_code: u32,
    pub(in crate::Runtime::Modules::GameInput) code_point: u32,
    pub(in crate::Runtime::Modules::GameInput) virtual_key: u8,
    pub(in crate::Runtime::Modules::GameInput) dead_key: bool,
}

const _: () = assert!(size_of::<KeyState>() == 12 && size_of::<PadState>() == 28);

pub(in crate::Runtime::Modules::GameInput) trait Source: Send {
    fn pad(&mut self, slot: usize) -> Option<PadState>;

    fn keys(&mut self) -> Vec<KeyState>;

    fn rumbler(&self) -> Rumbler;
}

pub(in crate::Runtime::Modules::GameInput) type Rumbler = Box<dyn FnMut(usize, u16, u16) + Send>;

pub(in crate::Runtime::Modules::GameInput) fn fallback(keys: &[KeyState]) -> PadState {
    match Mouse::mnk_backend() {
        Mouse::MnkBackend::SemuKbm | Mouse::MnkBackend::Mapper => KbmInput::sample(keys),
        Mouse::MnkBackend::Standard => Mouse::mnk_pad(keys),
        Mouse::MnkBackend::Off => fixed_fallback(keys),
    }
}

pub(in crate::Runtime::Modules::GameInput) fn fixed_fallback(keys: &[KeyState]) -> PadState {
    let on = |vk: u8| {
        if keys.iter().any(|k| k.virtual_key == vk) {
            1.0
        } else {
            0.0
        }
    };
    PadState {
        buttons: FALLBACK_BUTTONS
            .iter()
            .filter(|(vk, _)| on(*vk) != 0.0)
            .fold(0, |all, (_, bit)| all | bit),
        left_trigger: on(b'Z'),
        right_trigger: on(b'C'),
        left_x: on(b'D') - on(b'A'),
        left_y: on(b'W') - on(b'S'),
        right_x: on(b'L') - on(b'J'),
        right_y: on(b'I') - on(b'K'),
    }
}

pub(in crate::Runtime::Modules::GameInput) fn merged(a: PadState, b: PadState) -> PadState {
    let further = |x: f32, y: f32| if y.abs() > x.abs() { y } else { x };
    PadState {
        buttons: a.buttons | b.buttons,
        left_trigger: further(a.left_trigger, b.left_trigger),
        right_trigger: further(a.right_trigger, b.right_trigger),
        left_x: further(a.left_x, b.left_x),
        left_y: further(a.left_y, b.left_y),
        right_x: further(a.right_x, b.right_x),
        right_y: further(a.right_y, b.right_y),
    }
}

pub(in crate::Runtime::Modules::GameInput) fn perf_key(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    const F9: u8 = 0x78;
    static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let held = keys.iter().any(|k| k.virtual_key == F9);
    if HELD.swap(held, Ordering::Relaxed) != held && held {
        crate::Graphics::Overlay::Perf::toggle();
    }
    keys.retain(|k| k.virtual_key != F9);
    keys
}

pub(in crate::Runtime::Modules::GameInput) fn menu_input(
    pads: [Option<PadState>; PADS],
    keys: Vec<KeyState>,
) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    use crate::Runtime::Settings as menu;

    const KEYS: [(u8, u32); 12] = [
        (0x70, menu::TOGGLE),
        (0x79, menu::TOGGLE),
        (0x76, menu::FIRST_PERSON),
        (0x26, menu::UP),
        (0x28, menu::DOWN),
        (0x25, menu::LEFT),
        (0x27, menu::RIGHT),
        (0x0D, menu::CONFIRM),
        (0x1B, menu::BACK),
        (0x09, menu::NEXT_PAGE),
        (0x21, menu::PREV_PAGE),
        (0x22, menu::NEXT_PAGE),
    ];
    const BUTTONS: [(u32, u32); 8] = [
        (UP, menu::UP),
        (DOWN, menu::DOWN),
        (LEFT, menu::LEFT),
        (RIGHT, menu::RIGHT),
        (A, menu::CONFIRM),
        (B, menu::BACK),
        (LEFT_SHOULDER, menu::PREV_PAGE),
        (RIGHT_SHOULDER, menu::NEXT_PAGE),
    ];
    let mut held = KEYS
        .iter()
        .filter(|(vk, _)| keys.iter().any(|k| k.virtual_key == *vk))
        .fold(0, |all, (_, action)| all | action);
    for pad in pads.iter().flatten() {
        const CHORD_VIEW_MENU: u32 = VIEW | MENU;
        const CHORD_BUMPERS_VIEW: u32 = LEFT_SHOULDER | RIGHT_SHOULDER | VIEW;
        if (pad.buttons & CHORD_VIEW_MENU) == CHORD_VIEW_MENU
            || (pad.buttons & CHORD_BUMPERS_VIEW) == CHORD_BUMPERS_VIEW
        {
            held |= menu::TOGGLE;
        }
        held |= BUTTONS
            .iter()
            .filter(|(bit, _)| pad.buttons & bit != 0)
            .fold(0, |all, (_, action)| all | action);

        for (on, action) in [
            (pad.left_y > 0.5, menu::UP),
            (pad.left_y < -0.5, menu::DOWN),
            (pad.left_x < -0.5, menu::LEFT),
            (pad.left_x > 0.5, menu::RIGHT),
        ] {
            if on {
                held |= action;
            }
        }
    }
    let anything = !keys.is_empty() || pads.iter().flatten().any(PadState::pressed);
    if menu::input(held, anything) {
        (pads.map(|p| p.map(|_| PadState::default())), Vec::new())
    } else {
        (pads, keys)
    }
}

pub(in crate::Runtime::Modules::GameInput) fn held_at_menu(
    (pads, keys): ([Option<PadState>; PADS], Vec<KeyState>),
) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    if crate::Graphics::Pipeline::holding_input() {
        (pads.map(|p| p.map(|_| PadState::default())), Vec::new())
    } else {
        (pads, keys)
    }
}

#[repr(C)]
pub(in crate::Runtime::Modules::GameInput) struct Table<const N: usize>(pub(in crate::Runtime::Modules::GameInput) [*const (); N]);

// SAFETY: function addresses only.
unsafe impl<const N: usize> Sync for Table<N> {}

#[repr(C)]
pub struct Object {
    pub(in crate::Runtime::Modules::GameInput) vtable: &'static Table<22>,
    pub(in crate::Runtime::Modules::GameInput) hub: *const Hub,
}

#[repr(C)]
pub struct Device {
    pub(in crate::Runtime::Modules::GameInput) vtable: &'static Table<21>,
    pub(in crate::Runtime::Modules::GameInput) hub: *const Hub,
    pub(in crate::Runtime::Modules::GameInput) index: usize,
    pub(in crate::Runtime::Modules::GameInput) info: DeviceInfo,
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
pub(in crate::Runtime::Modules::GameInput) struct DeviceInfo {
    pub(in crate::Runtime::Modules::GameInput) size: u32,
    pub(in crate::Runtime::Modules::GameInput) vendor: u16,
    pub(in crate::Runtime::Modules::GameInput) product: u16,
    pub(in crate::Runtime::Modules::GameInput) revision: u16,
    pub(in crate::Runtime::Modules::GameInput) interface: u8,
    pub(in crate::Runtime::Modules::GameInput) collection: u8,
    pub(in crate::Runtime::Modules::GameInput) usage: [u16; 2],
    pub(in crate::Runtime::Modules::GameInput) versions: [u16; 8],
    pub(in crate::Runtime::Modules::GameInput) id: [u8; 32],
    pub(in crate::Runtime::Modules::GameInput) root_id: [u8; 32],
    pub(in crate::Runtime::Modules::GameInput) family: i32,
    pub(in crate::Runtime::Modules::GameInput) capabilities: u32,
    pub(in crate::Runtime::Modules::GameInput) supported_input: u32,
    pub(in crate::Runtime::Modules::GameInput) rumble_motors: u32,

    pub(in crate::Runtime::Modules::GameInput) rest: [u64; 26],
}

const _: () = assert!(std::mem::offset_of!(DeviceInfo, id) == 0x20);

pub(in crate::Runtime::Modules::GameInput) fn kind(index: usize) -> u32 {
    if index == KEYBOARD {
        KEYBOARD_KIND
    } else {
        GAMEPAD_KIND
    }
}

impl Device {
    pub(in crate::Runtime::Modules::GameInput) fn new(index: usize) -> Device {
        let mut id = [0; 32];
        id[..4].copy_from_slice(b"semu");
        id[31] = index as u8 + 1;
        let info = DeviceInfo {
            size: size_of::<DeviceInfo>() as u32,
            id,
            root_id: id,
            supported_input: kind(index),

            rumble_motors: if index <= FALLBACK {
                if Playstation::enabled() { 0xF } else { 0x3 }
            } else {
                0
            },
            ..Default::default()
        };
        Device {
            vtable: &DEVICE,
            hub: std::ptr::null(),
            index,
            info,
        }
    }

    pub(in crate::Runtime::Modules::GameInput) fn hub(&self) -> &'static Hub {
        // SAFETY: set by `Hub::new`; hubs are never freed.
        unsafe { &*self.hub }
    }
}

#[derive(PartialEq)]
pub(in crate::Runtime::Modules::GameInput) enum Value {
    Pad(PadState),
    Keys(Vec<KeyState>),
}

#[repr(C)]
pub struct Reading {
    pub(in crate::Runtime::Modules::GameInput) vtable: &'static Table<25>,
    pub(in crate::Runtime::Modules::GameInput) refs: AtomicU32,
    pub(in crate::Runtime::Modules::GameInput) device: *const Device,
    pub(in crate::Runtime::Modules::GameInput) sequence: u64,
    pub(in crate::Runtime::Modules::GameInput) timestamp: u64,
    pub(in crate::Runtime::Modules::GameInput) value: Value,
}

impl Reading {
    pub(in crate::Runtime::Modules::GameInput) fn kind(&self) -> u32 {
        match self.value {
            Value::Pad(_) => GAMEPAD_KIND,
            Value::Keys(_) => KEYBOARD_KIND,
        }
    }
}

pub(in crate::Runtime::Modules::GameInput) struct Ref(pub(in crate::Runtime::Modules::GameInput) NonNull<Reading>);

impl Ref {
    pub(in crate::Runtime::Modules::GameInput) fn new(reading: Reading) -> Ref {
        Ref(NonNull::from(Box::leak(Box::new(reading))))
    }

    pub(in crate::Runtime::Modules::GameInput) fn share(&self) -> *const Reading {
        reading_add_ref(self.0.as_ptr());
        self.0.as_ptr()
    }
}

impl Deref for Ref {
    type Target = Reading;
    fn deref(&self) -> &Reading {
        // SAFETY: we hold a reference, so it is alive.
        unsafe { self.0.as_ref() }
    }
}

impl Drop for Ref {
    fn drop(&mut self) {
        reading_release(self.0.as_ptr());
    }
}

pub(in crate::Runtime::Modules::GameInput) type DeviceCallback = extern "system" fn(u64, *mut c_void, *const Device, u64, u32, u32);

#[derive(Clone, Copy)]
pub(in crate::Runtime::Modules::GameInput) struct Registration {
    pub(in crate::Runtime::Modules::GameInput) token: u64,

    pub(in crate::Runtime::Modules::GameInput) device: usize,
    pub(in crate::Runtime::Modules::GameInput) kind: u32,
    pub(in crate::Runtime::Modules::GameInput) status: u32,
    pub(in crate::Runtime::Modules::GameInput) context: usize,
    pub(in crate::Runtime::Modules::GameInput) callback: DeviceCallback,
}

impl Registration {
    pub(in crate::Runtime::Modules::GameInput) fn matches(&self, devices: &[Device; DEVICES], index: usize) -> bool {
        kind(index) & self.kind != 0
            && (self.device == 0 || self.device == &devices[index] as *const Device as usize)
    }

    pub(in crate::Runtime::Modules::GameInput) fn event(&self, device: usize, timestamp: u64, current: u32, previous: u32) -> Event {
        Event {
            registration: *self,
            device,
            timestamp,
            current,
            previous,
        }
    }
}

pub(in crate::Runtime::Modules::GameInput) struct Event {
    pub(in crate::Runtime::Modules::GameInput) registration: Registration,
    pub(in crate::Runtime::Modules::GameInput) device: usize,
    pub(in crate::Runtime::Modules::GameInput) timestamp: u64,
    pub(in crate::Runtime::Modules::GameInput) current: u32,
    pub(in crate::Runtime::Modules::GameInput) previous: u32,
}

#[derive(Default)]
pub(in crate::Runtime::Modules::GameInput) struct Slot {
    pub(in crate::Runtime::Modules::GameInput) connected: bool,
    pub(in crate::Runtime::Modules::GameInput) sequence: u64,
    pub(in crate::Runtime::Modules::GameInput) history: VecDeque<Ref>,
}

pub(in crate::Runtime::Modules::GameInput) struct State {
    pub(in crate::Runtime::Modules::GameInput) slots: [Slot; DEVICES],
    pub(in crate::Runtime::Modules::GameInput) callbacks: Vec<Registration>,

    pub(in crate::Runtime::Modules::GameInput) pending: Vec<Event>,

    pub(in crate::Runtime::Modules::GameInput) running: Vec<(u64, ThreadId)>,

    pub(in crate::Runtime::Modules::GameInput) last_pads: [Option<PadState>; PADS],

    pub(in crate::Runtime::Modules::GameInput) last_fallback_us: u64,

    /// The keyboard's and mouse's short presses, kept until the title reads them.
    pub(in crate::Runtime::Modules::GameInput) taps: super::Taps::Taps,
}

pub struct Hub {
    pub(in crate::Runtime::Modules::GameInput) object: Object,
    pub(in crate::Runtime::Modules::GameInput) devices: [Device; DEVICES],

    pub(in crate::Runtime::Modules::GameInput) source: Mutex<Box<dyn Source>>,

    pub(in crate::Runtime::Modules::GameInput) rumbler: Mutex<Rumbler>,

    pub(in crate::Runtime::Modules::GameInput) rumble: [AtomicU64; PADS],

    pub(in crate::Runtime::Modules::GameInput) connected_pads: AtomicU8,

    pub(in crate::Runtime::Modules::GameInput) one_pad: bool,
    pub(in crate::Runtime::Modules::GameInput) state: Mutex<State>,

    pub(in crate::Runtime::Modules::GameInput) returned: Condvar,
}

pub(in crate::Runtime::Modules::GameInput) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// SAFETY: the back pointers are set before the hub is shared and never

unsafe impl Send for Hub {}

// SAFETY: as above.
unsafe impl Sync for Hub {}

pub(in crate::Runtime::Modules::GameInput) static START: LazyLock<Instant> = LazyLock::new(Instant::now);

pub(in crate::Runtime::Modules::GameInput) fn now() -> u64 {
    START.elapsed().as_micros() as u64
}

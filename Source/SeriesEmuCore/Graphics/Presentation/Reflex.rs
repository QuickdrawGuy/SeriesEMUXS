use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use windows::core::Interface;

const INITIALIZE: u32 = 0x0150_E828;
const SET_SLEEP_MODE: u32 = 0xAC1C_A9E0;
const SLEEP: u32 = 0x852C_D1D2;
const SET_LATENCY_MARKER: u32 = 0xD998_4C05;

#[repr(C)]
struct SleepMode {
    version: u32,
    low_latency: u8,
    boost: u8,

    minimum_interval_us: u32,
    use_markers: u8,
    use_min_queue_time: u8,
    reserved: [u8; 30],
}

#[repr(C)]
struct Marker {
    version: u32,
    frame: u64,
    kind: u32,
    reserved0: u64,
    reserved: [u8; 56],
}

const _: () = assert!(size_of::<SleepMode>() == 44 && size_of::<Marker>() == 88);

const fn version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

#[derive(Clone, Copy)]
#[repr(u32)]
enum Kind {
    SimulationStart = 0,
    SimulationEnd = 1,
    SubmitStart = 2,
    SubmitEnd = 3,
    PresentStart = 4,
    PresentEnd = 5,
}

struct Api {
    device: usize,
    set_sleep_mode: unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32,
    sleep: unsafe extern "C" fn(*mut c_void) -> i32,
    marker: unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Mode {
    Off = 0,
    On = 1,

    Boost = 2,
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

static WANTED: AtomicU8 = AtomicU8::new(Mode::On as u8);
static GIVEN: AtomicU8 = AtomicU8::new(NONE);
static GIVEN_INTERVAL_US: AtomicU32 = AtomicU32::new(u32::MAX);
static ACTIVE: AtomicBool = AtomicBool::new(false);
const NONE: u8 = u8::MAX;

/// The mode asked for and the frame-limit interval given to Reflex (none: no
/// frame-rate limit of Reflex's own).
fn wanted_effective() -> (u8, u32) {
    if launcher_off() && crate::Graphics::DlssFrameGen::asked() == 0 {
        return (Mode::Off as u8, 0);
    }
    (WANTED.load(Relaxed), 0)
}

/// Reflex turned off in the launcher. Frame generation needs Reflex, so while it is
/// asked for the in-game mode stands.
fn launcher_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    *OFF.get_or_init(|| {
        crate::System::LaunchOptions::Get(crate::System::LaunchOptions::LaunchOption::Reflex)
            .is_some_and(|v| v.trim() == "0")
    })
}

pub fn set(mode: Mode) {
    WANTED.store(mode as u8, Relaxed);
}

pub fn status() -> String {
    let (wanted, _) = wanted_effective();
    if GIVEN.load(Relaxed) != wanted {
        return crate::System::I18n::text("status.reflex_next_frame").to_owned();
    }
    match API.get() {
        Some(Err(why)) if wanted != Mode::Off as u8 => {
            crate::System::I18n::format("status.not_there", &[why])
        }
        _ if wanted != Mode::Off as u8 && !ACTIVE.load(Relaxed) => {
            crate::System::I18n::text("status.reflex_refused").to_owned()
        }
        _ => String::new(),
    }
}

fn api() -> Option<&'static Api> {
    let (wanted, interval_us) = wanted_effective();
    if !crate::Graphics::Device::is_discrete_nvidia() && GIVEN.load(Relaxed) == wanted {
        return None;
    }
    if GIVEN.load(Relaxed) != wanted || GIVEN_INTERVAL_US.load(Relaxed) != interval_us {
        give(wanted, interval_us);
    }
    if ACTIVE.load(Relaxed) {
        API.get()?.as_ref().ok()
    } else {
        None
    }
}

#[cold]
fn give(wanted: u8, interval_us: u32) {
    static GIVING: Mutex<()> = Mutex::new(());
    let _one = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    if GIVEN.load(Relaxed) == wanted && GIVEN_INTERVAL_US.load(Relaxed) == interval_us {
        return;
    }
    let on = wanted != Mode::Off as u8;

    let api = if on {
        Some(API.get_or_init(load))
    } else {
        API.get()
    };
    let active = match api {
        None => false,
        Some(Err(why)) => {
            if on {
                tracing::info!("Reflex: not available: {why}");
            }
            false
        }
        Some(Ok(api)) => {
            let boost = wanted == Mode::Boost as u8;
            let mut mode = SleepMode {
                version: version::<SleepMode>(),
                low_latency: u8::from(on),
                boost: u8::from(boost),
                minimum_interval_us: interval_us,
                use_markers: 1,
                use_min_queue_time: 0,
                reserved: [0; 30],
            };
            // SAFETY: the host device and a structure of the version it

            let status = unsafe { (api.set_sleep_mode)(api.device as *mut c_void, &mut mode) };
            if status != 0 {
                tracing::warn!(
                    status,
                    "Reflex: NvAPI_D3D_SetSleepMode refused the low latency mode (status -3: the driver has none)"
                );
                false
            } else if on {
                tracing::info!(
                    boost,
                    minimum_interval_us = interval_us,
                    "Reflex: low latency mode on; the update thread sleeps before each game tick for as long as the driver says"
                );
                true
            } else {
                tracing::info!("Reflex: low latency mode off");
                false
            }
        }
    };
    ACTIVE.store(active, Relaxed);
    GIVEN.store(wanted, Relaxed);
    GIVEN_INTERVAL_US.store(interval_us, Relaxed);
}

fn load() -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let host = crate::Graphics::Host::host().ok_or("no host device")?;
    if !crate::Graphics::Device::is_discrete_nvidia() {
        return Err("the active card is not a discrete NVIDIA GPU".into());
    }
    let name: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
    // SAFETY: a terminated name.
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    if module.is_null() {
        return Err("no nvapi64.dll: the card's driver is not NVIDIA's".into());
    }
    // SAFETY: a loaded module and a terminated name.
    let query = unsafe { GetProcAddress(module, c"nvapi_QueryInterface".as_ptr().cast()) }
        .ok_or("nvapi64.dll has no nvapi_QueryInterface")?;
    // SAFETY: NVAPI's one export, which takes a function's number and

    let query: unsafe extern "C" fn(u32) -> *mut c_void = unsafe { std::mem::transmute(query) };
    let find = |id: u32, name: &str| {
        // SAFETY: as above.
        let f = unsafe { query(id) };
        if f.is_null() {
            Err(format!("NVAPI has no {name}"))
        } else {
            Ok(f)
        }
    };
    // SAFETY: each is NVAPI's function of that number, with its signature

    let (initialize, set_sleep_mode, sleep, marker) = unsafe {
        (
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(find(
                INITIALIZE,
                "NvAPI_Initialize",
            )?),
            std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32,
            >(find(SET_SLEEP_MODE, "NvAPI_D3D_SetSleepMode")?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> i32>(find(
                SLEEP,
                "NvAPI_D3D_Sleep",
            )?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32>(
                find(SET_LATENCY_MARKER, "NvAPI_D3D_SetLatencyMarker")?,
            ),
        )
    };
    // SAFETY: NVAPI's initialisation, which takes nothing.
    let status = unsafe { initialize() };
    if status != 0 {
        return Err(format!("NvAPI_Initialize: status {status}"));
    }
    Ok(Api {
        device: host.device.as_raw() as usize,
        set_sleep_mode,
        sleep,
        marker,
    })
}

static LAST: AtomicU64 = AtomicU64::new(0);

fn number() -> u64 {
    LAST.fetch_add(1, Relaxed) + 1
}

static TICK: AtomicU64 = AtomicU64::new(0);
static FLIPPED: AtomicU64 = AtomicU64::new(0);

static BUILT: AtomicU64 = AtomicU64::new(0);

type Frame = (u64, bool);

#[derive(Default)]
struct Submitting {
    posted: VecDeque<Frame>,
    current: Option<Frame>,
}

const POSTED: usize = 4;

fn submitting() -> std::sync::MutexGuard<'static, Submitting> {
    static SUBMITTING: OnceLock<Mutex<Submitting>> = OnceLock::new();
    SUBMITTING
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

static SLEEPS: AtomicU64 = AtomicU64::new(0);
static SLEPT_US: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
static OF_A_TICK: AtomicU64 = AtomicU64::new(0);
static OF_THEIR_OWN: AtomicU64 = AtomicU64::new(0);
static NOT_BEGUN: AtomicU64 = AtomicU64::new(0);
static NOT_RUN: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

fn mark(api: &Api, frame: u64, kind: Kind) {
    let mut marker = Marker {
        version: version::<Marker>(),
        frame,
        kind: kind as u32,
        reserved0: 0,
        reserved: [0; 56],
    };
    // SAFETY: the host device and a structure of the version it names.
    if unsafe { (api.marker)(api.device as *mut c_void, &mut marker) } != 0 {
        REFUSED.fetch_add(1, Relaxed);
    }
}

pub fn tick_begin() {
    let Some(api) = api() else { return };
    {
        let _zone = crate::Profiling::zone!("Reflex: the driver's sleep before the game tick");
        let before = Instant::now();
        // SAFETY: the host device.
        if unsafe { (api.sleep)(api.device as *mut c_void) } != 0 {
            REFUSED.fetch_add(1, Relaxed);
        }
        let slept = before.elapsed().as_micros() as u64;
        SLEEPS.fetch_add(1, Relaxed);
        SLEPT_US.fetch_add(slept, Relaxed);
        LONGEST_US.fetch_max(slept, Relaxed);
    }
    let frame = number();
    TICK.store(frame, Relaxed);
    mark(api, frame, Kind::SimulationStart);
}

pub fn tick_end() {
    let frame = TICK.swap(0, Relaxed);
    if frame != 0
        && let Some(api) = api()
    {
        mark(api, frame, Kind::SimulationEnd);
    }
}

pub fn frame_built() {
    let frame = TICK.load(Relaxed);
    if frame != 0 && FLIPPED.swap(frame, Relaxed) != frame && BUILT.swap(frame, Relaxed) != 0 {
        NOT_BEGUN.fetch_add(1, Relaxed);
    }
}

pub fn frame_posted(token: u64) {
    let built = BUILT.swap(0, Relaxed);
    if token != 0 {
        NOT_BEGUN.fetch_add(u64::from(built != 0), Relaxed);
        return;
    }
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let frame = if built != 0 {
        (built, true)
    } else {
        (number(), false)
    };
    let mut submitting = submitting();
    submitting.posted.push_back(frame);
    while submitting.posted.len() > POSTED {
        submitting.posted.pop_front();
        NOT_RUN.fetch_add(1, Relaxed);
    }
}

pub(crate) fn submit_begin() {
    let Some(api) = api() else { return };
    let frame = {
        let mut submitting = submitting();
        let frame = submitting
            .posted
            .pop_front()
            .unwrap_or_else(|| (number(), false));
        submitting.current = Some(frame);
        frame.0
    };
    mark(api, frame, Kind::SubmitStart);
}

pub(crate) fn present_begin() -> u64 {
    let Some(api) = api() else { return 0 };
    let (frame, ticked) = submitting()
        .current
        .take()
        .unwrap_or_else(|| (number(), false));
    if ticked { &OF_A_TICK } else { &OF_THEIR_OWN }.fetch_add(1, Relaxed);
    mark(api, frame, Kind::SubmitEnd);
    mark(api, frame, Kind::PresentStart);
    frame
}

pub(crate) fn present_end(frame: u64) {
    if frame != 0
        && let Some(api) = api()
    {
        mark(api, frame, Kind::PresentEnd);
    }
}

pub(crate) fn line() {
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let sleeps = SLEEPS.swap(0, Relaxed);
    let slept = SLEPT_US.swap(0, Relaxed);
    tracing::debug!(
        "Reflex since the last line: {} sleeps before a game tick, {:.1} ms on average, the longest {:.1} ms; presents with a tick's frame number {} and with one of their own {}; built frames the render thread did not begin {} and posted ones the submit thread did not {}; calls refused {}",
        sleeps,
        slept as f64 / 1e3 / sleeps.max(1) as f64,
        LONGEST_US.swap(0, Relaxed) as f64 / 1e3,
        OF_A_TICK.swap(0, Relaxed),
        OF_THEIR_OWN.swap(0, Relaxed),
        NOT_BEGUN.swap(0, Relaxed),
        NOT_RUN.swap(0, Relaxed),
        REFUSED.swap(0, Relaxed),
    );
}

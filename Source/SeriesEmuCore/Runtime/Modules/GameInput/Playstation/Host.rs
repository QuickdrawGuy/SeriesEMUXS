use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData,
    HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData,
    HidD_GetSerialNumberString, HidP_GetCaps,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    ReadFile, WriteFile,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};
use windows_sys::Win32::System::Threading::CreateEventW;

use super::{
    DONGLE, PadState, SONY, Sony, Triggers, clear_triggers_for_exit, configured_lightbar,
    dongle_empty, mac, parse, resolve_trigger_transition, rumble_report_with_lightbar,
    serial_mac, triggers,
};

unsafe extern "C" {
    fn atexit(func: extern "C" fn()) -> i32;
}

extern "C" fn exit_release_handler() {
    stop_rumble_and_wait();
}

pub(super) fn register_exit_cleanup() {
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(|| {
        // SAFETY: valid `extern "C" fn()` callback with static lifetime.
        unsafe {
            let _ = atexit(exit_release_handler);
        }
    });
}

const SCAN: Duration = Duration::from_secs(2);

const QUIET_MS: u32 = 500;

const WRITE_MS: u32 = 100;

struct Pad {
    id: u64,
    path: Vec<u16>,

    mac: Option<[u8; 6]>,

    state: Option<PadState>,

    rumble: (u16, u16),

    rumble_active: bool,

    triggers_active: bool,
}

static PADS: Mutex<Vec<Pad>> = Mutex::new(Vec::new());

static PAD_COUNT: AtomicUsize = AtomicUsize::new(0);

fn lock() -> std::sync::MutexGuard<'static, Vec<Pad>> {
    PADS.lock().unwrap_or_else(PoisonError::into_inner)
}

static TWINS: Mutex<Vec<(Vec<u16>, [u8; 6])>> = Mutex::new(Vec::new());

pub(in super::super) fn pads() -> Vec<(u64, PadState)> {
    static STARTED: LazyLock<()> = LazyLock::new(|| {
        register_exit_cleanup();
        std::thread::spawn(|| {
            loop {
                scan();
                std::thread::sleep(SCAN);
            }
        });
    });
    LazyLock::force(&STARTED);
    if PAD_COUNT.load(Ordering::Acquire) == 0 {
        return Vec::new();
    }
    lock()
        .iter()
        .filter_map(|pad| Some((pad.id, pad.state?)))
        .collect()
}

pub(in super::super) fn rumble(id: u64, low: u16, high: u16) {
    if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
        pad.rumble = (low, high);
    }
}

pub(in super::super) fn stop_rumble_and_wait() {
    clear_triggers_for_exit();
    let any_active = {
        let mut pads = lock();
        let any = pads
            .iter()
            .any(|pad| pad.rumble != (0, 0) || pad.rumble_active || pad.triggers_active);
        for pad in pads.iter_mut() {
            pad.rumble = (0, 0);
        }
        any
    };
    if !any_active {
        return;
    }
    let deadline = Instant::now() + Duration::from_millis(120);
    while Instant::now() < deadline {
        let still_active = lock()
            .iter()
            .any(|pad| pad.rumble_active || pad.triggers_active);
        if !still_active {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct Reports {
    input: Vec<u8>,
    feature: Vec<u8>,
    output: usize,
}

impl Reports {
    fn for_device(handle: HANDLE) -> Option<Self> {
        let mut data = 0;
        // SAFETY: the device is open and the output is writable.
        if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
            return None;
        }
        let mut caps = HIDP_CAPS::default();
        // SAFETY: `data` was obtained above and is released after its last use.
        let status = unsafe { HidP_GetCaps(data, &mut caps) };
        unsafe { HidD_FreePreparsedData(data) };
        if status != HIDP_STATUS_SUCCESS
            || caps.InputReportByteLength == 0
            || caps.FeatureReportByteLength == 0
        {
            return None;
        }
        Some(Self {
            input: vec![0; usize::from(caps.InputReportByteLength)],
            feature: vec![0; usize::from(caps.FeatureReportByteLength)],
            output: usize::from(caps.OutputReportByteLength),
        })
    }
}

fn feature(handle: HANDLE, id: u8, buffer: &mut [u8]) -> bool {
    buffer.fill(0);
    buffer[0] = id;
    // SAFETY: the buffer is as long as we say.
    unsafe { HidD_GetFeature(handle, buffer.as_mut_ptr().cast(), buffer.len() as u32) }
}

fn full_reports(handle: HANDLE, pad: Sony, buffer: &mut [u8]) -> bool {
    feature(handle, pad.full_reports_feature(), buffer)
}

fn address(handle: HANDLE, pad: Sony, bluetooth: bool, buffer: &mut [u8]) -> Option<[u8; 6]> {
    if pad == Sony::DualShock4 && bluetooth {
        let mut serial = [0u16; 128];
        // SAFETY: the buffer is as long as we say, in bytes.
        let ok = unsafe {
            HidD_GetSerialNumberString(
                handle,
                serial.as_mut_ptr().cast(),
                size_of_val(&serial) as u32,
            )
        };
        let end = serial.iter().position(|&c| c == 0).unwrap_or(serial.len());
        return ok
            .then(|| serial_mac(&String::from_utf16_lossy(&serial[..end])))
            .flatten();
    }
    feature(handle, pad.pairing_feature(), buffer)
        .then(|| mac(buffer))
        .flatten()
}

fn write(handle: HANDLE, event: HANDLE, report: &[u8]) -> bool {
    // SAFETY: plain data; only the event is set.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    overlapped.hEvent = event;
    let mut put = 0;
    // SAFETY: the report and `overlapped` outlive the write: every way

    let started = unsafe {
        WriteFile(
            handle,
            report.as_ptr(),
            report.len() as u32,
            std::ptr::null_mut(),
            &mut overlapped,
        )
    };
    // SAFETY: plain query.
    if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
        return false;
    }
    // SAFETY: the write started above.
    if unsafe { GetOverlappedResultEx(handle, &overlapped, &mut put, WRITE_MS, 0) } != 0 {
        return true;
    }
    // SAFETY: cancel the write and wait for it to end, so nothing reads

    unsafe {
        CancelIoEx(handle, &overlapped);
        GetOverlappedResult(handle, &overlapped, &mut put, 1);
    }
    false
}

fn scan() {
    let paths = hid_paths();
    {
        let pads = lock();

        TWINS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(path, mac)| {
                paths.contains(path) && pads.iter().any(|pad| pad.mac == Some(*mac))
            });
    }
    for path in paths {
        let lower = String::from_utf16_lossy(&path).to_ascii_lowercase();
        if !lower.contains("054c") {
            continue;
        }
        if lock().iter().any(|pad| pad.path == path)
            || TWINS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .any(|(twin, _)| *twin == path)
        {
            continue;
        }
        let Some((handle, mut reports, pad, dongle)) = open(&path) else {
            continue;
        };

        let bluetooth = lower.contains("{00001124-") || reports.input.len() > 64;
        let link = Link {
            pad,
            dongle,
            bluetooth,
        };
        let name = pad.name();

        if !full_reports(handle, pad, &mut reports.feature) {
            tracing::debug!(path = %lower, pad = name, "PlayStation pad listed but not answering");
            // SAFETY: just opened, nothing else has it.
            unsafe { CloseHandle(handle) };
            continue;
        }
        let mac = address(handle, pad, bluetooth, &mut reports.feature);
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = {
            let mut pads = lock();
            let twin = mac.is_some() && pads.iter().any(|pad| pad.mac == mac);
            (!twin).then(|| {
                let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                pads.push(Pad {
                    id,
                    path: path.clone(),
                    mac,
                    state: None,
                    rumble: (0, 0),
                    rumble_active: false,
                    triggers_active: false,
                });
                PAD_COUNT.store(pads.len(), Ordering::Release);
                id
            })
        };
        let Some(id) = id else {
            tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad already open over the other transport");
            if let Some(mac) = mac {
                TWINS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((path, mac));
            }
            // SAFETY: just opened, nothing else has it.
            unsafe { CloseHandle(handle) };
            continue;
        };
        tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad connected");
        let raw = handle as usize;
        if let Err(error) = std::thread::Builder::new()
            .name("PlayStation pad reader".into())
            .spawn(move || read(raw as HANDLE, id, link, reports))
        {
            let mut pads = lock();
            pads.retain(|pad| pad.id != id);
            PAD_COUNT.store(pads.len(), Ordering::Release);
            // SAFETY: just opened, and no reader has it.
            unsafe { CloseHandle(handle) };
            tracing::warn!(%error, "could not start a PlayStation pad reader");
        }
    }
}

#[derive(Clone, Copy)]
struct Link {
    pad: Sony,

    dongle: bool,
    bluetooth: bool,
}

fn read(handle: HANDLE, id: u64, link: Link, mut reports: Reports) {
    let Link {
        pad: kind,
        dongle,
        bluetooth,
    } = link;

    let set = |state: Option<PadState>| {
        lock().iter_mut().find(|pad| pad.id == id).map(|pad| {
            pad.state = state;
            pad.rumble
        })
    };
    // SAFETY: unnamed manual-reset events; no security attributes.
    let (event, wrote) = unsafe {
        (
            CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
            CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
        )
    };

    let (mut sent, mut wanted) = ((0, 0), (0, 0));
    let mut sent_triggers = Triggers::default();
    let lightbar = if kind == Sony::DualSense {
        configured_lightbar()
    } else {
        None
    };
    let mut sent_lightbar = false;
    let mut write_failed = false;
    let why = 'pad: loop {
        if event.is_null() {
            break 'pad "no event";
        }
        let wanted_triggers = if kind == Sony::DualSense {
            triggers()
        } else {
            Triggers::default()
        };
        let need_lightbar = lightbar.is_some() && !sent_lightbar;
        if (wanted != sent || wanted_triggers != sent_triggers || need_lightbar)
            && reports.output > 0
            && !wrote.is_null()
        {
            let outgoing_triggers = resolve_trigger_transition(sent_triggers, wanted_triggers);
            sent = wanted;
            sent_triggers = wanted_triggers;
            sent_lightbar = true;
            let report = rumble_report_with_lightbar(
                kind,
                bluetooth,
                reports.output,
                wanted.0,
                wanted.1,
                outgoing_triggers,
                lightbar,
            );
            if !write(handle, wrote, &report) && !write_failed {
                write_failed = true;
                tracing::info!(
                    pad = kind.name(),
                    bluetooth,
                    "a PlayStation pad rumble report did not go out"
                );
            }
            if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
                pad.rumble_active = sent != (0, 0);
                if kind == Sony::DualSense {
                    pad.triggers_active = sent_triggers.any_active();
                }
            }
        }
        // SAFETY: plain data; only the event is set.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let mut got = 0;
        // SAFETY: the buffer and `overlapped` outlive the read: every way

        let started = unsafe {
            ReadFile(
                handle,
                reports.input.as_mut_ptr(),
                reports.input.len() as u32,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        };
        // SAFETY: plain query.
        if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            break 'pad "read failed";
        }
        loop {
            // SAFETY: the read started above.
            let done =
                unsafe { GetOverlappedResultEx(handle, &overlapped, &mut got, QUIET_MS, 0) };
            if done != 0 {
                if got == 0 {
                    break 'pad "read nothing";
                }
                break;
            }
            // SAFETY: plain query.
            if unsafe { GetLastError() } != WAIT_TIMEOUT {
                break 'pad "read failed";
            }

            set(None);
            if !full_reports(handle, kind, &mut reports.feature) {
                // SAFETY: cancel the read and wait for it to end, so

                unsafe {
                    CancelIoEx(handle, &overlapped);
                    GetOverlappedResult(handle, &overlapped, &mut got, 1);
                }
                break 'pad "not answering";
            }
        }
        let report = &reports.input[..got as usize];

        let state = if dongle && dongle_empty(report) {
            Some(None)
        } else {
            parse(kind, report, bluetooth).map(Some)
        };
        if let Some(state) = state
            && let Some(asked) = set(state)
        {
            wanted = asked;
        }
    };
    tracing::info!(
        why,
        pad = kind.name(),
        bluetooth,
        "PlayStation pad disconnected"
    );
    {
        let mut pads = lock();
        pads.retain(|pad| pad.id != id);
        PAD_COUNT.store(pads.len(), Ordering::Release);
    }
    // SAFETY: ours, and nothing uses them any more.
    unsafe {
        for event in [event, wrote] {
            if !event.is_null() {
                CloseHandle(event);
            }
        }
        CloseHandle(handle);
    }
}

fn open(path: &[u16]) -> Option<(HANDLE, Reports, Sony, bool)> {
    let mut name = path.to_vec();
    name.push(0);
    // SAFETY: a terminated path; no security attributes or template.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut attributes = HIDD_ATTRIBUTES {
        Size: size_of::<HIDD_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    // SAFETY: an open device and room for its attributes.
    let ours = unsafe { HidD_GetAttributes(handle, &mut attributes) }
        .then(|| Sony::of(attributes.VendorID, attributes.ProductID))
        .flatten();
    if let Some(pad) = ours
        && let Some(reports) = Reports::for_device(handle)
    {
        let dongle = attributes.VendorID == SONY && attributes.ProductID == DONGLE;
        return Some((handle, reports, pad, dongle));
    }
    // SAFETY: just opened.
    unsafe { CloseHandle(handle) };
    None
}

pub(in super::super) fn hid_paths() -> Vec<Vec<u16>> {
    let mut paths = Vec::new();
    // SAFETY: plain queries into buffers we own; the list is destroyed

    unsafe {
        let mut guid = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(
            &guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if set == INVALID_HANDLE_VALUE as isize {
            return paths;
        }
        for index in 0.. {
            let mut interface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..std::mem::zeroed()
            };
            if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut interface)
                == 0
            {
                break;
            }
            let mut size = 0;
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                std::ptr::null_mut(),
                0,
                &mut size,
                std::ptr::null_mut(),
            );
            if size == 0 {
                continue;
            }

            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let detail = buffer
                .as_mut_ptr()
                .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                detail,
                size,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
            {
                continue;
            }
            let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
            let room = (size as usize
                - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath))
                / 2;
            let wide = std::slice::from_raw_parts(start, room);
            let end = wide.iter().position(|&c| c == 0).unwrap_or(room);
            paths.push(wide[..end].to_vec());
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    paths
}

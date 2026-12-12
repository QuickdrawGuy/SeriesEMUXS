use super::*;

pub(in crate::Graphics::Host) fn say_flights(flights: &[&Flight], what: &str, noted: usize, error: bool) {
    macro_rules! say {
        ($($t:tt)*) => {
            if error { tracing::error!($($t)*) } else { tracing::warn!($($t)*) }
        };
    }
    let numbers: Vec<u64> = flights.iter().map(|f| f.number).collect();
    say!(
        "{what}: {} flights, oldest first (the order they land in): submissions {numbers:?}",
        flights.len()
    );
    for (i, f) in flights.iter().enumerate() {
        let _ = (i, noted);
        for (k, &n) in f.order.iter().enumerate() {
            let Some(list) = f.lists.get(n).map(crate::Graphics::List::Detached::host) else {
                continue;
            };
            let pipelines = list
                .pipelines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let count = "";
            say!(
                "{what}, submission {} ({} queue, fence {}), list {n} ({} of {} as they run): {count}pipelines {pipelines:?}",
                f.number,
                crate::Graphics::Queues::name(f.queue),
                f.fence,
                k + 1,
                f.order.len()
            );
        }
    }
}

pub(in crate::Graphics::Host) fn wait_card(event: HANDLE, what: &'static str) {
    let _noted = crate::Graphics::Stall::doing(crate::Graphics::Stall::Doing::CardWait, 0);
    {
        let _ = what;
        // SAFETY: an event of ours.
        unsafe { WaitForSingleObject(event, INFINITE) };
    }
}

#[track_caller]
pub(crate) fn read_into(src: *const u8, dst: &mut [u8]) -> bool {
    if crate::Graphics::Regions::touches_taken(src as usize, dst.len()) {
        crate::Graphics::Regions::stale_read(src as usize, dst.len(), std::panic::Location::caller());
    }
    read_title(src, dst)
}

pub(crate) fn read_title(src: *const u8, dst: &mut [u8]) -> bool {
    read(src, dst.as_mut_ptr(), dst.len())
}

pub(in crate::Graphics::Host) fn read(src: *const u8, dst: *mut u8, len: usize) -> bool {
    read_to(src, dst, len, true)
}

pub(in crate::Graphics::Host) fn read_to(src: *const u8, dst: *mut u8, len: usize, in_place: bool) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    if in_place && crate::Graphics::SafeCopy::read(src, dst, len) {
        return true;
    }
    if !in_place {
        crate::Graphics::SafeCopy::not_in_place(0, len);
        crate::Graphics::SafeCopy::step_read(crate::Graphics::SafeCopy::How::TITLE_DST);
    }
    let mut done = 0;
    // SAFETY: the destination is mapped writable memory of `len` bytes; the

    crate::Graphics::VmCalls::timed(
        || unsafe {
            ReadProcessMemory(GetCurrentProcess(), src.cast(), dst.cast(), len, &mut done)
        },
        |_| crate::Graphics::VmCalls::Vm::Read,
    ) != 0
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {

    pub(in crate::Graphics::Host) fn NtWriteVirtualMemory(
        process: *mut std::ffi::c_void,
        base: *mut std::ffi::c_void,
        buffer: *const std::ffi::c_void,
        size: usize,
        written: *mut usize,
    ) -> i32;
}

pub(crate) fn on_wine() -> bool {
    static WINE: OnceLock<bool> = OnceLock::new();
    *WINE.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        // SAFETY: plain lookups in ntdll, always loaded.
        unsafe {
            let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
        }
    })
}

pub(crate) fn write_mapped(dst: *mut u8, src: *const u8, len: usize) {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let wine = on_wine();
    let write = |at: usize, n: usize| {
        let from = src.wrapping_add(at - dst as usize);
        let mut done = 0;
        if wine {
            // SAFETY: the source is our mapped host copy; Wine checks the

            return unsafe {
                ReadProcessMemory(GetCurrentProcess(), from.cast(), at as _, n, &mut done) != 0
            };
        }

        // SAFETY: the source is our mapped host copy; the kernel checks the

        unsafe {
            NtWriteVirtualMemory(GetCurrentProcess(), at as _, from.cast(), n, &mut done) >= 0
        }
    };

    let write = |at: usize, n: usize| {
        crate::Graphics::VmCalls::timed(|| write(at, n), |_| crate::Graphics::VmCalls::Vm::Write)
    };
    if len == 0 || write(dst as usize, len) {
        return;
    }
    for_pieces(dst as usize, len, 64 << 10, |at, n| {
        if !write(at, n) {
            for_pieces(at, n, 4 << 10, |at, n| {
                if !write(at, n) {
                    crate::Graphics::Shadow::race(7, || {
                        format!("our write into title memory at {at:#x}+{n:#x} failed")
                    });
                }
            });
        }
    });
}

pub(in crate::Graphics::Host) fn for_pieces(start: usize, len: usize, step: usize, mut f: impl FnMut(usize, usize)) {
    let end = start + len;
    let mut at = start;
    while at < end {
        let next = ((at / step + 1) * step).min(end);
        f(at, next - at);
        at = next;
    }
}

impl Host {
    #[track_caller]
    pub(crate) fn read_back_buffer(&self, pool: Pool, size: u64) -> Option<ID3D12Resource> {
        if let Some(buffer) = crate::Graphics::Heaps::buffer(
            &self.device,
            crate::Graphics::Heaps::Kind::ReadBack,
            pool,
            size,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_FLAG_NONE,
        ) {
            note_buffer("read-back", &buffer, size);
            return Some(buffer);
        }
        crate::Graphics::Made::at("read-back buffer", size);
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_READBACK,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(1),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a read-back buffer.
        let made = unsafe {
            self.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
        };
        match made {
            Ok(()) => buffer.inspect(|b| {
                crate::Graphics::HostMemory::committed(pool, &heap, b);
                note_buffer("read-back", b, size);
            }),
            Err(e) => {
                tracing::warn!(error = %e, size, "host buffers: no read-back buffer");
                None
            }
        }
    }

    #[track_caller]
    pub(crate) fn upload_buffer(&self, pool: Pool, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
        MADE[0].fetch_add(1, Ordering::Relaxed);
        MADE[1].fetch_add(size, Ordering::Relaxed);

        if let Some(buffer) = crate::Graphics::Heaps::buffer(
            &self.device,
            crate::Graphics::Heaps::Kind::Upload,
            pool,
            size,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            D3D12_RESOURCE_FLAG_NONE,
        ) {
            let mut data = std::ptr::null_mut();
            // SAFETY: a live upload buffer, mapped whole.
            if unsafe { buffer.Map(0, None, Some(&mut data)) }.is_ok() {
                note_buffer("upload", &buffer, size);
                return Some((buffer, data.cast()));
            }
        }
        crate::Graphics::Made::at("upload buffer", size);
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_UPLOAD,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(1),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        let mut data = std::ptr::null_mut();
        // SAFETY: plain creation and mapping of an upload buffer.
        let made = unsafe {
            self.device
                .CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    None,
                    &mut buffer,
                )
                .and_then(|()| {
                    let b = buffer.as_ref().ok_or_else(windows::core::Error::empty)?;
                    b.Map(0, None, Some(&mut data))
                })
        };
        match made {
            Ok(()) => Some((
                buffer.inspect(|b| {
                    crate::Graphics::HostMemory::committed(pool, &heap, b);
                    note_buffer("upload", b, size);
                })?,
                data.cast(),
            )),
            Err(e) => {
                tracing::warn!(error = %e, size, "host buffers: no upload buffer");
                None
            }
        }
    }
}

pub(crate) fn swap_format(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format.0 {
        27..=32 => DXGI_FORMAT_R8G8B8A8_UNORM,
        87 | 90 | 91 => DXGI_FORMAT_B8G8R8A8_UNORM,
        23..=25 => DXGI_FORMAT_R10G10B10A2_UNORM,
        9..=14 => DXGI_FORMAT_R16G16B16A16_FLOAT,
        _ => return None,
    })
}

pub(in crate::Graphics::Host) fn swap_buffer_count() -> u32 {
    static ENV_SET: OnceLock<bool> = OnceLock::new();
    let env_set = *ENV_SET.get_or_init(|| {
        Some(std::ffi::OsString::from("3")).is_some()
            || Some(std::ffi::OsString::from("3")).is_some()
    });
    let configured = crate::Graphics::Frame::Pacing::swap_buffers();
    if env_set {
        configured
    } else {
        let default_count = if crate::Graphics::DlssFrameGen::asked() > 0 {
            4
        } else {
            3
        };
        configured.max(default_count).clamp(
            crate::Graphics::Frame::Pacing::MIN_SWAP_BUFFERS,
            crate::Graphics::Frame::Pacing::MAX_SWAP_BUFFERS,
        )
    }
}

pub(in crate::Graphics::Host) fn meter_async_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let env_set = Some(std::ffi::OsString::from("1")).is_some()
            || Some(std::ffi::OsString::from("1")).is_some();
        let configured = crate::Graphics::Frame::Pacing::meter_async();
        if env_set { configured } else { true }
    })
}

pub(in crate::Graphics::Host) static TEARING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(in crate::Graphics::Host) fn swap_chain_flags() -> DXGI_SWAP_CHAIN_FLAG {
    let tearing = if TEARING.load(Ordering::Relaxed) {
        DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING
    } else {
        DXGI_SWAP_CHAIN_FLAG(0)
    };
    if LATENCY_WAITABLE.load(Ordering::Relaxed) {
        tearing | DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT
    } else {
        tearing
    }
}

/// Frames the swap chain lets queue ahead of the screen when the queue is ours to keep
/// (the driver's own default is 3; each one more is a frame more of input latency).
pub(in crate::Graphics::Host) const QUEUED_FRAMES: u32 = 2;

/// Longest wait for a queue slot before presenting anyway (a lost or stalled present
/// must not hold the frame forever).
const QUEUE_WAIT_MS: u32 = 50;

/// The swap chain was made with a frame-latency wait of ours: set once, before it is
/// made, and kept for its life (its flags may not change on a resize). Not with frame
/// generation, whose own pacing and Reflex keep that queue.
pub(in crate::Graphics::Host) static LATENCY_WAITABLE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The swap chain's frame-latency handle, signalled when a queue slot is free (0: none).
pub(in crate::Graphics::Host) static LATENCY_HANDLE: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Waits until the screen has taken enough frames that one more stays within
/// [`QUEUED_FRAMES`]: the frame is shown sooner after it was made instead of waiting
/// behind older ones. Skipped while frame generation is on (it paces itself).
pub(in crate::Graphics::Host) fn wait_for_queue_slot() {
    let handle = LATENCY_HANDLE.load(Ordering::Relaxed);
    if handle == 0 || crate::Graphics::DlssFrameGen::asked() > 0 {
        return;
    }
    let _zone = crate::Profiling::zone!("swap chain: wait for a queue slot");
    // SAFETY: the swap chain's own waitable handle, alive as long as the swap chain.
    unsafe {
        WaitForSingleObject(HANDLE(handle as *mut _), QUEUE_WAIT_MS);
    }
}

pub(crate) fn present_flags() -> DXGI_PRESENT {
    crate::Graphics::Dxgi::effective_present_flags(TEARING.load(Ordering::Relaxed))
}

pub(in crate::Graphics::Host) struct Presenter {
    pub(in crate::Graphics::Host) swap_chain: IDXGISwapChain3,
    pub(in crate::Graphics::Host) width: u32,
    pub(in crate::Graphics::Host) height: u32,
    pub(in crate::Graphics::Host) format: DXGI_FORMAT,
    pub(in crate::Graphics::Host) copy: HostList,

    pub(in crate::Graphics::Host) ahead: Vec<(HostList, u64)>,
    pub(in crate::Graphics::Host) hwnd: HWND,
    pub(in crate::Graphics::Host) meter: Meter,
}

pub(in crate::Graphics::Host) struct Plots {
    pub(in crate::Graphics::Host) at: Option<std::time::Instant>,
    pub(in crate::Graphics::Host) last: [u64; PLOTTED],
}

pub(in crate::Graphics::Host) const PLOTTED: usize = 17;

pub(in crate::Graphics::Host) const TAKEN_EACH_SECOND: [usize; 7] = [2, 4, 5, 6, 7, 8, 9];

impl Plots {
    pub(in crate::Graphics::Host) fn new() -> Plots {
        Plots {
            at: None,
            last: Plots::read(),
        }
    }

    pub(in crate::Graphics::Host) fn read() -> [u64; PLOTTED] {
        let mut v = [0; PLOTTED];
        if !crate::Profiling::ON {
            return v;
        }
        v[0] = crate::Graphics::Draw::drawn();
        v[1] = crate::Graphics::Draw::dispatched();
        v[2] = crate::Graphics::Draw::dropped_now();
        v[3] = STARTED.load(Ordering::Relaxed);
        v[4] = SUBMISSION_US[0].load(Ordering::Relaxed);
        v[5] = SUBMISSION_US[1].load(Ordering::Relaxed);
        for i in 0..2 {
            v[6 + i] = PREPARING[i].load(Ordering::Relaxed);
        }
        v[8] = COPY_BACK[0].load(Ordering::Relaxed);
        v[9] = COPY_BACK[1].load(Ordering::Relaxed);
        v
    }

    pub(in crate::Graphics::Host) fn frame(&mut self) {
        if !crate::Profiling::ON {
            return;
        }
        let now = Plots::read();
        let d: [f64; PLOTTED] = std::array::from_fn(|i| now[i].saturating_sub(self.last[i]) as f64);
        self.last = now;
        let at = std::time::Instant::now();
        if let Some(before) = self.at.replace(at) {
            let ms = (at - before).as_secs_f64() * 1e3;
            crate::Profiling::plot!("frame ms", ms);
            if ms >= 25.0 {
                crate::Profiling::message!("hitch frame={} ms={:.2}", crate::Graphics::Frame::current(), ms);
            }
        }
        crate::Profiling::plot!("draws", d[0]);
        crate::Profiling::plot!("dispatches", d[1]);
        crate::Profiling::plot!("draws dropped", d[2]);
        crate::Profiling::plot!(
            "pipelines being made",
            crate::Graphics::Pipeline::making() as f64
        );
        crate::Profiling::plot!("submissions", d[3]);
        crate::Profiling::plot!("submissions: preparing ms", d[4] / 1e3);
        crate::Profiling::plot!("submissions: waiting for the card ms", d[5] / 1e3);
        crate::Profiling::plot!("copies ms", d[6] / 1e3);
        crate::Profiling::plot!("copies MB", d[7] / 1e6);
        crate::Profiling::plot!("copying back ms", d[8] / 1e3);
        crate::Profiling::plot!("copying back MB", d[9] / 1e6);
    }

    pub(in crate::Graphics::Host) fn taken(&mut self, which: &[usize]) {
        for &i in which {
            self.last[i] = 0;
        }
    }
}

pub(in crate::Graphics::Host) struct Meter {
    pub(in crate::Graphics::Host) since: std::time::Instant,
    pub(in crate::Graphics::Host) frames: u32,
    pub(in crate::Graphics::Host) drawn: u64,
    pub(in crate::Graphics::Host) logged: std::time::Instant,

    pub(in crate::Graphics::Host) presented: Option<std::time::Instant>,
    pub(in crate::Graphics::Host) intervals: Vec<u32>,

    pub(in crate::Graphics::Host) caption: Option<Vec<u16>>,
    pub(in crate::Graphics::Host) plots: Plots,
}

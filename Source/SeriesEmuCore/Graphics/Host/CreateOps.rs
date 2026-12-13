use super::*;

pub(in crate::Graphics::Host) fn card_clock_watch(clock: &'static CardClock, queue: usize) {
    // SAFETY: a plain event of our own.
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
        return;
    };
    let other = crate::Graphics::Queues::other(queue);
    let mut seen = 0;
    loop {
        let target = {
            let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
            let _noted = crate::Graphics::Stall::doing(crate::Graphics::Stall::Doing::Idle, 0);
            while state.sent[queue] == seen {
                state = clock.sent[queue]
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
            state.sent[queue]
        };
        // SAFETY: the clock's fence and this thread's event.
        unsafe {
            if clock.fences[queue]
                .SetEventOnCompletion(target, event)
                .is_ok()
            {
                WaitForSingleObject(event, INFINITE);
            }
        }
        seen = target;
        let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.sent[queue] == target && state.idle[queue].is_none() {
            let now = std::time::Instant::now();
            state.idle[queue] = Some(now);
            clock_both(&mut state);
            if state.idle[other].is_some() {
                state.none = Some((now, worked()));
            }
        }
    }
}

#[derive(Default)]
pub(in crate::Graphics::Host) struct PresentsAhead {
    pub(in crate::Graphics::Host) flying: std::collections::VecDeque<(u64, std::time::Instant)>,
    pub(in crate::Graphics::Host) presents: u64,

    pub(in crate::Graphics::Host) air: (u64, u64),

    pub(in crate::Graphics::Host) call: (u64, u64),

    pub(in crate::Graphics::Host) land: (u64, u64, u64),
}

pub(in crate::Graphics::Host) static PRESENTS_AHEAD: Mutex<Option<PresentsAhead>> = Mutex::new(None);

pub(in crate::Graphics::Host) fn presents_ahead() -> std::sync::MutexGuard<'static, Option<PresentsAhead>> {
    PRESENTS_AHEAD.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Host) fn present_ahead(flown: u64, air: u64, call: std::time::Duration) {
    let mut p = presents_ahead();
    let p = p.get_or_insert_with(PresentsAhead::default);
    let us = call.as_micros() as u64;
    p.presents += 1;
    p.air = (p.air.0 + air, p.air.1.max(air));
    p.call = (p.call.0 + us, p.call.1.max(us));
    p.flying.push_back((flown, std::time::Instant::now()));
}

pub(in crate::Graphics::Host) fn presents_landed(last: u64) {
    let mut p = presents_ahead();
    let Some(p) = p.as_mut() else { return };
    while let Some(&(flown, since)) = p.flying.front() {
        if flown > last {
            break;
        }
        p.flying.pop_front();
        let us = since.elapsed().as_micros() as u64;
        p.land = (p.land.0 + 1, p.land.1 + us, p.land.2.max(us));
    }
}

pub(in crate::Graphics::Host) fn presents_ahead_line() {
    let mut p = presents_ahead();
    let Some(p) = p.as_mut() else { return };
    if p.presents == 0 {
        return;
    }
    let n = p.presents as f64;
    tracing::debug!(
        "presents sent ahead: {} since the last line; earlier presents the card had not finished at each: {:.2} on \
         average, {} at most; the swap chain's Present call {:.2} ms on average, {:.1} ms the longest; from that call \
         to the present's flight landing {:.1} ms on average, {:.1} ms the longest ({} landed)",
        p.presents,
        p.air.0 as f64 / n,
        p.air.1,
        p.call.0 as f64 / n / 1000.0,
        p.call.1 as f64 / 1000.0,
        if p.land.0 == 0 {
            0.0
        } else {
            p.land.1 as f64 / p.land.0 as f64 / 1000.0
        },
        p.land.2 as f64 / 1000.0,
        p.land.0,
    );
    (p.presents, p.air, p.call, p.land) = (0, (0, 0), (0, 0), (0, 0, 0));
}

pub(in crate::Graphics::Host) fn card_clock_line(frames: f64, ms: f64) -> f64 {
    let [idle, behind, stood, both, graphics, compute] = CARD_CLOCK_US
        .each_ref()
        .map(|c| c.swap(0, Ordering::Relaxed) as f64 / 1000.0 / frames);
    let busy = if ms > 0.0 {
        (100.0 * (1.0 - idle / ms)).clamp(0.0, 100.0)
    } else {
        0.0
    };
    tracing::debug!(
        "the card's clock per frame: nothing of ours queued {idle:.1} ms (the card about {:.0}% busy by this count), \
         {behind:.1} ms of that while the submitting thread was working (the card idle behind us), the rest while the title \
         had not submitted; the submitting thread stood waiting for the card {stood:.1} ms; both host queues had \
         something of ours to run, neither standing at a wait for the other, {both:.1} ms; standing at a wait for \
         the other queue: the graphics queue {graphics:.1} ms, the compute queue {compute:.1} ms",
        busy
    );
    busy
}

pub(crate) static PREPARING: [std::sync::atomic::AtomicU64; 2] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

pub(crate) static MADE: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];

pub(crate) static ALIVE: [std::sync::atomic::AtomicU64; 8] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 8];

pub(crate) static LISTS: [std::sync::atomic::AtomicU64; 4] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 4];

pub(crate) fn private_resident() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        _page_faults: u32,
        _before: [usize; 6],
        pagefile: usize,
        _between: [usize; 2],
        private_working_set: usize,
        _shared_commit: u64,
    }
    let mut c = Counters {
        cb: size_of::<Counters>() as u32,
        ..Default::default()
    };
    // SAFETY: our own process; the structure begins as the short form does

    let filled =
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast(), c.cb) } != 0;
    if filled && c.private_working_set != 0 {
        return c.private_working_set as u64;
    }

    c = Counters {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: as above; the short form is the structure's beginning, up

    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast(), c.cb) };
    c.pagefile as u64
}

pub(in crate::Graphics::Host) static ON_FAILURE: OnceLock<fn(&str) -> !> = OnceLock::new();

pub fn on_failure(report: fn(&str) -> !) {
    let _ = ON_FAILURE.set(report);
}

pub(in crate::Graphics::Host) static ON_REPORT: Mutex<Vec<fn()>> = Mutex::new(Vec::new());

pub fn on_report(report: fn()) {
    ON_REPORT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(report);
}

pub(in crate::Graphics::Host) static ON_EVERY_REPORT: OnceLock<fn()> = OnceLock::new();

pub fn on_every_report(report: fn()) {
    let _ = ON_EVERY_REPORT.set(report);
}

pub(in crate::Graphics::Host) static ON_FRAME_THREAD: OnceLock<fn()> = OnceLock::new();

pub fn on_frame_thread(start: fn()) {
    let _ = ON_FRAME_THREAD.set(start);
}

pub(crate) fn frame_thread() {
    if let Some(start) = ON_FRAME_THREAD.get() {
        start();
    }
}

pub(crate) fn fail(what: std::fmt::Arguments) -> ! {
    let mut text = what.to_string();
    let mut removed = false;
    if let Some(host) = host() {
        // SAFETY: a plain query.
        if let Err(e) = unsafe { host.device.GetDeviceRemovedReason() } {
            removed = true;
            text.push_str(&format!("; device removed: {e}"));
            // Where the card stopped (breadcrumbs, a page fault), for every path that ends
            // here with the device gone, unless the caller already added it.
            if !text.contains("breadcrumbs") && !text.contains("device-removed data") {
                text.push_str(&host.removal_data(&[]));
            }
            log_removal_context();
        }
        match host.log_messages() {
            Some(first) => text.push_str(&format!("; debug layer: {first}")),
            None if host.messages.is_none() => text.push_str(
                "; no debug layer messages",
            ),
            None => {}
        }
    }
    tracing::error!("{text}");


    if removed && let Some(config) = vkd3d_reports_faults() {
        tracing::error!(
            "device removal: the process ends in 6 s, after vkd3d-proton's fault report (VKD3D_CONFIG={config})"
        );
        std::thread::sleep(std::time::Duration::from_secs(6));
    }
    match ON_FAILURE.get() {
        Some(report) => report(&text),
        None => std::process::abort(),
    }
}

pub(in crate::Graphics::Host) fn vkd3d_reports_faults() -> Option<String> {
    let config = Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok()?;
    config
        .split([',', ';'])
        .any(|o| {
            o == "fault"
                || o == "breadcrumbs"
                || o == "breadcrumbs_sync"
                || o == "breadcrumbs_trace"
        })
        .then_some(config)
}

pub(crate) fn host() -> Option<&'static Host> {
    static HOST: OnceLock<Option<Host>> = OnceLock::new();
    HOST.get_or_init(|| match create() {
        Ok(host) => Some(host),
        Err(e) => {
            tracing::error!(error = %e, "host device: no D3D12 device; command lists will not run");
            None
        }
    })
    .as_ref()
}

pub(in crate::Graphics::Host) fn create() -> windows::core::Result<Host> {
    crate::Graphics::Pipeline::prepare_host();

    crate::Graphics::Pix::load();

    // SAFETY: plain D3D12 object creation with valid descriptions.
    unsafe {
        let debug = None::<std::ffi::OsString>.is_some();
        if debug {
            let mut layer: Option<ID3D12Debug> = None;
            match D3D12GetDebugInterface(&mut layer) {
                Ok(()) => layer.iter().for_each(|l| l.EnableDebugLayer()),
                Err(e) => {
                    tracing::warn!(error = %e, "D3D12 debug layer: not available")
                }
            }

            if None::<std::ffi::OsString>.is_some()
                && let Some(l) = &layer
            {
                if let Ok(d1) = l.cast::<ID3D12Debug1>() {
                    d1.SetEnableGPUBasedValidation(true);
                }
                if let Ok(d2) = l.cast::<ID3D12Debug2>() {
                    d2.SetGPUBasedValidationFlags(
                        D3D12_GPU_BASED_VALIDATION_FLAGS_DISABLE_STATE_TRACKING,
                    );
                }
                tracing::debug!("D3D12 debug layer: GPU-based validation on");
            }
        }

        if dred_on() {
            let mut dred: Option<ID3D12DeviceRemovedExtendedDataSettings> = None;
            if D3D12GetDebugInterface(&mut dred).is_ok()
                && let Some(dred) = dred
            {
                dred.SetAutoBreadcrumbsEnablement(D3D12_DRED_ENABLEMENT_FORCED_ON);
                dred.SetPageFaultEnablement(D3D12_DRED_ENABLEMENT_FORCED_ON);
            }
        }
        let (device, selected_adapter) = crate::Graphics::Device::create_host_device()?;
        // The card's maker, for the translations AMD's shader compiler needs in another form.
        let amd = selected_adapter.as_ref().is_some_and(|a| {
            let name = a.name.to_ascii_uppercase();
            name.contains("RADEON") || name.starts_with("AMD ")
        });
        crate::ShaderIr::Emit::set_host_amd(amd);
        crate::Graphics::Pipelines::Samplers::prime(&device);
        enhanced_barriers(&device)?;

        let mut o1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
        if device
            .CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS1,
                (&raw mut o1).cast(),
                size_of_val(&o1) as u32,
            )
            .is_ok()
        {
            tracing::info!(
                min = o1.WaveLaneCountMin,
                max = o1.WaveLaneCountMax,
                "host device: wave lanes"
            );
            crate::ShaderIr::Emit::set_host_max_wave(o1.WaveLaneCountMax);
        }
        let messages = debug
            .then(|| device.cast::<ID3D12InfoQueue>().ok())
            .flatten();
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            ..Default::default()
        })?;
        let compute: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: crate::Graphics::Queues::COMPUTE_TYPE,
            ..Default::default()
        })?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let compute_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let copy_queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COPY,
                ..Default::default()
            })?;
        let copy_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let tiles_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let event = CreateEventW(None, false, false, None)?;
        let rtv_size = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
        let adapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .and_then(|factory| factory.EnumAdapterByLuid::<IDXGIAdapter3>(device.GetAdapterLuid()))
            .ok();
        tracing::info!("host device: D3D12 device made");
        Ok(Host {
            device,
            queues: [queue, compute],
            fences: [fence, compute_fence],
            submitted: Mutex::new([0; 2]),
            signalled: [const { std::sync::atomic::AtomicU64::new(0) }; 2],
            waited: Mutex::new([0; 2]),
            ordered: [const { std::sync::atomic::AtomicU64::new(0) }; 2],
            sends_made: std::sync::atomic::AtomicBool::new(false),
            sends_at: std::sync::atomic::AtomicU64::new(0),
            copy_queue,
            copy_fence,
            copy_sent: std::sync::atomic::AtomicU64::new(0),
            copy_waited: Mutex::new([0; 2]),
            tiles_fence,
            tiles_sent: std::sync::atomic::AtomicU64::new(0),
            tiles_waited: std::sync::atomic::AtomicU64::new(0),
            event,
            rtv_size,
            messages,
            presenter: Mutex::new(None),
            adapter,
        })
    }
}

pub(in crate::Graphics::Host) fn enhanced_barriers(device: &ID3D12Device) -> windows::core::Result<()> {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
    // SAFETY: writes `options` of the given size.
    let ok = unsafe {
        device
            .CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS12,
                (&raw mut options).cast(),
                size_of_val(&options) as u32,
            )
            .is_ok()
    };
    if !ok || !options.EnhancedBarriersSupported.as_bool() {
        return Err(windows::core::Error::new(
            DXGI_ERROR_UNSUPPORTED,
            "the host device has no D3D12 enhanced barriers (D3D12_OPTIONS12.EnhancedBarriersSupported), which \
             the layer requires",
        ));
    }
    device.cast::<ID3D12Device10>().map_err(|e| {
        windows::core::Error::new(
            e.code(),
            "the host device is no ID3D12Device10 (D3D12 enhanced barriers: a texture made in a layout), which the \
             layer requires",
        )
    })?;
    crate::Graphics::Allocators::closed_list(crate::Graphics::Allocators::DIRECT, device)?
        .cast::<ID3D12GraphicsCommandList7>()
        .map(drop)
        .map_err(|e| {
            windows::core::Error::new(
                e.code(),
                "the host device's command lists are no ID3D12GraphicsCommandList7 (D3D12 enhanced barriers), \
                 which the layer requires",
            )
        })
}

pub(in crate::Graphics::Host) const HELD_LATELY: usize = 8;

pub(crate) struct HostList {
    pub(crate) list: ID3D12GraphicsCommandList,

    pub(crate) list7: ID3D12GraphicsCommandList7,

    pub(in crate::Graphics::Host) deferred: Mutex<Deferred>,

    pub(in crate::Graphics::Host) held_lately: [std::sync::atomic::AtomicUsize; HELD_LATELY],

    pub(in crate::Graphics::Host) scratch: Mutex<Scratch>,

    pub(in crate::Graphics::Host) named: Mutex<FastMap<usize, Named>>,

    pub(in crate::Graphics::Host) entries: Mutex<
        Vec<(
            std::sync::Arc<crate::Graphics::Resource::HostTexture>,
            [u32; 6],
            u32,
        )>,
    >,

    pub(in crate::Graphics::Host) away: Mutex<Vec<(std::sync::Arc<crate::Graphics::Resource::HostTexture>, u32)>>,

    pub(in crate::Graphics::Host) twins: Mutex<FastMap<usize, std::sync::Arc<crate::Graphics::Resource::Twin>>>,

    pub(in crate::Graphics::Host) pass_state: std::sync::atomic::AtomicBool,

    pub(in crate::Graphics::Host) uses_changed: std::sync::atomic::AtomicU64,
    pub(in crate::Graphics::Host) texture_writes: std::sync::atomic::AtomicU64,

    pub(in crate::Graphics::Host) prelude: OnceLock<Option<ID3D12GraphicsCommandList>>,

    pub(in crate::Graphics::Host) behind: OnceLock<Option<ID3D12GraphicsCommandList>>,

    pub(in crate::Graphics::Host) leases: Mutex<[Option<crate::Graphics::Allocators::Lease>; 3]>,

    pub(in crate::Graphics::Host) pipelines: Mutex<Vec<std::sync::Arc<str>>>,

    pub(in crate::Graphics::Host) cleared: std::sync::atomic::AtomicBool,

    pub(in crate::Graphics::Host) budget: OnceLock<Option<(ID3D12Resource, usize)>>,

    pub(in crate::Graphics::Host) card_budget: OnceLock<Option<ID3D12Resource>>,

    pub(in crate::Graphics::Host) indirect_args: Mutex<Option<(ID3D12Resource, u64)>>,

    pub(in crate::Graphics::Host) card_constants: Mutex<Option<(ID3D12Resource, u64, bool)>>,

    pub(in crate::Graphics::Host) card_reads: Mutex<Vec<(usize, usize, usize)>>,

    pub(in crate::Graphics::Host) repeat: std::sync::atomic::AtomicU8,

    pub(in crate::Graphics::Host) hudless: std::sync::atomic::AtomicU64,

    pub(in crate::Graphics::Host) card_fills: Mutex<
        Vec<(
            ID3D12Resource,
            u64,
            std::sync::Arc<crate::Graphics::Shadow::Shadow>,
            u64,
            u64,
        )>,
    >,

    pub(in crate::Graphics::Host) card_declared: Mutex<Vec<(std::sync::Arc<crate::Graphics::Shadow::Shadow>, usize, usize)>>,

    pub(in crate::Graphics::Host) card_closed: Mutex<
        Vec<(
            std::sync::Arc<crate::Graphics::Shadow::Shadow>,
            usize,
            usize,
            std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        )>,
    >,

    pub(in crate::Graphics::Host) id: std::sync::atomic::AtomicU64,

    pub(in crate::Graphics::Host) refresh_epoch: std::sync::atomic::AtomicU64,

    pub(in crate::Graphics::Host) _alive: Counted,

    pub(in crate::Graphics::Host) queries: crate::Graphics::Query::OnList,

    pub(crate) zones: crate::Graphics::CardZones::OnList,

    pub(in crate::Graphics::Host) notes: Mutex<Vec<Note>>,


}

pub(in crate::Graphics::Host) type Prelude = (ID3D12CommandAllocator, ID3D12GraphicsCommandList);

pub(in crate::Graphics::Host) const LEASE_LIST: usize = 0;

pub(in crate::Graphics::Host) const LEASE_PRELUDE: usize = 1;

pub(in crate::Graphics::Host) const LEASE_BEHIND: usize = 2;

pub(in crate::Graphics::Host) type Note = (String, Option<(u64, u64)>);

#[derive(Clone, Copy, Default)]
pub(crate) struct Repeat {
    pub(crate) syncs: bool,

    pub(crate) again: bool,

    pub(crate) worked: bool,
}

pub(in crate::Graphics::Host) struct Named {
    pub(in crate::Graphics::Host) _copy: std::sync::Arc<crate::Graphics::Resource::HostTexture>,

    pub(in crate::Graphics::Host) last: u32,
    pub(in crate::Graphics::Host) seen: u32,

    pub(in crate::Graphics::Host) write: bool,
}

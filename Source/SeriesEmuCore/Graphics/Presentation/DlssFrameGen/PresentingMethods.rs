use super::*;

pub(in crate::Graphics::Presentation::DlssFrameGen) struct OwnList {
    pub(in crate::Graphics::Presentation::DlssFrameGen) allocator: ID3D12CommandAllocator,
    pub(in crate::Graphics::Presentation::DlssFrameGen) list: ID3D12GraphicsCommandList,
    pub(in crate::Graphics::Presentation::DlssFrameGen) sent: u64,
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct Pictures {
    pub(in crate::Graphics::Presentation::DlssFrameGen) kept: ID3D12Resource,
    pub(in crate::Graphics::Presentation::DlssFrameGen) generated: Vec<ID3D12Resource>,
    pub(in crate::Graphics::Presentation::DlssFrameGen) over: Vec<(ID3D12Resource, DXGI_FORMAT)>,
    pub(in crate::Graphics::Presentation::DlssFrameGen) made_for: (u32, u32, i32),

    pub(in crate::Graphics::Presentation::DlssFrameGen) over_for: Vec<(u64, u32, i32)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::Graphics::Presentation::DlssFrameGen) struct Made {
    pub(in crate::Graphics::Presentation::DlssFrameGen) generator: Generator,

    pub(in crate::Graphics::Presentation::DlssFrameGen) picture: (u32, u32, i32),
    pub(in crate::Graphics::Presentation::DlssFrameGen) render: [u32; 2],

    pub(in crate::Graphics::Presentation::DlssFrameGen) flags: u32,
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct Feature {
    pub(in crate::Graphics::Presentation::DlssFrameGen) of: Of,
    pub(in crate::Graphics::Presentation::DlssFrameGen) made_for: Made,
}

pub(in crate::Graphics::Presentation::DlssFrameGen) enum Of {
    Ngx(NgxFeature),
    Fsr(crate::Graphics::FsrFrameGen::Context),
    Mvfg(crate::Graphics::Mvfg::Context),
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct NgxFeature {
    pub(in crate::Graphics::Presentation::DlssFrameGen) handle: usize,
    pub(in crate::Graphics::Presentation::DlssFrameGen) params: usize,
}

impl Drop for NgxFeature {
    fn drop(&mut self) {
        let Some(ngx) = crate::Graphics::Dlss::ngx() else {
            return;
        };
        let _held = crate::Graphics::Dlss::lock();
        // SAFETY: a handle and a map from the core; every list of ours that

        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if !succeeded(result) {
                tracing::warn!(
                    result = format_args!("{result:#x}"),
                    "DLSS frame generation: the feature could not be released"
                );
            }
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Graphics::Presentation::DlssFrameGen) enum Shown {
    Generated(usize),
    Kept,
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Presentation::DlssFrameGen) struct PaceAnchor {
    pub(in crate::Graphics::Presentation::DlssFrameGen) fence_value: u64,
    pub(in crate::Graphics::Presentation::DlssFrameGen) base: Instant,
    pub(in crate::Graphics::Presentation::DlssFrameGen) interval: Duration,
    pub(in crate::Graphics::Presentation::DlssFrameGen) each: u32,
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn anchor_wait_cap(interval: Duration, each: u32) -> Duration {
    let slot = interval / (each.max(1) + 1);
    let margin = Duration::from_millis(1).min(slot / 4);
    slot.saturating_sub(margin)
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn anchor_shift(base: Instant, made_at: Instant, interval: Duration, each: u32) -> Duration {
    made_at
        .saturating_duration_since(base)
        .min(anchor_wait_cap(interval, each))
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn pacer_wait_ms(remaining: Duration) -> Option<u32> {
    let ms = remaining.as_millis();
    if ms == 0 {
        None
    } else {
        Some(ms.min(250) as u32)
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn shift_waiting(waiting: &mut VecDeque<(Instant, Shown)>, shift: Duration) {
    if shift.is_zero() {
        return;
    }
    for (at, _) in waiting.iter_mut() {
        *at += shift;
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn take_due(waiting: &mut VecDeque<(Instant, Shown)>, now: Instant) -> (Option<Shown>, u64) {
    let mut skipped = 0u64;
    let mut chosen = None;
    while let Some(&(at, shown)) = waiting.front() {
        if at > now {
            break;
        }
        waiting.pop_front();
        if matches!(chosen, Some(Shown::Generated(_))) {
            skipped += 1;
        }
        chosen = Some(shown);
        if shown == Shown::Kept {
            break;
        }
    }
    (chosen, skipped)
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct IntervalFilter {
    pub(in crate::Graphics::Presentation::DlssFrameGen) est_us: u64,
    pub(in crate::Graphics::Presentation::DlssFrameGen) warmed: bool,
}

impl IntervalFilter {
    pub(in crate::Graphics::Presentation::DlssFrameGen) const MIN_US: u64 = 4_000;
    pub(in crate::Graphics::Presentation::DlssFrameGen) const MAX_US: u64 = 160_000;

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn new() -> Self {
        Self {
            est_us: 33_333,
            warmed: false,
        }
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn push(&mut self, raw_step: Duration) -> Duration {
        let step_us = (raw_step.as_micros().min(u128::from(u64::MAX)) as u64)
            .clamp(Self::MIN_US, Self::MAX_US);
        if !self.warmed {
            self.est_us = step_us;
            self.warmed = true;
            return Duration::from_micros(self.est_us);
        }
        let lo = (self.est_us / 2).max(Self::MIN_US);
        let hi = self
            .est_us
            .saturating_add(self.est_us / 2)
            .min(Self::MAX_US);
        let clamped = step_us.clamp(lo, hi);
        self.est_us = ((clamped + 3 * self.est_us + 2) / 4).clamp(Self::MIN_US, Self::MAX_US);
        Duration::from_micros(self.est_us)
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct Presenting {
    pub(in crate::Graphics::Presentation::DlssFrameGen) swap_chain: IDXGISwapChain3,

    pub(in crate::Graphics::Presentation::DlssFrameGen) window: ([u32; 2], DXGI_FORMAT),
    pub(in crate::Graphics::Presentation::DlssFrameGen) fence: ID3D12Fence,

    pub(in crate::Graphics::Presentation::DlssFrameGen) sent: u64,
    pub(in crate::Graphics::Presentation::DlssFrameGen) lists: Vec<OwnList>,
    pub(in crate::Graphics::Presentation::DlssFrameGen) pictures: Option<Arc<Pictures>>,
    pub(in crate::Graphics::Presentation::DlssFrameGen) feature: Option<Arc<Feature>>,

    pub(in crate::Graphics::Presentation::DlssFrameGen) refused: Option<(Made, u64)>,

    pub(in crate::Graphics::Presentation::DlssFrameGen) retiring: Vec<(u64, Box<dyn std::any::Any + Send>)>,

    pub(in crate::Graphics::Presentation::DlssFrameGen) waiting: VecDeque<(Instant, Shown)>,

    pub(in crate::Graphics::Presentation::DlssFrameGen) anchor: Option<PaceAnchor>,

    pub(in crate::Graphics::Presentation::DlssFrameGen) last: Option<Instant>,
    pub(in crate::Graphics::Presentation::DlssFrameGen) interval: Duration,
    pub(in crate::Graphics::Presentation::DlssFrameGen) interval_filter: IntervalFilter,

    pub(in crate::Graphics::Presentation::DlssFrameGen) earlier: Option<View>,

    pub(in crate::Graphics::Presentation::DlssFrameGen) anew: bool,

    pub(in crate::Graphics::Presentation::DlssFrameGen) step: Duration,
    pub(in crate::Graphics::Presentation::DlssFrameGen) failures: u32,

    pub(in crate::Graphics::Presentation::DlssFrameGen) vram_paused: bool,

    pub(in crate::Graphics::Presentation::DlssFrameGen) vram_low_streak: u32,

    pub(in crate::Graphics::Presentation::DlssFrameGen) vram_sample_tick: u32,

    pub(in crate::Graphics::Presentation::DlssFrameGen) vram_paused_at: u64,
}

// SAFETY: host objects that are free-threaded (a swap chain, a fence, lists

unsafe impl Send for Presenting {}

// SAFETY: two integers that name NGX objects, used under `crate::gfx::dlss::lock`.
unsafe impl Send for NgxFeature {}

// SAFETY: as above.
unsafe impl Sync for NgxFeature {}

pub(in crate::Graphics::Presentation::DlssFrameGen) static SWAP_PRESENT: Mutex<()> = Mutex::new(());

pub(in crate::Graphics::Presentation::DlssFrameGen) static PRESENTING: Mutex<Option<Presenting>> = Mutex::new(None);

pub(in crate::Graphics::Presentation::DlssFrameGen) static WAITING: Condvar = Condvar::new();

pub(in crate::Graphics::Presentation::DlssFrameGen) static WAITING_EPOCH: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static WAKE_EVENT: OnceLock<usize> = OnceLock::new();

pub(in crate::Graphics::Presentation::DlssFrameGen) fn wake_event() -> windows_sys::Win32::Foundation::HANDLE {
    let raw = *WAKE_EVENT.get_or_init(|| {
        // SAFETY: unnamed auto-reset Win32 event owned for process lifetime.
        unsafe {
            windows_sys::Win32::System::Threading::CreateEventW(
                std::ptr::null(),
                0,
                0,
                std::ptr::null(),
            ) as usize
        }
    });
    raw as windows_sys::Win32::Foundation::HANDLE
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn notify_pacer() {
    WAITING_EPOCH.fetch_add(1, Relaxed);
    WAITING.notify_one();
    let ev = wake_event();
    if !ev.is_null() {
        // SAFETY: valid process-lifetime event handle.
        unsafe { windows_sys::Win32::System::Threading::SetEvent(ev) };
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn present_swap_chain(swap_chain: &IDXGISwapChain3) {
    let _zone = crate::Profiling::zone!("frame generation: swap chain Present");
    // SAFETY: our swap chain, serialized by `SWAP_PRESENT`, whose current

    crate::Graphics::Host::presented(unsafe {
        swap_chain.Present(0, crate::Graphics::Host::present_flags())
    });
    PRESENTED.fetch_add(1, Relaxed);
}

impl Presenting {
    pub(in crate::Graphics::Presentation::DlssFrameGen) fn new(
        host: &Host,
        swap_chain: &IDXGISwapChain3,
        window: ([u32; 2], DXGI_FORMAT),
    ) -> Option<Presenting> {
        // SAFETY: plain object creation.
        let fence = unsafe {
            host.device
                .CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE)
        }
        .ok()?;
        Some(Presenting {
            swap_chain: swap_chain.clone(),
            window,
            fence,
            sent: 0,
            lists: Vec::new(),
            pictures: None,
            feature: None,
            refused: None,
            retiring: Vec::new(),
            waiting: VecDeque::new(),
            anchor: None,
            last: None,
            interval: Duration::from_micros(33_333),
            interval_filter: IntervalFilter::new(),
            earlier: None,
            anew: true,
            step: Duration::from_micros(33_333),
            failures: 0,
            vram_paused: false,
            vram_low_streak: 0,
            vram_sample_tick: 0,
            vram_paused_at: 0,
        })
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn run(&mut self, host: &Host, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> bool {
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        self.retiring.retain(|(value, _)| *value > finished);
        let index = match self.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator = host
                            .device
                            .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                        let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(
                            0,
                            D3D12_COMMAND_LIST_TYPE_DIRECT,
                            &allocator,
                            None,
                        )?;
                        list.Close()?;
                        Ok(OwnList {
                            allocator,
                            list,
                            sent: 0,
                        })
                    })()
                };
                match made {
                    Ok(list) => {
                        self.lists.push(list);
                        self.lists.len() - 1
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "frame generation: no host list");
                        return false;
                    }
                }
            }
        };
        let own = &mut self.lists[index];
        // SAFETY: the list's last run has finished; `record` records into

        let ran = unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()?;
                host.run_own(&own.list, &self.fence, self.sent + 1)
            })()
        };
        match ran {
            Ok(()) => {
                self.sent += 1;
                own.sent = self.sent;
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "frame generation: a list of ours did not run");
                false
            }
        }
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn retire(&mut self, thing: Box<dyn std::any::Any + Send>) {
        self.retiring.push((self.sent, thing));
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn record_show(&mut self, host: &Host, shown: Shown) -> Option<IDXGISwapChain3> {
        let pictures = self.pictures.clone()?;
        let source = match shown {
            Shown::Kept => &pictures.kept,
            Shown::Generated(i) => &pictures.generated[i],
        };
        // SAFETY: our swap chain (serialized by `SWAP_PRESENT`).
        let back = unsafe {
            let index = self.swap_chain.GetCurrentBackBufferIndex();
            self.swap_chain.GetBuffer::<ID3D12Resource>(index)
        };
        let Ok(back) = back else { return None };
        let (size, format) = self.window;

        let whole = [pictures.made_for.0, pictures.made_for.1] == size
            && !crate::Graphics::Planes::exposure_active()
            && crate::Graphics::Planes::aspect_viewport(size).is_none();

        let mut panel = None;
        let ran = self.run(host, |list| {
            let mut state = D3D12_RESOURCE_STATE_PRESENT;
            let to = |state: &mut D3D12_RESOURCE_STATES, next: D3D12_RESOURCE_STATES| {
                if *state != next {
                    // SAFETY: an open list of ours and the swap chain's

                    unsafe { list.ResourceBarrier(&[transition(&back, *state, next)]) };
                    *state = next;
                }
            };
            // SAFETY: an open list of ours, the swap chain's current buffer

            unsafe {
                if whole {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    list.CopyResource(&back, source);
                }
                if !whole || !pictures.over.is_empty() {
                    to(&mut state, D3D12_RESOURCE_STATE_RENDER_TARGET);
                    if !whole {
                        crate::Graphics::Planes::record(
                            host,
                            list,
                            &back,
                            size,
                            format,
                            source,
                            DXGI_FORMAT(pictures.made_for.2),
                            false,
                        );
                    }
                    for (plane, viewed) in &pictures.over {
                        crate::Graphics::Planes::record(
                            host, list, &back, size, format, plane, *viewed, true,
                        );
                    }
                }
                if crate::Graphics::Overlay::shown() {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    panel =
                        crate::Graphics::Overlay::record(host, list, &back, format, size[0], size[1]);
                }
                to(&mut state, D3D12_RESOURCE_STATE_PRESENT);
            }
        });
        if let Some(panel) = panel {
            self.retire(Box::new(panel));
        }
        ran.then(|| self.swap_chain.clone())
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn drop_pending_generated(&mut self) -> bool {
        self.anchor = None;
        let mut has_kept = false;
        let mut dropped = 0u64;
        self.waiting.retain(|(_, shown)| match shown {
            Shown::Generated(_) => {
                DROPPED.fetch_add(1, Relaxed);
                dropped += 1;
                false
            }
            Shown::Kept => {
                has_kept = true;
                true
            }
        });
        if dropped > 0 {
            crate::Graphics::Frame::FgTelemetry::record_dropped_gen(
                crate::Graphics::Frame::current(),
                dropped,
                "drop_pending_generated",
            );
        }
        has_kept
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn record_catch_up(&mut self, host: &Host) -> Option<IDXGISwapChain3> {
        self.anchor = None;
        let waiting = std::mem::take(&mut self.waiting);
        let mut to_present = None;
        let mut dropped = 0u64;
        for (_, shown) in waiting {
            match shown {
                Shown::Generated(_) => {
                    DROPPED.fetch_add(1, Relaxed);
                    dropped += 1;
                }
                Shown::Kept => {
                    LATE.fetch_add(1, Relaxed);
                    to_present = self.record_show(host, Shown::Kept);
                }
            }
        }
        if dropped > 0 {
            crate::Graphics::Frame::FgTelemetry::record_dropped_gen(
                crate::Graphics::Frame::current(),
                dropped,
                "catch_up",
            );
        }
        to_present
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn wait(&self) {
        let until = Instant::now() + Duration::from_secs(2);
        // SAFETY: our fence.
        while unsafe { self.fence.GetCompletedValue() } < self.sent && Instant::now() < until {
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn pictures_for(
        &mut self,
        size: [u32; 2],
        format: DXGI_FORMAT,
        count: usize,
        over: &[Over],
    ) -> Option<Arc<Pictures>> {
        let key = (size[0], size[1], format.0);
        let (over_descs, over_for): (Vec<_>, Vec<_>) =
            over.iter().map(|plane| describe(&plane.0.texture)).unzip();
        if let Some(p) = self
            .pictures
            .as_ref()
            .filter(|p| p.made_for == key && p.generated.len() == count && p.over_for == over_for)
        {
            return Some(p.clone());
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size[0]),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let kept = texture(&desc, PICTURE_REST)?;
        let generated = (0..count)
            .map(|_| texture(&desc, PICTURE_REST))
            .collect::<Option<Vec<_>>>()?;

        let over = over_descs
            .into_iter()
            .zip(over)
            .map(|(mut desc, plane)| {
                desc.Alignment = 0;
                desc.Flags = D3D12_RESOURCE_FLAG_NONE;
                Some((texture(&desc, OVER_REST)?, plane.1))
            })
            .collect::<Option<Vec<_>>>()?;
        let made = Arc::new(Pictures {
            kept,
            generated,
            over,
            made_for: key,
            over_for,
        });
        if let Some(old) = self.pictures.replace(made.clone()) {
            self.retire(Box::new(old));
        }
        Some(made)
    }
}

use super::*;

impl FenceEvent {
    pub(in crate::Graphics::Presentation::DlssFrameGen) fn new() -> Self {
        // SAFETY: unnamed auto-reset Win32 event owned by the pacer thread.
        let handle = unsafe {
            windows_sys::Win32::System::Threading::CreateEventW(
                std::ptr::null(),
                0,
                0,
                std::ptr::null(),
            )
        };
        Self(handle)
    }
}

impl Drop for FenceEvent {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: owned event handle.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn pacer() {
    use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        INFINITE, ResetEvent, SetWaitableTimerEx, WaitForMultipleObjects, WaitForSingleObject,
    };

    enum Action {
        Anchor(ID3D12Fence, PaceAnchor),
        Sleep(Instant, u64),
        PresentNow,
    }

    crate::Graphics::Host::frame_thread();
    let Some(host) = crate::Graphics::Host::host() else {
        return;
    };
    let timer = HighResTimer::new();
    let fence_ev = FenceEvent::new();
    let ev = wake_event();
    loop {
        let action = {
            let mut presenting = held(&PRESENTING);
            loop {
                if let Some(p) = presenting.as_mut()
                    && let Some(anchor) = p.anchor
                {
                    if p.waiting.is_empty() {
                        p.anchor = None;
                    } else {
                        // SAFETY: our live D3D12 fence.
                        let done = unsafe { p.fence.GetCompletedValue() } >= anchor.fence_value;
                        if done {
                            let shift = anchor_shift(
                                anchor.base,
                                Instant::now(),
                                anchor.interval,
                                anchor.each,
                            );
                            shift_waiting(&mut p.waiting, shift);
                            p.anchor = None;
                        } else if !fence_ev.0.is_null() && !ev.is_null() {
                            // SAFETY: valid process-lifetime event handle.
                            unsafe { ResetEvent(ev) };
                            break Action::Anchor(p.fence.clone(), anchor);
                        } else {
                            p.anchor = None;
                        }
                    }
                }
                let due = presenting
                    .as_ref()
                    .and_then(|p| p.waiting.front().map(|(at, _)| *at));
                match due {
                    None => {
                        presenting = WAITING.wait(presenting).unwrap_or_else(|e| e.into_inner());
                    }
                    Some(at) => {
                        let now = Instant::now();
                        if at > now {
                            let epoch = WAITING_EPOCH.load(Relaxed);
                            if !timer.0.is_null() && !ev.is_null() {
                                // SAFETY: valid process-lifetime event handle.
                                unsafe { ResetEvent(ev) };
                                break Action::Sleep(at, epoch);
                            }
                            presenting = WAITING
                                .wait_timeout(presenting, at - now)
                                .unwrap_or_else(|e| e.into_inner())
                                .0;
                        } else {
                            break Action::PresentNow;
                        }
                    }
                }
            }
        };

        match action {
            Action::Anchor(fence, anchor) => {
                let cap_deadline = anchor.base + anchor_wait_cap(anchor.interval, anchor.each);
                let remaining = cap_deadline.saturating_duration_since(Instant::now());
                let mut woken_by_ev = false;
                if !remaining.is_zero() {
                    // SAFETY: our live fence and auto-reset Win32 event handles.
                    let armed = unsafe {
                        ResetEvent(fence_ev.0);
                        fence
                            .SetEventOnCompletion(
                                anchor.fence_value,
                                windows::Win32::Foundation::HANDLE(fence_ev.0),
                            )
                            .is_ok()
                    };
                    if armed {
                        let handles = [fence_ev.0, ev];
                        loop {
                            // SAFETY: our live fence.
                            if unsafe { fence.GetCompletedValue() } >= anchor.fence_value {
                                break;
                            }
                            let rem = cap_deadline.saturating_duration_since(Instant::now());
                            if rem.is_zero() {
                                break;
                            }
                            if let Some(timeout_ms) = pacer_wait_ms(rem) {
                                // SAFETY: two valid Win32 synchronization handles.
                                let res = unsafe {
                                    WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout_ms)
                                };
                                if res == WAIT_OBJECT_0 + 1 {
                                    woken_by_ev = true;
                                    break;
                                }
                                if res == WAIT_OBJECT_0 {
                                    // SAFETY: our live fence.
                                    if unsafe { fence.GetCompletedValue() } >= anchor.fence_value {
                                        break;
                                    }
                                    continue;
                                }
                                if res == WAIT_TIMEOUT {
                                    continue;
                                }
                                break;
                            }

                            while Instant::now() < cap_deadline {
                                // SAFETY: our live fence and process-lifetime wake event (0 ms never blocks).
                                if unsafe { fence.GetCompletedValue() } >= anchor.fence_value {
                                    break;
                                }
                                if unsafe { WaitForSingleObject(ev, 0) } == WAIT_OBJECT_0 {
                                    woken_by_ev = true;
                                    break;
                                }
                                std::thread::yield_now();
                            }
                            break;
                        }
                    }
                }
                if !woken_by_ev {
                    let shift =
                        anchor_shift(anchor.base, Instant::now(), anchor.interval, anchor.each);
                    let mut presenting = held(&PRESENTING);
                    if let Some(p) = presenting.as_mut()
                        && p.anchor
                            .is_some_and(|a| a.fence_value == anchor.fence_value)
                    {
                        shift_waiting(&mut p.waiting, shift);
                        p.anchor = None;
                    }
                }
                continue;
            }
            Action::Sleep(at, epoch) => {
                let now = Instant::now();
                let mut woken = false;
                if let Some(sleep_for) = at
                    .checked_duration_since(now)
                    .and_then(|rem| rem.checked_sub(PACER_SPIN_TAIL))
                {
                    let due_100ns =
                        -(((sleep_for.as_nanos() / 100).min(i64::MAX as u128) as i64).max(1));
                    // SAFETY: valid timer handle and stack `due_100ns`; no completion routine.
                    let ok = unsafe {
                        SetWaitableTimerEx(
                            timer.0,
                            &due_100ns,
                            0,
                            None,
                            std::ptr::null(),
                            std::ptr::null(),
                            0,
                        )
                    };
                    if ok != 0 {
                        let handles = [timer.0, ev];
                        // SAFETY: two valid Win32 synchronization handles.
                        let res =
                            unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                        woken = res == WAIT_OBJECT_0 + 1;
                    }
                }
                if !woken {
                    while Instant::now() < at && WAITING_EPOCH.load(Relaxed) == epoch {
                        std::hint::spin_loop();
                    }
                }
                continue;
            }
            Action::PresentNow => {}
        }

        let _swap = held(&SWAP_PRESENT);
        let mut skipped_gen = 0u64;
        let to_present = {
            let mut presenting = held(&PRESENTING);
            if let Some(p) = presenting.as_mut() {
                let (chosen, skipped) = take_due(&mut p.waiting, Instant::now());
                if skipped > 0 {
                    DROPPED.fetch_add(skipped, Relaxed);
                    skipped_gen = skipped;
                }
                if let Some(shown) = chosen {
                    let _zone = crate::Profiling::zone!("frame generation: show a waiting picture");
                    p.record_show(host, shown)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if skipped_gen > 0 {
            crate::Graphics::Frame::FgTelemetry::record_dropped_gen(
                crate::Graphics::Frame::current(),
                skipped_gen,
                "take_due",
            );
        }
        if let Some(sc) = to_present {
            present_swap_chain(&sc);
        }
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn maybe_log_periodic_summary() {
    const PERIOD_US: u64 = 10_000_000;
    static LAST_US: AtomicU64 = AtomicU64::new(0);
    if generated_each() == 0 {
        return;
    }
    let now = crate::Graphics::Host::now_us();
    let prev = LAST_US.load(Relaxed);
    if prev == 0 {
        let _ = LAST_US.compare_exchange(0, now.max(1), Relaxed, Relaxed);
        return;
    }
    if now.saturating_sub(prev) < PERIOD_US {
        return;
    }
    if LAST_US
        .compare_exchange(prev, now.max(1), Relaxed, Relaxed)
        .is_err()
    {
        return;
    }
    let seconds = now.saturating_sub(prev) as f64 / 1_000_000.0;
    let take = |v: &AtomicU64| v.swap(0, Relaxed) as f64;
    let per_second = |v: f64| if seconds > 0.0 { v / seconds } else { 0.0 };
    let [dlss, fsr, mvfg] = [Generator::Dlss, Generator::Fsr, Generator::Mvfg].map(|g| g.index());
    let (presented, title) = (take(&PRESENTED), take(&TITLE_FRAMES));
    let frames = title.max(1.0);
    let (dlss_gen, fsr_gen, mvfg_gen) = (
        take(&GENERATED[dlss]),
        take(&GENERATED[fsr]),
        take(&GENERATED[mvfg]),
    );
    let mvfg_failed = take(&FAILED[mvfg]);
    let _ = UNSUBMITTED.swap(0, Relaxed);
    if mvfg_gen > 0.0 || running() == Some(Generator::Mvfg) {
        tracing::info!(
            "frame generation by MVFG: per second {:.1} frames generated; per frame of the title {:.2} failed; since \
             the start {} contexts made",
            per_second(mvfg_gen),
            mvfg_failed / frames,
            FEATURES[mvfg].load(Relaxed),
        );
    }
    tracing::info!(
        "frame generation {}: per second {:.1} frames generated by DLSS and {:.1} by FSR, {:.1} presented by it, \
         {:.1} of app frames; per frame of the title {:.2} input copies, {:.2} presented as they are for no \
         submitted dispatch, {:.2} for no camera, {:.2} read back at once, {:.2} failed with DLSS and {:.2} with \
         FSR; {:.2} VRAM-headroom guarded, {:.2} resets, {:.2} late, {:.2} dropped, skipped_gen={}",
        match (running(), generated_each()) {
            (Some(generator), n) if n != 0 => format!("{} {}x", generator.name(), n + 1),
            _ => "off".to_owned(),
        },
        per_second(dlss_gen),
        per_second(fsr_gen),
        per_second(presented),
        per_second(title),
        take(&COPIED) / frames,
        take(&NO_INPUTS) / frames,
        take(&NO_CAMERA) / frames,
        take(&STEPPED_ASIDE) / frames,
        take(&FAILED[dlss]) / frames,
        take(&FAILED[fsr]) / frames,
        take(&VRAM_GUARDED) / frames,
        take(&RESETS) / frames,
        take(&LATE) / frames,
        take(&DROPPED) / frames,
        crate::Graphics::Frame::FgTelemetry::skipped_gen_total(),
    );
}

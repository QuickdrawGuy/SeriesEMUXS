use super::*;

impl Host {
    pub(crate) fn present(
        &self,
        shown: &crate::Graphics::Resource::HostTexture,
        over: &[std::sync::Arc<crate::Graphics::Resource::HostTexture>],
        frame: u64,
    ) -> Option<bool> {
        let _zone = crate::Profiling::zone!("present: copy and Present");
        let texture = &shown.texture;
        // SAFETY: a live resource.
        let desc = unsafe { texture.GetDesc() };
        let Some(format) = swap_format(desc.Format) else {
            tracing::warn!(
                format = desc.Format.0,
                "present: a picture of this format cannot be presented"
            );
            return None;
        };

        let over: Vec<(&crate::Graphics::Resource::HostTexture, DXGI_FORMAT, u32, u32)> = over
            .iter()
            .filter_map(|plane| {
                // SAFETY: a live resource.
                let of = unsafe { plane.texture.GetDesc() };
                let Some(viewed) = swap_format(of.Format) else {
                    static ONCE: std::sync::atomic::AtomicBool =
                        std::sync::atomic::AtomicBool::new(false);
                    if !ONCE.swap(true, Ordering::Relaxed) {
                        tracing::warn!(
                            format = of.Format.0,
                            "present: a plane of this format is not shown (said once)"
                        );
                    }
                    return None;
                };
                Some((&**plane, viewed, of.Width as u32, of.Height))
            })
            .collect();
        let own = (desc.Width as u32, desc.Height);
        let (width, height) = over
            .iter()
            .fold(own, |(w, h), plane| (w.max(plane.2), h.max(plane.3)));

        let whole = own == (width, height)
            && !crate::Graphics::Planes::exposure_active()
            && crate::Graphics::Planes::aspect_viewport([width, height]).is_none();
        if !over.is_empty() {
            static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !ONCE.swap(true, Ordering::Relaxed) {
                tracing::debug!(
                    first = ?own,
                    over = ?over.iter().map(|plane| (plane.2, plane.3)).collect::<Vec<_>>(),
                    picture = ?(width, height),
                    frame,
                    "present: the title presents more than one plane; the later ones are blended over the first"
                );
            }
        }
        let mut presenter = self.presenter.lock().unwrap_or_else(|e| e.into_inner());
        if presenter.is_none() {
            *presenter = match self.presenter(width, height, format) {
                Ok(p) => Some(p),
                Err(e) => {
                    tracing::warn!(error = %e, "swap chain: not made");
                    return None;
                }
            };
        }
        let p = presenter.as_mut()?;
        if (p.width, p.height, p.format) != (width, height, format) {
            settle_now(WHY_SYNC);
            crate::Graphics::DlssFrameGen::before_resize();
            let buffers = swap_buffer_count();
            // SAFETY: no back buffer is held; every submission was waited for.
            let resized = unsafe {
                p.swap_chain
                    .ResizeBuffers(buffers, width, height, format, swap_chain_flags())
            };
            match resized {
                Ok(()) => {
                    (p.width, p.height, p.format) = (width, height, format);
                    crate::Graphics::Hdr::apply_swap_chain(&p.swap_chain, format);
                    tracing::info!(
                        width,
                        height,
                        format = format.0,
                        buffers,
                        frame,
                        "swap chain: buffers made again for another size or format"
                    );
                    self.log_video_memory("right after the swap chain's buffers were made again");
                }
                Err(e) => {
                    tracing::warn!(error = %e, width, height, "swap chain: not resized");
                    return None;
                }
            }
        }

        let read_now = crate::Graphics::Capture::wanted(frame) || crate::Graphics::Capture::listed(frame);
        let laid: Vec<crate::Graphics::DlssFrameGen::Over> =
            over.iter().map(|plane| (plane.0, plane.1)).collect();
        if crate::Graphics::DlssFrameGen::present(
            self,
            &p.swap_chain,
            shown,
            &laid,
            [own.0, own.1],
            [width, height],
            format,
            read_now,
        ) {
            p.meter.frame(p.hwnd);
            return Some(false);
        }
        // SAFETY: our swap chain, list and a live source texture.
        unsafe {
            let index = p.swap_chain.GetCurrentBackBufferIndex();
            let Ok(back) = p.swap_chain.GetBuffer::<ID3D12Resource>(index) else {
                return None;
            };

            let mut air = 0;
            let slot = if late() && !read_now {
                let finished = FINISHED.load(Ordering::Acquire);
                air = p
                    .ahead
                    .iter()
                    .filter(|(_, flown)| *flown > finished)
                    .count() as u64;
                p.ahead
                    .iter()
                    .position(|(_, flown)| *flown <= finished)
                    .or_else(|| {
                        let list = self.new_list().ok()?;
                        list.close();
                        p.ahead.push((list, 0));
                        Some(p.ahead.len() - 1)
                    })
            } else {
                None
            };
            let copy = match slot {
                Some(i) => &p.ahead[i].0,
                None => &p.copy,
            };
            copy.reset();
            let list = &copy.list;

            crate::Graphics::CardZones::layer(list, false, "layer: the present's copy");
            let reads = if whole {
                crate::Graphics::Barriers::ACCESS_COPY_SOURCE
            } else {
                crate::Graphics::Barriers::ACCESS_SHADER_RESOURCE
            };
            /*Run the GPU HDR NaN/Inf sanitizer on native mode (Upscaler = Off) before present copy.*/
            if !crate::Graphics::Dlss::wanted()
            {
                let (to_uav, from_uav) = crate::Graphics::Barriers::bracket(
                    shown,
                    crate::Graphics::Barriers::ACCESS_UNORDERED_ACCESS,
                );
                crate::Graphics::Barriers::record_textures(list, &to_uav);
                let _ = crate::Graphics::Dlss::sanitize_host_texture(
                    &self.device,
                    list,
                    texture,
                    [width, height],
                );
                crate::Graphics::Barriers::record_textures(list, &from_uav);
            }

            let (mut read, mut unread) = crate::Graphics::Barriers::bracket(shown, reads);
            for plane in &over {
                let (there, from) = crate::Graphics::Barriers::bracket(
                    plane.0,
                    crate::Graphics::Barriers::ACCESS_SHADER_RESOURCE,
                );
                read.extend(there);
                unread.extend(from);
            }
            crate::Graphics::Barriers::record_textures(list, &read);

            let drawn = !whole || !over.is_empty();
            let mut state = D3D12_RESOURCE_STATE_PRESENT;
            let to = |state: &mut D3D12_RESOURCE_STATES, next: D3D12_RESOURCE_STATES| {
                list.ResourceBarrier(&[transition(&back, *state, next)]);
                *state = next;
            };
            if whole {
                to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                list.CopyResource(&back, texture);
            }
            if drawn {
                to(&mut state, D3D12_RESOURCE_STATE_RENDER_TARGET);
                if !whole {
                    crate::Graphics::Planes::record(
                        self,
                        list,
                        &back,
                        [width, height],
                        format,
                        texture,
                        format,
                        false,
                    );
                }
                for plane in &over {
                    crate::Graphics::Planes::record(
                        self,
                        list,
                        &back,
                        [width, height],
                        format,
                        &plane.0.texture,
                        plane.1,
                        true,
                    );
                }
            }
            let capture = crate::Graphics::Capture::wanted(frame)
                .then(|| {
                    if drawn {
                        to(&mut state, D3D12_RESOURCE_STATE_COPY_SOURCE);
                        crate::Graphics::Capture::read_back(&self.device, list, &back)
                    } else {
                        crate::Graphics::Capture::read_back(&self.device, list, texture)
                    }
                })
                .flatten();
            if state != D3D12_RESOURCE_STATE_COPY_DEST {
                to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
            }

            let overlay = if crate::Graphics::Overlay::shown() {
                crate::Graphics::Overlay::record(self, list, &back, format, width, height)
            } else {
                None
            };

            crate::Graphics::Barriers::record_textures(list, &unread);
            list.ResourceBarrier(&[transition(
                &back,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_PRESENT,
            )]);
            crate::Graphics::CardZones::layer_close(list);
            copy.close();
            let flown = match slot {
                Some(i) => {
                    let flown = self.execute_own(copy);
                    p.ahead[i].1 = flown;
                    flown
                }
                None => {
                    self.execute(&[copy]);
                    0
                }
            };
            if let Some(panel) = overlay {
                retire(panel);
            }
            if let Some((buffer, footprint)) = capture {
                crate::Graphics::Capture::save_read_back(frame, &buffer, &footprint);
            }
            {
                let _zone = crate::Profiling::zone!("swap chain Present");
                wait_for_queue_slot();
                crate::Graphics::Frame::pace_fps_cap();
                let called = std::time::Instant::now();
                presented(p.swap_chain.Present(0, present_flags()));
                if flown != 0 {
                    present_ahead(flown, air, called.elapsed());
                }
            }
            p.meter.frame(p.hwnd);
            Some(false)
        }
    }

    pub(in crate::Graphics::Host) fn presenter(
        &self,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
    ) -> windows::core::Result<Presenter> {
        let hwnd = match title_window() {
            Some(hwnd) => hwnd,
            None => window(width, height)?,
        };
        self.log_video_memory("right before the swap chain is made");
        // SAFETY: plain object creation for our window.
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;

            TEARING.store(
                crate::Graphics::Dxgi::tearing_allowed(&factory),
                Ordering::Relaxed,
            );
            let buffers = swap_buffer_count();
            LATENCY_WAITABLE.store(crate::Graphics::DlssFrameGen::asked() == 0, Ordering::Relaxed);
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: buffers,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                Flags: swap_chain_flags().0 as u32,
                ..Default::default()
            };
            let swap_chain = factory
                .CreateSwapChainForHwnd(
                    &self.queues[crate::Graphics::Queues::GRAPHICS],
                    hwnd,
                    &desc,
                    None,
                    None,
                )?
                .cast::<IDXGISwapChain3>()?;
            crate::Graphics::Hdr::apply_swap_chain(&swap_chain, format);
            if LATENCY_WAITABLE.load(Ordering::Relaxed) {
                match swap_chain.SetMaximumFrameLatency(QUEUED_FRAMES) {
                    Ok(()) => {
                        let handle = swap_chain.GetFrameLatencyWaitableObject();
                        LATENCY_HANDLE.store(handle.0 as usize, Ordering::Relaxed);
                        tracing::info!(frames = QUEUED_FRAMES, "swap chain: queue held short");
                    }
                    Err(e) => tracing::warn!(error = %e, "swap chain: queue length not set"),
                }
            }

            let associated = swap_chain
                .GetParent::<IDXGIFactory1>()
                .and_then(|parent| parent.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER));
            if let Err(e) = associated {
                tracing::warn!(error = %e, "window: DXGI still handles Alt+Enter (its full-screen state shows nothing)");
            }
            SHOWN_IN.store(hwnd.0 as usize, Ordering::Release);

            let display_mode = crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::DisplayMode)
                .or_else(|_| crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::DisplayMode))
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            match display_mode.as_str() {
                "borderless"
                | "borderless-fullscreen"
                | "borderless_fullscreen"
                | "fullscreen"
                | "exclusive" => {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(hwnd),
                        WM_APP_BORDERLESS,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                    tracing::info!(
                        mode = %display_mode,
                        "display mode: borderless fullscreen queued on window thread"
                    );
                }
                _ => {}
            }
            let copy = self.new_list()?;
            copy.close();
            tracing::info!(
                width,
                height,
                format = format.0,
                buffers,
                tearing = TEARING.load(Ordering::Relaxed),
                "swap chain: presenting to a window"
            );
            self.log_video_memory("right after the swap chain is made");
            Ok(Presenter {
                swap_chain,
                width,
                height,
                format,
                copy,
                ahead: Vec::new(),
                hwnd,
                meter: Meter::new(),
            })
        }
    }
}

pub(in crate::Graphics::Host) fn title_window() -> Option<HWND> {
    extern "system" fn visit(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
        let mut process = 0;
        // SAFETY: a window handle from the enumeration; `found` is ours.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if process == windows::Win32::System::Threading::GetCurrentProcessId()
                && IsWindowVisible(hwnd).as_bool()
            {
                *(found.0 as *mut Option<HWND>) = Some(hwnd);
                return false.into();
            }
        }
        true.into()
    }
    let mut found: Option<HWND> = None;
    // SAFETY: the callback only writes `found`, which outlives the call.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut found as isize)) };
    found
}

pub(in crate::Graphics::Host) static SHOWN_IN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn shown_client_size() -> Option<[u32; 2]> {
    let hwnd = HWND(SHOWN_IN.load(Ordering::Acquire) as *mut _);
    if hwnd.0.is_null() {
        return None;
    }
    let mut rc = RECT::default();
    // SAFETY: plain client-rect query on the presentation window.
    if unsafe { GetClientRect(hwnd, &mut rc) }.is_err() {
        return None;
    }
    let w = (rc.right - rc.left).max(0) as u32;
    let h = (rc.bottom - rc.top).max(0) as u32;
    (w > 0 && h > 0).then_some([w, h])
}

#[allow(dead_code)]
pub(crate) fn shown_dpi() -> Option<(u32, u32)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
    }
    #[link(name = "shcore")]
    unsafe extern "system" {
        fn GetDpiForMonitor(
            monitor: *mut std::ffi::c_void,
            kind: u32,
            x: *mut u32,
            y: *mut u32,
        ) -> i32;
    }

    const PER_MONITOR: isize = -4;

    const EFFECTIVE: u32 = 0;
    let hwnd = HWND(SHOWN_IN.load(Ordering::Acquire) as *mut _);
    if hwnd.0.is_null() {
        return None;
    }
    // SAFETY: plain queries of a window of this process; the thread's

    unsafe {
        let was = SetThreadDpiAwarenessContext(PER_MONITOR);
        let (mut x, mut y) = (0u32, 0u32);
        let asked = GetDpiForMonitor(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST).0,
            EFFECTIVE,
            &mut x,
            &mut y,
        );
        let mut client = RECT::default();
        let sized = GetClientRect(hwnd, &mut client);
        if was != 0 {
            SetThreadDpiAwarenessContext(was);
        }
        (asked >= 0 && y > 0 && sized.is_ok() && client.bottom > client.top)
            .then(|| (y, (client.bottom - client.top) as u32))
    }
}

pub(crate) fn presented(result: windows::core::HRESULT) {
    crate::Graphics::Overlay::Perf::presented();
    crate::Graphics::Dxgi::check_present_hr_or_fail(result, crate::Graphics::Frame::current());
    if result.0 == 0 {
        return;
    }
    static SAID: Mutex<Vec<i32>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&result.0) {
        said.push(result.0);
        tracing::warn!(
            result = format_args!("{:#010x}", result.0 as u32),
            message = %result.message(),
            "swap chain: Present did not plainly succeed (said once per result)"
        );
    }
}

pub(crate) const TEXTURE_READ: u32 = 0x20 | 0x40 | 0x80;

pub(crate) fn use_class(state: u32) -> u32 {
    if state & WRITE_STATES != 0 {
        state
    } else {
        TEXTURE_READ
    }
}

pub(crate) fn legal_for(flags: u32, state: u32) -> u32 {
    const FORBIDDEN: [(u32, bool, u32); 4] = [
        (0x1, false, 0x4),
        (0x4, false, 0x8),
        (0x2, false, 0x10 | 0x20),
        (0x8, true, 0x40 | 0x80),
    ];
    FORBIDDEN
        .iter()
        .filter(|&&(flag, deny, _)| (flags & flag != 0) == deny)
        .fold(state, |s, &(_, _, bits)| s & !bits)
}

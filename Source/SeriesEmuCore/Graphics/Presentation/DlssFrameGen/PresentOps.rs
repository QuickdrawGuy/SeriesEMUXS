use super::*;

pub(crate) fn present(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    shown: &crate::Graphics::Resource::HostTexture,
    over: &[Over],
    size: [u32; 2],
    window: [u32; 2],
    format: DXGI_FORMAT,
    plain: bool,
) -> bool {
    let hudless = crate::Graphics::Hudless::presented(&shown.texture);
    let target = wanted();
    if target.1 == 0 && generated_each() == 0 {
        return false;
    }
    maybe_log_periodic_summary();
    let _zone = crate::Profiling::zone!("frame generation: present");
    if target.1 == 0 {
        let _swap = held(&SWAP_PRESENT);
        let (off_swap, off_p) = {
            let mut presenting = held(&PRESENTING);
            switch_off(&mut presenting, host)
        };
        if let Some(sc) = off_swap {
            present_swap_chain(&sc);
        }
        if let Some(p) = off_p {
            p.wait();
        }
        drop(_swap);
        notify_pacer();
        return false;
    }
    let mut presenting = held(&PRESENTING);
    let each = switch_on(&mut presenting, host, swap_chain, (window, format), target);
    if each == 0 {
        drop(presenting);
        let _swap = held(&SWAP_PRESENT);
        return false;
    }

    let need_late_kept = presenting
        .as_mut()
        .is_some_and(Presenting::drop_pending_generated);
    if need_late_kept {
        drop(presenting);
        let _swap = held(&SWAP_PRESENT);
        let late_swap = {
            let mut g = held(&PRESENTING);
            g.as_mut().and_then(|p| {
                if p.swap_chain != *swap_chain {
                    p.swap_chain = swap_chain.clone();
                }
                p.record_catch_up(host)
            })
        };
        if let Some(sc) = late_swap {
            present_swap_chain(&sc);
        }
        drop(_swap);
        presenting = held(&PRESENTING);
    }
    let generator = target.0;
    let Some(p) = presenting.as_mut() else {
        drop(presenting);
        let _swap = held(&SWAP_PRESENT);
        return false;
    };
    if p.swap_chain != *swap_chain {
        p.swap_chain = swap_chain.clone();
    }
    p.window = (window, format);
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let now = Instant::now();
    if let Some(last) = p.last.replace(now) {
        p.step = now.duration_since(last);

        p.interval = p.interval_filter.push(p.step);
    }
    let inputs = held(&SUBMITTED).take();
    if plain {
        return step_aside(presenting, &STEPPED_ASIDE);
    }
    let Some(inputs) = inputs else {
        return step_aside(presenting, &NO_INPUTS);
    };
    let Some(view) = inputs
        .camera
        .as_ref()
        .and_then(|camera| View::of(camera, &inputs))
    else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                camera = ?inputs.camera,
                planes = ?inputs.planes,
                fov = inputs.fov,
                "frame generation: app viewport record is not the camera of its upscaler dispatch (no \
                 record, axes not of length one and at right angles, or other planes or field of view); such frames \
                 are presented as they are (said once; counted)"
            );
        }
        return step_aside(presenting, &NO_CAMERA);
    };
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                camera = ?inputs.camera,
                render = format_args!("{}x{}", inputs.render[0], inputs.render[1]),
                motion_vectors = format_args!("{}x{} scale {} {}", inputs.vectors_size[0], inputs.vectors_size[1], inputs.vectors_scale[0], inputs.vectors_scale[1]),
                jitter = format_args!("{} {}", inputs.jitter[0], inputs.jitter[1]),
                depth_inverted = inputs.depth_inverted,
                picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
                window = format_args!("{}x{}", window[0], window[1]),
                planes_over = over.len(),
                "frame generation: the first frame with inputs"
            );
        }
    }
    let failed = &FAILED[generator.index()];
    let picture = (size[0], size[1], format.0);
    let wanted = Made {
        generator,
        picture,
        render: inputs.render,
        flags: match generator {
            Generator::Dlss | Generator::Mvfg => 0,
            Generator::Fsr => crate::Graphics::FsrFrameGen::flags(
                inputs.depth_inverted,
                inputs.vectors_jittered,
                inputs.vectors_at_output,
                format,
            ),
        },
    };
    if let Some((refused, at)) = p.refused {
        let now = crate::Graphics::Frame::current();
        if refused == wanted && now < at.saturating_add(REFUSED_RETRY_FRAMES) {
            return step_aside(presenting, failed);
        }
        p.refused = None;
        tracing::info!("frame generation: the layer refused the feature once; trying it again");
    }

    let headroom_bytes = fg_vram_headroom_bytes(generator);
    if headroom_bytes > 0 {
        let needs_feature = p.feature.as_ref().is_none_or(|f| f.made_for != wanted);
        let over_key: Vec<_> = over
            .iter()
            .map(|plane| describe(&plane.0.texture).1)
            .collect();
        let needs_pictures = p.pictures.as_ref().is_none_or(|pic| {
            pic.made_for != picture
                || pic.generated.len() != each as usize
                || pic.over_for != over_key
        });
        let sample_now =
            needs_feature || needs_pictures || p.vram_paused || p.vram_sample_tick == 0;
        p.vram_sample_tick = (p.vram_sample_tick + 1) % VRAM_SAMPLE_INTERVAL;
        if sample_now && let Some([budget, usage, _, _]) = host.video_memory() {
            let now = crate::Graphics::Frame::current();
            let stalled =
                p.vram_paused && now >= p.vram_paused_at.saturating_add(FORCE_RESUME_FRAMES);
            let blocked = if stalled {
                false
            } else if needs_feature || needs_pictures {
                !vram_allows_fg_alloc(budget, usage, headroom_bytes)
            } else {
                vram_steady_guard_step(
                    p.vram_paused,
                    &mut p.vram_low_streak,
                    budget,
                    usage,
                    headroom_bytes,
                )
            };
            if blocked {
                if !p.vram_paused {
                    p.vram_paused_at = now;
                }
                p.vram_paused = true;
                let msg = format!(
                    "frame generation VRAM headroom guard: free {} MiB < {} MiB headroom (usage {} / budget {} MiB); \
                     stepping aside to prevent OOM",
                    budget.saturating_sub(usage) >> 20,
                    headroom_bytes >> 20,
                    usage >> 20,
                    budget >> 20,
                );
                if let Some(times) = crate::Graphics::Dlss::log_repeat("dlssfg: vram headroom guard") {
                    if times == 1 {
                        tracing::warn!("{msg}");
                    } else {
                        tracing::warn!("{msg} (said {times} times so far)");
                    }
                }
                return step_aside(presenting, &VRAM_GUARDED);
            } else if p.vram_paused {
                p.vram_paused = false;
                p.vram_low_streak = 0;
                p.failures = 0;
                p.vram_paused_at = 0;
                tracing::info!(
                    free_mb = budget.saturating_sub(usage) >> 20,
                    headroom_mb = headroom_bytes >> 20,
                    "frame generation VRAM headroom recovered; resuming"
                );
            }
        }
    }
    let Some(pictures) = p.pictures_for(size, format, each as usize, over) else {
        give_up(
            generator,
            format_args!("no textures for the generated frames"),
        );
        return step_aside(presenting, failed);
    };
    let reset = p.anew || inputs.reset || p.earlier.is_none();
    let earlier = if reset {
        view
    } else {
        p.earlier.unwrap_or(view)
    };
    let mut feature = p.feature.clone().filter(|f| f.made_for == wanted);
    let mut made = None;

    let mut failure: Option<String> = None;
    let swap_chain = p.swap_chain.as_raw();
    let frame_ms = p.step.as_secs_f32() * 1000.0;

    let hudless = if over.is_empty() { hudless } else { None };
    let ran = p.run(host, |list| {
        if feature.is_none() {
            made = Some(make_feature(list, wanted).map(Arc::new));
            feature = made.clone().flatten();
        }
        // SAFETY: an open list of ours; app textures, read where

        unsafe {
            let (mut read, mut unread) =
                crate::Graphics::Barriers::bracket(shown, crate::Graphics::Barriers::ACCESS_COPY_SOURCE);
            for plane in over {
                let (there, from) = crate::Graphics::Barriers::bracket(
                    plane.0,
                    crate::Graphics::Barriers::ACCESS_COPY_SOURCE,
                );
                read.extend(there);
                unread.extend(from);
            }
            crate::Graphics::Barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(
                &pictures.kept,
                PICTURE_REST,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )]);
            list.CopyResource(&pictures.kept, &shown.texture);
            for ((ours, _), plane) in pictures.over.iter().zip(over) {
                list.ResourceBarrier(&[transition(
                    ours,
                    OVER_REST,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                )]);
                list.CopyResource(ours, &plane.0.texture);
                list.ResourceBarrier(&[transition(
                    ours,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    OVER_REST,
                )]);
            }
            crate::Graphics::Barriers::record_textures(list, &unread);
            list.ResourceBarrier(&[transition(
                &pictures.kept,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )]);
            if let Some(feature) = &feature {
                let to_write: Vec<_> = pictures
                    .generated
                    .iter()
                    .map(|g| transition(g, PICTURE_REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS))
                    .collect();
                list.ResourceBarrier(&to_write);

                if let Some(hudless) = &hudless {
                    list.ResourceBarrier(&[transition(
                        hudless,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    )]);
                }
                match &feature.of {
                    Of::Ngx(ngx) => {
                        let (clip_to_earlier, earlier_to_clip) =
                            if reset || !camera_reprojection_enabled() {
                                (IDENTITY_F32, IDENTITY_F32)
                            } else {
                                (
                                    finite_or_identity(single(&view.clip_to_clip_of(&earlier))),
                                    finite_or_identity(single(&earlier.clip_to_clip_of(&view))),
                                )
                            };
                        let evaluation = Evaluation {
                            feature: ngx,
                            pictures: &pictures,
                            inputs: &inputs,
                            view: &view,
                            clip_to_earlier,
                            earlier_to_clip,
                            reset,
                            count: each,
                            hudless: hudless.as_ref(),
                        };
                        for index in 1..=each {
                            let result = evaluate(list, &evaluation, index);
                            if !succeeded(result) {
                                failure = Some(format!("an evaluation returned {result:#x}"));
                                break;
                            }
                        }
                    }
                    Of::Fsr(context) => {
                        let [right, up, forward, position] = view.axes();
                        let frame = crate::Graphics::FsrFrameGen::Frame {
                            swap_chain,
                            depth: &inputs.copies.depth,
                            vectors: &inputs.copies.vectors,
                            picture: &pictures.kept,
                            output: &pictures.generated[0],
                            size,
                            format,
                            render: inputs.render,
                            jitter: inputs.jitter,
                            vectors_scale: inputs.vectors_scale,
                            planes: inputs.planes,
                            fov: inputs.fov,
                            frame_ms,
                            reset,
                            position,
                            up,
                            right,
                            forward,
                            hudless: hudless.as_ref(),
                        };
                        failure = context.generate(list, &frame).err();
                    }
                    Of::Mvfg(context) => {
                        let frame = crate::Graphics::Mvfg::Frame {
                            depth: &inputs.copies.depth,
                            vectors: &inputs.copies.vectors,
                            picture: &pictures.kept,
                            outputs: &pictures.generated,
                            size,
                            format,
                            render: inputs.vectors_size,
                            vectors_scale: inputs.vectors_scale,
                            planes: inputs.planes,
                            depth_inverted: inputs.depth_inverted,
                            reset,
                        };
                        failure = context.generate(list, &frame).err();
                    }
                }
                let to_show: Vec<_> = pictures
                    .generated
                    .iter()
                    .map(|g| transition(g, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PICTURE_REST))
                    .collect();
                list.ResourceBarrier(&to_show);
                if let Some(hudless) = &hudless {
                    list.ResourceBarrier(&[transition(
                        hudless,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    )]);
                }
            }
            list.ResourceBarrier(&[transition(
                &pictures.kept,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                PICTURE_REST,
            )]);
        }
    });

    p.retire(Box::new((
        pictures.clone(),
        inputs.copies.clone(),
        feature.clone(),
        hudless.clone(),
    )));
    match made {
        Some(Some(new)) => {
            if let Some(old) = p.feature.replace(new) {
                p.retire(Box::new(old));
            }
        }
        Some(None) => p.refused = Some((wanted, crate::Graphics::Frame::current())),
        None => {}
    }
    if !ran {
        give_up(generator, format_args!("a list of ours did not run"));
        return step_aside(presenting, failed);
    }
    let eval_ok = feature.is_some() && failure.is_none();
    if !eval_ok {
        failed.fetch_add(1, Relaxed);
        if let Some(why) = failure {
            static SAID: [AtomicBool; 3] = [
                AtomicBool::new(false),
                AtomicBool::new(false),
                AtomicBool::new(false),
            ];
            if !SAID[generator.index()].swap(true, Relaxed) {
                tracing::error!(
                    "{} frame generation: {why}; the frame is presented as it is (said once; counted)",
                    generator.name()
                );
            }
            p.failures += 1;
            if p.failures >= FAILURES_TO_GIVE_UP {
                give_up(
                    generator,
                    format_args!(
                        "{FAILURES_TO_GIVE_UP} generations failed in a row, the last: {why}"
                    ),
                );
            }
        }

        p.anew = true;
        p.earlier = None;
    } else {
        p.failures = 0;
        p.anew = false;
        p.earlier = Some(view);
        RESETS.fetch_add(u64::from(reset), Relaxed);
        GENERATED[generator.index()].fetch_add(u64::from(each), Relaxed);
    }
    let interval = p.interval;
    drop(presenting);

    let _swap = held(&SWAP_PRESENT);
    let to_present = {
        let mut presenting = held(&PRESENTING);
        presenting.as_mut().and_then(|p| {
            let first = if eval_ok {
                Shown::Generated(0)
            } else {
                Shown::Kept
            };
            let sc = p.record_show(host, first);
            if eval_ok {
                let base = Instant::now();
                let step = interval / (each + 1);
                for k in 1..each {
                    p.waiting
                        .push_back((base + step * k, Shown::Generated(k as usize)));
                }
                p.waiting.push_back((base + step * each, Shown::Kept));
                p.anchor = if sc.is_some() && pace_made_enabled() {
                    Some(PaceAnchor {
                        fence_value: p.sent,
                        base,
                        interval,
                        each,
                    })
                } else {
                    None
                };
            } else {
                p.anchor = None;
            }
            sc
        })
    };
    if let Some(sc) = to_present {
        present_swap_chain(&sc);
    }
    drop(_swap);
    if eval_ok {
        notify_pacer();
    }
    true
}

pub(crate) fn before_resize() {
    let _swap = held(&SWAP_PRESENT);
    let mut presenting = held(&PRESENTING);
    let Some(p) = presenting.as_mut() else { return };
    let dropped_gen = p
        .waiting
        .iter()
        .filter(|(_, shown)| matches!(shown, Shown::Generated(_)))
        .count() as u64;
    DROPPED.fetch_add(p.waiting.len() as u64, Relaxed);
    p.waiting.clear();
    p.anchor = None;
    p.anew = true;
    p.earlier = None;
    p.wait();
    drop(presenting);
    drop(_swap);
    if dropped_gen > 0 {
        crate::Graphics::Frame::FgTelemetry::record_dropped_gen(
            crate::Graphics::Frame::current(),
            dropped_gen,
            "resize",
        );
    }
    notify_pacer();
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct HighResTimer(pub(in crate::Graphics::Presentation::DlssFrameGen) windows_sys::Win32::Foundation::HANDLE);

impl HighResTimer {
    pub(in crate::Graphics::Presentation::DlssFrameGen) fn new() -> Self {
        use windows_sys::Win32::System::Threading::{
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, TIMER_ALL_ACCESS,
        };
        // SAFETY: unnamed high-resolution waitable timer owned by the pacer thread.
        let handle = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        Self(handle)
    }
}

impl Drop for HighResTimer {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: owned waitable timer handle.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct FenceEvent(pub(in crate::Graphics::Presentation::DlssFrameGen) windows_sys::Win32::Foundation::HANDLE);

use super::*;

pub(in crate::Graphics::Presentation::DlssFrameGen) fn make_feature(list: &ID3D12GraphicsCommandList, made: Made) -> Option<Feature> {
    let _zone = crate::Profiling::zone!("frame generation: make the feature");
    let (picture, render) = (made.picture, made.render);

    let memory = |when| {
        if let Some(host) = crate::Graphics::Host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the frame generation feature is made");
    let of = match made.generator {
        Generator::Dlss => make_ngx(list, picture, render).map(Of::Ngx),
        Generator::Fsr => match crate::Graphics::FsrFrameGen::Context::make(
            [picture.0, picture.1],
            DXGI_FORMAT(picture.2),
            render,
            made.flags,
        ) {
            Ok(context) => Some(Of::Fsr(context)),
            Err(why) => {
                tracing::error!(
                    picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                    render = format_args!("{}x{}", render[0], render[1]),
                    flags = format_args!("{:#x}", made.flags),
                    "FSR frame generation: {why}; app frames are presented as they are"
                );
                None
            }
        },
        Generator::Mvfg => match crate::Graphics::Mvfg::Context::make(
            [picture.0, picture.1],
            DXGI_FORMAT(picture.2),
            render,
        ) {
            Ok(context) => Some(Of::Mvfg(context)),
            Err(why) => {
                tracing::error!(
                    picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                    render = format_args!("{}x{}", render[0], render[1]),
                    "MVFG frame generation: {why}; app frames are presented as they are"
                );
                None
            }
        },
    };
    memory("right after the frame generation feature is made");
    let of = of?;
    FEATURES[made.generator.index()].fetch_add(1, Relaxed);
    match &of {
        Of::Ngx(_) => tracing::info!(
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            generated_each = generated_each(),
            "DLSS frame generation: feature made"
        ),
        Of::Fsr(context) => {
            *held(&FSR_RUNS) = Some(context.provider.clone());
            tracing::info!(
                picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                render = format_args!("{}x{}", render[0], render[1]),
                flags = format_args!("{:#x}", made.flags),
                version = %context.provider,
                card_memory_mb = context.memory / (1 << 20),
                "FSR frame generation: context made"
            );
        }
        Of::Mvfg(context) => tracing::info!(
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            card_memory_mb = context.memory / (1 << 20),
            generated_each = generated_each(),
            "MVFG frame generation: context made"
        ),
    }
    Some(Feature { of, made_for: made })
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn make_ngx(
    list: &ID3D12GraphicsCommandList,
    picture: (u32, u32, i32),
    render: [u32; 2],
) -> Option<NgxFeature> {
    let ngx = crate::Graphics::Dlss::ngx()?;
    let _held = crate::Graphics::Dlss::lock();
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        tracing::error!(
            result = format_args!("{result:#x}"),
            "DLSS frame generation: no parameter map"
        );
        return None;
    }
    let map = Map {
        params,
        layout: ngx.layout,
    };
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", picture.0);
    map.set_u32(c"Height", picture.1);
    map.set_u32(c"DLSSG.BackbufferFormat", picture.2 as u32);
    map.set_u32(c"DLSSG.InternalWidth", render[0]);
    map.set_u32(c"DLSSG.InternalHeight", render[1]);
    map.set_u32(c"DLSSG.DynamicResolution", 0);
    let mut handle = std::ptr::null_mut();
    // SAFETY: an open list of ours, a map of the core's and its out pointer.
    let result = unsafe {
        (ngx.create)(
            list.as_raw(),
            NGX_FEATURE_FRAME_GENERATION,
            params,
            &mut handle,
        )
    };
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        tracing::error!(
            result = format_args!("{result:#x}"),
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            "DLSS frame generation: the feature could not be made; app frames are presented as they are"
        );
        return None;
    }
    Some(NgxFeature {
        handle: handle as usize,
        params: params as usize,
    })
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct Evaluation<'a> {
    pub(in crate::Graphics::Presentation::DlssFrameGen) feature: &'a NgxFeature,
    pub(in crate::Graphics::Presentation::DlssFrameGen) pictures: &'a Pictures,
    pub(in crate::Graphics::Presentation::DlssFrameGen) inputs: &'a Inputs,
    pub(in crate::Graphics::Presentation::DlssFrameGen) view: &'a View,
    pub(in crate::Graphics::Presentation::DlssFrameGen) clip_to_earlier: [[f32; 4]; 4],
    pub(in crate::Graphics::Presentation::DlssFrameGen) earlier_to_clip: [[f32; 4]; 4],
    pub(in crate::Graphics::Presentation::DlssFrameGen) reset: bool,
    pub(in crate::Graphics::Presentation::DlssFrameGen) count: u32,

    pub(in crate::Graphics::Presentation::DlssFrameGen) hudless: Option<&'a ID3D12Resource>,
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn evaluate(list: &ID3D12GraphicsCommandList, e: &Evaluation, index: u32) -> u32 {
    let Some(ngx) = crate::Graphics::Dlss::ngx() else {
        return 0xBAD0_0000;
    };
    let map = Map {
        params: e.feature.params as *mut Params,
        layout: ngx.layout,
    };
    let (inputs, view) = (e.inputs, e.view);
    let to_clip = single(&view.to_clip);
    let from_clip = single(&view.from_clip);
    let [right, up, forward, at] = view.axes();
    let (width, height) = (
        inputs.render[0].max(1) as f32,
        inputs.render[1].max(1) as f32,
    );
    let mv_mult = dlssg_mv_multiplier();
    let scale = |v: f32, mult: f32| (if !v.is_finite() || v == 0.0 { 1.0 } else { v }) * mult;
    let _held = crate::Graphics::Dlss::lock();
    map.set_resource(c"DLSSG.Backbuffer", e.pictures.kept.as_raw());
    map.set_resource(c"DLSSG.MVecs", inputs.copies.vectors.as_raw());
    map.set_resource(c"DLSSG.Depth", inputs.copies.depth.as_raw());
    map.set_resource(
        c"DLSSG.HUDLess",
        e.hudless
            .map_or(std::ptr::null_mut(), |t| t.as_raw() as *mut c_void),
    );
    map.set_resource(c"DLSSG.UI", std::ptr::null_mut());
    map.set_resource(c"DLSSG.UIAlpha", std::ptr::null_mut());
    map.set_resource(c"DLSSG.BidirectionalDistortionField", std::ptr::null_mut());
    map.set_resource(
        c"DLSSG.OutputInterpolated",
        e.pictures.generated[index as usize - 1].as_raw(),
    );
    map.set_resource(c"DLSSG.OutputReal", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputDisableInterpolation", std::ptr::null_mut());
    map.set_u32(c"DLSSG.MultiFrameCount", e.count);
    map.set_u32(c"DLSSG.MultiFrameIndex", index);
    map.set_pointer(c"DLSSG.CameraViewToClip", to_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToCameraView", from_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToLensClip", IDENTITY_F32.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToPrevClip", e.clip_to_earlier.as_ptr().cast());
    map.set_pointer(c"DLSSG.PrevClipToClip", e.earlier_to_clip.as_ptr().cast());

    map.set_f32(c"DLSSG.JitterOffsetX", 2.0 * inputs.jitter[0] / width);
    map.set_f32(c"DLSSG.JitterOffsetY", -2.0 * inputs.jitter[1] / height);
    map.set_f32(
        c"DLSSG.MvecScaleX",
        scale(inputs.vectors_scale[0], mv_mult[0]),
    );
    map.set_f32(
        c"DLSSG.MvecScaleY",
        scale(inputs.vectors_scale[1], mv_mult[1]),
    );
    map.set_f32(c"DLSSG.CameraPinholeOffsetX", 0.0);
    map.set_f32(c"DLSSG.CameraPinholeOffsetY", 0.0);
    for (names, v) in [
        (
            [
                c"DLSSG.CameraPosX",
                c"DLSSG.CameraPosY",
                c"DLSSG.CameraPosZ",
            ],
            at,
        ),
        (
            [c"DLSSG.CameraUpX", c"DLSSG.CameraUpY", c"DLSSG.CameraUpZ"],
            up,
        ),
        (
            [
                c"DLSSG.CameraRightX",
                c"DLSSG.CameraRightY",
                c"DLSSG.CameraRightZ",
            ],
            right,
        ),
        (
            [
                c"DLSSG.CameraFwdX",
                c"DLSSG.CameraFwdY",
                c"DLSSG.CameraFwdZ",
            ],
            forward,
        ),
    ] {
        for (name, value) in names.into_iter().zip(v) {
            map.set_f32(name, value);
        }
    }
    map.set_f32(c"DLSSG.CameraNear", view.near);
    map.set_f32(c"DLSSG.CameraFar", view.far);
    map.set_f32(c"DLSSG.CameraFOV", view.fov);
    map.set_f32(c"DLSSG.CameraAspectRatio", view.aspect);
    map.set_u32(
        c"DLSSG.ColorBuffersHDR",
        u32::from(e.pictures.made_for.2 == DXGI_FORMAT_R16G16B16A16_FLOAT.0),
    );
    map.set_u32(c"DLSSG.DepthInverted", u32::from(inputs.depth_inverted));
    map.set_u32(c"DLSSG.CameraMotionIncluded", 1);
    map.set_u32(c"DLSSG.Reset", u32::from(e.reset && index == 1));
    map.set_u32(c"DLSSG.NotRenderingGameFrames", 0);
    map.set_u32(c"DLSSG.OrthoProjection", 0);
    map.set_u32(c"DLSSG.MvecDilated", 0);
    map.set_u32(c"DLSSG.MvecJittered", u32::from(inputs.vectors_jittered));
    map.set_u32(c"DLSSG.MenuDetectionEnabled", 0);

    for (base, size, used) in [
        (
            [c"DLSSG.MVecsSubrectBaseX", c"DLSSG.MVecsSubrectBaseY"],
            [c"DLSSG.MVecsSubrectWidth", c"DLSSG.MVecsSubrectHeight"],
            inputs.vectors_size,
        ),
        (
            [c"DLSSG.DepthSubrectBaseX", c"DLSSG.DepthSubrectBaseY"],
            [c"DLSSG.DepthSubrectWidth", c"DLSSG.DepthSubrectHeight"],
            inputs.render,
        ),
    ] {
        map.set_u32(base[0], 0);
        map.set_u32(base[1], 0);
        map.set_u32(size[0], used[0]);
        map.set_u32(size[1], used[1]);
    }
    // SAFETY: an open list of ours, a live feature and its map; the

    unsafe {
        (ngx.evaluate)(
            list.as_raw(),
            e.feature.handle as *const c_void,
            map.params,
            std::ptr::null(),
        )
    }
}

pub(crate) type Over<'a> = (&'a crate::Graphics::Resource::HostTexture, DXGI_FORMAT);

pub(in crate::Graphics::Presentation::DlssFrameGen) fn give_up(generator: Generator, why: std::fmt::Arguments) {
    let mut slot = GAVE_UP[generator.index()]
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let first = slot.is_none();
    let arms = slot.as_ref().map_or(0, |gave| gave.arms);
    *slot = Some(GaveUp {
        why: why.to_string(),
        at: crate::Graphics::Frame::current(),
        arms,
    });
    drop(slot);
    if first {
        let after = if ASKED_GENERATOR.load(Relaxed) == 0 {
            "the other generator takes over where it can, and this one is retried shortly"
        } else {
            "app frames are presented as they are until it is retried"
        };
        tracing::error!(
            "{} frame generation is off for now: {why}; {after}",
            generator.name()
        );
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn forget_inputs() {
    held(&PENDING).clear();
    PENDING_ANY.store(false, Relaxed);
    *held(&SUBMITTED) = None;
    *held(&COPIES) = None;
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn switch_off(
    presenting: &mut Option<Presenting>,
    host: &Host,
) -> (Option<IDXGISwapChain3>, Option<Presenting>) {
    let mut late = None;
    let taken = presenting.take().map(|mut p| {
        late = p.record_catch_up(host);
        p
    });
    forget_inputs();
    GENERATED_EACH.store(0, Relaxed);
    RUNNING.store(0, Relaxed);
    tracing::info!("frame generation: off; app frames are presented as they are");
    (late, taken)
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn switch_on(
    presenting: &mut Option<Presenting>,
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    window: ([u32; 2], DXGI_FORMAT),
    (generator, wanted): (Generator, u32),
) -> u32 {
    let current = generated_each();
    if wanted == current && running() == Some(generator) {
        return current;
    }
    match presenting {
        Some(p) => {
            p.anchor = None;
            p.anew = true;
            p.earlier = None;
            p.failures = 0;
            p.vram_paused = false;
            p.vram_low_streak = 0;
            p.vram_paused_at = 0;
            p.refused = None;
        }
        None => {
            forget_inputs();
            let Some(made) = Presenting::new(host, swap_chain, window) else {
                give_up(generator, format_args!("no fence"));
                return 0;
            };
            *presenting = Some(made);
            static PACER: Once = Once::new();
            PACER.call_once(|| {
                let _ = std::thread::Builder::new()
                    .name("SeriesEmu-frame-pacer".into())
                    .spawn(pacer);
            });
        }
    }
    GENERATED_EACH.store(wanted, Relaxed);
    RUNNING.store(generator.index() as u32 + 1, Relaxed);
    tracing::info!(
        generated_each = wanted,
        "{} frame generation: on, {wanted} generated to each frame of the title ({}x)",
        generator.name(),
        wanted + 1
    );
    wanted
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn step_aside(
    mut presenting: MutexGuard<'static, Option<Presenting>>,
    counter: &AtomicU64,
) -> bool {
    if let Some(p) = presenting.as_mut() {
        counter.fetch_add(1, Relaxed);
        p.anew = true;
        p.earlier = None;
    }
    drop(presenting);
    let _swap = held(&SWAP_PRESENT);
    false
}

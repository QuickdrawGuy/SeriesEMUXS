use super::*;

pub(crate) type Over<'a> = (&'a crate::Graphics::Resource::HostTexture, DXGI_FORMAT);

pub(in crate::Graphics::Presentation::DlssFrameGen) struct Evaluation<'a>
{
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

pub(in crate::Graphics::Presentation::DlssFrameGen) fn make_feature(
    list: &ID3D12GraphicsCommandList,
    made: Made,
) -> Option<Feature>
{
    let _zone = crate::Profiling::zone!("frame generation: make the feature");
    let (picture, render) = (made.picture, made.render);

    let of = match made.generator
    {
        Generator::Dlss => make_ngx(list, picture, render).map(Of::Ngx),
        Generator::Fsr => crate::Graphics::FsrFrameGen::Context::make(
            [picture.0, picture.1],
            DXGI_FORMAT(picture.2),
            render,
            made.flags,
        )
        .map_err(|why| tracing::error!("FSR FG init failed ({}x{}): {why}", picture.0, picture.1))
        .ok()
        .map(Of::Fsr),
        Generator::Mvfg => crate::Graphics::Mvfg::Context::make(
            [picture.0, picture.1],
            DXGI_FORMAT(picture.2),
            render,
        )
        .map_err(|why| tracing::error!("MVFG init failed ({}x{}): {why}", picture.0, picture.1))
        .ok()
        .map(Of::Mvfg),
    }?;

    FEATURES[made.generator.index()].fetch_add(1, Relaxed);
    if let Of::Fsr(ref context) = of
    {
        *held(&FSR_RUNS) = Some(context.provider.clone());
    }

    Some(Feature { of, made_for: made })
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn make_ngx(
    list: &ID3D12GraphicsCommandList,
    picture: (u32, u32, i32),
    render: [u32; 2],
) -> Option<NgxFeature>
{
    let ngx = crate::Graphics::Dlss::ngx()?;
    let _held = crate::Graphics::Dlss::lock();

    let mut params = std::ptr::null_mut();
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null()
    {
        tracing::error!("DLSSG allocate failed: {result:#x}");
        return None;
    }

    let map = Map { params, layout: ngx.layout };
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", picture.0);
    map.set_u32(c"Height", picture.1);
    map.set_u32(c"DLSSG.BackbufferFormat", picture.2 as u32);
    map.set_u32(c"DLSSG.InternalWidth", render[0]);
    map.set_u32(c"DLSSG.InternalHeight", render[1]);
    map.set_u32(c"DLSSG.DynamicResolution", 0);

    let mut handle = std::ptr::null_mut();
    let result = unsafe {
        (ngx.create)(
            list.as_raw(),
            NGX_FEATURE_FRAME_GENERATION,
            params,
            &mut handle,
        )
    };
    if !succeeded(result) || handle.is_null()
    {
        unsafe { (ngx.destroy)(params) };
        tracing::error!("DLSSG create failed: {result:#x}");
        return None;
    }

    /*Set invariant evaluation parameters once per feature lifetime*/
    let null = std::ptr::null_mut();
    map.set_resource(c"DLSSG.UI", null);
    map.set_resource(c"DLSSG.UIAlpha", null);
    map.set_resource(c"DLSSG.BidirectionalDistortionField", null);
    map.set_resource(c"DLSSG.OutputReal", null);
    map.set_resource(c"DLSSG.OutputDisableInterpolation", null);
    map.set_pointer(c"DLSSG.ClipToLensClip", IDENTITY_F32.as_ptr().cast());
    map.set_f32(c"DLSSG.CameraPinholeOffsetX", 0.0);
    map.set_f32(c"DLSSG.CameraPinholeOffsetY", 0.0);
    map.set_u32(
        c"DLSSG.ColorBuffersHDR",
        u32::from(picture.2 == DXGI_FORMAT_R16G16B16A16_FLOAT.0),
    );
    map.set_u32(c"DLSSG.CameraMotionIncluded", 1);
    map.set_u32(c"DLSSG.NotRenderingGameFrames", 0);
    map.set_u32(c"DLSSG.OrthoProjection", 0);
    map.set_u32(c"DLSSG.MvecDilated", 0);
    map.set_u32(c"DLSSG.MenuDetectionEnabled", 0);
    map.set_u32(c"DLSSG.MVecsSubrectBaseX", 0);
    map.set_u32(c"DLSSG.MVecsSubrectBaseY", 0);
    map.set_u32(c"DLSSG.DepthSubrectBaseX", 0);
    map.set_u32(c"DLSSG.DepthSubrectBaseY", 0);

    Some(NgxFeature {
        handle: handle as usize,
        params: params as usize,
    })
}

#[inline]
fn scale_mvec(v: f32, mult: f32) -> f32
{
    (if v.is_finite() && v != 0.0 { v } else { 1.0 }) * mult
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn evaluate(
    list: &ID3D12GraphicsCommandList,
    e: &Evaluation,
    index: u32,
) -> u32
{
    let Some(ngx) = crate::Graphics::Dlss::ngx() else
    {
        return 0xBAD0_0000;
    };

    let (inputs, view) = (e.inputs, e.view);
    let toClip = single(&view.to_clip);
    let fromClip = single(&view.from_clip);
    let [right, up, forward, at] = view.axes();
    let invW = 2.0 / inputs.render[0].max(1) as f32;
    let invH = -2.0 / inputs.render[1].max(1) as f32;
    let mvMult = dlssg_mv_multiplier();

    let map = Map {
        params: e.feature.params as *mut Params,
        layout: ngx.layout,
    };

    let _held = crate::Graphics::Dlss::lock();

    map.set_resource(c"DLSSG.Backbuffer", e.pictures.kept.as_raw());
    map.set_resource(c"DLSSG.MVecs", inputs.copies.vectors.as_raw());
    map.set_resource(c"DLSSG.Depth", inputs.copies.depth.as_raw());
    map.set_resource(
        c"DLSSG.HUDLess",
        e.hudless.map_or(std::ptr::null_mut(), |t| t.as_raw() as *mut c_void),
    );
    map.set_resource(
        c"DLSSG.OutputInterpolated",
        e.pictures.generated[index as usize - 1].as_raw(),
    );

    map.set_u32(c"DLSSG.MultiFrameCount", e.count);
    map.set_u32(c"DLSSG.MultiFrameIndex", index);
    map.set_u32(c"DLSSG.DepthInverted", u32::from(inputs.depth_inverted));
    map.set_u32(c"DLSSG.Reset", u32::from(e.reset && index == 1));
    map.set_u32(c"DLSSG.MvecJittered", u32::from(inputs.vectors_jittered));

    map.set_pointer(c"DLSSG.CameraViewToClip", toClip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToCameraView", fromClip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToPrevClip", e.clip_to_earlier.as_ptr().cast());
    map.set_pointer(c"DLSSG.PrevClipToClip", e.earlier_to_clip.as_ptr().cast());

    map.set_f32(c"DLSSG.JitterOffsetX", inputs.jitter[0] * invW);
    map.set_f32(c"DLSSG.JitterOffsetY", inputs.jitter[1] * invH);
    map.set_f32(c"DLSSG.MvecScaleX", scale_mvec(inputs.vectors_scale[0], mvMult[0]));
    map.set_f32(c"DLSSG.MvecScaleY", scale_mvec(inputs.vectors_scale[1], mvMult[1]));

    map.set_f32(c"DLSSG.CameraPosX", at[0]);
    map.set_f32(c"DLSSG.CameraPosY", at[1]);
    map.set_f32(c"DLSSG.CameraPosZ", at[2]);
    map.set_f32(c"DLSSG.CameraUpX", up[0]);
    map.set_f32(c"DLSSG.CameraUpY", up[1]);
    map.set_f32(c"DLSSG.CameraUpZ", up[2]);
    map.set_f32(c"DLSSG.CameraRightX", right[0]);
    map.set_f32(c"DLSSG.CameraRightY", right[1]);
    map.set_f32(c"DLSSG.CameraRightZ", right[2]);
    map.set_f32(c"DLSSG.CameraFwdX", forward[0]);
    map.set_f32(c"DLSSG.CameraFwdY", forward[1]);
    map.set_f32(c"DLSSG.CameraFwdZ", forward[2]);

    map.set_f32(c"DLSSG.CameraNear", view.near);
    map.set_f32(c"DLSSG.CameraFar", view.far);
    map.set_f32(c"DLSSG.CameraFOV", view.fov);
    map.set_f32(c"DLSSG.CameraAspectRatio", view.aspect);

    map.set_u32(c"DLSSG.MVecsSubrectWidth", inputs.vectors_size[0]);
    map.set_u32(c"DLSSG.MVecsSubrectHeight", inputs.vectors_size[1]);
    map.set_u32(c"DLSSG.DepthSubrectWidth", inputs.render[0]);
    map.set_u32(c"DLSSG.DepthSubrectHeight", inputs.render[1]);

    unsafe {
        (ngx.evaluate)(
            list.as_raw(),
            e.feature.handle as *const c_void,
            map.params,
            std::ptr::null(),
        )
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn give_up(
    generator: Generator,
    why: std::fmt::Arguments,
)
{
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

    if first
    {
        tracing::error!("{} FG disabled: {why}", generator.name());
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn forget_inputs()
{
    held(&PENDING).clear();
    PENDING_ANY.store(false, Relaxed);
    *held(&SUBMITTED) = None;
    *held(&COPIES) = None;
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn switch_off(
    presenting: &mut Option<Presenting>,
    host: &Host,
) -> (Option<IDXGISwapChain3>, Option<Presenting>)
{
    let mut late = None;
    let taken = presenting.take().map(|mut p| {
        late = p.record_catch_up(host);
        p
    });
    forget_inputs();
    GENERATED_EACH.store(0, Relaxed);
    RUNNING.store(0, Relaxed);
    (late, taken)
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn switch_on(
    presenting: &mut Option<Presenting>,
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    window: ([u32; 2], DXGI_FORMAT),
    (generator, wanted): (Generator, u32),
) -> u32
{
    let current = generated_each();
    if wanted == current && running() == Some(generator)
    {
        return current;
    }

    match presenting
    {
        Some(p) =>
        {
            p.anchor = None;
            p.anew = true;
            p.earlier = None;
            p.failures = 0;
            p.vram_paused = false;
            p.vram_low_streak = 0;
            p.vram_paused_at = 0;
            p.refused = None;
        }
        None =>
        {
            forget_inputs();
            let Some(made) = Presenting::new(host, swap_chain, window) else
            {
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
    wanted
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn step_aside(
    mut presenting: MutexGuard<'static, Option<Presenting>>,
    counter: &AtomicU64,
) -> bool
{
    if let Some(p) = presenting.as_mut()
    {
        counter.fetch_add(1, Relaxed);
        p.anew = true;
        p.earlier = None;
    }
    drop(presenting);
    let _swap = held(&SWAP_PRESENT);
    false
}

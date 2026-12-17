use super::*;

pub(in crate::Graphics::Presentation::Dlss) fn make_feature(
    ngx: &Ngx,
    ctx: &Context,
    list: *mut c_void,
    render: [u32; 2],
    output: [u32; 2],
    auto_exposure: bool,
    preset: u32,
) -> Option<Feature> {
    let _zone = crate::Profiling::zone!("upscaler: make the feature");
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        once_failed("allocating a parameter map", result);
        return None;
    }
    let map = Map {
        params,
        layout: ngx.layout,
    };
    let quality = perf_quality(render[0] as f32 / output[0].max(1) as f32);
    let mut flags = 0;
    if ctx.flags & FFX_HDR != 0 {
        flags |= DLSS_IS_HDR;
    }
    if ctx.flags & FFX_DISPLAY_RESOLUTION_MV == 0 {
        flags |= DLSS_MV_LOW_RES;
    }
    if ctx.flags & FFX_MV_JITTERED != 0 {
        flags |= DLSS_MV_JITTERED;
    }
    if ctx.flags & FFX_DEPTH_INVERTED != 0 {
        flags |= DLSS_DEPTH_INVERTED;
    }
    if auto_exposure {
        flags |= DLSS_AUTO_EXPOSURE;
    }
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", render[0]);
    map.set_u32(c"Height", render[1]);
    map.set_u32(c"OutWidth", output[0]);
    map.set_u32(c"OutHeight", output[1]);
    map.set_i32(c"PerfQualityValue", quality);
    map.set_i32(c"DLSS.Feature.Create.Flags", flags);
    map.set_i32(c"DLSS.Enable.Output.Subrects", 0);
    map.set_i32(c"FreeMemOnReleaseFeature", 1);
    for hint in [
        c"DLSS.Hint.Render.Preset.DLAA",
        c"DLSS.Hint.Render.Preset.Quality",
        c"DLSS.Hint.Render.Preset.Balanced",
        c"DLSS.Hint.Render.Preset.Performance",
        c"DLSS.Hint.Render.Preset.UltraPerformance",
        c"DLSS.Hint.Render.Preset.UltraQuality",
    ] {
        map.set_u32(hint, preset);
    }
    let mut handle = std::ptr::null_mut();

    let memory = |when| {
        if let Some(host) = crate::Graphics::Host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the DLSS feature is made");
    // SAFETY: an open host list, a map of the core's and its out pointer.
    let result = unsafe { (ngx.create)(list, NGX_FEATURE_SUPER_SAMPLING, params, &mut handle) };
    memory("right after the DLSS feature is made");
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        once_failed("creating the feature", result);
        return None;
    }
    CREATED.fetch_add(1, Relaxed);
    tracing::info!(
        render = format_args!("{}x{}", render[0], render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        perf_quality = quality,
        preset = preset_name(preset),
        flags = format_args!("{flags:#x}"),
        "DLSS: feature made"
    );
    Some(Feature {
        handle: handle as usize,
        params: params as usize,
        render,
        output,
        auto_exposure,
        preset,
        last_eval: Mutex::new(None),
    })
}

pub(in crate::Graphics::Presentation::Dlss) fn input(list: &crate::Graphics::Host::HostList, resource: This) -> Option<*mut c_void> {
    input_resource(list, resource).map(ID3D12Resource::as_raw)
}

pub(crate) fn input_resource<'a>(
    list: &crate::Graphics::Host::HostList,
    resource: This,
) -> Option<&'a ID3D12Resource> {
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    if resource.is_null() {
        return None;
    }
    let aliased = crate::Graphics::Resource::alias_of(resource)
        .is_some_and(|source| crate::Graphics::Texture::alias(list, resource, source));
    let _ = aliased;
    crate::Graphics::List::uses(list, resource, NON_PIXEL_SHADER_RESOURCE);
    crate::Graphics::Resource::host_resource(resource)
}

pub(in crate::Graphics::Presentation::Dlss) fn output(list: &crate::Graphics::Host::HostList, resource: This) -> Option<*mut c_void> {
    output_resource(list, resource).map(ID3D12Resource::as_raw)
}

pub(crate) fn output_resource<'a>(
    list: &crate::Graphics::Host::HostList,
    resource: This,
) -> Option<&'a ID3D12Resource> {
    const UNORDERED_ACCESS: u32 = 0x8;
    if resource.is_null() {
        return None;
    }
    crate::Graphics::List::uses(list, resource, UNORDERED_ACCESS);
    crate::Graphics::Resource::host_resource(resource)
}

pub extern "system" fn dispatch(context: *mut *mut c_void, desc: *const u8) -> u32 {
    let _zone = crate::Profiling::zone!("upscaler: evaluate");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != DISPATCH_UPSCALE {
        once_unknown("dispatch", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    // SAFETY: app slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: made by `create_context`, alive until the title destroys it.
    let ctx = unsafe { &*ctx.cast::<Context>() };
    let title_list = read::<usize>(desc, 0x10) as This;

    let resource = |offset: usize| read::<usize>(desc, offset) as This;
    let (color, depth, vectors, exposure, reactive, out) = (
        resource(0x18),
        resource(0x48),
        resource(0x78),
        resource(0xA8),
        resource(0xD8),
        resource(0x138),
    );

    let reactive_state: u32 = read(desc, 0xD8 + 0x28);
    let mut jitter: [f32; 2] = [read(desc, 0x168), read(desc, 0x16C)];
    if ctx.fsr.is_none() && NGX.get().is_some_and(|ngx| ngx.negate_jitter) {
        jitter = [-jitter[0], -jitter[1]];
    }
    let scale: [f32; 2] = [read(desc, 0x170), read(desc, 0x174)];
    let render: [u32; 2] = [read(desc, 0x178), read(desc, 0x17C)];
    let upscale: [u32; 2] = [read(desc, 0x180), read(desc, 0x184)];
    let frame_ms: f32 = read(desc, 0x190);
    let pre_exposure: f32 = read(desc, 0x194);
    let reset = read::<u8>(desc, 0x198) != 0;
    let dispatch_flags: u32 = read(desc, 0x1AC);
    if dispatch_flags != 0 && ctx.fsr.is_none() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                flags = format_args!("{dispatch_flags:#x}"),
                "DLSS: a dispatch has FidelityFX flags DLSS has no input for (said once)"
            );
        }
    }
    for (i, v) in render.iter().chain(&upscale).enumerate() {
        SIZES[i].store(*v, Relaxed);
    }
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                render = format_args!("{}x{}", render[0], render[1]),
                upscale = format_args!("{}x{}", upscale[0], upscale[1]),
                jitter = format_args!("{} {}", jitter[0], jitter[1]),
                motion_scale = format_args!("{} {}", scale[0], scale[1]),
                frame_ms,
                pre_exposure,
                reset,
                exposure_given = !exposure.is_null(),
                reactive_given = !reactive.is_null(),
                reactive_used = reactive_enabled() && !reactive.is_null(),
                upscaler = if ctx.fsr.is_some() { "FSR" } else { "DLSS" },
                "upscaler: app first upscaler dispatch"
            );
        }
    }
    if let Some(fsr) = &ctx.fsr {
        crate::Graphics::List::with_state(title_list, |list, _state| {
            let _ = sanitize_hdr_color(list, color, render);
        });
        return crate::Graphics::Fsr::dispatch(fsr, ctx.flags, desc, title_list);
    }
    let Some(ngx) = NGX.get() else {
        return FFX_ERROR;
    };
    let mut code = FFX_ERROR;
    let mut ran = false;
    let (title_depth, title_vectors) = (depth, vectors);
    crate::Graphics::List::with_state(title_list, |list, state| {
        ran = true;
        let _ = sanitize_hdr_color(list, color, render);
        let found = (
            input(list, color),
            input(list, depth),
            input(list, vectors),
            output(list, out),
        );
        let (Some(color), Some(depth), Some(vectors), Some(out)) = found else {
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    colour = found.0.is_some(),
                    depth = found.1.is_some(),
                    motion_vectors = found.2.is_some(),
                    output = found.3.is_some(),
                    "DLSS: a dispatch recorded nothing; a resource the title named has no host copy (false), and the \
                     output keeps what it had (said once; counted)"
                );
            }
            return;
        };
        let exposure = input(list, exposure);
        if exposure.is_none() {
            NO_EXPOSURE.fetch_add(1, Relaxed);
        }
        let raw = list.list.as_raw();
        let wanted_render = [
            ctx.max_render[0].max(render[0]),
            ctx.max_render[1].max(render[1]),
        ];

        let mut made_here = false;
        let wanted_preset = active_preset();
        let (feature, old) = {
            let mut slot = ctx.feature.lock().unwrap_or_else(|e| e.into_inner());

            let auto_exposure = auto_exposure_override()
                .unwrap_or(ctx.flags & FFX_AUTO_EXPOSURE != 0 || exposure.is_none());
            let fits = slot.as_ref().is_some_and(|f| {
                f.output == upscale
                    && render[0] <= f.render[0]
                    && render[1] <= f.render[1]
                    && f.preset == wanted_preset
                    && (f.auto_exposure || !auto_exposure)
            });
            let asked = (wanted_render, upscale, auto_exposure, wanted_preset);
            let mut refused = ctx.refused.lock().unwrap_or_else(|e| e.into_inner());
            if fits {
                (slot.clone(), None)
            } else if *refused == Some(asked) {
                (None, slot.take())
            } else {
                made_here = true;
                let made = {
                    let _held = lock();
                    make_feature(
                        ngx,
                        ctx,
                        raw,
                        wanted_render,
                        upscale,
                        auto_exposure,
                        wanted_preset,
                    )
                };
                *refused = made.is_none().then_some(asked);
                let feature = made.map(Arc::new);
                let old = std::mem::replace(&mut *slot, feature.clone());
                (feature, old)
            }
        };

        drop(old);
        let Some(feature) = feature else {
            if made_here {
                state.after_foreign(list);
            }
            return;
        };

        let mut reactive_moved: Option<(u32, u32)> = None;
        let reactive_raw = if reactive_enabled() && !reactive.is_null() {
            if crate::Graphics::Resource::host_side(reactive).is_some()
                && reactive_state & crate::Graphics::Ffx::STATE_COMPUTE_READ == 0
            {
                let from = ffx_legacy_state(reactive_state);
                let to = 0x40u32;
                if from != to {
                    crate::Graphics::Barriers::title_transition(
                        list,
                        reactive as usize,
                        u32::MAX,
                        from,
                        to,
                    );
                    reactive_moved = Some((from, to));
                }
            }
            input(list, reactive).unwrap_or(std::ptr::null_mut())
        } else {
            std::ptr::null_mut()
        };
        let map = Map {
            params: feature.params as *mut Params,
            layout: ngx.layout,
        };
        let exposure_raw = effective_exposure(feature.auto_exposure, exposure);
        let mv_scale = [safe_mv_scale(scale[0]), safe_mv_scale(scale[1])];
        let pre_exp = safe_pre_exposure(pre_exposure);
        let dt_ms = safe_frame_ms(frame_ms);
        let reset_i32 = i32::from(reset);
        let fast = fast_record();
        let result = {
            let _held = lock();
            if fast {
                let now_eval = LastEvalParams::from_frame(
                    color as usize,
                    out as usize,
                    depth as usize,
                    vectors as usize,
                    exposure_raw as usize,
                    reactive_raw as usize,
                    jitter,
                    mv_scale,
                    reset_i32,
                    render,
                    pre_exp,
                    dt_ms,
                );
                let mut prev_slot = feature.last_eval.lock().unwrap_or_else(|e| e.into_inner());
                let prev = *prev_slot;
                if prev.is_none_or(|p| p.color != now_eval.color) {
                    map.set_resource(c"Color", color);
                }
                if prev.is_none_or(|p| p.out != now_eval.out) {
                    map.set_resource(c"Output", out);
                }
                if prev.is_none_or(|p| p.depth != now_eval.depth) {
                    map.set_resource(c"Depth", depth);
                }
                if prev.is_none_or(|p| p.vectors != now_eval.vectors) {
                    map.set_resource(c"MotionVectors", vectors);
                }
                if prev.is_none_or(|p| p.exposure != now_eval.exposure) {
                    map.set_resource(c"ExposureTexture", exposure_raw);
                }
                if prev.is_none_or(|p| p.reactive != now_eval.reactive) {
                    map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", reactive_raw);
                }
                if prev.is_none_or(|p| p.jitter[0] != now_eval.jitter[0]) {
                    map.set_f32(c"Jitter.Offset.X", jitter[0]);
                }
                if prev.is_none_or(|p| p.jitter[1] != now_eval.jitter[1]) {
                    map.set_f32(c"Jitter.Offset.Y", jitter[1]);
                }
                if prev.is_none_or(|p| p.mv_scale[0] != now_eval.mv_scale[0]) {
                    map.set_f32(c"MV.Scale.X", mv_scale[0]);
                }
                if prev.is_none_or(|p| p.mv_scale[1] != now_eval.mv_scale[1]) {
                    map.set_f32(c"MV.Scale.Y", mv_scale[1]);
                }
                if prev.is_none_or(|p| p.reset != now_eval.reset) {
                    map.set_i32(c"Reset", reset_i32);
                }
                if prev.is_none() {
                    map.set_f32(c"Sharpness", 0.0);
                    map.set_f32(c"DLSS.Exposure.Scale", 1.0);
                }
                if prev.is_none_or(|p| p.render[0] != now_eval.render[0]) {
                    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
                }
                if prev.is_none_or(|p| p.render[1] != now_eval.render[1]) {
                    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
                }
                if prev.is_none_or(|p| p.pre_exposure != now_eval.pre_exposure) {
                    map.set_f32(c"DLSS.Pre.Exposure", pre_exp);
                }
                if prev.is_none_or(|p| p.frame_ms != now_eval.frame_ms) {
                    map.set_f32(c"FrameTimeDeltaInMsec", dt_ms);
                }
                *prev_slot = Some(now_eval);
            } else {
                map.set_resource(c"Color", color);
                map.set_resource(c"Output", out);
                map.set_resource(c"Depth", depth);
                map.set_resource(c"MotionVectors", vectors);
                map.set_resource(c"ExposureTexture", exposure_raw);
                map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", reactive_raw);
                map.set_f32(c"Jitter.Offset.X", jitter[0]);
                map.set_f32(c"Jitter.Offset.Y", jitter[1]);
                map.set_f32(c"MV.Scale.X", mv_scale[0]);
                map.set_f32(c"MV.Scale.Y", mv_scale[1]);
                map.set_i32(c"Reset", reset_i32);
                map.set_f32(c"Sharpness", 0.0);
                map.set_u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
                map.set_u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
                map.set_f32(c"DLSS.Pre.Exposure", pre_exp);
                map.set_f32(c"DLSS.Exposure.Scale", 1.0);
                map.set_f32(c"FrameTimeDeltaInMsec", dt_ms);
            }
            // SAFETY: an open host list, a live feature and its map.
            unsafe {
                (ngx.evaluate)(
                    raw,
                    feature.handle as *const c_void,
                    map.params,
                    std::ptr::null(),
                )
            }
        };
        if let Some((from, to)) = reactive_moved {
            crate::Graphics::Barriers::title_transition(list, reactive as usize, u32::MAX, to, from);
        }

        state.after_foreign(list);

        list.hold(Box::new(feature));
        if succeeded(result) {
            EVALUATED.fetch_add(1, Relaxed);
            RESETS.fetch_add(u64::from(reset), Relaxed);
            code = FFX_OK;
            crate::Graphics::Sharpen::record(list, state, out, ctx.flags & FFX_HDR != 0);

            crate::Graphics::DlssFrameGen::dispatched(
                list,
                title_list,
                &crate::Graphics::DlssFrameGen::Dispatched {
                    depth: title_depth,
                    vectors: title_vectors,
                    render,
                    upscale,
                    vectors_scale: scale,
                    jitter,
                    reset,
                    planes: [read(desc, 0x19C), read(desc, 0x1A0)],
                    fov: read(desc, 0x1A4),
                    depth_inverted: ctx.flags & FFX_DEPTH_INVERTED != 0,
                    vectors_jittered: ctx.flags & FFX_MV_JITTERED != 0,
                    vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
                },
            );
        } else {
            once_failed("evaluating", result);
        }
    });
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                list = format_args!("{:#x}", title_list as usize),
                "DLSS: a dispatch recorded nothing; the list the title named has no host list, and the output keeps \
                 what it had (said once; counted)"
            );
        }
    }
    code
}

// SAFETY: two integers that name NGX objects; they are used under `LOCK`.
unsafe impl Send for Feature {}

// SAFETY: as above.
unsafe impl Sync for Feature {}

/*Pre-upscaler GPU HDR NaN/Inf/negative texel neighbor-fill pass (prevents black squares around bright lights and edges).*/
const SANITIZE_HDR_HLSL: &str = r#"
cbuffer Dim : register(b0)
{
    uint width;
    uint height;
};
RWTexture2D<float4> img : register(u0);

[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID)
{
    if (at.x >= width || at.y >= height) return;
    float4 c = img[at.xy];
    bool bad = any(isnan(c.rgb)) || any(isinf(c.rgb)) || any(c.rgb < 0.0) || any(c.rgb > 65000.0);
    float center_max = bad ? 0.0 : max(c.r, max(c.g, c.b));
    /*Catch both exact 0.0 zeroed-NaN pixels and fog-lifted dark dots (< 0.015) that are >= 4.5x darker than a completely surrounding lit ring.*/
    bool maybe_black_speck = !bad && (center_max < 0.015);
    if (!bad && !maybe_black_speck) return;
    float bright_thresh = max(center_max * 4.5, 0.025);
    /*Average valid 8-neighbors with per-sample HDR clamp (4.0) so NaN texels and isolated 1x1..3x1 / 2x2 black dots blend cleanly without white sparkles.*/
    float3 sum = 0.0;
    float count = 0.0;
    float3 lit_sum = 0.0;
    float lit_count = 0.0;
    uint inner_lit = 0;
    [unroll]
    for (int dy = -1; dy <= 1; dy++)
    {
        [unroll]
        for (int dx = -1; dx <= 1; dx++)
        {
            if (dx == 0 && dy == 0) continue;
            int2 q = clamp(int2(at.xy) + int2(dx, dy), int2(0, 0), int2(width - 1, height - 1));
            float3 n = img[q].rgb;
            if (!any(isnan(n)) && !any(isinf(n)) && all(n >= 0.0) && all(n <= 65000.0))
            {
                float3 nc = min(n, 4.0);
                sum += nc;
                count += 1.0;
                if (max(n.r, max(n.g, n.b)) > bright_thresh)
                {
                    inner_lit++;
                    lit_sum += nc;
                    lit_count += 1.0;
                }
            }
        }
    }
    if (maybe_black_speck)
    {
        /*Check the 16-pixel 5x5 outer ring: isolated 1x1..3x1 / 2x2 black dots have >=15/16 (or 16/16) much-brighter outer pixels, whereas any 1px wire/fence/edge cuts >=2 outer pixels (<=14) and stays untouched.*/
        uint outer_lit = 0;
        float3 outer_sum = 0.0;
        float outer_count = 0.0;
        [unroll]
        for (int oy = -2; oy <= 2; oy++)
        {
            [unroll]
            for (int ox = -2; ox <= 2; ox++)
            {
                if (abs(ox) < 2 && abs(oy) < 2) continue;
                int2 q = clamp(int2(at.xy) + int2(ox, oy), int2(0, 0), int2(width - 1, height - 1));
                float3 n = img[q].rgb;
                if (!any(isnan(n)) && !any(isinf(n)) && all(n >= 0.0) && all(n <= 65000.0))
                {
                    if (max(n.r, max(n.g, n.b)) > bright_thresh)
                    {
                        outer_lit++;
                        outer_sum += min(n, 4.0);
                        outer_count += 1.0;
                    }
                }
            }
        }
        bool isolated = (inner_lit >= 7) || (outer_lit == 16) || (inner_lit >= 6 && outer_lit >= 15);
        if (!isolated) return;
        if (lit_count == 0.0 && outer_count > 0.0)
        {
            lit_sum = outer_sum;
            lit_count = outer_count;
        }
        float3 fill = (lit_count > 0.0) ? (lit_sum / lit_count) : ((count > 0.0) ? (sum / count) : 0.0);
        float a = (isnan(c.a) || isinf(c.a)) ? 1.0 : saturate(c.a);
        img[at.xy] = float4(fill, a);
        return;
    }
    if (count == 0.0)
    {
        /*Fallback wider rings so multi-pixel NaN/negative blocks never turn into solid black rectangles.*/
        static const int2 DIRS[8] = {
            int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1),
            int2(-1, -1), int2(1, -1), int2(-1, 1), int2(1, 1)
        };
        [unroll]
        for (int r = 4; r <= 12; r += 4)
        {
            if (count > 0.0) break;
            [unroll]
            for (int i = 0; i < 8; i++)
            {
                int2 q = clamp(int2(at.xy) + DIRS[i] * r, int2(0, 0), int2(width - 1, height - 1));
                float3 n = img[q].rgb;
                if (!any(isnan(n)) && !any(isinf(n)) && all(n >= 0.0) && all(n <= 65000.0))
                {
                    sum += min(n, 4.0);
                    count += 1.0;
                }
            }
        }
    }
    float3 clean = (count > 0.0) ? (sum / count) : 0.0;
    float a = (isnan(c.a) || isinf(c.a)) ? 1.0 : saturate(c.a);
    img[at.xy] = float4(clean, a);
}
"#;

struct SanitizePass
{
    views: windows::Win32::Graphics::Direct3D12::ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: std::sync::atomic::AtomicU32,
    root: windows::Win32::Graphics::Direct3D12::ID3D12RootSignature,
    pso: windows::Win32::Graphics::Direct3D12::ID3D12PipelineState,
}

// SAFETY: D3D12 COM objects are free-threaded.
unsafe impl Send for SanitizePass {}
// SAFETY: D3D12 COM objects are free-threaded.
unsafe impl Sync for SanitizePass {}

const SANITIZE_SLOTS: u32 = 64;

fn sanitize_pass(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device) -> Option<&'static SanitizePass>
{
    use windows::Win32::Graphics::Direct3D::ID3DBlob;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::s;

    static PASS: OnceLock<Option<SanitizePass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let code = crate::Graphics::Host::compile(SANITIZE_HDR_HLSL, s!("main"), s!("cs_5_1")).ok()?;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        };
        let params = [
            crate::Graphics::Host::root_param_constants(0, 2),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &range,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 0,
            pStaticSamplers: std::ptr::null(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: valid root signature, descriptor heap, and compute PSO descriptions.
        unsafe {
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).ok()?;
            let blob = blob?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes).ok()?;
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
                .ok()?;
            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let views: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: SANITIZE_SLOTS,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .ok()?;
            Some(SanitizePass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: std::sync::atomic::AtomicU32::new(0),
                root,
                pso,
            })
        }
    })
    .as_ref()
}

pub(crate) fn sanitize_host_texture(
    device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
    list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    res: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    render: [u32; 2],
) -> bool
{
    use windows::Win32::Graphics::Direct3D12::*;

    if render[0] == 0 || render[1] == 0
    {
        return false;
    }
    // SAFETY: live D3D12 resource.
    let desc = unsafe { res.GetDesc() };
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.SampleDesc.Count != 1
        || (desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0) == 0
    {
        return false;
    }
    let Some(pass) = sanitize_pass(device) else
    {
        return false;
    };
    let slot = pass.next.fetch_add(1, Relaxed) % SANITIZE_SLOTS;
    let cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: pass.cpu + (slot * pass.step) as usize,
    };
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE {
        ptr: pass.gpu + u64::from(slot * pass.step),
    };
    let uav_desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV {
                MipSlice: 0,
                PlaneSlice: 0,
            },
        },
    };
    let w = render[0].min(desc.Width as u32);
    let h = render[1].min(desc.Height);
    let dims = [w, h];
    let uav_barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                pResource: std::mem::ManuallyDrop::new(Some(res.clone())),
            }),
        },
    };

    // SAFETY: valid device, open command list, live UAV resource and shader-visible heap.
    unsafe {
        device.CreateUnorderedAccessView(res, None, Some(&uav_desc), cpu);
        list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        list.SetComputeRootSignature(&pass.root);
        list.SetPipelineState(&pass.pso);
        list.SetComputeRoot32BitConstants(0, 2, dims.as_ptr().cast(), 0);
        list.SetComputeRootDescriptorTable(1, gpu);
        list.Dispatch(w.div_ceil(8), h.div_ceil(8), 1);
        list.ResourceBarrier(&[uav_barrier]);
    }
    true
}

fn sanitize_hdr_color(
    list: &crate::Graphics::Host::HostList,
    title_color: This,
    render: [u32; 2],
) -> bool
{
    use windows::Win32::Graphics::Direct3D12::*;

    if title_color.is_null() || render[0] == 0 || render[1] == 0
    {
        return false;
    }
    let Some(host) = crate::Graphics::Host::host() else
    {
        return false;
    };
    let Some(res) = crate::Graphics::Resource::host_resource(title_color) else
    {
        return false;
    };
    // SAFETY: live D3D12 resource.
    let desc = unsafe { res.GetDesc() };
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.SampleDesc.Count != 1
        || (desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0) == 0
    {
        return false;
    }
    let Some(pass) = sanitize_pass(&host.device) else
    {
        return false;
    };

    /*Transition color into UNORDERED_ACCESS via SeriesEmu's layout tracker so barriers stay 100% valid.*/
    let Some(uav_res) = output_resource(list, title_color) else
    {
        return false;
    };
    let slot = pass.next.fetch_add(1, Relaxed) % SANITIZE_SLOTS;
    let cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: pass.cpu + (slot * pass.step) as usize,
    };
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE {
        ptr: pass.gpu + u64::from(slot * pass.step),
    };
    let uav_desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV {
                MipSlice: 0,
                PlaneSlice: 0,
            },
        },
    };
    let w = render[0].min(desc.Width as u32);
    let h = render[1].min(desc.Height);
    let dims = [w, h];

    // SAFETY: valid device, open command list, live UAV resource and shader-visible heap.
    unsafe {
        host.device
            .CreateUnorderedAccessView(uav_res, None, Some(&uav_desc), cpu);
        let l = &list.list;
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(&pass.pso);
        l.SetComputeRoot32BitConstants(0, 2, dims.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, gpu);
        l.Dispatch(w.div_ceil(8), h.div_ceil(8), 1);
    }
    crate::Graphics::Barriers::uav_wait(list);
    true
}

#[cfg(test)]
mod SanitizeTests
{
    use super::*;

    #[test]
    fn SanitizeHdrShaderCompiles()
    {
        let code = crate::Graphics::Host::compile(
            SANITIZE_HDR_HLSL,
            windows::core::s!("main"),
            windows::core::s!("cs_5_1"),
        )
        .expect("SANITIZE_HDR_HLSL must compile with FXC");
        assert!(!code.is_empty());
    }
}

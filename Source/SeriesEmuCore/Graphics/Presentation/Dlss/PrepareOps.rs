use super::*;

pub fn prepare() -> Result<String, String> {
    let _zone = crate::Profiling::zone!("upscaler: prepare");
    let host = crate::Graphics::Host::host().ok_or("no host D3D12 device")?;
    if !crate::Graphics::Device::is_discrete_nvidia() {
        let vendor = crate::Graphics::Device::adapter_vendor_id();
        let adapter = crate::Graphics::Device::active_adapter()
            .map(|a| a.name.as_str())
            .unwrap_or("non-NVIDIA adapter");
        tracing::info!(
            vendor_id = format_args!("{vendor:#06x}"),
            adapter,
            "DLSS: skipping NGX probe/init on non-NVIDIA adapter"
        );
        return Err(format!(
            "host adapter is not a discrete NVIDIA GPU ({adapter}, vendor {vendor:#06x}); skipping NGX"
        ));
    }
    let (module, core) = load_core()?;
    let init = export(module, c"NVSDK_NGX_D3D12_Init_ProjectID")?;
    let get_capability = export(module, c"NVSDK_NGX_D3D12_GetCapabilityParameters")?;
    let allocate = export(module, c"NVSDK_NGX_D3D12_AllocateParameters")?;
    let destroy = export(module, c"NVSDK_NGX_D3D12_DestroyParameters")?;
    let create = export(module, c"NVSDK_NGX_D3D12_CreateFeature")?;
    let evaluate = export(module, c"NVSDK_NGX_D3D12_EvaluateFeature")?;
    let release = export(module, c"NVSDK_NGX_D3D12_ReleaseFeature")?;
    // SAFETY: the core's exports, of these signatures (`nvsdk_ngx.h`).
    let (init, get_capability, allocate, destroy, create, evaluate, release): (
        InitProjectId,
        GetParams,
        GetParams,
        DestroyParams,
        CreateFeature,
        EvaluateFeature,
        ReleaseFeature,
    ) = unsafe {
        (
            std::mem::transmute::<usize, InitProjectId>(init),
            std::mem::transmute::<usize, GetParams>(get_capability),
            std::mem::transmute::<usize, GetParams>(allocate),
            std::mem::transmute::<usize, DestroyParams>(destroy),
            std::mem::transmute::<usize, CreateFeature>(create),
            std::mem::transmute::<usize, EvaluateFeature>(evaluate),
            std::mem::transmute::<usize, ReleaseFeature>(release),
        )
    };

    let model_paths = discover_model_paths();
    let model_summary = if model_paths.is_empty() {
        None
    } else {
        Some(
            model_paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join("; "),
        )
    };

    let paths: &'static [*const u16] = Box::leak(
        model_paths
            .iter()
            .map(|p| Box::leak(wide(&p.to_string_lossy()).into_boxed_slice()).as_ptr())
            .collect(),
    );
    let log = None::<String>.is_some_and(|v| v.trim() == "1");
    let info: &'static CommonInfo = Box::leak(Box::new(CommonInfo {
        paths: if paths.is_empty() {
            std::ptr::null()
        } else {
            paths.as_ptr()
        },
        path_count: paths.len() as u32,
        internal: std::ptr::null_mut(),
        log: log.then_some(ngx_log as LogCallback),
        log_level: u32::from(log),
        other_sinks_off: false,
    }));

    let data = wide(&std::env::temp_dir().to_string_lossy());

    const PROJECT: &std::ffi::CStr = c"6e0c1f52-5b0a-4c1e-9d63-2f1a7c9b4d10";
    // SAFETY: the export, with terminated strings, the live host device and

    let result = unsafe {
        init(
            PROJECT.as_ptr().cast(),
            NGX_ENGINE_CUSTOM,
            c"1.0".as_ptr().cast(),
            data.as_ptr(),
            host.device.as_raw(),
            NGX_VERSION_API,
            info,
        )
    };
    if !succeeded(result) {
        return Err(format!("NGX init refused ({result:#x}; core {core})"));
    }
    let layout =
        probe(allocate, destroy).ok_or("NGX's parameter maps have neither known layout")?;
    let mut caps = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { get_capability(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!("NGX gave no capability parameters ({result:#x})"));
    }
    let map = Map {
        params: caps,
        layout,
    };
    let available = map.get_i32(c"SuperSampling.Available");
    let old_driver = map.get_i32(c"SuperSampling.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"SuperSampling.FeatureInitResult");
    // SAFETY: a map from `get_capability`, which the caller destroys.
    unsafe { destroy(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err("DLSS needs a newer driver".to_owned());
    }
    if available != Some(1) {
        return Err(format!(
            "DLSS is not available (SuperSampling.Available {available:?}, FeatureInitResult {init_result:?}; \
             model folders: {})",
            model_summary.as_deref().unwrap_or(
                "none: place DLLs in nvidia-sdk\\"
            )
        ));
    }
    let (preset, preset_reason) = preset_with_reason();
    tracing::info!(
        preset = preset_name(preset),
        preset_id = preset,
        vendor_id = format_args!("{:#06x}", crate::Graphics::Device::adapter_vendor_id()),
        device_id = format_args!("{:#06x}", crate::Graphics::Device::adapter_device_id()),
        reason = preset_reason,
        "DLSS: render preset selected"
    );
    let negate_jitter = None::<String>
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("negate"));
    let fast = fast_record();
    let auto_exp = auto_exposure_override();
    let reactive = reactive_enabled();
    let _ = NGX.set(Ngx {
        capability: get_capability,
        allocate,
        destroy,
        create,
        evaluate,
        release,
        layout,
        preset,
        negate_jitter,
    });
    Ok(format!(
        "NGX core {core}, model folders {}, preset {} ({preset_reason}), parameter maps with {}{}{}{}{}",
        model_summary
            .as_deref()
            .unwrap_or("none (the program's own)"),
        preset_name(preset),
        layout.name,
        if negate_jitter {
            ", jitter negated"
        } else {
            ""
        },
        if fast {
            ", fast-record on"
        } else {
            ""
        },
        if !reactive {
            ", reactive mask off"
        } else {
            ""
        },
        match auto_exp {
            Some(true) => ", auto-exposure forced on",
            Some(false) => ", auto-exposure forced off",
            None => "",
        }
    ))
}

pub fn mode_picked(picked: u32, answered: u32) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if picked != answered && !SAID.swap(true, Relaxed) {
        tracing::debug!(
            picked,
            answered,
            "upscaler: app mode pick answered with FidelityFX in place of its own, run by DLSS or FSR"
        );
    }
    FORCED.fetch_add(u64::from(picked != answered), Relaxed);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Graphics::Presentation::Dlss) struct LastEvalParams {
    pub(in crate::Graphics::Presentation::Dlss) color: usize,
    pub(in crate::Graphics::Presentation::Dlss) out: usize,
    pub(in crate::Graphics::Presentation::Dlss) depth: usize,
    pub(in crate::Graphics::Presentation::Dlss) vectors: usize,
    pub(in crate::Graphics::Presentation::Dlss) exposure: usize,
    pub(in crate::Graphics::Presentation::Dlss) reactive: usize,
    pub(in crate::Graphics::Presentation::Dlss) jitter: [u32; 2],
    pub(in crate::Graphics::Presentation::Dlss) mv_scale: [u32; 2],
    pub(in crate::Graphics::Presentation::Dlss) reset: i32,
    pub(in crate::Graphics::Presentation::Dlss) render: [u32; 2],
    pub(in crate::Graphics::Presentation::Dlss) pre_exposure: u32,
    pub(in crate::Graphics::Presentation::Dlss) frame_ms: u32,
}

impl LastEvalParams {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::Graphics::Presentation::Dlss) fn from_frame(
        color: usize,
        out: usize,
        depth: usize,
        vectors: usize,
        exposure: usize,
        reactive: usize,
        jitter: [f32; 2],
        mv_scale: [f32; 2],
        reset: i32,
        render: [u32; 2],
        pre_exposure: f32,
        frame_ms: f32,
    ) -> Self {
        Self {
            color,
            out,
            depth,
            vectors,
            exposure,
            reactive,
            jitter: [jitter[0].to_bits(), jitter[1].to_bits()],
            mv_scale: [mv_scale[0].to_bits(), mv_scale[1].to_bits()],
            reset,
            render,
            pre_exposure: pre_exposure.to_bits(),
            frame_ms: frame_ms.to_bits(),
        }
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn safe_mv_scale(v: f32) -> f32 {
    if !v.is_finite() || v == 0.0 { 1.0 } else { v }
}

pub(in crate::Graphics::Presentation::Dlss) fn safe_pre_exposure(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 { 1.0 } else { v }
}

pub(in crate::Graphics::Presentation::Dlss) fn safe_frame_ms(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        16.667
    } else {
        v
    }
}

pub(in crate::Graphics::Presentation::Dlss) struct Feature {
    pub(in crate::Graphics::Presentation::Dlss) handle: usize,
    pub(in crate::Graphics::Presentation::Dlss) params: usize,

    pub(in crate::Graphics::Presentation::Dlss) render: [u32; 2],
    pub(in crate::Graphics::Presentation::Dlss) output: [u32; 2],

    pub(in crate::Graphics::Presentation::Dlss) auto_exposure: bool,

    pub(in crate::Graphics::Presentation::Dlss) preset: u32,

    pub(in crate::Graphics::Presentation::Dlss) last_eval: Mutex<Option<LastEvalParams>>,
}

impl Drop for Feature {
    fn drop(&mut self) {
        let Some(ngx) = NGX.get() else { return };
        let _held = lock();
        // SAFETY: a handle and a map from the core, used by nothing that is

        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if !succeeded(result) {
                tracing::warn!(
                    result = format_args!("{result:#x}"),
                    "DLSS: a feature could not be released"
                );
            }
            (ngx.destroy)(self.params as *mut Params);
        }
        RELEASED.fetch_add(1, Relaxed);
    }
}

pub(in crate::Graphics::Presentation::Dlss) struct Context {
    pub(in crate::Graphics::Presentation::Dlss) flags: u32,
    pub(in crate::Graphics::Presentation::Dlss) max_render: [u32; 2],
    pub(in crate::Graphics::Presentation::Dlss) max_upscale: [u32; 2],
    pub(in crate::Graphics::Presentation::Dlss) feature: Mutex<Option<Arc<Feature>>>,

    pub(in crate::Graphics::Presentation::Dlss) refused: Mutex<Option<([u32; 2], [u32; 2], bool, u32)>>,

    pub(in crate::Graphics::Presentation::Dlss) fsr: Option<crate::Graphics::Fsr::Context>,
}

pub(in crate::Graphics::Presentation::Dlss) static CREATED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Dlss) static RELEASED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Dlss) static FORCED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Dlss) static EVALUATED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Dlss) static FAILED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Dlss) static RESETS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Dlss) static SKIPPED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Dlss) static NO_EXPOSURE: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Dlss) static QUERIES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(in crate::Graphics::Presentation::Dlss) static SIZES: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

pub(in crate::Graphics::Presentation::Dlss) fn header_type(desc: *const u8) -> u64 {
    // SAFETY: the title passes a description, its type first.
    unsafe { desc.cast::<u64>().read_unaligned() }
}

pub(in crate::Graphics::Presentation::Dlss) fn read<T: Copy>(desc: *const u8, offset: usize) -> T {
    // SAFETY: a field of the description the title passed, by the layout

    unsafe { desc.add(offset).cast::<T>().read_unaligned() }
}

pub extern "system" fn create_context(
    context: *mut *mut c_void,
    desc: *const u8,
    _alloc: *const c_void,
) -> u32 {
    let _zone = crate::Profiling::zone!("upscaler: create context");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != CREATE_UPSCALE {
        once_unknown("create", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    let upscaler = match upscaler_of(taken()) {
        OWN => [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(DLSS),
        u => u,
    };
    let (fsr, code) = match upscaler {
        FSR => {
            let (fsr, code) = crate::Graphics::Fsr::create(desc);
            (Some(fsr), code)
        }
        _ => (None, FFX_OK),
    };
    let ctx = Context {
        flags: read(desc, 0x10),
        max_render: [read(desc, 0x14), read(desc, 0x18)],
        max_upscale: [read(desc, 0x1C), read(desc, 0x20)],
        feature: Mutex::new(None),
        refused: Mutex::new(None),
        fsr,
    };
    tracing::info!(
        upscaler = name(upscaler),
        flags = format_args!("{:#x}", ctx.flags),
        hdr = ctx.flags & FFX_HDR != 0,
        depth_inverted = ctx.flags & FFX_DEPTH_INVERTED != 0,
        auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0,
        max_render = format_args!("{}x{}", ctx.max_render[0], ctx.max_render[1]),
        max_upscale = format_args!("{}x{}", ctx.max_upscale[0], ctx.max_upscale[1]),
        "upscaler: the title made its FidelityFX context"
    );
    // SAFETY: app slot for the context.
    unsafe { context.write(Box::into_raw(Box::new(ctx)).cast()) };
    code
}

pub extern "system" fn destroy_context(context: *mut *mut c_void, _alloc: *const c_void) -> u32 {
    if context.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: app slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: made by `create_context`; the title destroys it once.
    drop(unsafe { Box::from_raw(ctx.cast::<Context>()) });
    // SAFETY: app slot.
    unsafe { context.write(std::ptr::null_mut()) };
    tracing::debug!("upscaler: the title destroyed its FidelityFX context");
    FFX_OK
}

pub(in crate::Graphics::Presentation::Dlss) fn halton(index: i32, base: i32) -> f32 {
    let (mut f, mut result) = (1.0f32, 0.0f32);
    let mut current = index;
    while current > 0 {
        f /= base as f32;
        result += f * (current % base) as f32;
        current = (current as f32 / base as f32).floor() as i32;
    }
    result
}

pub extern "system" fn query(context: *mut *mut c_void, desc: *mut u8) -> u32 {
    if desc.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: app slot, holding what `create_context` wrote.
    let ctx = if context.is_null() {
        std::ptr::null_mut()
    } else {
        unsafe { context.read() }
    };
    if !ctx.is_null() {
        // SAFETY: made by `create_context`, alive until the title destroys

        let ctx = unsafe { &*ctx.cast::<Context>() };
        if let Some(fsr) = &ctx.fsr
            && let Some(code) = crate::Graphics::Fsr::query(fsr, desc)
        {
            let i = match header_type(desc) {
                QUERY_PHASE_COUNT => 0,
                QUERY_JITTER_OFFSET => 1,
                _ => 2,
            };
            QUERIES[i].fetch_add(1, Relaxed);
            return code;
        }
    }
    let desc = desc.cast_const();
    match header_type(desc) {
        QUERY_PHASE_COUNT => {
            QUERIES[0].fetch_add(1, Relaxed);
            let render: u32 = read(desc, 0x10);
            let display: u32 = read(desc, 0x14);
            let out: *mut i32 = read(desc, 0x18);
            if render == 0 || out.is_null() {
                return FFX_PARAMETER;
            }

            let count = (8.0f32 * (display as f32 / render as f32).powf(2.0)) as i32;
            // SAFETY: app out pointer.
            unsafe { out.write(count) };
            FFX_OK
        }
        QUERY_JITTER_OFFSET => {
            QUERIES[1].fetch_add(1, Relaxed);
            let index: i32 = read(desc, 0x10);
            let count: i32 = read(desc, 0x14);
            let (x, y): (*mut f32, *mut f32) = (read(desc, 0x18), read(desc, 0x20));
            if count <= 0 || x.is_null() || y.is_null() {
                return FFX_PARAMETER;
            }
            let i = index.rem_euclid(count) + 1;
            // SAFETY: app out pointers.
            unsafe {
                x.write(halton(i, 2) - 0.5);
                y.write(halton(i, 3) - 0.5);
            }
            FFX_OK
        }
        QUERY_GPU_MEMORY => {
            QUERIES[2].fetch_add(1, Relaxed);
            let out: *mut u64 = read(desc, 0x10);
            if out.is_null() {
                return FFX_PARAMETER;
            }
            // SAFETY: `FfxApiEffectMemoryUsage`: total, aliasable.
            unsafe {
                out.write_unaligned(0);
                out.add(1).write_unaligned(0);
            }
            FFX_OK
        }
        other => {
            QUERIES[3].fetch_add(1, Relaxed);
            once_unknown("query", other);
            FFX_UNKNOWN_DESCTYPE
        }
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn once_unknown(call: &str, kind: u64) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::warn!(
            call,
            kind = format_args!("{kind:#x}"),
            "DLSS: a FidelityFX description of a kind not answered (said once)"
        );
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result = format_args!("{result:#x}"),
            "DLSS: a call failed; app upscaled picture is not written (said once; counted)"
        );
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn perf_quality(ratio: f32) -> i32 {
    match ratio {
        r if r >= 0.98 => 5,
        r if r >= 0.65 => 2,
        r if r >= 0.57 => 1,
        r if r >= 0.49 => 0,
        _ => 3,
    }
}

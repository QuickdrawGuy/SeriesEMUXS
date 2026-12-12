use super::*;

pub(in crate::Graphics::Lighting::Ambient) const CELL_BYTES: u64 = (2 * CELLS + 1 + 25 * CELLS) * 16;

pub(in crate::Graphics::Lighting::Ambient) const POINT_BYTES: u64 = 160 * 90 * 48;

pub(in crate::Graphics::Lighting::Ambient) const POINT_BYTES_GUARDED: u64 = (160 * 90 * 3 + 1) * 16;

pub(in crate::Graphics::Lighting::Ambient) fn point_bytes(guarded: bool) -> u64 {
    if guarded {
        POINT_BYTES_GUARDED
    } else {
        POINT_BYTES
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::Graphics::Lighting::Ambient) struct ShaderOpts {
    pub(in crate::Graphics::Lighting::Ambient) fast: bool,
    pub(in crate::Graphics::Lighting::Ambient) guard: bool,
    pub(in crate::Graphics::Lighting::Ambient) air_room: bool,
    pub(in crate::Graphics::Lighting::Ambient) hold: f32,
    pub(in crate::Graphics::Lighting::Ambient) sky_cap: bool,
    pub(in crate::Graphics::Lighting::Ambient) indoor_cap: bool,
    pub(in crate::Graphics::Lighting::Ambient) clamp_reflect: bool,
}

impl ShaderOpts {
    pub(in crate::Graphics::Lighting::Ambient) fn current() -> Self {
        Self {
            fast: fast(),
            guard: guard(),
            air_room: air_room(),
            hold: hold(),
            sky_cap: specular().is_some_and(|s| s.cap != 1.0),
            indoor_cap: indoor_bloom_fix(),
            clamp_reflect: reflect_cap() > 0.0,
        }
    }
}

pub(in crate::Graphics::Lighting::Ambient) fn shader_source_for(part: &str, opts: ShaderOpts) -> String {
    let mut src = format!("#define {part}\n");
    if opts.fast {
        src.push_str("#define AMBIENT_FAST 1\n");
    }
    if opts.guard {
        src.push_str("#define AMBIENT_GUARD 1\n");
    }
    if opts.air_room {
        src.push_str("#define AMBIENT_AIR_ROOM 1\n");
    }
    if opts.hold > 0.0 {
        src.push_str(&format!("#define HOLD {:.6}\n", opts.hold));
    }
    if opts.sky_cap {
        src.push_str("#define AMBIENT_SKY_CAP 1\n");
    }
    if opts.indoor_cap {
        src.push_str("#define INDOOR_BLOOM_CAP 1\n");
    }
    src.push_str(SOURCE);
    src
}

pub(in crate::Graphics::Lighting::Ambient) const fn gather_dispatch(fast: bool) -> (u32, u32, u32) {
    if fast { (20, 12, 1) } else { (20, 45, 1) }
}

pub(in crate::Graphics::Lighting::Ambient) fn should_gather_in_miss(
    fast: bool,
    skip_gather: bool,
    estimate_diffuse: bool,
    guarded: bool,
    gathered_once: bool,
) -> bool {
    if skip_gather {
        return false;
    }
    if fast {
        !estimate_diffuse || (!guarded && !gathered_once)
    } else {
        true
    }
}

pub(in crate::Graphics::Lighting::Ambient) struct Pass {
    pub(in crate::Graphics::Lighting::Ambient) root: ID3D12RootSignature,
    pub(in crate::Graphics::Lighting::Ambient) keep: ID3D12PipelineState,
    pub(in crate::Graphics::Lighting::Ambient) mean: ID3D12PipelineState,
    pub(in crate::Graphics::Lighting::Ambient) place: ID3D12PipelineState,
    pub(in crate::Graphics::Lighting::Ambient) gather: ID3D12PipelineState,
    pub(in crate::Graphics::Lighting::Ambient) raise: ID3D12PipelineState,
    pub(in crate::Graphics::Lighting::Ambient) air: ID3D12PipelineState,
    pub(in crate::Graphics::Lighting::Ambient) reflect: ID3D12PipelineState,
    pub(in crate::Graphics::Lighting::Ambient) bound: Option<ID3D12PipelineState>,
    pub(in crate::Graphics::Lighting::Ambient) clamp_reflect: Option<ID3D12PipelineState>,
    pub(in crate::Graphics::Lighting::Ambient) clamp_reflect_f32: Option<ID3D12PipelineState>,
    pub(in crate::Graphics::Lighting::Ambient) fast: bool,
    pub(in crate::Graphics::Lighting::Ambient) cells: ID3D12Resource,
    pub(in crate::Graphics::Lighting::Ambient) points: ID3D12Resource,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}

// SAFETY: as above.
unsafe impl Sync for Pass {}

pub(in crate::Graphics::Lighting::Ambient) fn make(
    device: &ID3D12Device,
    buffer: impl Fn(u64) -> Option<ID3D12Resource>,
) -> windows::core::Result<Pass> {
    make_with(device, buffer, ShaderOpts::current())
}

pub(in crate::Graphics::Lighting::Ambient) fn make_with(
    device: &ID3D12Device,
    buffer: impl Fn(u64) -> Option<ID3D12Resource>,
    opts: ShaderOpts,
) -> windows::core::Result<Pass> {
    let mut root: Option<ID3D12RootSignature> = None;
    let mut pipeline = |part: &str, entry| -> windows::core::Result<ID3D12PipelineState> {
        let code = crate::Graphics::Host::compile(&shader_source_for(part, opts), entry, s!("cs_5_1"))?;
        // SAFETY: the root signature is embedded in the shader bytecode.
        unsafe {
            if root.is_none() {
                root = Some(device.CreateRootSignature(0, &code)?);
            }
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: code.as_ptr().cast(),
                    BytecodeLength: code.len(),
                },
                ..Default::default()
            };
            device.CreateComputePipelineState(&desc)
        }
    };
    let keep = pipeline("KEEP", s!("keep"))?;
    let mean = pipeline("KEEP", s!("mean"))?;
    let place = pipeline("PLACE", s!("place"))?;
    let gather = pipeline("GATHER", s!("gather"))?;
    let raise = pipeline("RAISE", s!("raise"))?;
    let air = pipeline("AIR", s!("clear_air"))?;
    let reflect = pipeline("REFLECT", s!("reflect_light"))?;
    let bound = pipeline("BOUND", s!("bound_light"))
        .inspect_err(
            |e| tracing::warn!(error = %e, "no stand-in for reflections without the scene's depth"),
        )
        .ok();
    let clamp_reflect = opts
        .clamp_reflect
        .then(|| {
            pipeline("CLAMP_REFLECT", s!("clamp_reflect"))
                .inspect_err(
                    |e| tracing::warn!(error = %e, "no packed reflection luminance clamp pass"),
                )
                .ok()
        })
        .flatten();
    let clamp_reflect_f32 = opts
        .clamp_reflect
        .then(|| {
            pipeline("CLAMP_REFLECT_F32", s!("clamp_reflect_f32"))
                .inspect_err(
                    |e| tracing::warn!(error = %e, "no float reflection luminance clamp pass"),
                )
                .ok()
        })
        .flatten();
    let made = |bytes| buffer(bytes).ok_or_else(windows::core::Error::empty);
    Ok(Pass {
        root: root.ok_or_else(windows::core::Error::empty)?,
        keep,
        mean,
        place,
        gather,
        raise,
        air,
        reflect,
        bound,
        clamp_reflect,
        clamp_reflect_f32,
        fast: opts.fast,
        cells: made(CELL_BYTES)?,
        points: made(point_bytes(opts.guard))?,
    })
}

pub(crate) fn cells_buffer() -> Option<&'static ID3D12Resource> {
    if !guard() && !KEPT.load(AtomicOrdering::Relaxed) {
        return None;
    }
    PASS.get()?.as_ref().map(|p| &p.cells)
}

pub(in crate::Graphics::Lighting::Ambient) static PASS: OnceLock<Option<Pass>> = OnceLock::new();

pub(in crate::Graphics::Lighting::Ambient) fn build() -> Option<Pass> {
    let host = host()?;
    make(&host.device, |bytes| {
        host.uav_buffer(crate::Graphics::HostMemory::Pool::Bind, bytes)
    })
    .inspect_err(|e| tracing::warn!(error = %e, "no stand-in for the indirect light"))
    .ok()
}

pub(in crate::Graphics::Lighting::Ambient) fn aside() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| None::<OsString>.is_some_and(|v| v == "1"))
}

pub(in crate::Graphics::Lighting::Ambient) fn pass() -> Option<&'static Pass> {
    if !aside() {
        return PASS.get_or_init(build).as_ref();
    }
    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| {
        let made = std::thread::Builder::new()
            .name("SeriesEmu-ambient".into())
            .spawn(|| {
                let began = std::time::Instant::now();
                PASS.get_or_init(build);
                tracing::info!(
                    ms = began.elapsed().as_millis() as u64,
                    "the passes of the stand-in for the indirect light are made"
                );
            });
        if let Err(e) = made {
            tracing::warn!(error = %e, "no thread to make the stand-in for the indirect light");
            let _ = PASS.set(None);
        }
    });
    PASS.get()?.as_ref()
}

pub(in crate::Graphics::Lighting::Ambient) fn parse_neutral(value: &str) -> Option<f32> {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v.min(2.0))
}

pub(crate) fn neutral_level() -> Option<f32> {
    static LEVEL: OnceLock<Option<f32>> = OnceLock::new();
    *LEVEL.get_or_init(|| {
        if crate::ShaderIr::Emit::hw_rt() {
            return None;
        }
        None::<String>
            .as_deref()
            .and_then(parse_neutral)
    })
}

pub(in crate::Graphics::Lighting::Ambient) fn neutral_image(role: Role, desc: &D3D12_RESOURCE_DESC) -> bool {
    role == Role::Resolve
        && desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Format == windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_UINT
        && desc.SampleDesc.Count == 1
        && desc.DepthOrArraySize == 1
        && desc.Width > 0
        && desc.Width <= u64::from(u32::MAX)
        && desc.Height > 0
}

pub(crate) fn neutral_uav(words: Option<&[u32; 10]>) -> bool {
    words.is_none_or(|d| {
        crate::Graphics::Resource::pc_format(d[0]) == 42 && d[1] == 4 && d[4] == 0 && d[5] == 0
    })
}

pub(in crate::Graphics::Lighting::Ambient) const NEUTRAL_SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=3, b0), DescriptorTable(UAV(u0))"
cbuffer Params : register(b0) { float level; uint width; uint height; };
RWTexture2D<uint> light : register(u0);
uint pack(float3 c) {
    float peak = max(c.r, max(c.g, c.b));
    int exponent = max(-16, int(floor(log2(max(peak, 1e-9))))) + 1;
    float scale = exp2(float(exponent - 9));
    uint3 m = uint3(floor(c / scale + 0.5));
    if (max(m.r, max(m.g, m.b)) > 511) {
        exponent++; scale *= 2; m = uint3(floor(c / scale + 0.5));
    }
    return (uint(exponent + 15) << 27) | m.r | (m.g << 9) | (m.b << 18);
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void neutral(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    light[at.xy] = pack(float3(1.0, 0.98, 0.94) * level);
}
"#;

pub(in crate::Graphics::Lighting::Ambient) struct NeutralPass {
    pub(in crate::Graphics::Lighting::Ambient) root: ID3D12RootSignature,
    pub(in crate::Graphics::Lighting::Ambient) pipeline: ID3D12PipelineState,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for NeutralPass {}

// SAFETY: as above.
unsafe impl Sync for NeutralPass {}

pub(in crate::Graphics::Lighting::Ambient) fn make_neutral(device: &ID3D12Device) -> windows::core::Result<NeutralPass> {
    let code = crate::Graphics::Host::compile(NEUTRAL_SOURCE, s!("neutral"), s!("cs_5_1"))?;
    // SAFETY: the shader contains its root signature; the code lives through creation.
    unsafe {
        let root: ID3D12RootSignature = device.CreateRootSignature(0, &code)?;
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: code.as_ptr().cast(),
                BytecodeLength: code.len(),
            },
            ..Default::default()
        };
        Ok(NeutralPass {
            root,
            pipeline: device.CreateComputePipelineState(&desc)?,
        })
    }
}

pub(crate) fn neutral_after(
    list: &HostList,
    role: Role,
    desc: &D3D12_RESOURCE_DESC,
    image: D3D12_GPU_DESCRIPTOR_HANDLE,
) -> bool {
    let Some(level) = neutral_level().filter(|_| neutral_image(role, desc)) else {
        return false;
    };
    static PASS: OnceLock<Option<NeutralPass>> = OnceLock::new();
    let Some(pass) = PASS.get_or_init(|| {
        make_neutral(&host()?.device)
            .inspect_err(|error| tracing::warn!(%error, "neutral probe replacement unavailable"))
            .ok()
    }) else {
        return false;
    };
    let words = [level.to_bits(), desc.Width as u32, desc.Height];
    let l = &list.list;
    crate::Graphics::CardZones::own(list, "layer: ambient neutral");
    crate::Graphics::Barriers::uav_wait(list);
    // SAFETY: the title just wrote this UAV; its heap remains set.
    unsafe {
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, 3, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, image);
        l.SetPipelineState(&pass.pipeline);
        l.Dispatch((desc.Width as u32).div_ceil(8), desc.Height.div_ceil(8), 1);
    }
    crate::Graphics::Barriers::uav_wait(list);
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::info!(
            level,
            "neutral probe replacement recorded"
        )
    });
    true
}


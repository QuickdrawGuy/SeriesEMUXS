use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ClearEffect {
    None,

    Preserved,

    ComputeState,

    HeapChanged,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum FastClearMode {
    Off,

    Zero,

    Room(f32),

    Env(f32),
}

pub(in crate::Graphics::Pipelines::ReflectFast) const DEFAULT_ROOM_SCALE: f32 = 0.5;

pub(in crate::Graphics::Pipelines::ReflectFast) const DEFAULT_ENV_SCALE: f32 = 0.85;

pub(crate) fn parse_fast_clear(raw: Option<&str>, _indoor_bloom_fix: bool) -> FastClearMode {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => FastClearMode::Off,
        Some(v) if v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") => {
            FastClearMode::Off
        }
        Some(v)
            if v == "1" || v.eq_ignore_ascii_case("zero") || v.eq_ignore_ascii_case("clear") =>
        {
            FastClearMode::Zero
        }
        Some(v) if v.eq_ignore_ascii_case("room") => FastClearMode::Room(DEFAULT_ROOM_SCALE),
        Some(v) if v.eq_ignore_ascii_case("env") => FastClearMode::Env(DEFAULT_ENV_SCALE),
        Some(v) => {
            if let Some(rest) = v.strip_prefix("room:").or_else(|| v.strip_prefix("ROOM:"))
                && let Ok(scale) = rest.trim().parse::<f32>()
                && scale.is_finite()
                && scale > 0.0
            {
                return FastClearMode::Room(scale.clamp(0.05, 2.0));
            }
            if let Some(rest) = v.strip_prefix("env:").or_else(|| v.strip_prefix("ENV:"))
                && let Ok(scale) = rest.trim().parse::<f32>()
                && scale.is_finite()
                && scale > 0.0
            {
                return FastClearMode::Env(scale.clamp(0.05, 2.0));
            }
            FastClearMode::Off
        }
    }
}

pub(crate) fn parse_fast_clear_for_layer(
    raw: Option<&str>,
    indoor_bloom_fix: bool,
    layer: u32,
) -> FastClearMode {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        // An omitted opaque ray-miss pass must not leave a previous frame's
        // radiance in its output. Alpha and water keep their original passes.
        None if indoor_bloom_fix && layer == crate::Graphics::Ambient::MISS_OPAQUE => {
            FastClearMode::Zero
        }
        None => FastClearMode::Off,
        Some(_) => parse_fast_clear(raw, indoor_bloom_fix),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::Graphics::Pipelines::ReflectFast) struct ClearConfig {
    pub(in crate::Graphics::Pipelines::ReflectFast) opaque: FastClearMode,
    pub(in crate::Graphics::Pipelines::ReflectFast) alpha: FastClearMode,
}

impl ClearConfig {
    pub(in crate::Graphics::Pipelines::ReflectFast) fn for_layer(self, layer: u32) -> FastClearMode {
        match layer {
            crate::Graphics::Ambient::MISS_OPAQUE => self.opaque,
            crate::Graphics::Ambient::MISS_ALPHA => self.alpha,
            _ => FastClearMode::Off,
        }
    }
}

pub(in crate::Graphics::Pipelines::ReflectFast) fn clear_config() -> ClearConfig {
    static CFG: OnceLock<ClearConfig> = OnceLock::new();
    *CFG.get_or_init(|| {
        if crate::ShaderIr::Emit::hw_rt() {
            return ClearConfig {
                opaque: FastClearMode::Off,
                alpha: FastClearMode::Off,
            };
        }
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .or_else(|| Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok())
            .or_else(|| Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok())
            .or_else(|| Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok());
        let fix = crate::Graphics::Ambient::indoor_bloom_fix();
        let cfg = ClearConfig {
            opaque: parse_fast_clear_for_layer(raw.as_deref(), fix, crate::Graphics::Ambient::MISS_OPAQUE),
            alpha: parse_fast_clear_for_layer(raw.as_deref(), fix, crate::Graphics::Ambient::MISS_ALPHA),
        };
        if cfg.opaque != FastClearMode::Off || cfg.alpha != FastClearMode::Off {
            tracing::info!(
                opaque = ?cfg.opaque,
                alpha = ?cfg.alpha,
                "reflection UAV u31 zero-WFI fast clear enabled"
            );
        }
        cfg
    })
}

pub(crate) fn fast_clear_mode() -> FastClearMode {
    clear_config().opaque
}

pub(crate) fn fast_clear_mode_for(layer: u32) -> FastClearMode {
    clear_config().for_layer(layer)
}

pub(crate) fn parse_water_clamp(raw: Option<&str>) -> Option<f32> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(v) if v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") => {
            None
        }
        Some(v) => v
            .parse::<f32>()
            .ok()
            .filter(|c| c.is_finite() && *c > 0.0)
            .map(|c| c.clamp(0.1, 16.0)),
    }
}

pub(crate) fn water_clamp_cap() -> Option<f32> {
    static CAP: OnceLock<Option<f32>> = OnceLock::new();
    *CAP.get_or_init(|| {
        if crate::ShaderIr::Emit::hw_rt() {
            return None;
        }
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .or_else(|| Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok());
        let cap = parse_water_clamp(raw.as_deref());
        if let Some(c) = cap {
            tracing::info!(
                cap = c,
                "water/extra-layer CS_RayMiss room-luminance clamp enabled"
            );
        }
        cap
    })
}

pub(in crate::Graphics::Pipelines::ReflectFast) const SLOTS: u32 = 512;

pub(in crate::Graphics::Pipelines::ReflectFast) const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=4, b0), DescriptorTable(UAV(u0)), UAV(u1)"
#define CX 64u
#define CY 36u
#define CELLS (CX * CY)
cbuffer Set : register(b0) {
    float scale;
    uint width;
    uint height;
    uint flags;
};
RWTexture2D<float3> reflected : register(u0);
RWStructuredBuffer<float4> cells : register(u1);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

float3 clean3(float3 c) {
    return (any(isnan(c)) || any(isinf(c))) ? float3(0.0, 0.0, 0.0) : max(c, 0.0);
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void room_clear(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    float3 fill = float3(0.0, 0.0, 0.0);
    if (scale > 0.0 && (flags & 1u) != 0u) {
        float4 room = cells[CELLS];
        if (room.a > 0.0) {
            fill = clean3(room.rgb) * scale;
        }
    }
    reflected[at.xy] = fill;
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void env_clear(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    float3 fill = float3(0.0, 0.0, 0.0);
    if (scale > 0.0 && (flags & 1u) != 0u) {
        float4 room = cells[CELLS];
        if (room.a > 0.0) {
            float3 r = clean3(room.rgb);
            float room_luma = dot(r, LUMA);
            float u = (float(at.x) + 0.5) / float(width);
            float v = ((float(at.y) + 0.5) / float(height)) * 0.55;
            float gx = clamp(u * float(CX) - 0.5, 0.0, float(CX - 1u));
            float gy = clamp(v * float(CY) - 0.5, 0.0, float(CY - 1u));
            uint x0 = uint(floor(gx));
            uint y0 = uint(floor(gy));
            uint x1 = min(x0 + 1u, CX - 1u);
            uint y1 = min(y0 + 1u, CY - 1u);
            float fx = gx - float(x0);
            float fy = gy - float(y0);
            float3 c00 = clean3(cells[y0 * CX + x0].rgb);
            float3 c10 = clean3(cells[y0 * CX + x1].rgb);
            float3 c01 = clean3(cells[y1 * CX + x0].rgb);
            float3 c11 = clean3(cells[y1 * CX + x1].rgb);
            float3 env = lerp(lerp(c00, c10, fx), lerp(c01, c11, fx), fy);
            float max_luma = max(room_luma * 2.5, 0.02);
            float env_luma = dot(env, LUMA);
            if (env_luma > max_luma) {
                env *= max_luma / env_luma;
            }
            fill = lerp(r, env, 0.65) * scale;
        }
    }
    reflected[at.xy] = fill;
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void room_clamp(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    float4 room = cells[CELLS];
    if (room.a == 0.0) return;
    float3 r = clean3(room.rgb);
    float cap = max(dot(r, LUMA) * scale, 0.01);
    float3 was = clean3(reflected[at.xy]);
    float has = dot(was, LUMA);
    if (has > cap) {
        reflected[at.xy] = was * (cap / has);
    }
}
"#;

pub(in crate::Graphics::Pipelines::ReflectFast) struct ComputePass {
    pub(in crate::Graphics::Pipelines::ReflectFast) root: ID3D12RootSignature,
    pub(in crate::Graphics::Pipelines::ReflectFast) room_clear: ID3D12PipelineState,
    pub(in crate::Graphics::Pipelines::ReflectFast) env_clear: ID3D12PipelineState,
    pub(in crate::Graphics::Pipelines::ReflectFast) room_clamp: ID3D12PipelineState,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for ComputePass {}

unsafe impl Sync for ComputePass {}

pub(in crate::Graphics::Pipelines::ReflectFast) struct FastPass {
    pub(in crate::Graphics::Pipelines::ReflectFast) compute: OnceLock<Option<ComputePass>>,
    pub(in crate::Graphics::Pipelines::ReflectFast) _cpu_heap: ID3D12DescriptorHeap,
    pub(in crate::Graphics::Pipelines::ReflectFast) gpu_heap: ID3D12DescriptorHeap,
    pub(in crate::Graphics::Pipelines::ReflectFast) cpu_start: usize,
    pub(in crate::Graphics::Pipelines::ReflectFast) gpu_cpu_start: usize,
    pub(in crate::Graphics::Pipelines::ReflectFast) gpu_start: u64,
    pub(in crate::Graphics::Pipelines::ReflectFast) step: u32,
    pub(in crate::Graphics::Pipelines::ReflectFast) next: AtomicU32,
}

// SAFETY: D3D12 objects are free-threaded; slot ring is indexed atomically.
unsafe impl Send for FastPass {}

unsafe impl Sync for FastPass {}

pub(in crate::Graphics::Pipelines::ReflectFast) fn make_compute(device: &ID3D12Device) -> windows::core::Result<ComputePass> {
    let clear_bc = crate::Graphics::Host::compile(SOURCE, s!("room_clear"), s!("cs_5_1"))?;
    let env_bc = crate::Graphics::Host::compile(SOURCE, s!("env_clear"), s!("cs_5_1"))?;
    let clamp_bc = crate::Graphics::Host::compile(SOURCE, s!("room_clamp"), s!("cs_5_1"))?;
    // SAFETY: plain D3D12 creations.
    unsafe {
        let root: ID3D12RootSignature = device.CreateRootSignature(0, &clear_bc)?;
        let make_pso = |bc: &[u8]| -> windows::core::Result<ID3D12PipelineState> {
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: bc.as_ptr().cast(),
                    BytecodeLength: bc.len(),
                },
                ..Default::default()
            };
            device.CreateComputePipelineState(&desc)
        };
        Ok(ComputePass {
            room_clear: make_pso(&clear_bc)?,
            env_clear: make_pso(&env_bc)?,
            room_clamp: make_pso(&clamp_bc)?,
            root,
        })
    }
}

pub(in crate::Graphics::Pipelines::ReflectFast) fn make_pass(device: &ID3D12Device) -> windows::core::Result<FastPass> {
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    // SAFETY: plain D3D12 heap creations and descriptor queries (no shader compile).
    unsafe {
        let cpu_heap: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: SLOTS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                NodeMask: 0,
            })?;
        let gpu_heap: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: SLOTS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
        Ok(FastPass {
            compute: OnceLock::new(),
            cpu_start: cpu_heap.GetCPUDescriptorHandleForHeapStart().ptr,
            gpu_cpu_start: gpu_heap.GetCPUDescriptorHandleForHeapStart().ptr,
            gpu_start: gpu_heap.GetGPUDescriptorHandleForHeapStart().ptr,
            step: device.GetDescriptorHandleIncrementSize(kind),
            _cpu_heap: cpu_heap,
            gpu_heap,
            next: AtomicU32::new(0),
        })
    }
}

pub(in crate::Graphics::Pipelines::ReflectFast) fn pass() -> Option<&'static FastPass> {
    static PASS: OnceLock<Option<FastPass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let host = host()?;
        make_pass(&host.device)
            .inspect_err(
                |e| tracing::warn!(error = %e, "reflection fast clear/env/clamp pass unavailable"),
            )
            .ok()
    })
    .as_ref()
}

pub(in crate::Graphics::Pipelines::ReflectFast) static STATS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

pub(in crate::Graphics::Pipelines::ReflectFast) fn note_stat(index: usize, effect: ClearEffect) {
    STATS[index].fetch_add(1, Ordering::Relaxed);
    match effect {
        ClearEffect::Preserved | ClearEffect::ComputeState => {
            STATS[4].fetch_add(1, Ordering::Relaxed);
        }
        ClearEffect::HeapChanged => {
            STATS[5].fetch_add(1, Ordering::Relaxed);
        }
        ClearEffect::None => {}
    }
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let Ok(mut last) = LAST.try_lock() else {
        return;
    };
    let now = std::time::Instant::now();
    let Some(since) = *last else {
        *last = Some(now);
        return;
    };
    let secs = now.duration_since(since).as_secs_f32();
    if secs < 10.0 {
        return;
    }
    *last = Some(now);
    let cz = STATS[0].swap(0, Ordering::Relaxed);
    let cr = STATS[1].swap(0, Ordering::Relaxed);
    let ce = STATS[2].swap(0, Ordering::Relaxed);
    let wc = STATS[3].swap(0, Ordering::Relaxed);
    let ih = STATS[4].swap(0, Ordering::Relaxed);
    let hf = STATS[5].swap(0, Ordering::Relaxed);
    if cz + cr + ce + wc > 0 {
        tracing::info!(
            "reflection fast-clear (last {:.0} s): u31 {} zero / {} room / {} env, water clamped {} (in_heap={}, heap_switch_fallback={})",
            secs,
            cz,
            cr,
            ce,
            wc,
            ih,
            hf,
        );
    }
}

pub(in crate::Graphics::Pipelines::ReflectFast) fn uav_desc_2d(format: DXGI_FORMAT, mip_slice: u32) -> D3D12_UNORDERED_ACCESS_VIEW_DESC {
    D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV {
                MipSlice: mip_slice,
                PlaneSlice: 0,
            },
        },
    }
}

pub(crate) fn supports_reflection_uav(desc: &D3D12_RESOURCE_DESC, mip_slice: u32) -> bool {
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Format.0 == 26 // R11G11B10_FLOAT, the ray-miss radiance output.
        && desc.DepthOrArraySize == 1
        && desc.SampleDesc.Count == 1
        && desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
        && desc.Width > 0
        && desc.Width <= u64::from(u32::MAX)
        && desc.Height > 0
        && mip_slice < u32::from(desc.MipLevels)
}

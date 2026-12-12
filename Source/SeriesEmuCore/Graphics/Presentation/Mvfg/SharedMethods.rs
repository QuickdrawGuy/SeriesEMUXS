use super::*;

pub(in crate::Graphics::Presentation::Mvfg) const SOURCE: &str = include_str!("../../Mvfg.hlsl");

pub(crate) const MOST: u32 = 3;

pub(in crate::Graphics::Presentation::Mvfg) const LEVELS: usize = 6;

pub(in crate::Graphics::Presentation::Mvfg) const TABLE: u32 = 16;

pub(in crate::Graphics::Presentation::Mvfg) const SRVS: u32 = 6;

pub(in crate::Graphics::Presentation::Mvfg) const TABLES: u32 = 96;

pub(in crate::Graphics::Presentation::Mvfg) const CONSTANTS: u32 = 16;

pub(in crate::Graphics::Presentation::Mvfg) const CLEAR: usize = 0;

pub(in crate::Graphics::Presentation::Mvfg) const PREP: usize = 1;

pub(in crate::Graphics::Presentation::Mvfg) const KEYS: usize = 2;

pub(in crate::Graphics::Presentation::Mvfg) const SCATTER: usize = 3;

pub(in crate::Graphics::Presentation::Mvfg) const DOWN: usize = 4;

pub(in crate::Graphics::Presentation::Mvfg) const UP: usize = 5;

pub(in crate::Graphics::Presentation::Mvfg) const RESOLVE: usize = 6;

pub(in crate::Graphics::Presentation::Mvfg) const PASSES: usize = 7;

pub(in crate::Graphics::Presentation::Mvfg) const F_DEPTH_INVERTED: u32 = 1;

pub(in crate::Graphics::Presentation::Mvfg) const F_HDR: u32 = 2;

pub(in crate::Graphics::Presentation::Mvfg) const F_SHOW_B: u32 = 4;

#[cfg(test)]
pub(in crate::Graphics::Presentation::Mvfg) fn parse_switches(list: &str) -> u32 {
    let mut flags = 0;
    for name in list.split(',').map(str::trim) {
        flags |= match name {
            "nogap" => 8,
            "noedge" => 16,
            "noshade" => 32,
            "nocore" => 64,
            "noboth" => 128,
            "mvflip" => 256,
            "nofringe" => 0x8000_0000,
            _ => 0,
        };
    }
    flags
}

pub(in crate::Graphics::Presentation::Mvfg) fn switches() -> u32 {
    0
}

#[cfg(test)]
pub(crate) fn parse_multiplier(value: Option<&str>) -> Option<u32> {
    let raw = value?.trim();
    if raw.is_empty() {
        return None;
    }
    let lc = raw.to_ascii_lowercase();
    match lc.as_str() {
        "0" | "off" | "false" | "no" => Some(0),
        "1" | "on" | "true" | "yes" | "2" | "2x" => Some(1),
        "3" | "3x" => Some(2),
        "4" | "4x" | "5" | "5x" | "6" | "6x" => Some(MOST),
        _ => {
            let trimmed = lc.strip_suffix('x').unwrap_or(&lc);
            let n = trimmed.parse::<u32>().ok()?;
            if n == 0 {
                Some(0)
            } else if n <= 2 {
                Some(1)
            } else {
                Some((n - 1).min(MOST))
            }
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(in crate::Graphics::Presentation::Mvfg) struct Constants {
    pub(in crate::Graphics::Presentation::Mvfg) rsz: [u32; 2],
    pub(in crate::Graphics::Presentation::Mvfg) rsz_a: [u32; 2],
    pub(in crate::Graphics::Presentation::Mvfg) osz: [u32; 2],
    pub(in crate::Graphics::Presentation::Mvfg) vscale: [f32; 2],
    pub(in crate::Graphics::Presentation::Mvfg) vscale_a: [f32; 2],
    pub(in crate::Graphics::Presentation::Mvfg) t: f32,
    pub(in crate::Graphics::Presentation::Mvfg) level: u32,
    pub(in crate::Graphics::Presentation::Mvfg) flags: u32,
    pub(in crate::Graphics::Presentation::Mvfg) near: f32,
    pub(in crate::Graphics::Presentation::Mvfg) far: f32,
    pub(in crate::Graphics::Presentation::Mvfg) pad: u32,
}

const _: () = assert!(size_of::<Constants>() == CONSTANTS as usize * 4);

pub(crate) struct Frame<'a> {
    pub depth: &'a ID3D12Resource,
    pub vectors: &'a ID3D12Resource,

    pub picture: &'a ID3D12Resource,
    pub outputs: &'a [ID3D12Resource],
    pub size: [u32; 2],
    pub format: DXGI_FORMAT,

    pub render: [u32; 2],
    pub vectors_scale: [f32; 2],

    pub planes: [f32; 2],
    pub depth_inverted: bool,
    pub reset: bool,
}

pub(in crate::Graphics::Presentation::Mvfg) struct Shared {
    pub(in crate::Graphics::Presentation::Mvfg) root: ID3D12RootSignature,
    pub(in crate::Graphics::Presentation::Mvfg) pipelines: Vec<ID3D12PipelineState>,
    pub(in crate::Graphics::Presentation::Mvfg) views: ID3D12DescriptorHeap,
    pub(in crate::Graphics::Presentation::Mvfg) cpu: usize,
    pub(in crate::Graphics::Presentation::Mvfg) gpu: u64,
    pub(in crate::Graphics::Presentation::Mvfg) step: u32,
    pub(in crate::Graphics::Presentation::Mvfg) next: AtomicU32,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Shared {}

// SAFETY: as above.
unsafe impl Sync for Shared {}

pub(in crate::Graphics::Presentation::Mvfg) fn shared(device: &ID3D12Device) -> Result<&'static Shared, String> {
    static SHARED: OnceLock<Result<Shared, String>> = OnceLock::new();
    SHARED
        .get_or_init(|| Shared::new(device))
        .as_ref()
        .map_err(Clone::clone)
}

impl Shared {
    pub(in crate::Graphics::Presentation::Mvfg) fn new(device: &ID3D12Device) -> Result<Shared, String> {
        let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        let ranges = [
            range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, SRVS, 0),
            range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, TABLE - SRVS, SRVS),
        ];
        let params = [
            crate::Graphics::Host::root_param_constants(0, CONSTANTS),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: the description points at the live parameters, ranges and sampler; the blob's bytes are used

        let (root, views) = unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)
                .map_err(|e| format!("its root signature ({e})"))?;
            let blob = blob.ok_or("its root signature (no blob)")?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let root: ID3D12RootSignature = device
                .CreateRootSignature(0, bytes)
                .map_err(|e| format!("its root signature ({e})"))?;
            let views: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: TABLE * TABLES,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| format!("its heap ({e})"))?;
            (root, views)
        };
        let started = std::time::Instant::now();
        let mut pipelines = Vec::with_capacity(PASSES);
        for pass in 0..PASSES {
            let source = format!("#define PASS {pass}\n{SOURCE}");
            let code = crate::Graphics::Host::compile(
                &source,
                windows::core::s!("main"),
                windows::core::s!("cs_5_1"),
            )
            .map_err(|e| format!("its pass {pass} did not compile ({e})"))?;
            // SAFETY: the description points at the live code and root signature through the call.
            let pso = unsafe {
                device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
            }
            .map_err(|e| format!("its pass {pass}'s pipeline ({e})"))?;
            pipelines.push(pso);
        }
        tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            "MVFG frame generation: {PASSES} passes compiled"
        );
        // SAFETY: plain queries of a live heap and device.
        unsafe {
            Ok(Shared {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                root,
                pipelines,
                next: AtomicU32::new(0),
            })
        }
    }
}

pub(in crate::Graphics::Presentation::Mvfg) struct History {
    pub(in crate::Graphics::Presentation::Mvfg) picture: ID3D12Resource,
    pub(in crate::Graphics::Presentation::Mvfg) depth: Option<ID3D12Resource>,
    pub(in crate::Graphics::Presentation::Mvfg) vectors: Option<ID3D12Resource>,
    pub(in crate::Graphics::Presentation::Mvfg) render: [u32; 2],
    pub(in crate::Graphics::Presentation::Mvfg) vectors_scale: [f32; 2],
    pub(in crate::Graphics::Presentation::Mvfg) valid: bool,
}

pub(crate) struct Context {
    pub(in crate::Graphics::Presentation::Mvfg) size: [u32; 2],
    pub(in crate::Graphics::Presentation::Mvfg) format: DXGI_FORMAT,
    pub(in crate::Graphics::Presentation::Mvfg) render: [u32; 2],
    pub(in crate::Graphics::Presentation::Mvfg) dilated: ID3D12Resource,
    pub(in crate::Graphics::Presentation::Mvfg) keys: ID3D12Resource,
    pub(in crate::Graphics::Presentation::Mvfg) levels: Vec<ID3D12Resource>,
    pub(in crate::Graphics::Presentation::Mvfg) level_size: Vec<[u32; 2]>,
    pub(in crate::Graphics::Presentation::Mvfg) history: Mutex<History>,

    pub(crate) memory: u64,
}

// SAFETY: D3D12 objects are free-threaded; the history is behind its lock.
unsafe impl Send for Context {}

// SAFETY: as above.
unsafe impl Sync for Context {}

pub(in crate::Graphics::Presentation::Mvfg) fn heap_default() -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    }
}

pub(in crate::Graphics::Presentation::Mvfg) fn make_resource(
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
    what: &str,
) -> Result<ID3D12Resource, String> {
    let host = crate::Graphics::Host::host().ok_or("no host device")?;
    let heap = heap_default();
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a resource.
    unsafe {
        host.device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            desc,
            state,
            None,
            &mut made,
        )
    }
    .map_err(|e| format!("{what} could not be made ({e})"))?;
    let made = made.ok_or_else(|| format!("{what} could not be made"))?;
    crate::Graphics::HostMemory::committed(crate::Graphics::HostMemory::Pool::FrameGen, &heap, &made);
    Ok(made)
}

pub(in crate::Graphics::Presentation::Mvfg) fn texture_desc(
    size: [u32; 2],
    format: DXGI_FORMAT,
    flags: D3D12_RESOURCE_FLAGS,
) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0].max(1)),
        Height: size[1].max(1),
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: flags,
        ..Default::default()
    }
}

pub(in crate::Graphics::Presentation::Mvfg) const HISTORY_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

pub(in crate::Graphics::Presentation::Mvfg) fn read_format(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match format {
        DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_TYPELESS => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_D32_FLOAT_S8X24_UINT | DXGI_FORMAT_R32G8X24_TYPELESS => {
            DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS
        }
        DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_R24G8_TYPELESS => {
            DXGI_FORMAT_R24_UNORM_X8_TYPELESS
        }
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_TYPELESS => DXGI_FORMAT_R16_UNORM,
        DXGI_FORMAT_R16G16_TYPELESS => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => DXGI_FORMAT_R10G10B10A2_UNORM,
        other => other,
    }
}

pub(in crate::Graphics::Presentation::Mvfg) fn write_format(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match read_format(format) {
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => DXGI_FORMAT_B8G8R8A8_UNORM,
        other => other,
    }
}

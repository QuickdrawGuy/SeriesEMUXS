use super::*;

pub(in crate::Graphics::Presentation::Sharpen) static ASKED: AtomicU32 = AtomicU32::new(0);

pub(in crate::Graphics::Presentation::Sharpen) static ASK_CALLS: AtomicU32 = AtomicU32::new(0);

pub fn parse_strength(value: Option<&str>) -> f32 {
    let Some(raw) = value.map(str::trim) else {
        return 0.0;
    };
    if raw.is_empty()
        || raw.eq_ignore_ascii_case("off")
        || raw.eq_ignore_ascii_case("false")
        || raw.eq_ignore_ascii_case("no")
    {
        return 0.0;
    }
    match raw.parse::<f32>() {
        Ok(v) if v.is_finite() && v > 0.0 => v.clamp(0.0, 1.0),
        _ => 0.0,
    }
}

pub(in crate::Graphics::Presentation::Sharpen) fn semu_env_strength() -> Option<f32> {
    static ENV: OnceLock<Option<f32>> = OnceLock::new();
    *ENV.get_or_init(|| {
        if Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
        {
            return None;
        }
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok()?;
        if raw.trim().is_empty() {
            return None;
        }
        let s = parse_strength(Some(&raw));
        if s > 0.0 {
            tracing::info!(
                strength = s,
                "SeriesEmu sharpening: enabled"
            );
        }
        Some(s)
    })
}

pub(in crate::Graphics::Presentation::Sharpen) fn ensure_init() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        if let Some(s) = semu_env_strength() {
            ASKED.store(s.to_bits(), Relaxed);
        }
    });
}

pub fn ask(strength: f64) {
    ensure_init();
    let call = ASK_CALLS.fetch_add(1, Relaxed);

    if call == 0 && semu_env_strength().is_some() {
        return;
    }
    let s = if strength.is_finite() {
        strength.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    ASKED.store(s.to_bits(), Relaxed);
}

pub fn set_from_str(value: &str) {
    ensure_init();
    ASK_CALLS.fetch_add(1, Relaxed);
    let s = parse_strength(Some(value));
    ASKED.store(s.to_bits(), Relaxed);
}

pub fn strength() -> f32 {
    ensure_init();
    f32::from_bits(ASKED.load(Relaxed))
}

pub fn stats() -> (u64, u64, bool) {
    (PASSES.load(Relaxed), MADE.load(Relaxed), HDR.load(Relaxed))
}

pub(in crate::Graphics::Presentation::Sharpen) const NIS_MAIN: &str = include_str!("../../Nis/NIS_Main.hlsl");

pub(in crate::Graphics::Presentation::Sharpen) const NIS_SCALER: &str = include_str!("../../Nis/NIS_Scaler.h");

pub(in crate::Graphics::Presentation::Sharpen) const BLOCK: u32 = 32;

pub(in crate::Graphics::Presentation::Sharpen) const THREADS: u32 = 128;

pub(in crate::Graphics::Presentation::Sharpen) const VIEWS: u32 = 64;

pub(in crate::Graphics::Presentation::Sharpen) const FIRST: [u32; 6] = [0; 6];

pub(in crate::Graphics::Presentation::Sharpen) static GIVEN_UP: OnceLock<String> = OnceLock::new();

pub(in crate::Graphics::Presentation::Sharpen) static LAST_DLSS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Sharpen) static HDR: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Presentation::Sharpen) static PASSES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Sharpen) static MADE: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::Sharpen) fn give_up(why: String) {
    if GIVEN_UP.set(why.clone()).is_ok() {
        tracing::warn!(
            "sharpening: NVIDIA Image Scaling given up for the run; DLSS's picture is not sharpened: {why}"
        );
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(in crate::Graphics::Presentation::Sharpen) struct Config {
    pub(in crate::Graphics::Presentation::Sharpen) detect_ratio: f32,
    pub(in crate::Graphics::Presentation::Sharpen) detect_thres: f32,
    pub(in crate::Graphics::Presentation::Sharpen) min_contrast_ratio: f32,
    pub(in crate::Graphics::Presentation::Sharpen) ratio_norm: f32,
    pub(in crate::Graphics::Presentation::Sharpen) contrast_boost: f32,
    pub(in crate::Graphics::Presentation::Sharpen) eps: f32,
    pub(in crate::Graphics::Presentation::Sharpen) sharp_start_y: f32,
    pub(in crate::Graphics::Presentation::Sharpen) sharp_scale_y: f32,
    pub(in crate::Graphics::Presentation::Sharpen) sharp_strength_min: f32,
    pub(in crate::Graphics::Presentation::Sharpen) sharp_strength_scale: f32,
    pub(in crate::Graphics::Presentation::Sharpen) sharp_limit_min: f32,
    pub(in crate::Graphics::Presentation::Sharpen) sharp_limit_scale: f32,
    pub(in crate::Graphics::Presentation::Sharpen) scale: [f32; 2],
    pub(in crate::Graphics::Presentation::Sharpen) dst_norm: [f32; 2],
    pub(in crate::Graphics::Presentation::Sharpen) src_norm: [f32; 2],
    pub(in crate::Graphics::Presentation::Sharpen) input_viewport: [u32; 4],
    pub(in crate::Graphics::Presentation::Sharpen) output_viewport: [u32; 4],
    pub(in crate::Graphics::Presentation::Sharpen) reserved: [f32; 2],
}

pub(in crate::Graphics::Presentation::Sharpen) const CONSTANTS: u32 = (size_of::<Config>() / 4) as u32;

const _: () = assert!(CONSTANTS == 28);

pub(in crate::Graphics::Presentation::Sharpen) fn config(sharpness: f32, width: u32, height: u32, hdr: bool) -> Config {
    let slider = sharpness.clamp(0.0, 1.0) - 0.5;

    let (max_scale, min_scale, limit_scale) = if slider >= 0.0 {
        (1.25, 1.25, 1.25)
    } else {
        (1.75, 1.0, 1.0)
    };
    let (detect_thres, min_contrast, max_contrast, start_y, end_y) = if hdr {
        (32.0 / 1024.0, 1.5, 5.0, 0.3, 0.5)
    } else {
        (64.0 / 1024.0, 2.0, 10.0, 0.45, 0.9)
    };
    let (strength_min, strength_max, limit_min, limit_max) = if hdr {
        (
            (0.4 + slider * min_scale * 1.1f32).max(0.0),
            2.2 + slider * max_scale * 1.8,
            (0.10 + slider * limit_scale * 0.28f32).max(0.06),
            0.6 + slider * limit_scale * 0.6,
        )
    } else {
        (
            (0.4 + slider * min_scale * 1.2f32).max(0.0),
            1.6 + slider * max_scale * 1.8,
            (0.14 + slider * limit_scale * 0.32f32).max(0.1),
            0.5 + slider * limit_scale * 0.6,
        )
    };
    let norm = [1.0 / width.max(1) as f32, 1.0 / height.max(1) as f32];
    Config {
        detect_ratio: 2.0 * 1127.0 / 1024.0,
        detect_thres,
        min_contrast_ratio: min_contrast,
        ratio_norm: 1.0 / (max_contrast - min_contrast),
        contrast_boost: 1.0,
        eps: 1.0 / 255.0,
        sharp_start_y: start_y,
        sharp_scale_y: 1.0 / (end_y - start_y),
        sharp_strength_min: strength_min,
        sharp_strength_scale: strength_max - strength_min,
        sharp_limit_min: limit_min,
        sharp_limit_scale: limit_max - limit_min,
        scale: [1.0, 1.0],
        dst_norm: norm,
        src_norm: norm,
        input_viewport: [0, 0, width, height],
        output_viewport: [0, 0, width, height],
        reserved: [0.0; 2],
    }
}

pub(in crate::Graphics::Presentation::Sharpen) fn source(hdr: bool) -> String {
    let options = format!(
        "#define NIS_SCALER 0\n#define NIS_HDR_MODE {}\n#define NIS_CLAMP_OUTPUT {}\n#define NIS_BLOCK_WIDTH {BLOCK}\n\
         #define NIS_BLOCK_HEIGHT {BLOCK}\n#define NIS_THREAD_GROUP_SIZE {THREADS}\n",
        u8::from(hdr),
        u8::from(!hdr)
    );
    options + &NIS_MAIN.replacen("#include \"NIS_Scaler.h\"", NIS_SCALER, 1)
}

pub(in crate::Graphics::Presentation::Sharpen) struct Pass {
    pub(in crate::Graphics::Presentation::Sharpen) views: ID3D12DescriptorHeap,
    pub(in crate::Graphics::Presentation::Sharpen) cpu: usize,
    pub(in crate::Graphics::Presentation::Sharpen) gpu: u64,
    pub(in crate::Graphics::Presentation::Sharpen) step: u32,
    pub(in crate::Graphics::Presentation::Sharpen) next: AtomicU32,
    pub(in crate::Graphics::Presentation::Sharpen) root: ID3D12RootSignature,
    pub(in crate::Graphics::Presentation::Sharpen) pipelines: [OnceLock<Option<ID3D12PipelineState>>; 2],
    pub(in crate::Graphics::Presentation::Sharpen) copy: Mutex<Option<ID3D12Resource>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}

// SAFETY: as above.
unsafe impl Sync for Pass {}

pub(in crate::Graphics::Presentation::Sharpen) fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        Pass::new(device)
            .map_err(|e| give_up(format!("its heap or root signature ({e})")))
            .ok()
    })
    .as_ref()
}

impl Pass {
    pub(in crate::Graphics::Presentation::Sharpen) fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = |kind, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };

        let ranges = [
            range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0),
            range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1),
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
        // SAFETY: the description points at the live parameters, ranges and

        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap =
                device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: VIEWS,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })?;
            Ok(Pass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                pipelines: [OnceLock::new(), OnceLock::new()],
                copy: Mutex::new(None),
            })
        }
    }

    pub(in crate::Graphics::Presentation::Sharpen) fn pipeline(&self, device: &ID3D12Device, hdr: bool) -> Option<&ID3D12PipelineState> {
        self.pipelines[usize::from(hdr)]
            .get_or_init(|| {
                let made = self.make(device, hdr);
                made.map_err(|e| give_up(format!("its pipeline, HDR {hdr} ({e})")))
                    .ok()
            })
            .as_ref()
    }

    pub(in crate::Graphics::Presentation::Sharpen) fn make(&self, device: &ID3D12Device, hdr: bool) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let code = crate::Graphics::Host::compile(&source(hdr), s!("main"), s!("cs_5_1"))?;
        // SAFETY: the description points at the live code and root

        unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: code.as_ptr().cast(),
                    BytecodeLength: code.len(),
                },
                ..Default::default()
            })
        }
    }

    pub(in crate::Graphics::Presentation::Sharpen) fn copy(
        &self,
        device: &ID3D12Device,
        desc: &D3D12_RESOURCE_DESC,
        hdr: bool,
    ) -> Option<ID3D12Resource> {
        let mut copy = self.copy.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = copy.as_ref() {
            // SAFETY: a live resource.
            let d = unsafe { c.GetDesc() };
            if (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format) {
                return Some(c.clone());
            }
        }
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
            || desc.DepthOrArraySize != 1
            || desc.SampleDesc.Count != 1
        {
            give_up(format!("the output is no plain 2D texture ({desc:?})"));
            return None;
        }
        if !usable(device, desc.Format) {
            give_up(format!(
                "the output's format {} cannot be sampled and stored by shaders on this host",
                desc.Format.0
            ));
            return None;
        }
        let made_desc = D3D12_RESOURCE_DESC {
            MipLevels: 1,
            Alignment: 0,
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_NONE,
            ..*desc
        };
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a texture; the common state is the

        let result = unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &made_desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut made,
            )
        };
        let made = match (result, made) {
            (Ok(()), Some(t)) => t,
            (result, _) => {
                give_up(format!(
                    "a copy of the output ({}x{}, format {}: {result:?})",
                    desc.Width, desc.Height, desc.Format.0
                ));
                return None;
            }
        };
        crate::Graphics::HostMemory::committed(crate::Graphics::HostMemory::Pool::Sharpen, &heap, &made);
        MADE.fetch_add(1, Relaxed);
        tracing::info!(
            size = format_args!("{}x{}", desc.Width, desc.Height),
            format = desc.Format.0,
            mode = if hdr { "linear HDR" } else { "SDR" },
            strength = strength(),
            "sharpening: NVIDIA Image Scaling on DLSS's picture; a copy of the output made for its size and format"
        );
        *copy = Some(made.clone());
        Some(made)
    }
}

pub(in crate::Graphics::Presentation::Sharpen) fn usable(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: format,
        ..Default::default()
    };
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_FORMAT_SUPPORT,
            (&raw mut support).cast(),
            size_of_val(&support) as u32,
        )
    };
    asked.is_ok()
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
        && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0
}

pub(crate) fn record(
    list: &HostList,
    state: &mut crate::Graphics::Draw::State,
    output: *mut c_void,
    hdr: bool,
) {
    LAST_DLSS.store(crate::Graphics::Frame::current().max(1), Relaxed);
    HDR.store(hdr, Relaxed);
    let strength = strength();
    if strength <= 0.0 || GIVEN_UP.get().is_some() {
        return;
    }
    // SAFETY: the host texture of app output, alive while the

    let Some(output) = (unsafe { ID3D12Resource::from_raw_borrowed(&output) }) else {
        return;
    };
    let Some(host) = crate::Graphics::Host::host() else {
        return;
    };
    let Some(pass) = pass(&host.device) else {
        return;
    };
    let Some(pipeline) = pass.pipeline(&host.device, hdr) else {
        return;
    };
    // SAFETY: a live resource.
    let desc = unsafe { output.GetDesc() };
    let Some(copy) = pass.copy(&host.device, &desc, hdr) else {
        return;
    };
    let (width, height) = (desc.Width as u32, desc.Height);
    if width == 0 || height == 0 {
        return;
    }
    let constants = config(strength, width, height, hdr);
    let slot = pass.next.fetch_add(1, Relaxed) % (VIEWS / 2) * 2;
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: pass.cpu + ((slot + at) * pass.step) as usize,
    };
    let read = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    let write = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV {
                MipSlice: 0,
                PlaneSlice: 0,
            },
        },
    };
    let location = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: 0,
        },
    };
    let [output_there, output_back] =
        crate::Graphics::Barriers::around(output, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_SOURCE);
    let [copy_there, copy_back] =
        crate::Graphics::Barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_COPY_DEST);
    crate::Graphics::CardZones::own(list, "layer: NIS sharpening of DLSS's picture");
    let l = &list.list;
    // SAFETY: an open list; slots of our heap; the output, live, and our

    unsafe {
        host.device
            .CreateShaderResourceView(&copy, Some(&read), cpu(0));
        crate::Graphics::Shows::wrote(
            cpu(0),
            Some(&copy),
            "as NIS's view of its copy of the upscaled picture",
        );
        host.device.CreateUnorderedAccessView(
            output,
            None::<&ID3D12Resource>,
            Some(&write),
            cpu(1),
        );
        crate::Graphics::Shows::wrote(
            cpu(1),
            Some(output),
            "as NIS's view of the upscaled picture",
        );
        crate::Graphics::Barriers::record_textures(l, &[output_there, copy_there]);
        l.CopyTextureRegion(&location(&copy), 0, 0, 0, &location(output), None);
        crate::Graphics::Barriers::record_textures(l, &[output_back, copy_back]);
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(pipeline);
        l.SetComputeRoot32BitConstants(0, CONSTANTS, (&raw const constants).cast(), 0);
        l.SetComputeRootDescriptorTable(
            1,
            D3D12_GPU_DESCRIPTOR_HANDLE {
                ptr: pass.gpu + u64::from(slot * pass.step),
            },
        );
        l.Dispatch(width.div_ceil(BLOCK), height.div_ceil(BLOCK), 1);
    }
    list.keep(&copy);
    state.after_foreign(list);
    PASSES.fetch_add(1, Relaxed);
}

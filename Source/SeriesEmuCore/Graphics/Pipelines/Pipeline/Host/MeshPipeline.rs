use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn graphics_depth_bounds_pipeline(
    host: &crate::Graphics::Host::Host,
    root: &ID3D12RootSignature,
    d: &D3D12_GRAPHICS_PIPELINE_STATE_DESC,
    depth: D3D12_DEPTH_STENCIL_DESC1,
    name: &str,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    #[repr(C)]
    struct Stream {
        root: Sub<*mut std::ffi::c_void>,
        vs: Sub<D3D12_SHADER_BYTECODE>,
        ps: Sub<D3D12_SHADER_BYTECODE>,
        blend: Sub<D3D12_BLEND_DESC>,
        mask: Sub<u32>,
        raster: Sub<D3D12_RASTERIZER_DESC>,
        depth: Sub<D3D12_DEPTH_STENCIL_DESC1>,
        input: Sub<D3D12_INPUT_LAYOUT_DESC>,
        strip_cut: Sub<D3D12_INDEX_BUFFER_STRIP_CUT_VALUE>,
        topology: Sub<D3D12_PRIMITIVE_TOPOLOGY_TYPE>,
        targets: Sub<D3D12_RT_FORMAT_ARRAY>,
        dsv: Sub<DXGI_FORMAT>,
        samples: Sub<DXGI_SAMPLE_DESC>,
    }
    #[repr(C)]
    struct StreamGs {
        base: Stream,
        gs: Sub<D3D12_SHADER_BYTECODE>,
    }
    let targets = D3D12_RT_FORMAT_ARRAY {
        RTFormats: d.RTVFormats,
        NumRenderTargets: d.NumRenderTargets,
    };
    let base = Stream {
        root: Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE,
            root.as_raw(),
        ),
        vs: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_VS, d.VS),
        ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, d.PS),
        blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, d.BlendState),
        mask: Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK,
            d.SampleMask,
        ),
        raster: Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER,
            d.RasterizerState,
        ),
        depth: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1, depth),
        input: Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_INPUT_LAYOUT,
            d.InputLayout,
        ),
        strip_cut: Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_IB_STRIP_CUT_VALUE,
            d.IBStripCutValue,
        ),
        topology: Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
            d.PrimitiveTopologyType,
        ),
        targets: Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS,
            targets,
        ),
        dsv: Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT,
            d.DSVFormat,
        ),
        samples: Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC,
            d.SampleDesc,
        ),
    };
    if d.GS.pShaderBytecode.is_null() {
        let mut stream = base;
        stream_pipeline(host, &mut stream, name, "graphics")
    } else {
        let mut stream = StreamGs {
            base,
            gs: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_GS, d.GS),
        };
        stream_pipeline(host, &mut stream, name, "graphics")
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn mesh_pipeline(
    host: &crate::Graphics::Host::Host,
    root: &ID3D12RootSignature,
    ms: D3D12_SHADER_BYTECODE,
    ps: D3D12_SHADER_BYTECODE,
    g: &GraphicsState,
    sample_mask: u32,
    depth_bounds: bool,
    name: &str,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    #[repr(C)]
    struct Stream<D> {
        root: Sub<*mut std::ffi::c_void>,
        ms: Sub<D3D12_SHADER_BYTECODE>,
        ps: Sub<D3D12_SHADER_BYTECODE>,
        blend: Sub<D3D12_BLEND_DESC>,
        mask: Sub<u32>,
        raster: Sub<D3D12_RASTERIZER_DESC>,
        depth: Sub<D>,
        targets: Sub<D3D12_RT_FORMAT_ARRAY>,
        dsv: Sub<DXGI_FORMAT>,
        samples: Sub<DXGI_SAMPLE_DESC>,
        topology: Sub<D3D12_PRIMITIVE_TOPOLOGY_TYPE>,
    }
    let build = |depth: Sub<_>| {
        let mut stream = Stream {
            root: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE,
                root.as_raw(),
            ),
            ms: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, ms),
            ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, ps),
            blend: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND,
                host_blend(&g.blend, &g.targets),
            ),
            mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, sample_mask),
            raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, g.rasterizer),
            depth,
            targets: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS,
                g.targets,
            ),
            dsv: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT,
                g.depth_format,
            ),
            samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, g.samples),
            topology: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
                D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            ),
        };
        stream_pipeline(host, &mut stream, name, "mesh")
    };
    if depth_bounds {
        let mut stream = Stream {
            root: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE,
                root.as_raw(),
            ),
            ms: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, ms),
            ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, ps),
            blend: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND,
                host_blend(&g.blend, &g.targets),
            ),
            mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, sample_mask),
            raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, g.rasterizer),
            depth: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1,
                g.depth1(),
            ),
            targets: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS,
                g.targets,
            ),
            dsv: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT,
                g.depth_format,
            ),
            samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, g.samples),
            topology: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
                D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            ),
        };
        stream_pipeline(host, &mut stream, name, "mesh")
    } else {
        build(Sub(
            D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL,
            g.depth,
        ))
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) const E_OUTOFMEMORY_HR: i32 = 0x8007_000E_u32 as i32;

pub(in crate::Graphics::Pipelines::Pipeline::Host) static PSO_OOM_RETRY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn create_pso_with_oom_retry(
    cached: bool,
    mut create: impl FnMut() -> windows::core::Result<ID3D12PipelineState>,
) -> windows::core::Result<ID3D12PipelineState> {
    match create() {
        Ok(pso) => Ok(pso),
        Err(e) if e.code().0 == E_OUTOFMEMORY_HR => {
            let retries = PSO_OOM_RETRY.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            tracing::warn!(
                retries,
                cached,
                "host pipeline: Create*PipelineState returned E_OUTOFMEMORY, sleeping 20 ms and retrying"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
            create()
        }
        Err(e) => Err(e),
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn code_slice<'a>(code: &'a D3D12_SHADER_BYTECODE) -> &'a [u8] {
    if code.pShaderBytecode.is_null() || code.BytecodeLength == 0 {
        return &[];
    }
    // SAFETY: a translation's own bytes in a `OnceLock` on `Shader`, alive for the call.
    unsafe { std::slice::from_raw_parts(code.pShaderBytecode.cast::<u8>(), code.BytecodeLength) }
}

#[derive(Clone)]
pub(in crate::Graphics::Pipelines::Pipeline::Host) struct CachedRootSig(pub(in crate::Graphics::Pipelines::Pipeline::Host) ID3D12RootSignature);

// SAFETY: `ID3D12RootSignature` is an immutable COM interface with thread-safe AddRef/Release.
unsafe impl Send for CachedRootSig {}

// SAFETY: as above.
unsafe impl Sync for CachedRootSig {}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn root_signature_hash(
    params: &[D3D12_ROOT_PARAMETER1],
    samplers: &[D3D12_STATIC_SAMPLER_DESC],
    compute: bool,
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(&[u8::from(compute)]);
    h.update(&(params.len() as u32).to_le_bytes());
    for p in params {
        h.update(&p.ParameterType.0.to_le_bytes());
        h.update(&p.ShaderVisibility.0.to_le_bytes());
        // SAFETY: reading the active union member corresponding to `p.ParameterType`.
        unsafe {
            match p.ParameterType {
                D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS => {
                    let c = p.Anonymous.Constants;
                    h.update(&c.ShaderRegister.to_le_bytes());
                    h.update(&c.RegisterSpace.to_le_bytes());
                    h.update(&c.Num32BitValues.to_le_bytes());
                }
                D3D12_ROOT_PARAMETER_TYPE_CBV
                | D3D12_ROOT_PARAMETER_TYPE_SRV
                | D3D12_ROOT_PARAMETER_TYPE_UAV => {
                    let d = p.Anonymous.Descriptor;
                    h.update(&d.ShaderRegister.to_le_bytes());
                    h.update(&d.RegisterSpace.to_le_bytes());
                    h.update(&d.Flags.0.to_le_bytes());
                }
                D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE => {
                    let t = p.Anonymous.DescriptorTable;
                    h.update(&t.NumDescriptorRanges.to_le_bytes());
                    if !t.pDescriptorRanges.is_null() && t.NumDescriptorRanges > 0 {
                        let ranges = std::slice::from_raw_parts(
                            t.pDescriptorRanges,
                            t.NumDescriptorRanges as usize,
                        );
                        for r in ranges {
                            h.update(&r.RangeType.0.to_le_bytes());
                            h.update(&r.NumDescriptors.to_le_bytes());
                            h.update(&r.BaseShaderRegister.to_le_bytes());
                            h.update(&r.RegisterSpace.to_le_bytes());
                            h.update(&r.Flags.0.to_le_bytes());
                            h.update(&r.OffsetInDescriptorsFromTableStart.to_le_bytes());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    h.update(&(samplers.len() as u32).to_le_bytes());
    for s in samplers {
        h.update(&s.Filter.0.to_le_bytes());
        h.update(&s.AddressU.0.to_le_bytes());
        h.update(&s.AddressV.0.to_le_bytes());
        h.update(&s.AddressW.0.to_le_bytes());
        h.update(&s.MipLODBias.to_bits().to_le_bytes());
        h.update(&s.MaxAnisotropy.to_le_bytes());
        h.update(&s.ComparisonFunc.0.to_le_bytes());
        h.update(&s.BorderColor.0.to_le_bytes());
        h.update(&s.MinLOD.to_bits().to_le_bytes());
        h.update(&s.MaxLOD.to_bits().to_le_bytes());
        h.update(&s.ShaderRegister.to_le_bytes());
        h.update(&s.RegisterSpace.to_le_bytes());
        h.update(&s.ShaderVisibility.0.to_le_bytes());
    }
    *h.finalize().as_bytes()
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn root_signature(
    device: &ID3D12Device,
    params: &[D3D12_ROOT_PARAMETER1],
    samplers: &[D3D12_STATIC_SAMPLER_DESC],
    compute: bool,
) -> windows::core::Result<(ID3D12RootSignature, Arc<[u8]>)> {
    use std::collections::HashMap;
    use std::sync::{OnceLock, RwLock};
    use windows::core::Interface;

    type CacheKey = (usize, [u8; 32]);
    static CACHE: OnceLock<RwLock<HashMap<CacheKey, (CachedRootSig, Arc<[u8]>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    let key = (
        device.as_raw() as usize,
        root_signature_hash(params, samplers, compute),
    );
    if let Some((sig, blob)) = cache.read().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok((sig.0.clone(), blob.clone()));
    }

    let input = if compute {
        D3D12_ROOT_SIGNATURE_FLAG_NONE
    } else {
        D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT
    };
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: windows::Win32::Graphics::Direct3D12::D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: samplers.len() as u32,
                pStaticSamplers: samplers.as_ptr(),
                Flags: input
                    | D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED
                    | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED,
            },
        },
    };
    // SAFETY: the description points at live arrays; the blob is read in

    let (sig, bytes): (ID3D12RootSignature, Arc<[u8]>) = unsafe {
        let mut blob: Option<ID3DBlob> = None;
        let mut error: Option<ID3DBlob> = None;
        if let Err(e) = D3D12SerializeVersionedRootSignature(&desc, &mut blob, Some(&mut error)) {
            if let Some(error) = error {
                let text = std::slice::from_raw_parts(
                    error.GetBufferPointer().cast::<u8>(),
                    error.GetBufferSize(),
                );
                tracing::warn!(
                    "host root signature: not serialized: {}",
                    String::from_utf8_lossy(text)
                );
            }
            return Err(e);
        }
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let raw =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        (device.CreateRootSignature(0, raw)?, Arc::<[u8]>::from(raw))
    };
    let mut map = cache.write().unwrap_or_else(|e| e.into_inner());
    let (entry_sig, entry_blob) = map
        .entry(key)
        .or_insert_with(|| (CachedRootSig(sig.clone()), bytes.clone()));
    Ok((entry_sig.0.clone(), entry_blob.clone()))
}

use super::*;

pub(crate) struct GraphicsState {
    pub(in crate::Graphics::Pipelines::Pipeline::Host) blend: D3D12_BLEND_DESC,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) sample_mask: u32,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) rasterizer: D3D12_RASTERIZER_DESC,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) depth: D3D12_DEPTH_STENCIL_DESC,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) depth_bounds: bool,

    pub(in crate::Graphics::Pipelines::Pipeline::Host) inputs: Vec<D3D12_INPUT_ELEMENT_DESC>,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) names: Vec<CString>,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE,
    pub(crate) topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE,
    pub(crate) targets: D3D12_RT_FORMAT_ARRAY,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) depth_format: DXGI_FORMAT,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) samples: DXGI_SAMPLE_DESC,

    pub(in crate::Graphics::Pipelines::Pipeline::Host) described: std::sync::OnceLock<Arc<str>>,
}

impl Default for GraphicsState {
    fn default() -> Self {
        let target = D3D12_RENDER_TARGET_BLEND_DESC {
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_ZERO,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_ZERO,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let keep = D3D12_DEPTH_STENCILOP_DESC {
            StencilFailOp: D3D12_STENCIL_OP_KEEP,
            StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
            StencilPassOp: D3D12_STENCIL_OP_KEEP,
            StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        };
        GraphicsState {
            blend: D3D12_BLEND_DESC {
                RenderTarget: [target; 8],
                ..Default::default()
            },
            sample_mask: u32::MAX,
            rasterizer: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: D3D12_CULL_MODE_BACK,
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            depth: D3D12_DEPTH_STENCIL_DESC {
                DepthEnable: true.into(),
                DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
                DepthFunc: D3D12_COMPARISON_FUNC_LESS,
                StencilReadMask: 0xff,
                StencilWriteMask: 0xff,
                FrontFace: keep,
                BackFace: keep,
                ..Default::default()
            },
            depth_bounds: false,
            inputs: Vec::new(),
            names: Vec::new(),
            strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_DISABLED,
            topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE_UNDEFINED,
            targets: D3D12_RT_FORMAT_ARRAY::default(),
            depth_format: DXGI_FORMAT_UNKNOWN,
            samples: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            described: std::sync::OnceLock::new(),
        }
    }
}

impl GraphicsState {
    pub(crate) fn is_depthless_bake(&self) -> bool {
        self.targets.NumRenderTargets >= 1 && self.depth_format == DXGI_FORMAT_UNKNOWN
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn integer_format(f: DXGI_FORMAT) -> bool {
    matches!(
        f,
        DXGI_FORMAT_R32G32B32A32_UINT
            | DXGI_FORMAT_R32G32B32A32_SINT
            | DXGI_FORMAT_R32G32B32_UINT
            | DXGI_FORMAT_R32G32B32_SINT
            | DXGI_FORMAT_R16G16B16A16_UINT
            | DXGI_FORMAT_R16G16B16A16_SINT
            | DXGI_FORMAT_R32G32_UINT
            | DXGI_FORMAT_R32G32_SINT
            | DXGI_FORMAT_R10G10B10A2_UINT
            | DXGI_FORMAT_R8G8B8A8_UINT
            | DXGI_FORMAT_R8G8B8A8_SINT
            | DXGI_FORMAT_R16G16_UINT
            | DXGI_FORMAT_R16G16_SINT
            | DXGI_FORMAT_R32_UINT
            | DXGI_FORMAT_R32_SINT
            | DXGI_FORMAT_R8G8_UINT
            | DXGI_FORMAT_R8G8_SINT
            | DXGI_FORMAT_R16_UINT
            | DXGI_FORMAT_R16_SINT
            | DXGI_FORMAT_R8_UINT
            | DXGI_FORMAT_R8_SINT
    )
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn host_blend(blend: &D3D12_BLEND_DESC, targets: &D3D12_RT_FORMAT_ARRAY) -> D3D12_BLEND_DESC {
    let count = (targets.NumRenderTargets as usize).min(8);
    let per_target = blend.IndependentBlendEnable.as_bool();
    let blends = |i: usize| {
        blend.RenderTarget[if per_target { i } else { 0 }]
            .BlendEnable
            .as_bool()
    };
    if !(0..count).any(|i| integer_format(targets.RTFormats[i]) && blends(i)) {
        return *blend;
    }
    let mut host = *blend;
    if !per_target {
        host.IndependentBlendEnable = true.into();
        host.RenderTarget = [blend.RenderTarget[0]; 8];
    }
    for i in 0..count {
        if integer_format(targets.RTFormats[i]) {
            host.RenderTarget[i].BlendEnable = false.into();
        }
    }
    host
}

impl GraphicsState {
    pub(crate) unsafe fn read(&mut self, kind: u32, at: *const u8) -> bool {
        // SAFETY: the caller passes a whole subobject.
        unsafe {
            let data = at.add(4);
            match kind {
                8 => self.blend = data.cast::<D3D12_BLEND_DESC>().read_unaligned(),
                9 => self.sample_mask = data.cast::<u32>().read_unaligned(),
                10 => self.rasterizer = data.cast::<D3D12_RASTERIZER_DESC>().read_unaligned(),
                11 => {
                    self.depth = data.cast::<D3D12_DEPTH_STENCIL_DESC>().read_unaligned();
                    self.depth_bounds = false;
                }
                21 => {
                    let d = data.cast::<D3D12_DEPTH_STENCIL_DESC1>().read_unaligned();
                    self.depth_bounds = d.DepthBoundsTestEnable.as_bool();
                    self.depth = D3D12_DEPTH_STENCIL_DESC {
                        DepthEnable: d.DepthEnable,
                        DepthWriteMask: d.DepthWriteMask,
                        DepthFunc: d.DepthFunc,
                        StencilEnable: d.StencilEnable,
                        StencilReadMask: d.StencilReadMask,
                        StencilWriteMask: d.StencilWriteMask,
                        FrontFace: d.FrontFace,
                        BackFace: d.BackFace,
                    };
                }
                12 => {
                    let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                    if layout.pInputElementDescs.is_null() {
                        return false;
                    }
                    let elements = std::slice::from_raw_parts(
                        layout.pInputElementDescs,
                        layout.NumElements as usize,
                    );
                    self.names = elements
                        .iter()
                        .map(|e| CStr::from_ptr(e.SemanticName.0.cast()).to_owned())
                        .collect();
                    self.inputs = elements
                        .iter()
                        .zip(&self.names)
                        .map(|(e, name)| D3D12_INPUT_ELEMENT_DESC {
                            SemanticName: PCSTR(name.as_ptr().cast()),
                            Format: DXGI_FORMAT(
                                crate::Graphics::Resource::pc_format(e.Format.0 as u32) as i32
                            ),
                            ..*e
                        })
                        .collect();
                }
                13 => {
                    self.strip_cut =
                        D3D12_INDEX_BUFFER_STRIP_CUT_VALUE(data.cast::<i32>().read_unaligned())
                }
                14 => {
                    self.topology =
                        D3D12_PRIMITIVE_TOPOLOGY_TYPE(data.cast::<i32>().read_unaligned())
                }
                15 => {
                    self.targets = data.cast::<D3D12_RT_FORMAT_ARRAY>().read_unaligned();
                    for f in &mut self.targets.RTFormats {
                        f.0 = crate::Graphics::Resource::target_format(crate::Graphics::Resource::pc_format(
                            f.0 as u32,
                        )) as i32;
                    }
                }
                16 => {
                    let f = data.cast::<u32>().read_unaligned();
                    self.depth_format = DXGI_FORMAT(crate::Graphics::Resource::pc_format(f) as i32);
                }
                17 => self.samples = data.cast::<DXGI_SAMPLE_DESC>().read_unaligned(),
                _ => return false,
            }
        }
        let _ = self.described.take();
        true
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Host) fn describe_intern_key(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(&self.blend.AlphaToCoverageEnable.0.to_le_bytes());
        h.update(&self.blend.IndependentBlendEnable.0.to_le_bytes());
        for rt in &self.blend.RenderTarget {
            h.update(&rt.BlendEnable.0.to_le_bytes());
            h.update(&rt.LogicOpEnable.0.to_le_bytes());
            h.update(&rt.SrcBlend.0.to_le_bytes());
            h.update(&rt.DestBlend.0.to_le_bytes());
            h.update(&rt.BlendOp.0.to_le_bytes());
            h.update(&rt.SrcBlendAlpha.0.to_le_bytes());
            h.update(&rt.DestBlendAlpha.0.to_le_bytes());
            h.update(&rt.BlendOpAlpha.0.to_le_bytes());
            h.update(&rt.LogicOp.0.to_le_bytes());
            h.update(&[rt.RenderTargetWriteMask]);
        }
        h.update(&self.sample_mask.to_le_bytes());
        let r = &self.rasterizer;
        h.update(&r.FillMode.0.to_le_bytes());
        h.update(&r.CullMode.0.to_le_bytes());
        h.update(&r.FrontCounterClockwise.0.to_le_bytes());
        h.update(&r.DepthBias.to_le_bytes());
        h.update(&r.DepthBiasClamp.to_bits().to_le_bytes());
        h.update(&r.SlopeScaledDepthBias.to_bits().to_le_bytes());
        h.update(&r.DepthClipEnable.0.to_le_bytes());
        h.update(&r.MultisampleEnable.0.to_le_bytes());
        h.update(&r.AntialiasedLineEnable.0.to_le_bytes());
        h.update(&r.ForcedSampleCount.to_le_bytes());
        h.update(&r.ConservativeRaster.0.to_le_bytes());
        let d = &self.depth;
        h.update(&d.DepthEnable.0.to_le_bytes());
        h.update(&d.DepthWriteMask.0.to_le_bytes());
        h.update(&d.DepthFunc.0.to_le_bytes());
        h.update(&d.StencilEnable.0.to_le_bytes());
        h.update(&[
            d.StencilReadMask,
            d.StencilWriteMask,
            u8::from(self.depth_bounds),
        ]);
        for face in [&d.FrontFace, &d.BackFace] {
            h.update(&face.StencilFailOp.0.to_le_bytes());
            h.update(&face.StencilDepthFailOp.0.to_le_bytes());
            h.update(&face.StencilPassOp.0.to_le_bytes());
            h.update(&face.StencilFunc.0.to_le_bytes());
        }
        h.update(&(self.inputs.len() as u32).to_le_bytes());
        for (e, name) in self.inputs.iter().zip(&self.names) {
            let nb = name.as_bytes();
            h.update(&(nb.len() as u32).to_le_bytes());
            h.update(nb);
            h.update(&e.SemanticIndex.to_le_bytes());
            h.update(&e.Format.0.to_le_bytes());
            h.update(&e.InputSlot.to_le_bytes());
            h.update(&e.AlignedByteOffset.to_le_bytes());
            h.update(&e.InputSlotClass.0.to_le_bytes());
            h.update(&e.InstanceDataStepRate.to_le_bytes());
        }
        h.update(&self.strip_cut.0.to_le_bytes());
        h.update(&self.topology.0.to_le_bytes());
        h.update(&self.targets.NumRenderTargets.to_le_bytes());
        for f in &self.targets.RTFormats {
            h.update(&f.0.to_le_bytes());
        }
        h.update(&self.depth_format.0.to_le_bytes());
        h.update(&self.samples.Count.to_le_bytes());
        h.update(&self.samples.Quality.to_le_bytes());
        *h.finalize().as_bytes()
    }

    pub(crate) fn describe_str(&self) -> &str {
        self.described
            .get_or_init(|| {
                use std::collections::HashMap;
                use std::sync::{OnceLock, RwLock};
                const SHARDS: usize = 16;
                static INTERN: OnceLock<[RwLock<HashMap<[u8; 32], Arc<str>>>; SHARDS]> =
                    OnceLock::new();
                let shards =
                    INTERN.get_or_init(|| std::array::from_fn(|_| RwLock::new(HashMap::new())));
                let key = self.describe_intern_key();
                let shard = &shards[key[0] as usize & (SHARDS - 1)];
                if let Some(existing) = shard.read().unwrap_or_else(|e| e.into_inner()).get(&key) {
                    return existing.clone();
                }
                let inputs: Vec<String> = self
                    .inputs
                    .iter()
                    .zip(&self.names)
                    .map(|(e, name)| {
                        format!(
                            "{name:?} {} {} {} {} {} {}",
                            e.SemanticIndex,
                            e.Format.0,
                            e.InputSlot,
                            e.AlignedByteOffset,
                            e.InputSlotClass.0,
                            e.InstanceDataStepRate
                        )
                    })
                    .collect();
                let bounds = if self.depth_bounds {
                    " depth-bounds"
                } else {
                    ""
                };
                let formatted: Arc<str> = Arc::from(format!(
                    "{:?} {} {:?} {:?}{bounds} {inputs:?} {} {} {:?} {} {:?}",
                    self.blend,
                    self.sample_mask,
                    self.rasterizer,
                    self.depth,
                    self.strip_cut.0,
                    self.topology.0,
                    self.targets,
                    self.depth_format.0,
                    self.samples
                ));
                let mut map = shard.write().unwrap_or_else(|e| e.into_inner());
                map.entry(key).or_insert_with(|| formatted.clone()).clone()
            })
            .as_ref()
    }

    #[allow(dead_code)]
    pub(crate) fn describe(&self) -> String {
        self.describe_str().to_owned()
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Host) fn depth1(&self) -> D3D12_DEPTH_STENCIL_DESC1 {
        let d = &self.depth;
        D3D12_DEPTH_STENCIL_DESC1 {
            DepthEnable: d.DepthEnable,
            DepthWriteMask: d.DepthWriteMask,
            DepthFunc: d.DepthFunc,
            StencilEnable: d.StencilEnable,
            StencilReadMask: d.StencilReadMask,
            StencilWriteMask: d.StencilWriteMask,
            FrontFace: d.FrontFace,
            BackFace: d.BackFace,
            DepthBoundsTestEnable: self.depth_bounds.into(),
        }
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Host) fn slots(&self) -> u32 {
        self.inputs
            .iter()
            .fold(0, |m, e| m | 1 << e.InputSlot.min(31))
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Host) fn elements(&self) -> Vec<Input> {
        let mut next = [0u32; 32];
        self.inputs
            .iter()
            .map(|e| {
                let slot = e.InputSlot.min(31) as usize;
                let format = e.Format.0 as u32;
                let offset = if e.AlignedByteOffset == D3D12_APPEND_ALIGNED_ELEMENT {
                    next[slot]
                } else {
                    e.AlignedByteOffset
                };
                let bytes = crate::Graphics::Resource::element(format).map_or(0, |(b, _)| b as u32);
                next[slot] = offset + bytes;
                Input {
                    slot: slot as u32,
                    offset,
                    format,
                    per_instance: e.InputSlotClass == D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA,
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Input {
    pub(crate) slot: u32,
    pub(crate) offset: u32,
    pub(crate) format: u32,
    pub(crate) per_instance: bool,
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) const RECTANGLES: i32 = 19;

pub(in crate::Graphics::Pipelines::Pipeline::Host) const QUADS: i32 = 32;

pub(crate) struct Stage {
    pub(crate) shader: Arc<Shader>,

    pub(crate) user_data: Option<(u32, u32)>,

    pub(crate) root_cbvs: Vec<(u8, u32)>,
    pub(crate) root_srvs: Vec<(u8, u32)>,

    pub(crate) root_uavs: Vec<(u8, u32)>,

    pub(crate) walks_listed: bool,

    pub(crate) heap_structures: bool,

    pub(crate) quad: bool,

    pub(crate) plan: Arc<Plan>,
}

pub(crate) struct Plan {
    pub(crate) lists: bool,

    pub(crate) memory: bool,
    pub(crate) structures: bool,

    pub(crate) biased: [u64; 4],

    pub(crate) structure_user: [Option<(u8, u32)>; crate::ShaderIr::Emit::Sites::RTAS_VIEWS as usize],

    pub(crate) table_used: Vec<crate::ShaderIr::UsedResource>,

    pub(crate) tables: Vec<TablePlan>,
}

pub(crate) struct TablePlan {
    pub(crate) slot: u8,

    pub(crate) used: Vec<crate::ShaderIr::UsedResource>,

    pub(crate) named: Vec<Option<crate::ShaderIr::ResourceType>>,

    pub(crate) named_bits: Vec<u64>,

    pub(crate) indexed: Vec<crate::ShaderIr::Resource::RootIndexedView>,

    pub(crate) halves: Vec<u32>,
    pub(crate) half_dwords: Vec<u32>,

    pub(crate) slot_bits: Vec<u64>,
    pub(crate) every_slot: bool,

}

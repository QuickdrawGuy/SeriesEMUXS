use super::*;

impl Plan {
    pub(crate) fn of(t: &Translated, meta: &super::super::NativeMeta) -> Plan {
        use crate::ShaderIr::RootType;
        use crate::ShaderIr::Emit::{SLOT_MEMORY, SLOT_TABLES, USER_VIEW_BIAS, Sites};
        let host = &t.host;
        let mut biased = [0u64; 4];
        for u in host
            .user_data
            .iter()
            .filter(|u| u.root == RootType::Other(USER_VIEW_BIAS))
        {
            biased[usize::from(u.slot / 64)] |= 1 << (u.slot % 64);
        }
        let mut structure_user = [None; Sites::RTAS_VIEWS as usize];
        for (k, user) in structure_user.iter_mut().enumerate() {
            *user = host
                .user_data
                .iter()
                .find(|u| u.root == RootType::Other(Sites::USER_RTAS + k as u32))
                .map(|u| (u.slot, u.dword));
        }
        let table_used: Vec<_> = meta
            .used
            .iter()
            .filter(|u| u.root == RootType::Table)
            .copied()
            .collect();
        let mut slots: Vec<u8> = host
            .user_data
            .iter()
            .filter(|u| u.root == RootType::Table)
            .map(|u| u.slot)
            .chain(table_used.iter().map(|u| u.slot))
            .collect();
        slots.sort_unstable();
        slots.dedup();
        let tables = slots
            .into_iter()
            .map(|slot| {
                let used: Vec<_> = table_used
                    .iter()
                    .filter(|u| u.slot == slot)
                    .copied()
                    .collect();
                let mut named = Vec::new();
                for u in &used {
                    let k = (u.table_offset_dwords / 8) as usize;
                    if named.len() <= k {
                        named.resize(k + 1, None);
                    }
                    named[k].get_or_insert(u.kind);
                }
                let mut named_bits = vec![0u64; named.len().div_ceil(64)];
                for (k, _) in named.iter().enumerate().filter(|(_, kind)| kind.is_some()) {
                    named_bits[k / 64] |= 1 << (k % 64);
                }
                let half_dwords: Vec<u32> = host
                    .half_views
                    .iter()
                    .filter(|h| h.0 == slot)
                    .map(|h| h.1)
                    .collect();
                let mut halves: Vec<u32> = half_dwords.iter().map(|d| d / 8).collect();
                halves.sort_unstable();
                halves.dedup();
                TablePlan {
                    slot,
                    used,
                    named,
                    named_bits,
                    indexed: host
                        .root_indexed_views
                        .iter()
                        .filter(|v| v.table_slot == slot)
                        .copied()
                        .collect(),
                    halves,
                    half_dwords,
                    slot_bits: {
                        let mut bits = Vec::new();
                        for v in host
                            .slot_views
                            .iter()
                            .filter(|v| v.0 == slot && v.1 != crate::ShaderIr::Emit::EVERY_ENTRY)
                        {
                            let at = v.1 as usize / 64;
                            if bits.len() <= at {
                                bits.resize(at + 1, 0u64);
                            }
                            bits[at] |= 1 << (v.1 % 64);
                        }
                        bits
                    },
                    every_slot: host
                        .slot_views
                        .contains(&(slot, crate::ShaderIr::Emit::EVERY_ENTRY)),
                }
            })
            .collect();
        Plan {
            lists: host.root_srvs.contains(&SLOT_TABLES),
            memory: host.root_srvs.contains(&SLOT_MEMORY),
            structures: host.root_srvs.iter().any(|&s| Sites::is_rtas_slot(s)),
            biased,
            structure_user,
            table_used,
            tables,
        }
    }

    pub(crate) fn biased(&self, slot: u8) -> bool {
        self.biased[usize::from(slot / 64)] & 1 << (slot % 64) != 0
    }
}

impl Stage {
    pub(crate) fn translated(&self) -> &Translated {
        if self.quad {
            self.shader.quad_translated()
        } else {
            self.shader.translated()
        }
        .expect("host pipelines are made from translated shaders")
    }

    pub(crate) fn meta(&self) -> &super::super::NativeMeta {
        self.shader.native_meta()
    }
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Pipelines::Pipeline::Host) struct StateSummary {
    pub(in crate::Graphics::Pipelines::Pipeline::Host) depth: D3D12_DEPTH_STENCIL_DESC,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) rasterizer: D3D12_RASTERIZER_DESC,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) blend0: D3D12_RENDER_TARGET_BLEND_DESC,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) depth_bounds: bool,
}

impl StateSummary {
    pub(in crate::Graphics::Pipelines::Pipeline::Host) fn format(&self) -> String {
        let (d, r, b) = (&self.depth, &self.rasterizer, &self.blend0);
        let face = |f: &D3D12_DEPTH_STENCILOP_DESC| {
            format!(
                "fail {} depth-fail {} pass {} func {}",
                f.StencilFailOp.0, f.StencilDepthFailOp.0, f.StencilPassOp.0, f.StencilFunc.0
            )
        };
        let bounds = if self.depth_bounds {
            " bounds true"
        } else {
            ""
        };
        format!(
            "depth {} write {} func {}{bounds}; stencil {} read {:#x} write {:#x} front [{}] back [{}]; cull {} front-ccw {}; blend {} src {} dst {} op {} mask {:#x}",
            d.DepthEnable.as_bool(),
            d.DepthWriteMask.0,
            d.DepthFunc.0,
            d.StencilEnable.as_bool(),
            d.StencilReadMask,
            d.StencilWriteMask,
            face(&d.FrontFace),
            face(&d.BackFace),
            r.CullMode.0,
            r.FrontCounterClockwise.as_bool(),
            b.BlendEnable.as_bool(),
            b.SrcBlend.0,
            b.DestBlend.0,
            b.BlendOp.0,
            b.RenderTargetWriteMask
        )
    }
}

pub(crate) struct HostPipeline {
    pub(crate) compute: bool,

    pub(crate) mesh: bool,
    pub(crate) pso: ID3D12PipelineState,
    pub(crate) root: ID3D12RootSignature,

    pub(crate) stages: Vec<Stage>,

    pub(crate) slots: u32,
    pub(crate) inputs: Vec<Input>,

    pub(crate) rects: bool,

    pub(crate) name: std::sync::Arc<str>,

    pub(in crate::Graphics::Pipelines::Pipeline::Host) state_info: Option<StateSummary>,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) state_cache: std::sync::OnceLock<String>,

    pub(crate) samples: u32,
    pub(crate) sample_mask: u32,

    pub(crate) quad_stage: bool,

    pub(crate) card_name: std::sync::OnceLock<&'static str>,
}

impl HostPipeline {
    pub(crate) fn state_str(&self) -> &str {
        let Some(info) = self.state_info else {
            return "";
        };
        self.state_cache.get_or_init(|| info.format()).as_str()
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn refuse(reason: &'static str, shaders: &[Arc<Shader>]) -> Option<HostPipeline> {
    static SEEN: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&reason) {
        seen.push(reason);
        tracing::warn!(?shaders, "host pipeline: none for this pipeline, {reason}");
    }
    if crate::System::DebugMode::is_enabled() {
        crate::System::DebugMode::log_pso_failure(&format!("{shaders:?}"), reason);
    }
    None
}

#[derive(Clone)]
pub(in crate::Graphics::Pipelines::Pipeline::Host) struct StageBindings {
    pub(in crate::Graphics::Pipelines::Pipeline::Host) user_data: Option<(u32, u32)>,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) root_cbvs: Vec<(u8, u32)>,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) root_srvs: Vec<(u8, u32)>,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) root_uavs: Vec<(u8, u32)>,
}

#[derive(Clone)]
pub(in crate::Graphics::Pipelines::Pipeline::Host) struct CachedStageRoot {
    pub(in crate::Graphics::Pipelines::Pipeline::Host) sig: CachedRootSig,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) blob: Arc<[u8]>,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) bindings: Arc<[StageBindings]>,
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn root_for_stages(
    device: &ID3D12Device,
    stages: &[(&Arc<Shader>, D3D12_SHADER_VISIBILITY, bool, &Translated)],
    compute: bool,
) -> windows::core::Result<CachedStageRoot> {
    use std::collections::HashMap;
    use std::sync::{OnceLock, RwLock};
    use windows::core::Interface;

    const SHARDS: usize = 16;
    type StageKey = (usize, bool, usize, usize);
    static STAGE_ROOTS: OnceLock<[RwLock<HashMap<StageKey, CachedStageRoot>>; SHARDS]> =
        OnceLock::new();
    let shards = STAGE_ROOTS.get_or_init(|| std::array::from_fn(|_| RwLock::new(HashMap::new())));

    let t0 = stages
        .first()
        .map_or(0, |s| std::ptr::from_ref(s.3) as usize);
    let t1 = stages
        .get(1)
        .map_or(0, |s| std::ptr::from_ref(s.3) as usize);
    let key: StageKey = (device.as_raw() as usize, compute, t0, t1);
    let shard_idx = ((t0 >> 4) ^ (t1 >> 4) ^ usize::from(compute)) & (SHARDS - 1);
    let shard = &shards[shard_idx];
    if let Some(hit) = shard.read().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(hit.clone());
    }

    let mut params: Vec<D3D12_ROOT_PARAMETER1> = Vec::with_capacity(16);

    let mut ranges: Vec<D3D12_DESCRIPTOR_RANGE1> = Vec::with_capacity(8);
    let mut range_fixups: Vec<(usize, usize)> = Vec::with_capacity(8);
    let mut samplers: Vec<D3D12_STATIC_SAMPLER_DESC> = Vec::new();
    let mut bindings: Vec<StageBindings> = Vec::with_capacity(stages.len());

    for &(_, visibility, _, translated) in stages {
        let t = &translated.host;
        let mut stage_b = StageBindings {
            user_data: None,
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
        };
        let dwords = t.user_data_dwords();
        if dwords > 0 {
            stage_b.user_data = Some((params.len() as u32, dwords));
            params.push(D3D12_ROOT_PARAMETER1 {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER1_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: USER_DATA_SPACE,
                        Num32BitValues: dwords,
                    },
                },
                ShaderVisibility: visibility,
            });
        }
        for (slots, kind, out) in [
            (
                &t.root_cbvs,
                D3D12_ROOT_PARAMETER_TYPE_CBV,
                &mut stage_b.root_cbvs,
            ),
            (
                &t.root_srvs,
                D3D12_ROOT_PARAMETER_TYPE_SRV,
                &mut stage_b.root_srvs,
            ),
            (
                &t.root_uavs,
                D3D12_ROOT_PARAMETER_TYPE_UAV,
                &mut stage_b.root_uavs,
            ),
        ] {
            for &slot in slots {
                let uav = kind == D3D12_ROOT_PARAMETER_TYPE_UAV;
                let tabled = if uav {
                    !(slot == crate::ShaderIr::Emit::SLOT_FAULTS
                        || slot == crate::ShaderIr::Emit::Sites::SLOT_RT_COUNTS
                        || crate::Graphics::RayTracing::is_positions_slot(slot))
                } else {
                    kind == D3D12_ROOT_PARAMETER_TYPE_SRV
                        && slot == crate::ShaderIr::Emit::SLOT_TABLES
                };
                if tabled {
                    let range_idx = ranges.len();
                    ranges.push(D3D12_DESCRIPTOR_RANGE1 {
                        RangeType: if uav {
                            D3D12_DESCRIPTOR_RANGE_TYPE_UAV
                        } else {
                            D3D12_DESCRIPTOR_RANGE_TYPE_SRV
                        },
                        NumDescriptors: 1,
                        BaseShaderRegister: u32::from(slot),
                        RegisterSpace: ROOT_CBV_SPACE,
                        Flags: D3D12_DESCRIPTOR_RANGE_FLAG_DESCRIPTORS_VOLATILE
                            | D3D12_DESCRIPTOR_RANGE_FLAG_DATA_VOLATILE,
                        OffsetInDescriptorsFromTableStart: 0,
                    });
                    let param_idx = params.len();
                    out.push((slot, param_idx as u32));
                    range_fixups.push((param_idx, range_idx));
                    params.push(D3D12_ROOT_PARAMETER1 {
                        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                        Anonymous: D3D12_ROOT_PARAMETER1_0 {
                            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                                NumDescriptorRanges: 1,
                                pDescriptorRanges: std::ptr::null(),
                            },
                        },
                        ShaderVisibility: visibility,
                    });
                    continue;
                }
                out.push((slot, params.len() as u32));
                params.push(D3D12_ROOT_PARAMETER1 {
                    ParameterType: kind,
                    Anonymous: D3D12_ROOT_PARAMETER1_0 {
                        Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                            ShaderRegister: u32::from(slot),
                            RegisterSpace: ROOT_CBV_SPACE,
                            Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
                        },
                    },
                    ShaderVisibility: visibility,
                });
            }
        }
        for (n, s) in t.static_samplers.iter().enumerate() {
            samplers.push(D3D12_STATIC_SAMPLER_DESC {
                Filter: D3D12_FILTER(s.filter as i32),
                AddressU: D3D12_TEXTURE_ADDRESS_MODE(s.address[0] as i32),
                AddressV: D3D12_TEXTURE_ADDRESS_MODE(s.address[1] as i32),
                AddressW: D3D12_TEXTURE_ADDRESS_MODE(s.address[2] as i32),
                MipLODBias: s.mip_lod_bias,
                MaxAnisotropy: s.max_anisotropy,
                ComparisonFunc: D3D12_COMPARISON_FUNC(s.comparison as i32),
                BorderColor: D3D12_STATIC_BORDER_COLOR(s.border as i32),
                MinLOD: s.min_lod,
                MaxLOD: s.max_lod,
                ShaderRegister: n as u32,
                RegisterSpace: SAMPLER_SPACE,
                ShaderVisibility: visibility,
            });
        }
        bindings.push(stage_b);
    }

    for (param_idx, range_idx) in range_fixups {
        // SAFETY: `range_idx < ranges.len()` and `ranges` lives across `root_signature`.
        params[param_idx]
            .Anonymous
            .DescriptorTable
            .pDescriptorRanges = unsafe { ranges.as_ptr().add(range_idx) };
    }

    let (sig, blob) = root_signature(device, &params, &samplers, compute)?;
    let entry = CachedStageRoot {
        sig: CachedRootSig(sig),
        blob,
        bindings: Arc::from(bindings),
    };
    let mut map = shard.write().unwrap_or_else(|e| e.into_inner());
    Ok(map.entry(key).or_insert_with(|| entry.clone()).clone())
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn cached_rect_list_gs(
    vs: &Translated,
    ps: Option<&Translated>,
    shaders: &[Arc<Shader>],
) -> Option<Arc<[u8]>> {
    use std::collections::HashMap;
    use std::sync::{OnceLock, RwLock};
    static CACHE: OnceLock<RwLock<HashMap<(usize, usize), Option<Arc<[u8]>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    let key = (
        std::ptr::from_ref(vs) as usize,
        ps.map_or(0, |p| std::ptr::from_ref(p) as usize),
    );
    if let Some(hit) = cache.read().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return hit.clone();
    }
    let made = match crate::ShaderIr::Emit::rect_list_gs(&vs.host.dxil, ps.map(|t| &t.host.dxil[..]))
    {
        Ok(gs) => Some(Arc::<[u8]>::from(gs)),
        Err(e) => {
            tracing::warn!(error = %e, ?shaders, "rectangle geometry stage: not made, the draws fall back");
            if crate::System::DebugMode::is_enabled() {
                crate::System::DebugMode::log_pso_failure(
                    &format!("{shaders:?}"),
                    &format!("rectangle geometry stage failed: {e}"),
                );
            }
            None
        }
    };
    let mut map = cache.write().unwrap_or_else(|e| e.into_inner());
    map.entry(key).or_insert_with(|| made.clone()).clone()
}

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn build_stages(
    stages: &[(&Arc<Shader>, D3D12_SHADER_VISIBILITY, bool, &Translated)],
    bindings: &[StageBindings],
) -> Vec<Stage> {
    stages
        .iter()
        .zip(bindings)
        .map(|(&(shader, _, quad, translated), b)| {
            let t = &translated.host;
            Stage {
                shader: shader.clone(),
                user_data: b.user_data,
                root_cbvs: b.root_cbvs.clone(),
                root_srvs: b.root_srvs.clone(),
                root_uavs: b.root_uavs.clone(),
                walks_listed: !t
                    .root_srvs
                    .iter()
                    .any(|&s| crate::ShaderIr::Emit::Sites::is_rtas_slot(s))
                    && u64::from_str_radix(&shader.hash, 16)
                        .is_ok_and(crate::ShaderIr::Emit::Sites::listed),
                heap_structures: crate::Graphics::ShaderReplace::heap_structures(&shader.hash)
                    || t.user_data.iter().any(|u| {
                        u.root
                            == crate::ShaderIr::RootType::Other(
                                crate::ShaderIr::Emit::Sites::USER_RTAS_HEAP,
                            )
                    }),
                quad,
                plan: translated.plan(shader),
            }
        })
        .collect()
}

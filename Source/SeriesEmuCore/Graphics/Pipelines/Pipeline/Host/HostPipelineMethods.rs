use super::*;

#[cold]
#[inline(never)]
fn warn_depth_bounds_unsupported() {
    static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if SEEN.load(std::sync::atomic::Ordering::Relaxed) < 4
        && SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4
    {
        tracing::warn!(
            "depth bounds test: a pipeline enables it and the host GPU does not support it, its draws pass \
             at every depth"
        );
    }
}

impl HostPipeline {
    #[allow(dead_code)]
    pub(crate) fn new(
        shaders: &[Arc<Shader>],
        g: Option<&GraphicsState>,
        quad: bool,
    ) -> Option<HostPipeline> {
        Self::build(shaders, g, quad, None, false).0
    }

    pub(crate) fn new_for_pending(
        shaders: &[Arc<Shader>],
        g: Option<&GraphicsState>,
        quad: bool,
        pending_key: &str,
    ) -> Option<HostPipeline> {
        Self::build(shaders, g, quad, Some(pending_key), false).0
    }

    pub(crate) fn preload_one(
        shaders: &[Arc<Shader>],
        g: Option<&GraphicsState>,
        quad: bool,
        pending_key: &str,
    ) -> bool {
        Self::build(shaders, g, quad, Some(pending_key), true).1
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Host) fn build(
        shaders: &[Arc<Shader>],
        g: Option<&GraphicsState>,
        quad: bool,
        pending_key: Option<&str>,
        preload_drop: bool,
    ) -> (Option<HostPipeline>, bool) {
        let _zone = crate::Profiling::zone!("host pipeline", "{shaders:?}");

        let label: Option<std::sync::Arc<str>> = if !preload_drop {
            let formatted: std::sync::Arc<str> = std::sync::Arc::from(format!("{shaders:?}"));
            if !super::super::Blobs::is_warming() {
                super::super::Blobs::label(formatted.to_string());
            }
            Some(formatted)
        } else {
            None
        };

        let find = |stage| shaders.iter().find(|s| s.stage == stage);
        let compute = match shaders {
            [cs] if cs.stage == "compute" => Some(cs),
            _ => None,
        };
        if compute.is_none()
            && shaders
                .iter()
                .any(|s| !matches!(s.stage, "vertex" | "pixel" | "mesh"))
        {
            return (
                refuse(
                    "only vertex, mesh, pixel and compute stages are translated",
                    shaders,
                ),
                false,
            );
        }
        let mesh = find("mesh");
        if quad && compute.is_some() {
            return (
                refuse("a quad mask variant of a compute pipeline", shaders),
                false,
            );
        }

        let pixel = find("pixel");
        let vertex = if mesh.is_some() { None } else { find("vertex") };
        let quad_stage = match (quad, pixel, mesh.or(vertex)) {
            (true, None, Some(first)) => match super::super::quad_mask_stage(first) {
                Some(s) => Some(s),
                None => return (None, false),
            },
            _ => None,
        };

        let mut stage_refs: [Option<(&Arc<Shader>, D3D12_SHADER_VISIBILITY, bool)>; 2] =
            [None, None];
        let stage_count = if let Some(cs) = compute {
            stage_refs[0] = Some((cs, D3D12_SHADER_VISIBILITY_ALL, false));
            1
        } else {
            let first = match (mesh, vertex) {
                (Some(ms), _) => (ms, D3D12_SHADER_VISIBILITY_MESH, false),
                (None, Some(vs)) => (vs, D3D12_SHADER_VISIBILITY_VERTEX, false),
                (None, None) => return (refuse("no vertex or mesh shader", shaders), false),
            };
            stage_refs[0] = Some(first);
            if let Some(ps) = pixel {
                stage_refs[1] = Some((ps, D3D12_SHADER_VISIBILITY_PIXEL, quad));
                2
            } else if let Some(ps) = quad_stage.as_ref() {
                stage_refs[1] = Some((ps, D3D12_SHADER_VISIBILITY_PIXEL, false));
                2
            } else {
                1
            }
        };

        let Some(host) = host() else {
            return (None, false);
        };
        if mesh.is_some() && !host.mesh_shaders() {
            return (
                refuse(
                    "the host GPU has no mesh shaders (or no shader model 6.6)",
                    shaders,
                ),
                false,
            );
        }

        #[inline]
        fn translation(s: &Shader, quad: bool) -> Option<&Translated> {
            if quad {
                s.quad_translated()
            } else {
                s.translated()
            }
        }

        let mut stages: Vec<(&Arc<Shader>, D3D12_SHADER_VISIBILITY, bool, &Translated)> =
            Vec::with_capacity(stage_count);
        for (s, vis, q) in stage_refs[..stage_count].iter().flatten().copied() {
            let Some(t) = translation(s, q) else {
                return (None, false);
            };
            stages.push((s, vis, q, t));
        }

        let cached_root = match root_for_stages(&host.device, &stages, compute.is_some()) {
            Ok(root) => root,
            Err(e) => {
                tracing::warn!(error = %e, ?shaders, "host root signature: refused");
                return (None, false);
            }
        };
        let root = cached_root.sig.0;
        let root_blob = cached_root.blob;
        let bindings = cached_root.bindings;

        let code = |i: usize| {
            stages
                .get(i)
                .map_or(D3D12_SHADER_BYTECODE::default(), |&(_, _, _, t)| {
                    D3D12_SHADER_BYTECODE {
                        pShaderBytecode: t.host.dxil.as_ptr().cast(),
                        BytecodeLength: t.host.dxil.len(),
                    }
                })
        };

        if compute.is_some() {
            let c0 = code(0);
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                // SAFETY: borrowed root signature pointer never released by `desc`.
                pRootSignature: unsafe { std::mem::transmute_copy(&root) },
                CS: c0,
                ..Default::default()
            };
            let name = super::super::Blobs::name("compute", &root_blob, &[code_slice(&c0)], "");

            tracing::trace!(?shaders, "host pipeline: creating");
            let made = super::super::Blobs::pipeline(&name, "compute", |cached| {
                create_pso_with_oom_retry(cached.is_some(), || unsafe {
                    host.device.CreateComputePipelineState(&*with_cached(
                        &desc,
                        cached,
                        |d, c| d.CachedPSO = c,
                    ))
                })
            });
            let pso = match made {
                Ok(pso) => pso,
                Err(_) if super::super::Blobs::passed_over() => {
                    if let Some(pk) = pending_key {
                        super::super::Blobs::note_warm_map(pk, &name);
                    }
                    return (None, true);
                }
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "host pipeline: refused");
                    if crate::System::DebugMode::is_enabled() {
                        crate::System::DebugMode::log_pso_failure(
                            &format!("{shaders:?}"),
                            &format!("compute PSO creation failed: {e}"),
                        );
                    }
                    host.log_messages();
                    return (None, false);
                }
            };
            if let Some(pk) = pending_key {
                super::super::Blobs::note_warm_map(pk, &name);
            }
            if preload_drop {
                drop(pso);
                return (None, true);
            }
            tracing::trace!(?shaders, "host pipeline: made");
            let pipeline_name = label.unwrap_or_else(|| std::sync::Arc::from(format!("{shaders:?}")));
            crate::Graphics::Host::name(&pso, || pipeline_name.to_string());
            let bound = build_stages(&stages, &bindings);
            return (
                Some(HostPipeline {
                    compute: true,
                    mesh: false,
                    pso,
                    root,
                    stages: bound,
                    name: pipeline_name,
                    slots: 0,
                    inputs: Vec::new(),
                    rects: false,
                    state_info: None,
                    state_cache: std::sync::OnceLock::new(),
                    samples: 1,
                    sample_mask: u32::MAX,
                    quad_stage: false,
                    card_name: std::sync::OnceLock::new(),
                }),
                true,
            );
        }

        let Some(g) = g else {
            return (
                refuse("graphics state not kept (plain description)", shaders),
                false,
            );
        };
        let depth_bounds = if g.depth_bounds {
            if host.depth_bounds() {
                true
            } else {
                warn_depth_bounds_unsupported();
                false
            }
        } else {
            false
        };

        let sample_mask = if quad { u32::MAX } else { g.sample_mask };
        let state: std::borrow::Cow<'_, str> = if quad {
            std::borrow::Cow::Owned(format!("{} quad mask", g.describe_str()))
        } else {
            std::borrow::Cow::Borrowed(g.describe_str())
        };

        if mesh.is_some() {
            let (c0, c1) = (code(0), code(1));
            let name = super::super::Blobs::name(
                "mesh triangles",
                &root_blob,
                &[code_slice(&c0), code_slice(&c1)],
                &state,
            );

            tracing::trace!(?shaders, "host pipeline: creating");
            let pso = match mesh_pipeline(host, &root, c0, c1, g, sample_mask, depth_bounds, &name)
            {
                Ok(pso) => pso,
                Err(_) if super::super::Blobs::passed_over() => {
                    if let Some(pk) = pending_key {
                        super::super::Blobs::note_warm_map(pk, &name);
                    }
                    return (None, true);
                }
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "host mesh pipeline: refused");
                    host.log_messages();
                    return (None, false);
                }
            };
            if let Some(pk) = pending_key {
                super::super::Blobs::note_warm_map(pk, &name);
            }
            if preload_drop {
                drop(pso);
                return (None, true);
            }
            tracing::trace!(?shaders, "host mesh pipeline: made");
            let pipeline_name = label.unwrap_or_else(|| std::sync::Arc::from(format!("{shaders:?}")));
            crate::Graphics::Host::name(&pso, || pipeline_name.to_string());
            let bound = build_stages(&stages, &bindings);
            return (
                Some(HostPipeline {
                    compute: false,
                    mesh: true,
                    pso,
                    root,
                    stages: bound,
                    name: pipeline_name,
                    slots: 0,
                    inputs: Vec::new(),
                    rects: false,
                    state_info: None,
                    state_cache: std::sync::OnceLock::new(),
                    samples: g.samples.Count.max(1),
                    sample_mask: g.sample_mask,
                    quad_stage: quad_stage.is_some(),
                    card_name: std::sync::OnceLock::new(),
                }),
                true,
            );
        }

        let mut rect_gs = if g.topology.0 == RECTANGLES {
            let ps = stages.get(1).map(|&(_, _, _, t)| t);
            cached_rect_list_gs(stages[0].3, ps, shaders)
        } else {
            None
        };
        let (c0, c1) = (code(0), code(1));
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            // SAFETY: borrowed root signature pointer never released by `desc`.
            pRootSignature: unsafe { std::mem::transmute_copy(&root) },
            VS: c0,
            PS: c1,
            GS: rect_gs
                .as_ref()
                .map_or(D3D12_SHADER_BYTECODE::default(), |gs| {
                    D3D12_SHADER_BYTECODE {
                        pShaderBytecode: gs.as_ptr().cast(),
                        BytecodeLength: gs.len(),
                    }
                }),
            BlendState: host_blend(&g.blend, &g.targets),
            SampleMask: sample_mask,
            RasterizerState: g.rasterizer,
            DepthStencilState: g.depth,
            InputLayout: D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: g.inputs.as_ptr(),
                NumElements: g.inputs.len() as u32,
            },
            IBStripCutValue: g.strip_cut,
            PrimitiveTopologyType: match g.topology.0 {
                RECTANGLES | QUADS => D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                _ => g.topology,
            },
            NumRenderTargets: g.targets.NumRenderTargets,
            RTVFormats: g.targets.RTFormats,
            DSVFormat: g.depth_format,
            SampleDesc: g.samples,
            ..Default::default()
        };

        let name_for = |gs: Option<&Arc<[u8]>>| match gs {
            Some(gs) => super::super::Blobs::name(
                "graphics rectangles",
                &root_blob,
                &[code_slice(&c0), code_slice(&c1), &gs[..]],
                &state,
            ),
            None => super::super::Blobs::name(
                "graphics",
                &root_blob,
                &[code_slice(&c0), code_slice(&c1)],
                &state,
            ),
        };
        let make = |desc: &D3D12_GRAPHICS_PIPELINE_STATE_DESC, name: &str| {
            if depth_bounds {
                return graphics_depth_bounds_pipeline(host, &root, desc, g.depth1(), name);
            }
            super::super::Blobs::pipeline(name, "graphics", |cached| {
                create_pso_with_oom_retry(cached.is_some(), || unsafe {
                    host.device.CreateGraphicsPipelineState(&*with_cached(
                        desc,
                        cached,
                        |d, c| d.CachedPSO = c,
                    ))
                })
            })
        };

        tracing::trace!(?shaders, "host pipeline: creating");
        let mut blob_name = name_for(rect_gs.as_ref());
        let mut made = make(&desc, &blob_name);
        if made.is_err() && super::super::Blobs::passed_over() {
            if let Some(pk) = pending_key {
                super::super::Blobs::note_warm_map(pk, &blob_name);
            }
            return (None, true);
        }
        if made.is_err() && rect_gs.is_some() {
            tracing::warn!(
                ?shaders,
                "host pipeline: refused with the rectangle geometry stage, made again without it"
            );
            host.log_messages();
            desc.GS = D3D12_SHADER_BYTECODE::default();
            rect_gs = None;
            blob_name = name_for(None);
            made = make(&desc, &blob_name);
            if made.is_err() && super::super::Blobs::passed_over() {
                if let Some(pk) = pending_key {
                    super::super::Blobs::note_warm_map(pk, &blob_name);
                }
                return (None, true);
            }
        }
        let pso = match made {
            Ok(pso) => pso,
            Err(e) => {
                tracing::warn!(error = %e, ?shaders, "host pipeline: refused");
                if crate::System::DebugMode::is_enabled() {
                    crate::System::DebugMode::log_pso_failure(
                        &format!("{shaders:?}"),
                        &format!("graphics PSO creation failed: {e}"),
                    );
                }
                host.log_messages();
                return (None, false);
            }
        };
        if let Some(pk) = pending_key {
            super::super::Blobs::note_warm_map(pk, &blob_name);
        }
        if preload_drop {
            drop(pso);
            return (None, true);
        }
        tracing::trace!(?shaders, "host pipeline: made");
        let pipeline_name = label.unwrap_or_else(|| std::sync::Arc::from(format!("{shaders:?}")));
        crate::Graphics::Host::name(&pso, || pipeline_name.to_string());
        tracing::trace!(
            ?shaders,
            depth = ?g.depth,
            depth_bounds,
            dsv = g.depth_format.0,
            targets = ?&g.targets.RTFormats[..g.targets.NumRenderTargets.min(8) as usize],
            blend = ?g.blend.RenderTarget[0],
            cull = g.rasterizer.CullMode.0,
            "host pipeline: graphics state"
        );
        let bound = build_stages(&stages, &bindings);
        (
            Some(HostPipeline {
                compute: false,
                mesh: false,
                pso,
                root,
                stages: bound,
                name: pipeline_name,
                slots: g.slots(),
                inputs: g.elements(),
                rects: rect_gs.is_some(),
                samples: g.samples.Count.max(1),
                sample_mask: g.sample_mask,
                quad_stage: quad_stage.is_some(),
                card_name: std::sync::OnceLock::new(),
                state_info: Some(StateSummary {
                    depth: g.depth,
                    rasterizer: g.rasterizer,
                    blend0: g.blend.RenderTarget[0],
                    depth_bounds,
                }),
                state_cache: std::sync::OnceLock::new(),
            }),
            true,
        )
    }
}

#[inline(always)]
pub(in crate::Graphics::Pipelines::Pipeline::Host) fn cached_pso(
    cached: Option<&[u8]>,
) -> D3D12_CACHED_PIPELINE_STATE {
    cached.map_or(D3D12_CACHED_PIPELINE_STATE::default(), |bytes| {
        D3D12_CACHED_PIPELINE_STATE {
            pCachedBlob: bytes.as_ptr().cast(),
            CachedBlobSizeInBytes: bytes.len(),
        }
    })
}

#[inline(always)]
pub(in crate::Graphics::Pipelines::Pipeline::Host) fn with_cached<D>(
    desc: &D,
    cached: Option<&[u8]>,
    set: impl FnOnce(&mut D, D3D12_CACHED_PIPELINE_STATE),
) -> std::mem::ManuallyDrop<D> {
    // SAFETY: plain POD description; `ManuallyDrop` prevents double-dropping borrowed pointers.
    let mut copy = std::mem::ManuallyDrop::new(unsafe { std::ptr::read(desc) });
    set(&mut copy, cached_pso(cached));
    copy
}

#[repr(C, align(8))]
pub(in crate::Graphics::Pipelines::Pipeline::Host) struct Sub<T>(
    pub(in crate::Graphics::Pipelines::Pipeline::Host) D3D12_PIPELINE_STATE_SUBOBJECT_TYPE,
    pub(in crate::Graphics::Pipelines::Pipeline::Host) T,
);

pub(in crate::Graphics::Pipelines::Pipeline::Host) fn stream_pipeline<S>(
    host: &crate::Graphics::Host::Host,
    stream: &mut S,
    name: &str,
    kind: &str,
) -> windows::core::Result<ID3D12PipelineState> {
    #[repr(C)]
    struct Cached<S> {
        stream: std::mem::ManuallyDrop<S>,
        cached: Sub<D3D12_CACHED_PIPELINE_STATE>,
    }
    let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
        SizeInBytes: size_of::<S>(),
        pPipelineStateSubobjectStream: std::ptr::from_mut(stream).cast(),
    };
    let device = host
        .device2()
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_NOINTERFACE))?;
    super::super::Blobs::pipeline(name, kind, |cached| {
        create_pso_with_oom_retry(cached.is_some(), || match cached {
            // SAFETY: stream holds valid subobjects pointing at live data.
            None => unsafe { device.CreatePipelineState(&desc) },
            Some(_) => {
                let mut with = Cached {
                    // SAFETY: plain POD subobjects; `ManuallyDrop` avoids double-drop.
                    stream: std::mem::ManuallyDrop::new(unsafe { std::ptr::read(&*stream) }),
                    cached: Sub(
                        D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_CACHED_PSO,
                        cached_pso(cached),
                    ),
                };
                let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
                    SizeInBytes: size_of::<Cached<S>>(),
                    pPipelineStateSubobjectStream: std::ptr::from_mut(&mut with).cast(),
                };
                // SAFETY: `with` and `cached` outlive `CreatePipelineState`.
                unsafe { device.CreatePipelineState(&desc) }
            }
        })
    })
}

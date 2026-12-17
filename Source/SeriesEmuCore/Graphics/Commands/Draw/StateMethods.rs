use super::*;

static INDIRECT_DROP_SAID: std::sync::Once = std::sync::Once::new();

#[cold]
#[inline(never)]
fn log_indexed_rects_dropped() {
    once!("rectangles: indexed ones not drawn");
}

#[cold]
#[inline(never)]
fn log_indirect_rects_fallback() {
    once!("rectangles: indirect ones without vertex inputs drawn as their first triangle");
}

#[cold]
#[inline(never)]
fn log_indirect_sky_miss_dropped() {
    once!("reflections: indirect CS_RayMiss for opaque surfaces left out");
}

#[cold]
#[inline(never)]
fn log_indirect_drop(reason: &str) {
    INDIRECT_DROP_SAID.call_once(|| {
        tracing::warn!(reason, "indirect execution: dropped, and why (said once)");
    });
}

#[cold]
#[inline(never)]
fn log_indirect_mismatch<T: std::fmt::Display>(compute: bool, mesh: bool, topology: T) {
    INDIRECT_DROP_SAID.call_once(|| {
        tracing::warn!(
            reason = %format_args!("pipeline mismatch (compute {compute}, mesh {mesh}, topology {topology})"),
            "indirect execution: dropped, and why (said once)"
        );
    });
}

impl State {
    #[inline]
    pub(crate) fn draw_indexed(
        &mut self,
        list: &HostList,
        indices: u32,
        instances: u32,
        first: u32,
        base: i32,
        first_instance: u32,
    ) {
        if self.masked_out() {
            return;
        }

        let lost = self.topology == RECTANGLES && !self.completes_rects();
        if lost {
            log_indexed_rects_dropped();
        }
        if crate::Graphics::Hudless::wanted() {
            self.before_shown_target(list, false);
        }
        if !lost && self.prepare(list, true) {
            list.note_program(|| self.program_text("indexed"));
            // SAFETY: command list is open and pipeline/bindings are prepared.
            unsafe {
                list.list
                    .DrawIndexedInstanced(indices, instances, first, base, first_instance);
                crate::System::DebugMode::record_draw();
            }
            DRAWN.fetch_add(1, Ordering::Relaxed);
            self.queried(list, true);
        } else {
            self.queried(list, false);
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl State {
    pub(crate) fn execute_indirect(
        &mut self,
        list: &HostList,
        (kind, stride, max): (u32, u32, u32),
        arguments: u64,
        count: Option<u64>,
    ) -> bool {
        const DRAW: u32 = 0;
        const INDEXED: u32 = 1;
        const DISPATCH: u32 = 2;
        const MESH: u32 = 10;

        let pipeline = self.pipeline as This;
        if crate::Graphics::Pipeline::is_skipped(pipeline)
            || crate::Graphics::Pipeline::is_builder(pipeline)
        {
            return false;
        }
        if kind != DISPATCH && self.masked_out() {
            return true;
        }

        let Some(p) = crate::Graphics::Pipeline::host_pipeline(pipeline) else {
            return false;
        };

        let made_rects = !p.rects
            && kind == DRAW
            && self.topology == RECTANGLES
            && !p.inputs.iter().any(|e| !e.per_instance);
        if made_rects {
            log_indirect_rects_fallback();
        }

        let matches_kind = match kind {
            DRAW | INDEXED => {
                (self.topology != RECTANGLES || made_rects || p.rects) && !p.compute && !p.mesh
            }
            MESH => !p.compute && p.mesh,
            DISPATCH => p.compute,
            _ => false,
        };
        if !matches_kind {
            if !INDIRECT_DROP_SAID.is_completed() {
                log_indirect_mismatch(p.compute, p.mesh, self.topology);
            }
            return false;
        }

        if kind == DISPATCH {
            if self.rt_shadow_left_out(p) {
                DROPPED.fetch_add(1, Ordering::Relaxed);
                return false;
            }
            if self.sky_miss_left_out(p) {
                if self.seed_left_out_miss(list, p) || self.fast_clear_left_out_miss(list, p) {
                    return true;
                }
                log_indirect_sky_miss_dropped();
                return false;
            }
        }

        let len = u64::from(stride) * u64::from(max.max(1));
        let Some(args) = self.memo.find(arguments, len, Asker::Indirect) else {
            log_indirect_drop("arguments outside title buffers");
            return false;
        };
        let counter = match count {
            Some(at) => match self.memo.find(at, 4, Asker::Indirect) {
                Some(s) => Some((s, at)),
                None => {
                    log_indirect_drop("count outside title buffers");
                    return false;
                }
            },
            None => None,
        };

        let Some(sig_idx) = ensure_host_signature(kind, stride) else {
            log_indirect_drop("no host signature");
            return false;
        };

        let offset = args.offset(arguments);
        let split_base = if kind == DISPATCH && max == 1 && count.is_none() {
            group_base(p).filter(|_| {
                p.stages
                    .first()
                    .and_then(|stage| crate::Graphics::Indirect::bounded(stage.shader.hash.as_str()))
                    .is_none()
                    && ensure_host_signature(DISPATCH, crate::Graphics::Indirect::PART_BYTES as u32)
                        .is_some()
            })
        } else {
            None
        };

        args.refresh(list, arguments, len, Ask::sized(Who::Indirect, len));
        if let Some((s, at)) = &counter {
            s.refresh(list, *at, 4, Ask::sized(Who::Indirect, 4));
        }

        let split_exec = if let Some((param, dword)) = split_base {
            let Some((bounded, split_at)) =
                crate::Graphics::Indirect::bound_split(list, (&args.buffer, offset))
            else {
                log_indirect_drop("not bounded (no clamp, or arguments not 4-byte aligned)");
                return false;
            };
            self.host_pipeline = 0;
            self.host_roots[1] = 0;
            Some((param, dword, bounded, split_at))
        } else {
            None
        };

        let ran = match kind {
            DRAW | INDEXED => self.prepare(list, kind == INDEXED),
            MESH => self.prepare_for(list, false, true),
            DISPATCH => self.bind(list, p, true),
            _ => false,
        };
        if !ran {
            log_indirect_drop("prepare failed");
            return false;
        }

        list.note_program(|| self.program_text("indirect"));

        if let Some((param, dword, bounded, at)) = &split_exec {
            let param = *param;
            let dword = *dword;
            let at = *at;
            with_tls_signature(
                DISPATCH,
                crate::Graphics::Indirect::PART_BYTES as u32,
                |signature| {
                    // SAFETY: command list is open and compute state/signature are valid.
                    unsafe {
                        for part in 0..crate::Graphics::Indirect::SPLIT {
                            list.list.SetComputeRoot32BitConstant(
                                param,
                                part * crate::Graphics::Indirect::PART,
                                dword,
                            );
                            let part_at =
                                at + u64::from(part) * crate::Graphics::Indirect::PART_BYTES;
                            list.list
                                .ExecuteIndirect(signature, 1, bounded, part_at, None, 0);
                        }
                        list.list.SetComputeRoot32BitConstant(param, 0, dword);
                    }
                },
            );
            self.sent.forget(true, param);
        } else {
            let (count_buf, count_off) = match &counter {
                Some((s, at)) => (Some(&s.buffer), s.offset(*at)),
                None => (None, 0),
            };
            with_tls_signature_at(sig_idx, |signature| {
                // SAFETY: command list is open and argument/count buffers are refreshed.
                unsafe {
                    list.list.ExecuteIndirect(
                        signature,
                        max,
                        &args.buffer,
                        offset,
                        count_buf,
                        count_off,
                    );
                }
            });
        }

        if kind == DISPATCH {
            DISPATCHED.fetch_add(1, Ordering::Relaxed);
            if !crate::ShaderIr::Emit::hw_rt()
                && let Some(role @ crate::Graphics::Ambient::Role::Miss) = p
                    .stages
                    .first()
                    .and_then(|s| crate::Graphics::Ambient::role_by_hash(&s.shader.hash))
                && !self.maybe_fast_clamp_miss(list, p)
                && crate::Graphics::Ambient::on()
                && self.ambient_with(list, p, role, false)
            {
                self.host_pipeline = 0;
                self.host_roots[1] = 0;
                self.sent.begin(true);
            }
        } else {
            DRAWN.fetch_add(1, Ordering::Relaxed);
        }
        true
    }
}

#[cold]
#[inline(never)]
fn log_missing_thread_group(name: &str) {
    once!(
        pipeline = %name,
        "dispatch: counted in threads, of a program without a thread-group size; the counts are dispatched as \
         groups"
    );
}

#[inline]
pub(in crate::Graphics::Commands::Draw) fn groups_of(
    p: &HostPipeline,
    threads: [u32; 3],
) -> [u32; 3] {
    let Some(stage) = p.stages.first() else {
        return threads;
    };
    let Some(group) = stage.meta().threads else {
        log_missing_thread_group(&p.name);
        return threads;
    };
    if group[0] == 0 || group[1] == 0 || group[2] == 0 {
        log_missing_thread_group(&p.name);
        return threads;
    }
    [
        threads[0].div_ceil(group[0]),
        threads[1].div_ceil(group[1]),
        threads[2].div_ceil(group[2]),
    ]
}

#[inline]
pub(in crate::Graphics::Commands::Draw) fn group_base(
    p: &crate::Graphics::Pipeline::Host::HostPipeline,
) -> Option<(u32, u32)> {
    if !p.compute {
        return None;
    }
    let stage = p.stages.first()?;
    let (param, _) = stage.user_data?;
    let base = RootType::Other(crate::ShaderIr::Emit::USER_GROUP_BASE);
    let word = stage
        .translated()
        .host
        .user_data
        .iter()
        .find(|u| u.root == base)?;
    Some((param, word.index))
}

thread_local! {
    static TLS_SIGNATURES: std::cell::RefCell<Vec<(u64, ID3D12CommandSignature)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[inline(always)]
fn sig_key(kind: u32, stride: u32) -> u64 {
    (u64::from(kind) << 32) | u64::from(stride)
}

#[inline]
fn ensure_host_signature(kind: u32, stride: u32) -> Option<usize> {
    let key = sig_key(kind, stride);
    if let Some(idx) = TLS_SIGNATURES.with_borrow(|cache| cache.iter().position(|&(k, _)| k == key))
    {
        return Some(idx);
    }
    populate_tls_signature(kind, stride, key)
}

#[cold]
#[inline(never)]
fn populate_tls_signature(kind: u32, stride: u32, key: u64) -> Option<usize> {
    let signature = host_signature_made(kind, stride)?;
    Some(TLS_SIGNATURES.with_borrow_mut(|cache| {
        if let Some(idx) = cache.iter().position(|&(k, _)| k == key) {
            return idx;
        }
        let idx = cache.len();
        cache.push((key, signature));
        idx
    }))
}

#[inline]
fn with_tls_signature_at<R>(idx: usize, f: impl FnOnce(&ID3D12CommandSignature) -> R) -> R {
    TLS_SIGNATURES.with_borrow(|cache| f(&cache[idx].1))
}

#[inline]
fn with_tls_signature<R>(
    kind: u32,
    stride: u32,
    f: impl FnOnce(&ID3D12CommandSignature) -> R,
) -> R {
    let key = sig_key(kind, stride);
    TLS_SIGNATURES.with_borrow(|cache| {
        let (_, signature) = cache
            .iter()
            .find(|&&(k, _)| k == key)
            .expect("command signature populated by ensure_host_signature");
        f(signature)
    })
}



pub(in crate::Graphics::Commands::Draw) fn host_signature_made(
    kind: u32,
    stride: u32,
) -> Option<ID3D12CommandSignature> {
    static MADE: std::sync::Mutex<Vec<(u64, ID3D12CommandSignature)>> =
        std::sync::Mutex::new(Vec::new());
    let key = sig_key(kind, stride);
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, sig)) = made.iter().find(|&&(k, _)| k == key) {
        return Some(sig.clone());
    }
    let argument = D3D12_INDIRECT_ARGUMENT_DESC {
        Type: D3D12_INDIRECT_ARGUMENT_TYPE(kind as i32),
        ..Default::default()
    };
    let desc = D3D12_COMMAND_SIGNATURE_DESC {
        ByteStride: stride,
        NumArgumentDescs: 1,
        pArgumentDescs: &argument,
        NodeMask: 0,
    };
    let mut signature: Option<ID3D12CommandSignature> = None;
    // SAFETY: single-argument indirect signature description without root parameters.
    let result = unsafe {
        crate::Graphics::Host::host()?.device.CreateCommandSignature(
            &desc,
            None::<&ID3D12RootSignature>,
            &mut signature,
        )
    };
    if let Err(e) = result {
        once!(error = %e, kind, stride, "host command signature: refused");
        return None;
    }
    let signature = signature?;
    made.push((key, signature.clone()));
    Some(signature)
}

pub(in crate::Graphics::Commands::Draw) fn half_twins_into(
    heap: &crate::Graphics::Descriptor::Heap,
    live: &crate::Graphics::Descriptor::Stage::Live,
    table: u64,
    halves: &[u32],
    twins: &mut Vec<(u32, View, View)>,
) {
    if halves.is_empty() {
        return;
    }
    let mut last_k = u32::MAX;
    for &dword in halves {
        let k = dword >> 3;
        if k == last_k || twins.iter().any(|w| w.0 == k) {
            continue;
        }
        last_k = k;

        let handle = table + (u64::from(k) << 5);
        if heap.index(handle).is_none() {
            continue;
        }

        if let Some(r) = crate::Graphics::Descriptor::staged_record(handle)
            && let Some(taken) = crate::Graphics::Descriptor::Stage::find(&r, live)
        {
            let view_ref = taken.view();
            if let Some(twin) = crate::Graphics::Halves::looked(Some(view_ref)) {
                twins.push((k, view_ref.clone(), twin));
            }
        } else if let Some(view) = crate::Graphics::Descriptor::view(handle)
            && let Some(twin) = crate::Graphics::Halves::looked(Some(&view))
        {
            twins.push((k, view, twin));
        }
    }
}

#[inline(always)]
pub(in crate::Graphics::Commands::Draw) fn entry_kind(entry: u32) -> ResourceType {
    match (entry >> crate::Graphics::TableFill::CLASS_SHIFT) & 3 {
        crate::Graphics::TableFill::SRV => ResourceType::Srv,
        crate::Graphics::TableFill::UAV => ResourceType::Uav,
        _ => ResourceType::Cbv,
    }
}

#[inline]
pub(in crate::Graphics::Commands::Draw) fn bytes_word(
    list: &HostList,
    host: &crate::Graphics::Descriptor::Host::HostHeap,
    _handle: u64,
    record: Option<crate::Graphics::Descriptor::Record>,
) -> Option<u32> {
    let record = record?;
    let (at, len) = crate::Graphics::Descriptor::Stage::carried_bytes(&record)?;
    let len64 = u64::from(len);
    let units = host.heap_view(at, len)?;
    let copy = crate::Graphics::HeapFeed::copy_holding(at, len64)?;
    copy.refresh(list, at, len64, Ask::sized(Who::TableSrv, len64));
    Some(crate::ShaderIr::Emit::BYTES_IN_HEAP | units)
}

#[inline(always)]
pub(in crate::Graphics::Commands::Draw) fn walked(entry: u32, found: &Entry) -> u32 {
    let clear_mask = !((3 << OWN_SHIFT) | OWED | (3 << LASTS_SHIFT));
    (entry & clear_mask)
        | ((found.own as u32) << OWN_SHIFT)
        | if found.owed { OWED } else { 0 }
        | ((found.lasts as u32) << LASTS_SHIFT)
}

impl Built {
    pub(in crate::Graphics::Commands::Draw) fn owe(&mut self) {
        let words_needed = self.words.len().div_ceil(64);
        if self.owing.len() == words_needed {
            self.owing.fill(0);
        } else {
            self.owing.truncate(words_needed);
            self.owing.fill(0);
            self.owing.resize(words_needed, 0);
        }
        let owing = self.owing.as_mut_slice();
        let mut owed = 0;
        for &e in &self.entries {
            if (e & OWED) != 0 {
                let k = (e & crate::Graphics::TableFill::INDEX) as usize;
                owing[k >> 6] |= 1 << (k & 63);
                owed += 1;
            }
        }
        self.owed = owed;
    }

    #[inline(always)]
    pub(in crate::Graphics::Commands::Draw) fn owes(&self, k: u32) -> bool {
        self.owing
            .get((k as usize) >> 6)
            .is_some_and(|&word| (word & (1 << (k & 63))) != 0)
    }
}

#[inline(always)]
pub(in crate::Graphics::Commands::Draw) fn lasts_of(steady: Option<Steady>) -> Lasts {
    steady.map_or(Lasts::Counts, Steady::lasts)
}

#[inline]
pub(in crate::Graphics::Commands::Draw) fn depth_state(
    texture: &ID3D12Resource,
    desc: Option<&D3D12_DEPTH_STENCIL_VIEW_DESC>,
) -> u32 {
    const ONE_PLANE_D16: i32 = 55;
    const ONE_PLANE_D32: i32 = 40;

    let Some(desc) = desc else {
        return DEPTH_WRITE;
    };
    let flags = desc.Flags.0;
    let ro_depth = D3D12_DSV_FLAG_READ_ONLY_DEPTH.0;
    if (flags & ro_depth) != ro_depth {
        return DEPTH_WRITE;
    }
    let ro_stencil = D3D12_DSV_FLAG_READ_ONLY_STENCIL.0;
    if (flags & ro_stencil) == ro_stencil {
        return DEPTH_READ;
    }

    let format = if desc.Format.0 == 0 {
        // SAFETY: live D3D12 texture; typeless/default DSV inherits the resource format.
        unsafe { texture.GetDesc() }.Format.0
    } else {
        desc.Format.0
    };
    if format == ONE_PLANE_D16 || format == ONE_PLANE_D32 {
        DEPTH_READ
    } else {
        DEPTH_WRITE
    }
}
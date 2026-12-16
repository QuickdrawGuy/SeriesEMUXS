use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn wait_lasting(p: &Arc<Pending>, frame: u64) {
    let _zone = crate::Profiling::zone!("pipeline: wait past the frame's budget");

    struct Spent {
        frame: u64,
        frame_spent: Duration,
        bank: Option<(Duration, Instant)>,
    }
    static SPENT: Mutex<Spent> = Mutex::new(Spent {
        frame: u64::MAX,
        frame_spent: Duration::ZERO,
        bank: None,
    });
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame != frame {
            (spent.frame, spent.frame_spent) = (frame, Duration::ZERO);
        }
        let now = Instant::now();
        let (banked, at) = spent.bank.unwrap_or((LASTING_BANK, now));
        let room = (banked + now.duration_since(at) / 4).min(LASTING_BANK);
        spent.bank = Some((room, now));
        let left = LASTING_FRAME.saturating_sub(spent.frame_spent).min(room);
        spent.frame_spent += left;
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = banked.saturating_sub(left);
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    if !p.computes() && claim(p) {
        make_here(p);
    } else {
        bump(p);
        until_made(p, left);
    }
    let waited = started.elapsed().min(left);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame == frame {
            spent.frame_spent = spent.frame_spent.saturating_sub(left - waited);
        }
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = (*banked + (left - waited)).min(LASTING_BANK);
        }
    }
    let kept = p.made.get().is_some();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::debug!(
            frame,
            ms = waited.as_millis() as u64,
            kept,
            "pipeline: a draw or dispatch whose loss would last waited for it past the frame's budget (the first)"
        );
    });
    KEPT[usize::from(!kept)].fetch_add(1, Ordering::Relaxed);
    KEPT_MS.fetch_add(waited.as_millis() as u64, Ordering::Relaxed);
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static KEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Pipelines::Pipeline::Make) static KEPT_MS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn until_made(p: &Pending, left: Duration) {
    let started = Instant::now();
    let _waiter = DoneWaiterGuard::enter();
    let (lock, done) = &DONE;
    let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
    while p.made.get().is_none() && !p.dropped_while_compiled() {
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() {
            break;
        }
        held = done
            .wait_timeout(held, rest)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn quad_key(key: &str) -> String {
    blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned()
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static SHARED: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

pub(crate) fn shared(p: Pending) -> Arc<Pending> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    shared
        .get_or_insert_with(HashMap::new)
        .entry(p.key.clone())
        .or_insert_with(|| Arc::new(p))
        .clone()
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn queue(p: &Arc<Pending>) {
    if p.warmed.load(Ordering::Relaxed) {
        return;
    }
    if super::super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty() {
        start(p, QUEUED);
    }
}

pub(crate) fn created(p: Pending) -> Arc<Pending> {
    static LISTED: std::sync::Once = std::sync::Once::new();
    LISTED.call_once(listed);
    CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
    let p = shared(p);
    if !two_tier() || p.is_tier1() {
        queue(&p);
    } else if p.made.get().is_none() && super::super::Blobs::warm_map_hit(p.key()) {
        p.warmed.store(true, Ordering::Release);
    }
    p
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) const LPT_GROUP_CHUNK_MAX: usize = 16;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(in crate::Graphics::Pipelines::Pipeline::Make) struct ShaderTupleKey {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) quad: bool,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) stages: Vec<(&'static str, String)>,
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn shader_tuple_key(p: &Pending) -> ShaderTupleKey {
    let mut stages: Vec<(&'static str, String)> = p
        .shaders
        .iter()
        .map(|s| (s.stage, s.hash.clone()))
        .collect();
    stages.sort_unstable();
    ShaderTupleKey {
        quad: p.base.is_some(),
        stages,
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn shader_weight(s: &Shader, quad: bool) -> usize {
    let translated = if quad && s.stage == "pixel" {
        s.quad.get().and_then(Option::as_ref)
    } else {
        s.translated.get().and_then(Option::as_ref)
    };
    translated.map_or_else(|| s.container_len(), |t| t.host.dxil.len())
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn pipeline_weight(p: &Pending) -> usize {
    let quad = p.base.is_some();
    p.shaders.iter().map(|s| shader_weight(s, quad)).sum()
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn pretranslate_worker_count(workers: usize, logical: usize) -> usize {
    workers.min((logical / 2).max(2)).clamp(1, 32)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn pretranslate_unique_shaders(
    items: &[Arc<Pending>],
    workers: usize,
    skip: impl Fn(&Pending) -> bool,
) -> usize {
    let mut seen: HashSet<(usize, bool)> = HashSet::new();
    let mut unique: Vec<(Arc<Shader>, bool)> = Vec::new();
    for p in items {
        if skip(p) {
            continue;
        }
        let is_quad_variant = p.base.is_some();
        for s in &p.shaders {
            let quad = is_quad_variant && s.stage == "pixel";
            let already = if quad {
                s.quad.get().is_some()
            } else {
                s.translated.get().is_some()
            };
            if already {
                continue;
            }
            if seen.insert((Arc::as_ptr(s) as usize, quad)) {
                unique.push((s.clone(), quad));
            }
        }
    }
    let count = unique.len();
    if count == 0 {
        return 0;
    }
    unique.sort_unstable_by(|(a, aq), (b, bq)| {
        b.container_len()
            .cmp(&a.container_len())
            .then_with(|| aq.cmp(bq))
    });
    let threads = workers.clamp(1, 32).min(count);
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for idx in 0..threads {
            let _ = std::thread::Builder::new()
                .name(format!("SeriesEmu-pretranslate-{idx}"))
                .stack_size(8 << 20)
                .spawn_scoped(s, || {
                crate::System::Threads::hint_background();
                set_current_thread_priority(-1);
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((shader, quad)) = unique.get(i) else {
                        break;
                    };
                    if *quad {
                        if shader.quad.get().is_none() {
                            let _ = shader.quad_translated();
                        }
                    } else if shader.translated.get().is_none() {
                        let _ = shader.translated();
                    }
                }
            });
        }
    });
    count
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn build_grouped_lpt_chunks(items: Vec<Arc<Pending>>, max_inline: usize) -> Vec<Vec<Arc<Pending>>> {
    let max_inline = max_inline.max(1);
    let mut groups: HashMap<ShaderTupleKey, Vec<Arc<Pending>>> = HashMap::new();
    for p in items {
        groups.entry(shader_tuple_key(&p)).or_default().push(p);
    }
    let mut ranked: Vec<(bool, usize, usize, String, Vec<Arc<Pending>>)> = groups
        .into_values()
        .map(|g| {
            let rep = &g[0];
            let is_compute = rep.computes();
            let weight = pipeline_weight(rep);
            let len = g.len();
            let tie = rep.key.clone();
            (is_compute, weight, len, tie, g)
        })
        .collect();
    ranked.sort_unstable_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.3.cmp(&b.3))
    });

    let mut chunks: Vec<Vec<Arc<Pending>>> = Vec::with_capacity(ranked.len());
    let mut overflow: Vec<Vec<Arc<Pending>>> = Vec::new();
    for (_, _, _, _, mut g) in ranked {
        if g.len() <= max_inline {
            chunks.push(g);
        } else {
            let rest = g.split_off(max_inline);
            chunks.push(g);
            for p in rest {
                overflow.push(vec![p]);
            }
        }
    }
    chunks.extend(overflow);
    chunks
}

#[cfg(test)]
pub(in crate::Graphics::Pipelines::Pipeline::Make) fn parse_tier2_trickle(raw: Option<&str>) -> bool {
    matches!(
        raw.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "on")
    )
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn tier2_trickle_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        // On: the tier-2 pipelines then translate in the background instead of
        // at their first draw.
        let on = true;
        tracing::info!(
            on,
            "pipelines: background Tier-2 trickle compiler"
        );
        on
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) const TRICKLE_MIN_AVAIL_PHYS: u64 = 3 << 30;

pub(in crate::Graphics::Pipelines::Pipeline::Make) const TRICKLE_MIN_AVAIL_COMMIT: u64 = 4 << 30;

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn trickle_should_pause(
    in_wait: u64,
    has_requested: bool,
    hold_or_phases: bool,
    waiting_tier1: u64,
    mem_status: Option<(u64, u64, u64)>,
) -> bool {
    if in_wait > 0 || has_requested || hold_or_phases || waiting_tier1 > 0 {
        return true;
    }
    if let Some((_, avail_phys, avail_commit)) = mem_status
        && (avail_phys < TRICKLE_MIN_AVAIL_PHYS || avail_commit < TRICKLE_MIN_AVAIL_COMMIT)
    {
        return true;
    }
    false
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn trickle_yield_duration(total_phys: Option<u64>, logical_cores: usize) -> Duration {
    let low_ram = total_phys.is_some_and(|total| total > 0 && total < (20 << 30));
    if low_ram || logical_cores <= 8 {
        Duration::from_millis(100)
    } else {
        Duration::from_millis(60)
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn queue_has_requested() -> bool {
    let queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    queue
        .requested
        .iter()
        .any(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) struct TrickleItem {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) key: String,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) body_offset: u64,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) body_len: u32,
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) struct TricklePlan {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) items: Vec<TrickleItem>,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) shader_index: super::super::Created::ShaderDiskIndex,
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static TIER2_TRICKLE_PLAN: Mutex<Option<TricklePlan>> = Mutex::new(None);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static PHASES_DONE: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static TRICKLE_STARTED: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn maybe_start_tier2_trickle() {
    if !two_tier() || !tier2_trickle_enabled() {
        return;
    }
    if HOLD.load(Ordering::Acquire)
        || AT_PHASES.load(Ordering::Acquire)
        || !PHASES_DONE.load(Ordering::Acquire)
        || !LISTED_QUEUED.load(Ordering::Acquire)
    {
        return;
    }
    let plan = {
        let mut guard = TIER2_TRICKLE_PLAN.lock().unwrap_or_else(|e| e.into_inner());
        guard.take()
    };
    let Some(plan) = plan else {
        return;
    };
    if plan.items.is_empty() || plan.shader_index.is_empty() {
        return;
    }
    if TRICKLE_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let total = plan.items.len();
    let spawned = std::thread::Builder::new()
        .name("SeriesEmu-pipelines-trickle".into())
        .stack_size(8 << 20)
        .spawn(move || {
            crate::System::Threads::hint_background();
            set_current_thread_priority(-2);
            let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
            let total_phys = host_memory_status().map(|(total, _, _)| total);
            let yield_dur = trickle_yield_duration(total_phys, logical);
            let began = Instant::now();

            let Some(mut pipelines_file) = super::super::Created::open_pipelines_file() else {
                tracing::debug!(
                    "pipelines: tier-2 trickle skipped (could not open created-pipelines.bin)"
                );
                return;
            };
            let mut shaders_file: Option<std::fs::File> = None;

            tracing::info!(
                candidates = total,
                yield_ms = yield_dur.as_millis() as u64,
                "pipelines: background Tier-2 trickle compiler started (BELOW_NORMAL)"
            );

            let mut compiled_or_loaded = 0u64;
            let mut skipped_warm = 0u64;
            let mut skipped_other = 0u64;
            let mut failed = 0u64;

            for item in plan.items {
                if super::super::Blobs::warm_map_hit(&item.key) {
                    skipped_warm += 1;
                    continue;
                }

                while trickle_should_pause(
                    IN_WAIT.load(Ordering::Relaxed),
                    queue_has_requested(),
                    HOLD.load(Ordering::Relaxed) || AT_PHASES.load(Ordering::Relaxed),
                    WAITING.load(Ordering::Relaxed),
                    host_memory_status(),
                ) {
                    std::thread::sleep(Duration::from_millis(100));
                }

                if super::super::Blobs::warm_map_hit(&item.key) {
                    skipped_warm += 1;
                    continue;
                }

                let Some(listed_rec) = super::super::Created::read_listed_at(
                    &mut pipelines_file,
                    item.body_offset,
                    item.body_len,
                ) else {
                    skipped_other += 1;
                    continue;
                };
                let Some(graphics) = listed_rec.graphics() else {
                    skipped_other += 1;
                    continue;
                };
                let shaders: Option<Vec<Arc<Shader>>> = listed_rec
                    .shaders
                    .iter()
                    .map(|(stage, hash)| {
                        plan.shader_index
                            .resolve_lazy(&mut shaders_file, stage, hash)
                    })
                    .collect();
                let Some(shaders) = shaders else {
                    skipped_other += 1;
                    continue;
                };
                if shaders.is_empty()
                    || left_out(&shaders).is_some()
                    || super::super::skipped_shader(&shaders).is_some()
                {
                    skipped_other += 1;
                    continue;
                }

                let (ok, passed) = super::super::Blobs::unless_on_disk(true, || {
                    HostPipeline::preload_one(&shaders, Some(graphics.as_ref()), false, &item.key)
                });
                if passed {
                    skipped_warm += 1;
                } else if ok {
                    compiled_or_loaded += 1;
                } else {
                    failed += 1;
                }
                drop(graphics);
                drop(shaders);
                drop(listed_rec);

                std::thread::sleep(yield_dur);
            }

            tracing::info!(
                candidates = total,
                compiled_or_loaded,
                skipped_warm,
                skipped_other,
                failed,
                s = format_args!("{:.1}", began.elapsed().as_secs_f64()),
                "pipelines: background Tier-2 trickle compiler finished"
            );
        });
    if let Err(e) = spawned {
        TRICKLE_STARTED.store(false, Ordering::Release);
        tracing::warn!(error = %e, "pipelines: failed to start Tier-2 trickle thread");
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn listed_is_tier1(item: &super::super::Created::Listed, has_graphics: bool, key: &str) -> bool {
    if matches!(item.shaders.as_slice(), [(stage, _)] if *stage == "compute") {
        return true;
    }
    if has_graphics && is_early_key(key) {
        return true;
    }
    item.shaders
        .iter()
        .any(|(_, hash)| crate::Graphics::Draw::is_bake_shader_hash(hash.as_str()))
}

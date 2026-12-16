use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn listed() {
    HOLD.store(true, Ordering::Relaxed);
    super::super::Blobs::set_preload_priority(true);
    let spawned = std::thread::Builder::new()
        .name("SeriesEmu-pipelines-listed".into())
        .stack_size(8 << 20)
        .spawn(|| {
            crate::System::Threads::hint_background();
            let began = Instant::now();
            let (list, whole) = super::super::Created::list_with_whole();
            let with_variant = super::super::Created::quads();
            super::super::Created::cache_scanned_quads(&with_variant);
            let use_two_tier = two_tier();
            let collect_trickle = use_two_tier && tier2_trickle_enabled();

            let _ = early_keys();
            if collect_trickle {
                let _ = super::super::Blobs::warm_map_hit("00000000000000000000000000000000");
            }

            let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
            let scan_threads = pretranslate_worker_count(worker_count(), logical);

            struct Tier1Candidate {
                list_idx: usize,
                key: String,
                keep_base: bool,
                has_quad: bool,
            }

            let mut all_keys: HashSet<[u8; 16]> = HashSet::with_capacity(list.len());
            let mut tier1_candidates: Vec<Tier1Candidate> = Vec::new();
            let mut raw_tier2: Vec<(usize, TrickleItem)> = Vec::new();

            if !list.is_empty() {
                let threads = scan_threads.min(list.len()).max(1);
                let chunk_size = list.len().div_ceil(threads);
                let results: Vec<(
                    Vec<[u8; 16]>,
                    Vec<Tier1Candidate>,
                    Vec<(usize, TrickleItem)>,
                )> = std::thread::scope(|s| {
                    let mut handles = Vec::with_capacity(threads);
                    let mut offset = 0usize;
                    while offset < list.len() {
                        let end = (offset + chunk_size).min(list.len());
                        let slice = &list[offset..end];
                        let base_idx = offset;
                        let with_variant = &with_variant;
                        handles.push(s.spawn(move || {
                            crate::System::Threads::hint_background();
                            set_current_thread_priority(-1);
                            let mut local_keys = Vec::with_capacity(slice.len());
                            let mut local_tier1 = Vec::new();
                            let mut local_tier2 = Vec::new();
                            for (rel_idx, item) in slice.iter().enumerate() {
                                let idx = base_idx + rel_idx;
                                let graphics = item.graphics();
                                let has_graphics = graphics.is_some();
                                let key = key_of(
                                    item.shaders.iter().map(|(st, h)| (*st, h.as_str())),
                                    graphics.as_deref(),
                                );
                                drop(graphics);
                                if let Some(k16) = super::super::Created::parse_hex16(&key) {
                                    local_keys.push(k16);
                                }
                                let has_quad = has_graphics && with_variant.contains(&key);
                                let is_tier1 = listed_is_tier1(item, has_graphics, &key);
                                let keep_base = !use_two_tier || is_tier1;
                                if keep_base || has_quad {
                                    local_tier1.push(Tier1Candidate {
                                        list_idx: idx,
                                        key: key.clone(),
                                        keep_base,
                                        has_quad,
                                    });
                                }
                                if collect_trickle
                                    && !keep_base
                                    && has_graphics
                                    && !item.shaders.is_empty()
                                    && !super::super::Blobs::warm_map_hit(&key)
                                {
                                    local_tier2.push((
                                        idx,
                                        TrickleItem {
                                            key,
                                            body_offset: item.body_offset,
                                            body_len: item.body_len,
                                        },
                                    ));
                                }
                            }
                            (local_keys, local_tier1, local_tier2)
                        }));
                        offset = end;
                    }
                    handles
                        .into_iter()
                        .map(|h| h.join().unwrap_or_default())
                        .collect()
                });
                for (lk, lt1, lt2) in results {
                    all_keys.extend(lk);
                    tier1_candidates.extend(lt1);
                    raw_tier2.extend(lt2);
                }
            }

            super::super::Created::cache_scanned_pipeline_keys(all_keys, whole);

            let mut raw_selected: Vec<(Arc<Pending>, bool)> =
                Vec::with_capacity(tier1_candidates.len());
            let mut without_shader = 0u64;
            let mut tier2_items: Vec<TrickleItem> = Vec::new();
            let tier2_shader_index = if !list.is_empty() {
                let bytes = super::super::Created::container_bytes();
                let mut stored = super::super::Created::ListedShaders::new_and_cache_disk(&bytes);

                for cand in tier1_candidates {
                    let item = &list[cand.list_idx];
                    let shaders: Option<Vec<Arc<Shader>>> = item
                        .shaders
                        .iter()
                        .map(|(stage, hash)| stored.resolve(stage, hash))
                        .collect();
                    let Some(shaders) = shaders else {
                        without_shader += 1;
                        continue;
                    };
                    let arc = Arc::new(Pending::new_with_key(shaders, item.graphics(), cand.key));
                    if cand.keep_base {
                        raw_selected.push((arc.clone(), false));
                    }
                    if cand.has_quad {
                        raw_selected.push((Arc::new(Pending::quad_of(&arc)), true));
                    }
                }

                if collect_trickle && !raw_tier2.is_empty() {
                    let mut seen_t2: HashSet<String> = HashSet::with_capacity(raw_tier2.len());
                    tier2_items.reserve(raw_tier2.len());
                    for (idx, t2) in raw_tier2 {
                        let item = &list[idx];
                        if !item.shaders.iter().all(|(_, h)| stored.contains(h)) {
                            continue;
                        }
                        if seen_t2.insert(t2.key.clone()) {
                            tier2_items.push(t2);
                        }
                    }
                }

                let idx = if !tier2_items.is_empty() {
                    Some(stored.into_disk_index())
                } else {
                    drop(stored);
                    None
                };
                drop(bytes);
                idx
            } else {
                None
            };
            let listed_count = list.len();
            drop(list);
            drop(with_variant);

            let tier2_count = tier2_items.len();
            if let Some(shader_index) = tier2_shader_index
                && !tier2_items.is_empty()
            {
                *TIER2_TRICKLE_PLAN.lock().unwrap_or_else(|e| e.into_inner()) = Some(TricklePlan {
                    items: tier2_items,
                    shader_index,
                });
            }

            let mut queued = 0u64;
            let mut variants = 0u64;
            let selected: Vec<Arc<Pending>> = {
                let mut map_guard = SHARED.lock().unwrap_or_else(|e| e.into_inner());
                let map =
                    map_guard.get_or_insert_with(|| HashMap::with_capacity(raw_selected.len()));
                let mut deduped = Vec::with_capacity(raw_selected.len());
                let mut seen = HashSet::with_capacity(raw_selected.len());
                for (p, is_variant) in raw_selected {
                    let arc = map.entry(p.key.clone()).or_insert(p).clone();
                    if seen.insert(arc.key.clone()) {
                        if is_variant {
                            variants += 1;
                        } else {
                            queued += 1;
                        }
                        deduped.push(arc);
                    }
                }
                deduped
            };

            let ordered: Vec<Arc<Pending>> =
                build_grouped_lpt_chunks(selected, LPT_GROUP_CHUNK_MAX)
                    .into_iter()
                    .flatten()
                    .collect();

            let workers_active = workers();
            if workers_active {
                let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                let mut newly_queued = 0u64;
                for p in &ordered {
                    if p.warmed.load(Ordering::Relaxed)
                        || super::super::skipped_shader(&p.shaders).is_some()
                        || p.shaders.is_empty()
                    {
                        continue;
                    }
                    if let Some(true) = queue.push(p, QUEUED) {
                        newly_queued += 1;
                    }
                }
                if newly_queued > 0 {
                    let now_waiting =
                        WAITING.fetch_add(newly_queued, Ordering::Relaxed) + newly_queued;
                    PEAK.fetch_max(now_waiting, Ordering::Relaxed);
                    AVAILABLE.notify_all();
                    if URGENT_WORKERS.load(Ordering::Relaxed) > 0 {
                        URGENT_AVAILABLE.notify_all();
                    }
                }
            }

            tracing::info!(
                listed = listed_count,
                two_tier = use_two_tier,
                queued,
                quad_mask_variants = variants,
                tier2_trickle_candidates = tier2_count,
                without_a_stored_shader = without_shader,
                ms = began.elapsed().as_millis() as u64,
                "pipelines: those of app creations in earlier runs are queued"
            );
            LISTED_QUEUED.store(true, Ordering::Release);
            maybe_start_tier2_trickle();

            if !ordered.is_empty() {
                set_current_thread_priority(-1);
                let cap = warm_graphics_cap();
                let mut early_budget = 0u64;
                let mut skip_pretranslate: HashSet<String> = HashSet::new();
                for p in &ordered {
                    if left_out(&p.shaders).is_some()
                        || super::super::skipped_shader(&p.shaders).is_some()
                        || p.shaders.is_empty()
                    {
                        skip_pretranslate.insert(p.key.clone());
                        continue;
                    }
                    let keep_warm = if !p.computes() && p.early && early_budget < cap {
                        early_budget += 1;
                        true
                    } else {
                        false
                    };
                    let will_warm =
                        !p.computes() && !keep_warm && p.asked.load(Ordering::Acquire) == u64::MAX;
                    if will_warm && super::super::Blobs::warm_map_hit(p.key()) {
                        skip_pretranslate.insert(p.key.clone());
                    }
                }
                let pt_began = Instant::now();
                let pretranslated = pretranslate_unique_shaders(&ordered, scan_threads, |p| {
                    skip_pretranslate.contains(p.key())
                });
                if pretranslated > 0 {
                    tracing::debug!(
                        pretranslated_shaders = pretranslated,
                        threads = scan_threads,
                        ms = pt_began.elapsed().as_millis() as u64,
                        "pipelines: overlapped startup shader pretranslation finished"
                    );
                }
            }

            if !workers_active {
                for p in &ordered {
                    if !p.warmed.load(Ordering::Relaxed)
                        && super::super::skipped_shader(&p.shaders).is_none()
                        && !p.shaders.is_empty()
                        && p.queue_state.swap(MAKING, Ordering::AcqRel) == NOT_QUEUED
                    {
                        p.make();
                    }
                }
            }
        });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread to queue the listed ones");
        LISTED_QUEUED.store(true, Ordering::Release);
    }
    progress();
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static LISTED_QUEUED: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static HOLD: AtomicBool = AtomicBool::new(false);

pub fn holding_input() -> bool {
    false
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) const HOLD_EMPTY: Duration = Duration::from_secs(3);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static AT_PHASES: AtomicBool = AtomicBool::new(false);

pub fn wait_until_all_made() {
    let began = Instant::now();
    let waiting = WAITING.load(Ordering::Relaxed);
    feeder();
    AT_PHASES.store(true, Ordering::Relaxed);
    if waiting > 0 {
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if URGENT_WORKERS.load(Ordering::Relaxed) > 0 {
            URGENT_AVAILABLE.notify_all();
        } else {
            AVAILABLE.notify_all();
        }
    }
    while WAITING.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(Duration::from_millis(50));
    }
    AT_PHASES.store(false, Ordering::Release);
    PHASES_DONE.store(true, Ordering::Release);
    maybe_start_tier2_trickle();
    tracing::info!(
        queued_at_its_start = waiting,
        ms = began.elapsed().as_millis() as u64,
        "pipelines: app render phases are built, it was held until every queued pipeline was made"
    );
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static FINISHED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn finished() {
    FINISHED.fetch_add(1, Ordering::Relaxed);
    if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
        say_drained();
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn progress() {
    const SHOWN_FROM: u64 = 10;
    let spawned = std::thread::Builder::new()
        .name("SeriesEmu-pipelines-progress".into())
        .spawn(|| {
            crate::System::Threads::hint_background();

            let mut batch_from = FINISHED.load(Ordering::Relaxed);
            let mut empty_since: Option<Instant> = None;
            let mut shown: Option<(u64, u64)> = None;
            loop {
                let poll = if HOLD.load(Ordering::Relaxed) {
                    Duration::from_millis(100)
                } else {
                    Duration::from_millis(250)
                };
                std::thread::sleep(poll);
                let waiting = WAITING.load(Ordering::Relaxed);
                let made = FINISHED.load(Ordering::Relaxed).saturating_sub(batch_from);
                let of = made + waiting;
                let hold = HOLD.load(Ordering::Relaxed);
                if waiting == 0 {
                    let since = *empty_since.get_or_insert_with(Instant::now);
                    let hold_empty = if super::super::Blobs::MADE.load(Ordering::Relaxed) == 0 {
                        Duration::from_millis(500)
                    } else {
                        HOLD_EMPTY
                    };
                    if hold
                        && LISTED_QUEUED.load(Ordering::Acquire)
                        && since.elapsed() >= hold_empty
                    {
                        HOLD.store(false, Ordering::Release);
                        super::super::Blobs::set_preload_priority(false);
                        super::super::Blobs::commit_driver_stamp();
                        maybe_start_tier2_trickle();
                        tracing::info!(
                            made,
                            loaded_with_blob = super::super::Blobs::LOADED.load(Ordering::Relaxed),
                            skipped_with_blob = super::super::Blobs::PASSED_OVER.load(Ordering::Relaxed),
                            created_without_blob = super::super::Blobs::MADE.load(Ordering::Relaxed),
                            "pipelines: every queued one is made, the title gets its input"
                        );
                    }
                    if !HOLD.load(Ordering::Relaxed) {
                        batch_from = FINISHED.load(Ordering::Relaxed);
                        shown = None;
                        continue;
                    }
                } else {
                    empty_since = None;
                }
                if (hold || of >= SHOWN_FROM) && shown != Some((made, of)) {
                    shown = Some((made, of));
                    tracing::debug!(made, of, "pipelines compiling");
                }
            }
        });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread for their progress, the title is not held at its menu");
        HOLD.store(false, Ordering::Release);
        super::super::Blobs::set_preload_priority(false);
        maybe_start_tier2_trickle();
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static CREATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn run_with_frame_budget(
    spent_lock: &Mutex<(u64, Duration)>,
    budget: Duration,
    frame: u64,
    f: impl FnOnce(Duration),
) {
    let left = {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        if spent.0 != frame {
            *spent = (frame, Duration::ZERO);
        }
        let left = budget.saturating_sub(spent.1);
        spent.1 += left;
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    f(left);
    let waited = started.elapsed().min(left);
    {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());

        if spent.0 == frame {
            spent.1 = spent.1.saturating_sub(left - waited);
        }
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn wait(p: &Pending, frame: u64) {
    let _zone = crate::Profiling::zone!("pipeline: wait in the frame's budget");

    static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    run_with_frame_budget(&SPENT, WAIT_BUDGET, frame, |left| {
        let allow_here = !p.can_compile_drop() || super::super::Blobs::warm_map_hit(&p.key);
        if !p.computes() && allow_here && claim(p) {
            make_here(p);
        } else {
            until_made(p, left);
        }
    });
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::Graphics::Pipelines::Pipeline::Make) enum ReserveWait {
    Wait(Duration),

    BudgetExhausted,

    SkippedOnce,
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn reserve_wait_budget(
    p: &Pending,
    frame: u64,
    budget: Duration,
    once: bool,
    spent: &mut (u64, Duration),
) -> ReserveWait {
    if once {
        let first = p.waited_frame.load(Ordering::Relaxed);
        if first != u64::MAX && first != frame {
            return ReserveWait::SkippedOnce;
        }
    }
    if spent.0 != frame {
        *spent = (frame, Duration::ZERO);
    }
    let left = budget.saturating_sub(spent.1);
    if once {
        let _ =
            p.waited_frame
                .compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed);
    }
    if left.is_zero() {
        return ReserveWait::BudgetExhausted;
    }
    spent.1 += left;
    ReserveWait::Wait(left)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn wait_budgeted(p: &Pending, frame: u64, budget: Duration) {
    static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    static EXHAUSTED_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);

    let once = pipeline_wait_once();
    if once {
        let first = p.waited_frame.load(Ordering::Relaxed);
        if first != u64::MAX && first != frame {
            return;
        }
    }
    if EXHAUSTED_FRAME.load(Ordering::Relaxed) == frame {
        if once {
            let _ = p.waited_frame.compare_exchange(
                u64::MAX,
                frame,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
        return;
    }
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        match reserve_wait_budget(p, frame, budget, once, &mut spent) {
            ReserveWait::Wait(left) => left,
            ReserveWait::BudgetExhausted | ReserveWait::SkippedOnce => return,
        }
    };
    let _zone = crate::Profiling::zone!("pipeline: budgeted worker wait");
    let started = Instant::now();
    until_made(p, left);
    let waited = started.elapsed().min(left);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.0 == frame {
            spent.1 = spent.1.saturating_sub(left - waited);
            if spent.1 >= budget {
                EXHAUSTED_FRAME.store(frame, Ordering::Relaxed);
            }
        }
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) const NOT_QUEUED: u8 = 0;

pub(in crate::Graphics::Pipelines::Pipeline::Make) const QUEUED: u8 = 1;

pub(in crate::Graphics::Pipelines::Pipeline::Make) const REQUESTED: u8 = 2;

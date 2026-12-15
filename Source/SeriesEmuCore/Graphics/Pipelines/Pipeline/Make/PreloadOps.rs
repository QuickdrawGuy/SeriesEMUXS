use super::*;

#[derive(Debug, Clone, Default)]
pub struct PreloadOptions {
    pub jobs: Option<usize>,

    pub force: bool,

    pub used_only: bool,
}

#[derive(Debug, Clone)]
pub struct PreloadReport {
    pub total: usize,
    pub cached: usize,
    pub compiled: usize,
    pub failed: usize,
    pub elapsed_s: f64,
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) struct PreloadPriorityGuard;

impl PreloadPriorityGuard {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn enter() -> Self {
        super::super::Blobs::set_preload_priority(true);
        Self
    }
}

impl Drop for PreloadPriorityGuard {
    fn drop(&mut self) {
        super::super::Blobs::set_preload_priority(false);
    }
}

pub fn preload(opts: PreloadOptions) -> Result<PreloadReport, String> {
    let began = Instant::now();
    let _prio_guard = PreloadPriorityGuard::enter();
    if crate::Graphics::Host::host().is_none() {
        return Err("could not initialize Direct3D 12 host device for shader preload".to_owned());
    }
    crate::Graphics::Descriptor::Host::probe_view_limit();

    let list = super::super::Created::list();
    if list.is_empty() {
        return Ok(PreloadReport {
            total: 0,
            cached: 0,
            compiled: 0,
            failed: 0,
            elapsed_s: began.elapsed().as_secs_f64(),
        });
    }

    let bytes = super::super::Created::container_bytes();
    let mut stored = super::super::Created::ListedShaders::new_and_cache_disk(&bytes);
    let with_variant = super::super::Created::quads();

    let mut resolved: Vec<Option<Vec<Arc<Shader>>>> = Vec::with_capacity(list.len());
    for item in &list {
        let shaders: Option<Vec<Arc<Shader>>> = item
            .shaders
            .iter()
            .map(|(stage, hash)| stored.resolve(stage, hash))
            .collect();
        resolved.push(shaders);
    }
    drop(stored);
    drop(bytes);

    let workers = opts
        .jobs
        .map(|n| n.clamp(1, 32))
        .unwrap_or_else(preload_worker_count);

    let _ = early_keys();

    let build_threads = workers.min(list.len()).max(1);
    let chunk_size = list.len().div_ceil(build_threads);
    let mut pairs: Vec<(&super::super::Created::Listed, Option<Vec<Arc<Shader>>>)> =
        list.iter().zip(resolved).collect();
    let per_thread: Vec<Vec<Arc<Pending>>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(build_threads);
        let mut slice = pairs.as_mut_slice();
        while !slice.is_empty() {
            let take = chunk_size.min(slice.len());
            let (chunk, rest) = slice.split_at_mut(take);
            slice = rest;
            let with_variant = &with_variant;
            handles.push(s.spawn(move || {
                let mut local = Vec::with_capacity(chunk.len());
                for (item, shaders_opt) in chunk.iter_mut() {
                    let Some(shaders) = shaders_opt.take() else {
                        continue;
                    };
                    let p = Arc::new(Pending::new(shaders, item.graphics()));
                    let has_quad = p.graphics.is_some() && with_variant.contains(p.key());
                    local.push(p.clone());
                    if has_quad {
                        local.push(Arc::new(Pending::quad_of(&p)));
                    }
                }
                local
            }));
        }
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_default())
            .collect()
    });

    let mut seen: HashSet<String> = HashSet::with_capacity(list.len());
    let mut work: Vec<Arc<Pending>> = Vec::with_capacity(list.len());
    for batch in per_thread {
        for p in batch {
            if seen.insert(p.key.clone()) {
                work.push(p);
            }
        }
    }

    let all_total = work.len();
    if opts.used_only {
        work.retain(|p| p.is_tier1());
    }
    let total = work.len();
    if opts.used_only {
        println!(
            "Preloading {total} Tier-1 active pipelines (of {all_total} recorded) with {workers} worker threads..."
        );
    } else {
        println!("Preloading {total} pipelines with {workers} worker threads...");
    }

    if total == 0 {
        return Ok(PreloadReport {
            total: 0,
            cached: 0,
            compiled: 0,
            failed: 0,
            elapsed_s: began.elapsed().as_secs_f64(),
        });
    }

    let base_loaded = super::super::Blobs::LOADED.load(Ordering::Relaxed) as usize;
    let base_passed = super::super::Blobs::PASSED_OVER.load(Ordering::Relaxed) as usize;
    let base_made = super::super::Blobs::MADE.load(Ordering::Relaxed) as usize;

    let mut warm_hits = 0usize;
    let mut skipped_left_out = 0usize;
    let mut compile_work: Vec<Arc<Pending>> = Vec::with_capacity(total);
    for p in work {
        if left_out(&p.shaders).is_some()
            || super::super::skipped_shader(&p.shaders).is_some()
            || p.shaders.is_empty()
        {
            skipped_left_out += 1;
        } else if !opts.force && super::super::Blobs::warm_map_hit(p.key()) {
            warm_hits += 1;
        } else {
            compile_work.push(p);
        }
    }
    if warm_hits > 0 {
        super::super::Blobs::PASSED_OVER.fetch_add(warm_hits as u64, Ordering::Relaxed);
    }

    let failed_count = AtomicUsize::new(0);
    let initial_done = warm_hits + skipped_left_out;

    if !compile_work.is_empty()
    {
        let high_ram_host = host_memory_status()
            .is_some_and(|(total, _, _)| total >= (20 << 30));
        let chunks = build_grouped_lpt_chunks(compile_work, LPT_GROUP_CHUNK_MAX);
        let next_chunk = AtomicUsize::new(0);
        let done_count = AtomicUsize::new(initial_done);
        let progress_done = (Mutex::new(false), Condvar::new());

        /*Overlap Rust IR translation with D3D12 driver PSO compilation instead of blocking behind a two-phase barrier.*/
        let flat_for_pretranslate: Vec<Arc<Pending>> = chunks
            .iter()
            .flat_map(|c| c.iter().cloned())
            .collect();
        let pretranslate_threads = if workers >= 4
        {
            (workers / 3).clamp(1, 4)
        }
        else
        {
            1
        };

        std::thread::scope(|s| {
            let pretranslate_handle = s.spawn(|| {
                let phase1_began = Instant::now();
                let pretranslated = pretranslate_unique_shaders(
                    &flat_for_pretranslate,
                    pretranslate_threads,
                    |_| false,
                );
                if pretranslated > 0
                {
                    println!(
                        "[preload] translated {pretranslated} unique shaders concurrently in {:.1}s",
                        phase1_began.elapsed().as_secs_f64()
                    );
                }
            });

            let progress_handle = s.spawn(|| {
                let mut last_done = initial_done;
                let mut done_guard = progress_done.0.lock().unwrap_or_else(|e| e.into_inner());
                while !*done_guard
                {
                    let (guard, _) = progress_done
                        .1
                        .wait_timeout(done_guard, Duration::from_millis(500))
                        .unwrap_or_else(|e| e.into_inner());
                    done_guard = guard;
                    if *done_guard
                    {
                        break;
                    }
                    let done = done_count.load(Ordering::Relaxed);
                    let cached = (super::super::Blobs::LOADED.load(Ordering::Relaxed) as usize)
                        .saturating_sub(base_loaded)
                        + (super::super::Blobs::PASSED_OVER.load(Ordering::Relaxed) as usize)
                            .saturating_sub(base_passed);
                    let compiled = (super::super::Blobs::MADE.load(Ordering::Relaxed) as usize)
                        .saturating_sub(base_made);
                    let failed = failed_count.load(Ordering::Relaxed);
                    let pct = if total == 0
                    {
                        100.0
                    }
                    else
                    {
                        (done as f64 / total as f64) * 100.0
                    };
                    let elapsed = began.elapsed().as_secs_f64().max(0.001);
                    let rate = (done.saturating_sub(last_done)) as f64 / 0.5;
                    last_done = done;
                    println!(
                        "[preload] {done} / {total} ({pct:.1}%) | cached: {cached} | compiled: {compiled} | failed: {failed} | {rate:.1}/s | {elapsed:.0}s"
                    );
                }
            });

            let mut handles = Vec::with_capacity(workers);
            for _ in 0..workers
            {
                handles.push(s.spawn(|| {
                    let mut local_count = 0usize;
                    loop
                    {
                        let ci = next_chunk.fetch_add(1, Ordering::Relaxed);
                        let Some(chunk) = chunks.get(ci) else { break };
                        for p in chunk
                        {
                            /*Skip per-PSO sleep pacing on >=20 GiB hosts during offline prewarm; sample every 32 PSOs on tighter RAM.*/
                            if !high_ram_host && (local_count & 31) == 0
                            {
                                pace_worker_compile();
                            }
                            local_count += 1;
                            BUSY.fetch_add(1, Ordering::Relaxed);
                            let (ok, passed) =
                                super::super::Blobs::unless_on_disk_all(!opts.force, true, || {
                                    match &p.base
                                    {
                                        None => HostPipeline::preload_one(
                                            &p.shaders,
                                            p.graphics.as_deref(),
                                            false,
                                            p.key(),
                                        ),
                                        Some(base) => HostPipeline::preload_one(
                                            &p.shaders,
                                            base.graphics.as_deref(),
                                            true,
                                            p.key(),
                                        ),
                                    }
                                });
                            BUSY.fetch_sub(1, Ordering::Relaxed);
                            if !passed && !ok
                            {
                                failed_count.fetch_add(1, Ordering::Relaxed);
                            }
                            done_count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }));
            }
            for h in handles
            {
                let _ = h.join();
            }
            let _ = pretranslate_handle.join();
            *progress_done.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
            progress_done.1.notify_all();
            let _ = progress_handle.join();
        });
    }

    super::super::Blobs::wait_for_writer_idle();
    let drain_began = Instant::now();
    while super::super::Blobs::queued_writes() > 0 && drain_began.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(10));
    }
    if super::super::Blobs::queued_writes() > 0 {
        tracing::warn!(
            remaining = super::super::Blobs::queued_writes(),
            "preload: timed out after 60 s waiting for .pak blob writer queue to drain"
        );
    }
    super::super::Blobs::commit_driver_stamp();
    let cached = (super::super::Blobs::LOADED.load(Ordering::Relaxed) as usize)
        .saturating_sub(base_loaded)
        + (super::super::Blobs::PASSED_OVER.load(Ordering::Relaxed) as usize).saturating_sub(base_passed);
    let compiled = (super::super::Blobs::MADE.load(Ordering::Relaxed) as usize).saturating_sub(base_made);
    Ok(PreloadReport {
        total,
        cached,
        compiled,
        failed: failed_count.load(Ordering::Relaxed),
        elapsed_s: began.elapsed().as_secs_f64(),
    })
}

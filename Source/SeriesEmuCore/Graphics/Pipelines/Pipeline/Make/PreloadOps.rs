use super::*;

#[derive(Debug, Clone, Default)]
pub struct PreloadOptions
{
    pub jobs: Option<usize>,
    pub force: bool,
    pub used_only: bool,
}

#[derive(Debug, Clone)]
pub struct PreloadReport
{
    pub total: usize,
    pub cached: usize,
    pub compiled: usize,
    pub failed: usize,
    pub elapsed_s: f64,
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) struct PreloadPriorityGuard;

impl PreloadPriorityGuard
{
    #[inline]
    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn enter() -> Self
    {
        super::super::Blobs::set_preload_priority(true);
        Self
    }
}

impl Drop for PreloadPriorityGuard
{
    #[inline]
    fn drop(&mut self)
    {
        super::super::Blobs::set_preload_priority(false);
    }
}

pub fn preload(opts: PreloadOptions) -> Result<PreloadReport, String>
{
    let began = Instant::now();
    let _prioGuard = PreloadPriorityGuard::enter();
    if crate::Graphics::Host::host().is_none()
    {
        return Err("could not initialize Direct3D 12 host device for shader preload".to_owned());
    }
    crate::Graphics::Descriptor::Host::probe_view_limit();

    let list = super::super::Created::list();
    if list.is_empty()
    {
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
    let withVariant = super::super::Created::quads();

    let mut resolved: Vec<Option<Vec<Arc<Shader>>>> = Vec::with_capacity(list.len());
    for item in &list
    {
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

    let buildThreads = workers.min(list.len()).max(1);
    let chunkSize = list.len().div_ceil(buildThreads);
    let perThread: Vec<Vec<Arc<Pending>>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(buildThreads);
        let mut slice = resolved.as_mut_slice();
        let mut base = 0usize;
        while !slice.is_empty()
        {
            let take = chunkSize.min(slice.len());
            let (chunk, rest) = slice.split_at_mut(take);
            slice = rest;
            let items = &list[base..base + take];
            base += take;
            let withVariant = &withVariant;
            handles.push(s.spawn(move || {
                let mut local = Vec::with_capacity(chunk.len());
                for (item, shadersOpt) in items.iter().zip(chunk.iter_mut())
                {
                    let Some(shaders) = shadersOpt.take() else
                    {
                        continue;
                    };
                    let p = Arc::new(Pending::new(shaders, item.graphics()));
                    let hasQuad = p.graphics.is_some() && withVariant.contains(p.key());
                    local.push(p.clone());
                    if hasQuad
                    {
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
    for batch in perThread
    {
        for p in batch
        {
            if seen.insert(p.key.clone())
            {
                work.push(p);
            }
        }
    }

    let allTotal = work.len();
    if opts.used_only
    {
        work.retain(|p| p.is_tier1());
    }
    let total = work.len();
    if opts.used_only
    {
        println!(
            "Preloading {total} Tier-1 active pipelines (of {allTotal} recorded) with {workers} worker threads..."
        );
    }
    else
    {
        println!("Preloading {total} pipelines with {workers} worker threads...");
    }

    if total == 0
    {
        return Ok(PreloadReport {
            total: 0,
            cached: 0,
            compiled: 0,
            failed: 0,
            elapsed_s: began.elapsed().as_secs_f64(),
        });
    }

    let baseLoaded = super::super::Blobs::LOADED.load(Ordering::Relaxed) as usize;
    let basePassed = super::super::Blobs::PASSED_OVER.load(Ordering::Relaxed) as usize;
    let baseMade = super::super::Blobs::MADE.load(Ordering::Relaxed) as usize;

    let mut warmHits = 0usize;
    let mut skippedLeftOut = 0usize;
    let mut compileWork: Vec<Arc<Pending>> = Vec::with_capacity(total);
    for p in work
    {
        if left_out(&p.shaders).is_some()
            || super::super::skipped_shader(&p.shaders).is_some()
            || p.shaders.is_empty()
        {
            skippedLeftOut += 1;
        }
        else if !opts.force && super::super::Blobs::warm_map_hit(p.key())
        {
            warmHits += 1;
        }
        else
        {
            compileWork.push(p);
        }
    }
    if warmHits > 0
    {
        super::super::Blobs::PASSED_OVER.fetch_add(warmHits as u64, Ordering::Relaxed);
    }

    let failedCount = AtomicUsize::new(0);
    let initialDone = warmHits + skippedLeftOut;

    if !compileWork.is_empty()
    {
        const WORKER_STACK_BYTES: usize = 8 << 20;
        let isAmd = crate::Graphics::Device::adapter_vendor_id() == 0x1002;
        let highRamHost = !isAmd
            && host_memory_status().is_some_and(|(total, _, _)| total >= (20 << 30));
        let chunks = build_grouped_lpt_chunks(compileWork, LPT_GROUP_CHUNK_MAX);
        let nextChunk = AtomicUsize::new(0);
        let doneCount = AtomicUsize::new(initialDone);
        let progressDone = (Mutex::new(false), Condvar::new());

        let flatForPretranslate: Vec<Arc<Pending>> = chunks
            .iter()
            .flat_map(|c| c.iter().cloned())
            .collect();
        let pretranslateThreads = if workers >= 4
        {
            (workers / 3).clamp(1, 4)
        }
        else
        {
            1
        };

        /*On AMD, finish shader IR translation before starting amdxc64 PSO compilation*/
        if isAmd
        {
            let phase1Began = Instant::now();
            let pretranslated = pretranslate_unique_shaders(
                &flatForPretranslate,
                workers.max(2),
                |_| false,
            );
            if pretranslated > 0
            {
                println!(
                    "[preload] translated {pretranslated} unique shaders in {:.1}s",
                    phase1Began.elapsed().as_secs_f64()
                );
            }
        }

        std::thread::scope(|s| {
            let pretranslateHandle = if !isAmd
            {
                Some(
                    std::thread::Builder::new()
                        .name("SeriesEmu-preload-translate".into())
                        .stack_size(WORKER_STACK_BYTES)
                        .spawn_scoped(s, || {
                            let phase1Began = Instant::now();
                            let pretranslated = pretranslate_unique_shaders(
                                &flatForPretranslate,
                                pretranslateThreads,
                                |_| false,
                            );
                            if pretranslated > 0
                            {
                                println!(
                                    "[preload] translated {pretranslated} unique shaders concurrently in {:.1}s",
                                    phase1Began.elapsed().as_secs_f64()
                                );
                            }
                        })
                        .expect("spawn preload translate worker"),
                )
            }
            else
            {
                None
            };

            let progressHandle = s.spawn(|| {
                let mut lastDone = initialDone;
                let mut doneGuard = progressDone.0.lock().unwrap_or_else(|e| e.into_inner());
                while !*doneGuard
                {
                    let (guard, _) = progressDone
                        .1
                        .wait_timeout(doneGuard, Duration::from_millis(500))
                        .unwrap_or_else(|e| e.into_inner());
                    doneGuard = guard;
                    if *doneGuard
                    {
                        break;
                    }
                    let done = doneCount.load(Ordering::Relaxed);
                    let cached = (super::super::Blobs::LOADED.load(Ordering::Relaxed) as usize)
                        .saturating_sub(baseLoaded)
                        + (super::super::Blobs::PASSED_OVER.load(Ordering::Relaxed) as usize)
                            .saturating_sub(basePassed);
                    let compiled = (super::super::Blobs::MADE.load(Ordering::Relaxed) as usize)
                        .saturating_sub(baseMade);
                    let failed = failedCount.load(Ordering::Relaxed);
                    let pct = (done as f64 / total as f64) * 100.0;
                    let elapsed = began.elapsed().as_secs_f64().max(0.001);
                    let rate = (done.saturating_sub(lastDone)) as f64 / 0.5;
                    lastDone = done;
                    println!(
                        "[preload] {done} / {total} ({pct:.1}%) | cached: {cached} | compiled: {compiled} | failed: {failed} | {rate:.1}/s | {elapsed:.0}s"
                    );
                }
            });

            let mut handles = Vec::with_capacity(workers);
            for idx in 0..workers
            {
                let h = std::thread::Builder::new()
                    .name(format!("SeriesEmu-preload-{idx}"))
                    .stack_size(WORKER_STACK_BYTES)
                    .spawn_scoped(s, || {
                        let mut localCount = 0usize;
                        loop
                        {
                            let ci = nextChunk.fetch_add(1, Ordering::Relaxed);
                            let Some(chunk) = chunks.get(ci) else { break };
                            for p in chunk
                            {
                                if isAmd || (!highRamHost && (localCount & 31) == 0)
                                {
                                    pace_worker_compile();
                                }
                                localCount += 1;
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
                                    failedCount.fetch_add(1, Ordering::Relaxed);
                                }
                                doneCount.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    })
                    .expect("spawn preload PSO worker");
                handles.push(h);
            }

            for h in handles
            {
                let _ = h.join();
            }
            if let Some(h) = pretranslateHandle
            {
                let _ = h.join();
            }
            *progressDone.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
            progressDone.1.notify_all();
            let _ = progressHandle.join();
        });
    }

    super::super::Blobs::wait_for_writer_idle();
    let drainBegan = Instant::now();
    while super::super::Blobs::queued_writes() > 0 && drainBegan.elapsed() < Duration::from_secs(60)
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    if super::super::Blobs::queued_writes() > 0
    {
        tracing::warn!(
            remaining = super::super::Blobs::queued_writes(),
            "preload: timed out after 60 s waiting for .pak blob writer queue to drain"
        );
    }
    super::super::Blobs::commit_driver_stamp();

    let cached = (super::super::Blobs::LOADED.load(Ordering::Relaxed) as usize)
        .saturating_sub(baseLoaded)
        + (super::super::Blobs::PASSED_OVER.load(Ordering::Relaxed) as usize)
            .saturating_sub(basePassed);
    let compiled = (super::super::Blobs::MADE.load(Ordering::Relaxed) as usize)
        .saturating_sub(baseMade);
    Ok(PreloadReport {
        total,
        cached,
        compiled,
        failed: failedCount.load(Ordering::Relaxed),
        elapsed_s: began.elapsed().as_secs_f64(),
    })
}

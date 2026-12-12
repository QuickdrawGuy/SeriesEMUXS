use super::*;

pub(crate) fn pipeline(
    name: &str,
    kind: &str,
    create: impl Fn(Option<&[u8]>) -> windows::core::Result<ID3D12PipelineState>,
) -> windows::core::Result<ID3D12PipelineState> {
    let mode = WARMING.get();
    let skip_kind = mode.skip_compute || kind != "compute";
    if mode.active && skip_kind && !driver_changed() && on_disk(name) {
        WARMING.set(WarmMode {
            passed: true,
            ..mode
        });
        PASSED_OVER.fetch_add(1, Relaxed);
        return Err(windows::core::Error::from(
            windows::Win32::Foundation::E_ABORT,
        ));
    }

    let key_opt = parse_hex16(name);
    let call_key = key_opt.unwrap_or([0u8; 16]);
    let kind_idx = KINDS
        .iter()
        .position(|&k| k == kind)
        .unwrap_or(KINDS.len() - 1);
    let began = Instant::now();

    enum MissKind {
        Absent,
        Damaged,
        Refused(Cow<'static, str>),
    }

    let (miss_kind, replace) = {
        let entry = match key_opt {
            Some(ref key) => read_key(key, name),
            None => Found::Absent,
        };
        if let Some(blob) = entry.blob_slice() {
            let created = Instant::now();
            let made = {
                let _call = call(CALL_LOAD, &call_key);
                create(Some(blob))
            };
            match made {
                Ok(pso) => {
                    COUNTS.with_blob[kind_idx].add(created.elapsed());
                    COUNTS.blob_bytes[kind_idx].fetch_add(blob.len() as u64, Relaxed);
                    LOADED.fetch_add(1, Relaxed);
                    if !is_warming() {
                        crate::Graphics::Host::trail(|| {
                            format!(
                                "pipeline blobs: created {} from its blob in {:.1} ms",
                                label_now(),
                                began.elapsed().as_secs_f64() * 1e3
                            )
                        });
                    }
                    return Ok(pso);
                }
                Err(e) => {
                    let first = {
                        let mut refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
                        let first = refused.is_empty();
                        *refused.entry(e.code().0).or_default() += 1;
                        first
                    };
                    if first {
                        tracing::debug!(
                            error = %e,
                            "pipeline blobs: the host refused a cached blob (another driver, adapter or vkd3d-proton \
                             build, or a damaged blob), the pipeline is made without it and its entry replaced; the \
                             counts line has them by code"
                        );
                    }
                    let note = if is_warming() {
                        Cow::Borrowed("its blob refused")
                    } else {
                        Cow::Owned(format!("its blob refused: {e}"))
                    };
                    (MissKind::Refused(note), true)
                }
            }
        } else {
            match entry {
                Found::Absent => (MissKind::Absent, false),
                Found::Damaged => (MissKind::Damaged, true),
                Found::Queued(_) | Found::Disk(_) => unreachable!(),
            }
        }
    };

    let _flight_guard: Option<FlightGuard> = if let Some(key) = key_opt {
        loop {
            enum Flight {
                Leader(FlightGuard),
                Wait(FlightWaiter),
            }
            let step = {
                let shard = &inflight_shards()[index_shard(&key)];
                let mut map = shard.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(waiter) = map.get(&key) {
                    Flight::Wait(Arc::clone(waiter))
                } else {
                    let waiter = Arc::new((Mutex::new(false), Condvar::new()));
                    map.insert(key, Arc::clone(&waiter));
                    Flight::Leader(FlightGuard { key, waiter })
                }
            };
            match step {
                Flight::Leader(guard) => {
                    if !replace && let Some(rec) = read_queued(&key) {
                        if mode.active && skip_kind && !driver_changed() {
                            drop(guard);
                            WARMING.set(WarmMode {
                                passed: true,
                                ..mode
                            });
                            PASSED_OVER.fetch_add(1, Relaxed);
                            return Err(windows::core::Error::from(
                                windows::Win32::Foundation::E_ABORT,
                            ));
                        }
                        if let Some(blob) = rec.get(HEADER..) {
                            let created = Instant::now();
                            let made = {
                                let _call = call(CALL_LOAD, &key);
                                create(Some(blob))
                            };
                            if let Ok(pso) = made {
                                drop(guard);
                                COUNTS.with_blob[kind_idx].add(created.elapsed());
                                COUNTS.blob_bytes[kind_idx].fetch_add(blob.len() as u64, Relaxed);
                                LOADED.fetch_add(1, Relaxed);
                                if !is_warming() {
                                    crate::Graphics::Host::trail(|| {
                                        format!(
                                            "pipeline blobs: created {} from its blob in {:.1} ms",
                                            label_now(),
                                            began.elapsed().as_secs_f64() * 1e3
                                        )
                                    });
                                }
                                return Ok(pso);
                            }
                        }
                    }
                    break Some(guard);
                }
                Flight::Wait(waiter) => {
                    let (lock, cv) = &*waiter;
                    let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while !*done {
                        done = cv.wait(done).unwrap_or_else(|e| e.into_inner());
                    }
                    drop(done);
                    if mode.active && skip_kind && !driver_changed() && on_disk_key(&key) {
                        WARMING.set(WarmMode {
                            passed: true,
                            ..mode
                        });
                        PASSED_OVER.fetch_add(1, Relaxed);
                        return Err(windows::core::Error::from(
                            windows::Win32::Foundation::E_ABORT,
                        ));
                    }
                    let retry = read_key(&key, name);
                    if let Some(blob) = retry.blob_slice() {
                        let created = Instant::now();
                        let made = {
                            let _call = call(CALL_LOAD, &key);
                            create(Some(blob))
                        };
                        if let Ok(pso) = made {
                            COUNTS.with_blob[kind_idx].add(created.elapsed());
                            COUNTS.blob_bytes[kind_idx].fetch_add(blob.len() as u64, Relaxed);
                            LOADED.fetch_add(1, Relaxed);
                            if !is_warming() {
                                crate::Graphics::Host::trail(|| {
                                    format!(
                                        "pipeline blobs: created {} from its blob in {:.1} ms",
                                        label_now(),
                                        began.elapsed().as_secs_f64() * 1e3
                                    )
                                });
                            }
                            return Ok(pso);
                        }
                    }
                }
            }
        }
    } else {
        None
    };

    let found: Cow<'static, str> = match miss_kind {
        MissKind::Absent => {
            COUNTS.absent.fetch_add(1, Relaxed);
            Cow::Borrowed("no blob")
        }
        MissKind::Damaged => {
            COUNTS.damaged.fetch_add(1, Relaxed);
            Cow::Borrowed("its blob damaged")
        }
        MissKind::Refused(note) => note,
    };

    super::super::Make::compile_begins();

    let created = Instant::now();
    let pso = {
        let _call = call(CALL_MAKE, &call_key);
        create(None)?
    };
    COUNTS.without[kind_idx].add(created.elapsed());
    MADE.fetch_add(1, Relaxed);
    if !is_warming() {
        crate::Graphics::Host::trail(|| {
            format!(
                "pipeline blobs: made {} in {:.1} ms ({found})",
                label_now(),
                began.elapsed().as_secs_f64() * 1e3
            )
        });
    }
    if DIR.get().is_none() {
        return Ok(pso);
    }
    let Some(key) = key_opt else {
        return Ok(pso);
    };

    let asked = Instant::now();
    let getting = crate::Profiling::zone!("pipeline blob: get from the host");
    // SAFETY: a live pipeline; `[HEADER | blob_bytes]` is built in one

    let record = unsafe { pso.GetCachedBlob() }.map(|blob| {
        // SAFETY: the blob's own bytes, alive until it is released.
        let bytes = unsafe {
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
        };
        (!bytes.is_empty()).then(|| build_record(bytes))
    });
    drop(getting);
    COUNTS.get_blob.add(asked.elapsed());
    match record {
        Ok(Some(rec)) => queue(key, rec, replace),
        Ok(None) => {
            COUNTS.blob_failed.fetch_add(1, Relaxed);
        }
        Err(e) => {
            if COUNTS.blob_failed.fetch_add(1, Relaxed) == 0 {
                tracing::warn!(
                    error = %e,
                    "pipeline blobs: the host gave none for a pipeline, it is compiled again by the next run"
                );
            }
        }
    }
    Ok(pso)
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn resolve_writer_channel_bound(total_phys: Option<u64>) -> usize {
    match total_phys {
        Some(total) if total > 0 && total < (20 << 30) => 64,
        Some(total) if total >= (44 << 30) => 512,
        _ => 256,
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn writer_channel_bound() -> usize {
    let total_phys = super::super::Make::host_memory_status().map(|(total, _, _)| total);
    resolve_writer_channel_bound(total_phys)
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const BATCH_MAX_BYTES: usize = 1024 * 1024;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) static PRELOAD_PRIORITY: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_preload_priority(high: bool) {
    PRELOAD_PRIORITY.store(high, Release);
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn apply_writer_priority(high: bool) -> bool {
    // SAFETY: plain thread-priority adjustment on the current writer thread.
    unsafe {
        use windows::Win32::System::Threading::*;
        let prio = if high {
            THREAD_PRIORITY_NORMAL
        } else {
            THREAD_PRIORITY_BELOW_NORMAL
        };
        let _ = SetThreadPriority(GetCurrentThread(), prio);
    }
    high
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) enum Job {
    Entry {
        key: [u8; 16],
        record: Arc<[u8]>,
        replace: bool,
    },

    Created,

    Flush(Arc<(Mutex<bool>, Condvar)>),
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) static WRITERS: OnceLock<[Option<SyncSender<Job>>; WRITER_SHARDS]> = OnceLock::new();

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn queue(key: [u8; 16], record: Arc<[u8]>, replace: bool) {
    {
        let mut map = queued_shard(&key)
            .write()
            .unwrap_or_else(|e| e.into_inner());
        map.entry(key)
            .and_modify(|(existing, count)| {
                *existing = Arc::clone(&record);
                *count += 1;
            })
            .or_insert_with(|| (Arc::clone(&record), 1));
    }
    COUNTS
        .queue_peak
        .fetch_max(COUNTS.queue.fetch_add(1, Relaxed) + 1, Relaxed);
    let shard = pack_shard(&key);
    if !send_shard(
        shard,
        Job::Entry {
            key,
            record,
            replace,
        },
    ) {
        forget_key(key);
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn forget_key(key: [u8; 16]) {
    {
        let mut map = queued_shard(&key)
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if let std::collections::hash_map::Entry::Occupied(mut e) = map.entry(key) {
            if e.get().1 <= 1 {
                e.remove();
            } else {
                e.get_mut().1 -= 1;
            }
        }
    }
    COUNTS.queue.fetch_sub(1, Relaxed);
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn writers() -> &'static [Option<SyncSender<Job>>; WRITER_SHARDS] {
    WRITERS.get_or_init(|| {
        let bound = writer_channel_bound();
        std::array::from_fn(|shard| {
            let (sender, jobs) = sync_channel::<Job>(bound);
            let spawned = std::thread::Builder::new()
                .name(format!("SeriesEmu-pipeline-blobs-{shard}"))
                .spawn(move || {
                    crate::System::Threads::hint_background();
                    let mut is_high = apply_writer_priority(PRELOAD_PRIORITY.load(Acquire));
                    let mut writer = entries().map(|dir| PackShardWriter::new(&dir, shard));
                    let mut batch: Vec<PendingEntry> = Vec::with_capacity(64);
                    let mut batch_bytes = 0usize;

                    let flush_batch =
                        |writer: &mut Option<PackShardWriter>,
                         batch: &mut Vec<PendingEntry>,
                         batch_bytes: &mut usize| {
                            if batch.is_empty() {
                                return;
                            }
                            if let (Some(w), Some(s)) = (writer.as_mut(), store()) {
                                let _zone = crate::Profiling::zone!("pipeline blob: write");
                                let began = Instant::now();
                                match w.write_batch_to(s, batch) {
                                    Ok((written, bytes)) => {
                                        COUNTS.write.add(began.elapsed());
                                        if written > 0 {
                                            COUNTS.written.fetch_add(written, Relaxed);
                                            COUNTS.written_bytes.fetch_add(bytes, Relaxed);
                                        }
                                    }
                                    Err(e) => {
                                        COUNTS.write.add(began.elapsed());
                                        if COUNTS.write_failed.fetch_add(1, Relaxed) == 0 {
                                            tracing::warn!(
                                                error = %e,
                                                path = %w.pak_path.display(),
                                                "pipeline blobs: a pack batch was not written"
                                            );
                                        }
                                    }
                                }
                            }
                            for entry in batch.drain(..) {
                                forget_key(entry.key);
                            }
                            *batch_bytes = 0;
                        };

                    while let Ok(first) = jobs.recv() {
                        let want_high = PRELOAD_PRIORITY.load(Acquire);
                        if want_high != is_high {
                            is_high = apply_writer_priority(want_high);
                        }
                        let mut control: Option<Job> = None;
                        match first {
                            Job::Entry {
                                key,
                                record,
                                replace,
                            } => {
                                batch_bytes += record.len();
                                batch.push(PendingEntry {
                                    key,
                                    record,
                                    replace,
                                });
                            }
                            ctrl @ (Job::Created | Job::Flush(_)) => {
                                control = Some(ctrl);
                            }
                        }
                        while control.is_none() && batch_bytes < BATCH_MAX_BYTES {
                            match jobs.try_recv() {
                                Ok(Job::Entry {
                                    key,
                                    record,
                                    replace,
                                }) => {
                                    batch_bytes += record.len();
                                    batch.push(PendingEntry {
                                        key,
                                        record,
                                        replace,
                                    });
                                }
                                Ok(ctrl @ (Job::Created | Job::Flush(_))) => {
                                    control = Some(ctrl);
                                }
                                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                            }
                        }
                        flush_batch(&mut writer, &mut batch, &mut batch_bytes);
                        if let Some(ctrl) = control {
                            match ctrl {
                                Job::Created => {
                                    save_created();
                                    say("a save of the list");
                                }
                                Job::Flush(done) => {
                                    let (lock, cv) = &*done;
                                    *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
                                    cv.notify_all();
                                }
                                Job::Entry { .. } => unreachable!(),
                            }
                        }
                    }
                });
            match spawned {
                Ok(_) => Some(sender),
                Err(e) => {
                    tracing::warn!(error = %e, shard, "pipeline blobs: writer shard not started");
                    None
                }
            }
        })
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn send_shard(shard: usize, job: Job) -> bool {
    writers()[shard % WRITER_SHARDS]
        .as_ref()
        .is_some_and(|sender| sender.send(job).is_ok())
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn try_send_shard0(job: Job) -> bool {
    writers()[0]
        .as_ref()
        .is_some_and(|sender| sender.try_send(job).is_ok())
}

pub(crate) fn save_soon() {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static WRITTEN: AtomicU64 = AtomicU64::new(0);
    let now = crate::Graphics::Host::now_ms();
    if now < LAST.load(Relaxed) + 20_000 {
        return;
    }
    let written = COUNTS.written.load(Relaxed);
    if !super::super::Created::waiting()
        && !super::super::Make::early_waiting()
        && !warm_map_dirty()
        && WRITTEN.load(Relaxed) == written
    {
        return;
    }
    if try_send_shard0(Job::Created) {
        LAST.store(now, Relaxed);
        WRITTEN.store(written, Relaxed);
    }
}

pub(crate) fn end() {
    set_preload_priority(true);
    let began = Instant::now();
    while COUNTS.queue.load(Relaxed) > 0 && began.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(10));
    }
    save_warm_map();
    crate::Graphics::ShaderCache::flush_writer();
    say("the end");
}

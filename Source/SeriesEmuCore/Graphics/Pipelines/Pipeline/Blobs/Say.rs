use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn say(at: &str) {
    let refused = {
        let refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
        let n: u64 = refused.values().sum();
        let codes: Vec<String> = refused
            .iter()
            .map(|(code, n)| format!("{n} with {:#x}", *code as u32))
            .collect();
        if codes.is_empty() {
            "0".to_owned()
        } else {
            format!("{n} ({})", codes.join(", "))
        }
    };
    let by_kind = |timed: &[Timed; 3]| {
        KINDS
            .iter()
            .zip(timed)
            .map(|(kind, t)| format!("{kind} {}", t.text()))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let blob_mb = KINDS
        .iter()
        .zip(&COUNTS.blob_bytes)
        .map(|(kind, b)| format!("{kind} {:.0}", b.load(Relaxed) as f64 / 1e6))
        .collect::<Vec<_>>()
        .join("; ");
    let loaded: u64 = COUNTS.with_blob.iter().map(Timed::n).sum();
    let made: u64 = COUNTS.without.iter().map(Timed::n).sum();
    tracing::debug!(
        at,
        loaded_with_blob = loaded,
        made_without = made,
        no_entry = COUNTS.absent.load(Relaxed),
        damaged = COUNTS.damaged.load(Relaxed),
        refused = %refused,
        written = COUNTS.written.load(Relaxed),
        written_mb = format_args!("{:.1}", COUNTS.written_bytes.load(Relaxed) as f64 / 1e6),
        write_failed = COUNTS.write_failed.load(Relaxed),
        no_blob_from_host = COUNTS.blob_failed.load(Relaxed),
        queue_now = COUNTS.queue.load(Relaxed),
        queue_peak = COUNTS.queue_peak.load(Relaxed),
        writes = %COUNTS.write.text(),
        get_cached_blob = %COUNTS.get_blob.text(),
        reads = %COUNTS.read.text(),
        create_with_blob = %by_kind(&COUNTS.with_blob),
        create_without = %by_kind(&COUNTS.without),
        blob_mb = %blob_mb,
        "pipeline blobs since the start: pipelines created with their blob and made without one (no entry \
         on disk, a damaged entry, or a blob the host refused, by result code), entries written by the writer \
         shards and their MB, their queue now and at most, and the times: writes, GetCachedBlob, reads, creation \
         with a blob and without by kind, and the MB of the blobs created with by kind"
    );
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn count_blobs_in_dir(dir: &Path) -> usize {
    let mut keys: HashSet<[u8; 16]> = HashSet::new();
    for shard in 0..WRITER_SHARDS {
        let (entries, _) = load_pack_shard(dir, shard, false);
        for (k, _) in entries {
            keys.insert(k);
        }
    }
    for k in scan_loose_blob_dir(dir) {
        keys.insert(k);
    }
    keys.len()
}

pub fn count_blobs_in_cache(pipelines_dir: &Path) -> usize {
    let dir = pipelines_dir.join("blobs");
    if !dir.is_dir() {
        return 0;
    }
    count_blobs_in_dir(&dir)
}

pub(crate) fn queued_writes() -> u64 {
    COUNTS.queue.load(Relaxed)
}

pub(crate) fn wait_for_writer_idle() {
    let deadline = Instant::now() + Duration::from_secs(60);
    if let Some(shards) = WRITERS.get() {
        let mut barriers = Vec::with_capacity(WRITER_SHARDS);
        for sender in shards.iter().flatten() {
            let done = Arc::new((Mutex::new(false), Condvar::new()));
            if sender.send(Job::Flush(Arc::clone(&done))).is_ok() {
                barriers.push(done);
            }
        }
        for done in barriers {
            let (lock, cv) = &*done;
            let mut finished = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*finished {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                let (guard, timeout) = cv
                    .wait_timeout(finished, left)
                    .unwrap_or_else(|e| e.into_inner());
                finished = guard;
                if timeout.timed_out() {
                    break;
                }
            }
        }
    }
    while COUNTS.queue.load(Relaxed) > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    save_warm_map();
    commit_driver_stamp();
    crate::Graphics::ShaderCache::flush_writer();
}

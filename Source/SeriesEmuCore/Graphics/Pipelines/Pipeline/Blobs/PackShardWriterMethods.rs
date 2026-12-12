use super::*;

impl PackShardWriter {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn new(dir: &Path, shard: usize) -> Self {
        Self {
            shard,
            pak_path: dir.join(format!("blobs-{shard}.pak")),
            idx_path: dir.join(format!("blobs-{shard}.idx")),
            pak: None,
            idx: None,
            pak_end: 0,
            idx_end: 0,
            pak_buf: Vec::new(),
            idx_buf: Vec::new(),
        }
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn ensure_open(&mut self) -> std::io::Result<()> {
        if self.pak.is_some() && self.idx.is_some() {
            return Ok(());
        }
        if let Some(parent) = self.pak_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if self.pak.is_none() {
            let mut pak = open_pak_writer(&self.pak_path)?;
            let pak_end = pak.seek(SeekFrom::End(0))?;
            self.pak_end = pak_end;
            self.pak = Some(pak);
        }
        if self.idx.is_none() {
            let mut idx = open_pak_writer(&self.idx_path)?;
            let raw_len = idx.metadata()?.len();
            let idx_end = if raw_len < IDX_TAG.len() as u64 {
                idx.set_len(0)?;
                idx.seek(SeekFrom::Start(0))?;
                idx.write_all(IDX_TAG)?;
                IDX_TAG.len() as u64
            } else {
                let mut magic = [0u8; 8];
                idx.seek(SeekFrom::Start(0))?;
                idx.read_exact(&mut magic)?;
                if &magic != IDX_TAG {
                    idx.set_len(0)?;
                    idx.seek(SeekFrom::Start(0))?;
                    idx.write_all(IDX_TAG)?;
                    IDX_TAG.len() as u64
                } else {
                    let tail = (raw_len - IDX_TAG.len() as u64) % (IDX_REC_SIZE as u64);
                    let aligned = raw_len - tail;
                    if tail != 0 {
                        idx.set_len(aligned)?;
                    }
                    idx.seek(SeekFrom::Start(aligned))?;
                    aligned
                }
            };
            self.idx_end = idx_end;
            self.idx = Some(idx);
        }
        Ok(())
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn write_batch_to(
        &mut self,
        store: &PackStore,
        batch: &[PendingEntry],
    ) -> std::io::Result<(u64, u64)> {
        if batch.is_empty() {
            return Ok((0, 0));
        }
        self.ensure_open()?;

        let mut selected: Vec<(usize, [u8; 16], PackLoc)> = Vec::with_capacity(batch.len());
        let mut batch_seen: HashSet<[u8; 16]> = HashSet::new();
        let mut next_offset = self.pak_end;
        let mut total_pak_bytes = 0usize;

        for (idx, entry) in batch.iter().enumerate() {
            let Some(blob_len_usize) = entry.record.len().checked_sub(HEADER) else {
                continue;
            };
            if blob_len_usize == 0 {
                continue;
            }
            let Ok(blob_len) = u32::try_from(blob_len_usize) else {
                continue;
            };
            if !entry.replace && (store.has_pack_key(&entry.key) || batch_seen.contains(&entry.key))
            {
                continue;
            }
            let offset = next_offset;
            let Some(end) = offset.checked_add(entry.record.len() as u64) else {
                break;
            };
            next_offset = end;
            total_pak_bytes += entry.record.len();
            selected.push((
                idx,
                entry.key,
                PackLoc {
                    shard: self.shard as u8,
                    offset,
                    blob_len,
                },
            ));
            batch_seen.insert(entry.key);
        }

        if selected.is_empty() {
            return Ok((0, 0));
        }

        self.idx_buf.clear();
        self.idx_buf.reserve(selected.len() * IDX_REC_SIZE);
        for &(_, key, loc) in &selected {
            self.idx_buf.extend_from_slice(&key);
            self.idx_buf.extend_from_slice(&loc.offset.to_le_bytes());
            self.idx_buf.extend_from_slice(&loc.blob_len.to_le_bytes());
            self.idx_buf.extend_from_slice(&0u32.to_le_bytes());
        }

        let pak_res = if selected.len() == 1 {
            let single = &batch[selected[0].0].record;
            self.pak
                .as_mut()
                .expect("pak opened above")
                .write_all(single)
        } else {
            self.pak_buf.clear();
            self.pak_buf.reserve(total_pak_bytes);
            for &(idx, _, _) in &selected {
                self.pak_buf.extend_from_slice(&batch[idx].record);
            }
            self.pak
                .as_mut()
                .expect("pak opened above")
                .write_all(&self.pak_buf)
        };
        if let Err(e) = pak_res {
            if let Some(pak) = self.pak.as_mut() {
                let _ = pak.set_len(self.pak_end);
            }
            self.pak = None;
            return Err(e);
        }
        self.pak_end = next_offset;

        if let Err(e) = self
            .idx
            .as_mut()
            .expect("idx opened above")
            .write_all(&self.idx_buf)
        {
            if let Some(idx) = self.idx.as_mut() {
                let _ = idx.set_len(self.idx_end);
            }
            self.idx = None;
            return Err(e);
        }
        self.idx_end += self.idx_buf.len() as u64;

        let published: Vec<([u8; 16], PackLoc)> =
            selected.iter().map(|&(_, k, loc)| (k, loc)).collect();
        store.insert_pack_batch(&published);

        if self.pak_buf.capacity() > 4 * 1024 * 1024 {
            self.pak_buf = Vec::new();
        }
        Ok((selected.len() as u64, total_pak_bytes as u64))
    }
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct WarmMode {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) active: bool,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) skip_compute: bool,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) passed: bool,
}

pub(crate) fn is_warming() -> bool {
    WARMING.get().active
}

pub(crate) fn unless_on_disk_all<T>(
    warming: bool,
    skip_compute: bool,
    make: impl FnOnce() -> T,
) -> (T, bool) {
    let prev = WARMING.replace(WarmMode {
        active: warming,
        skip_compute,
        passed: false,
    });
    let made = make();
    let done = WARMING.replace(prev);
    (made, done.passed)
}

pub(crate) fn unless_on_disk<T>(warming: bool, make: impl FnOnce() -> T) -> (T, bool) {
    unless_on_disk_all(warming, false, make)
}

pub(crate) fn passed_over() -> bool {
    WARMING.get().passed
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn queued_shards() -> &'static [RwLock<HashMap<[u8; 16], (Arc<[u8]>, u32)>>; INDEX_SHARDS] {
    static QUEUED: OnceLock<[RwLock<HashMap<[u8; 16], (Arc<[u8]>, u32)>>; INDEX_SHARDS]> =
        OnceLock::new();
    QUEUED.get_or_init(|| std::array::from_fn(|_| RwLock::new(HashMap::new())))
}

#[inline]
pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn queued_shard(key: &[u8; 16]) -> &'static RwLock<HashMap<[u8; 16], (Arc<[u8]>, u32)>> {
    &queued_shards()[index_shard(key)]
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn read_queued(key: &[u8; 16]) -> Option<Arc<[u8]>> {
    queued_shard(key)
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .map(|(rec, _)| Arc::clone(rec))
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn on_disk_key(key: &[u8; 16]) -> bool {
    if queued_shard(key)
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(key)
    {
        return true;
    }
    store().is_some_and(|s| s.contains(key))
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn on_disk(name: &str) -> bool {
    parse_hex16(name).is_some_and(|key| on_disk_key(&key))
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) enum Found {
    Queued(Arc<[u8]>),

    Disk(Vec<u8>),

    Absent,

    Damaged,
}

impl Found {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn blob_slice(&self) -> Option<&[u8]> {
        match self {
            Found::Queued(b) => b.get(HEADER..),
            Found::Disk(v) => v.get(HEADER..),
            Found::Absent | Found::Damaged => None,
        }
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn read_key(key: &[u8; 16], name: &str) -> Found {
    if let Some(rec) = read_queued(key) {
        return Found::Queued(rec);
    }
    let Some(s) = store() else {
        return Found::Absent;
    };
    s.read_disk(key, name)
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) type FlightWaiter = Arc<(Mutex<bool>, Condvar)>;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn inflight_shards() -> &'static [Mutex<HashMap<[u8; 16], FlightWaiter>>; INDEX_SHARDS] {
    static INFLIGHT: OnceLock<[Mutex<HashMap<[u8; 16], FlightWaiter>>; INDEX_SHARDS]> =
        OnceLock::new();
    INFLIGHT.get_or_init(|| std::array::from_fn(|_| Mutex::new(HashMap::new())))
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct FlightGuard {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) key: [u8; 16],
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) waiter: FlightWaiter,
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        let shard = &inflight_shards()[index_shard(&self.key)];
        shard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
        let (lock, cv) = &*self.waiter;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_all();
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct Timed(pub(in crate::Graphics::Pipelines::Pipeline::Blobs) [AtomicU64; 3]);

impl Timed {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const fn new() -> Timed {
        Timed([const { AtomicU64::new(0) }; 3])
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn add(&self, took: Duration) {
        let us = took.as_micros() as u64;
        self.0[0].fetch_add(1, Relaxed);
        self.0[1].fetch_add(us, Relaxed);
        self.0[2].fetch_max(us, Relaxed);
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn n(&self) -> u64 {
        self.0[0].load(Relaxed)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn text(&self) -> String {
        let ms = |i: usize| self.0[i].load(Relaxed) as f64 / 1e3;
        format!("{} in {:.1} ms, longest {:.1} ms", self.n(), ms(1), ms(2))
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const KINDS: [&str; 3] = ["compute", "graphics", "mesh"];

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct Counts {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) absent: AtomicU64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) damaged: AtomicU64,

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) written: AtomicU64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) written_bytes: AtomicU64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) write_failed: AtomicU64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) blob_failed: AtomicU64,

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) queue: AtomicU64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) queue_peak: AtomicU64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) write: Timed,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) get_blob: Timed,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) read: Timed,

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) with_blob: [Timed; 3],
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) without: [Timed; 3],

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) blob_bytes: [AtomicU64; 3],
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) static COUNTS: Counts = Counts {
    absent: AtomicU64::new(0),
    damaged: AtomicU64::new(0),
    written: AtomicU64::new(0),
    written_bytes: AtomicU64::new(0),
    write_failed: AtomicU64::new(0),
    blob_failed: AtomicU64::new(0),
    queue: AtomicU64::new(0),
    queue_peak: AtomicU64::new(0),
    write: Timed::new(),
    get_blob: Timed::new(),
    read: Timed::new(),
    with_blob: [const { Timed::new() }; 3],
    without: [const { Timed::new() }; 3],
    blob_bytes: [const { AtomicU64::new(0) }; 3],
};

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) static REFUSED: Mutex<BTreeMap<i32, u64>> = Mutex::new(BTreeMap::new());

pub(crate) static PASSED_OVER: AtomicU64 = AtomicU64::new(0);

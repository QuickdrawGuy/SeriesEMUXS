use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) static DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn use_pipeline_cache(dir: PathBuf) {
    let _ = DIR.set(dir);
}

pub(crate) fn dir() -> Option<&'static PathBuf> {
    DIR.get()
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn entries() -> Option<PathBuf> {
    static ENTRIES: OnceLock<PathBuf> = OnceLock::new();
    let dir = DIR.get()?;
    Some(
        ENTRIES
            .get_or_init(|| {
                if crate::Graphics::Pix::capturing() {
                    dir.join("blobs-pix")
                } else if let Some(host) = vkd3d_host() {
                    dir.join(format!("blobs-{host}"))
                } else {
                    dir.join("blobs")
                }
            })
            .clone(),
    )
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn vkd3d_host() -> Option<&'static str> {
    static HOST: OnceLock<Option<String>> = OnceLock::new();
    HOST.get_or_init(|| {
        if !crate::Graphics::Host::on_wine() {
            return None;
        }
        let Some(pso) = crate::Graphics::Indirect::own_pipeline() else {
            tracing::warn!("pipeline blobs: no pipeline of ours to read the host from, the entries are in `blobs`");
            return None;
        };
        // SAFETY: a live pipeline; the header is copied out before the blob is let go.
        let header = unsafe { pso.GetCachedBlob() }.ok().and_then(|blob| {
            // SAFETY: the blob's own bytes, alive until it is released.
            let bytes =
                unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) };

            (bytes.len() >= 48).then(|| [&bytes[..12], &bytes[16..48]].concat())
        });
        let Some(header) = header else {
            tracing::warn!(
                "pipeline blobs: no cached blob of our own pipeline to read the host from, the entries are in `blobs`"
            );
            return None;
        };

        let hash =
            header.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        let word = |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().unwrap_or_default());
        let host = format!("{hash:016x}");
        tracing::info!(
            folder = %format!("blobs-{host}"),
            build = %format!("{:x}", word(12)),
            interface_key = %format!("{:x}", word(20)),
            cache_uuid = %header[28..44].iter().map(|b| format!("{b:02x}")).collect::<String>(),
            "pipeline blobs: this host's entries (vkd3d-proton's build, its shader interface key and the driver's cache UUID)"
        );
        Some(host)
    })
    .as_deref()
}

pub(crate) fn save_created() {
    match super::super::Created::save() {
        Some(Ok((new, listed))) if new > 0 => {
            tracing::debug!(new, listed, "pipeline creations: listed for the next start")
        }
        Some(Err(e)) => {
            tracing::warn!(error = %e, "pipeline creations: the list for the next start is not saved")
        }
        _ => {}
    }
    super::super::Make::save_early();
    save_warm_map();
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const APP_CACHE: &str = "pipeline_library_app_cache";

pub(crate) fn prepare_host() {
    if DIR.get().is_none() || !crate::Graphics::Host::on_wine() {
        return;
    }
    let config = std::env::var("VKD3D_CONFIG").unwrap_or_default();
    if config.split([',', ';']).any(|o| o.trim() == APP_CACHE) {
        return;
    }
    let config = if config.trim().is_empty() {
        APP_CACHE.to_owned()
    } else {
        format!("{config},{APP_CACHE}")
    };
    // SAFETY: on Windows the standard library sets the variable under its

    unsafe { std::env::set_var("VKD3D_CONFIG", &config) };
    tracing::info!(
        config,
        "vkd3d-proton: keeps compiled pipelines in their cached blobs, not in a cache of its own"
    );
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, Relaxed);
    let tmp = path.with_extension(format!("tmp-{}-{seq}", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const DRIVER_STAMP_FILE: &str = "driver-stamp.bin";

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const DRIVER_STAMP_LEN: usize = 32;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) static DRIVER_STATE: AtomicU8 = AtomicU8::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn driver_changed() -> bool {
    match DRIVER_STATE.load(Acquire) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    init_driver_state()
}

#[cold]
pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn init_driver_state() -> bool {
    static INIT_LOCK: Mutex<()> = Mutex::new(());
    let _guard = INIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    match DRIVER_STATE.load(Acquire) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    if crate::Graphics::Host::on_wine() {
        DRIVER_STATE.store(1, Release);
        return false;
    }
    let Some(dir) = entries() else {
        return false;
    };
    let Some(host) = crate::Graphics::Host::host() else {
        return false;
    };
    let current = host.driver_stamp();
    let path = dir.join(DRIVER_STAMP_FILE);
    let changed = match std::fs::read(&path) {
        Ok(existing) if existing.len() == DRIVER_STAMP_LEN => existing.as_slice() != current,
        _ => {
            let _ = write_atomic(&path, &current);
            false
        }
    };
    if changed {
        tracing::info!(
            path = %path.display(),
            "pipeline blobs: GPU adapter or driver version changed; cached blobs will be re-verified"
        );
        DRIVER_STATE.store(2, Release);
    } else {
        DRIVER_STATE.store(1, Release);
    }
    changed
}

pub(crate) fn commit_driver_stamp() {
    if crate::Graphics::Host::on_wine() {
        DRIVER_STATE.store(1, Release);
        return;
    }
    let Some(dir) = entries() else {
        return;
    };
    let Some(host) = crate::Graphics::Host::host() else {
        return;
    };
    let current = host.driver_stamp();
    let path = dir.join(DRIVER_STAMP_FILE);
    if let Err(e) = write_atomic(&path, &current) {
        tracing::warn!(error = %e, path = %path.display(), "pipeline blobs: failed to commit driver stamp");
        return;
    }
    DRIVER_STATE.store(1, Release);
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const WARM_MAP_FILE: &str = "warm-map.bin";

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const WARM_MAP_TAG: &[u8; 8] = b"VICWMAP1";

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const WARM_MAP_HEADER: usize = 8 + 32;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const WARM_MAP_REC_SIZE: usize = 32;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct WarmMap {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) path: PathBuf,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fingerprint: [u8; 32],
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) shards: [RwLock<HashMap<[u8; 16], [u8; 16]>>; INDEX_SHARDS],
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) dirty: AtomicBool,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) save_lock: Mutex<()>,
}

impl WarmMap {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn load(path: PathBuf, fingerprint: [u8; 32], accept_existing: bool) -> Self {
        let mut shards: [RwLock<HashMap<[u8; 16], [u8; 16]>>; INDEX_SHARDS] =
            std::array::from_fn(|_| RwLock::new(HashMap::new()));
        let mut loaded = 0usize;
        if accept_existing
            && let Ok(bytes) = std::fs::read(&path)
            && bytes.len() >= WARM_MAP_HEADER
            && &bytes[..8] == WARM_MAP_TAG
            && bytes[8..WARM_MAP_HEADER] == fingerprint
        {
            for rec in bytes[WARM_MAP_HEADER..].chunks_exact(WARM_MAP_REC_SIZE) {
                let mut pk = [0u8; 16];
                let mut bk = [0u8; 16];
                pk.copy_from_slice(&rec[..16]);
                bk.copy_from_slice(&rec[16..32]);
                shards[index_shard(&pk)]
                    .get_mut()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(pk, bk);
                loaded += 1;
            }
        }
        if loaded > 0 {
            tracing::debug!(entries = loaded, path = %path.display(), "pipeline blobs: loaded warm-skip manifest");
        }
        Self {
            path,
            fingerprint,
            shards,
            dirty: AtomicBool::new(false),
            save_lock: Mutex::new(()),
        }
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn lookup(&self, pk: &[u8; 16]) -> Option<[u8; 16]> {
        self.shards[index_shard(pk)]
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(pk)
            .copied()
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn note(&self, pk: [u8; 16], bk: [u8; 16]) {
        let shard = &self.shards[index_shard(&pk)];
        if shard.read().unwrap_or_else(|e| e.into_inner()).get(&pk) == Some(&bk) {
            return;
        }
        let mut map = shard.write().unwrap_or_else(|e| e.into_inner());
        if map.insert(pk, bk) != Some(bk) {
            self.dirty.store(true, Release);
        }
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn is_dirty(&self) -> bool {
        self.dirty.load(Acquire)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn save(&self) -> std::io::Result<usize> {
        if !self.dirty.load(Acquire) {
            return Ok(0);
        }
        let _guard = self.save_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.dirty.swap(false, AcqRel) {
            return Ok(0);
        }
        let mut pairs: Vec<([u8; 16], [u8; 16])> = Vec::new();
        for shard in &self.shards {
            let map = shard.read().unwrap_or_else(|e| e.into_inner());
            pairs.reserve(map.len());
            for (&pk, &bk) in map.iter() {
                pairs.push((pk, bk));
            }
        }
        let mut buf = Vec::with_capacity(WARM_MAP_HEADER + pairs.len() * WARM_MAP_REC_SIZE);
        buf.extend_from_slice(WARM_MAP_TAG);
        buf.extend_from_slice(&self.fingerprint);
        for (pk, bk) in &pairs {
            buf.extend_from_slice(pk);
            buf.extend_from_slice(bk);
        }
        if let Err(e) = write_atomic(&self.path, &buf) {
            self.dirty.store(true, Release);
            return Err(e);
        }
        Ok(pairs.len())
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn warm_map_fingerprint() -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(WARM_MAP_TAG);
    h.update(crate::Graphics::ShaderCache::build_digest());
    h.update(&crate::Graphics::ShaderReplace::digest());
    let stamp = crate::Graphics::Host::host().map_or([0u8; 32], crate::Graphics::Host::Host::driver_stamp);
    h.update(&stamp);
    h.update(&crate::ShaderIr::Emit::view_heap_limit().to_le_bytes());
    h.update(&crate::ShaderIr::Emit::view_title_limit().to_le_bytes());
    h.update(&[
        u8::from(crate::ShaderIr::Emit::host_uses_wave32()),
        u8::from(crate::Graphics::Pix::capturing()),
    ]);
    if let Some(vkd3d) = vkd3d_host() {
        h.update(vkd3d.as_bytes());
    }
    *h.finalize().as_bytes()
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) static WARM_MAP: OnceLock<Option<WarmMap>> = OnceLock::new();

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn warm_map() -> Option<&'static WarmMap> {
    WARM_MAP
        .get_or_init(|| {
            let dir = DIR.get()?;
            let path = dir.join(WARM_MAP_FILE);
            let fp = warm_map_fingerprint();
            Some(WarmMap::load(path, fp, !driver_changed()))
        })
        .as_ref()
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn warm_map_dirty() -> bool {
    WARM_MAP
        .get()
        .and_then(Option::as_ref)
        .is_some_and(WarmMap::is_dirty)
}

#[allow(dead_code)]
pub(crate) fn warm_map_hit(pending_key: &str) -> bool {
    if driver_changed() {
        return false;
    }
    let Some(pk) = parse_hex16(pending_key) else {
        return false;
    };
    let Some(wm) = warm_map() else {
        return false;
    };
    let Some(blob_key) = wm.lookup(&pk) else {
        return false;
    };
    on_disk_key(&blob_key)
}

pub(crate) fn note_warm_map(pending_key: &str, blob_name: &str) {
    let (Some(pk), Some(bk), Some(wm)) =
        (parse_hex16(pending_key), parse_hex16(blob_name), warm_map())
    else {
        return;
    };
    wm.note(pk, bk);
}

pub(crate) fn save_warm_map() {
    let Some(Some(wm)) = WARM_MAP.get() else {
        return;
    };
    match wm.save() {
        Ok(n) if n > 0 => {
            tracing::debug!(entries = n, path = %wm.path.display(), "pipeline blobs: saved warm-skip manifest");
        }
        Err(e) => {
            tracing::warn!(error = %e, path = %wm.path.display(), "pipeline blobs: failed to save warm-skip manifest");
        }
        _ => {}
    }
}

pub(crate) static MADE: AtomicU64 = AtomicU64::new(0);

pub(crate) static LOADED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const CALL_IDLE: u8 = 0;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const CALL_LOAD: u8 = 1;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const CALL_MAKE: u8 = 2;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct CallSlot {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) thread: AtomicU32,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) state: AtomicU8,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) since_us: AtomicU64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) key_lo: AtomicU64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) key_hi: AtomicU64,
}

impl CallSlot {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn new(thread: u32) -> Self {
        Self {
            thread: AtomicU32::new(thread),
            state: AtomicU8::new(CALL_IDLE),
            since_us: AtomicU64::new(0),
            key_lo: AtomicU64::new(0),
            key_hi: AtomicU64::new(0),
        }
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) static CALL_SLOTS: Mutex<Vec<Arc<CallSlot>>> = Mutex::new(Vec::new());

pub(crate) fn label(text: String) {
    LABEL.with(|l| *l.borrow_mut() = text);
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn label_now() -> String {
    LABEL.with(|l| l.borrow().clone())
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct Call(#[allow(dead_code)] pub(in crate::Graphics::Pipelines::Pipeline::Blobs) crate::Profiling::Zone);

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn call(what: u8, key: &[u8; 16]) -> Call {
    let since = crate::Graphics::Host::now_us();
    let lo = u64::from_le_bytes(key[..8].try_into().unwrap());
    let hi = u64::from_le_bytes(key[8..16].try_into().unwrap());
    let zone = crate::Profiling::Zone::at(match what {
        CALL_LOAD => crate::Profiling::location!("pipeline: load"),
        _ => crate::Profiling::location!("pipeline: create"),
    });
    if zone.on() {
        LABEL.with(|l| zone.text(format_args!("{}", l.borrow())));
    }
    MY_CALL_SLOT.with(|slot| {
        slot.since_us.store(since, Relaxed);
        slot.key_lo.store(lo, Relaxed);
        slot.key_hi.store(hi, Relaxed);
        slot.state.store(what, Release);
    });
    Call(zone)
}

impl Drop for Call {
    fn drop(&mut self) {
        let _ = MY_CALL_SLOT.try_with(|slot| {
            slot.state.store(CALL_IDLE, Release);
        });
    }
}

pub(crate) fn removal_note() -> String {
    use std::fmt::Write;
    let now = crate::Graphics::Host::now_us();
    let mut text = String::from("pipelines: ");
    let slots = CALL_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut shown = 0usize;
    for slot in slots.iter() {
        let state = slot.state.load(Acquire);
        if state == CALL_IDLE {
            continue;
        }
        let what = if state == CALL_LOAD { "load" } else { "make" };
        let since = slot.since_us.load(Relaxed);
        let thread = slot.thread.load(Relaxed);
        let mut key = [0u8; 16];
        key[..8].copy_from_slice(&slot.key_lo.load(Relaxed).to_le_bytes());
        key[8..16].copy_from_slice(&slot.key_hi.load(Relaxed).to_le_bytes());
        let name = format_hex16(&key);
        let _ = write!(
            text,
            "{}{what} of {name} running for {:.1} ms on thread {thread}",
            if shown == 0 { "" } else { ", " },
            now.saturating_sub(since) as f64 / 1000.0
        );
        shown += 1;
    }
    if shown == 0 {
        text.push_str("no creation running");
    }
    text
}

pub(crate) fn name(kind: &str, root: &[u8], code: &[&[u8]], state: &str) -> String {
    let mut h = blake3::Hasher::new();
    for part in [kind.as_bytes(), root]
        .into_iter()
        .chain(code.iter().copied())
        .chain([state.as_bytes(), crate::Graphics::Pipelines::Samplers::salt().as_bytes()])
    {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().to_hex()[..32].to_owned()
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn path_of(dir: &Path, name: &str) -> PathBuf {
    let split = name.len().min(2);
    dir.join(&name[..split]).join(&name[split..])
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const TAG: &[u8; 8] = b"VICBLOB1";

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const HEADER: usize = 8 + 8 + 16;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn header(blob: &[u8]) -> [u8; HEADER] {
    let mut header = [0u8; HEADER];
    header[..8].copy_from_slice(TAG);
    header[8..16].copy_from_slice(&(blob.len() as u64).to_le_bytes());
    header[16..].copy_from_slice(&blake3::hash(blob).as_bytes()[..16]);
    header
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn build_record(blob: &[u8]) -> Arc<[u8]> {
    let hdr = header(blob);
    let mut buf = Vec::with_capacity(HEADER + blob.len());
    buf.extend_from_slice(&hdr);
    buf.extend_from_slice(blob);
    Arc::from(buf)
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn validate_record(bytes: &[u8], expected_blob_len: Option<u64>) -> bool {
    if bytes.len() < HEADER || &bytes[..8] != TAG {
        return false;
    }
    let body_len = (bytes.len() - HEADER) as u64;
    let stored_len = u64::from_le_bytes(bytes[8..16].try_into().unwrap_or_default());
    if stored_len != body_len {
        return false;
    }
    if let Some(want) = expected_blob_len
        && body_len != want
    {
        return false;
    }
    bytes[16..HEADER] == blake3::hash(&bytes[HEADER..]).as_bytes()[..16]
}

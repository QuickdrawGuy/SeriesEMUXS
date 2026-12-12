use super::*;

pub(crate) fn check() -> bool {
    static CHECK: OnceLock<bool> = OnceLock::new();
    false
        && *CHECK
            .get_or_init(|| None::<std::ffi::OsString>.is_some_and(|v| v == "1"))
}

pub(in crate::Runtime::Modules::DirectStorage::Store) const MAGIC: &[u8; 16] = b"SeriesEmuStore02";

pub(in crate::Runtime::Modules::DirectStorage::Store) const FORMAT: u32 = 1;

pub(in crate::Runtime::Modules::DirectStorage::Store) const HEADER: u64 = 48;

pub(in crate::Runtime::Modules::DirectStorage::Store) const KEY: usize = 48;

pub(in crate::Runtime::Modules::DirectStorage::Store) const INDEX_RECORD: usize = KEY + 8 + 4 + 4 + 4 + 4;

pub(in crate::Runtime::Modules::DirectStorage::Store) const RECORD_MAGIC: u32 = u32::from_le_bytes(*b"LDSR");

pub(in crate::Runtime::Modules::DirectStorage::Store) const RECORD_HEAD: usize = 4 + 4 + KEY;

pub(in crate::Runtime::Modules::DirectStorage::Store) fn queue_bytes_for_ram(total_phys_bytes: u64) -> u64 {
    const GIB: u64 = 1 << 30;
    if total_phys_bytes == 0 {
        256 << 20
    } else if total_phys_bytes < 20 * GIB {
        64 << 20
    } else if total_phys_bytes < 44 * GIB {
        128 << 20
    } else {
        256 << 20
    }
}

pub(in crate::Runtime::Modules::DirectStorage::Store) fn queue_bytes() -> u64 {
    static LIMIT: OnceLock<u64> = OnceLock::new();
    *LIMIT.get_or_init(|| queue_bytes_for_ram(super::super::total_phys_bytes()))
}

pub(in crate::Runtime::Modules::DirectStorage::Store) const DEFAULT_CAP_GB: u64 = 256;

pub(in crate::Runtime::Modules::DirectStorage::Store) const FILE_SHARE_READ: u32 = 1;

pub(in crate::Runtime::Modules::DirectStorage::Store) const FILE_SHARE_WRITE: u32 = 2;

pub(in crate::Runtime::Modules::DirectStorage::Store) const OFF: u8 = 0;

pub(in crate::Runtime::Modules::DirectStorage::Store) const LOADING: u8 = 1;

pub(in crate::Runtime::Modules::DirectStorage::Store) const READY: u8 = 2;

pub(in crate::Runtime::Modules::DirectStorage::Store) const FAILED: u8 = 3;

pub(in crate::Runtime::Modules::DirectStorage::Store) static STATE: AtomicU8 = AtomicU8::new(OFF);

pub(in crate::Runtime::Modules::DirectStorage::Store) static WRITING: AtomicBool = AtomicBool::new(true);

pub(in crate::Runtime::Modules::DirectStorage::Store) static FULL: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::Modules::DirectStorage::Store) static PENDING: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static HITS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static HIT_BYTES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static MISSES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static BAD: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static MEMORY: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static UNREADY: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static UNKNOWN_FILE: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static STORED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static STORED_BYTES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static DUPLICATES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static DROPPED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static OVER_CAP: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static CHECKED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static DIFFERENT: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static ENTRIES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) static DATA_END: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::Modules::DirectStorage::Store) struct Store {
    pub(in crate::Runtime::Modules::DirectStorage::Store) data: PathBuf,
    pub(in crate::Runtime::Modules::DirectStorage::Store) cap: u64,

    pub(in crate::Runtime::Modules::DirectStorage::Store) index: RwLock<HashMap<u64, Loc>>,
    pub(in crate::Runtime::Modules::DirectStorage::Store) queue: Mutex<VecDeque<Entry>>,
    pub(in crate::Runtime::Modules::DirectStorage::Store) wake: Condvar,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::Runtime::Modules::DirectStorage::Store) struct Loc {
    pub(in crate::Runtime::Modules::DirectStorage::Store) offset: u64,
    pub(in crate::Runtime::Modules::DirectStorage::Store) path_len: u32,
    pub(in crate::Runtime::Modules::DirectStorage::Store) len: u32,
    pub(in crate::Runtime::Modules::DirectStorage::Store) crc: u32,
}

impl Loc {
    pub(in crate::Runtime::Modules::DirectStorage::Store) fn record_len(&self) -> u64 {
        (RECORD_HEAD + self.path_len as usize + self.len as usize) as u64
    }
}

pub(in crate::Runtime::Modules::DirectStorage::Store) struct Entry {
    pub(in crate::Runtime::Modules::DirectStorage::Store) key: Key,
    pub(in crate::Runtime::Modules::DirectStorage::Store) path: Box<str>,
    pub(in crate::Runtime::Modules::DirectStorage::Store) bytes: Kept,
}

pub(in crate::Runtime::Modules::DirectStorage::Store) static STORE: OnceLock<Store> = OnceLock::new();

pub(crate) fn open(dir: PathBuf) {
    let cap = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(DEFAULT_CAP_GB)
        << 30;
    let store = Store {
        data: dir.join("data.bin"),
        cap,
        index: RwLock::new(HashMap::new()),
        queue: Mutex::new(VecDeque::new()),
        wake: Condvar::new(),
    };
    if STORE.set(store).is_err() {
        return;
    }
    STATE.store(LOADING, Relaxed);
    let started = std::thread::Builder::new()
        .name("dstorage store".into())
        .spawn(move || {
            let Some(store) = STORE.get() else { return };
            match load(store, &dir) {
                Ok(files) => {
                    STATE.store(READY, Relaxed);
                    write(store, files);
                }
                Err(error) => {
                    STATE.store(FAILED, Relaxed);
                    tracing::warn!(dir = %dir.display(), %error, "dstorage store: cannot be opened; nothing is stored or served");
                }
            }
        });
    if started.is_err() {
        STATE.store(FAILED, Relaxed);
    }
}

pub(in crate::Runtime::Modules::DirectStorage::Store) fn identity() -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(&FORMAT.to_le_bytes());
    for part in crate::Codecs::BcPack::IDENTITY {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    *hash.finalize().as_bytes()
}

pub(in crate::Runtime::Modules::DirectStorage::Store) struct Files {
    pub(in crate::Runtime::Modules::DirectStorage::Store) data: std::fs::File,
    pub(in crate::Runtime::Modules::DirectStorage::Store) index: std::fs::File,
    pub(in crate::Runtime::Modules::DirectStorage::Store) data_end: u64,
    pub(in crate::Runtime::Modules::DirectStorage::Store) index_end: u64,
}

pub(in crate::Runtime::Modules::DirectStorage::Store) fn read_all_at(file: &std::fs::File, mut out: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !out.is_empty() {
        match file.seek_read(out, at)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => {
                out = &mut out[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

pub(in crate::Runtime::Modules::DirectStorage::Store) fn write_all_at(file: &std::fs::File, mut bytes: &[u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        match file.seek_write(bytes, at)? {
            0 => return Err(std::io::ErrorKind::WriteZero.into()),
            n => {
                bytes = &bytes[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

pub(in crate::Runtime::Modules::DirectStorage::Store) fn load(store: &Store, dir: &Path) -> std::io::Result<Files> {
    let open = |name: &str| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(FILE_SHARE_READ)
            .open(dir.join(name))
    };
    let (data, index) = (open("data.bin")?, open("index.bin")?);
    let mut header = [0u8; HEADER as usize];
    header[..16].copy_from_slice(MAGIC);
    header[16..].copy_from_slice(&identity());
    let ours = |file: &std::fs::File| {
        let mut found = [0u8; HEADER as usize];
        read_all_at(file, &mut found, 0).is_ok() && found == header
    };
    if !(ours(&data) && ours(&index)) {
        let had = data.metadata()?.len();
        data.set_len(0)?;
        index.set_len(0)?;
        write_all_at(&data, &header, 0)?;
        write_all_at(&index, &header, 0)?;
        tracing::info!(
            dir = %dir.display(),
            emptied_mb = had >> 20,
            "dstorage store: new (another decoder, format or none before)"
        );
        return Ok(Files {
            data,
            index,
            data_end: HEADER,
            index_end: HEADER,
        });
    }
    let data_len = data.metadata()?.len();
    let index_len = index.metadata()?.len();
    let whole = (index_len - HEADER) as usize / INDEX_RECORD;
    let mut records = vec![0u8; whole * INDEX_RECORD];
    read_all_at(&index, &mut records, HEADER)?;
    let mut map = HashMap::with_capacity(whole);
    let (mut data_end, mut bad) = (HEADER, 0u64);
    for record in records.chunks_exact(INDEX_RECORD) {
        let word =
            |at: usize| u32::from_le_bytes(record[at..at + 4].try_into().unwrap_or_default());
        let own = word(INDEX_RECORD - 4);
        let loc = Loc {
            offset: u64::from_le_bytes(record[KEY..KEY + 8].try_into().unwrap_or_default()),
            path_len: word(KEY + 8),
            len: word(KEY + 12),
            crc: word(KEY + 16),
        };
        if zlib_rs::crc32::crc32(0, &record[..INDEX_RECORD - 4]) != own
            || loc.offset < HEADER
            || loc.offset.saturating_add(loc.record_len()) > data_len
        {
            bad += 1;
            continue;
        }
        let key = Key(record[..KEY].try_into().unwrap_or([0; KEY]));

        map.insert(key.hash(), loc);
        data_end = data_end.max(loc.offset + loc.record_len());
    }
    let index_end = HEADER + (whole * INDEX_RECORD) as u64;
    if index_len > index_end {
        index.set_len(index_end)?;
    }
    if data_len > data_end {
        data.set_len(data_end)?;
    }
    ENTRIES.store(map.len() as u64, Relaxed);
    DATA_END.store(data_end, Relaxed);
    tracing::info!(
        dir = %dir.display(),
        entries = map.len(),
        mb = data_end >> 20,
        cap_gb = store.cap >> 30,
        bad_records = bad,
        torn_index_bytes = index_len - index_end,
        unindexed_data_bytes = data_len - data_end,
        "dstorage store: read"
    );
    *store.index.write().unwrap_or_else(|e| e.into_inner()) = map;
    Ok(Files {
        data,
        index,
        data_end,
        index_end,
    })
}

pub(in crate::Runtime::Modules::DirectStorage::Store) fn write(store: &Store, mut files: Files) {
    loop {
        let entry = {
            let mut queue = store.queue.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                match queue.pop_front() {
                    Some(entry) => break entry,
                    None => queue = store.wake.wait(queue).unwrap_or_else(|e| e.into_inner()),
                }
            }
        };
        let hash = entry.key.hash();
        if store
            .index
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&hash)
        {
            DUPLICATES.fetch_add(1, Relaxed);
            continue;
        }
        let bytes = &entry.bytes.0;
        let loc = Loc {
            offset: files.data_end,
            path_len: entry.path.len() as u32,
            len: bytes.len() as u32,
            crc: zlib_rs::crc32::crc32(0, bytes),
        };
        if files.data_end + loc.record_len() > store.cap {
            if !FULL.swap(true, Relaxed) {
                tracing::debug!(
                    cap_gb = store.cap >> 30,
                    "dstorage store: full; nothing more is stored"
                );
            }
            OVER_CAP.fetch_add(1, Relaxed);
            continue;
        }
        let mut head = Vec::with_capacity(RECORD_HEAD + entry.path.len());
        head.extend_from_slice(&RECORD_MAGIC.to_le_bytes());
        head.extend_from_slice(&loc.path_len.to_le_bytes());
        head.extend_from_slice(&entry.key.0);
        head.extend_from_slice(entry.path.as_bytes());
        let mut record = Vec::with_capacity(INDEX_RECORD);
        record.extend_from_slice(&entry.key.0);
        record.extend_from_slice(&loc.offset.to_le_bytes());
        for word in [loc.path_len, loc.len, loc.crc] {
            record.extend_from_slice(&word.to_le_bytes());
        }
        record.extend_from_slice(&zlib_rs::crc32::crc32(0, &record).to_le_bytes());
        let written = write_all_at(&files.data, &head, loc.offset)
            .and_then(|()| write_all_at(&files.data, bytes, loc.offset + head.len() as u64))
            .and_then(|()| write_all_at(&files.index, &record, files.index_end));
        if let Err(error) = written {
            WRITING.store(false, Relaxed);
            tracing::warn!(%error, "dstorage store: a write failed; nothing more is stored in this run");
            store
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            continue;
        }
        files.data_end += loc.record_len();
        files.index_end += INDEX_RECORD as u64;
        let entries = {
            let mut index = store.index.write().unwrap_or_else(|e| e.into_inner());
            index.insert(hash, loc);
            index.len()
        };
        STORED.fetch_add(1, Relaxed);
        STORED_BYTES.fetch_add(u64::from(loc.len), Relaxed);
        ENTRIES.store(entries as u64, Relaxed);
        DATA_END.store(files.data_end, Relaxed);
    }
}

pub(crate) struct FileId {
    pub(in crate::Runtime::Modules::DirectStorage::Store) path: Box<str>,
    pub(in crate::Runtime::Modules::DirectStorage::Store) path_hash: u64,
    pub(in crate::Runtime::Modules::DirectStorage::Store) size: u64,
    pub(in crate::Runtime::Modules::DirectStorage::Store) time: u64,
}

impl FileId {
    pub(crate) fn of(path: &str, file: &std::fs::File) -> Option<FileId> {
        let meta = file.metadata().ok()?;
        let path: Box<str> = path.to_lowercase().into();
        Some(FileId {
            path_hash: fnv(path.as_bytes()),
            path,
            size: meta.file_size(),
            time: meta.last_write_time(),
        })
    }
}

pub(in crate::Runtime::Modules::DirectStorage::Store) fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::Runtime::Modules::DirectStorage::Store) struct Key(pub(in crate::Runtime::Modules::DirectStorage::Store) [u8; KEY]);

impl Key {
    pub(in crate::Runtime::Modules::DirectStorage::Store) fn of(file: &FileId, request: &Request) -> Key {
        let mut key = [0u8; KEY];
        let decoding = request.options & (ZLIB | BCPACK);
        let intermediate = if decoding & ZLIB != 0 {
            request.intermediate_size
        } else {
            0
        };
        let words = [file.path_hash, file.size, file.time, request.offset];
        for (i, w) in words.iter().enumerate() {
            key[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        let small = [
            request.source_size,
            intermediate,
            request.destination_size,
            decoding as u32,
        ];
        for (i, w) in small.iter().enumerate() {
            key[32 + i * 4..36 + i * 4].copy_from_slice(&w.to_le_bytes());
        }
        Key(key)
    }

    pub(in crate::Runtime::Modules::DirectStorage::Store) fn hash(&self) -> u64 {
        fnv(&self.0)
    }
}

pub(crate) struct Wanted<'a> {
    pub(in crate::Runtime::Modules::DirectStorage::Store) key: Key,
    pub(in crate::Runtime::Modules::DirectStorage::Store) file: &'a FileId,
}

pub(crate) fn wanted<'a>(request: &Request, file: Option<&'a FileId>) -> Option<Wanted<'a>> {
    if request.options & BCPACK == 0 {
        return None;
    }
    match STATE.load(Relaxed) {
        LOADING | READY => {}
        _ => return None,
    }
    if request.options & MEMORY_SOURCE != 0 {
        MEMORY.fetch_add(1, Relaxed);
        return None;
    }
    let Some(file) = file else {
        UNKNOWN_FILE.fetch_add(1, Relaxed);
        return None;
    };
    Some(Wanted {
        key: Key::of(file, request),
        file,
    })
}

pub(crate) struct Stored {
    pub(in crate::Runtime::Modules::DirectStorage::Store) record: Vec<u8>,
    pub(in crate::Runtime::Modules::DirectStorage::Store) start: usize,
}

impl Stored {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.record[self.start..]
    }
}

pub(in crate::Runtime::Modules::DirectStorage::Store) enum Unread {
    NoReader,
    Bad,
}

pub(crate) struct Kept(pub(in crate::Runtime::Modules::DirectStorage::Store) Vec<u8>);

impl Drop for Kept {
    fn drop(&mut self) {
        PENDING.fetch_sub(self.0.len() as u64, Relaxed);
    }
}

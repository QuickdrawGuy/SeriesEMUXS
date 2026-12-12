use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn parse_hex16(name: &str) -> Option<[u8; 16]> {
    let b = name.as_bytes();
    if b.len() != 32 {
        return None;
    }
    let hex = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = (hex(b[2 * i])? << 4) | hex(b[2 * i + 1])?;
    }
    Some(out)
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn format_hex16(key: &[u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 32];
    for (i, &b) in key.iter().enumerate() {
        out[2 * i] = HEX[(b >> 4) as usize];
        out[2 * i + 1] = HEX[(b & 0xf) as usize];
    }
    std::str::from_utf8(&out).unwrap_or_default().to_owned()
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const FILE_FLAG_RANDOM_ACCESS: u32 = 0x1000_0000;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const FILE_SHARE_READ: u32 = 0x0000_0001;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const FILE_SHARE_WRITE: u32 = 0x0000_0002;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct OverlappedEvent(pub(in crate::Graphics::Pipelines::Pipeline::Blobs) windows_sys::Win32::Foundation::HANDLE);

impl OverlappedEvent {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn new() -> std::io::Result<Self> {
        // SAFETY: manual-reset, initially non-signaled anonymous event.
        let handle = unsafe {
            windows_sys::Win32::System::Threading::CreateEventW(
                std::ptr::null(),
                1,
                0,
                std::ptr::null(),
            )
        };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(handle))
    }
}

impl Drop for OverlappedEvent {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: event handle owned by this thread-local wrapper.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn read_overlapped(file: &std::fs::File, out: &mut [u8], offset: u64) -> std::io::Result<usize> {
    use windows_sys::Win32::Foundation::{ERROR_HANDLE_EOF, ERROR_IO_PENDING, GetLastError};
    use windows_sys::Win32::Storage::FileSystem::ReadFile;
    use windows_sys::Win32::System::IO::{
        GetOverlappedResult, OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0,
    };

    if out.is_empty() {
        return Ok(0);
    }
    thread_local! {
        static EVENT: std::cell::OnceCell<OverlappedEvent> = const { std::cell::OnceCell::new() };
    }
    let event = EVENT.with(
        |cell| -> std::io::Result<windows_sys::Win32::Foundation::HANDLE> {
            if let Some(ev) = cell.get() {
                return Ok(ev.0);
            }
            let ev = OverlappedEvent::new()?;
            let raw = ev.0;
            let _ = cell.set(ev);
            Ok(raw)
        },
    )?;

    let to_read = out.len().min(64 << 20) as u32;
    let mut ov = OVERLAPPED {
        Internal: 0,
        InternalHigh: 0,
        Anonymous: OVERLAPPED_0 {
            Anonymous: OVERLAPPED_0_0 {
                Offset: offset as u32,
                OffsetHigh: (offset >> 32) as u32,
            },
        },
        hEvent: event,
    };
    let handle = file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
    let mut transferred: u32 = 0;
    // SAFETY: `handle` is a live `FILE_FLAG_OVERLAPPED` file handle, `out` has

    let ok = unsafe {
        ReadFile(
            handle,
            out.as_mut_ptr(),
            to_read,
            std::ptr::null_mut(),
            &mut ov,
        )
    };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_HANDLE_EOF {
            return Ok(0);
        }
        if err != ERROR_IO_PENDING {
            return Err(std::io::Error::from_raw_os_error(err as i32));
        }
    }
    // SAFETY: `ov` was just submitted to `ReadFile` on `handle`; blocking wait

    let done = unsafe { GetOverlappedResult(handle, &ov, &mut transferred, 1) };
    if done == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_HANDLE_EOF {
            return Ok(transferred as usize);
        }
        return Err(std::io::Error::from_raw_os_error(err as i32));
    }
    Ok(transferred as usize)
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn read_overlapped_exact(
    file: &std::fs::File,
    mut out: &mut [u8],
    mut offset: u64,
) -> std::io::Result<()> {
    while !out.is_empty() {
        let n = read_overlapped(file, out, offset)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "short overlapped pack read",
            ));
        }
        out = &mut out[n..];
        offset += n as u64;
    }
    Ok(())
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn open_pak_reader(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OVERLAPPED | FILE_FLAG_RANDOM_ACCESS)
        .open(path)
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn open_pak_writer(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(path)
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const WRITER_SHARDS: usize = 4;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const INDEX_SHARDS: usize = 16;

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const IDX_TAG: &[u8; 8] = b"VICBIDX1";

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) const IDX_REC_SIZE: usize = 16 + 8 + 4 + 4;

#[inline]
pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn pack_shard(key: &[u8; 16]) -> usize {
    key[0] as usize % WRITER_SHARDS
}

#[inline]
pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn index_shard(key: &[u8; 16]) -> usize {
    key[0] as usize & (INDEX_SHARDS - 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct PackLoc {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) shard: u8,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) offset: u64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) blob_len: u32,
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn load_pack_shard(
    dir: &Path,
    shard: usize,
    open_reader: bool,
) -> (Vec<([u8; 16], PackLoc)>, Option<Arc<std::fs::File>>) {
    let pak_path = dir.join(format!("blobs-{shard}.pak"));
    let idx_path = dir.join(format!("blobs-{shard}.idx"));
    let Ok(pak_meta) = std::fs::metadata(&pak_path) else {
        return (Vec::new(), None);
    };
    let pak_len = pak_meta.len();
    let Ok(idx_bytes) = std::fs::read(&idx_path) else {
        return (Vec::new(), None);
    };
    if !idx_bytes.starts_with(IDX_TAG) {
        return (Vec::new(), None);
    }
    let body = &idx_bytes[IDX_TAG.len()..];
    let mut entries = Vec::with_capacity(body.len() / IDX_REC_SIZE);
    for rec in body.chunks_exact(IDX_REC_SIZE) {
        let mut key = [0u8; 16];
        key.copy_from_slice(&rec[..16]);
        let offset = u64::from_le_bytes(rec[16..24].try_into().unwrap());
        let blob_len = u32::from_le_bytes(rec[24..28].try_into().unwrap());
        let valid = blob_len > 0
            && offset
                .checked_add(HEADER as u64)
                .and_then(|end| end.checked_add(u64::from(blob_len)))
                .is_some_and(|end| end <= pak_len);
        if valid {
            entries.push((
                key,
                PackLoc {
                    shard: shard as u8,
                    offset,
                    blob_len,
                },
            ));
        }
    }
    let reader = if open_reader && !entries.is_empty() {
        open_pak_reader(&pak_path).ok().map(Arc::new)
    } else {
        None
    };
    (entries, reader)
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn scan_loose_blob_dir(dir: &Path) -> Vec<[u8; 16]> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut subdirs = Vec::with_capacity(256);
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(s) = name.to_str() else { continue };
        if s.len() == 2 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
            subdirs.push((s.to_owned(), entry.path()));
        }
    }
    if subdirs.is_empty() {
        return Vec::new();
    }
    let threads = 4usize.min(subdirs.len());
    let chunk_size = subdirs.len().div_ceil(threads);
    let mut all = Vec::new();
    std::thread::scope(|scope| {
        let handles: Vec<_> = subdirs
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    let mut local = Vec::new();
                    let mut full = String::with_capacity(32);
                    for (prefix, sub) in chunk {
                        let Ok(files) = std::fs::read_dir(sub) else {
                            continue;
                        };
                        for f in files.flatten() {
                            let fname = f.file_name();
                            let Some(rest) = fname.to_str() else { continue };
                            if rest.len() != 30 {
                                continue;
                            }
                            if !f
                                .metadata()
                                .is_ok_and(|m| m.is_file() && m.len() > HEADER as u64)
                            {
                                continue;
                            }
                            full.clear();
                            full.push_str(prefix);
                            full.push_str(rest);
                            if let Some(key) = parse_hex16(&full) {
                                local.push(key);
                            }
                        }
                    }
                    local
                })
            })
            .collect();
        for h in handles {
            if let Ok(local) = h.join() {
                all.extend(local);
            }
        }
    });
    all
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct PackStore {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) dir: PathBuf,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) pack_index: [RwLock<HashMap<[u8; 16], PackLoc>>; INDEX_SHARDS],
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) existing_loose: [RwLock<HashSet<[u8; 16]>>; INDEX_SHARDS],
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) readers: [RwLock<Option<Arc<std::fs::File>>>; WRITER_SHARDS],
}

impl PackStore {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn open(dir: PathBuf) -> Self {
        let began = Instant::now();
        let mut pack_index: [RwLock<HashMap<[u8; 16], PackLoc>>; INDEX_SHARDS] =
            std::array::from_fn(|_| RwLock::new(HashMap::new()));
        let mut existing_loose: [RwLock<HashSet<[u8; 16]>>; INDEX_SHARDS] =
            std::array::from_fn(|_| RwLock::new(HashSet::new()));
        let mut readers: [RwLock<Option<Arc<std::fs::File>>>; WRITER_SHARDS] =
            std::array::from_fn(|_| RwLock::new(None));

        for shard in 0..WRITER_SHARDS {
            let (entries, reader) = load_pack_shard(&dir, shard, true);
            for (key, loc) in entries {
                pack_index[index_shard(&key)]
                    .get_mut()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key, loc);
            }
            *readers[shard].get_mut().unwrap_or_else(|e| e.into_inner()) = reader;
        }
        let loose = scan_loose_blob_dir(&dir);
        for key in loose {
            existing_loose[index_shard(&key)]
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key);
        }

        let pack_count: usize = pack_index
            .iter_mut()
            .map(|m| m.get_mut().unwrap_or_else(|e| e.into_inner()).len())
            .sum();
        let loose_count: usize = existing_loose
            .iter_mut()
            .map(|s| s.get_mut().unwrap_or_else(|e| e.into_inner()).len())
            .sum();
        if pack_count > 0 || loose_count > 0 {
            tracing::info!(
                pack_blobs = pack_count,
                loose_blobs = loose_count,
                ms = began.elapsed().as_millis() as u64,
                "pipeline blobs: indexed existing cache on disk"
            );
        }

        Self {
            dir,
            pack_index,
            existing_loose,
            readers,
        }
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn has_pack_key(&self, key: &[u8; 16]) -> bool {
        self.pack_index[index_shard(key)]
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(key)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn get_pack_loc(&self, key: &[u8; 16]) -> Option<PackLoc> {
        self.pack_index[index_shard(key)]
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .copied()
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn has_loose_key(&self, key: &[u8; 16]) -> bool {
        self.existing_loose[index_shard(key)]
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(key)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn contains(&self, key: &[u8; 16]) -> bool {
        self.has_pack_key(key) || self.has_loose_key(key)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn insert_pack_batch(&self, entries: &[([u8; 16], PackLoc)]) {
        if entries.is_empty() {
            return;
        }
        if entries.len() == 1 {
            let (k, loc) = entries[0];
            self.pack_index[index_shard(&k)]
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(k, loc);
            return;
        }
        let mut mask = 0u16;
        for &(k, _) in entries {
            mask |= 1u16 << index_shard(&k);
        }
        while mask != 0 {
            let shard = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let mut map = self.pack_index[shard]
                .write()
                .unwrap_or_else(|e| e.into_inner());
            for &(k, loc) in entries {
                if index_shard(&k) == shard {
                    map.insert(k, loc);
                }
            }
        }
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn remove_pack_if_eq(&self, key: &[u8; 16], expected: PackLoc) {
        let mut map = self.pack_index[index_shard(key)]
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if map.get(key) == Some(&expected) {
            map.remove(key);
        }
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn remove_loose(&self, key: &[u8; 16]) {
        self.existing_loose[index_shard(key)]
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn reader_for(&self, shard: usize) -> std::io::Result<Arc<std::fs::File>> {
        if let Some(file) = self.readers[shard]
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            return Ok(Arc::clone(file));
        }
        let mut slot = self.readers[shard]
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(file) = slot.as_ref() {
            return Ok(Arc::clone(file));
        }
        let path = self.dir.join(format!("blobs-{shard}.pak"));
        let file = Arc::new(open_pak_reader(&path)?);
        *slot = Some(Arc::clone(&file));
        Ok(file)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn read_disk(&self, key: &[u8; 16], name: &str) -> Found {
        if let Some(loc) = self.get_pack_loc(key) {
            let _zone = crate::Profiling::zone!("pipeline blob: read");
            let began = Instant::now();
            let shard = usize::from(loc.shard);
            let total = HEADER + loc.blob_len as usize;
            let found = match self.reader_for(shard) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Found::Absent,
                Err(_) => Found::Damaged,
                Ok(file) => {
                    let mut buf = vec![0u8; total];
                    match read_overlapped_exact(&file, &mut buf, loc.offset) {
                        Ok(()) if validate_record(&buf, Some(u64::from(loc.blob_len))) => {
                            Found::Disk(buf)
                        }
                        _ => Found::Damaged,
                    }
                }
            };
            if matches!(found, Found::Damaged | Found::Absent) {
                self.remove_pack_if_eq(key, loc);
            }
            COUNTS.read.add(began.elapsed());
            return found;
        }
        if !self.has_loose_key(key) {
            return Found::Absent;
        }
        let _zone = crate::Profiling::zone!("pipeline blob: read");
        let began = Instant::now();
        let found = match std::fs::read(path_of(&self.dir, name)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Found::Absent,
            Err(_) => Found::Damaged,
            Ok(bytes) => {
                if validate_record(&bytes, None) {
                    Found::Disk(bytes)
                } else {
                    Found::Damaged
                }
            }
        };
        if matches!(found, Found::Damaged | Found::Absent) {
            self.remove_loose(key);
        }
        COUNTS.read.add(began.elapsed());
        found
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) fn store() -> Option<&'static PackStore> {
    static STORE: OnceLock<Option<PackStore>> = OnceLock::new();
    STORE
        .get_or_init(|| entries().map(PackStore::open))
        .as_ref()
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct PendingEntry {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) key: [u8; 16],
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) record: Arc<[u8]>,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) replace: bool,
}

pub(in crate::Graphics::Pipelines::Pipeline::Blobs) struct PackShardWriter {
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) shard: usize,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) pak_path: PathBuf,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) idx_path: PathBuf,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) pak: Option<std::fs::File>,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) idx: Option<std::fs::File>,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) pak_end: u64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) idx_end: u64,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) pak_buf: Vec<u8>,
    pub(in crate::Graphics::Pipelines::Pipeline::Blobs) idx_buf: Vec<u8>,
}

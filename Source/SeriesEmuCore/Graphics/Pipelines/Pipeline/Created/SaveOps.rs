use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Created) const FILE: &str = "created-pipelines.bin";

pub(in crate::Graphics::Pipelines::Pipeline::Created) const TAG: &[u8; 8] = b"VICPSOS1";

pub(in crate::Graphics::Pipelines::Pipeline::Created) const SHADERS_FILE: &str = "created-shaders.bin";

pub(in crate::Graphics::Pipelines::Pipeline::Created) const SHADERS_TAG: &[u8; 8] = b"VICPSHD1";

pub(in crate::Graphics::Pipelines::Pipeline::Created) const QUADS_FILE: &str = "quad-pipelines.txt";

pub(in crate::Graphics::Pipelines::Pipeline::Created) const STAGES: [&str; 8] = [
    "vertex",
    "pixel",
    "domain",
    "hull",
    "geometry",
    "compute",
    "amplification",
    "mesh",
];

pub(in crate::Graphics::Pipelines::Pipeline::Created) const INPUT_LAYOUT: u32 = 12;

pub(crate) struct Record {
    pub(in crate::Graphics::Pipelines::Pipeline::Created) shaders: Vec<u8>,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) count: u8,

    pub(in crate::Graphics::Pipelines::Pipeline::Created) state: Option<Vec<u8>>,
}

impl Record {
    pub(crate) fn new(stream: bool) -> Record {
        Record {
            shaders: Vec::new(),
            count: 0,
            state: stream.then(Vec::new),
        }
    }

    pub(crate) fn shader(&mut self, s: &Shader) {
        let (Some(stage), Ok(hash)) = (
            STAGES.iter().position(|&n| n == s.stage),
            u64::from_str_radix(&s.hash, 16),
        ) else {
            return;
        };
        self.shaders.push(stage as u8);
        self.shaders.extend_from_slice(&hash.to_le_bytes());
        self.count += 1;
    }

    pub(crate) unsafe fn subobject(&mut self, kind: u32, at: *const u8, size: usize) {
        let Some(state) = &mut self.state else { return };
        let mut data = Vec::new();
        if kind == INPUT_LAYOUT {
            // SAFETY: an input layout's description lies at +8; its

            unsafe {
                let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                if layout.pInputElementDescs.is_null() {
                    return;
                }
                let elements = std::slice::from_raw_parts(
                    layout.pInputElementDescs,
                    layout.NumElements as usize,
                );
                data.extend_from_slice(&layout.NumElements.to_le_bytes());
                for e in elements {
                    let name = CStr::from_ptr(e.SemanticName.0.cast()).to_bytes();
                    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
                    data.extend_from_slice(name);
                    for field in [
                        e.SemanticIndex,
                        e.Format.0 as u32,
                        e.InputSlot,
                        e.AlignedByteOffset,
                        e.InputSlotClass.0 as u32,
                        e.InstanceDataStepRate,
                    ] {
                        data.extend_from_slice(&field.to_le_bytes());
                    }
                }
            }
        } else {
            // SAFETY: the caller's subobject; its data begins at +4.
            data.extend_from_slice(unsafe {
                std::slice::from_raw_parts(at.add(4), size.saturating_sub(4))
            });
        }
        state.extend_from_slice(&kind.to_le_bytes());
        state.extend_from_slice(&(data.len() as u32).to_le_bytes());
        state.extend_from_slice(&data);
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Created) fn body(&self) -> Vec<u8> {
        let mut body = vec![self.count];
        body.extend_from_slice(&self.shaders);
        body.push(u8::from(self.state.is_some()));
        body.extend_from_slice(self.state.as_deref().unwrap_or_default());
        body
    }
}

pub(in crate::Graphics::Pipelines::Pipeline) fn parse_hex16(s: &str) -> Option<[u8; 16]> {
    let b = s.as_bytes();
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

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn parse_shader_hash(s: &str) -> Option<u64> {
    (s.len() == 16)
        .then(|| u64::from_str_radix(s, 16).ok())
        .flatten()
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn merge_sets<T: Eq + std::hash::Hash>(target: &mut HashSet<T>, mut incoming: HashSet<T>) {
    if incoming.len() > target.len() {
        std::mem::swap(target, &mut incoming);
    }
    target.extend(incoming);
}

#[derive(Default)]
pub(in crate::Graphics::Pipelines::Pipeline::Created) struct Noted {
    pub(in crate::Graphics::Pipelines::Pipeline::Created) keys: HashSet<[u8; 16]>,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) fresh: Vec<([u8; 16], Vec<u8>)>,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) seeded_pipelines: bool,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) seeded_whole: u64,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) seeded_pipeline_count: usize,

    pub(in crate::Graphics::Pipelines::Pipeline::Created) shaders: HashSet<u64>,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) fresh_shaders: Vec<(u64, Vec<u8>)>,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) seeded_shaders: bool,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) seeded_shaders_whole: u64,

    pub(in crate::Graphics::Pipelines::Pipeline::Created) quads: HashSet<[u8; 16]>,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) fresh_quads: Vec<String>,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) seeded_quads: bool,
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

pub(crate) fn note(key: &str, record: &Record, shaders: &[Arc<Shader>]) {
    if super::super::Blobs::dir().is_none() {
        return;
    }
    let Some(key16) = parse_hex16(key) else {
        return;
    };
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.keys.insert(key16) {
        noted.fresh.push((key16, record.body()));
        for s in shaders {
            if let Some(sh) = parse_shader_hash(&s.hash)
                && noted.shaders.insert(sh)
            {
                noted.fresh_shaders.push((sh, s.container.clone()));
            }
        }
    }
}

pub(crate) fn note_quad(key: &str) {
    if super::super::Blobs::dir().is_none() {
        return;
    }
    let Some(key16) = parse_hex16(key) else {
        return;
    };
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.quads.insert(key16) {
        noted.fresh_quads.push(key.to_owned());
    }
}

pub(crate) fn waiting() -> bool {
    NOTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|n| {
            !n.fresh.is_empty() || !n.fresh_shaders.is_empty() || !n.fresh_quads.is_empty()
        })
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) struct Disk {
    pub(in crate::Graphics::Pipelines::Pipeline::Created) whole: u64,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) pipeline_count: usize,
    pub(in crate::Graphics::Pipelines::Pipeline::Created) shaders_whole: u64,
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) static DISK: Mutex<Option<Disk>> = Mutex::new(None);

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn seed_pipelines(disk_keys: HashSet<[u8; 16]>, whole: u64) {
    let mut guard = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = guard.get_or_insert_with(Noted::default);
    if noted.seeded_pipelines {
        return;
    }
    let on_disk_count = disk_keys.len();
    noted.fresh.retain(|(k, _)| !disk_keys.contains(k));
    merge_sets(&mut noted.keys, disk_keys);
    noted.seeded_pipelines = true;
    noted.seeded_whole = whole;
    noted.seeded_pipeline_count = on_disk_count;
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn seed_shaders(disk_shaders: HashSet<u64>, shaders_whole: u64) {
    let mut guard = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = guard.get_or_insert_with(Noted::default);
    if noted.seeded_shaders {
        return;
    }
    noted
        .fresh_shaders
        .retain(|(h, _)| !disk_shaders.contains(h));
    merge_sets(&mut noted.shaders, disk_shaders);
    noted.seeded_shaders = true;
    noted.seeded_shaders_whole = shaders_whole;
}

pub(crate) fn cache_scanned_pipeline_keys(keys: HashSet<[u8; 16]>, whole: u64) {
    seed_pipelines(keys, whole);
}

pub(crate) fn cache_scanned_quads(quad_keys: &HashSet<String>) {
    let mut disk_quads: HashSet<[u8; 16]> = HashSet::with_capacity(quad_keys.len());
    for k in quad_keys {
        if let Some(k16) = parse_hex16(k) {
            disk_quads.insert(k16);
        }
    }
    let mut guard = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = guard.get_or_insert_with(Noted::default);
    if noted.seeded_quads {
        return;
    }
    noted
        .fresh_quads
        .retain(|k| parse_hex16(k).is_some_and(|k16| !disk_quads.contains(&k16)));
    merge_sets(&mut noted.quads, disk_quads);
    noted.seeded_quads = true;
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn append<K>(
    path: &Path,
    whole: u64,
    tag: &[u8; 8],
    bodies: &[(K, Vec<u8>)],
) -> std::io::Result<u64> {
    let total = usize::from(whole == 0) * tag.len()
        + bodies.iter().map(|(_, b)| 4 + b.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    if whole == 0 {
        out.extend_from_slice(tag);
    }
    for (_, body) in bodies {
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::End(0))?;
    file.write_all(&out)?;
    file.sync_data()?;
    Ok(whole + out.len() as u64)
}

pub(crate) fn save() -> Option<std::io::Result<(usize, usize)>> {
    let dir = super::super::Blobs::dir()?;

    let mut disk_guard = DISK.lock().unwrap_or_else(|e| e.into_inner());
    let (has_work, need_pipelines, need_shaders, need_quads) = {
        let guard = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        let noted = guard.as_ref()?;
        let has_work = !noted.fresh.is_empty()
            || !noted.fresh_shaders.is_empty()
            || !noted.fresh_quads.is_empty();
        (
            has_work,
            !noted.seeded_pipelines,
            !noted.seeded_shaders,
            !noted.seeded_quads,
        )
    };
    if !has_work {
        return None;
    }

    if need_pipelines {
        let raw: Arc<[u8]> = Arc::from(std::fs::read(dir.join(FILE)).unwrap_or_default());
        let (records, whole) = parse(raw);
        let mut disk_keys = HashSet::with_capacity(records.len());
        for rec in &records {
            if let Some(k16) = parse_hex16(&rec.key()) {
                disk_keys.insert(k16);
            }
        }
        seed_pipelines(disk_keys, whole);
    }
    if need_shaders {
        let mut disk_shaders = HashSet::new();
        let shaders_whole = visit_shaders(
            &std::fs::read(dir.join(SHADERS_FILE)).unwrap_or_default(),
            |hash, _| {
                if let Some(sh) = parse_shader_hash(&hash.to_hex()[..16]) {
                    disk_shaders.insert(sh);
                }
            },
        );
        seed_shaders(disk_shaders, shaders_whole);
    }
    if need_quads {
        cache_scanned_quads(&quads());
    }

    let (new, new_shaders, new_quads, seeded_whole, seeded_count, seeded_shaders_whole) = {
        let mut guard = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        let noted = guard.as_mut()?;
        (
            std::mem::take(&mut noted.fresh),
            std::mem::take(&mut noted.fresh_shaders),
            std::mem::take(&mut noted.fresh_quads),
            noted.seeded_whole,
            noted.seeded_pipeline_count,
            noted.seeded_shaders_whole,
        )
    };
    let disk = disk_guard.get_or_insert_with(|| Disk {
        whole: seeded_whole,
        pipeline_count: seeded_count,
        shaders_whole: seeded_shaders_whole,
    });
    if new.is_empty() && new_shaders.is_empty() && new_quads.is_empty() {
        return None;
    }

    let put_back = |new_shaders: Vec<(u64, Vec<u8>)>,
                    new: Vec<([u8; 16], Vec<u8>)>,
                    new_quads: Vec<String>| {
        if let Some(noted) = NOTED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            noted.fresh_shaders.extend(new_shaders);
            noted.fresh.extend(new);
            noted.fresh_quads.extend(new_quads);
        }
    };
    if !new_shaders.is_empty() {
        match append(
            &dir.join(SHADERS_FILE),
            disk.shaders_whole,
            SHADERS_TAG,
            &new_shaders,
        ) {
            Ok(whole) => disk.shaders_whole = whole,
            Err(e) => {
                put_back(new_shaders, new, new_quads);
                return Some(Err(e));
            }
        }
    }
    if !new.is_empty() {
        match append(&dir.join(FILE), disk.whole, TAG, &new) {
            Ok(whole) => {
                disk.whole = whole;
                disk.pipeline_count += new.len();
            }
            Err(e) => {
                put_back(Vec::new(), new, new_quads);
                return Some(Err(e));
            }
        }
    }
    let count = new.len();
    if !new_quads.is_empty() {
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(QUADS_FILE))
            .and_then(|mut file| {
                file.write_all(
                    new_quads
                        .iter()
                        .map(|key| format!("{key}\n"))
                        .collect::<String>()
                        .as_bytes(),
                )
            });
        if let Err(e) = written {
            put_back(Vec::new(), Vec::new(), new_quads);
            return Some(Err(e));
        }
    }
    Some(Ok((count, disk.pipeline_count)))
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn scan_shader_entries<'a>(bytes: &'a [u8]) -> (Vec<(u64, &'a [u8])>, u64) {
    if !bytes.starts_with(SHADERS_TAG) {
        return (Vec::new(), 0);
    }
    let mut at = Reader::new(bytes, SHADERS_TAG.len());
    let mut whole = SHADERS_TAG.len();
    let mut entries = Vec::new();
    while let Some((offset, container)) = at.u32().and_then(|len| {
        let (start, end) = at.take_range(len as usize)?;
        Some((start as u64, &bytes[start..end]))
    }) {
        whole += 4 + container.len();
        entries.push((offset, container));
    }
    (entries, whole as u64)
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn hash_shader_entries<'a>(entries: &[(u64, &'a [u8])]) -> Vec<(blake3::Hash, u64, &'a [u8])> {
    if entries.is_empty() {
        return Vec::new();
    }
    let logical = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    let threads = (logical / 2).clamp(1, 8);
    if threads <= 1 || entries.len() < 32 {
        return entries
            .iter()
            .map(|&(off, c)| (blake3::hash(c), off, c))
            .collect();
    }
    let workers = threads.min(entries.len());
    let chunk_size = entries.len().div_ceil(workers);
    let mut out = Vec::with_capacity(entries.len());
    std::thread::scope(|scope| {
        let handles: Vec<_> = entries
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    // SAFETY: plain thread priority call on our own worker thread.
                    unsafe {
                        use windows::Win32::System::Threading::*;
                        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                    chunk
                        .iter()
                        .map(|&(off, c)| (blake3::hash(c), off, c))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for h in handles {
            if let Ok(part) = h.join() {
                out.extend(part);
            }
        }
    });
    out
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn visit_shaders<'a>(bytes: &'a [u8], mut visit: impl FnMut(blake3::Hash, &'a [u8])) -> u64 {
    let (entries, whole) = scan_shader_entries(bytes);
    for (hash, _, container) in hash_shader_entries(&entries) {
        visit(hash, container);
    }
    whole
}

pub(crate) fn container_bytes() -> Vec<u8> {
    super::super::Blobs::dir()
        .and_then(|dir| std::fs::read(dir.join(SHADERS_FILE)).ok())
        .unwrap_or_default()
}

pub(crate) struct ShaderDiskIndex {
    pub(in crate::Graphics::Pipelines::Pipeline::Created) entries: HashMap<u64, (blake3::Hash, u64, u32)>,
}

impl ShaderDiskIndex {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn resolve_lazy(
        &self,
        file: &mut Option<std::fs::File>,
        stage: &'static str,
        short: &str,
    ) -> Option<Arc<Shader>> {
        let key = parse_shader_hash(short)?;
        let &(full, offset, len) = self.entries.get(&key)?;
        if let Some(existing) = super::super::find_shader(full) {
            return Some(existing);
        }
        if file.is_none() {
            let path = super::super::Blobs::dir()?.join(SHADERS_FILE);
            *file = Some(std::fs::File::open(path).ok()?);
        }
        let f = file.as_mut()?;
        f.seek(SeekFrom::Start(offset)).ok()?;
        let mut buf = vec![0u8; len as usize];
        f.read_exact(&mut buf).ok()?;
        if blake3::hash(&buf) != full {
            return None;
        }
        Some(super::super::shader_hashed(stage, &buf, full))
    }
}

pub(crate) struct ListedShaders<'a>(
    pub(in crate::Graphics::Pipelines::Pipeline::Created) HashMap<String, (blake3::Hash, &'a [u8], Option<Arc<Shader>>, u64)>,
);

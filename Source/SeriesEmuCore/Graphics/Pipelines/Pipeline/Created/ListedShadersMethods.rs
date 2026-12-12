use super::*;

impl<'a> ListedShaders<'a> {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        let (raw_entries, _) = scan_shader_entries(bytes);
        let hashed = hash_shader_entries(&raw_entries);
        let mut entries = HashMap::with_capacity(hashed.len());
        for (full, offset, container) in hashed {
            entries.insert(
                full.to_hex()[..16].to_owned(),
                (full, container, None, offset),
            );
        }
        Self(entries)
    }

    pub(crate) fn new_and_cache_disk(bytes: &'a [u8]) -> Self {
        let (raw_entries, whole) = scan_shader_entries(bytes);
        let hashed = hash_shader_entries(&raw_entries);
        let mut entries = HashMap::with_capacity(hashed.len());
        let mut disk_shaders = HashSet::with_capacity(hashed.len());
        for (full, offset, container) in hashed {
            let short = full.to_hex()[..16].to_owned();
            if let Some(sh) = parse_shader_hash(&short) {
                disk_shaders.insert(sh);
            }
            entries.insert(short, (full, container, None, offset));
        }
        seed_shaders(disk_shaders, whole);
        Self(entries)
    }

    pub(crate) fn contains(&self, short: &str) -> bool {
        self.0.contains_key(short)
    }

    pub(crate) fn resolve(&mut self, stage: &'static str, short: &str) -> Option<Arc<Shader>> {
        let (full, bytes, held, _) = self.0.get_mut(short)?;
        Some(
            held.get_or_insert_with(|| super::super::shader_hashed(stage, bytes, *full))
                .clone(),
        )
    }

    pub(crate) fn into_disk_index(self) -> ShaderDiskIndex {
        let mut entries = HashMap::with_capacity(self.0.len());
        for (short, (full, slice, _, offset)) in self.0 {
            if let (Some(sh), Ok(len)) = (parse_shader_hash(&short), u32::try_from(slice.len())) {
                entries.insert(sh, (full, offset, len));
            }
        }
        ShaderDiskIndex { entries }
    }
}

pub(crate) fn quads() -> HashSet<String> {
    let Some(dir) = super::super::Blobs::dir() else {
        return HashSet::new();
    };
    let listed = std::fs::read_to_string(dir.join(QUADS_FILE)).unwrap_or_default();
    listed
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) struct Listed {
    pub(crate) shaders: Vec<(&'static str, String)>,

    pub(in crate::Graphics::Pipelines::Pipeline::Created) raw: Arc<[u8]>,

    pub(in crate::Graphics::Pipelines::Pipeline::Created) state: Option<Vec<(u32, usize, usize)>>,

    pub(crate) body_offset: u64,
    pub(crate) body_len: u32,
}

impl Listed {
    pub(crate) fn graphics(&self) -> Option<Box<GraphicsState>> {
        let mut graphics = Box::new(GraphicsState::default());
        for &(kind, start, end) in self.state.as_ref()? {
            let data = &self.raw[start..end];
            if kind == INPUT_LAYOUT {
                let Some((names, elements)) = input_layout(data) else {
                    continue;
                };
                let layout = D3D12_INPUT_LAYOUT_DESC {
                    pInputElementDescs: elements.as_ptr(),
                    NumElements: elements.len() as u32,
                };
                let mut subobject = [0u64; 3];
                subobject[0] = u64::from(kind);
                // SAFETY: the layout fits at +8 of the 24 bytes; the state

                unsafe {
                    subobject
                        .as_mut_ptr()
                        .cast::<u8>()
                        .add(8)
                        .cast::<D3D12_INPUT_LAYOUT_DESC>()
                        .write_unaligned(layout);
                    graphics.read(kind, subobject.as_ptr().cast());
                }
                drop(names);
            } else {
                let mut subobject = [0u8; 4 + 336];
                subobject[..4].copy_from_slice(&kind.to_le_bytes());
                let len = data.len().min(336);
                subobject[4..4 + len].copy_from_slice(&data[..len]);
                // SAFETY: a whole subobject of any type the state reads.
                unsafe { graphics.read(kind, subobject.as_ptr()) };
            }
        }
        Some(graphics)
    }

    pub(crate) fn key(&self) -> String {
        super::super::Make::key_of(
            self.shaders
                .iter()
                .map(|(stage, hash)| (*stage, hash.as_str())),
            self.graphics().as_deref(),
        )
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn input_layout(data: &[u8]) -> Option<(Vec<CString>, Vec<D3D12_INPUT_ELEMENT_DESC>)> {
    let mut at = Reader::new(data, 0);
    let count = at.u32()?;
    let mut names = Vec::new();
    let mut fields = Vec::new();
    for _ in 0..count {
        let len = at.u32()? as usize;
        names.push(CString::new(at.bytes(len)?).ok()?);
        fields.push([
            at.u32()?,
            at.u32()?,
            at.u32()?,
            at.u32()?,
            at.u32()?,
            at.u32()?,
        ]);
    }
    let elements = names
        .iter()
        .zip(fields)
        .map(|(name, f)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(name.as_ptr().cast()),
            SemanticIndex: f[0],
            Format: DXGI_FORMAT(f[1] as i32),
            InputSlot: f[2],
            AlignedByteOffset: f[3],
            InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
            InstanceDataStepRate: f[5],
        })
        .collect();
    Some((names, elements))
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) struct Reader<'a> {
    pub(in crate::Graphics::Pipelines::Pipeline::Created) buf: &'a [u8],
    pub(in crate::Graphics::Pipelines::Pipeline::Created) pos: usize,
}

impl<'a> Reader<'a> {
    pub(in crate::Graphics::Pipelines::Pipeline::Created) fn new(buf: &'a [u8], pos: usize) -> Self {
        Self { buf, pos }
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Created) fn is_empty(&self) -> bool {
        self.pos >= self.buf.len()
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Created) fn take_range(&mut self, len: usize) -> Option<(usize, usize)> {
        let end = self.pos.checked_add(len)?;
        if end > self.buf.len() {
            return None;
        }
        let start = self.pos;
        self.pos = end;
        Some((start, end))
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Created) fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (start, end) = self.take_range(len)?;
        Some(&self.buf[start..end])
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Created) fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Created) fn u32(&mut self) -> Option<u32> {
        self.bytes(4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Created) fn u64(&mut self) -> Option<u64> {
        self.bytes(8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_le_bytes)
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn listed(raw: &Arc<[u8]>, body_start: usize, body_end: usize) -> Option<Listed> {
    let mut at = Reader::new(&raw[..body_end], body_start);
    let count = usize::from(at.u8()?);
    let mut shaders = Vec::with_capacity(count);
    for _ in 0..count {
        let stage = *STAGES.get(usize::from(at.u8()?))?;
        shaders.push((stage, format!("{:016x}", at.u64()?)));
    }
    let state = match at.u8()? {
        0 => None,
        _ => {
            let mut state = Vec::with_capacity(12);
            while !at.is_empty() {
                let kind = at.u32()?;
                let len = at.u32()? as usize;
                let (start, end) = at.take_range(len)?;
                state.push((kind, start, end));
            }
            Some(state)
        }
    };
    Some(Listed {
        shaders,
        raw: Arc::clone(raw),
        state,
        body_offset: body_start as u64,
        body_len: u32::try_from(body_end - body_start).ok()?,
    })
}

pub(crate) fn open_pipelines_file() -> Option<std::fs::File> {
    let dir = super::super::Blobs::dir()?;
    std::fs::File::open(dir.join(FILE)).ok()
}

pub(crate) fn read_listed_at(file: &mut std::fs::File, offset: u64, len: u32) -> Option<Listed> {
    if len == 0 || len > 16 * 1024 * 1024 {
        return None;
    }
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = vec![0u8; len as usize];
    file.read_exact(&mut buf).ok()?;
    let raw: Arc<[u8]> = Arc::from(buf);
    listed(&raw, 0, raw.len())
}

pub(in crate::Graphics::Pipelines::Pipeline::Created) fn parse(bytes: Arc<[u8]>) -> (Vec<Listed>, u64) {
    let mut records = Vec::new();
    if !bytes.starts_with(TAG) {
        return (records, 0);
    }
    let mut at = Reader::new(&bytes, TAG.len());
    let mut whole = TAG.len();
    while let Some((len, record)) = at
        .u32()
        .and_then(|len| Some((len, at.take_range(len as usize)?)))
        .and_then(|(len, (start, end))| listed(&bytes, start, end).map(|l| (len, l)))
    {
        whole += 4 + len as usize;
        records.push(record);
    }
    (records, whole as u64)
}

pub(crate) fn list_with_whole() -> (Vec<Listed>, u64) {
    let Some(dir) = super::super::Blobs::dir() else {
        return (Vec::new(), 0);
    };
    let raw: Arc<[u8]> = Arc::from(std::fs::read(dir.join(FILE)).unwrap_or_default());
    parse(raw)
}

#[allow(dead_code)]
pub(crate) fn list() -> Vec<Listed> {
    list_with_whole().0
}

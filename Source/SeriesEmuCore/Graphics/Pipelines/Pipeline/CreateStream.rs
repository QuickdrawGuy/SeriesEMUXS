use super::*;

pub(crate) fn host_pipeline<'a>(this: This) -> Option<&'a Host::HostPipeline> {
    if this.is_null() {
        return None;
    }
    Make::ready(&pipeline(this).host)
}

pub(crate) fn quad_pipeline<'a>(this: This) -> Option<&'a Host::HostPipeline> {
    if this.is_null() {
        return None;
    }
    let p = pipeline(this);
    Make::ready(
        p.quad
            .get_or_init(|| Make::shared(Make::Pending::quad_of(&p.host))),
    )
}

pub(crate) fn making() -> u64 {
    Make::waiting()
}

pub(in crate::Graphics::Pipelines::Pipeline) fn parse_skip_hashes(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
        .filter_map(|hash| {
            if hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                Some(hash.to_ascii_lowercase())
            } else {
                tracing::warn!(
                    hash,
                    "skip pipelines: expects 16-digit shader hashes, this one is ignored"
                );
                None
            }
        })
        .collect()
}

pub(in crate::Graphics::Pipelines::Pipeline) fn skipped_shader(shaders: &[Arc<Shader>]) -> Option<&str> {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    let hashes = HASHES.get_or_init(|| {
        let value = Err::<String, std::env::VarError>(std::env::VarError::NotPresent).unwrap_or_default();
        parse_skip_hashes(&value)
    });
    if hashes.is_empty() {
        return None;
    }
    shaders
        .iter()
        .find(|shader| hashes.contains(&shader.hash))
        .map(|shader| shader.hash.as_str())
}

pub(crate) fn is_skipped(this: This) -> bool {
    !this.is_null() && skipped_shader(&pipeline(this).shaders).is_some()
}

pub(in crate::Graphics::Pipelines::Pipeline) fn copy(stage: &'static str, code: &Bytecode) -> Option<Arc<Shader>> {
    if code.code.is_null() || code.size == 0 {
        return None;
    }
    // SAFETY: the title passes `size` bytes of shader code.
    Some(shader(stage, unsafe {
        std::slice::from_raw_parts(code.code, code.size)
    }))
}

pub(in crate::Graphics::Pipelines::Pipeline) fn hand_out(
    shaders: Vec<Arc<Shader>>,
    graphics: Option<Box<Host::GraphicsState>>,
    mut record: Created::Record,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::trace!(?shaders, "pipeline: created");
    let host = Make::Pending::new(shaders.clone(), graphics);
    let builder = of_builder(&shaders);

    let host = if builder || shaders.is_empty() {
        Arc::new(host)
    } else {
        for s in &shaders {
            record.shader(s);
        }
        Created::note(host.key(), &record, &shaders);
        Make::created(host)
    };
    let quad = OnceLock::new();
    let pipeline = Box::new(Pipeline {
        object: Object::new(&FUNCTIONS),
        packet: [0; 8],
        host,
        quad,
        builder,
        shaders,
        bound: std::sync::atomic::AtomicBool::new(false),
    });
    ComObjects::hand_out(PIPELINE, pipeline, iid, &PIPELINE_IIDS, out)
}

pub(crate) extern "system" fn create_graphics(
    _: This,
    desc: *const GraphicsHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let stages = GRAPHICS_STAGES.iter().zip(&desc.stages);
    let shaders = stages.filter_map(|(s, c)| copy(s, c)).collect();
    hand_out(shaders, None, Created::Record::new(false), iid, out)
}

pub(crate) extern "system" fn create_compute(
    _: This,
    desc: *const ComputeHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    hand_out(
        copy("compute", &desc.stage).into_iter().collect(),
        None,
        Created::Record::new(false),
        iid,
        out,
    )
}

pub(crate) extern "system" fn create_compute_x(
    this: This,
    desc: *const ComputeHead,
    _extensions: u32,
    _extended: *const u8,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    create_compute(this, desc, iid, out)
}

#[repr(C)]
pub(crate) struct StreamDesc {
    pub(in crate::Graphics::Pipelines::Pipeline) size: usize,
    pub(in crate::Graphics::Pipelines::Pipeline) stream: *const u8,
}

pub(in crate::Graphics::Pipelines::Pipeline) fn subobject(kind: u32) -> Option<(usize, Option<&'static str>)> {
    let stage = |name| Some((24, Some(name)));
    match kind {
        1 => stage("vertex"),
        2 => stage("pixel"),
        3 => stage("domain"),
        4 => stage("hull"),
        5 => stage("geometry"),
        6 => stage("compute"),
        23 => stage("amplification"),
        24 => stage("mesh"),
        0 => Some((16, None)),
        12 | 19 => Some((24, None)),
        7 | 15 => Some((40, None)),
        8 => Some((336, None)),
        10 => Some((48, None)),
        11 => Some((56, None)),
        17 => Some((16, None)),
        21 => Some((64, None)),
        22 => Some((32, None)),
        9 | 13 | 14 | 16 | 18 | 20 => Some((8, None)),
        _ => None,
    }
}

pub(crate) extern "system" fn create_stream(
    _: This,
    desc: *const StreamDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    if desc.stream.is_null() {
        return E_INVALIDARG;
    }
    let mut shaders = Vec::new();
    let mut graphics = Host::GraphicsState::default();
    let mut record = Created::Record::new(true);
    let mut at = 0;
    while at + 8 <= desc.size {
        // SAFETY: inside the stream the title passes.
        let kind = unsafe { desc.stream.add(at).cast::<u32>().read_unaligned() };
        let Some((size, stage)) = subobject(kind) else {
            tracing::warn!(
                kind,
                at,
                "pipeline subobject: of unknown size, the rest of the description is ignored"
            );
            break;
        };
        if let Some(stage) = stage {
            // SAFETY: a shader subobject has its bytecode at +8.
            let code = unsafe { &*desc.stream.add(at + 8).cast::<Bytecode>() };
            shaders.extend(copy(stage, code));
        }
        // SAFETY: a whole subobject of this kind, `size` bytes, lies at `at`.
        unsafe {
            if graphics.read(kind, desc.stream.add(at)) {
                record.subobject(kind, desc.stream.add(at), size);
            }
        }
        at += size;
    }
    hand_out(shaders, Some(Box::new(graphics)), record, iid, out)
}

pub(in crate::Graphics::Pipelines::Pipeline) extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = ComObjects::is(iid, &PIPELINE_IIDS).then_some(this);
    ComObjects::answer(PIPELINE, iid, found, out)
}

pub(in crate::Graphics::Pipelines::Pipeline) extern "system" fn release(this: This) -> u32 {
    ComObjects::release_boxed::<Pipeline>(this)
}

pub(in crate::Graphics::Pipelines::Pipeline) static FUNCTIONS: Table<24> = {
    let mut f = ComObjects::d3d12_object(ComObjects::missing_table::<PIPELINE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = ComObjects::parent_device as *const ();
    Table(f)
};

pub(crate) fn save_lists_soon() {
    Blobs::save_soon();
}

pub(crate) fn removal_note() -> String {
    Blobs::removal_note()
}

pub fn stacks_at_stall(dump: fn()) {
    crate::Graphics::Stall::stacks_with(dump);
}

pub fn use_pipeline_cache(dir: std::path::PathBuf) {
    Blobs::use_pipeline_cache(dir);
}

pub fn feed_watchdog_at(at: usize) {
    Make::feed_watchdog_at(at);
}

pub fn holding_input() -> bool {
    Make::holding_input()
}

pub fn wait_until_all_made() {
    Make::wait_until_all_made();
}

pub(crate) fn prepare_host() {
    Blobs::prepare_host();
}

pub fn save_pipeline_cache() {
    Blobs::end();
    Blobs::save_created();
}

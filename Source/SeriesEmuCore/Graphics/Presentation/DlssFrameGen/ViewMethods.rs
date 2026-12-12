use super::*;

pub fn prepare() -> Vec<String> {
    if ASKED.load(Relaxed) == 0 {
        let env_fg = env_var(Some(crate::System::LaunchOptions::LaunchOption::FrameGenOn));
        let env_x = env_var(Some(crate::System::LaunchOptions::LaunchOption::FrameGenMultiplier));
        if let Some(count) = parse_env_framegen_count(env_fg.as_deref(), env_x.as_deref()) {
            ASKED.store(count.min(MOST_GENERATED), Relaxed);
        }
    }
    let mut lines = Vec::new();
    for generator in Generator::ALL {
        let found = OFFERED[generator.index()]
            .get_or_init(|| match generator {
                Generator::Dlss => available_dlss(),
                Generator::Fsr => available_fsr(),
                Generator::Mvfg => available_mvfg(),
            })
            .clone();
        let name = generator.name();
        lines.push(match found {
            Ok(most) => format!(
                "frame generation by {name} available: at most {most} generated to each frame of the title ({}x){}",
                most + 1,
                match generator {
                    Generator::Dlss => CAPPED_8GB_NOTE.get().map_or(String::new(), |note| format!(" ({note})")),
                    Generator::Mvfg => String::new(),
                    Generator::Fsr => format!("; versions {}", FSR_VERSIONS.get().map_or(String::new(), |v| v.join(", "))),
                }
            ),
            Err(why) => format!("frame generation by {name} not there: {why}"),
        });
    }
    let ((generator, start), asked) = (wanted(), asked());
    let name = generator.name();
    lines.push(format!(
        "frame generation {}; changed in runtime menu, made at the first present it is on for",
        match start {
            0 => "off at the start".to_owned(),
            n if n < asked => format!(
                "by {name} at the start, {n} generated to each frame ({}x; asked {}x)",
                n + 1,
                asked + 1
            ),
            n => format!(
                "by {name} at the start, {n} generated to each frame ({}x)",
                n + 1
            ),
        },
    ));
    lines
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn available_dlss() -> Result<u32, String> {
    if !crate::Graphics::Device::is_discrete_nvidia() {
        return Err("host adapter is not a discrete NVIDIA GPU".to_owned());
    }
    let ngx = crate::Graphics::Dlss::ngx().ok_or("NGX is not ready (DLSS's line says why)")?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let _held = crate::Graphics::Dlss::lock();
    let mut caps = std::ptr::null_mut();
    // SAFETY: the core's export; it writes the map's pointer.
    let result = unsafe { (ngx.capability)(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!("NGX gave no capability parameters ({result:#x})"));
    }
    let map = Map {
        params: caps,
        layout: ngx.layout,
    };
    let available = map.get_i32(c"FrameGeneration.Available");
    let old_driver = map.get_i32(c"FrameGeneration.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"FrameGeneration.FeatureInitResult");
    let driver = (
        map.get_u32(c"FrameGeneration.MinDriverVersionMajor"),
        map.get_u32(c"FrameGeneration.MinDriverVersionMinor"),
    );
    let most = map.get_u32(c"DLSSG.MultiFrameCountMax");
    // SAFETY: a map from the capability call, which the caller destroys.
    unsafe { (ngx.destroy)(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err(format!(
            "frame generation needs a newer driver (at least {:?}.{:?})",
            driver.0, driver.1
        ));
    }
    if available != Some(1) {
        return Err(format!(
            "frame generation is not available (FrameGeneration.Available {available:?}, FeatureInitResult \
             {init_result:?}; place nvngx_dlssg.dll in nvidia-sdk\\)"
        ));
    }
    let raw_most = most.unwrap_or(1);
    let vram_mb = crate::Graphics::Host::host().and_then(dedicated_vram_mb);
    let no_8gb_cap =
        env_var(Some(crate::System::LaunchOptions::LaunchOption::FrameGenNo8GbCap)).is_some_and(|v| v.trim() == "1");
    let (effective, capped) = cap_dlssg_count(raw_most, vram_mb, no_8gb_cap);
    tracing::info!(
        raw_multi_frame_count_max = ?most,
        effective_max_generated = effective,
        effective_max_x = effective + 1,
        vram_mb = vram_mb.unwrap_or(0),
        capped_by_8gb = capped,
        no_8gb_cap,
        "DLSS frame generation capabilities"
    );
    if capped {
        let mb = vram_mb.unwrap_or(0);
        let note = format!(
            "8 GB VRAM 2x safety cap active: {mb} MiB < 8.5 GiB, capped from {}x to 2x",
            raw_most.clamp(1, MOST_GENERATED) + 1
        );
        tracing::info!(
            vram_mb = mb,
            hardware_max_x = raw_most.clamp(1, MOST_GENERATED) + 1,
            headroom_mb = fg_vram_headroom_bytes(Generator::Dlss) >> 20,
            "DLSS frame generation: {note}"
        );
        let _ = CAPPED_8GB_NOTE.set(note);
    }
    Ok(effective)
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn available_mvfg() -> Result<u32, String> {
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    Ok(crate::Graphics::Mvfg::MOST)
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn available_fsr() -> Result<u32, String> {
    crate::Graphics::Ffx::prepare()
        .map_err(|why| format!("AMD's FidelityFX runtime is not there: {why}"))?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let versions: Vec<String> = crate::Graphics::Ffx::versions(crate::Graphics::Ffx::CREATE_FRAMEGENERATION)
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    if versions.is_empty() {
        return Err("AMD's FidelityFX runtime offers no frame generation on this card".to_owned());
    }
    let _ = FSR_VERSIONS.set(versions);
    Ok(FSR_MOST)
}

pub(crate) struct Dispatched {
    pub depth: This,
    pub vectors: This,
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub vectors_scale: [f32; 2],

    pub jitter: [f32; 2],
    pub reset: bool,

    pub planes: [f32; 2],
    pub fov: f32,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
    pub vectors_at_output: bool,
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct InputCopies {
    pub(in crate::Graphics::Presentation::DlssFrameGen) depth: ID3D12Resource,
    pub(in crate::Graphics::Presentation::DlssFrameGen) vectors: ID3D12Resource,

    pub(in crate::Graphics::Presentation::DlssFrameGen) made_for: [(u64, u32, i32); 2],
}

pub(in crate::Graphics::Presentation::DlssFrameGen) struct Inputs {
    pub(in crate::Graphics::Presentation::DlssFrameGen) copies: Arc<InputCopies>,
    pub(in crate::Graphics::Presentation::DlssFrameGen) render: [u32; 2],

    pub(in crate::Graphics::Presentation::DlssFrameGen) vectors_size: [u32; 2],
    pub(in crate::Graphics::Presentation::DlssFrameGen) vectors_scale: [f32; 2],
    pub(in crate::Graphics::Presentation::DlssFrameGen) jitter: [f32; 2],
    pub(in crate::Graphics::Presentation::DlssFrameGen) reset: bool,
    pub(in crate::Graphics::Presentation::DlssFrameGen) planes: [f32; 2],
    pub(in crate::Graphics::Presentation::DlssFrameGen) fov: f32,
    pub(in crate::Graphics::Presentation::DlssFrameGen) depth_inverted: bool,
    pub(in crate::Graphics::Presentation::DlssFrameGen) vectors_jittered: bool,
    pub(in crate::Graphics::Presentation::DlssFrameGen) vectors_at_output: bool,
    pub(in crate::Graphics::Presentation::DlssFrameGen) camera: Option<Camera>,
}

pub(in crate::Graphics::Presentation::DlssFrameGen) static COPIES: Mutex<Option<Arc<InputCopies>>> = Mutex::new(None);

pub(in crate::Graphics::Presentation::DlssFrameGen) static PENDING: Mutex<Vec<(usize, Inputs)>> = Mutex::new(Vec::new());

pub(in crate::Graphics::Presentation::DlssFrameGen) static PENDING_ANY: AtomicBool = AtomicBool::new(false);

pub(in crate::Graphics::Presentation::DlssFrameGen) static SUBMITTED: Mutex<Option<Inputs>> = Mutex::new(None);

pub(in crate::Graphics::Presentation::DlssFrameGen) static GENERATED: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

pub(in crate::Graphics::Presentation::DlssFrameGen) static PRESENTED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static TITLE_FRAMES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static FAILED: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

pub(in crate::Graphics::Presentation::DlssFrameGen) static NO_INPUTS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static NO_CAMERA: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static STEPPED_ASIDE: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static VRAM_GUARDED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static RESETS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static LATE: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static DROPPED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static COPIED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static UNSUBMITTED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static FEATURES: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

pub(in crate::Graphics::Presentation::DlssFrameGen) static COPIES_MADE: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) fn describe(texture: &ID3D12Resource) -> (D3D12_RESOURCE_DESC, (u64, u32, i32)) {
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    (desc, (desc.Width, desc.Height, desc.Format.0))
}

pub(crate) fn texture(
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let host = crate::Graphics::Host::host()?;
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    match unsafe {
        host.device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            desc,
            state,
            None,
            &mut made,
        )
    } {
        Ok(()) => made.inspect(|t| {
            crate::Graphics::HostMemory::committed(crate::Graphics::HostMemory::Pool::FrameGen, &heap, t);
            crate::Graphics::Residency::set_resource(
                &host.device,
                t,
                crate::Graphics::Residency::Priority::Critical,
            );
        }),
        Err(e) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    error = %e,
                    width = desc.Width,
                    height = desc.Height,
                    format = desc.Format.0,
                    "frame generation: a texture of ours could not be made (said once)"
                );
            }
            None
        }
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn input_copies(depth: &ID3D12Resource, vectors: &ID3D12Resource) -> Option<Arc<InputCopies>> {
    let (depth_desc, depth_key) = describe(depth);
    let (vectors_desc, vectors_key) = describe(vectors);
    let mut slot = held(&COPIES);
    if let Some(copies) = slot
        .as_ref()
        .filter(|c| c.made_for == [depth_key, vectors_key])
    {
        return Some(copies.clone());
    }

    let like = |mut desc: D3D12_RESOURCE_DESC| {
        desc.Alignment = 0;
        desc.Flags &= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        desc
    };
    let made = Arc::new(InputCopies {
        depth: texture(&like(depth_desc), INPUT_REST)?,
        vectors: texture(&like(vectors_desc), INPUT_REST)?,
        made_for: [depth_key, vectors_key],
    });
    COPIES_MADE.fetch_add(1, Relaxed);
    tracing::debug!(
        depth = format_args!("{}x{} format {}", depth_key.0, depth_key.1, depth_key.2),
        motion_vectors = format_args!(
            "{}x{} format {}",
            vectors_key.0, vectors_key.1, vectors_key.2
        ),
        "frame generation: copies of the frame's depth and motion vectors made"
    );
    *slot = Some(made.clone());
    Some(made)
}

pub(crate) fn dispatched(list: &HostList, title_list: This, d: &Dispatched) {
    if generated_each() == 0 {
        return;
    }
    let _zone = crate::Profiling::zone!("frame generation: copy the frame's inputs");
    let (Some(depth), Some(vectors)) = (
        crate::Graphics::Resource::host_resource(d.depth),
        crate::Graphics::Resource::host_resource(d.vectors),
    ) else {
        return;
    };
    let Some(copies) = input_copies(depth, vectors) else {
        return;
    };
    const COPY_SOURCE: u32 = 0x800;
    crate::Graphics::List::uses(list, d.depth, COPY_SOURCE);
    crate::Graphics::List::uses(list, d.vectors, COPY_SOURCE);
    // SAFETY: an open host list; app two textures in the layouts

    unsafe {
        list.list.ResourceBarrier(&[
            transition(&copies.depth, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&copies.vectors, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
        ]);
        list.list.CopyResource(&copies.depth, depth);
        list.list.CopyResource(&copies.vectors, vectors);
        list.list.ResourceBarrier(&[
            transition(&copies.depth, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
            transition(&copies.vectors, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
        ]);
    }
    list.hold(Box::new(copies.clone()));
    COPIED.fetch_add(1, Relaxed);
    let inputs = Inputs {
        copies,
        render: d.render,
        vectors_size: if d.vectors_at_output {
            d.upscale
        } else {
            d.render
        },
        vectors_scale: d.vectors_scale,
        jitter: d.jitter,
        reset: d.reset,
        planes: d.planes,
        fov: d.fov,
        depth_inverted: d.depth_inverted,
        vectors_jittered: d.vectors_jittered,
        vectors_at_output: d.vectors_at_output,
        camera: CAMERA_SOURCE.get().and_then(|read| read()),
    };
    let key = title_list as usize;
    let mut pending = held(&PENDING);

    pending.retain(|(k, _)| *k != key);
    if pending.len() >= 8 {
        pending.remove(0);
        UNSUBMITTED.fetch_add(1, Relaxed);
    }
    pending.push((key, inputs));
    PENDING_ANY.store(true, Relaxed);
}

/// The frame-generation inputs recorded in `lists`, taken at their
/// submission (for a submission carried out later, submit async).
pub(crate) struct Taken(pub(in crate::Graphics::Presentation::DlssFrameGen) Vec<Inputs>);

pub(crate) fn take_submitted(lists: &[This]) -> Taken {
    if !PENDING_ANY.load(Relaxed) {
        return Taken(Vec::new());
    }
    let mut pending = held(&PENDING);
    let mut out = Vec::new();
    for &list in lists {
        if let Some(i) = pending.iter().position(|(k, _)| *k == list as usize) {
            out.push(pending.remove(i).1);
        }
    }
    PENDING_ANY.store(!pending.is_empty(), Relaxed);
    Taken(out)
}

/// Where the submission is carried out: as [`submitted`] did.
pub(crate) fn apply_submitted(taken: Taken) {
    for mut inputs in taken.0 {
        let mut submitted = held(&SUBMITTED);
        inputs.reset |= submitted.as_ref().is_some_and(|earlier| earlier.reset);
        *submitted = Some(inputs);
    }
}

pub(crate) fn submitted(lists: &[This]) {
    if !PENDING_ANY.load(Relaxed) {
        return;
    }
    let mut pending = held(&PENDING);
    for &list in lists {
        if let Some(i) = pending.iter().position(|(k, _)| *k == list as usize) {
            let (_, mut inputs) = pending.remove(i);
            let mut submitted = held(&SUBMITTED);

            inputs.reset |= submitted.as_ref().is_some_and(|earlier| earlier.reset);
            *submitted = Some(inputs);
        }
    }
    PENDING_ANY.store(!pending.is_empty(), Relaxed);
}

pub(in crate::Graphics::Presentation::DlssFrameGen) type M4 = [[f64; 4]; 4];

pub(in crate::Graphics::Presentation::DlssFrameGen) fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn single(m: &M4) -> [[f32; 4]; 4] {
    m.map(|row| row.map(|v| v as f32))
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn finite_or_identity(m: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    if m.iter().flatten().all(|v| v.is_finite()) {
        m
    } else {
        IDENTITY_F32
    }
}

#[derive(Clone, Copy)]
pub(in crate::Graphics::Presentation::DlssFrameGen) struct View {
    pub(in crate::Graphics::Presentation::DlssFrameGen) to_world: M4,
    pub(in crate::Graphics::Presentation::DlssFrameGen) from_world: M4,

    pub(in crate::Graphics::Presentation::DlssFrameGen) to_clip: M4,
    pub(in crate::Graphics::Presentation::DlssFrameGen) from_clip: M4,
    pub(in crate::Graphics::Presentation::DlssFrameGen) near: f32,
    pub(in crate::Graphics::Presentation::DlssFrameGen) far: f32,

    pub(in crate::Graphics::Presentation::DlssFrameGen) fov: f32,
    pub(in crate::Graphics::Presentation::DlssFrameGen) aspect: f32,
}

impl View {
    pub(in crate::Graphics::Presentation::DlssFrameGen) fn of(camera: &Camera, inputs: &Inputs) -> Option<View> {
        let m = camera.matrix;
        let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let all = [right, up, back, at];
        if !all.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(unit(right)
            && unit(up)
            && unit(back)
            && square(right, up)
            && square(up, back)
            && square(back, right))
        {
            return None;
        }

        let (near, far) = (
            f64::from(camera.near.min(camera.far)),
            f64::from(camera.near.max(camera.far)),
        );
        let fov = f64::from(camera.fov_degrees).to_radians();
        let aspect = f64::from(camera.aspect);
        if !(near > 0.0
            && far > near
            && far.is_finite()
            && fov > 0.01
            && fov < 3.1
            && aspect > 0.1
            && aspect < 10.0)
        {
            return None;
        }

        let (least, most) = (
            f64::from(inputs.planes[0].min(inputs.planes[1])),
            f64::from(inputs.planes[0].max(inputs.planes[1])),
        );
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        if !(close(near, least) && close(far, most) && close(fov, f64::from(inputs.fov))) {
            return None;
        }
        let to_world = [
            [right[0], right[1], right[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [back[0], back[1], back[2], 0.0],
            [at[0], at[1], at[2], 1.0],
        ];

        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];

        let (sx, sy) = (1.0 / ((fov / 2.0).tan() * aspect), 1.0 / (fov / 2.0).tan());
        let (a, b) = if inputs.depth_inverted {
            (near / (far - near), near * far / (far - near))
        } else {
            (far / (near - far), near * far / (near - far))
        };
        let to_clip = [
            [sx, 0.0, 0.0, 0.0],
            [0.0, sy, 0.0, 0.0],
            [0.0, 0.0, a, -1.0],
            [0.0, 0.0, b, 0.0],
        ];
        let from_clip = [
            [1.0 / sx, 0.0, 0.0, 0.0],
            [0.0, 1.0 / sy, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0 / b],
            [0.0, 0.0, -1.0, a / b],
        ];
        Some(View {
            to_world,
            from_world,
            to_clip,
            from_clip,
            near: near as f32,
            far: far as f32,
            fov: fov as f32,
            aspect: aspect as f32,
        })
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn clip_to_clip_of(&self, other: &View) -> M4 {
        mul(
            &mul(&mul(&self.from_clip, &self.to_world), &other.from_world),
            &other.to_clip,
        )
    }

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn axes(&self) -> [[f32; 3]; 4] {
        let row = |i: usize, sign: f64| [0, 1, 2].map(|j| (self.to_world[i][j] * sign) as f32);
        [row(0, 1.0), row(1, 1.0), row(2, -1.0), row(3, 1.0)]
    }
}

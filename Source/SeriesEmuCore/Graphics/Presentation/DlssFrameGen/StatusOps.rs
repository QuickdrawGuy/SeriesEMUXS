use super::*;

pub(in crate::Graphics::Presentation::DlssFrameGen) const NGX_FEATURE_FRAME_GENERATION: i32 = 11;

pub(in crate::Graphics::Presentation::DlssFrameGen) const MOST_GENERATED: u32 = 5;

pub(in crate::Graphics::Presentation::DlssFrameGen) const VRAM_6GB_MAX_MB: u64 = 6_656;

pub(in crate::Graphics::Presentation::DlssFrameGen) const VRAM_8GB_BELOW_MB: u64 = 8_704;

pub(in crate::Graphics::Presentation::DlssFrameGen) const DEFAULT_FG_VRAM_HEADROOM_MB: u64 = 0;

pub(in crate::Graphics::Presentation::DlssFrameGen) const DEFAULT_FG_VRAM_HEADROOM_8GB_MB: u64 = 384;

pub(in crate::Graphics::Presentation::DlssFrameGen) const DEFAULT_FG_VRAM_HEADROOM_6GB_FSR_MB: u64 = 160;

pub(in crate::Graphics::Presentation::DlssFrameGen) const CRITICAL_FG_VRAM_FREE_MB: u64 = 64;

pub(in crate::Graphics::Presentation::DlssFrameGen) const VRAM_LOW_STREAK_TO_PAUSE: u32 = 3;

pub(in crate::Graphics::Presentation::DlssFrameGen) const VRAM_SAMPLE_INTERVAL: u32 = 30;

pub(in crate::Graphics::Presentation::DlssFrameGen) const RESUME_FG_VRAM_FREE_MB: u64 = 96;

pub(in crate::Graphics::Presentation::DlssFrameGen) const FORCE_RESUME_FRAMES: u64 = 240;

pub(in crate::Graphics::Presentation::DlssFrameGen) const REFUSED_RETRY_FRAMES: u64 = 300;

pub(in crate::Graphics::Presentation::DlssFrameGen) const PACER_SPIN_TAIL: Duration = Duration::from_micros(300);

pub(in crate::Graphics::Presentation::DlssFrameGen) const IDENTITY_F32: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

pub(in crate::Graphics::Presentation::DlssFrameGen) fn env_var(option: Option<crate::System::LaunchOptions::LaunchOption>) -> Option<String> {
    option.and_then(crate::System::LaunchOptions::Get).filter(|v| !v.trim().is_empty())
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn dedicated_vram_mb(host: &Host) -> Option<u64> {
    static VRAM_MB: OnceLock<Option<u64>> = OnceLock::new();
    *VRAM_MB.get_or_init(|| {
        // SAFETY: queries DXGI adapter description matching `host.device`'s LUID.
        unsafe {
            let luid = host.device.GetAdapterLuid();
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
            let adapter: IDXGIAdapter3 = factory.EnumAdapterByLuid(luid).ok()?;
            let desc = adapter.GetDesc1().ok()?;
            Some((desc.DedicatedVideoMemory as u64) >> 20)
        }
    })
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn cap_dlssg_count(
    hardware_max: u32,
    dedicated_vram_mb: Option<u64>,
    allow_override: bool,
) -> (u32, bool) {
    let clamped = hardware_max.clamp(1, MOST_GENERATED);
    if !allow_override
        && clamped > 1
        && dedicated_vram_mb.is_some_and(|mb| mb > 0 && mb < VRAM_8GB_BELOW_MB)
    {
        return (1, true);
    }
    (clamped, false)
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn fg_vram_headroom_bytes(generator: Generator) -> u64 {
    static BYTES: [OnceLock<u64>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    *BYTES[generator.index()].get_or_init(|| {
        let env = None::<String>;
        let dedicated_mb = crate::Graphics::Host::host().and_then(dedicated_vram_mb);
        let budget_mb = crate::Graphics::CardMemory::figures()
            .map(|f| f.budget >> 20)
            .filter(|&mb| mb > 0)
            .or_else(|| {
                crate::Graphics::Host::host().and_then(|h| {
                    h.video_memory()
                        .map(|[budget, ..]| budget >> 20)
                        .filter(|&mb| mb > 0)
                })
            })
            .or(dedicated_mb);
        let mb = parse_headroom_mb(env.as_deref(), budget_mb, dedicated_mb, generator);
        if mb > 0 {
            tracing::info!(
                generator = generator.name(),
                headroom_mb = mb,
                vram_budget_mb = budget_mb.unwrap_or(0),
                dedicated_vram_mb = dedicated_mb.unwrap_or(0),
                override_env = env.is_some(),
                "frame generation: local VRAM headroom guard active"
            );
        }
        mb << 20
    })
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn parse_headroom_mb(
    raw: Option<&str>,
    vram_budget_mb: Option<u64>,
    dedicated_mb: Option<u64>,
    generator: Generator,
) -> u64 {
    match raw.map(str::trim).and_then(|v| v.parse::<u64>().ok()) {
        Some(mb) => mb.min(8_192),
        None => {
            let effective_dedicated = dedicated_mb.filter(|&mb| mb > 0).or(vram_budget_mb);
            if generator == Generator::Fsr
                && effective_dedicated.is_some_and(|mb| mb > 0 && mb <= VRAM_6GB_MAX_MB)
            {
                DEFAULT_FG_VRAM_HEADROOM_6GB_FSR_MB
            } else if vram_budget_mb
                .or(dedicated_mb)
                .is_some_and(|mb| mb > 0 && mb < VRAM_8GB_BELOW_MB)
            {
                DEFAULT_FG_VRAM_HEADROOM_8GB_MB
            } else {
                DEFAULT_FG_VRAM_HEADROOM_MB
            }
        }
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn vram_allows_fg_alloc(budget: u64, usage: u64, headroom_bytes: u64) -> bool {
    headroom_bytes == 0 || budget == 0 || budget.saturating_sub(usage) >= headroom_bytes
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn vram_steady_guard_step(
    currently_paused: bool,
    low_streak: &mut u32,
    budget: u64,
    usage: u64,
    headroom_bytes: u64,
) -> bool {
    if headroom_bytes == 0 || budget == 0 {
        *low_streak = 0;
        return false;
    }
    let free = budget.saturating_sub(usage);
    let critical = (CRITICAL_FG_VRAM_FREE_MB << 20).min(headroom_bytes);
    let resume = critical.saturating_add(RESUME_FG_VRAM_FREE_MB << 20);
    if currently_paused {
        if free < resume {
            true
        } else {
            *low_streak = 0;
            false
        }
    } else if usage >= budget || free < critical {
        *low_streak = low_streak.saturating_add(1);
        *low_streak >= VRAM_LOW_STREAK_TO_PAUSE
    } else {
        *low_streak = 0;
        false
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn parse_env_framegen_count(fg_on: Option<&str>, fg_x: Option<&str>) -> Option<u32> {
    if fg_on.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false"
        )
    }) {
        return None;
    }
    if let Some(x) = fg_x.and_then(|v| v.trim().parse::<u32>().ok()) {
        return (2..=MOST_GENERATED + 1).contains(&x).then_some(x - 1);
    }
    if fg_on.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
    {
        return Some(1);
    }
    None
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn camera_reprojection_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !None::<String>.is_some_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "0" | "off" | "false"
            )
        })
    })
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn parse_pace_made(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false"
        )
    })
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn pace_made_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_pace_made(None::<String>.as_deref());
        tracing::info!(
            on,
            "frame generation: fence-anchored pacing"
        );
        on
    })
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn dlssg_mv_multiplier() -> [f32; 2] {
    static MULT: OnceLock<[f32; 2]> = OnceLock::new();
    *MULT.get_or_init(|| parse_pair(None::<String>.as_deref()))
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn parse_pair(raw: Option<&str>) -> [f32; 2] {
    let Some(raw) = raw else { return [1.0, 1.0] };
    let mut parts = raw.split(',').map(|p| p.trim().parse::<f32>().ok());
    match (parts.next().flatten(), parts.next().flatten(), parts.next()) {
        (Some(x), Some(y), None) if x.is_finite() && y.is_finite() && x != 0.0 && y != 0.0 => {
            [x, y]
        }
        _ => [1.0, 1.0],
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) static CAPPED_8GB_NOTE: OnceLock<String> = OnceLock::new();

pub(in crate::Graphics::Presentation::DlssFrameGen) const INPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

pub(in crate::Graphics::Presentation::DlssFrameGen) const PICTURE_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATES(
    D3D12_RESOURCE_STATE_COPY_SOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0,
);

pub(in crate::Graphics::Presentation::DlssFrameGen) const OVER_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

pub(in crate::Graphics::Presentation::DlssFrameGen) const FAILURES_TO_GIVE_UP: u32 = 8;

pub(in crate::Graphics::Presentation::DlssFrameGen) const FSR_MOST: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generator {
    Dlss,

    Fsr,

    Mvfg,
}

impl Generator {
    pub(in crate::Graphics::Presentation::DlssFrameGen) const ALL: [Generator; 3] = [Generator::Dlss, Generator::Fsr, Generator::Mvfg];

    pub(in crate::Graphics::Presentation::DlssFrameGen) fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Generator::Dlss => "DLSS",
            Generator::Fsr => "FSR",
            Generator::Mvfg => "MVFG",
        }
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) static ASKED: AtomicU32 = AtomicU32::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static ASKED_GENERATOR: AtomicU32 = AtomicU32::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static OFFERED: [OnceLock<Result<u32, String>>; 3] =
    [OnceLock::new(), OnceLock::new(), OnceLock::new()];

pub(in crate::Graphics::Presentation::DlssFrameGen) static FSR_VERSIONS: OnceLock<Vec<String>> = OnceLock::new();

pub(in crate::Graphics::Presentation::DlssFrameGen) static FSR_RUNS: Mutex<Option<String>> = Mutex::new(None);

pub(in crate::Graphics::Presentation::DlssFrameGen) struct GaveUp {
    pub(in crate::Graphics::Presentation::DlssFrameGen) why: String,
    pub(in crate::Graphics::Presentation::DlssFrameGen) at: u64,
    pub(in crate::Graphics::Presentation::DlssFrameGen) arms: u32,
}

pub(in crate::Graphics::Presentation::DlssFrameGen) const GAVE_UP_REARM_FRAMES: u64 = 900;

pub(in crate::Graphics::Presentation::DlssFrameGen) const GAVE_UP_MAX_REARMS: u32 = 3;

pub(in crate::Graphics::Presentation::DlssFrameGen) static GAVE_UP: [Mutex<Option<GaveUp>>; 3] = [Mutex::new(None), Mutex::new(None), Mutex::new(None)];

pub(in crate::Graphics::Presentation::DlssFrameGen) const NO_UPSCALER: &str = "the layer does not answer app upscaler, and the frame's depth and motion vectors come from its dispatch";

pub(in crate::Graphics::Presentation::DlssFrameGen) const NO_CAMERA_HOOK: &str = "no hook for this build (app viewport records): no camera";

pub(in crate::Graphics::Presentation::DlssFrameGen) fn can(generator: Generator) -> bool {
    can_most(generator).is_some()
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn gave_up_reason(generator: Generator) -> Option<String> {
    let mut slot = GAVE_UP[generator.index()]
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let Some(gave) = slot.as_mut() else {
        return None;
    };
    let now = crate::Graphics::Frame::current();
    if gave.arms < GAVE_UP_MAX_REARMS && now >= gave.at.saturating_add(GAVE_UP_REARM_FRAMES) {
        gave.arms += 1;
        gave.at = now;
        let why = gave.why.clone();
        tracing::warn!(
            generator = generator.name(),
            reason = %why,
            attempt = gave.arms,
            "frame generation: trying again after it gave up"
        );
        return None;
    }
    Some(gave.why.clone())
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn can_most(generator: Generator) -> Option<u32> {
    if gave_up_reason(generator).is_some() {
        return None;
    }
    match OFFERED[generator.index()].get() {
        Some(Ok(most)) => Some(*most),
        _ => None,
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn offered_by(generator: Generator) -> Result<u32, String> {
    if let Some(why) = gave_up_reason(generator) {
        return Err(format!("given up: {why}"));
    }
    OFFERED[generator.index()]
        .get()
        .cloned()
        .unwrap_or_else(|| Err(NO_UPSCALER.to_owned()))
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn choose_generator(
    asked_generator: u32,
    asked_count: u32,
    dlss_most: Option<u32>,
    fsr_most: Option<u32>,
    mvfg_most: Option<u32>,
) -> (Generator, bool) {
    match asked_generator {
        1 => (Generator::Dlss, false),
        2 => (Generator::Fsr, false),
        3 => (Generator::Mvfg, false),
        _ => {
            let (primary, primary_most) = if let Some(m) = dlss_most {
                (Generator::Dlss, Some(m))
            } else if let Some(m) = fsr_most {
                (Generator::Fsr, Some(m))
            } else if let Some(m) = mvfg_most {
                (Generator::Mvfg, Some(m))
            } else {
                (Generator::Dlss, None)
            };
            if asked_count > 1
                && primary != Generator::Mvfg
                && primary_most.is_some_and(|m| m <= 1)
                && mvfg_most.is_some_and(|m| m > 1)
            {
                (Generator::Mvfg, true)
            } else {
                (primary, false)
            }
        }
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn chosen() -> Generator {
    let asked_gen = ASKED_GENERATOR.load(Relaxed);
    let asked_count = asked();
    let dlss_most = can_most(Generator::Dlss);
    let fsr_most = can_most(Generator::Fsr);
    let mvfg_most = can_most(Generator::Mvfg);
    let (generator, upgraded) =
        choose_generator(asked_gen, asked_count, dlss_most, fsr_most, mvfg_most);
    static LOGGED_MVFG_UPGRADE: AtomicU32 = AtomicU32::new(0);
    if upgraded {
        let prev = LOGGED_MVFG_UPGRADE.swap(asked_count, Relaxed);
        if prev != asked_count {
            let primary_name = if dlss_most.is_some() { "DLSS" } else { "FSR" };
            let primary_max_x = dlss_most.or(fsr_most).unwrap_or(1) + 1;
            let mvfg_max_x = mvfg_most.unwrap_or(1) + 1;
            tracing::info!(
                requested_x = asked_count + 1,
                primary = primary_name,
                primary_max_x,
                mvfg_max_x,
                "frame generation: auto-selecting MVFG for {}x ({primary_name} max is {primary_max_x}x, MVFG supports up to {mvfg_max_x}x)",
                asked_count + 1
            );
        }
    } else {
        LOGGED_MVFG_UPGRADE.store(0, Relaxed);
    }
    generator
}

pub fn offered() -> Result<(Generator, u32), String> {
    let generator = chosen();
    offered_by(generator)
        .map(|most| (generator, most))
        .map_err(|why| {
            if ASKED_GENERATOR.load(Relaxed) == 0 {
                let fsr = offered_by(Generator::Fsr).err().unwrap_or_default();
                let mvfg = offered_by(Generator::Mvfg).err().unwrap_or_default();
                format!("DLSS: {why}; FSR: {fsr}; MVFG: {mvfg}")
            } else {
                format!("{}: {why}", generator.name())
            }
        })
}

pub fn ask(count: u32) -> u32 {
    ASKED.store(count.min(MOST_GENERATED), Relaxed);
    wanted().1
}

pub fn ask_generator(which: Option<u32>) {
    ASKED_GENERATOR.store(
        match which {
            Some(n @ (1..=3)) => n,
            _ => 0,
        },
        Relaxed,
    );
}

pub fn status() -> String {
    let asked = asked();
    if asked == 0 {
        return String::new();
    }
    let (generator, most) = match offered() {
        Ok(found) => found,
        Err(why) => return crate::System::I18n::format("status.not_there", &[&why]),
    };

    if !crate::Graphics::Dlss::on() {
        return crate::System::I18n::text("status.fg_needs_upscaler").to_owned();
    }
    let count = asked.min(most);
    let mut said = if (running(), generated_each()) != (Some(generator), count) {
        crate::System::I18n::format("status.fg_next_present", &[&generator.name()])
    } else {
        match generator {
            Generator::Dlss => {
                crate::System::I18n::format("status.fg_dlss_active", &[&count, &(count + 1)])
            }
            Generator::Fsr => crate::System::I18n::format(
                "status.fg_fsr_active",
                &[&count, &(count + 1), &fsr_version()],
            ),
            Generator::Mvfg => {
                crate::System::I18n::format("status.fg_mvfg_active", &[&count, &(count + 1)])
            }
        }
    };
    if asked > most {
        said.push(' ');
        said.push_str(&crate::System::I18n::format("status.fg_most", &[&(most + 1)]));
    }
    said
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn fsr_version() -> String {
    held(&FSR_RUNS).clone().unwrap_or_else(|| {
        FSR_VERSIONS
            .get()
            .and_then(|v| v.first())
            .map_or_else(|| "?".to_owned(), |v| format!("{v} (offered)"))
    })
}

pub(crate) fn asked() -> u32 {
    ASKED.load(Relaxed)
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn wanted() -> (Generator, u32) {
    let generator = chosen();
    match OFFERED[generator.index()].get() {
        Some(Ok(most)) if can(generator) => (generator, asked().min(*most)),
        _ => (generator, 0),
    }
}

pub(in crate::Graphics::Presentation::DlssFrameGen) static GENERATED_EACH: AtomicU32 = AtomicU32::new(0);

pub(in crate::Graphics::Presentation::DlssFrameGen) static RUNNING: AtomicU32 = AtomicU32::new(0);

pub fn generated_each() -> u32 {
    GENERATED_EACH.load(Relaxed)
}

/// Why frames are not being generated, for the HUD: `None` while they are.
/// Says whether a generator is still on its way, paused for VRAM, or off.
pub fn state_line() -> Option<String> {
    if generated_each() > 0 {
        return None;
    }
    let (generator, wanted) = wanted();
    if wanted == 0 {
        let why = gave_up_reason(generator)?;
        let short: String = why.chars().take(48).collect();
        return Some(format!("off: {short}"));
    }
    let paused = held(&PRESENTING).as_ref().is_some_and(|p| p.vram_paused);
    if paused {
        return Some("paused: VRAM".to_owned());
    }
    Some("starting".to_owned())
}

pub fn running() -> Option<Generator> {
    Generator::ALL
        .into_iter()
        .find(|g| g.index() as u32 + 1 == RUNNING.load(Relaxed))
}

pub(in crate::Graphics::Presentation::DlssFrameGen) fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub matrix: [[f32; 4]; 4],
    pub near: f32,
    pub far: f32,
    pub fov_degrees: f32,
    pub aspect: f32,
}

pub(in crate::Graphics::Presentation::DlssFrameGen) static CAMERA_SOURCE: OnceLock<fn() -> Option<Camera>> = OnceLock::new();

pub fn set_camera_source(source: fn() -> Option<Camera>) {
    let _ = CAMERA_SOURCE.set(source);
}

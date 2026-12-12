use super::*;

pub(in crate::Graphics::Pipelines::Pipeline::Make) const BUILTIN_EARLY_KEYS: &str = include_str!("../../../../Title/EarlyPipelines/b99f876b74d4a77f.txt");

pub(in crate::Graphics::Pipelines::Pipeline::Make) const EARLY_FILE: &str = "early-pipelines.txt";

pub(in crate::Graphics::Pipelines::Pipeline::Make) const EARLY_MORE_FILE: &str = "early-pipelines-more.txt";

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn early_disk_max() -> usize {
    (warm_graphics_cap() as usize).max(16_000)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn parse_early_keys(text: &str, out: &mut HashSet<String>) {
    for line in text.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        if s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
            out.insert(s.to_ascii_lowercase());
        }
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn early_keys() -> &'static HashSet<String> {
    static KEYS: OnceLock<HashSet<String>> = OnceLock::new();
    KEYS.get_or_init(|| {
        let mut keys = HashSet::with_capacity(8192);
        if let Some(dir) = super::super::Blobs::dir() {
            if let Ok(text) = std::fs::read_to_string(dir.join(EARLY_FILE)) {
                parse_early_keys(&text, &mut keys);
            }
            if let Ok(text) = std::fs::read_to_string(dir.join(EARLY_MORE_FILE)) {
                parse_early_keys(&text, &mut keys);
            }
        }
        parse_early_keys(BUILTIN_EARLY_KEYS, &mut keys);
        keys
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn is_early_key(key: &str) -> bool {
    early_keys().contains(key)
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn warm_graphics_ram_ceiling(total_phys: Option<u64>) -> u64 {
    match total_phys {
        Some(total) if total > 0 && total < (20 << 30) => 4_000,
        Some(total) if total >= (44 << 30) => 120_000,
        Some(total) if total >= (24 << 30) => 24_000,
        _ => 8_000,
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn resolve_warm_graphics_cap_with_force(
    env_raw: Option<&str>,
    force: bool,
    total_phys: Option<u64>,
) -> (u64, Option<u64>) {
    match env_raw.and_then(|s| s.trim().parse::<u64>().ok()) {
        Some(v) => {
            let ceiling = if force {
                120_000
            } else {
                warm_graphics_ram_ceiling(total_phys)
            };
            let clamped = v.min(ceiling);
            let clamped_from = (clamped < v).then_some(v);
            (clamped, clamped_from)
        }
        None => {
            let default = match total_phys {
                Some(total) if total > 0 && total < (20 << 30) => 2_000,
                Some(total) if total >= (44 << 30) => 16_000,
                Some(total) if total >= (24 << 30) => 8_000,
                _ => 5_000,
            };
            (default, None)
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::Graphics::Pipelines::Pipeline::Make) fn resolve_warm_graphics_cap(env_raw: Option<&str>, total_phys: Option<u64>) -> u64 {
    resolve_warm_graphics_cap_with_force(env_raw, false, total_phys).0
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn warm_graphics_cap() -> u64 {
    static CAP: OnceLock<u64> = OnceLock::new();
    *CAP.get_or_init(|| {
        let env = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok();
        let force = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()
            .is_some_and(|v| v.trim() == "1");
        let total_phys = host_memory_status().map(|(total, _, _)| total);
        let (cap, clamped_from) =
            resolve_warm_graphics_cap_with_force(env.as_deref(), force, total_phys);
        if let Some(requested) = clamped_from {
            tracing::info!(
                requested,
                clamped = cap,
                ram_gib = format_args!(
                    "{:.1}",
                    total_phys.unwrap_or(0) as f64 / (1024.0 * 1024.0 * 1024.0)
                ),
                "pipelines: clamped warm graphics cap to physical-RAM safety ceiling"
            );
        }
        tracing::info!(
            cap,
            low_ram = is_low_ram_host(),
            early_known = early_keys().len(),
            "pipelines: bounded warm graphics working-set cap"
        );
        cap
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) struct LearnedEarly {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) seen: HashSet<String>,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) fresh: Vec<String>,
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static LEARNED_EARLY: Mutex<Option<LearnedEarly>> = Mutex::new(None);

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn note_early(key: &str) {
    if super::super::Blobs::dir().is_none() || key.len() != 32 {
        return;
    }
    let mut guard = LEARNED_EARLY.lock().unwrap_or_else(|e| e.into_inner());
    let learned = guard.get_or_insert_with(|| LearnedEarly {
        seen: HashSet::new(),
        fresh: Vec::new(),
    });
    if learned.seen.len() < early_disk_max() && learned.seen.insert(key.to_owned()) {
        learned.fresh.push(key.to_owned());
    }
}

pub(crate) fn early_waiting() -> bool {
    LEARNED_EARLY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|l| !l.fresh.is_empty())
}

pub(crate) fn save_early() {
    let Some(dir) = super::super::Blobs::dir() else {
        return;
    };
    let fresh = {
        let mut guard = LEARNED_EARLY.lock().unwrap_or_else(|e| e.into_inner());
        let Some(learned) = guard.as_mut() else {
            return;
        };
        if learned.fresh.is_empty() {
            return;
        }
        std::mem::take(&mut learned.fresh)
    };
    let path = dir.join(EARLY_FILE);
    let mut existing = HashSet::new();
    if let Ok(text) = std::fs::read_to_string(&path) {
        parse_early_keys(&text, &mut existing);
    }
    let remaining = early_disk_max().saturating_sub(existing.len());
    if remaining == 0 {
        return;
    }
    let to_write: Vec<String> = fresh
        .into_iter()
        .filter(|k| existing.insert(k.clone()))
        .take(remaining)
        .collect();
    if to_write.is_empty() {
        return;
    }
    use std::io::Write;
    let body: String = to_write.iter().map(|k| format!("{k}\n")).collect();
    if let Err(e) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| f.write_all(body.as_bytes()))
    {
        tracing::warn!(error = %e, "pipeline early list: failed to append early-pipelines.txt");
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static KEPT_WARM_GRAPHICS: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Pending {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Box<GraphicsState>>,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) queue_state: AtomicU8,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) made: OnceLock<Option<HostPipeline>>,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) key: String,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) asked: AtomicU64,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) asked_queued: AtomicBool,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) waited_frame: AtomicU64,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) dropped_once: AtomicBool,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) early: bool,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) screen: bool,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) compiling: AtomicBool,

    pub(in crate::Graphics::Pipelines::Pipeline::Make) warmed: AtomicBool,


    pub(in crate::Graphics::Pipelines::Pipeline::Make) base: Option<Arc<Pending>>,
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input

unsafe impl Send for Pending {}

// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Box<GraphicsState>>) -> Pending {
        let key = key_of(
            shaders.iter().map(|s| (s.stage, s.hash.as_str())),
            graphics.as_deref(),
        );
        Self::new_with_key(shaders, graphics, key)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn new_with_key(
        shaders: Vec<Arc<Shader>>,
        graphics: Option<Box<GraphicsState>>,
        key: String,
    ) -> Pending {
        let early = graphics.is_some() && is_early_key(&key);
        let screen = is_screen_pass(&shaders, graphics.as_deref());
        Pending {
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            made: OnceLock::new(),
            key,
            asked: AtomicU64::new(u64::MAX),
            asked_queued: AtomicBool::new(false),
            waited_frame: AtomicU64::new(u64::MAX),
            dropped_once: AtomicBool::new(false),
            early,
            screen,
            compiling: AtomicBool::new(false),
            warmed: AtomicBool::new(false),
            base: None,
        }
    }

    pub(crate) fn quad_of(base: &Arc<Pending>) -> Pending {
        Pending {
            shaders: base.shaders.clone(),
            graphics: None,
            queue_state: AtomicU8::new(NOT_QUEUED),
            made: OnceLock::new(),
            key: quad_key(&base.key),
            asked: AtomicU64::new(u64::MAX),
            asked_queued: AtomicBool::new(false),
            waited_frame: AtomicU64::new(u64::MAX),
            dropped_once: AtomicBool::new(false),
            early: base.early,
            screen: base.screen,
            compiling: AtomicBool::new(false),
            warmed: AtomicBool::new(false),
            base: Some(base.clone()),
        }
    }

    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn make(&self) {
        if self.made.get().is_some() {
            return;
        }
        if let Some(why) = left_out(&self.shaders) {
            tracing::info!(pipeline = %self.key, reason = why, "pipeline: left out");
            let _ = self.made.set(None);
            notify_done();
            return;
        }
        let prev_making = MAKING_HERE.with(|m| m.replace(std::ptr::from_ref(self)));
        let _making_over = MakingOver {
            current: std::ptr::from_ref(self),
            prev: prev_making,
        };
        let host = || match &self.base {
            None => HostPipeline::new_for_pending(
                &self.shaders,
                self.graphics.as_deref(),
                false,
                &self.key,
            ),
            Some(base) => {
                let made = HostPipeline::new_for_pending(
                    &self.shaders,
                    base.graphics.as_deref(),
                    true,
                    &self.key,
                );
                if let Some(p) = &made {
                    tracing::debug!(shaders = ?self.shaders, pixel_stage_added = p.quad_stage, "quad mask variant: made");
                }
                made
            }
        };

        let cap = warm_graphics_cap();
        let keep_warm =
            !self.computes() && self.early && KEPT_WARM_GRAPHICS.load(Ordering::Relaxed) < cap;
        let warming =
            !self.computes() && !keep_warm && self.asked.load(Ordering::Acquire) == u64::MAX;
        let (mut made, passed) = if warming && super::super::Blobs::warm_map_hit(&self.key) {
            super::super::Blobs::PASSED_OVER.fetch_add(1, Ordering::Relaxed);
            (None, true)
        } else {
            super::super::Blobs::unless_on_disk(warming, host)
        };
        if passed {
            let released = {
                let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                let asked = self.asked.load(Ordering::Acquire) != u64::MAX;
                if !asked {
                    self.warmed.store(true, Ordering::Release);
                    self.queue_state.store(NOT_QUEUED, Ordering::Release);
                }
                !asked
            };
            if released {
                notify_done();
                return;
            }
            made = host();
        }
        let compute = made.is_some() && self.computes();
        let warm_kept = made.is_some()
            && keep_warm
            && KEPT_WARM_GRAPHICS
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < cap).then_some(n + 1)
                })
                .is_ok();
        let keep = made.is_none() || compute || warm_kept || {
            let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            let asked = self.asked.load(Ordering::Acquire) != u64::MAX;
            if !asked {
                self.compiling.store(false, Ordering::Release);
                self.warmed.store(true, Ordering::Release);
                self.queue_state.store(NOT_QUEUED, Ordering::Release);
            }
            asked
        };
        if keep {
            let kept = if compute {
                &KEPT_COMPUTE
            } else {
                &KEPT_FOR_DRAWS
            };
            kept.fetch_add(u64::from(made.is_some()), Ordering::Relaxed);
            let _ = self.made.set(made);
            self.compiling.store(false, Ordering::Release);
        } else {
            RELEASED.fetch_add(1, Ordering::Relaxed);
            drop(made);
        }
        notify_done();
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn computes(&self) -> bool {
        matches!(self.shaders.as_slice(), [only] if only.stage == "compute")
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn lasting(&self) -> bool {
        self.computes()
            || self
                .shaders
                .iter()
                .any(|s| crate::Graphics::Draw::is_bake_shader_hash(s.hash.as_str()))
            || self
                .graphics
                .as_deref()
                .is_some_and(GraphicsState::is_depthless_bake)
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn is_tier1(&self) -> bool {
        self.computes() || self.early || self.base.is_some() || self.lasting()
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn can_compile_drop(&self) -> bool {
        can_compile_drop_with(self, compile_drop())
    }

    pub(in crate::Graphics::Pipelines::Pipeline::Make) fn dropped_while_compiled(&self) -> bool {
        self.compiling.load(Ordering::Acquire)
            && self.made.get().is_none()
            && self.can_compile_drop()
    }

}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn is_screen_pass(shaders: &[Arc<Shader>], graphics: Option<&GraphicsState>) -> bool {
    let Some(g) = graphics else {
        return false;
    };
    if shaders.iter().any(|s| s.stage == "mesh") {
        return false;
    }
    if g.targets.NumRenderTargets == 0 {
        return false;
    }
    const CONSOLE_RECTANGLES: i32 = 19;
    let topo = g.topology.0;
    if topo != windows::Win32::Graphics::Direct3D12::D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0
        && topo != CONSOLE_RECTANGLES
    {
        return false;
    }
    let desc = g.describe_str();
    if !desc.contains(" [] ") {
        return false;
    }
    let no_dsv = desc.contains("} 0 DXGI_SAMPLE_DESC");
    let no_depth_stencil =
        desc.contains("DepthEnable: BOOL(0)") && desc.contains("StencilEnable: BOOL(0)");
    no_dsv || no_depth_stencil
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn parse_compile_drop(raw: Option<&str>) -> bool {
    !matches!(
        raw.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false")
    )
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn compile_drop() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let raw = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok();
        let on = parse_compile_drop(raw.as_deref());
        tracing::info!(
            on,
            "pipelines: compile-drop for cold unknown world graphics pipelines"
        );
        on
    })
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn can_compile_drop_with(p: &Pending, enabled: bool) -> bool {
    enabled && !p.computes() && !p.lasting() && !p.screen
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) struct MakingOver {
    pub(in crate::Graphics::Pipelines::Pipeline::Make) current: *const Pending,
    pub(in crate::Graphics::Pipelines::Pipeline::Make) prev: *const Pending,
}

impl Drop for MakingOver {
    fn drop(&mut self) {
        MAKING_HERE.with(|m| m.set(self.prev));
        if !self.current.is_null() {
            // SAFETY: `self.current` borrows `&Pending` for the entire lifetime

            unsafe { (*self.current).compiling.store(false, Ordering::Release) };
        }
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static COMPILE_DROPPED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline) fn compile_begins() {
    let ptr = MAKING_HERE.with(std::cell::Cell::get);
    if ptr.is_null() {
        return;
    }
    // SAFETY: set by `Pending::make` on this thread for the duration of the

    let p = unsafe { &*ptr };
    p.compiling.store(true, Ordering::Release);
    if p.dropped_while_compiled() {
        let n = COMPILE_DROPPED.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            tracing::info!(
                n,
                key = %p.key,
                "pipeline: cold unknown graphics pipeline compiling in background; draws dropped until ready"
            );
        }
        notify_done();
    }
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) const COMPILE_DROP_PROBE: Duration = Duration::from_millis(4);

pub(in crate::Graphics::Pipelines::Pipeline::Make) fn wait_compile_drop(p: &Arc<Pending>, frame: u64) {
    if p.dropped_while_compiled() {
        return;
    }
    notify_urgent();
    if INTEL_SERIALIZED.load(Ordering::Acquire) {
        bump(p);
    }

    let urgent_total = URGENT_WORKERS.load(Ordering::Relaxed);
    if urgent_total > 0
        && URGENT_BUSY.load(Ordering::Relaxed) >= urgent_total
        && p.queue_state.load(Ordering::Acquire) != MAKING
    {
        return;
    }
    static PROBE_SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    run_with_frame_budget(&PROBE_SPENT, COMPILE_DROP_PROBE, frame, |left| {
        until_made(p, left);
    });
}

pub(crate) fn key_of<'a>(
    shaders: impl Iterator<Item = (&'a str, &'a str)>,
    graphics: Option<&GraphicsState>,
) -> String {
    let mut key = blake3::Hasher::new();
    for (stage, hash) in shaders {
        key.update(stage.as_bytes());
        key.update(hash.as_bytes());
    }
    key.update(graphics.map_or("", GraphicsState::describe_str).as_bytes());
    key.finalize().to_hex()[..32].to_owned()
}

pub(in crate::Graphics::Pipelines::Pipeline::Make) static KEPT_FOR_DRAWS: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::Pipelines::Pipeline::Make) static KEPT_COMPUTE: AtomicU64 = AtomicU64::new(0);

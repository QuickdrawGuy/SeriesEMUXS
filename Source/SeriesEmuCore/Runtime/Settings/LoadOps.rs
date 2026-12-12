use super::*;

pub(in crate::Runtime::Settings) fn env(s: &Setting) -> Option<(String, f64)> {
    let option = s.env?;
    let text = crate::System::LaunchOptions::Get(option).filter(|t| !t.trim().is_empty())?;
    let used_var = format!("{option:?}");
    let value = match s.target {
        Target::UpscalerScale => match text.trim().to_ascii_lowercase().as_str() {
            "dlaa" | "native" => Some(1.0),
            "quality" => Some(2.0 / 3.0),
            "balanced" => Some(0.58),
            "performance" => Some(0.50),
            "ultra performance" | "ultraperformance" => Some(0.33),
            t => t.parse::<f64>().ok().filter(|v| (0.33..=1.0).contains(v)),
        },
        Target::Field { .. } => {
            let t = text.trim();
            if s.key == "frame_rate"
                && (t.eq_ignore_ascii_case("uncapped") || t.eq_ignore_ascii_case("off") || t == "0")
            {
                Some(1000.0)
            } else {
                t.parse::<u32>()
                    .ok()
                    .filter(|r| (1..=1000).contains(r))
                    .map(f64::from)
            }
        }
        Target::Upscaler | Target::FrameGenerator => match text.trim() {
            "0" if s.target == Target::Upscaler => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            "3" if s.target == Target::FrameGenerator => Some(3.0),
            t => s
                .choices
                .iter()
                .find(|c| c.text.eq_ignore_ascii_case(t))
                .map(|c| c.value),
        },
        Target::Sharpening => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v)),
        },
        Target::Exposure => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (-2.0..=2.0).contains(v)),
        },
        Target::Reflex => s
            .choices
            .iter()
            .find(|c| c.text.eq_ignore_ascii_case(text.trim()))
            .map(|c| c.value),
        Target::FrameGeneration => match text.trim() {
            "0" => Some(0.0),
            "1" | "2" => Some(1.0),
            "3" => Some(2.0),
            "4" => Some(3.0),
            "5" => Some(4.0),
            "6" => Some(5.0),
            t => s
                .choices
                .iter()
                .find(|c| c.text.eq_ignore_ascii_case(t))
                .map(|c| c.value),
        },
        Target::OutputSize { .. } => s
            .choices
            .iter()
            .find(|c| c.text.eq_ignore_ascii_case(text.trim()))
            .map(|c| c.value),
        Target::TextureDetail | Target::FirstPerson => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            "2" if s.target == Target::TextureDetail => Some(2.0),
            t => s
                .choices
                .iter()
                .find(|c| c.text.eq_ignore_ascii_case(t))
                .map(|c| c.value),
        },
        Target::NvapiCvv => match text.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" | "no" => Some(0.0),
            "1" | "on" | "true" | "yes" => Some(1.0),
            _ => None,
        },
        Target::Language => {
            let trimmed = text.trim();
            if trimmed.eq_ignore_ascii_case("auto") || trimmed.eq_ignore_ascii_case("system") {
                Some(-1.0)
            } else {
                crate::System::I18n::language_tag(trimmed)
                    .and_then(|tag| s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(tag)))
                    .map(|c| c.value)
            }
        }
    };
    match value {
        Some(v) => Some((text.trim().to_owned(), v)),
        None => {
            tracing::warn!(
                "settings: {used_var}={text} is not a value this option takes, not used"
            );
            None
        }
    }
}

pub(in crate::Runtime) fn apply_frame_rate_pacing(value: Option<f64>) {
    let mode = match value {
        Some(v) if v >= 1000.0 => Some(true),
        Some(_) => Some(false),
        None => None,
    };
    crate::Graphics::Frame::set_menu_uncapped(mode);
}

pub(in crate::Runtime::Settings) fn ours(target: Target, value: Option<f64>) {
    use crate::Graphics::Reflex::{self, Mode};
    match target {
        Target::Reflex => Reflex::set(match value {
            Some(0.0) => Mode::Off,
            Some(2.0) => Mode::Boost,
            _ => Mode::On,
        }),
        Target::FrameGeneration => {
            crate::Graphics::DlssFrameGen::ask(value.unwrap_or(0.0) as u32);
        }
        Target::Upscaler => crate::Graphics::Dlss::ask_upscaler(value.map(|v| v as u32)),
        Target::UpscalerScale => crate::Graphics::Dlss::ask_scale(value.unwrap_or(0.5)),
        Target::Sharpening => crate::Graphics::Sharpen::ask(value.unwrap_or(0.0)),
        Target::Exposure => crate::Graphics::Planes::ask_exposure(value.unwrap_or(0.0)),
        Target::FrameGenerator => crate::Graphics::DlssFrameGen::ask_generator(value.map(|v| v as u32)),
        Target::TextureDetail => crate::Graphics::CardMemory::ask_texture_drop(value.unwrap_or(0.0) as u32),
        Target::NvapiCvv => crate::Graphics::NvApi::ask(value.is_some_and(|v| v >= 0.5)),
        Target::FirstPerson => crate::Runtime::FirstPerson::set(value == Some(1.0)),
        Target::Language => {
            const LANG_TAGS: [&str; 9] = [
                "en", "de", "fr", "pl", "tr", "zh-CN", "zh-TW", "es", "pt-BR",
            ];
            let tag = match value {
                Some(v) if v >= 0.0 => LANG_TAGS.get(v as usize).copied(),
                _ => None,
            };
            crate::System::I18n::set_language(tag);
        }
        Target::Field { .. } | Target::OutputSize { .. } => {}
    }
}

pub(in crate::Runtime::Settings) fn display_choice(target: Target, text: &str) -> String {
    if target == Target::Language {
        return crate::System::I18n::language_name(text)
            .unwrap_or(text)
            .to_owned();
    }
    let key = match text {
        "off" => Some("menu.choice.off"),
        "on" => Some("menu.choice.on"),
        "low" => Some("menu.choice.low"),
        "medium" => Some("menu.choice.medium"),
        "high" => Some("menu.choice.high"),
        "ultra" => Some("menu.choice.ultra"),
        "quality" => Some("menu.choice.quality"),
        "balanced" => Some("menu.choice.balanced"),
        "performance" => Some("menu.choice.performance"),
        "ultra performance" => Some("menu.choice.ultra_performance"),
        "boost" => Some("menu.choice.boost"),
        "full" => Some("menu.choice.full"),
        "1 level down" => Some("menu.choice.1_level_down"),
        "2 levels down" => Some("menu.choice.2_levels_down"),
        "auto" => Some("menu.choice.auto"),
        _ => None,
    };
    let raw = key.map_or(text, crate::System::I18n::text);
    title_case_choice(raw)
}

pub(in crate::Runtime::Settings) fn ours_status(target: Target) -> String {
    match target {
        Target::Reflex => crate::Graphics::Reflex::status(),
        Target::FrameGeneration => crate::Graphics::DlssFrameGen::status(),
        Target::Upscaler | Target::UpscalerScale => crate::Graphics::Dlss::status(),
        Target::Sharpening => crate::Graphics::Sharpen::status(),
        Target::Exposure => crate::Graphics::Planes::exposure_status(),
        Target::FrameGenerator => crate::Graphics::DlssFrameGen::status(),
        Target::TextureDetail => crate::Graphics::CardMemory::texture_drop_status(),
        Target::NvapiCvv => crate::Graphics::NvApi::status(),
        Target::Language
        | Target::FirstPerson
        | Target::Field { .. }
        | Target::OutputSize { .. } => String::new(),
    }
}

pub fn requested_resolution() -> Option<(u32, u32)> {
    let guard = state();
    let s = guard.as_ref()?;
    for o in &s.opts {
        if matches!(o.def.target, Target::OutputSize { .. }) {
            let val = o
                .env
                .as_ref()
                .map(|(_, v)| *v)
                .or_else(|| o.running.map(|i| o.def.choices[i].value));
            if let Some(v) = val {
                return Some(size_of(v));
            }
        }
    }
    None
}

/// Loads the option table for this run: the launcher's graphics profile
/// (`title::GraphicsProfiles`) gives the title's settings, the launcher
/// options the rest. Nothing is read from or written to disk.
pub fn load() {
    let profile = crate::Title::GraphicsProfiles::Selected();
    let mut opts: Vec<Opt> = SETTINGS
        .iter()
        .map(|def| Opt {
            def,
            wanted: None,
            running: None,
            queued: None,
            title: None,
            env: env(def),
        })
        .collect();

    let mut extras: Vec<ExtraOpt> = EXTRAS
        .iter()
        .map(|def| ExtraOpt {
            def,
            wanted: def.default_idx,
            running: def.default_idx,
            env_fixed: None,
        })
        .collect();

    for (key, value) in profile.Values() {
        if let Some(o) = opts.iter_mut().find(|o| o.def.key == *key)
            && let Some(pick) = parse(o.def, value)
        {
            o.wanted = pick;
        }
    }

    for ex in &mut extras {
        let env_val = ex.def.option.and_then(crate::System::LaunchOptions::Get).filter(|s| !s.trim().is_empty());
        if let Some(v) = env_val {
            if ex.def.key == "ray_tracing" {
                let idx = usize::from(v.trim() == "1");
                ex.wanted = idx;
                ex.running = idx;
            } else if let Some(idx) = parse_extra(ex.def, &v) {
                ex.wanted = idx;
                ex.running = idx;
            }
        }
    }

    for o in &mut opts {
        if let Some((ref raw, v)) = o.env
            && let Some(idx) = o
                .def
                .choices
                .iter()
                .position(|c| (c.value - v).abs() < 1e-3 || c.text.eq_ignore_ascii_case(raw))
        {
            o.wanted = Some(idx);
            o.env = None;
        }
        o.running = o.wanted;
        if o.def.key == "frame_rate" && o.written().is_some() {
            apply_frame_rate_pacing(o.written());
        }
        if o.def.target != Target::Language || o.written().is_some() {
            ours(o.def.target, o.written());
        }
    }
    for ex in &extras {
        if ex.def.live || ex.def.key == "dlss_preset" {
            apply_extra(ex.def, ex.wanted);
        }
    }

    let set: Vec<String> = opts
        .iter()
        .filter(|o| o.wanted.is_some())
        .map(|o| format!("{}={}", o.def.key, o.text(o.wanted)))
        .collect();
    let fixed: Vec<String> = opts
        .iter()
        .filter_map(|o| {
            o.env
                .as_ref()
                .map(|(t, _)| format!("{}={t} ({})", o.def.key, o.def.env.map(|e| format!("{e:?}")).unwrap_or_default()))
        })
        .collect();
    println!(
        "settings       graphics profile {:?}: {}{}",
        profile,
        if set.is_empty() {
            "every option at default (app own values)".to_owned()
        } else {
            format!(
                "{} of {} options set: {}",
                set.len(),
                opts.len(),
                set.join(", ")
            )
        },
        if fixed.is_empty() {
            String::new()
        } else {
            format!("; fixed by the environment: {}", fixed.join(", "))
        }
    );
    for o in opts
        .iter()
        .filter(|o| matches!(o.def.target, Target::OutputSize { .. }))
    {
        let given = match (&o.env, o.running) {
            (Some((_, v)), _) => format!("{} from {}", o.number(*v), o.def.env.map(|e| format!("{e:?}")).unwrap_or_default()),
            (None, Some(i)) => format!("{} from the graphics profile", o.def.choices[i].text),
            (None, None) => "app own, its saved setting".to_owned(),
        };
        println!("resolution     app output size this run: {given}");
    }
    *state() = Some(State {
        opts,
        extras,
        menu: Menu::Menu::default(),
        manager: None,
        live: false,
        applied: false,
    });
}

pub fn hooked(manager: &'static SettingsManager, live: bool) {
    LIVE_CURRENT_AT.store(manager.current_at, Ordering::Release);
    // The blur is zeroed here too: a hook that lands after the settings manager
    // was first used would otherwise leave the title's own blur on all session.
    let at = LIVE_MANAGER.load(Ordering::Acquire);
    if at != 0 {
        // SAFETY: a live settings manager seen by `asking`, and the layout just registered.
        unsafe { zero_blur(at + manager.current_at) };
    }
    if let Some(s) = state().as_mut() {
        s.manager = Some(manager);
        s.live = live;
    }
}

pub(in crate::Runtime::Settings) unsafe fn read(block: *const u8, at: usize, kind: Kind) -> f64 {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => f64::from(p.read()),
            Kind::U32 => f64::from(p.cast::<u32>().read_unaligned()),
            Kind::I32 => f64::from(p.cast::<i32>().read_unaligned()),
            Kind::F32 => f64::from(p.cast::<f32>().read_unaligned()),
        }
    }
}

pub(in crate::Runtime::Settings) unsafe fn write(block: *mut u8, at: usize, kind: Kind, v: f64) {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => p.write(u8::from(v != 0.0)),
            Kind::U32 => p.cast::<u32>().write_unaligned(v as u32),
            Kind::I32 => p.cast::<i32>().write_unaligned(v as i32),
            Kind::F32 => p.cast::<f32>().write_unaligned(v as f32),
        }
    }
}

pub(in crate::Runtime::Settings) unsafe fn get(block: *const u8, target: Target) -> Option<f64> {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => Some(read(block, at, kind)),
            Target::OutputSize {
                width_at,
                height_at,
            } => Some(size(
                read(block, width_at, Kind::U32) as u32,
                read(block, height_at, Kind::U32) as u32,
            )),
            Target::UpscalerScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
            | Target::Exposure
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::NvapiCvv
            | Target::FirstPerson
            | Target::Language => None,
        }
    }
}

pub(in crate::Runtime::Settings) unsafe fn put(block: *mut u8, target: Target, v: f64) {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => write(block, at, kind, v),
            Target::OutputSize {
                width_at,
                height_at,
            } => {
                let (w, h) = size_of(v);
                write(block, width_at, Kind::U32, f64::from(w));
                write(block, height_at, Kind::U32, f64::from(h));
                if (w, h) != (3840, 2160) {
                    write(block, 0x638, Kind::Bool, 1.0);
                    write(block, 0x63C, Kind::U32, 3840.0);
                    write(block, 0x640, Kind::U32, 2160.0);
                }
            }
            Target::UpscalerScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
            | Target::Exposure
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::NvapiCvv
            | Target::FirstPerson
            | Target::Language => {}
        }
    }
}

pub unsafe fn applying(block: *mut u8) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let first = !s.applied;
    s.applied = true;
    let mut ours = Vec::new();
    for o in &mut s.opts {
        // SAFETY: the caller's block.
        let Some(was) = (unsafe { get(block, o.def.target) }) else {
            continue;
        };
        match crate::Title::GraphicsProfiles::HardOverride(o.def.key).or_else(|| o.written()) {
            None => o.title = Some(was),
            Some(v) => {
                if first {
                    o.title = Some(was);
                }

                let title_v = if o.def.key == "frame_rate" && v >= 1000.0 {
                    59.0
                } else {
                    v
                };
                // SAFETY: as above, and writable (the caller).
                unsafe { put(block, o.def.target, title_v) };
                if first {
                    ours.push(format!(
                        "{} {} (app {})",
                        o.def.key,
                        o.number(v),
                        o.number(was)
                    ));
                }
            }
        }
    }
    if first {
        println!(
            "settings       app first settings apply: {}",
            if ours.is_empty() {
                "nothing of ours in it".to_owned()
            } else {
                format!("ours put in: {}", ours.join(", "))
            }
        );
    }
}

pub(in crate::Runtime::Settings) static LIVE_CURRENT_AT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);

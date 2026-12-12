use super::*;

pub(in crate::Runtime::Settings) mod Menu {
    pub const TOGGLE: u32 = 1 << 0;
    pub const UP: u32 = 1 << 1;
    pub const DOWN: u32 = 1 << 2;
    pub const LEFT: u32 = 1 << 3;
    pub const RIGHT: u32 = 1 << 4;
    pub const CONFIRM: u32 = 1 << 5;
    pub const BACK: u32 = 1 << 6;
    pub const NEXT_PAGE: u32 = 1 << 7;
    pub const PREV_PAGE: u32 = 1 << 8;
    pub const FIRST_PERSON: u32 = 1 << 9;

    #[derive(Default)]
    pub(in crate::Runtime::Settings) struct Menu;

    pub fn is_open() -> bool {
        false
    }

    pub fn input(_held: u32, _anything: bool) -> bool {
        false
    }
}

pub(in crate::Runtime::Settings) type Pick = Option<usize>;

pub(in crate::Runtime::Settings) struct Opt {
    pub(in crate::Runtime::Settings) def: &'static Setting,
    pub(in crate::Runtime::Settings) wanted: Pick,
    pub(in crate::Runtime::Settings) running: Pick,
    pub(in crate::Runtime::Settings) queued: Option<Pick>,
    pub(in crate::Runtime::Settings) title: Option<f64>,
    pub(in crate::Runtime::Settings) env: Option<(String, f64)>,
}

pub(in crate::Runtime) struct ExtraDef {
    pub(in crate::Runtime) key: &'static str,
    pub(in crate::Runtime) option: Option<crate::System::LaunchOptions::LaunchOption>,
    pub(in crate::Runtime) label_key: &'static str,
    pub(in crate::Runtime) label_fallback: &'static str,
    pub(in crate::Runtime) about_key: &'static str,
    pub(in crate::Runtime) about_fallback: &'static str,

    pub(in crate::Runtime) choices: &'static [(&'static str, &'static str, &'static str)],
    pub(in crate::Runtime) default_idx: usize,
    pub(in crate::Runtime) live: bool,
    pub(in crate::Runtime) is_toggle: bool,
}

pub(in crate::Runtime) const EXTRAS: &[ExtraDef] = &[
    ExtraDef {
        key: "dlss_preset",
        option: Some(crate::System::LaunchOptions::LaunchOption::DlssPreset),
        label_key: "setting.dlss_preset.label",
        label_fallback: "DLSS preset",
        about_key: "setting.dlss_preset.about",
        about_fallback: "DLSS Super Resolution neural model preset: AUTO (default Preset M, Transformer Gen 2), M (Trans 2), K (fast Transformer), E (fastest CNN), F (CNN), J, or L. Saved to SeriesEmu.toml; takes effect at next start.",
        choices: &[
            ("auto", "", "AUTO"),
            ("m", "m", "M (Trans 2)"),
            ("k", "k", "K (Fast Trans)"),
            ("e", "e", "E (CNN Fast)"),
            ("f", "f", "F (CNN)"),
            ("j", "j", "J (Trans)"),
            ("l", "l", "L (Trans 2)"),
        ],
        default_idx: 0,
        live: false,
        is_toggle: false,
    },
    ExtraDef {
        key: "ray_tracing",
        option: Some(crate::System::LaunchOptions::LaunchOption::HardwareRayTracing),
        label_key: "setting.ray_tracing.label",
        label_fallback: "Ray Tracing (HW DXR)",
        about_key: "setting.ray_tracing.about",
        about_fallback: "Hardware-accelerated DXR ray tracing on supported GPUs. Off by default; saved to SeriesEmu.toml and takes effect at next start.",
        choices: &[("off", "0", "off"), ("on", "1", "on")],
        default_idx: 0,
        live: false,
        is_toggle: true,
    },
    ExtraDef {
        key: "fps_pill",
        option: None,
        label_key: "setting.fps_pill.label",
        label_fallback: "Corner FPS pill (1 Hz)",
        about_key: "setting.fps_pill.about",
        about_fallback: "Sleek obsidian + amber corner FPS and Frame Generation pill refreshed once per second (0.000 ms GPU cost while closed). Takes effect immediately.",
        choices: &[("off", "0", "off"), ("on", "1", "on")],
        default_idx: 1,
        live: true,
        is_toggle: true,
    },
    ExtraDef {
        key: "perf_panel",
        option: None,
        label_key: "setting.perf_panel.label",
        label_fallback: "Perf telemetry panel (F9)",
        about_key: "setting.perf_panel.about",
        about_fallback: "Full SeriesEmu performance telemetry panel in the top-left corner (frametime graph, 1%/0.1% lows, GPU%, VRAM pools, pipelines). F9 toggles it too.",
        choices: &[("off", "0", "off"), ("on", "1", "on")],
        default_idx: 0,
        live: true,
        is_toggle: true,
    },
    ExtraDef {
        key: "mnk_mode",
        option: None,
        label_key: "setting.mnk_mode.label",
        label_fallback: "Mouse & keyboard",
        about_key: "setting.mnk_mode.about",
        about_fallback: "Mouse and keyboard input backend: off, on (bindings.ini), SeriesEmuKbm (raw mouse curve + live controls.txt hot-reload; F2/F4 menus in v3), or Mapper (uses SeriesEmuKbm controls.txt in v2.5.1; F4 profiles in v3). Saved to SeriesEmu.toml; takes effect at next start.",
        choices: &[
            ("off", "0", "off"),
            ("on", "1", "on"),
            ("semu_kbm", "semu_kbm", "SeriesEmuKbm"),
            ("mapper", "mapper", "Mapper"),
        ],
        default_idx: 0,
        live: false,
        is_toggle: false,
    },
    ExtraDef {
        key: "ds5_icons",
        option: None,
        label_key: "setting.ds5_icons.label",
        label_fallback: "DualSense button icons",
        about_key: "setting.ds5_icons.about",
        about_fallback: "Show PlayStation DualSense button prompts instead of Xbox icons (off, on, or auto when a DualSense pad is detected). Takes effect at next start.",
        choices: &[
            ("off", "", "off"),
            ("on", "1", "on"),
            ("auto", "auto", "auto"),
        ],
        default_idx: 0,
        live: false,
        is_toggle: false,
    },
    ExtraDef {
        key: "ds5_triggers",
        option: None,
        label_key: "setting.ds5_triggers.label",
        label_fallback: "DualSense adaptive triggers",
        about_key: "setting.ds5_triggers.about",
        about_fallback: "PS5 DualSense adaptive trigger resistance over USB or Bluetooth (off, on, test fixed, or demo presets). Takes effect at next start.",
        choices: &[
            ("off", "", "off"),
            ("on", "1", "on"),
            ("test", "2", "Test (Fixed)"),
            ("demo", "3", "Demo (Presets)"),
        ],
        default_idx: 0,
        live: false,
        is_toggle: false,
    },
];

pub(in crate::Runtime) struct ExtraOpt {
    pub(in crate::Runtime) def: &'static ExtraDef,
    pub(in crate::Runtime) wanted: usize,
    pub(in crate::Runtime) running: usize,
    pub(in crate::Runtime) env_fixed: Option<String>,
}

pub(in crate::Runtime) fn title_case_choice(s: &str) -> String {
    match s {
        "dlss" => return "DLSS".to_owned(),
        "fsr" => return "FSR".to_owned(),
        "mvfg" => return "MVFG".to_owned(),
        "2x" => return "2X".to_owned(),
        "3x" => return "3X".to_owned(),
        "4x" => return "4X".to_owned(),
        "5x" => return "5X".to_owned(),
        "6x" => return "6X".to_owned(),
        _ => {}
    }
    let mut out = String::with_capacity(s.len());
    let mut cap_next = true;
    for ch in s.chars() {
        if cap_next && ch.is_ascii_lowercase() {
            out.push(ch.to_ascii_uppercase());
            cap_next = false;
        } else {
            out.push(ch);
            cap_next = ch == ' ' || ch == '/' || ch == '(';
        }
    }
    out
}

impl ExtraOpt {
    pub(in crate::Runtime) fn display_idx(&self, idx: usize) -> String {
        let (_, _, disp) = self.def.choices[idx.min(self.def.choices.len() - 1)];
        match disp {
            "off" => title_case_choice(crate::System::I18n::text("menu.choice.off")),
            "on" => title_case_choice(crate::System::I18n::text("menu.choice.on")),
            "auto" => title_case_choice(crate::System::I18n::text("menu.choice.auto")),
            other => other.to_owned(),
        }
    }

    pub(in crate::Runtime) fn current_live_idx(&self) -> usize {
        match self.def.key {
            "fps_pill" => usize::from(crate::Graphics::Overlay::Perf::pill_enabled()),
            "perf_panel" => usize::from(crate::Graphics::Overlay::Perf::stats_open()),
            _ => self.wanted,
        }
    }
}

pub(in crate::Runtime::Settings) fn parse_extra(def: &ExtraDef, raw: &str) -> Option<usize> {
    let t = raw.trim();
    def.choices.iter().position(|&(ini, vic, disp)| {
        ini.eq_ignore_ascii_case(t)
            || (!vic.is_empty() && vic.eq_ignore_ascii_case(t))
            || (vic.is_empty() && t.is_empty())
            || disp.eq_ignore_ascii_case(t)
    })
}

pub(in crate::Runtime::Settings) fn apply_extra(def: &ExtraDef, idx: usize) {
    match def.key {
        "dlss_preset" => {
            let ini = def.choices.get(idx).map_or("auto", |c| c.0);
            let preset = match ini {
                "auto" => None,
                "m" => Some(crate::Graphics::Dlss::PRESET_M),
                "k" => Some(crate::Graphics::Dlss::PRESET_K),
                "e" => Some(crate::Graphics::Dlss::PRESET_E),
                "f" => Some(crate::Graphics::Dlss::PRESET_F),
                "j" => Some(crate::Graphics::Dlss::PRESET_J),
                "l" => Some(crate::Graphics::Dlss::PRESET_L),
                _ => None,
            };
            crate::Graphics::Dlss::ask_preset(preset);
        }
        "fps_pill" => crate::Graphics::Overlay::Perf::set_pill_enabled(idx != 0),
        "perf_panel" => crate::Graphics::Overlay::Perf::set_stats_open(idx != 0),
        _ => {}
    }
}

impl Opt {
    pub(in crate::Runtime::Settings) fn written(&self) -> Option<f64> {
        self.env
            .as_ref()
            .map(|e| e.1)
            .or_else(|| self.running.map(|i| self.def.choices[i].value))
    }

    pub(in crate::Runtime::Settings) fn when(&self, live: bool) -> When {
        match self.def.when {
            When::Now | When::Reset if !live && self.def.target.in_block() => {
                When::Start("no hook of the condition of the settings manager's update")
            }
            When::Reset
                if matches!(self.def.target, Target::Upscaler | Target::UpscalerScale)
                    && !crate::Graphics::Dlss::live() =>
            {
                When::Start("neither DLSS nor FSR is there, or no hook of app frame reset")
            }
            w => w,
        }
    }

    pub(in crate::Runtime::Settings) fn text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => self.def.choices[i].text.to_owned(),
            None if let Some(ours) = self.def.target.layer_default() => format!("default ({ours})"),
            None => match self.title {
                Some(v) => format!("title ({})", self.number(v)),
                None => "title".to_owned(),
            },
        }
    }

    pub(in crate::Runtime::Settings) fn display_text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => display_choice(self.def.target, self.def.choices[i].text),
            None if let Some(ours) = self.def.target.layer_default() => {
                let default_word = title_case_choice(crate::System::I18n::text("menu.value.default"));
                let ours_label = match self.def.target {
                    Target::Upscaler | Target::FrameGenerator => "DLSS / FSR".to_owned(),
                    _ => display_choice(self.def.target, ours),
                };
                format!("{default_word} ({ours_label})")
            }
            None => {
                let title_word = title_case_choice(crate::System::I18n::text("menu.value.title"));
                match self.title {
                    Some(v) => format!("{title_word} ({})", self.number(v)),
                    None => title_word,
                }
            }
        }
    }

    pub(in crate::Runtime::Settings) fn is_toggle(&self) -> bool {
        self.def.choices.len() == 2
            && self.def.choices[0].text == "off"
            && self.def.choices[1].text == "on"
    }

    pub(in crate::Runtime::Settings) fn toggle_on(&self) -> bool {
        match self.wanted {
            Some(i) => self.def.choices[i].value != 0.0,
            None => self
                .title
                .map(|v| v != 0.0)
                .unwrap_or_else(|| self.def.target.layer_default() == Some("on")),
        }
    }

    pub(in crate::Runtime::Settings) fn number(&self, v: f64) -> String {
        if let Some(c) = self.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4) {
            return c.text.to_owned();
        }
        if let Target::OutputSize { .. } = self.def.target {
            let (w, h) = size_of(v);
            return format!("{w}x{h}");
        }
        let t = format!("{v:.3}");
        t.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

pub(in crate::Runtime::Settings) struct State {
    pub(in crate::Runtime::Settings) opts: Vec<Opt>,
    pub(in crate::Runtime::Settings) extras: Vec<ExtraOpt>,
    pub(in crate::Runtime::Settings) menu: Menu::Menu,
    pub(in crate::Runtime::Settings) manager: Option<&'static SettingsManager>,
    pub(in crate::Runtime::Settings) live: bool,
    pub(in crate::Runtime::Settings) applied: bool,
}

pub(in crate::Runtime::Settings) static STATE: Mutex<Option<State>> = Mutex::new(None);

pub(in crate::Runtime::Settings) static QUEUED: AtomicBool = AtomicBool::new(false);

pub(in crate::Runtime::Settings) fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Runtime::Settings) fn parse(s: &Setting, value: &str) -> Option<Pick> {
    if value.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    if let Some(i) = s
        .choices
        .iter()
        .position(|c| c.text.eq_ignore_ascii_case(value))
    {
        return Some(Some(i));
    }
    let n = value.parse::<f64>().ok()?;
    s.choices
        .iter()
        .position(|c| (c.value - n).abs() < 1e-4)
        .map(Some)
}

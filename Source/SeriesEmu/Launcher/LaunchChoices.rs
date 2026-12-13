use super::*;
use SeriesEmuCore::System::LaunchOptions::LaunchOption;

pub(in crate::Launcher) const RESOLUTIONS: [&str; 4] = ["1280x720", "1600x900", "1920x1080", "2560x1440"];

pub(in crate::Launcher) const DLSS_MODES: [(&str, &str); 6] = [
    ("off", "Off"),
    ("dlaa", "DLAA"),
    ("quality", "Quality"),
    ("balanced", "Balanced"),
    ("performance", "Performance"),
    ("ultraperformance", "Ultra Perf"),
];

pub(in crate::Launcher) const UP_DLSS: usize = 0;

pub(in crate::Launcher) const UP_FSR: usize = 1;

pub(in crate::Launcher) const UP_OFF: usize = 2;

pub(in crate::Launcher) const OUTPUTS: [(u32, u32); 4] = [(1280, 720), (1600, 900), (1920, 1080), (2560, 1440)];

impl LaunchConfig {
    pub(in crate::Launcher) fn upscaler(&self) -> usize {
        self.upscaler
            .unwrap_or(if self.dlss_mode == 0 { UP_OFF } else { UP_DLSS })
            .min(UP_OFF)
    }

    /// The render scale the chosen quality gives.
    pub(in crate::Launcher) fn scale(&self) -> f32 {
        match self.dlss_mode {
            1 => 1.0,
            2 => 2.0 / 3.0,
            3 => 0.58,
            5 => 1.0 / 3.0,
            _ => 0.50,
        }
    }

    pub(in crate::Launcher) fn output(&self) -> (u32, u32) {
        OUTPUTS.get(self.resolution).copied().unwrap_or((1920, 1080))
    }
}

pub(in crate::Launcher) fn fsr_files_present() -> bool {
    repo_dir()
        .join("amd-sdk")
        .join("FidelityFX")
        .join("bin")
        .join("amd_fidelityfx_loader_dx12.dll")
        .is_file()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LaunchConfig {
    pub(in crate::Launcher) exe: String,
    pub(in crate::Launcher) console: usize,
    pub(in crate::Launcher) resolution: usize,
    pub(in crate::Launcher) borderless: bool,
    pub(in crate::Launcher) dlss_mode: usize,
    /// 0 DLSS, 1 FSR, 2 off. Absent in configs from before the FSR choice:
    /// then `dlss_mode == 0` meant off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::Launcher) upscaler: Option<usize>,
    pub(in crate::Launcher) fg_times: u32,
    pub(in crate::Launcher) ray_tracing: bool,
    pub(in crate::Launcher) mouse_sens: f32,
    /// Graphics profile: 0 Low end, 1 Mid end, 2 High end (default). Applies at
    /// the next game start.
    pub(in crate::Launcher) graphics_profile: u8,
    /// Frames drawn per second at most: 0 (no cap), 30 or 60.
    pub(in crate::Launcher) fps_cap: u32,
    /// NVIDIA Reflex on (default) or off. Frame generation keeps it on.
    pub(in crate::Launcher) reflex: bool,
    /// Sharpening of the upscaled picture in tenths: 0 off, up to 10.
    pub(in crate::Launcher) sharpening: u32,
}

impl Default for LaunchConfig {
    fn default() -> Self {
        Self {
            exe: String::new(),
            console: 0,
            resolution: 2,
            borderless: true,
            dlss_mode: 4,
            upscaler: None,
            fg_times: 2,
            ray_tracing: false,
            mouse_sens: 1.0,
            graphics_profile: 2,
            fps_cap: 0,
            reflex: true,
            sharpening: 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::Launcher) enum Section {
    Display,
    Graphics,
    Controls,
}

#[derive(Clone)]
pub(in crate::Launcher) struct PrewarmProgress {
    pub(in crate::Launcher) started: Instant,
    pub(in crate::Launcher) fraction: Option<f32>,
    pub(in crate::Launcher) done: usize,
    pub(in crate::Launcher) total: usize,
    pub(in crate::Launcher) stage: String,
}

#[derive(Clone)]
pub(in crate::Launcher) enum PrewarmState {
    Idle,
    Running(PrewarmProgress),
    Done(String),
    Failed(String),
}

pub(in crate::Launcher) struct LauncherApp {
    pub(in crate::Launcher) cfg: LaunchConfig,
    pub(in crate::Launcher) section: Section,
    pub(in crate::Launcher) launched: Arc<Mutex<Option<LaunchConfig>>>,
    pub(in crate::Launcher) prewarm: Arc<Mutex<PrewarmState>>,
    pub(in crate::Launcher) status: Option<(String, Color32)>,
    /// The highlighted row on the current page, moved by the pointer or the
    /// arrow keys.
    pub(in crate::Launcher) focus: usize,
    /// Rows drawn on the current page last frame, for keyboard wrap-around.
    pub(in crate::Launcher) row_count: usize,
    /// Where the next tile of the current page goes.
    pub(in crate::Launcher) grid: Grid,
    /// The focused tile's name and note, shown under the tiles.
    pub(in crate::Launcher) help: Option<(String, String)>,
}

/// The tile grid of a page: four columns, filled left to right, row by row.
#[derive(Clone, Copy, Default)]
pub(in crate::Launcher) struct Grid {
    pub(in crate::Launcher) x: f32,
    pub(in crate::Launcher) y: f32,
    pub(in crate::Launcher) width: f32,
    pub(in crate::Launcher) col: usize,
    pub(in crate::Launcher) bottom: f32,
}

pub(in crate::Launcher) fn repo_dir() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    if exe_dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("release"))
        && let Some(target) = exe_dir.parent()
        && target
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("target"))
        && let Some(root) = target.parent()
    {
        return root.to_path_buf();
    }
    exe_dir
}

pub(in crate::Launcher) fn config_path() -> PathBuf {
    SeriesEmuCore::System::AppPaths::ConfigFile("launcher.toml")
        .unwrap_or_else(|| repo_dir().join("config").join("launcher.toml"))
}

pub(in crate::Launcher) fn load_config() -> LaunchConfig {
    let path = config_path();
    let existed = path.is_file();
    let cfg: LaunchConfig = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default();
    if !existed {
        save_config(&cfg);
    }
    cfg
}

pub(in crate::Launcher) fn save_config(cfg: &LaunchConfig) {
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = toml::to_string_pretty(cfg) {
        let _ = std::fs::write(path, text);
    }
}

pub(in crate::Launcher) fn parse_prewarm_line(line: &str, prog: &mut PrewarmProgress) {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("Preloading ") {
        if let Some(tot) = rest
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<usize>().ok())
        {
            prog.total = tot;
            prog.stage = format!("Preparing {tot} pipelines...");
        }
        return;
    }
    if trimmed.contains("pre-translated") {
        prog.stage = "Compiling pipelines...".into();
        return;
    }
    if let Some(rest) = trimmed.strip_prefix("[preload] ") {
        // Format: "{done} / {total} ({pct:.1}%) | ..."
        let mut parts = rest.split_whitespace();
        let done = parts.next().and_then(|s| s.parse::<usize>().ok());
        let slash = parts.next();
        let total = parts.next().and_then(|s| s.parse::<usize>().ok());
        if let (Some(d), Some("/"), Some(t)) = (done, slash, total) {
            prog.done = d;
            prog.total = t;
            prog.fraction = Some(if t == 0 {
                1.0
            } else {
                (d as f32 / t as f32).clamp(0.0, 1.0)
            });
            prog.stage = format!("{d} / {t} pipelines");
        }
    }
}

pub(in crate::Launcher) fn start_prewarm(_cfg: &LaunchConfig, state: Arc<Mutex<PrewarmState>>, ctx: egui::Context) {
    {
        let mut guard = state.lock().unwrap();
        if matches!(*guard, PrewarmState::Running(_)) {
            return;
        }
        *guard = PrewarmState::Running(PrewarmProgress {
            started: Instant::now(),
            fraction: None,
            done: 0,
            total: 0,
            stage: "Scanning shader cache...".into(),
        });
    }
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        use std::process::Stdio;

        let started = Instant::now();
        let Ok(self_exe) = std::env::current_exe() else {
            *state.lock().unwrap() = PrewarmState::Failed("Executable not found".into());
            ctx.request_repaint();
            return;
        };
        let mut cmd = std::process::Command::new(self_exe);
        cmd.args(["preload", "--used"]);
        cmd.stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                *state.lock().unwrap() = PrewarmState::Failed(format!("Compile failed: {e}"));
                ctx.request_repaint();
                return;
            }
        };
        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let mut guard = state.lock().unwrap();
                if let PrewarmState::Running(ref mut prog) = *guard {
                    parse_prewarm_line(&line, prog);
                }
                drop(guard);
                ctx.request_repaint();
            }
        }
        let outcome = match child.wait() {
            Ok(st) if st.success() => PrewarmState::Done(format!(
                "Shaders ready ({:.1}s)",
                started.elapsed().as_secs_f32()
            )),
            Ok(st) => PrewarmState::Failed(format!("Compile exited ({st})")),
            Err(e) => PrewarmState::Failed(format!("Compile failed: {e}")),
        };
        *state.lock().unwrap() = outcome;
        ctx.request_repaint();
    });
}

pub(in crate::Launcher) fn launch_options(cfg: &LaunchConfig) -> Vec<(LaunchOption, String)> {
    let mut env: Vec<(LaunchOption, String)> = Vec::with_capacity(20);
    let mut add = |k: LaunchOption, v: String| env.push((k, v));

    let root = repo_dir();
    if let Some(game_dir) = Path::new(&cfg.exe).parent() {
        add(LaunchOption::GameDir, game_dir.to_string_lossy().into_owned());
    }
    let sl = root
        .join("nvidia-sdk")
        .join("Streamline")
        .join("bin")
        .join("x64");
    if sl.is_dir() {
        add(LaunchOption::DlssPath, sl.to_string_lossy().into_owned());
    }

    let res = RESOLUTIONS
        .get(cfg.resolution)
        .copied()
        .unwrap_or("1920x1080");
    add(
        LaunchOption::DisplayMode,
        if cfg.borderless {
            "borderless"
        } else {
            "windowed"
        }
        .into(),
    );
    add(LaunchOption::Resolution, res.into());

    let dlss = if cfg.upscaler() == UP_DLSS {
        DLSS_MODES.get(cfg.dlss_mode).map_or("performance", |m| m.0)
    } else {
        "off"
    };
    if dlss != "off" {
        add(LaunchOption::Upscaler, "dlss".into());
        // DLSS's own ratios, each of which lands on the grid with the output's
        // shape. A scale off the true ratio (0.696 was one) gives a render size
        // of another shape, which the upscaler resamples into a smear.
        let scale = match dlss {
            "dlaa" => "1.0".to_owned(),
            "quality" => "0.6666667".to_owned(),
            "balanced" => "0.58".to_owned(),
            "performance" => "0.50".to_owned(),
            "ultraperformance" => "0.33".to_owned(),
            _ => "0.50".to_owned(),
        };
        add(LaunchOption::UpscalerScale, scale);
        // Each mode its own model: the first-generation transformer (K) for DLAA
        // and Balanced, the second (M) for Quality and Performance, and its Ultra
        // Performance one (L) where the render is smallest. K at Quality left a
        // dark smear behind moving characters, and at half size and below it
        // smears what moves.
        let preset = match dlss {
            "quality" | "performance" => "m",
            "ultraperformance" => "l",
            _ => "k",
        };
        add(LaunchOption::DlssPreset, preset.into());
        add(LaunchOption::DlssFastRecord, "1".into());
    } else if cfg.upscaler() == UP_FSR {
        // AMD's PC FSR (FidelityFX SDK DLLs in executable\amd-sdk\FidelityFX\bin).
        add(LaunchOption::Upscaler, "fsr".into());
        add(LaunchOption::FsrUpscaler, "1".into());
        let sdk = root.join("amd-sdk").join("FidelityFX").join("bin");
        if sdk.is_dir() {
            add(LaunchOption::AmdSdkDir, sdk.to_string_lossy().into_owned());
        }
        add(LaunchOption::UpscalerScale, format!("{:.7}", cfg.scale()));
    } else if fsr_files_present() {
        // No upscaling. The title's own upscaler (its console build of FidelityFX) draws
        // nothing on PC, so the title is led to AMD's PC FidelityFX instead, as with FSR,
        // at the full output size: no upscale, only its anti-aliasing.
        add(LaunchOption::Upscaler, "fsr".into());
        add(LaunchOption::FsrUpscaler, "1".into());
        add(
            LaunchOption::AmdSdkDir,
            root.join("amd-sdk").join("FidelityFX").join("bin").to_string_lossy().into_owned(),
        );
        add(LaunchOption::UpscalerScale, "1.0".into());
    } else {
        // No upscaling and no AMD files: DLSS at the full output size (DLAA) in place of
        // the title's own upscaler, which draws nothing on PC.
        add(LaunchOption::Upscaler, "dlss".into());
        add(LaunchOption::UpscalerScale, "1.0".into());
        add(LaunchOption::DlssPreset, "k".into());
        add(LaunchOption::DlssFastRecord, "1".into());
    }

    let fg_on = cfg.fg_times >= 2 && dlss != "off";
    if fg_on {
        let fg_x = cfg.fg_times.clamp(2, 4);
        add(LaunchOption::FrameGenerator, "dlss".into());
        add(LaunchOption::FrameGeneration, format!("{fg_x}x"));
        add(LaunchOption::FrameGenOn, "1".into());
        add(LaunchOption::FrameGenMultiplier, fg_x.to_string());
        if fg_x >= 3 {
            add(LaunchOption::FrameGenNo8GbCap, "1".into());
        }
    } else {
        add(LaunchOption::FrameGeneration, "off".into());
    }

    add(LaunchOption::HardwareRayTracing, if cfg.ray_tracing { "1" } else { "0" }.into());
    add(
        LaunchOption::WindowsBarMb,
        if fg_on || cfg.ray_tracing { "0" } else { "128" }.into(),
    );

    if cfg.ray_tracing {
        add(LaunchOption::RtPositionsMb, "192".into());
    }
    add(
        LaunchOption::FpsCap,
        if matches!(cfg.fps_cap, 30 | 60) { cfg.fps_cap } else { 0 }.to_string(),
    );
    add(LaunchOption::Reflex, if cfg.reflex { "1" } else { "0" }.into());
    add(LaunchOption::Sharpening, format!("{:.1}", cfg.sharpening.min(10) as f32 / 10.0));
    add(
        LaunchOption::MouseSensitivity,
        format!("{:.2}", cfg.mouse_sens.clamp(0.2, 3.0)),
    );

    env
}

/// The game process's side of the launcher: reads the launcher config (the
/// only thing a user changes), hands its options to the core and returns the
/// config. Everything else is built in.
pub(crate) fn ApplyLauncherConfig() -> LaunchConfig {
    let cfg = load_config();
    for (key, value) in launch_options(&cfg) {
        SeriesEmuCore::System::LaunchOptions::Set(key, &value);
    }
    SeriesEmuCore::Title::GraphicsProfiles::Select(
        SeriesEmuCore::Title::GraphicsProfiles::GraphicsProfile::FromIndex(cfg.graphics_profile),
    );
    cfg
}

impl LaunchConfig {
    /// Series X when the launcher's console option is 1, else Series S.
    pub(crate) fn IsSeriesX(&self) -> bool {
        self.console == 1
    }
}

pub(in crate::Launcher) fn launch_game_process(cfg: &LaunchConfig) -> Result<(), String> {
    crate::NvDrs::ensure_shader_heap(&cfg.exe);
    let self_exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let mut cmd = std::process::Command::new(self_exe);
    cmd.arg("play");
    cmd.arg(&cfg.exe);
    cmd.spawn()
        .map_err(|e| format!("Failed to start game process: {e}"))?;
    Ok(())
}

/// Xbox Series hardware and the Xbox dashboard: a black shell, flat tiles, white type,
/// the white focus frame, and the green of the power light, used only where something
/// is on or starts the game.
pub(in crate::Launcher) mod Theme {
    use eframe::egui::Color32;

    pub const SHELL: Color32 = Color32::from_rgb(0x05, 0x06, 0x05);
    pub const PANEL: Color32 = Color32::from_rgb(0x14, 0x16, 0x14);
    pub const TILE: Color32 = Color32::from_rgb(0x16, 0x18, 0x16);
    pub const FOCUS: Color32 = Color32::from_rgb(0x1C, 0x1F, 0x1C);
    pub const EDGE: Color32 = Color32::from_rgb(0x27, 0x2B, 0x27);
    pub const GREEN: Color32 = Color32::from_rgb(0x10, 0x7C, 0x10);
    pub const GREEN_HOT: Color32 = Color32::from_rgb(0x13, 0x8C, 0x13);
    pub const GREEN_LIT: Color32 = Color32::from_rgb(0x2F, 0xC3, 0x35);
    pub const WHITE: Color32 = Color32::from_rgb(0xF4, 0xF6, 0xF3);
    pub const MUTED: Color32 = Color32::from_rgb(0x8A, 0x92, 0x8A);
    pub const DIM: Color32 = Color32::from_rgb(0x4A, 0x50, 0x4A);
    pub const FAINT: Color32 = Color32::from_rgb(0x3C, 0x42, 0x3C);
    pub const FAULT: Color32 = Color32::from_rgb(0xF0, 0x4A, 0x52);

    pub const TITLEBAR_H: f32 = 30.0;
    /// The console side on the left.
    pub const SIDE_W: f32 = 420.0;
    pub const TILE_H: f32 = 112.0;
    pub const GAP: f32 = 8.0;
}

pub(in crate::Launcher) const PAGES: [(Section, &str); 3] = [
    (Section::Display, "Display"),
    (Section::Graphics, "Graphics"),
    (Section::Controls, "Controls"),
];

/// Segoe UI Variable is the face of the Xbox and Windows 11 shells; Segoe UI
/// on older systems; egui's own font if neither is there.
pub(in crate::Launcher) fn install_fonts(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\SegUIVar.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
    ];
    let Some(bytes) = candidates.iter().find_map(|p| std::fs::read(p).ok()) else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert("Shell".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "Shell".to_owned());
    ctx.set_fonts(fonts);
}

pub(in crate::Launcher) fn chevron(p: &egui::Painter, c: egui::Pos2, left: bool, color: Color32) {
    let d = if left { 1.0 } else { -1.0 };
    let stroke = Stroke::new(1.8_f32, color);
    p.line_segment([c + Vec2::new(d * 3.5, -7.0), c + Vec2::new(-d * 3.5, 0.0)], stroke);
    p.line_segment([c + Vec2::new(-d * 3.5, 0.0), c + Vec2::new(d * 3.5, 7.0)], stroke);
}

/// The top of a Series X: round vents over the whole console side, lit green from inside,
/// brightest behind the Play bar (`light`) and dark toward the settings.
pub(in crate::Launcher) fn draw_vent_field(p: &egui::Painter, area: egui::Rect, light: egui::Pos2, glow: f32) {
    let pitch = 13.0;
    let r = 3.1;
    let row_h = pitch * 0.866;
    let rows = (area.height() / row_h) as i32 + 1;
    let cols = (area.width() / pitch) as i32 + 2;
    for row in 0..rows {
        for col in -1..cols {
            let x = area.min.x + col as f32 * pitch + if row % 2 == 1 { pitch * 0.5 } else { 0.0 };
            let y = area.min.y + row as f32 * row_h;
            if x < area.min.x - r || x > area.max.x + r {
                continue;
            }
            let d = (((x - light.x) / 1.6).powi(2) + (y - light.y).powi(2)).sqrt();
            let mut g = (1.0 - d / 380.0).max(0.0).powf(2.4) * glow;
            // Fade out toward the settings side.
            let edge = area.max.x - 70.0;
            if x > edge {
                g *= (1.0 - (x - edge) / 70.0).max(0.0);
            }
            let c = Color32::from_rgb(
                (13.0 + g * 35.0) as u8,
                (15.0 + g * 190.0) as u8,
                (13.0 + g * 45.0) as u8,
            );
            p.circle_filled(egui::pos2(x, y), r, c);
        }
    }
}

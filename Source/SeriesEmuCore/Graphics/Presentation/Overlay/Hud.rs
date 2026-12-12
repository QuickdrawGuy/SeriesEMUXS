use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Picture;
use super::Font::{Weight, rasterize_proportional};

#[derive(Clone, Debug)]
pub(crate) struct HudConfig {
    pub enabled: bool,
    pub toggle_vk: u8,
    pub margin_px: u32,
    pub refresh_hz: u32,
    pub show_fps: bool,
    pub show_gpu: bool,
    pub show_cpu: bool,
    pub show_vram: bool,
    pub show_frametime: bool,
}

impl Default for HudConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            toggle_vk: 0x79,
            margin_px: 24,
            refresh_hz: 2,
            show_fps: true,
            show_gpu: true,
            show_cpu: true,
            show_vram: true,
            show_frametime: true,
        }
    }
}

fn parse_vk(name: &str) -> u8 {
    let s = name.trim().to_ascii_uppercase();
    match s.as_str() {
        "F1" => 0x70,
        "F2" => 0x71,
        "F3" => 0x72,
        "F4" => 0x73,
        "F5" => 0x74,
        "F6" => 0x75,
        "F7" => 0x76,
        "F8" => 0x77,
        "F9" => 0x78,
        "F10" => 0x79,
        "F11" => 0x7A,
        "F12" => 0x7B,
        "INSERT" => 0x2D,
        "HOME" => 0x24,
        _ => 0x79,
    }
}

fn find_semu_toml() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent();
        for _ in 0..4 {
            if let Some(d) = dir {
                let cand = d.join("config").join("SeriesEmu.toml");
                if cand.is_file() {
                    return Some(cand);
                }
                dir = d.parent();
            }
        }
    }
    if let Some(cand) = crate::System::AppPaths::ConfigFile("Options.toml")
        && cand.is_file()
    {
        return Some(cand);
    }
    None
}

fn load_config() -> HudConfig {
    let mut cfg = HudConfig::default();
    let Some(path) = find_semu_toml() else {
        return cfg;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return cfg;
    };
    let mut in_overlay = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_overlay = line.eq_ignore_ascii_case("[overlay]");
            continue;
        }
        if !in_overlay {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim().trim_matches('"').trim_matches('\'');
        match k {
            "enabled" => cfg.enabled = v.eq_ignore_ascii_case("true") || v == "1",
            "toggle_key" => cfg.toggle_vk = parse_vk(v),
            "margin_px" => {
                if let Ok(n) = v.parse::<u32>() {
                    cfg.margin_px = n.clamp(4, 128);
                }
            }
            "refresh_hz" => {
                if let Ok(n) = v.parse::<u32>() {
                    cfg.refresh_hz = n.clamp(1, 10);
                }
            }
            "show_fps" => cfg.show_fps = v.eq_ignore_ascii_case("true") || v == "1",
            "show_gpu" => cfg.show_gpu = v.eq_ignore_ascii_case("true") || v == "1",
            "show_cpu" => cfg.show_cpu = v.eq_ignore_ascii_case("true") || v == "1",
            "show_vram" => cfg.show_vram = v.eq_ignore_ascii_case("true") || v == "1",
            "show_frametime" => cfg.show_frametime = v.eq_ignore_ascii_case("true") || v == "1",
            _ => {}
        }
    }
    cfg
}

pub(crate) fn config() -> &'static HudConfig {
    static CFG: OnceLock<HudConfig> = OnceLock::new();
    CFG.get_or_init(load_config)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudData {
    pub rows: Vec<(&'static str, String)>,
    pub margin_px: u32,
}

struct Sampler {
    last_frame: Option<Instant>,
    last_publish: Instant,
    ema_ms: f32,
    frames_in_window: u32,
    window_start: Instant,
    prev_cpu: Option<(u64, u64, u64)>,
    cpu_pct: f32,
}

impl Default for Sampler {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            last_frame: None,
            last_publish: now - Duration::from_secs(2),
            ema_ms: 0.0,
            frames_in_window: 0,
            window_start: now,
            prev_cpu: None,
            cpu_pct: 0.0,
        }
    }
}

static VISIBLE: OnceLock<AtomicBool> = OnceLock::new();
static KEY_WAS_DOWN: AtomicBool = AtomicBool::new(false);

fn visible_flag() -> &'static AtomicBool {
    VISIBLE.get_or_init(|| AtomicBool::new(config().enabled))
}

#[cfg(windows)]
fn poll_toggle(vk: u8) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // SAFETY: GetAsyncKeyState takes a virtual key code and has no pointer arguments.
    let down = (unsafe { GetAsyncKeyState(i32::from(vk)) } as u16 & 0x8000) != 0;
    let was = KEY_WAS_DOWN.swap(down, Ordering::Relaxed);
    if down && !was {
        let flag = visible_flag();
        let next = !flag.load(Ordering::Acquire);
        flag.store(next, Ordering::Release);
        if !next {
            super::hide_corner();
        }
        return next;
    }
    visible_flag().load(Ordering::Acquire)
}

#[cfg(not(windows))]
fn poll_toggle(_vk: u8) -> bool {
    visible_flag().load(Ordering::Acquire)
}

#[cfg(windows)]
fn sample_cpu_percent(prev: &mut Option<(u64, u64, u64)>) -> f32 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetSystemTimes;

    let mut idle = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut kernel = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut user = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: valid mutable FILETIME pointers.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return 0.0;
    }
    let to_u64 = |ft: FILETIME| (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    let cur = (to_u64(idle), to_u64(kernel), to_u64(user));
    let out = if let Some(p) = *prev {
        let di = cur.0.saturating_sub(p.0);
        let dk = cur.1.saturating_sub(p.1);
        let du = cur.2.saturating_sub(p.2);
        let total = dk.saturating_add(du);
        if total > 0 {
            ((total.saturating_sub(di)) as f64 / total as f64 * 100.0).clamp(0.0, 100.0) as f32
        } else {
            0.0
        }
    } else {
        0.0
    };
    *prev = Some(cur);
    out
}

#[cfg(not(windows))]
fn sample_cpu_percent(_prev: &mut Option<(u64, u64, u64)>) -> f32 {
    0.0
}

fn sample_vram_gb() -> f32 {
    if let Some(groups) = crate::Graphics::Host::host().and_then(|h| h.video_memory_groups()) {
        let used = groups[0][1];
        if used > 0 {
            return used as f32 / (1024.0 * 1024.0 * 1024.0);
        }
    }
    0.0
}

pub(crate) fn on_frame(gpu_busy_pct: Option<f32>, presents_delta_fps: Option<f32>) {
    let cfg = config();
    if !poll_toggle(cfg.toggle_vk) {
        return;
    }
    static STATE: OnceLock<Mutex<Sampler>> = OnceLock::new();
    let mut s = STATE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let now = Instant::now();
    if let Some(prev) = s.last_frame {
        let dt_ms = now.duration_since(prev).as_secs_f32() * 1000.0;
        if dt_ms > 0.1 && dt_ms < 2000.0 {
            s.ema_ms = if s.ema_ms <= 0.0 {
                dt_ms
            } else {
                s.ema_ms * 0.85 + dt_ms * 0.15
            };
        }
    }
    s.last_frame = Some(now);
    s.frames_in_window += 1;

    let interval = Duration::from_millis((1000 / cfg.refresh_hz.max(1)) as u64);
    if now.duration_since(s.last_publish) < interval {
        return;
    }
    s.last_publish = now;

    let win_s = now.duration_since(s.window_start).as_secs_f32().max(0.001);
    let raw_fps = s.frames_in_window as f32 / win_s;
    s.frames_in_window = 0;
    s.window_start = now;

    let total_fps = presents_delta_fps.filter(|v| v.is_finite() && *v > 0.5);
    let fps = total_fps.unwrap_or_else(|| {
        if s.ema_ms > 0.1 {
            1000.0 / s.ema_ms
        } else {
            raw_fps
        }
    });
    let frametime_ms = if total_fps.is_some() && fps > 0.1 {
        1000.0 / fps
    } else if s.ema_ms > 0.1 {
        s.ema_ms
    } else if fps > 0.1 {
        1000.0 / fps
    } else {
        0.0
    };

    s.cpu_pct = sample_cpu_percent(&mut s.prev_cpu);
    let vram_gb = sample_vram_gb();
    let gpu_pct = gpu_busy_pct.unwrap_or(0.0).clamp(0.0, 100.0);

    let mut rows = Vec::with_capacity(5);
    if cfg.show_fps {
        let fg_gen = crate::Graphics::DlssFrameGen::generated_each();
        if fg_gen > 0 {
            rows.push(("FPS", format!("{} ({}x)", fps.round() as u32, fg_gen + 1)));
        } else {
            rows.push(("FPS", format!("{:.0}", fps.round())));
        }
    }
    if let Some(state) = crate::Graphics::DlssFrameGen::state_line() {
        rows.push(("FG", state));
    }
    if cfg.show_gpu {
        rows.push(("GPU", format!("{:.0} %", gpu_pct.round())));
    }
    if cfg.show_cpu {
        rows.push(("CPU", format!("{:.0} %", s.cpu_pct.round())));
    }
    if cfg.show_vram {
        rows.push(("VRAM", format!("{vram_gb:.1} GB")));
    }
    if cfg.show_frametime {
        rows.push(("FRAMETIME", format!("{frametime_ms:.1} ms")));
    }
    let compiling = crate::Graphics::Pipeline::making();
    if compiling > 0 {
        rows.push(("SHADERS", format!("{compiling}")));
    }

    if rows.is_empty() {
        super::hide_corner();
    } else {
        super::show_hud(HudData {
            rows,
            margin_px: cfg.margin_px,
        });
    }
}

#[inline]
fn blend_pixel(dst: &mut [u8; 4], rgb: [u8; 3], a: u8) {
    if a == 0 {
        return;
    }
    let sa = a as f32 / 255.0;
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let sc = rgb[c] as f32;
        let dc = dst[c] as f32;
        let out_c = (sc * sa + dc * da * (1.0 - sa)) / out_a;
        dst[c] = out_c.round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn draw_run(
    pixels: &mut [[u8; 4]],
    canvas_w: u32,
    canvas_h: u32,
    run: &super::Font::TextRun,
    x0: i32,
    y0: i32,
    rgb: [u8; 3],
    alpha_scale: f32,
) {
    for ry in 0..run.height {
        let dy = y0 + ry as i32;
        if dy < 0 || dy >= canvas_h as i32 {
            continue;
        }
        let row_dst = dy as usize * canvas_w as usize;
        let row_src = ry as usize * run.width as usize;
        for rx in 0..run.width {
            let dx = x0 + rx as i32;
            if dx < 0 || dx >= canvas_w as i32 {
                continue;
            }
            let cov = run.alpha[row_src + rx as usize];
            if cov == 0 {
                continue;
            }
            let a = (cov as f32 * alpha_scale).round().clamp(0.0, 255.0) as u8;
            blend_pixel(&mut pixels[row_dst + dx as usize], rgb, a);
        }
    }
}

pub(crate) fn raster_hud(data: &HudData, screen_h: u32) -> Option<(Picture, u32)> {
    if data.rows.is_empty() {
        return None;
    }
    let scale = (screen_h as f32 / 1080.0).clamp(0.75, 2.5);
    let label_px = (13.0 * scale).round().max(11.0) as u32;
    let value_px = (17.0 * scale).round().max(14.0) as u32;
    let row_h = (22.0 * scale).round().max(18.0) as u32;
    let col_gap = (16.0 * scale).round().max(10.0) as u32;
    let pad = 4u32;
    let shadow_off = (1.5 * scale).round().clamp(1.0, 2.0) as i32;

    let mut rendered = Vec::with_capacity(data.rows.len());
    let mut max_label_w = 0u32;
    let mut max_value_w = 0u32;
    for (label, value) in &data.rows {
        let lr = rasterize_proportional(label, label_px, Weight::SemiBold, 0, false)?;
        let vr = rasterize_proportional(value, value_px, Weight::SemiBold, 0, false)?;
        max_label_w = max_label_w.max(lr.advance);
        max_value_w = max_value_w.max(vr.advance);
        rendered.push((lr, vr));
    }

    let width = (pad * 2 + max_label_w + col_gap + max_value_w + shadow_off as u32).max(16);
    let height = (pad * 2 + row_h * rendered.len() as u32 + shadow_off as u32).max(16);
    let mut pixels = vec![[0u8; 4]; (width * height) as usize];

    let label_right_x = (pad + max_label_w) as i32;
    let value_right_x = (pad + max_label_w + col_gap + max_value_w) as i32;

    for (idx, (lr, vr)) in rendered.iter().enumerate() {
        let row_top = (pad + idx as u32 * row_h) as i32;
        let baseline = row_top + (row_h as i32 * 3) / 4;
        let lx = label_right_x - lr.advance as i32 - lr.pad_x as i32;
        let ly = baseline - lr.ascent as i32;
        let vx = value_right_x - vr.advance as i32 - vr.pad_x as i32;
        let vy = baseline - vr.ascent as i32;

        draw_run(
            &mut pixels,
            width,
            height,
            lr,
            lx + shadow_off,
            ly + shadow_off,
            [0, 0, 0],
            0.55,
        );
        draw_run(
            &mut pixels,
            width,
            height,
            vr,
            vx + shadow_off,
            vy + shadow_off,
            [0, 0, 0],
            0.58,
        );

        draw_run(
            &mut pixels,
            width,
            height,
            lr,
            lx,
            ly,
            [255, 255, 255],
            0.70,
        );

        draw_run(&mut pixels, width, height, vr, vx, vy, [255, 255, 255], 1.0);
    }

    let inset = ((data.margin_px as f32 * scale).round() as u32).max(8);
    Some((
        Picture {
            width,
            height,
            pixels,
            alpha_blend: true,
        },
        inset,
    ))
}

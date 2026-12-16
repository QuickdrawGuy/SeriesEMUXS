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
pub(in crate::Launcher) struct LibraryEntry
{
    pub(in crate::Launcher) title: String,
    pub(in crate::Launcher) exe: String,
    pub(in crate::Launcher) console: usize,
    pub(in crate::Launcher) graphics_profile: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::Launcher) cover: Option<String>,
}

impl Default for LibraryEntry
{
    fn default() -> Self
    {
        Self {
            title: String::new(),
            exe: String::new(),
            console: 0,
            graphics_profile: 2,
            cover: None,
        }
    }
}

#[derive(Clone)]
pub(in crate::Launcher) struct GpuSummary
{
    pub(in crate::Launcher) name: String,
    pub(in crate::Launcher) vram_mb: u64,
    pub(in crate::Launcher) is_nvidia: bool,
}

impl GpuSummary
{
    pub(in crate::Launcher) fn detect() -> Self
    {
        if let Some((name, dedicated_bytes, vendor_id)) = SeriesEmuCore::Graphics::Dxgi::primary_gpu_summary()
        {
            Self {
                name,
                vram_mb: dedicated_bytes >> 20,
                is_nvidia: vendor_id == 0x10DE,
            }
        }
        else
        {
            Self {
                name: "GPU".into(),
                vram_mb: 0,
                is_nvidia: false,
            }
        }
    }

    pub(in crate::Launcher) fn short_label(&self) -> String
    {
        let clean = self
            .name
            .replace("NVIDIA GeForce ", "")
            .replace("NVIDIA ", "")
            .replace("AMD Radeon(TM) ", "Radeon ")
            .replace("AMD ", "")
            .replace(" Laptop GPU", "");
        let trimmed = clean.trim();
        if self.vram_mb > 0
        {
            let gb = ((self.vram_mb as f64 / 1024.0).round() as u64).max(1);
            format!("{trimmed}  •  {gb} GB")
        }
        else
        {
            trimmed.to_owned()
        }
    }

    pub(in crate::Launcher) fn supports_series_x(&self) -> bool
    {
        self.vram_mb == 0 || self.vram_mb > 6_656
    }

    pub(in crate::Launcher) fn supports_ray_tracing(&self) -> bool
    {
        self.vram_mb == 0 || self.vram_mb > 6_656
    }

    pub(in crate::Launcher) fn supports_frame_gen(&self, is_dlss: bool) -> bool
    {
        if self.vram_mb == 0
        {
            return true;
        }
        if is_dlss
        {
            self.vram_mb > 6_656
        }
        else
        {
            self.vram_mb > 4_608
        }
    }
}

pub(in crate::Launcher) fn runtime_file_status() -> [(&'static str, bool); 3]
{
    let root = repo_dir();
    let d3d12 = root.join("D3D12").join("D3D12Core.dll").is_file();
    let dlss = root
        .join("nvidia-sdk")
        .join("Streamline")
        .join("bin")
        .join("x64")
        .join("sl.interposer.dll")
        .is_file()
        || root.join("nvngx_dlss.dll").is_file();
    let fsr = fsr_files_present();
    [
        ("Direct3D 12 Agility SDK", d3d12),
        ("NVIDIA DLSS", dlss),
        ("AMD FSR 3", fsr),
    ]
}

pub(in crate::Launcher) fn missing_runtime_hint() -> Option<String>
{
    let root = repo_dir();
    let d3d12 = root.join("D3D12").join("D3D12Core.dll").is_file();
    if !d3d12
    {
        return Some("Direct3D 12 Agility SDK (D3D12\\D3D12Core.dll) not found.".into());
    }
    None
}

pub(in crate::Launcher) fn local_clock_hhmm() -> String
{
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::sync::OnceLock;
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

        #[repr(C)]
        #[derive(Default)]
        struct SystemTimeWin
        {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        type GetLocalTimeFn = unsafe extern "system" fn(*mut SystemTimeWin);

        static FN_PTR: OnceLock<Option<GetLocalTimeFn>> = OnceLock::new();
        if let Some(get_local) = *FN_PTR.get_or_init(|| {
            // SAFETY: kernel32.dll is always loaded in every Win32 process.
            let h = unsafe { GetModuleHandleA(b"kernel32.dll\0".as_ptr()) };
            if !h.is_null()
            {
                // SAFETY: valid module handle and NUL-terminated symbol name.
                if let Some(p) = unsafe { GetProcAddress(h, b"GetLocalTime\0".as_ptr()) }
                {
                    // SAFETY: GetLocalTime signature matches GetLocalTimeFn.
                    let f: GetLocalTimeFn = unsafe { std::mem::transmute::<*const c_void, GetLocalTimeFn>(p as *const c_void) };
                    return Some(f);
                }
            }
            None
        })
        {
            let mut st = SystemTimeWin::default();
            // SAFETY: valid stack-allocated SystemTimeWin pointer.
            unsafe { get_local(&mut st) };
            return format!("{:02}:{:02}", st.hour, st.minute);
        }
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
        % 86_400;
    format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60)
}

pub(in crate::Launcher) fn cache_size_bytes() -> u64
{
    let Some(dir) = SeriesEmuCore::System::AppPaths::CacheDir() else
    {
        return 0;
    };
    let mut bytes = 0u64;
    for entry in walkdir::WalkDir::new(&dir).into_iter().flatten()
    {
        if let Ok(meta) = entry.metadata()
            && meta.is_file()
        {
            bytes = bytes.saturating_add(meta.len());
        }
    }
    bytes
}

pub(in crate::Launcher) fn format_size_label(bytes: u64) -> String
{
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= GB
    {
        format!("{:.1} GB cached", bytes as f64 / GB)
    }
    else
    {
        format!("{} MB cached", (bytes as f64 / MB).round() as u64)
    }
}

pub(in crate::Launcher) fn export_debug_zip() -> Result<String, String>
{
    let Some(dir) = SeriesEmuCore::System::DebugMode::latest_debug_dir() else
    {
        return Err("No debug logs found yet.".into());
    };
    let zip_path = dir.with_extension("zip");
    let status = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Compress-Archive -Path '{}' -DestinationPath '{}' -Force",
                dir.display(),
                zip_path.display()
            ),
        ])
        .status()
        .map_err(|e| format!("Could not create zip: {e}"))?;
    if status.success()
    {
        if let Some(parent) = zip_path.parent()
        {
            let _ = std::process::Command::new("explorer").arg(parent).spawn();
        }
        Ok(format!(
            "Exported {}",
            zip_path.file_name().and_then(|s| s.to_str()).unwrap_or("debug.zip")
        ))
    }
    else
    {
        Err("Failed to create debug zip.".into())
    }
}

pub(in crate::Launcher) fn import_saves_zip(zip_file: &Path) -> Result<String, String>
{
    let Some(dst) = saves_dir() else
    {
        return Err("Could not locate saves folder.".into());
    };
    if dst.exists()
    {
        let _ = backup_saves_now();
    }
    let _ = std::fs::create_dir_all(&dst);
    let status = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
                zip_file.display(),
                dst.display()
            ),
        ])
        .status()
        .map_err(|e| format!("Import failed: {e}"))?;
    if status.success()
    {
        Ok("Saves imported (previous saves backed up).".into())
    }
    else
    {
        Err("Could not extract save archive.".into())
    }
}

pub(in crate::Launcher) fn title_from_exe(exe: &str) -> String
{
    let p = Path::new(exe);
    if let Some(parent) = p.parent().and_then(|d| d.file_name()).and_then(|n| n.to_str())
    {
        let clean = parent.trim();
        if !clean.is_empty() && !clean.eq_ignore_ascii_case("bin") && !clean.eq_ignore_ascii_case("x64")
        {
            return clean.to_owned();
        }
    }
    p.file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled")
        .to_owned()
}

pub(in crate::Launcher) fn screenshots_dir() -> Option<PathBuf>
{
    SeriesEmuCore::System::AppPaths::Root().map(|r| r.join("screenshots"))
}

pub(in crate::Launcher) fn scan_screenshots() -> Vec<PathBuf>
{
    let Some(dir) = screenshots_dir() else
    {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else
    {
        return Vec::new();
    };
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file()
            {
                return None;
            }
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp")
            {
                return None;
            }
            let modified = e.metadata().ok()?.modified().unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, p))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, p)| p).collect()
}

fn extract_xml_attr(xml: &str, attr: &str) -> Option<String>
{
    let pat = format!("{attr}=\"");
    let start = xml.find(&pat)? + pat.len();
    let end = xml[start..].find('"')?;
    let val = xml[start..start + end].trim();
    (!val.is_empty()).then(|| val.replace('\\', "/"))
}

fn is_supported_image_ext(p: &Path) -> bool
{
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp"))
}

fn is_generic_user_dir(dir: &Path) -> bool
{
    dir.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "desktop" | "downloads" | "documents" | "pictures" | "users" | "games"
            )
        })
}

/*Auto-discover GDK / Scarlett cover art: checks MicrosoftGame.config first, then Assets/Graphics/game root (never scanning Desktop/Downloads).*/
pub(in crate::Launcher) fn discover_cover_for_exe(exe: &str) -> Option<PathBuf>
{
    let exe_path = Path::new(exe);
    let mut roots: Vec<PathBuf> = Vec::with_capacity(3);
    let mut cur = exe_path.parent();
    for _ in 0..3
    {
        if let Some(dir) = cur
        {
            if is_generic_user_dir(dir)
            {
                break;
            }
            roots.push(dir.to_path_buf());
            cur = dir.parent();
        }
        else
        {
            break;
        }
    }

    /*1. Prefer xbs_splash.png in the game folder (root, Assets/, or Graphics/) as the default cover/hero.*/
    for root in &roots
    {
        for sub in [root.clone(), root.join("Assets"), root.join("Graphics")]
        {
            let candidate = sub.join("xbs_splash.png");
            if candidate.is_file()
            {
                return Some(candidate);
            }
        }
    }

    /*2. Check MicrosoftGame.config in each parent root for SplashScreenImage, Square480x480Logo, Square150x150Logo, StoreLogo.*/
    for root in &roots
    {
        let cfg_path = root.join("MicrosoftGame.config");
        if let Ok(xml) = std::fs::read_to_string(&cfg_path)
        {
            for attr in ["SplashScreenImage", "Square480x480Logo", "Square150x150Logo", "StoreLogo"]
            {
                if let Some(rel) = extract_xml_attr(&xml, attr)
                {
                    let candidate = root.join(&rel);
                    if candidate.is_file() && is_supported_image_ext(&candidate)
                    {
                        return Some(candidate);
                    }
                }
            }
        }
    }

    /*2. Search Assets/, Graphics/, and game root for *cover*, *logo*, *splash*, *boxart*. Only allow generic fallback inside Assets/Graphics.*/
    let mut search_dirs: Vec<(PathBuf, bool)> = Vec::new();
    for root in &roots
    {
        search_dirs.push((root.join("Assets"), true));
        search_dirs.push((root.join("Graphics"), true));
        search_dirs.push((root.clone(), false));
    }

    let mut fallback: Option<PathBuf> = None;
    for (dir, allow_any) in search_dirs
    {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten()
        {
            let p = entry.path();
            if !p.is_file() || !is_supported_image_ext(&p)
            {
                continue;
            }
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if name.contains("cover")
                || name.contains("logo")
                || name.contains("splash")
                || name.contains("boxart")
            {
                return Some(p);
            }
            if allow_any && fallback.is_none()
            {
                fallback = Some(p);
            }
        }
    }
    fallback
}

pub(in crate::Launcher) fn load_image_texture(
    ctx: &egui::Context,
    path: &Path,
    max_dim: u32,
) -> Result<egui::TextureHandle, String>
{
    /*Sniff actual file header bytes (handles JPEG/WebP files saved with a .png extension).*/
    let reader = image::ImageReader::open(path)
        .map_err(|e| format!("Could not open image: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Could not detect image format: {e}"))?;
    let img = reader
        .decode()
        .map_err(|e| format!("Unsupported or invalid image: {e}"))?;
    let resized = if img.width() > max_dim || img.height() > max_dim
    {
        img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
    }
    else
    {
        img
    };
    let rgba = resized.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    let key = format!("img:{}", path.display());
    Ok(ctx.load_texture(key, color_img, egui::TextureOptions::LINEAR))
}

pub(in crate::Launcher) fn aspect_fill_uv(tex_size: Vec2, target_size: Vec2) -> egui::Rect
{
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || target_size.x <= 0.0 || target_size.y <= 0.0
    {
        return egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    }
    let tex_aspect = tex_size.x / tex_size.y;
    let dst_aspect = target_size.x / target_size.y;
    if tex_aspect > dst_aspect
    {
        let keep = dst_aspect / tex_aspect;
        let pad = (1.0 - keep) * 0.5;
        egui::Rect::from_min_max(egui::pos2(pad, 0.0), egui::pos2(1.0 - pad, 1.0))
    }
    else
    {
        let keep = tex_aspect / dst_aspect;
        let pad = (1.0 - keep) * 0.5;
        egui::Rect::from_min_max(egui::pos2(0.0, pad), egui::pos2(1.0, 1.0 - pad))
    }
}

pub(in crate::Launcher) fn saves_dir() -> Option<PathBuf>
{
    SeriesEmuCore::System::AppPaths::SavesDir()
}

pub(in crate::Launcher) fn start_clear_cache(state: Arc<Mutex<PrewarmState>>, ctx: egui::Context)
{
    {
        let mut guard = state.lock().unwrap();
        if matches!(*guard, PrewarmState::Running(_))
        {
            return;
        }
        *guard = PrewarmState::Running(PrewarmProgress {
            started: Instant::now(),
            fraction: None,
            done: 0,
            total: 0,
            stage: "Scanning cache...".into(),
        });
    }
    ctx.request_repaint();

    std::thread::spawn(move || {
        let Some(dir) = SeriesEmuCore::System::AppPaths::CacheDir() else
        {
            *state.lock().unwrap() = PrewarmState::Failed("Could not locate shader cache.".into());
            ctx.request_repaint();
            return;
        };
        if !dir.exists()
        {
            *state.lock().unwrap() = PrewarmState::Done("Shader cache is already empty.".into());
            ctx.request_repaint();
            return;
        }

        let mut files: Vec<PathBuf> = Vec::new();
        let mut dirs: Vec<PathBuf> = Vec::new();
        let mut total_bytes: u64 = 0;
        for entry in walkdir::WalkDir::new(&dir).into_iter().flatten()
        {
            let p = entry.path().to_path_buf();
            if p == dir
            {
                continue;
            }
            if entry.file_type().is_file()
            {
                /*Preserve the recorded pipeline catalog so Compile works immediately after Clear without relaunching the game.*/
                let keep = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| {
                        matches!(
                            name.to_ascii_lowercase().as_str(),
                            "created-pipelines.bin"
                                | "created-shaders.bin"
                                | "quad-pipelines.bin"
                                | "early-pipelines.txt"
                        )
                    });
                if keep
                {
                    continue;
                }
                if let Ok(meta) = entry.metadata()
                {
                    total_bytes = total_bytes.saturating_add(meta.len());
                }
                files.push(p);
            }
            else if entry.file_type().is_dir()
            {
                dirs.push(p);
            }
        }

        let total = files.len();
        {
            let mut guard = state.lock().unwrap();
            if let PrewarmState::Running(ref mut prog) = *guard
            {
                prog.total = total;
                prog.fraction = Some(if total == 0 { 1.0 } else { 0.0 });
                prog.stage = format!("Clearing {total} files...");
            }
        }
        ctx.request_repaint();

        let mut removed = 0usize;
        for (idx, file) in files.iter().enumerate()
        {
            if std::fs::remove_file(file).is_ok()
            {
                removed += 1;
            }
            if (idx & 31) == 31 || idx + 1 == total
            {
                let mut guard = state.lock().unwrap();
                if let PrewarmState::Running(ref mut prog) = *guard
                {
                    prog.done = idx + 1;
                    prog.fraction = Some(((idx + 1) as f32 / total.max(1) as f32).clamp(0.0, 1.0));
                    prog.stage = format!("Clearing {} / {}", idx + 1, total);
                }
                drop(guard);
                ctx.request_repaint();
            }
        }
        /*Remove empty subdirectories deepest-first.*/
        dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        for d in dirs
        {
            let _ = std::fs::remove_dir(&d);
        }

        let freed = format_size_label(total_bytes).replace(" cached", "");
        *state.lock().unwrap() = PrewarmState::Done(format!("Cleared cache ({removed} files, {freed})."));
        ctx.request_repaint();
    });
}

pub(in crate::Launcher) fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<usize, String>
{
    std::fs::create_dir_all(dst).map_err(|e| format!("Create dir failed: {e}"))?;
    let mut count = 0usize;
    for entry in walkdir::WalkDir::new(src).into_iter().flatten()
    {
        let rel = entry.path().strip_prefix(src).map_err(|e| format!("Path error: {e}"))?;
        if rel.as_os_str().is_empty()
        {
            continue;
        }
        let target = dst.join(rel);
        if entry.file_type().is_dir()
        {
            std::fs::create_dir_all(&target).map_err(|e| format!("Create subdir failed: {e}"))?;
        }
        else if entry.file_type().is_file()
        {
            if let Some(p) = target.parent()
            {
                let _ = std::fs::create_dir_all(p);
            }
            std::fs::copy(entry.path(), &target).map_err(|e| format!("Copy failed: {e}"))?;
            count += 1;
        }
    }
    Ok(count)
}

pub(in crate::Launcher) fn backup_saves_now() -> Result<String, String>
{
    let Some(src) = saves_dir() else
    {
        return Err("Could not locate saves directory.".into());
    };
    if !src.exists()
    {
        return Err("No saves exist yet to back up.".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let dst = src.with_file_name(format!("saves_backup_{stamp}"));
    let n = copy_dir_recursive(&src, &dst)?;
    Ok(format!("Backed up {n} save file(s) to {}.", dst.file_name().and_then(|s| s.to_str()).unwrap_or("backup")))
}

pub(in crate::Launcher) fn import_saves_from(folder: &Path) -> Result<String, String>
{
    let Some(dst) = saves_dir() else
    {
        return Err("Could not locate saves directory.".into());
    };
    if dst.exists()
    {
        let _ = backup_saves_now();
    }
    let n = copy_dir_recursive(folder, &dst)?;
    Ok(format!("Imported {n} save file(s) (previous saves backed up)."))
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
    /// Toggleable Debug & Diagnostics Mode (default false).
    pub(in crate::Launcher) debug_mode: bool,
    /// Optional D3D12 GPU-Based Validation when Debug Mode is on (default false).
    pub(in crate::Launcher) gpu_validation: bool,
    /// Multi-game library entries.
    #[serde(default)]
    pub(in crate::Launcher) library: Vec<LibraryEntry>,
    /// Index of the active game in `library`.
    #[serde(default)]
    pub(in crate::Launcher) selected_game: usize,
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
            debug_mode: false,
            gpu_validation: false,
            library: Vec::new(),
            selected_game: 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::Launcher) enum GuideBlade
{
    None,
    Library,
    Gallery,
    Display,
    Graphics,
    Controls,
    Settings,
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

pub(in crate::Launcher) struct LauncherApp
{
    pub(in crate::Launcher) cfg: LaunchConfig,
    pub(in crate::Launcher) gpu: GpuSummary,
    pub(in crate::Launcher) cache_bytes: u64,
    pub(in crate::Launcher) blade: GuideBlade,
    pub(in crate::Launcher) missing_runtime: Option<String>,
    pub(in crate::Launcher) launched: Arc<Mutex<Option<LaunchConfig>>>,
    pub(in crate::Launcher) prewarm: Arc<Mutex<PrewarmState>>,
    pub(in crate::Launcher) status: Option<(String, Color32, Instant)>,
    pub(in crate::Launcher) prev_pad_buttons: u16,
    pub(in crate::Launcher) pad_connected: bool,
    pub(in crate::Launcher) context_tile: Option<usize>,
    pub(in crate::Launcher) textures: std::collections::HashMap<PathBuf, Option<egui::TextureHandle>>,
    pub(in crate::Launcher) auto_covers: std::collections::HashMap<String, Option<PathBuf>>,
    pub(in crate::Launcher) screenshots: Vec<PathBuf>,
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

pub(in crate::Launcher) fn load_config() -> LaunchConfig
{
    let path = config_path();
    let existed = path.is_file();
    let mut cfg: LaunchConfig = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default();
    if cfg.library.is_empty() && !cfg.exe.is_empty()
    {
        cfg.library.push(LibraryEntry {
            title: title_from_exe(&cfg.exe),
            exe: cfg.exe.clone(),
            console: cfg.console,
            graphics_profile: cfg.graphics_profile,
            cover: None,
        });
        cfg.selected_game = 0;
    }
    if !cfg.library.is_empty()
    {
        cfg.selected_game = cfg.selected_game.min(cfg.library.len() - 1);
    }
    if !existed
    {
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

pub(in crate::Launcher) fn start_prewarm(cfg: &LaunchConfig, state: Arc<Mutex<PrewarmState>>, ctx: egui::Context) {
    let hw_rt = cfg.ray_tracing && GpuSummary::detect().supports_ray_tracing();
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
        if hw_rt {
            cmd.arg("--hw-rt");
        }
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
        let mut saw_any_pipelines = false;
        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let mut guard = state.lock().unwrap();
                if let PrewarmState::Running(ref mut prog) = *guard {
                    parse_prewarm_line(&line, prog);
                    if prog.total > 0 {
                        saw_any_pipelines = true;
                    }
                }
                drop(guard);
                ctx.request_repaint();
            }
        }
        let outcome = match child.wait() {
            Ok(st) if st.success() && !saw_any_pipelines => {
                PrewarmState::Failed("Launch the game once first to record shaders.".into())
            }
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
        /*Defer DLSS preset selection to Dlss/StatusOps::default_preset_for so Turing/Ampere
        RTX 3050/3060/Laptop GPUs use CNN Preset E while Ada/Blackwell use Transformer Gen 2.*/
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
        add(LaunchOption::DlssFastRecord, "1".into());
    }

    /*Cross-vendor Frame Generation auto-routing: DLSS FG on NVIDIA+DLSS, AMD FSR 3 FG on AMD/Intel/FSR.*/
    let gpu = GpuSummary::detect();
    let use_dlss_fg = gpu.is_nvidia && dlss != "off";
    let fg_allowed = gpu.supports_frame_gen(use_dlss_fg);
    let fg_on = cfg.fg_times >= 2 && fg_allowed;
    if fg_on
    {
        if use_dlss_fg
        {
            let fg_x = cfg.fg_times.clamp(2, 4);
            add(LaunchOption::FrameGenerator, "dlss".into());
            add(LaunchOption::FrameGeneration, format!("{fg_x}x"));
            add(LaunchOption::FrameGenOn, "1".into());
            add(LaunchOption::FrameGenMultiplier, fg_x.to_string());
            if fg_x >= 3
            {
                add(LaunchOption::FrameGenNo8GbCap, "1".into());
            }
        }
        else
        {
            /*AMD FSR 3 Frame Generation (2x interpolation) for AMD/Intel/FSR paths.*/
            let sdk = root.join("amd-sdk").join("FidelityFX").join("bin");
            if sdk.is_dir()
            {
                add(LaunchOption::AmdSdkDir, sdk.to_string_lossy().into_owned());
            }
            add(LaunchOption::FrameGenerator, "fsr".into());
            add(LaunchOption::FrameGeneration, "2x".into());
            add(LaunchOption::FrameGenOn, "1".into());
            add(LaunchOption::FrameGenMultiplier, "2".into());
        }
    }
    else
    {
        add(LaunchOption::FrameGeneration, "off".into());
    }

    let rt_effective = cfg.ray_tracing && gpu.supports_ray_tracing();
    add(LaunchOption::HardwareRayTracing, if rt_effective { "1" } else { "0" }.into());
    add(
        LaunchOption::WindowsBarMb,
        if fg_on || rt_effective { "0" } else { "128" }.into(),
    );

    if rt_effective
    {
        // Keep 192 MB on 8 GB GPUs so total VRAM stays below CardMemory::target() (~5.45 GB)
        // and avoids triggering continuous over-target eviction/FPS drops.
        let rt_pos_mb = if gpu.vram_mb >= 10_240
        {
            "512"
        }
        else
        {
            "192"
        };
        add(LaunchOption::RtPositionsMb, rt_pos_mb.into());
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
    add(LaunchOption::DebugMode, if cfg.debug_mode { "1" } else { "0" }.into());
    add(
        LaunchOption::GpuBasedValidation,
        if cfg.debug_mode && cfg.gpu_validation { "1" } else { "0" }.into(),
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

/*Modern Console Home Dashboard palette: smooth dark slate canvas, opaque 96% Guide blades, recessed segmented tracks, and Xbox Console Green.*/
pub(in crate::Launcher) mod Theme
{
    use eframe::egui::Color32;

    pub const SHELL: Color32 = Color32::from_rgb(0x0B, 0x0F, 0x14);
    /*96% opaque rich dark charcoal (#12161D at 245/255 alpha) so background text never bleeds through.*/
    pub const BLADE_BG: Color32 = Color32::from_rgba_premultiplied(17, 21, 28, 246);
    pub const PANEL: Color32 = Color32::from_rgb(0x14, 0x19, 0x22);
    /*88% opaque dark card surface (#141922) for the bottom 4-card strip.*/
    pub const CARD_BG: Color32 = Color32::from_rgba_premultiplied(18, 22, 30, 224);
    pub const CARD_HOT: Color32 = Color32::from_rgba_premultiplied(24, 30, 40, 236);
    /*Subtle rounded setting row containers inside blades.*/
    pub const ROW_BG: Color32 = Color32::from_rgba_premultiplied(9, 9, 9, 9);
    pub const ROW_HOT: Color32 = Color32::from_rgba_premultiplied(15, 15, 15, 15);
    /*Unified recessed segmented control track (#1A2029) and pill toggle off state (#2A313D).*/
    pub const TRACK_BG: Color32 = Color32::from_rgb(0x1A, 0x20, 0x29);
    pub const TOGGLE_OFF: Color32 = Color32::from_rgb(0x2A, 0x31, 0x3D);
    /*Borderless tonal buttons (8% / 14% white) and glass top-bar circles.*/
    pub const TONAL: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);
    pub const TONAL_HOVER: Color32 = Color32::from_rgba_premultiplied(36, 36, 36, 36);
    pub const GLASS_CIRCLE: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);
    pub const GLASS_CIRCLE_HOT: Color32 = Color32::from_rgba_premultiplied(36, 36, 36, 36);
    pub const GLASS_BORDER: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);
    pub const BLADE_BORDER: Color32 = Color32::from_rgba_premultiplied(26, 26, 26, 26);
    pub const DIVIDER: Color32 = Color32::from_rgba_premultiplied(18, 18, 18, 18);
    pub const TILE: Color32 = Color32::from_rgb(0x16, 0x1C, 0x24);
    pub const GREEN: Color32 = Color32::from_rgb(0x10, 0x7C, 0x10);
    pub const GREEN_HOT: Color32 = Color32::from_rgb(0x18, 0x98, 0x18);
    pub const GREEN_LIT: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x40);
    pub const WHITE: Color32 = Color32::from_rgb(0xF5, 0xF7, 0xFA);
    pub const MUTED: Color32 = Color32::from_rgb(0x9A, 0xA5, 0xB4);
    pub const SECTION_HDR: Color32 = Color32::from_rgb(0x7B, 0x87, 0x94);
    pub const LEGEND: Color32 = Color32::from_rgb(0x7E, 0x8A, 0x98);
    pub const DIM: Color32 = Color32::from_rgb(0x55, 0x60, 0x6C);
    pub const FAULT: Color32 = Color32::from_rgb(0xF0, 0x54, 0x54);
    pub const WARN: Color32 = Color32::from_rgb(0xE6, 0xA7, 0x3A);

    pub const TITLEBAR_H: f32 = 30.0;
    pub const GAP: f32 = 12.0;
}

pub(in crate::Launcher) const BLADE_CYCLE: [GuideBlade; 6] = [
    GuideBlade::Library,
    GuideBlade::Gallery,
    GuideBlade::Display,
    GuideBlade::Graphics,
    GuideBlade::Controls,
    GuideBlade::Settings,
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

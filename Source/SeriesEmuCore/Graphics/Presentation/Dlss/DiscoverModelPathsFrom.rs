use super::*;

impl Map {
    pub(in crate::Graphics::Presentation::Dlss) fn slot(&self, index: usize) -> usize {
        // SAFETY: a live map from the core; its table has 17 entries and

        unsafe { (*self.params).vtable.add(index).read() }
    }

    pub(crate) fn set_u32(&self, name: &std::ffi::CStr, value: u32) {
        // SAFETY: the table's entry for this overload ([`Layout`]).
        let f: unsafe extern "C" fn(*mut Params, *const u8, u32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_u32)) };
        // SAFETY: a live map and a terminated name.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_i32(&self, name: &std::ffi::CStr, value: i32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, i32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_i32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_f32(&self, name: &std::ffi::CStr, value: f32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, f32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_f32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_resource(&self, name: &std::ffi::CStr, value: *mut c_void) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *mut c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_d3d12)) };
        // SAFETY: as `set_u32`; NGX holds no reference to the resource.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_pointer(&self, name: &std::ffi::CStr, value: *const c_void) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *const c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_pointer)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(in crate::Graphics::Presentation::Dlss) fn get(&self, index: usize, name: &std::ffi::CStr) -> Option<u64> {
        let mut out = 0u64;
        // SAFETY: the table's entry; every overload takes a pointer to at

        let f: unsafe extern "C" fn(*const Params, *const u8, *mut u64) -> u32 =
            unsafe { std::mem::transmute(self.slot(index)) };
        // SAFETY: a live map, a terminated name and eight writable bytes.
        let result = unsafe { f(self.params, name.as_ptr().cast(), &mut out) };
        succeeded(result).then_some(out)
    }

    pub(crate) fn get_i32(&self, name: &std::ffi::CStr) -> Option<i32> {
        self.get(self.layout.get_i32, name).map(|v| v as u32 as i32)
    }

    pub(crate) fn get_u32(&self, name: &std::ffi::CStr) -> Option<u32> {
        self.get(self.layout.get_u32, name).map(|v| v as u32)
    }
}

pub(crate) struct Ngx {
    pub(crate) capability: GetParams,
    pub(crate) allocate: GetParams,
    pub(crate) destroy: DestroyParams,
    pub(crate) create: CreateFeature,
    pub(crate) evaluate: EvaluateFeature,
    pub(crate) release: ReleaseFeature,
    pub(crate) layout: Layout,
    pub(in crate::Graphics::Presentation::Dlss) preset: u32,
    pub(in crate::Graphics::Presentation::Dlss) negate_jitter: bool,
}

// SAFETY: function pointers into the core, and plain values.
unsafe impl Send for Ngx {}

// SAFETY: as above; calls into NGX go under [`LOCK`].
unsafe impl Sync for Ngx {}

pub(in crate::Graphics::Presentation::Dlss) static NGX: OnceLock<Ngx> = OnceLock::new();

pub(crate) fn ngx() -> Option<&'static Ngx> {
    NGX.get()
}

pub(in crate::Graphics::Presentation::Dlss) static LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Graphics::Presentation::Dlss) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub(in crate::Graphics::Presentation::Dlss) fn core_folders() -> Vec<String> {
    [
        (
            r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\NGXCore",
            "NGXPath",
        ),
        (
            r"SYSTEM\CurrentControlSet\Services\nvlddmkm\NGXCore",
            "NGXPath",
        ),
        (r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "FullPath"),
    ]
    .into_iter()
    .filter_map(|(key, value)| registry_text(key, value))
    .collect()
}

pub(in crate::Graphics::Presentation::Dlss) fn registry_text(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let key = wide(key);
    let value = wide(value);
    let mut buffer = vec![0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: terminated strings and a buffer of `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

pub(in crate::Graphics::Presentation::Dlss) fn load_core() -> Result<(usize, String), String> {
    if !crate::Graphics::Device::is_discrete_nvidia() {
        return Err("host adapter is not a discrete NVIDIA GPU; skipping NGX core load".to_owned());
    }
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    let mut tried = Vec::new();
    let named = core_folders()
        .into_iter()
        .map(|folder| format!(r"{}\_nvngx.dll", folder.trim_end_matches('\\')));
    for path in named.chain(["_nvngx.dll".to_owned(), "nvngx.dll".to_owned()]) {
        let w = wide(&path);
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(w.as_ptr()) };
        if !module.is_null() {
            return Ok((module as usize, path));
        }
        tried.push(path);
    }
    Err(format!("no NGX core ({})", tried.join(", ")))
}

pub(in crate::Graphics::Presentation::Dlss) fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    // SAFETY: a loaded module and a terminated name.
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!("the NGX core has no {}", name.to_string_lossy())),
    }
}

pub(in crate::Graphics::Presentation::Dlss) const LOG_REPEAT_EVERY: u64 = 1000;

pub(crate) fn log_repeat(text: &str) -> Option<u64> {
    static SEEN: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    log_repeat_in(seen.get_or_insert_with(HashMap::new), text)
}

pub(in crate::Graphics::Presentation::Dlss) fn log_repeat_in(seen: &mut HashMap<String, u64>, text: &str) -> Option<u64> {
    let key = message_key(text);

    if seen.len() >= 4096 && !seen.contains_key(key) {
        return Some(1);
    }
    let times = seen.entry(key.to_owned()).or_insert(0);
    *times += 1;
    (*times == 1 || (*times).is_multiple_of(LOG_REPEAT_EVERY)).then_some(*times)
}

pub(in crate::Graphics::Presentation::Dlss) fn message_key(text: &str) -> &str {
    let mut rest = text.trim_start();
    while let Some(after) = rest.strip_prefix('[') {
        match after.find(']') {
            Some(end) => rest = after[end + 1..].trim_start(),
            None => break,
        }
    }
    rest
}

pub(in crate::Graphics::Presentation::Dlss) unsafe extern "C" fn ngx_log(message: *const u8, _level: u32, _feature: i32) {
    if message.is_null() {
        return;
    }
    // SAFETY: NGX passes a terminated string, valid for the call.
    let text = unsafe { std::ffi::CStr::from_ptr(message.cast()) };
    let text = text.to_string_lossy();
    let text = text.trim_end();
    if let Some(times) = log_repeat(text) {
        if times == 1 {
            tracing::debug!("NGX: {text}");
        } else {
            tracing::debug!(
                "NGX: {text} (said {times} times so far; logged every {LOG_REPEAT_EVERY}th)"
            );
        }
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn probe(allocate: GetParams, destroy: DestroyParams) -> Option<Layout> {
    for layout in LAYOUTS {
        let mut params = std::ptr::null_mut();
        // SAFETY: the core's export; it writes the map's pointer.
        if !succeeded(unsafe { allocate(&mut params) }) || params.is_null() {
            return None;
        }
        let map = Map { params, layout };
        map.set_u32(c"SeriesEmu.probe.u32", 0x1234_5678);
        map.set_f32(c"SeriesEmu.probe.f32", 2.5);
        let whole = map.get_u32(c"SeriesEmu.probe.u32") == Some(0x1234_5678)
            && map.get(layout.get_f32, c"SeriesEmu.probe.f32").map(|v| v as u32)
                == Some(2.5f32.to_bits());
        // SAFETY: a map from `allocate`.
        unsafe { destroy(params) };
        if whole {
            return Some(layout);
        }
    }
    None
}

pub(in crate::Graphics::Presentation::Dlss) fn parse_preset(raw: &str) -> Option<u32> {
    let v = raw.trim();
    if v.is_empty() {
        return None;
    }
    if v.eq_ignore_ascii_case("auto") || v.eq_ignore_ascii_case("default") {
        return Some(PRESET_AUTO);
    }
    if let Ok(n) = v.parse::<u32>() {
        return (n <= 15).then_some(n);
    }
    match v.to_ascii_uppercase().as_bytes() {
        [c @ b'A'..=b'O'] => Some(u32::from(c - b'A') + 1),
        _ => None,
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn preset_with_reason() -> (u32, &'static str) {
    let env_raw = env_var(Some(crate::System::LaunchOptions::LaunchOption::DlssPreset));
    let vendor_id = crate::Graphics::Device::adapter_vendor_id();
    let device_id = crate::Graphics::Device::adapter_device_id();
    let adapter_name = crate::Graphics::Device::active_adapter().map(|a| a.name.as_str());
    default_preset_for(env_raw.as_deref(), vendor_id, device_id, adapter_name)
}

pub(in crate::Graphics::Presentation::Dlss) fn preset() -> u32 {
    preset_with_reason().0
}

pub(in crate::Graphics::Presentation::Dlss) fn preset_name(preset: u32) -> String {
    match preset {
        PRESET_AUTO => "auto (default)".to_owned(),
        1..=15 => char::from(b'A' + (preset - 1) as u8).to_string(),
        n => n.to_string(),
    }
}

pub(in crate::Graphics::Presentation::Dlss) fn discover_model_paths_from(
    explicit: &[PathBuf],
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
    local_app_data: Option<&Path>,
) -> Vec<PathBuf> {
    let mut candidates: Vec<(PathBuf, bool)> = Vec::new();
    for p in explicit {
        if !p.as_os_str().is_empty() {
            candidates.push((p.clone(), true));
        }
    }
    let mut push_sdk_roots = |base: &Path| {
        candidates.push((
            base.join("nvidia-sdk")
                .join("Streamline")
                .join("bin")
                .join("x64"),
            false,
        ));
        candidates.push((
            base.join("nvidia-sdk")
                .join("DLSS")
                .join("lib")
                .join("Windows_x86_64")
                .join("rel"),
            false,
        ));
        candidates.push((base.join("nvidia-sdk").join("DLSS"), false));
        candidates.push((base.join("nvidia-sdk"), false));
        candidates.push((base.join("dlss"), false));
    };
    if let Some(dir) = exe_dir {
        push_sdk_roots(dir);

        if let Some(repo) = dir.parent().and_then(Path::parent) {
            push_sdk_roots(repo);
        }
    }
    if let Some(dir) = cwd {
        push_sdk_roots(dir);
    }
    if let Some(app_data) = local_app_data {
        for app in [crate::System::AppPaths::APP_DIR_NAME] {
            let sdk = app_data.join(app).join("nvidia-sdk");
            candidates.push((sdk.join("Streamline").join("bin").join("x64"), false));
            candidates.push((
                sdk.join("DLSS")
                    .join("lib")
                    .join("Windows_x86_64")
                    .join("rel"),
                false,
            ));
            candidates.push((sdk, false));
        }
    }

    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (dir, keep_even_if_missing) in candidates {
        if !keep_even_if_missing && !dir.is_dir() {
            continue;
        }
        let key = dir
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase();
        if key.is_empty() || seen.iter().any(|s| s == &key) {
            continue;
        }
        seen.push(key);
        out.push(dir);
    }

    out.sort_by_key(|dir| {
        let has_dll = dir.join("nvngx_dlss.dll").is_file() || dir.join("nvngx_dlssg.dll").is_file();
        u8::from(!has_dll)
    });
    out
}

pub(in crate::Graphics::Presentation::Dlss) fn discover_model_paths() -> Vec<PathBuf> {
    let explicit: Vec<PathBuf> = crate::System::LaunchOptions::Get(crate::System::LaunchOptions::LaunchOption::DlssPath)
    .into_iter()
    .map(|v| v.trim().to_owned())
    .filter(|v| !v.is_empty())
    .map(PathBuf::from)
    .collect();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let cwd = std::env::current_dir().ok();
    let local_app_data = crate::System::LaunchOptions::LocalAppData()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    discover_model_paths_from(
        &explicit,
        exe_dir.as_deref(),
        cwd.as_deref(),
        local_app_data.as_deref(),
    )
}

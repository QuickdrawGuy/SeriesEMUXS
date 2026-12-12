use std::path::Path;

use anyhow::{Context, Result};

use crate::{Console, Unimplemented};

pub fn run(
    exe: &Path,
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    console: Console,
    stream_budget: Option<u64>,
    card_budget: Option<u64>,
    log_path: Option<&Path>,
    title_args: &[String],
) -> Result<()> {
    use SeriesEmuCore::Runtime::{HleResolver, HostPolicy};
    use SeriesEmuCore::Execution::{BindReport, UnimplementedPolicy, WithTitleDlls};
    use std::sync::Arc;

    SeriesEmuCore::Runtime::Modules::Lifecycle::wait_for_previous();
    println!("SeriesEmu    Xbox Series native runtime for Windows");
    if let Some(log) = log_path {
        println!("log            {}", log.display());
    }
    let cfg = SeriesEmuCore::System::Config::load()?;
    let original = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let prepared = SeriesEmuCore::Execution::prepare(&original)?;
    let hash = prepared.original_hash.to_hex();
    let build = SeriesEmuCore::Title::identify(&hash);
    match build {
        Some(build) => println!("build          {} ({hash})", build.label),
        None => println!("build          unknown ({hash})"),
    }

    let images = cfg.cache_subdir("images")?;
    SeriesEmuCore::Runtime::Modules::D3D12x::use_shader_cache(cfg.cache_subdir("shaders")?);

    SeriesEmuCore::Runtime::Modules::D3D12x::ShaderReplace::open().map_err(anyhow::Error::msg)?;
    if execute {
        crate::Warmup::spawn_auto_stamp_after_warmup(cfg.cache_dir.clone());
    }

    SeriesEmuCore::Runtime::Modules::DirectStorage::use_cache(cfg.cache_subdir("storage")?);
    let image = SeriesEmuCore::Execution::load(&prepared, &images)?;

    if let Some(heartbeat) =
        SeriesEmuCore::Execution::watchdog_heartbeat(image.base(), &prepared.original_hash)
    {
        SeriesEmuCore::Runtime::Modules::D3D12x::feed_watchdog_at(heartbeat);
    }

    drop(prepared);
    drop(original);
    SeriesEmuCore::Runtime::Runtime::set_main_image(image.base());
    SeriesEmuCore::Runtime::Runtime::set_image_path(image.base(), exe);
    SeriesEmuCore::Runtime::Modules::Kernel::set_title_args(exe, title_args);
    println!(
        "mapped at      {:#x} (preferred {:#x})",
        image.base(),
        image.info().image_base
    );
    let resolver = HleResolver::new(if strict {
        HostPolicy::none()
    } else {
        HostPolicy::default()
    });
    let wanted = |dll: &str| title_dll(&resolver.host, dll);
    let title_dir = exe.parent().unwrap_or(Path::new("."));

    let manifest =
        std::fs::read_to_string(title_dir.join("MicrosoftGame.config")).unwrap_or_default();
    let title = SeriesEmuCore::Runtime::Runtime::Title::from_manifest(&manifest);
    let title_id = format!("{:08X}", title.id);
    let storage = cfg.data_subdir(&format!("{title_id}/storage"))?;
    println!(
        "title          {title_id}, storage {} ({} MB)",
        storage.display(),
        title.storage_bytes >> 20
    );

    SeriesEmuCore::Runtime::Modules::Files::mount_at('G', title_dir);
    let temp = cfg.data_subdir(&format!("{title_id}/temp"))?;
    SeriesEmuCore::Runtime::Modules::Files::mount_at('T', &temp);
    SeriesEmuCore::Runtime::Runtime::set_title(SeriesEmuCore::Runtime::Runtime::Title { storage, ..title });
    if execute {
        match SeriesEmuCore::Runtime::Settings::SaveShare::apply_pending_import(&cfg.data_dir, &title_id) {
            Ok(Some(msg)) => {
                tracing::info!(title_id = %title_id, "{msg}");
                println!("save_share     {msg}");
            }
            Ok(None) => {}
            Err(err) => {
                tracing::warn!(title_id = %title_id, error = %err, "pending save import failed");
                println!("save_share     WARNING: pending save import failed: {err}");
            }
        }
    }
    SeriesEmuCore::Runtime::ConsoleModel::set(match console {
        Console::SeriesX => SeriesEmuCore::Runtime::ConsoleModel::Console::SeriesX,
        Console::SeriesS => SeriesEmuCore::Runtime::ConsoleModel::Console::SeriesS,
    });
    println!(
        "console        {}",
        SeriesEmuCore::Runtime::ConsoleModel::current().name()
    );
    SeriesEmuCore::Runtime::CardMemory::ask(card_budget.map(|mb| mb << 20));
    let dlls = SeriesEmuCore::Execution::load_title_dlls(image.info(), title_dir, &images, &wanted)?;
    for (name, dll) in &dlls {
        println!("title dll      {name} at {:#x}", dll.base());
        SeriesEmuCore::Runtime::Runtime::set_image_path(dll.base(), &title_dir.join(name));
    }

    let policy = match unimplemented {
        Unimplemented::Trap => UnimplementedPolicy::Trap,
        Unimplemented::Zero => UnimplementedPolicy::ReturnZero,
    };
    let with_dlls = WithTitleDlls {
        inner: &resolver,
        dlls: &dlls,
    };
    let show = |name: &str, report: BindReport| {
        println!(
            "bound          {name}: {} hle, {} host, {} title, {} missing",
            report.hle,
            report.host,
            report.title,
            report.missing.len()
        );
        for m in &report.missing {
            println!("  missing      {}!{}", m.dll, m.symbol);
        }
    };
    for (name, dll) in &dlls {
        show(name, dll.bind_imports(&with_dlls, policy)?);
    }
    let exe_name = exe.file_name().unwrap_or_default().to_string_lossy();
    show(&exe_name, image.bind_imports(&with_dlls, policy)?);
    if !execute {
        println!("not executing (pass --execute to start the title)");
        return Ok(());
    }

    {
        let prompts_env = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| Err::<String, std::env::VarError>(std::env::VarError::NotPresent).ok());
        let env_lc = prompts_env
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase());
        let style = match env_lc.as_deref() {
            Some("xbox") => None,
            Some("playstation" | "ps" | "dualsense") => {
                Some(SeriesEmuCore::Title::Prompts::Style::PlayStation)
            }
            Some("keys" | "keycaps" | "keyboard" | "kb") => {
                Some(SeriesEmuCore::Title::Prompts::Style::KeyCaps)
            }
            _ if SeriesEmuCore::Runtime::Modules::GameInput::playstation_pad_present() => {
                Some(SeriesEmuCore::Title::Prompts::Style::PlayStation)
            }
            _ => None,
        };
        if let Some(style) = style {
            let label = match style {
                SeriesEmuCore::Title::Prompts::Style::PlayStation => "PlayStation symbols",
                SeriesEmuCore::Title::Prompts::Style::KeyCaps => "Keyboard key caps",
            };

            if style == SeriesEmuCore::Title::Prompts::Style::KeyCaps
                && SeriesEmuCore::Runtime::Modules::GameInput::Mouse::mnk_enabled()
            {
                let keys = if SeriesEmuCore::Runtime::Modules::GameInput::Mouse::semu_kbm_active() {
                    SeriesEmuCore::Runtime::Modules::GameInput::KbmBridge::bound_keys()
                } else {
                    SeriesEmuCore::Runtime::Modules::GameInput::Mouse::bound_keys()
                };
                SeriesEmuCore::Title::Prompts::use_bound_keys(keys);
            }

            if let Some(b) = build {
                match unsafe {
                    SeriesEmuCore::Title::Prompts::Hook::install(&image, b.key_prompts, style)
                } {
                    Ok(()) => println!("prompts        {label}: hook placed"),
                    Err(refused) => println!("prompts        {label}: {refused}"),
                }
            }
        }
        SeriesEmuCore::Runtime::Modules::GameInput::install_dualsense_triggers();
    }

    SeriesEmuCore::Runtime::Modules::Placement::start();

    SeriesEmuCore::Runtime::Settings::load();
    if let Some(res) = SeriesEmuCore::Runtime::Settings::requested_resolution() {
        crate::Patches::ui_pool_for_resolution(
            &hash,
            image.base(),
            matches!(console, Console::SeriesS),
            res,
        );
    }
    SeriesEmuCore::Execution::report_crashes();
    if let Some(crashDir) = SeriesEmuCore::System::AppPaths::CrashDir() {
        SeriesEmuCore::Execution::log_crashes_to(
            crashDir.join(format!("crash-{}.txt", SeriesEmuCore::System::Logging::StampNow())),
        );
    }
    SeriesEmuCore::Runtime::Modules::Kernel::report_host_aborts();
    SeriesEmuCore::Runtime::Runtime::use_console_timers();

    SeriesEmuCore::Runtime::Modules::D3D12x::stacks_at_stall(SeriesEmuCore::Execution::dump_stacks);

    crate::Workers::recording_threads(&hash, image.base());
    bvh_builder(&image, &hash)?;
    crate::Patches::constant_uploads(&hash, image.base());
    crate::Patches::capacities(&hash, image.base());
    crate::Pieces::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::Patches::stream_pager(&hash, image.base(), stream_budget.map(|mb| mb << 20))
        .map_err(anyhow::Error::msg)?;
    crate::Mips::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::Patches::streamed_final(&hash, image.base());
    crate::Patches::render_phases(&hash, image.base());
    crate::Patches::render_phases_create(&hash, image.base());
    crate::Patches::reflex(&hash, image.base());
    crate::Patches::global_tables(&hash, image.base());
    crate::Patches::descriptor_tables(&hash, image.base());
    crate::Patches::wcheap_final(&hash, image.base());
    dlss(&hash, &image)?;
    crate::Patches::view_pool_free(&hash, image.base());
    crate::Patches::stream_band_choice(&hash, image.base());
    crate::Patches::settings(&hash, image.base());
    crate::Patches::first_person(&hash, image.base());
    crate::Patches::rain_height_range(&hash, image.base());
    crate::Patches::audio_lock_fix(&hash, image.base());

    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { SeriesEmuCore::Runtime::MapMouse::install(image.base()) };
    // join wake: every place compared byte for byte first.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { SeriesEmuCore::Runtime::JoinWake::install(image.base()) };
    // profile=1`: sampling profiler, reported to the log every 5 s.
    SeriesEmuCore::Runtime::Profile::start(image.base());
    crate::CopyBack::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::Patches::video_planes(&hash, image.base());
    crate::HeapEvents::heap_events(&hash, image.base());

    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { SeriesEmuCore::Runtime::MouseHook::install(image.base()) };
    let late = LateDlls {
        host: resolver.host.clone(),
        title_dir: title_dir.to_owned(),
        cache_dir: images,
        policy,
        mapped: std::sync::Mutex::new(dlls.clone()),
        lock: LoaderLock::default(),
    };
    SeriesEmuCore::Runtime::Runtime::set_title_dll_loader(Box::new(move |file| {
        late.load(file, show).map_err(|e| format!("{e:#}"))
    }));
    // SAFETY: imports are bound; from here on we run title code.
    let main = unsafe {
        Arc::new(image).spawn_main(dlls, SeriesEmuCore::Runtime::Modules::Placement::title_thread)?
    };
    let code = main
        .join()
        .map_err(|_| anyhow::anyhow!("title main thread panicked"))??;
    println!("title exited with {code}");
    Ok(())
}

fn bvh_builder(image: &SeriesEmuCore::Execution::LoadedImage, hash: &str) -> Result<()> {
    use SeriesEmuCore::Runtime::Bvh;
    const DLL: &str = "xboxbvhbuilder";
    const PREBUILD: &str = "?GetRaytracingAccelerationStructurePrebuildInfo@XboxBvhBuilder@@";
    let imports = [
        (PREBUILD, Bvh::prebuild as *const () as usize),
        (
            "?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@",
            Bvh::build as *const () as usize,
        ),
        (
            "?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@",
            Bvh::rehydrate as *const () as usize,
        ),
        (
            "?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@",
            Bvh::copy as *const () as usize,
        ),
    ];
    let hw_rt = SeriesEmuCore::ShaderIr::Emit::hw_rt();

    let bound = |symbol: &str| {
        image
            .bound_import(DLL, symbol)
            .is_some_and(|(_, at)| at != 0)
    };
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| !bound(symbol)) {
        tracing::warn!(
            "hook: none for the ray-tracing structure builder: no bound import {missing}"
        );
        return Ok(());
    }
    if hw_rt && !crate::Patches::bvh_memory(hash, image.base()) {
        tracing::warn!(
            "hook: none for the ray-tracing structure builder: its structure memory's functions are not detoured"
        );
        return Ok(());
    }
    let mut console_prebuild = 0;
    for (symbol, entry) in imports {
        let original = image.hook_import(DLL, symbol, entry)?;
        if symbol == PREBUILD {
            console_prebuild = original.unwrap_or(0);
        }
        tracing::debug!(hw_rt, "hook: {symbol} (ray-tracing structure builder)");
    }
    Bvh::now_hooked(console_prebuild);
    if !hw_rt {
        println!(
            "ray tracing    off: builder calls hooked as no-ops; host BLAS/TLAS and 512 MiB positions pool skipped"
        );
    }
    Ok(())
}

fn dlss(hash: &str, image: &SeriesEmuCore::Execution::LoadedImage) -> Result<()> {
    use SeriesEmuCore::Runtime::Dlss;
    if !Dlss::wanted() {
        return Ok(());
    }
    let not_used = |why: &str| {
        println!("dlss           not used: {why}");
        Dlss::not_used(why);
    };
    const DLL: &str = "amd_fidelityfx_loader_xbox";
    let Some(mode) = SeriesEmuCore::Title::Hooks::hooks(hash).and_then(|h| h.upscaler_mode) else {
        not_used("no hooks for this build (the upscaler's pick)");
        return Ok(());
    };
    let imports = [
        (
            "ffxCreateContext",
            Dlss::create_context as *const () as usize,
        ),
        (
            "ffxDestroyContext",
            Dlss::destroy_context as *const () as usize,
        ),
        ("ffxDispatch", Dlss::dispatch as *const () as usize),
        ("ffxQuery", Dlss::query as *const () as usize),
    ];
    if let Some((missing, _)) = imports
        .iter()
        .find(|(symbol, _)| image.bound_import(DLL, symbol).is_none())
    {
        not_used(&format!("no import {missing}"));
        return Ok(());
    }

    let mut ready = false;
    for (upscaler, name, prepared) in [
        (Dlss::DLSS, "DLSS", Dlss::prepare()),
        (Dlss::FSR, "FSR", SeriesEmuCore::Runtime::Fsr::prepare()),
    ] {
        match prepared {
            Ok(line) => {
                println!("dlss           {name}: {line}");
                ready = true;
            }
            Err(why) => {
                println!("dlss           {name} not there: {why}");
                Dlss::missing(upscaler, &why);
            }
        }
    }
    if !ready {
        not_used("neither DLSS nor FSR is there");
        return Ok(());
    }

    for (symbol, entry) in imports {
        image.hook_import(DLL, symbol, entry)?;
        tracing::debug!("hook: {symbol}");
    }
    if crate::Patches::upscaler_mode(image.base(), &mode) {
        crate::Patches::camera_source(hash, image.base());

        for line in SeriesEmuCore::Runtime::DlssFrameGen::prepare() {
            println!("dlss           {line}");
        }
    }
    Ok(())
}


fn title_dll(host: &SeriesEmuCore::Runtime::HostPolicy, dll: &str) -> bool {
    !host.allows(dll) && !SeriesEmuCore::Runtime::registry().iter().any(|m| m.serves(dll))
}

struct LateDlls {
    host: SeriesEmuCore::Runtime::HostPolicy,
    title_dir: std::path::PathBuf,
    cache_dir: std::path::PathBuf,
    policy: SeriesEmuCore::Execution::UnimplementedPolicy,

    mapped: std::sync::Mutex<Vec<(String, SeriesEmuCore::Execution::LoadedImage)>>,
    lock: LoaderLock,
}

impl LateDlls {
    fn load(
        &self,
        file: &str,
        show: impl Fn(&str, SeriesEmuCore::Execution::BindReport),
    ) -> Result<Option<usize>> {
        use SeriesEmuCore::Runtime::Runtime::{forget_image, image_named, set_image_path};

        self.lock.hold(|| {
            if let Some(base) = image_named(file) {
                return Ok(Some(base));
            }
            let new = {
                let mut mapped = self.mapped.lock().unwrap_or_else(|e| e.into_inner());
                let wanted = |dll: &str| title_dll(&self.host, dll) && image_named(dll).is_none();
                let new = SeriesEmuCore::Execution::load_title_dll(
                    file,
                    &self.title_dir,
                    &self.cache_dir,
                    &wanted,
                )?;
                let hle = SeriesEmuCore::Runtime::HleResolver::new(self.host.clone());
                let old = SeriesEmuCore::Execution::WithTitleDlls {
                    inner: &hle,
                    dlls: &mapped,
                };
                let resolver = SeriesEmuCore::Execution::WithTitleDlls {
                    inner: &old,
                    dlls: &new,
                };
                for (name, dll) in &new {
                    println!(
                        "title dll      {name} at {:#x} (loaded by the title)",
                        dll.base()
                    );
                    show(name, dll.bind_imports(&resolver, self.policy)?);
                    set_image_path(dll.base(), &self.title_dir.join(name));
                }

                mapped.extend(new.iter().cloned());
                new
            };
            let failed = new.iter().enumerate().find_map(|(i, (name, dll))| {
                // SAFETY: bound above, dependencies attached first.
                let attached = unsafe { dll.attach() };
                attached
                    .err()
                    .map(|e| (i, e.context(format!("attaching {name}"))))
            });
            let Some((i, error)) = failed else {
                return Ok(new.last().map(|(_, dll)| dll.base()));
            };

            let bases: Vec<_> = new.iter().map(|(_, d)| d.base()).collect();
            self.mapped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(_, d)| !bases.contains(&d.base()));
            for (_, done) in new[..=i].iter().rev() {
                // SAFETY: attached (or failing to) on this thread just now.
                unsafe { done.detach() };
            }
            for (_, dll) in new {
                forget_image(dll.base());
                // SAFETY: detached, and no title code holds it yet.
                unsafe { dll.unload() };
            }
            Err(error)
        })
    }
}

#[derive(Default)]
struct LoaderLock {
    owner: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)>,
    free: std::sync::Condvar,
}

impl LoaderLock {
    fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        let me = std::thread::current().id();
        let lock = || self.owner.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut owner = lock();
            while owner.0.is_some_and(|o| o != me) {
                owner = self.free.wait(owner).unwrap_or_else(|e| e.into_inner());
            }
            *owner = (Some(me), owner.1 + 1);
        }
        let result = f();
        let mut owner = lock();
        owner.1 -= 1;
        if owner.1 == 0 {
            owner.0 = None;
            self.free.notify_one();
        }
        result
    }
}

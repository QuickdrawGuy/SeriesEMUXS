use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;

fn resolve_cache_dir() -> Result<PathBuf> {
    Ok(SeriesEmuCore::System::Config::load()?.cache_dir)
}

fn hardware_ray_tracing() -> bool {
    SeriesEmuCore::System::LaunchOptions::Get(
        SeriesEmuCore::System::LaunchOptions::LaunchOption::HardwareRayTracing,
    )
    .is_some_and(|v| v.trim() == "1")
}

/// The key of the shaders a preload made: the translator's sources, the
/// ray tracing choice and the replacement shaders.
pub fn compute_shader_key() -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"semu-shader-key-v3\n");
    hasher.update(env!("CARGO_PKG_VERSION").as_bytes());
    hasher.update(b"\n");

    for src in SeriesEmuCore::ShaderIr::sources() {
        hasher.update(src.as_bytes());
        hasher.update(b"\0");
    }

    hasher.update(if hardware_ray_tracing() { b"hw_rt=1\n" } else { b"hw_rt=0\n" });

    let _ = SeriesEmuCore::Runtime::Modules::D3D12x::ShaderReplace::open();
    hasher.update(b"shader_replace=");
    hasher.update(&SeriesEmuCore::Runtime::Modules::D3D12x::ShaderReplace::digest());
    hasher.update(b"\n");

    hasher.finalize().to_hex().to_string()
}

pub fn append_preloaded_key(pipelines_dir: &Path, key: &str) -> Result<()> {
    let low = key.trim().to_ascii_lowercase();
    if low.len() != 64 || !low.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(());
    }
    std::fs::create_dir_all(pipelines_dir)?;
    let path = pipelines_dir.join("preloaded-keys.txt");
    let mut keys: Vec<String> = Vec::new();
    if let Ok(text) = std::fs::read_to_string(&path) {
        for raw in text.lines() {
            let t = raw
                .trim()
                .trim_start_matches('\u{feff}')
                .to_ascii_lowercase();
            if t.len() == 64
                && t.bytes().all(|b| b.is_ascii_hexdigit())
                && !keys.iter().any(|k| k == &t)
            {
                keys.push(t);
            }
        }
    }
    if keys.iter().any(|k| k == &low) {
        return Ok(());
    }
    keys.push(low);
    let mut body = keys.join("\r\n");
    body.push_str("\r\n");
    let tmp = pipelines_dir.join("preloaded-keys.txt.tmp");
    std::fs::write(&tmp, body.as_bytes())?;
    let _ = std::fs::rename(&tmp, &path).or_else(|_| std::fs::write(&path, body.as_bytes()));
    let _ = std::fs::remove_file(&tmp);
    Ok(())
}

pub fn spawn_auto_stamp_after_warmup(cache_dir: PathBuf) {
    let key = compute_shader_key();
    let pipelines_dir = cache_dir.join("pipelines");

    let _ = std::thread::Builder::new()
        .name("SeriesEmu-shader-stamp".into())
        .spawn(move || {
            let mut saw_hold = false;
            for _ in 0..1200 {
                if SeriesEmuCore::Runtime::Modules::D3D12x::holding_input() {
                    saw_hold = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            if !saw_hold {
                return;
            }

            while SeriesEmuCore::Runtime::Modules::D3D12x::holding_input() {
                std::thread::sleep(Duration::from_millis(250));
            }
            if let Err(e) = append_preloaded_key(&pipelines_dir, &key) {
                tracing::warn!(error = %e, "shaders: could not auto-stamp preloaded-keys.txt");
            } else {
                tracing::info!(
                    hash = &key[..8],
                    "shaders: auto-stamped preloaded-keys.txt after in-game warmup"
                );
            }
        });
}

pub fn run(jobs: Option<usize>, again: bool, used: bool, all: bool, hw_rt: bool) -> Result<()> {
    SeriesEmuCore::System::LaunchOptions::Set(
        SeriesEmuCore::System::LaunchOptions::LaunchOption::HardwareRayTracing,
        if hw_rt { "1" } else { "0" },
    );
    let cache_dir = resolve_cache_dir()?;
    let shaders_dir = cache_dir.join("shaders");
    let pipelines_dir = cache_dir.join("pipelines");
    let listed_file = pipelines_dir.join("created-pipelines.bin");

    let used_only = !all && used;

    SeriesEmuCore::Runtime::Modules::D3D12x::use_shader_cache(shaders_dir);
    SeriesEmuCore::Runtime::Modules::D3D12x::ShaderReplace::open().map_err(anyhow::Error::msg)?;

    if !listed_file.is_file() {
        println!("No pipeline list found yet ({}).", listed_file.display());
        println!(
            "Launch the game once to the main menu so SeriesEmu can record app pipelines, then Preload Shaders can warm or rebuild them anytime."
        );
        return Ok(());
    }

    let report = SeriesEmuCore::Runtime::Modules::D3D12x::preload_pipelines(
        SeriesEmuCore::Runtime::Modules::D3D12x::PreloadOptions {
            jobs,
            force: again,
            used_only,
        },
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;

    if report.total == 0 {
        println!(
            "Pipeline list {} had 0 entries to preload. Launch the game once to populate it.",
            listed_file.display()
        );
        return Ok(());
    }

    println!(
        "Preload complete in {:.1}s: {} total ({} cached, {} compiled, {} failed).",
        report.elapsed_s, report.total, report.cached, report.compiled, report.failed
    );
    if report.compiled == 0 && report.cached > 0 && !again {
        println!(
            "All listed pipelines are already cached on disk (pass --again after a GPU driver update to re-verify blobs)."
        );
    }

    let key = compute_shader_key();
    let _ = append_preloaded_key(&pipelines_dir, &key);
    Ok(())
}

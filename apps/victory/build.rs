use sha2::{Digest, Sha256};
use std::{env, fs, io, path::PathBuf, process::Command};

const RELEASE_URL: &str =
    "https://github.com/QuickdrawGuy/SnakeEmus/releases/download/runtime-v1.7.2/SeriesEmu-v1.7.2-runtime.zip";
const RELEASE_SHA256: &str = "35becb5623606b553af6fc113e0d8e599950130286d07854e09a3550b23ffd4d";

fn main() {
    let root = dunce::canonicalize(
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../.."),
    )
    .unwrap();
    println!("cargo:rerun-if-changed={}", root.join("Source").display());
    println!("cargo:rerun-if-changed=build.rs");
    for key in ["SERIESEMUXS_ENGINE_TARGET_DIR", "SERIESEMUXS_RELEASE_ZIP"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    assert_eq!(
        env::var("TARGET").unwrap(),
        "x86_64-pc-windows-msvc",
        "SeriesEmu needs 64-bit MSVC Windows"
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // OUT_DIR is <target>/<triple?>/<profile>/build/<package>/out. Building
    // another Cargo workspace inside it exceeds MAX_PATH in common XSEmu
    // installation folders. Keep the original engine next to that outer
    // target instead, and share it between the release build and tests.
    let profile = out.ancestors().nth(3).expect("unexpected Cargo OUT_DIR");
    let mut target_root = profile.parent().expect("Cargo target folder is missing");
    if target_root
        .file_name()
        .is_some_and(|name| name == "x86_64-pc-windows-msvc")
    {
        target_root = target_root
            .parent()
            .expect("Cargo target folder is missing");
    }
    let target = env::var_os("SERIESEMUXS_ENGINE_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| target_root.join("seriesemu"));
    // Match the original build.ps1. The separate Source workspace and its own
    // unchanged lockfile keep the engine independent of adapter dependencies.
    let mut flags = env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
    for arg in [
        "-C".to_owned(),
        "target-cpu=x86-64-v3".to_owned(),
        format!("--remap-path-prefix={}{}SeriesEmu", root.display(), '='),
    ] {
        if !flags.is_empty() {
            flags.push('\x1f');
        }
        flags.push_str(&arg);
    }
    println!("cargo:warning=Building the pinned SnakeEmus PR2 validation engine with the original SeriesEmu launcher");
    let status = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(root.join("Source"))
        .args([
            "build",
            "--locked",
            "--release",
            "--target",
            "x86_64-pc-windows-msvc",
            "--bin",
            "SeriesEmu",
            "--target-dir",
        ])
        .arg(&target)
        .env("CARGO_ENCODED_RUSTFLAGS", flags)
        .env_remove("RUSTFLAGS")
        .env("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only")
        .env("CARGO_PROFILE_RELEASE_STRIP", "none")
        .env("CARGO_PROFILE_RELEASE_LTO", "fat")
        .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1")
        .status()
        .expect("could not start SeriesEmu's locked source build");
    assert!(status.success(), "SeriesEmu source build failed: {status}");
    let engine = dunce::canonicalize(target.join("x86_64-pc-windows-msvc/release/SeriesEmu.exe"))
        .expect("the SeriesEmu build did not produce SeriesEmu.exe");

    // XSEmu installs only victory.exe. Carry the original release's companion
    // files inside it, so D3D12, DLSS, FSR and their shipped notices survive.
    // The release's prebuilt SeriesEmu.exe is never installed or executed.
    let archive = if let Some(path) = env::var_os("SERIESEMUXS_RELEASE_ZIP") {
        let path = dunce::canonicalize(path).expect("cannot read SERIESEMUXS_RELEASE_ZIP");
        println!("cargo:rerun-if-changed={}", path.display());
        path
    } else {
        let path = target.join("SeriesEmu-v1.7.2-release.zip");
        if !path.is_file() {
            let temp = path.with_extension("zip.download");
            let mut response = ureq::get(RELEASE_URL)
                .call()
                .expect("cannot download SeriesEmu's pinned runtime bundle");
            let mut output = fs::File::create(&temp).unwrap();
            io::copy(&mut response.body_mut().as_reader(), &mut output)
                .expect("runtime download was interrupted");
            fs::rename(temp, &path).unwrap();
        }
        path
    };
    let archive_sha = format!("{:x}", Sha256::digest(fs::read(&archive).unwrap()));
    if archive_sha != RELEASE_SHA256 {
        // Do not leave a bad download stuck in Cargo's persistent build cache.
        // A caller-supplied archive is read-only and is never removed here.
        if env::var_os("SERIESEMUXS_RELEASE_ZIP").is_none() {
            let _ = fs::remove_file(&archive);
        }
        panic!("SeriesEmu runtime archive checksum mismatch; refusing the download");
    }
    let engine_sha = format!("{:x}", Sha256::digest(fs::read(&engine).unwrap()));
    fs::write(out.join("payload.rs"), format!(
        "pub static ENGINE: &[u8] = include_bytes!({:?});\npub const ENGINE_SHA256: &str = {:?};\npub static COMPANIONS: &[u8] = include_bytes!({:?});\n",
        engine.to_str().unwrap(), engine_sha, archive.to_str().unwrap(),
    )).unwrap();
}

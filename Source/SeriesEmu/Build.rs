#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=Build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/EXPORT:D3D12SDKVersion,DATA");
        println!("cargo:rustc-link-arg-bins=/EXPORT:D3D12SDKPath,DATA");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
        embed_version_info();
    }
    // Shader replacements are built in from `ShaderBundle.bin` beside this file (Main.rs).
    println!("cargo:rerun-if-changed=ShaderBundle.bin");
}

#[cfg(windows)]
fn embed_version_info() {
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut found: Vec<PathBuf> = std::fs::read_dir(kits)
        .into_iter()
        .flatten()
        .flatten()
        .map(|v| v.path().join("x64").join("rc.exe"))
        .filter(|exe| exe.is_file())
        .collect();
    found.sort();
    let Some(rc) = found.pop() else {
        return;
    };
    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    let rc_path = PathBuf::from(&out_dir).join("SeriesEmuVersion.rc");
    let res_path = PathBuf::from(&out_dir).join("SeriesEmuVersion.res");
    // The program's icon (Explorer, the taskbar, the title bar) from SeriesEmu.ico beside this file.
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("SeriesEmu.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let icon_line = if icon.is_file() {
        format!("1 ICON \"{}\"\n", icon.display().to_string().replace('\\', "\\\\"))
    } else {
        String::new()
    };
    let script = r#"1 VERSIONINFO
FILEVERSION 1,0,0,0
PRODUCTVERSION 1,0,0,0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "SeriesEmu\0"
            VALUE "FileDescription", "SeriesEmu\0"
            VALUE "FileVersion", "1.0.0.0\0"
            VALUE "InternalName", "SeriesEmu\0"
            VALUE "OriginalFilename", "SeriesEmu.exe\0"
            VALUE "ProductName", "SeriesEmu\0"
            VALUE "ProductVersion", "1.0.0.0\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#;
    if std::fs::write(&rc_path, format!("{icon_line}{script}")).is_err() {
        return;
    }
    let ok = Command::new(&rc)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        .is_ok_and(|s| s.success());
    if ok && res_path.is_file() {
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}

#[cfg(not(windows))]
fn embed_version_info() {}

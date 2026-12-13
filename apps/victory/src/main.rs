#![cfg_attr(windows, windows_subsystem = "windows")]

// XSEmu uses `run <exe> --execute --console <model>`. Its source importer
// reads this entry point; shader preload remains in SeriesEmu's own launcher.
// All native CLI commands pass through to the source-built SeriesEmu.exe.

#[cfg(windows)]
fn run() -> anyhow::Result<u32> {
    use victory::{System, bridge, job, payload};
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let selected = bridge::selected_exe(&args)?;
    let here = std::env::current_exe()?.parent().unwrap().to_path_buf();
    let engine = payload::install(&here)?;
    if let Some(exe) = selected {
        System::LegacyMigration::Run()?;
        let config = System::AppPaths::ConfigFile("launcher.toml")
            .ok_or_else(|| anyhow::anyhow!("LOCALAPPDATA is not set"))?;
        bridge::select_game(&config, &exe)?;
        // Open the real launcher, then keep XSEmu attached while its game or
        // preload subprocess is running. The original launcher's settings win.
        job::run(&engine, &[], &here)
    } else {
        job::run(&engine, &args, &here)
    }
}

fn main() {
    #[cfg(windows)]
    match run() {
        Ok(code) => std::process::exit(code as i32),
        Err(error) => {
            let message = format!("SeriesEMUXS could not start SeriesEmu:\n\n{error:#}");
            eprintln!("{message}");
            let text: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
            let title: Vec<u16> = "SeriesEMUXS".encode_utf16().chain(Some(0)).collect();
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    std::ptr::null_mut(),
                    text.as_ptr(),
                    title.as_ptr(),
                    windows_sys::Win32::UI::WindowsAndMessaging::MB_OK
                        | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                );
            }
            std::process::exit(2);
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("SeriesEmu requires 64-bit Windows. Adapter tests can run on this platform.");
        std::process::exit(2);
    }
}

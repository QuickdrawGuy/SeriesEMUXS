use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static CAPTURING: AtomicBool = AtomicBool::new(false);

pub(crate) fn capturing() -> bool {
    CAPTURING.load(Ordering::Relaxed)
}

use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

fn installed() -> Option<PathBuf> {
    let root = PathBuf::from(None::<std::ffi::OsString>?).join("Microsoft PIX");
    std::fs::read_dir(root)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.join("WinPixGpuCapturer.dll").is_file())
        .max()
}

pub(crate) fn load() {
    if None::<std::ffi::OsString>.is_none() {
        return;
    }
    let Some(folder) = installed() else {
        tracing::warn!(
            "PIX: no WinPixGpuCapturer.dll under %ProgramFiles%\\Microsoft PIX; not loaded"
        );
        return;
    };
    for name in ["WinPixGpuCapturer.dll", "WinPixTimingCapturer.dll"] {
        let path = folder.join(name);
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a null-terminated path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            let error = std::io::Error::last_os_error();
            tracing::warn!(path = %path.display(), %error, "PIX: a capture library did not load");
        } else {
            if name == "WinPixGpuCapturer.dll" {
                CAPTURING.store(true, Ordering::Relaxed);
            }
            tracing::debug!(path = %path.display(), "PIX: capture library loaded; PIX can attach to the process");
        }
    }
}

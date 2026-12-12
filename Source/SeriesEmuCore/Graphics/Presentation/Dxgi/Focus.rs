use super::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOTOWNER, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId,
};

pub fn real_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .is_ok_and(|v| v.trim() == "1")
    })
}

pub fn pause_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .is_ok_and(|v| v.trim() == "1")
    })
}

pub fn foreground() -> usize {
    // SAFETY: plain Win32 query.
    unsafe { GetForegroundWindow().0 as usize }
}

pub fn root_owner(hwnd: usize) -> usize {
    if hwnd == 0 {
        return 0;
    }
    // SAFETY: plain Win32 query.
    unsafe { GetAncestor(HWND(hwnd as *mut _), GA_ROOTOWNER).0 as usize }
}

pub const fn counts_as_ours(front: usize, root: usize, ours: usize) -> bool {
    ours != 0 && (front == ours || root == ours)
}

pub fn is_window_focused(ours: usize) -> bool {
    let front = foreground();
    counts_as_ours(front, root_owner(front), ours)
}

pub const fn paused_out_of_focus(focused: bool, presents_on: u64, frames_shown: u64) -> bool {
    !focused && presents_on > 0 && frames_shown <= presents_on
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub program: String,
    pub class: String,
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.class.is_empty() {
            f.write_str(&self.program)
        } else {
            write!(f, "{} ({})", self.program, self.class)
        }
    }
}

const NO_WINDOW: &str = "(no window in front)";

pub fn named(hwnd: usize) -> Named {
    static LAST: Mutex<Option<(usize, u32, Named)>> = Mutex::new(None);
    if hwnd == 0 {
        return Named {
            program: NO_WINDOW.to_owned(),
            class: String::new(),
        };
    }
    let mut process = 0u32;
    // SAFETY: plain query into `process`.
    unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut process)) };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((window, owner, cached)) = last.as_ref()
        && *window == hwnd
        && *owner == process
    {
        return cached.clone();
    }
    let result = Named {
        program: program(process),
        class: class(hwnd),
    };
    *last = Some((hwnd, process, result.clone()));
    result
}

fn program(process: u32) -> String {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    if process == 0 {
        return "(no program: the window is gone)".to_owned();
    }
    // SAFETY: limited-info process handle, closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if handle.is_null() {
            return format!(
                "(a program this one may not look at, error {})",
                GetLastError()
            );
        }
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let read = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            path.as_mut_ptr(),
            &mut length,
        ) != 0;
        let error = GetLastError();
        CloseHandle(handle);
        if !read {
            return format!("(a program whose name could not be read, error {error})");
        }
        file_name(&String::from_utf16_lossy(
            &path[..(length as usize).min(path.len())],
        ))
        .to_owned()
    }
}

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn class(hwnd: usize) -> String {
    let mut name = [0u16; 256];
    // SAFETY: valid buffer passed to GetClassNameW.
    let n = unsafe { GetClassNameW(HWND(hwnd as *mut _), &mut name) };
    String::from_utf16_lossy(&name[..n.clamp(0, name.len() as i32) as usize])
}

static EACH_SECOND: OnceLock<fn()> = OnceLock::new();

pub fn each_second(run: fn()) {
    let _ = EACH_SECOND.set(run);
}

pub fn second() {
    if let Some(run) = EACH_SECOND.get() {
        run();
    }
}

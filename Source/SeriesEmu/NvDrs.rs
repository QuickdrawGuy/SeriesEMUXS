use std::ffi::c_void;
use std::path::Path;

const SHADER_HEAP_SETTING: u32 = 0x001A_BC0F;
const SHADER_HEAP_BYTES: u32 = 0x8000_0000; // 2 GiB (prevents 0x887A0005 shader heap exhaustion)
const PROFILE_NAME: &str = "SeriesEmu";

const UNICODE_LEN: usize = 2048;
type Unicode = [u16; UNICODE_LEN];

const OK: i32 = 0;
const INVALID_USER_PRIVILEGE: i32 = -137;
const SETTING_NOT_FOUND: i32 = -160;
const PROFILE_NOT_FOUND: i32 = -163;
const EXECUTABLE_NOT_FOUND: i32 = -166;

const fn version<T>(v: u32) -> u32 {
    size_of::<T>() as u32 | (v << 16)
}

#[repr(C)]
struct Profile {
    version: u32,
    name: Unicode,
    gpu_support: u32,
    is_predefined: u32,
    num_apps: u32,
    num_settings: u32,
}

#[repr(C)]
struct Application {
    version: u32,
    is_predefined: u32,
    app_name: Unicode,
    friendly_name: Unicode,
    launcher: Unicode,
}

#[repr(C)]
struct Setting {
    version: u32,
    name: Unicode,
    id: u32,
    kind: u32,
    location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined: [u8; 4100],
    current: [u8; 4100],
}

const _: () = assert!(size_of::<Profile>() == 4116);
const _: () = assert!(size_of::<Application>() == 12296);
const _: () = assert!(size_of::<Setting>() == 12320);

fn unicode(s: &str) -> Box<Unicode> {
    let mut out = Box::new([0u16; UNICODE_LEN]);
    for (slot, unit) in out.iter_mut().take(UNICODE_LEN - 1).zip(s.encode_utf16()) {
        *slot = unit;
    }
    out
}

fn zeroed<T>() -> Box<T> {
    // SAFETY: plain integer/array FFI structs; all-zero is valid.
    unsafe { Box::new(std::mem::zeroed()) }
}

type Session = *mut c_void;
type Handle = *mut c_void;

struct Api {
    create_session: unsafe extern "C" fn(*mut Session) -> i32,
    destroy_session: unsafe extern "C" fn(Session) -> i32,
    load_settings: unsafe extern "C" fn(Session) -> i32,
    save_settings: unsafe extern "C" fn(Session) -> i32,
    find_profile: unsafe extern "C" fn(Session, *const u16, *mut Handle) -> i32,
    create_profile: unsafe extern "C" fn(Session, *mut Profile, *mut Handle) -> i32,
    create_application: unsafe extern "C" fn(Session, Handle, *mut Application) -> i32,
    delete_application: Option<unsafe extern "C" fn(Session, Handle, *const u16) -> i32>,
    find_application: unsafe extern "C" fn(Session, *const u16, *mut Handle, *mut Application) -> i32,
    set_setting: unsafe extern "C" fn(Session, Handle, *mut Setting) -> i32,
    get_setting: unsafe extern "C" fn(Session, Handle, u32, *mut Setting) -> i32,
}

impl Api {
    fn load() -> Option<Self> {
        use windows_sys::Win32::System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        };
        let dll_name: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
        // SAFETY: loading system nvapi64.dll from System32.
        let module = unsafe {
            LoadLibraryExW(
                dll_name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return None;
        }
        // SAFETY: standard NVAPI query interface symbol.
        let query_raw = unsafe { GetProcAddress(module, c"nvapi_QueryInterface".as_ptr().cast()) }?;
        // SAFETY: nvapi_QueryInterface takes a u32 interface ID and returns a function pointer.
        let query: unsafe extern "C" fn(u32) -> *mut c_void =
            unsafe { std::mem::transmute(query_raw) };
        let get = |id: u32| -> Option<*mut c_void> {
            // SAFETY: querying standard NVAPI interface ID.
            let p = unsafe { query(id) };
            (!p.is_null()).then_some(p)
        };

        let init = get(0x0150_E828)?;
        // SAFETY: NvAPI_Initialize takes no arguments and returns status i32.
        let st = unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(init)() };
        if st != OK {
            return None;
        }

        // SAFETY: standard NVAPI DRS function pointers queried by documented IDs.
        unsafe {
            Some(Self {
                create_session: std::mem::transmute(get(0x0694_D52E)?),
                destroy_session: std::mem::transmute(get(0xDAD9_CFF8)?),
                load_settings: std::mem::transmute(get(0x375D_BD6B)?),
                save_settings: std::mem::transmute(get(0xFCBC_7E14)?),
                find_profile: std::mem::transmute(get(0x7E4A_9A0B)?),
                create_profile: std::mem::transmute(get(0xCC17_6068)?),
                create_application: std::mem::transmute(get(0x4347_A9DE)?),
                delete_application: get(0x2C69_4BC6).map(|p| std::mem::transmute(p)),
                find_application: std::mem::transmute(get(0xEEE5_66B2)?),
                set_setting: std::mem::transmute(get(0x577D_D202)?),
                get_setting: std::mem::transmute(get(0x73BF_8338)?),
            })
        }
    }
}

struct Drs {
    api: Api,
    session: Session,
}

impl Drop for Drs {
    fn drop(&mut self) {
        // SAFETY: valid DRS session handle.
        unsafe {
            let _ = (self.api.destroy_session)(self.session);
        }
    }
}

/// Ensures an NVIDIA DRS profile exists with `0x001ABC0F = 0x80000000` (2 GiB shader heap)
/// attached to both `SeriesEmu.exe` and the selected game executable.
/// If NVIDIA's driver refuses a non-elevated write (`-137`), spawns a one-time UAC helper.
pub(crate) fn ensure_shader_heap(game_exe: &str) {
    if apply_shader_heap(game_exe) == Err(INVALID_USER_PRIVILEGE) {
        elevate_and_apply(game_exe);
    }
}

pub(crate) fn ensure_shader_heap_elevated(game_exe: &str) {
    let _ = apply_shader_heap(game_exe);
}

fn elevate_and_apply(game_exe: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(self_exe) = std::env::current_exe() else {
        return;
    };
    let exe_esc = self_exe.to_string_lossy().replace('\'', "''");
    let game_esc = game_exe.replace('\'', "''");
    let script = format!(
        "Start-Process -Verb RunAs -Wait -FilePath '{exe_esc}' -ArgumentList '--fix-nv-profile','{game_esc}'"
    );
    let _ = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

fn apply_shader_heap(game_exe: &str) -> Result<(), i32> {
    let Some(api) = Api::load() else {
        return Ok(());
    };
    let mut session: Session = std::ptr::null_mut();
    // SAFETY: valid session out-pointer.
    let st = unsafe { (api.create_session)(&mut session) };
    if st != OK {
        return Err(st);
    }
    let drs = Drs { api, session };
    // SAFETY: live DRS session.
    let st = unsafe { (drs.api.load_settings)(drs.session) };
    if st != OK {
        return Err(st);
    }

    let mut dirty = false;

    let prof_name = unicode(PROFILE_NAME);
    let mut profile: Handle = std::ptr::null_mut();
    // SAFETY: live DRS session and NUL-terminated UTF-16 profile name.
    let found = unsafe { (drs.api.find_profile)(drs.session, prof_name.as_ptr(), &mut profile) };
    if found == PROFILE_NOT_FOUND {
        let mut info = zeroed::<Profile>();
        info.version = version::<Profile>(1);
        info.name = *prof_name;
        // SAFETY: valid Profile struct and handle out-pointer.
        let st = unsafe { (drs.api.create_profile)(drs.session, &mut *info, &mut profile) };
        if st != OK {
            return Err(st);
        }
        dirty = true;
    } else if found != OK {
        return Err(found);
    }

    let mut cur_setting = zeroed::<Setting>();
    cur_setting.version = version::<Setting>(1);
    // SAFETY: querying DWORD setting 0x001ABC0F on our profile.
    let get_st = unsafe {
        (drs.api.get_setting)(
            drs.session,
            profile,
            SHADER_HEAP_SETTING,
            &mut *cur_setting,
        )
    };
    let current_val = if get_st == OK {
        Some(u32::from_le_bytes(
            cur_setting.current[..4].try_into().expect("4 bytes"),
        ))
    } else if get_st == SETTING_NOT_FOUND {
        None
    } else {
        None
    };

    if current_val.is_none_or(|v| v < SHADER_HEAP_BYTES) {
        let mut s = zeroed::<Setting>();
        s.version = version::<Setting>(1);
        s.id = SHADER_HEAP_SETTING;
        s.kind = 0; // NVDRS_DWORD_TYPE
        s.current[..4].copy_from_slice(&SHADER_HEAP_BYTES.to_le_bytes());
        // SAFETY: setting 0x001ABC0F = 0x80000000 (2 GiB) on our profile.
        let st = unsafe { (drs.api.set_setting)(drs.session, profile, &mut *s) };
        if st != OK {
            return Err(st);
        }
        dirty = true;
    }

    let mut exes: Vec<String> = Vec::new();
    if let Ok(self_exe) = std::env::current_exe()
        && let Some(name) = self_exe.file_name().and_then(|n| n.to_str())
    {
        exes.push(name.to_owned());
    }
    if let Some(name) = Path::new(game_exe).file_name().and_then(|n| n.to_str())
        && !name.is_empty()
        && !exes.iter().any(|e| e.eq_ignore_ascii_case(name))
    {
        exes.push(name.to_owned());
    }

    for exe_name in exes {
        let u = unicode(&exe_name);
        let mut existing_prof: Handle = std::ptr::null_mut();
        let mut existing_app = zeroed::<Application>();
        existing_app.version = version::<Application>(1);
        // SAFETY: querying whether exe_name is already attached to any DRS profile.
        let st = unsafe {
            (drs.api.find_application)(
                drs.session,
                u.as_ptr(),
                &mut existing_prof,
                &mut *existing_app,
            )
        };
        if st == OK && existing_prof != profile {
            if let Some(del) = drs.api.delete_application {
                // SAFETY: detaching exe_name from stale DRS profile so it moves to SeriesEmu.
                if unsafe { del(drs.session, existing_prof, u.as_ptr()) } == OK {
                    dirty = true;
                }
            }
            let mut app = zeroed::<Application>();
            app.version = version::<Application>(1);
            app.app_name = *u;
            app.friendly_name = *unicode(PROFILE_NAME);
            // SAFETY: attaching exe_name to our SeriesEmu DRS profile.
            if unsafe { (drs.api.create_application)(drs.session, profile, &mut *app) } == OK {
                dirty = true;
            }
        } else if st == EXECUTABLE_NOT_FOUND {
            let mut app = zeroed::<Application>();
            app.version = version::<Application>(1);
            app.app_name = *u;
            app.friendly_name = *unicode(PROFILE_NAME);
            // SAFETY: attaching exe_name to our DRS profile.
            if unsafe { (drs.api.create_application)(drs.session, profile, &mut *app) } == OK {
                dirty = true;
            }
        }
    }

    if dirty {
        // SAFETY: persisting updated DRS profile to NVIDIA driver store.
        let st = unsafe { (drs.api.save_settings)(drs.session) };
        if st != OK {
            return Err(st);
        }
    }
    Ok(())
}

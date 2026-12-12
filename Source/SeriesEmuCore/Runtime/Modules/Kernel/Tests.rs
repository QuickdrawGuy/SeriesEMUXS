use super::*;

#[test]
fn thread_priority_lifting_and_cap_preserve_time_critical() {
    assert_eq!(title_priority(-15), -1);
    assert_eq!(title_priority(-2), -1);
    assert_eq!(title_priority(-1), -1);
    assert_eq!(title_priority(0), 0);
    assert_eq!(title_priority(2), 2);
    assert_eq!(title_priority(15), 15);

    assert_eq!(parse_priority_max(None), Some(0));
    assert_eq!(parse_priority_max(Some("")), Some(0));
    assert_eq!(parse_priority_max(Some("bad")), Some(0));
    assert_eq!(parse_priority_max(Some("off")), None);
    assert_eq!(parse_priority_max(Some("NONE")), None);
    assert_eq!(parse_priority_max(Some(" unlimited ")), None);
    assert_eq!(parse_priority_max(Some("-15")), Some(-2));
    assert_eq!(parse_priority_max(Some("-2")), Some(-2));
    assert_eq!(parse_priority_max(Some("0")), Some(0));
    assert_eq!(parse_priority_max(Some("1")), Some(1));
    assert_eq!(parse_priority_max(Some("2")), Some(2));
    assert_eq!(parse_priority_max(Some("99")), Some(2));

    assert_eq!(
        held_at(2, Some(0)),
        0,
        "default cap holds HIGHEST at NORMAL"
    );
    assert_eq!(
        held_at(1, Some(0)),
        0,
        "default cap holds ABOVE_NORMAL at NORMAL"
    );
    assert_eq!(held_at(-1, Some(0)), -1, "BELOW_NORMAL stays below cap");
    assert_eq!(held_at(2, Some(1)), 1);
    assert_eq!(held_at(2, Some(2)), 2);
    assert_eq!(held_at(0, Some(1)), 0);
    assert_eq!(
        held_at(15, Some(0)),
        15,
        "TIME_CRITICAL audio is always kept"
    );
    assert_eq!(
        held_at(15, Some(-2)),
        15,
        "TIME_CRITICAL audio is kept even under lowest cap"
    );
    assert_eq!(
        held_at(2, None),
        2,
        "off/none/unlimited leaves HIGHEST uncapped"
    );

    assert_eq!(
        crate::Runtime::Registry::lookup("kernel32.dll", "SetThreadPriority"),
        Some(SetThreadPriority as *const () as usize)
    );
    assert_eq!(
        crate::Runtime::Registry::lookup("kernel32.dll", "ExitProcess"),
        Some(ExitProcess as *const () as usize)
    );
}

#[test]
fn get_module_file_name_null_buffer_and_error_success_contract() {
    let base = 0x7300_0000_0000usize;
    Runtime::set_image_path(base, std::path::Path::new(r"C:\title\game.exe"));
    let module = base as *mut c_void;

    assert_eq!(GetModuleFileNameW(module, std::ptr::null_mut(), 0), 0);
    assert_eq!(GetModuleFileNameA(module, std::ptr::null_mut(), 0), 0);
    // SAFETY: reads this thread's last error.
    assert_eq!(
        unsafe { windows_sys::Win32::Foundation::GetLastError() },
        ERROR_INSUFFICIENT_BUFFER
    );

    let mut buf = [0u16; 64];
    let written = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32);
    assert!(written > 0);

    assert_eq!(
        unsafe { windows_sys::Win32::Foundation::GetLastError() },
        ERROR_SUCCESS
    );
}

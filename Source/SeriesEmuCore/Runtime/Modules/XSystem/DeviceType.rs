#![allow(non_snake_case)]

use std::ffi::c_void;

use crate::Graphics::ConsoleModel::{self, Console};

use crate::Runtime::Modules::Files::host;
use crate::Runtime::{HleModule, hle_export};

type Key = *mut c_void;
const LOCAL_MACHINE: Key = 0xffff_ffff_8000_0002_u64 as Key;
const KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\OEM";
const VALUE: &str = "ConsoleMode";
const SUCCESS: u32 = 0;
const FILE_NOT_FOUND: u32 = 2;
const INVALID_PARAMETER: u32 = 87;
const MORE_DATA: u32 = 234;
const DWORD: u32 = 4;

static OEM: u8 = 0;
fn oem() -> Key {
    (&raw const OEM).cast_mut().cast()
}

pub(super) fn console_mode(console: Console) -> u32 {
    match console {
        Console::SeriesX => 0x64,
        Console::SeriesS => 0x60,
    }
}

fn is(text: *const u16, expected: &str) -> bool {
    if text.is_null() {
        return false;
    }
    // SAFETY: the title passes a NUL-terminated string.
    let text = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    };
    text.eq_ignore_ascii_case(expected)
}

fn open(root: Key, sub: *const u16, out: *mut Key) -> Option<u32> {
    if root == oem() {
        return Some(FILE_NOT_FOUND);
    }
    if root == LOCAL_MACHINE && is(sub, KEY) && !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a key.
        unsafe { out.write(oem()) };
        return Some(SUCCESS);
    }
    None
}

pub extern "system" fn RegOpenKeyW(root: Key, sub: *const u16, out: *mut Key) -> u32 {
    open(root, sub, out).unwrap_or_else(|| {
        host!("advapi32.dll", "RegOpenKeyW": extern "system" fn(Key, *const u16, *mut Key) -> u32)(
            root, sub, out,
        )
    })
}

pub extern "system" fn RegOpenKeyExW(
    root: Key,
    sub: *const u16,
    options: u32,
    access: u32,
    out: *mut Key,
) -> u32 {
    open(root, sub, out).unwrap_or_else(|| {
        host!("advapi32.dll", "RegOpenKeyExW": extern "system" fn(
            Key, *const u16, u32, u32, *mut Key,
        ) -> u32)(root, sub, options, access, out)
    })
}

pub extern "system" fn RegQueryValueExW(
    key: Key,
    name: *const u16,
    reserved: *mut u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    if key != oem() {
        return host!("advapi32.dll", "RegQueryValueExW": extern "system" fn(
            Key, *const u16, *mut u32, *mut u32, *mut u8, *mut u32,
        ) -> u32)(key, name, reserved, kind, data, size);
    }
    if !is(name, VALUE) {
        return FILE_NOT_FOUND;
    }
    if !data.is_null() && size.is_null() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the title passes valid or null pointers, sized by `size`.
    unsafe {
        if !kind.is_null() {
            kind.write(DWORD);
        }
        if size.is_null() {
            return SUCCESS;
        }
        let room = size.read();
        size.write(4);
        if data.is_null() {
            return SUCCESS;
        }
        if room < 4 {
            return MORE_DATA;
        }
        data.cast::<u32>()
            .write_unaligned(console_mode(ConsoleModel::current()));
    }
    tracing::debug!(console = ConsoleModel::current().name(), "device type: read");
    SUCCESS
}

pub extern "system" fn RegCloseKey(key: Key) -> u32 {
    if key == oem() {
        return SUCCESS;
    }
    host!("advapi32.dll", "RegCloseKey": extern "system" fn(Key) -> u32)(key)
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "device type",
        dlls: &["advapi32.dll", "api-ms-win-core-registry-*"],
        exports: vec![
            hle_export!(RegOpenKeyW),
            hle_export!(RegOpenKeyExW),
            hle_export!(RegQueryValueExW),
            hle_export!(RegCloseKey),
        ],
    }
}

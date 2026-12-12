use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

use super::{TextRun, Weight};

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

#[repr(C)]
struct GdiSize {
    cx: i32,
    cy: i32,
}

#[repr(C)]
#[derive(Default)]
struct TextMetricW {
    tm_height: i32,
    tm_ascent: i32,
    tm_descent: i32,
    tm_internal_leading: i32,
    tm_external_leading: i32,
    tm_ave_char_width: i32,
    tm_max_char_width: i32,
    tm_weight: i32,
    tm_overhang: i32,
    tm_digitized_aspect_x: i32,
    tm_digitized_aspect_y: i32,
    tm_first_char: u16,
    tm_last_char: u16,
    tm_default_char: u16,
    tm_break_char: u16,
    tm_italic: u8,
    tm_underlined: u8,
    tm_struck_out: u8,
    tm_pitch_and_family: u8,
    tm_charset: u8,
}

const _: () = assert!(std::mem::size_of::<TextMetricW>() == 60);

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn CreateDIBSection(
        hdc: *mut c_void,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: *mut c_void,
        offset: u32,
    ) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
    fn DeleteObject(object: *mut c_void) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strikeout: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face: *const u16,
    ) -> *mut c_void;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn SetTextCharacterExtra(hdc: *mut c_void, extra: i32) -> i32;
    fn TextOutW(hdc: *mut c_void, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn GetTextExtentPoint32W(
        hdc: *mut c_void,
        text: *const u16,
        count: i32,
        size: *mut GdiSize,
    ) -> i32;
    fn GetTextMetricsW(hdc: *mut c_void, tm: *mut TextMetricW) -> i32;
    fn GetTextFaceW(hdc: *mut c_void, count: i32, face: *mut u16) -> i32;
    fn GdiFlush() -> i32;
}

const TRANSPARENT: i32 = 1;
const ANTIALIASED_QUALITY: u32 = 4;
const CLEARTYPE_QUALITY: u32 = 5;
const FW_NORMAL: i32 = 400;
const FW_SEMIBOLD: i32 = 600;
const FW_BOLD: i32 = 700;

fn ui_face_for(text: &str, weight: Weight, traditional_cjk: bool) -> (&'static [u16], i32) {
    static UI_REG: OnceLock<Vec<u16>> = OnceLock::new();
    static UI_SEMI: OnceLock<Vec<u16>> = OnceLock::new();
    static UI_CJK_SC: OnceLock<Vec<u16>> = OnceLock::new();
    static UI_CJK_TC: OnceLock<Vec<u16>> = OnceLock::new();

    let has_wide = text.chars().any(|c| crate::System::I18n::char_width(c) == 2);
    if has_wide {
        let face = if traditional_cjk {
            UI_CJK_TC.get_or_init(|| {
                installed(&[
                    "Microsoft JhengHei UI",
                    "Microsoft JhengHei",
                    "Microsoft YaHei UI",
                ])
            })
        } else {
            UI_CJK_SC
                .get_or_init(|| installed(&["Microsoft YaHei UI", "Microsoft YaHei", "SimHei"]))
        };
        let fw = match weight {
            Weight::Regular => FW_NORMAL,
            Weight::SemiBold => FW_SEMIBOLD,
            Weight::Bold => FW_BOLD,
        };
        return (face, fw);
    }

    match weight {
        Weight::Regular => (
            UI_REG.get_or_init(|| installed(&["Segoe UI", "Tahoma", "Arial"])),
            FW_NORMAL,
        ),
        Weight::SemiBold => (
            UI_SEMI.get_or_init(|| installed(&["Segoe UI Semibold", "Segoe UI", "Tahoma"])),
            FW_SEMIBOLD,
        ),
        Weight::Bold => (
            UI_REG.get_or_init(|| installed(&["Segoe UI", "Tahoma", "Arial"])),
            FW_BOLD,
        ),
    }
}

type RunCacheKey = (String, u32, Weight, i32, bool);

pub(super) fn rasterize_run(
    text: &str,
    px_height: u32,
    weight: Weight,
    extra_px: i32,
    traditional_cjk: bool,
) -> Option<Arc<TextRun>> {
    if text.is_empty() || px_height == 0 {
        return None;
    }
    static RUN_CACHE: OnceLock<Mutex<HashMap<RunCacheKey, Arc<TextRun>>>> = OnceLock::new();
    let cache = RUN_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (
        text.to_owned(),
        px_height,
        weight,
        extra_px,
        traditional_cjk,
    );
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Some(Arc::clone(hit));
    }

    let (face, fw) = ui_face_for(text, weight, traditional_cjk);
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.is_empty() {
        return None;
    }
    let font_px = (px_height as i32).max(8);

    // SAFETY: DC, DIB section, and font are created locally and cleaned up before return.
    let run = unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let font = CreateFontW(
            -font_px,
            0,
            0,
            0,
            fw,
            0,
            0,
            0,
            1,
            0,
            0,
            CLEARTYPE_QUALITY,
            0,
            face.as_ptr(),
        );
        if font.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old_font = SelectObject(dc, font);
        if extra_px != 0 {
            SetTextCharacterExtra(dc, extra_px);
        }

        let mut tm = TextMetricW::default();
        GetTextMetricsW(dc, &mut tm);
        let mut extent = GdiSize { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, units.as_ptr(), units.len() as i32, &mut extent);

        let pad_x = 2i32;
        let slack_r = (extent.cx / 16).max(8);
        let width = (extent.cx + pad_x + slack_r).max(1) as u32;
        let height = tm.tm_height.max(extent.cy).max(1) as u32;
        let ascent = tm.tm_ascent.max(1) as u32;

        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                width: width as i32,
                height: -(height as i32),
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_pels_per_meter: 0,
                y_pels_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };
        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &info, 0, &mut bits_ptr, std::ptr::null_mut(), 0);
        if bmp.is_null() || bits_ptr.is_null() {
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            SelectObject(dc, old_font);
            DeleteObject(font);
            DeleteDC(dc);
            return None;
        }
        let old_bmp = SelectObject(dc, bmp);

        let total = (width * height) as usize;
        std::ptr::write_bytes(bits_ptr.cast::<u32>(), 0, total);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, 0x00FF_FFFF);
        TextOutW(dc, pad_x, 0, units.as_ptr(), units.len() as i32);
        GdiFlush();

        let raw = std::slice::from_raw_parts(bits_ptr.cast::<u32>(), total);
        let mut alpha = Vec::with_capacity(total);
        let mut max_ink_x = 0u32;
        for y in 0..height {
            let row_start = (y * width) as usize;
            for x in 0..width {
                let pixel = raw[row_start + x as usize];
                let r = (pixel >> 16) & 0xFF;
                let g = (pixel >> 8) & 0xFF;
                let b = pixel & 0xFF;

                let lum = (2 * r + 5 * g + b + 4) / 8;
                let lifted = if lum == 0 {
                    0
                } else {
                    if x + 1 > max_ink_x {
                        max_ink_x = x + 1;
                    }
                    ((lum as f32 / 255.0).powf(0.78) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8
                };
                alpha.push(lifted);
            }
        }
        let advance = (extent.cx.max(0) as u32).max(max_ink_x.saturating_sub(pad_x as u32));

        SelectObject(dc, old_bmp);
        DeleteObject(bmp);
        SelectObject(dc, old_font);
        DeleteObject(font);
        DeleteDC(dc);

        Arc::new(TextRun {
            width,
            height,
            advance,
            pad_x: pad_x as u32,
            ascent,
            px_height,
            alpha,
        })
    };

    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() > 768 {
        guard.clear();
    }
    guard.insert(key, Arc::clone(&run));
    Some(run)
}

fn installed(families: &[&str]) -> Vec<u16> {
    let wide = |name: &str| name.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // SAFETY: self-owned DC and font objects, deleted before returning.
    let found = unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return wide(families[0]);
        }
        let found = families.iter().copied().find(|family| {
            let asked = wide(family);
            let font = CreateFontW(
                -16,
                0,
                0,
                0,
                FW_NORMAL,
                0,
                0,
                0,
                1,
                0,
                0,
                0,
                0,
                asked.as_ptr(),
            );
            if font.is_null() {
                return false;
            }
            let old = SelectObject(dc, font);
            if old.is_null() {
                DeleteObject(font);
                return false;
            }
            let mut got = [0u16; 64];
            let len = GetTextFaceW(dc, got.len() as i32, got.as_mut_ptr());
            SelectObject(dc, old);
            DeleteObject(font);
            let len = usize::try_from(len).unwrap_or(0).min(got.len());
            let got = String::from_utf16_lossy(&got[..len]);
            got.trim_end_matches('\0').eq_ignore_ascii_case(family)
        });
        DeleteDC(dc);
        found
    };
    wide(found.unwrap_or(families[0]))
}

fn face_for(c: char, traditional_cjk: bool) -> &'static [u16] {
    static MONO: OnceLock<Vec<u16>> = OnceLock::new();
    static CJK_SC: OnceLock<Vec<u16>> = OnceLock::new();
    static CJK_TC: OnceLock<Vec<u16>> = OnceLock::new();
    if crate::System::I18n::char_width(c) == 2 {
        if traditional_cjk {
            CJK_TC.get_or_init(|| {
                installed(&[
                    "Microsoft JhengHei UI",
                    "Microsoft JhengHei",
                    "Microsoft YaHei UI",
                ])
            })
        } else {
            CJK_SC
                .get_or_init(|| installed(&["Microsoft YaHei UI", "Microsoft YaHei", "SimHei"]))
        }
    } else {
        MONO.get_or_init(|| installed(&["Cascadia Mono", "Consolas", "Segoe UI", "Tahoma"]))
    }
}

type CacheKey = (char, u32, u32, bool, bool);

pub(super) fn rasterize(
    c: char,
    width_px: u32,
    height_px: u32,
    traditional_cjk: bool,
    bold: bool,
) -> Option<Vec<u8>> {
    if width_px == 0 || height_px == 0 {
        return None;
    }
    static CACHE: OnceLock<Mutex<HashMap<CacheKey, Vec<u8>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (c, width_px, height_px, traditional_cjk, bold);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Some(hit.clone());
    }

    let face = face_for(c, traditional_cjk);
    let mut utf16 = [0u16; 2];
    let units = c.encode_utf16(&mut utf16);
    let count = units.len() as i32;

    let ratio = if c.is_ascii() { 0.92 } else { 0.88 };
    let font_px = ((height_px as f32 * ratio).round() as i32).max(8);
    let weight = if bold { FW_SEMIBOLD } else { FW_NORMAL };

    let info = BitmapInfo {
        header: BitmapInfoHeader {
            size: std::mem::size_of::<BitmapInfoHeader>() as u32,
            width: width_px as i32,
            height: -(height_px as i32),
            planes: 1,
            bit_count: 32,
            compression: 0,
            size_image: 0,
            x_pels_per_meter: 0,
            y_pels_per_meter: 0,
            clr_used: 0,
            clr_important: 0,
        },
        colors: [0],
    };

    let mut alpha = Vec::new();
    // SAFETY: DC, DIB section, and font are owned by this call and released before return.
    let ok = unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &info, 0, &mut bits_ptr, std::ptr::null_mut(), 0);
        if bmp.is_null() || bits_ptr.is_null() {
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            DeleteDC(dc);
            return None;
        }
        let old_bmp = SelectObject(dc, bmp);
        let font = CreateFontW(
            -font_px,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            ANTIALIASED_QUALITY,
            0,
            face.as_ptr(),
        );
        if font.is_null() {
            SelectObject(dc, old_bmp);
            DeleteObject(bmp);
            DeleteDC(dc);
            return None;
        }
        let old_font = SelectObject(dc, font);

        let total = (width_px * height_px) as usize;
        std::ptr::write_bytes(bits_ptr.cast::<u32>(), 0, total);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, 0x00FF_FFFF);

        let mut extent = GdiSize { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, units.as_ptr(), count, &mut extent);
        let x = ((width_px as i32 - extent.cx) / 2).max(0);
        let y = ((height_px as i32 - extent.cy) / 2).max(0);
        TextOutW(dc, x, y, units.as_ptr(), count);
        GdiFlush();

        let raw = std::slice::from_raw_parts(bits_ptr.cast::<u32>(), total);
        alpha.reserve(total);
        for &pixel in raw {
            let r = (pixel >> 16) & 0xFF;
            let g = (pixel >> 8) & 0xFF;
            let b = pixel & 0xFF;
            let lum = (r + 2 * g + b) / 4;

            let lifted = if lum == 0 {
                0
            } else {
                ((lum as f32 / 255.0).powf(0.84) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            alpha.push(lifted);
        }

        SelectObject(dc, old_font);
        DeleteObject(font);
        SelectObject(dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(dc);
        true
    };

    if !ok {
        return None;
    }
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, alpha.clone());
    Some(alpha)
}

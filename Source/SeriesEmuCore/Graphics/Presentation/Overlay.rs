mod Font;
pub(crate) mod Hud;
pub mod Perf;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Clone)]
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 4]>,
    pub(crate) alpha_blend: bool,
}

static SHOWN: AtomicBool = AtomicBool::new(false);
static CONTENT: Mutex<Option<(u64, Hud::HudData)>> = Mutex::new(None);
static NUMBER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn show_hud(data: Hud::HudData) {
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *CONTENT.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, data));
    SHOWN.store(true, Ordering::Release);
}

pub(crate) fn hide_corner() {
    SHOWN.store(false, Ordering::Release);
}

pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Texel {
    Rgba8,
    Bgra8,
    Rgb10a2,

    Rgba16f,
}

impl Texel {
    pub(crate) fn bytes(self) -> usize {
        if self == Texel::Rgba16f { 8 } else { 4 }
    }
}

fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

pub(crate) unsafe fn encode(
    picture: &Picture,
    texel: Texel,
    to: *mut u8,
    pitch: usize,
    opaque_fallback: bool,
) {
    let linear = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for y in 0..picture.height as usize {
        let row = &picture.pixels[y * picture.width as usize..(y + 1) * picture.width as usize];
        // SAFETY: inside the caller's rows.
        let out = unsafe { to.add(y * pitch) };
        for (x, &[mut r, mut g, mut b, mut a]) in row.iter().enumerate() {
            if opaque_fallback && a < 255 {
                let sa = u32::from(a);
                let inv = 255 - sa;
                r = ((u32::from(r) * sa + 14 * inv + 127) / 255) as u8;
                g = ((u32::from(g) * sa + 18 * inv + 127) / 255) as u8;
                b = ((u32::from(b) * sa + 26 * inv + 127) / 255) as u8;
                a = 255;
            }
            // SAFETY: as above; `x` is below the width.
            unsafe {
                match texel {
                    Texel::Rgba8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([r, g, b, a]),
                    Texel::Bgra8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([b, g, r, a]),
                    Texel::Rgb10a2 => {
                        let ten = |v: u8| u32::from(v) * 1023 / 255;
                        let a2: u32 = if a == 0 {
                            0
                        } else if a < 96 {
                            1
                        } else if a < 245 {
                            2
                        } else {
                            3
                        };
                        let v = ten(r) | (ten(g) << 10) | (ten(b) << 20) | (a2 << 30);
                        out.add(4 * x).cast::<u32>().write_unaligned(v);
                    }
                    Texel::Rgba16f => {
                        let v = [
                            half(linear(r)),
                            half(linear(g)),
                            half(linear(b)),
                            half(f32::from(a) / 255.0),
                        ];
                        out.add(8 * x).cast::<[u16; 4]>().write_unaligned(v);
                    }
                }
            }
        }
    }
}

fn next_picture(
    drawn: u64,
    draw: impl FnOnce(&Hud::HudData) -> Option<(Picture, u32)>,
) -> Option<(u64, Picture, u32)> {
    let (number, data) = {
        let guard = CONTENT.lock().unwrap_or_else(|e| e.into_inner());
        let (number, data) = guard.as_ref()?;
        if *number == drawn {
            return None;
        }
        (*number, data.clone())
    };
    let (picture, inset) = draw(&data)?;
    Some((number, picture, inset))
}

fn squeeze(picture: Picture, fx: f32, fy: f32) -> Picture {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let nw = ((w as f32 * fx).round() as usize).clamp(1, w.max(1));
    let nh = ((h as f32 * fy).round() as usize).clamp(1, h.max(1));
    if nw == w && nh == h {
        return picture;
    }
    fn weights(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
        let step = from as f32 / to as f32;
        (0..to)
            .map(|i| {
                let (a, b) = (i as f32 * step, (i + 1) as f32 * step);
                (a.floor() as usize..(b.ceil() as usize).min(from))
                    .map(|j| (j, ((j + 1) as f32).min(b) - (j as f32).max(a)))
                    .filter(|&(_, wt)| wt > 0.0)
                    .map(|(j, wt)| (j, wt / step))
                    .collect()
            })
            .collect()
    }
    let (wx, wy) = (weights(w, nw), weights(h, nh));
    let mut across = vec![[0f32; 4]; nw * h];
    for y in 0..h {
        for (x, taps) in wx.iter().enumerate() {
            let mut sum = [0f32; 4];
            for &(j, wt) in taps {
                let p = picture.pixels[y * w + j];
                for n in 0..4 {
                    sum[n] += f32::from(p[n]) * wt;
                }
            }
            across[y * nw + x] = sum;
        }
    }
    let mut pixels = vec![[0u8; 4]; nw * nh];
    for (y, taps) in wy.iter().enumerate() {
        for x in 0..nw {
            let mut sum = [0f32; 4];
            for &(j, wt) in taps {
                let p = across[j * nw + x];
                for n in 0..4 {
                    sum[n] += p[n] * wt;
                }
            }
            pixels[y * nw + x] = sum.map(|v| v.round().clamp(0.0, 255.0) as u8);
        }
    }
    Picture {
        width: nw as u32,
        height: nh as u32,
        pixels,
        alpha_blend: picture.alpha_blend,
    }
}

fn squeeze_of(width: u32, height: u32) -> (u32, u32) {
    match crate::Graphics::Planes::aspect_viewport([width, height]) {
        Some(vp) if width > 0 && height > 0 => (
            ((vp.Width / width as f32) * 4096.0)
                .round()
                .clamp(256.0, 4096.0) as u32,
            ((vp.Height / height as f32) * 4096.0)
                .round()
                .clamp(256.0, 4096.0) as u32,
        ),
        _ => (4096, 4096),
    }
}

pub(crate) use Copy::record;

mod Copy;

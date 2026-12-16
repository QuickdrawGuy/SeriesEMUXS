use std::path::PathBuf;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

pub(crate) fn folder() -> Option<&'static PathBuf>
{
    static FOLDER: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let dir = crate::System::AppPaths::Root().map(|r| r.join("screenshots"))?;
            let _ = std::fs::create_dir_all(&dir);
            Some(dir)
        })
        .as_ref()
}

static NOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
static PENDING_SHOT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn on_demand(frame: u64) -> bool {
    if PENDING_SHOT.load(std::sync::atomic::Ordering::Acquire)
    {
        return true;
    }
    static FRAMES: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let frames = *FRAMES.get_or_init(|| {
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .and_then(|n| n.parse().ok())
            .filter(|&n| n != 0)
            .unwrap_or(1)
    });
    let now = NOW.load(std::sync::atomic::Ordering::Relaxed);
    now != u64::MAX && frame >= now && frame - now < frames
}

pub fn key()
{
    let Some(dir) = folder() else
    {
        tracing::warn!("capture key: no capture folder; nothing captured");
        return;
    };
    let _ = std::fs::create_dir_all(dir);
    PENDING_SHOT.store(true, std::sync::atomic::Ordering::Release);
}


pub(crate) fn listed(n: u64) -> bool {
    static LIST: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    let named = LIST
        .get_or_init(|| {
            let list = Err::<String, std::env::VarError>(std::env::VarError::NotPresent).unwrap_or_default();
            list.split(',')
                .filter_map(|f| f.trim().parse().ok())
                .collect()
        })
        .contains(&n);

    static CHECKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
    use std::sync::atomic::Ordering::Relaxed;
    if CHECKED.swap(n, Relaxed) != n
        && let Some(f) = folder()
        && std::fs::remove_file(f.join("now")).is_ok()
    {
        NOW.store(n + 2, Relaxed);
    }
    let on_demand = on_demand(n);
    let first = WORLD.load(std::sync::atomic::Ordering::Relaxed);
    let after = n.wrapping_sub(first);
    named || on_demand || first != u64::MAX && [2, 6, 30, 80].contains(&after)
}






fn world_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| None::<std::ffi::OsString>.is_some())
}

static WORLD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

pub(crate) fn frame_drew(frame: u64, drawn: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let before = LAST.swap(drawn, Relaxed);
    if world_on()
        && drawn.saturating_sub(before) >= 500
        && WORLD
            .compare_exchange(u64::MAX, frame, Relaxed, Relaxed)
            .is_ok()
    {
        tracing::debug!(
            frame,
            "capture: the first frame of 500 draws or more; frames {} and {} are captured",
            frame + 2,
            frame + 6
        );
    }
}

pub(crate) fn wanted(n: u64) -> bool {
    let before_world = world_on()
        && n.is_multiple_of(16)
        && WORLD.load(std::sync::atomic::Ordering::Relaxed) == u64::MAX;

    static EVERY: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let every = *EVERY.get_or_init(|| {
        let n = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            .ok()
            .and_then(|v| v.trim().parse().ok());
        n.filter(|&n| n != 0).unwrap_or(8)
    });
    let first = WORLD.load(std::sync::atomic::Ordering::Relaxed);
    let in_world =
        world_on() && first != u64::MAX && n > first && (n - first).is_multiple_of(every);
    folder().is_some() && (listed(n) || before_world || in_world)
}

pub(crate) fn save(n: u64, width: u32, height: u32, pitch: usize, bgra: bool, rows: &[u8])
{
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    save_as(&format!("screenshot_{secs}_f{n}"), width, height, pitch, bgra, rows);
}

fn save_as(name: &str, width: u32, height: u32, pitch: usize, bgra: bool, rows: &[u8])
{
    let Some(folder) = folder() else { return };
    let (w, h) = (width.max(1), height.max(1));

    let mut raw = Vec::with_capacity((w as usize * 3 + 1) * h as usize);
    for y in 0..h as usize
    {
        raw.push(0);
        let row = &rows[y.min(height as usize - 1) * pitch..];
        for x in 0..w as usize
        {
            let p = &row[x.min(width as usize - 1) * 4..][..3];
            if bgra
            {
                raw.extend([p[2], p[1], p[0]]);
            }
            else
            {
                raw.extend_from_slice(p);
            }
        }
    }
    let path = folder.join(format!("{name}.png"));
    let dir = folder.clone();
    let write = move || {
        let _ = std::fs::create_dir_all(&dir);
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = Vec::new();
        header.extend(w.to_be_bytes());
        header.extend(h.to_be_bytes());
        header.extend([8, 2, 0, 0, 0]);
        chunk(&mut png, b"IHDR", &header);
        let mut compressed = vec![0u8; zlib_rs::compress_bound(raw.len())];
        let (idat, rc) =
            zlib_rs::compress_slice(&mut compressed, &raw, zlib_rs::DeflateConfig::new(3));
        debug_assert_eq!(rc, zlib_rs::ReturnCode::Ok);
        chunk(&mut png, b"IDAT", idat);
        chunk(&mut png, b"IEND", &[]);
        match std::fs::write(&path, png) {
            Ok(()) => tracing::trace!(path = %path.display(), "capture: picture saved"),
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "capture: picture not saved")
            }
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("capture".into())
        .spawn(write)
    {
        tracing::warn!(error = %e, "capture: picture not saved; no thread for it");
    }
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend((data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend(kind);
    png.extend(data);
    let crc = crc32(&png[start..]);
    png.extend(crc.to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

pub(crate) fn read_back(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    texture: &ID3D12Resource,
) -> Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
    read_back_of(device, list, texture, 0)
}

fn read_back_of(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    texture: &ID3D12Resource,
    sub: u32,
) -> Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
    let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut total = 0;
    // SAFETY: a live texture; outputs for one subresource.
    unsafe {
        let desc = texture.GetDesc();
        device.GetCopyableFootprints(
            &desc,
            sub,
            1,
            0,
            Some(&mut footprint),
            None,
            None,
            Some(&mut total),
        );
    }
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_READBACK,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: total,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut buffer: Option<ID3D12Resource> = None;
    // SAFETY: plain creation; an open list; locations naming live resources.
    unsafe {
        device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
            .ok()?;
        let buffer = buffer?;
        crate::Graphics::HostMemory::committed(crate::Graphics::HostMemory::Pool::Diagnostics, &heap, &buffer);
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: footprint,
            },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: sub,
            },
        };
        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        Some((buffer, footprint))
    }
}

pub(crate) fn save_read_back(
    frame: u64,
    buffer: &ID3D12Resource,
    footprint: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
) {
    PENDING_SHOT.store(false, std::sync::atomic::Ordering::Release);
    let f = footprint.Footprint;
    enum PixelFmt { Rgba8, Bgra8, R10G10B10A2 }
    let pix = match f.Format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => PixelFmt::Rgba8,
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => PixelFmt::Bgra8,
        DXGI_FORMAT_R10G10B10A2_UNORM => PixelFmt::R10G10B10A2,
        other => {
            tracing::warn!(
                format = other.0,
                "capture: picture not saved; unsupported swapchain format"
            );
            return;
        }
    };
    let mut data = std::ptr::null_mut();
    // SAFETY: the copy finished (every submission is waited for); the
    unsafe {
        if buffer.Map(0, None, Some(&mut data)).is_err() {
            return;
        }
        let len = f.RowPitch as usize * f.Height as usize;
        let rows = std::slice::from_raw_parts(data.cast::<u8>(), len);
        match pix {
            PixelFmt::Rgba8 => save(frame, f.Width, f.Height, f.RowPitch as usize, false, rows),
            PixelFmt::Bgra8 => save(frame, f.Width, f.Height, f.RowPitch as usize, true, rows),
            PixelFmt::R10G10B10A2 => {
                let w = f.Width as usize;
                let h = f.Height as usize;
                let pitch = f.RowPitch as usize;
                let mut rgba = vec![0u8; w * h * 4];
                for y in 0..h {
                    let src = &rows[y * pitch..];
                    let dst = &mut rgba[y * w * 4..][..w * 4];
                    for x in 0..w {
                        let px = u32::from_le_bytes([
                            src[x * 4],
                            src[x * 4 + 1],
                            src[x * 4 + 2],
                            src[x * 4 + 3],
                        ]);
                        dst[x * 4] = ((px & 0x3FF) >> 2) as u8;
                        dst[x * 4 + 1] = (((px >> 10) & 0x3FF) >> 2) as u8;
                        dst[x * 4 + 2] = (((px >> 20) & 0x3FF) >> 2) as u8;
                        dst[x * 4 + 3] = 255;
                    }
                }
                save(frame, f.Width, f.Height, w * 4, false, &rgba);
            }
        }
        buffer.Unmap(0, None);
    }
}





































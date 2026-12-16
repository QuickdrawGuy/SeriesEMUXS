use super::*;

pub(in crate::Graphics::Commands::List) extern "system" fn copy_texture_region(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
) {
    let _zone = crate::Profiling::zone_fine!("list: copy texture region");
    use windows::Win32::Graphics::Direct3D12::{D3D12_BOX, D3D12_TEXTURE_COPY_LOCATION};
    use windows::core::Interface;
    const FOOTPRINT: u32 = 1;
    // SAFETY: the title passes both locations (null is tolerated).
    let (Some(list), Some(&dst), Some(&src)) = (host_list(this), unsafe { dst.as_ref() }, unsafe {
        src.as_ref()
    }) else {
        return;
    };
    let Some((dst_copy, _)) = crate::Graphics::Resource::host_side(dst.resource) else {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let made = read_back(list, dst, x, y, z, src, source_box);
        if n <= 16 || n.is_multiple_of(4096) || made.is_err() {
            static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if made.is_err() && REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 16 {
                return;
            }
            let source = crate::Graphics::Resource::host_resource(src.resource).map(|r| {
                // SAFETY: a live resource.
                let d = unsafe { r.GetDesc() };
                format!(
                    "{}x{} f{} mips {}",
                    d.Width, d.Height, d.Format.0, d.MipLevels
                )
            });
            tracing::debug!(
                copies = n,
                made = ?made,
                source = ?source,
                source_kind = src.kind,
                destination_kind = dst.kind,
                destination_offset = dst.footprint.offset,
                destination_bytes = ?dst.footprint.bytes(),
                "copies: a texture to buffer copy (a read back)"
            );
        }
        return;
    };
    let to = &dst_copy.texture;
    if unlike(dst.resource, src.resource) {
        return;
    }
    let mut to_location = dst;
    if dst.kind != FOOTPRINT {
        let Some(host_sub) =
            map_host_subresource(dst.resource, &dst_copy, dst.footprint.offset as u32)
        else {
            static SKIPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = SKIPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if n <= 16 || n.is_multiple_of(1024) {
                tracing::debug!(
                    dst = ?dst.resource,
                    subresource = dst.footprint.offset as u32,
                    skipped = n,
                    "copies: destination subresource not held by host texture, skipped"
                );
            }
            return;
        };
        to_location.footprint.offset = u64::from(host_sub);
    }
    to_location.resource = to.as_raw().cast_const().cast();
    let host_box = (!source_box.is_null()).then(|| source_box.cast::<D3D12_BOX>());
    let mut from = src;
    let _upload;
    let _src_copy;
    let mut same_host_legacy_src: Option<u32> = None;
    if src.kind == FOOTPRINT {
        let (Some(host), Some(bytes)) = (crate::Graphics::Host::host(), src.footprint.bytes()) else {
            return;
        };
        let Some(data) = buffer_range(src.resource, src.footprint.offset, bytes) else {
            return;
        };

        let (buffer, offset) = if crate::Graphics::Regions::owned(data as usize, bytes as usize) {
            let Some(placed) = owned_footprint_source(list, host, data as u64, bytes) else {
                return;
            };
            placed
        } else {
            let Some((buffer, staging)) = list.upload(host, bytes) else {
                return;
            };

            list.defer_fill(
                staging,
                data,
                bytes as usize,
                crate::Graphics::Host::StepFrom::FillFootprint,
            );
            (buffer, 0)
        };
        from.resource = buffer.as_raw().cast_const().cast();
        from.footprint.offset = offset;
        _upload = buffer;
        uses(list, dst.resource, COPY_DEST);
    } else {
        let Some((src_copy, _)) = crate::Graphics::Resource::host_side(src.resource) else {
            return;
        };
        let texture = &src_copy.texture;
        let Some(src_host_sub) =
            map_host_subresource(src.resource, &src_copy, src.footprint.offset as u32)
        else {
            static SKIPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = SKIPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if n <= 16 || n.is_multiple_of(1024) {
                tracing::debug!(
                    src = ?src.resource,
                    subresource = src.footprint.offset as u32,
                    skipped = n,
                    "copies: source subresource not held by host texture, skipped"
                );
            }
            return;
        };
        from.footprint.offset = u64::from(src_host_sub);
        from.resource = texture.as_raw().cast_const().cast();
        if to.as_raw() == texture.as_raw() && dst.kind != FOOTPRINT {
            let dst_host_sub = to_location.footprint.offset as u32;
            if src_host_sub == dst_host_sub {
                stage_same_subresource_copy(
                    list,
                    &dst_copy,
                    dst.resource,
                    src_host_sub,
                    x,
                    y,
                    z,
                    host_box,
                );
                return;
            }
            if dst_copy.rest().is_some() {
                list.uses(dst.resource, &dst_copy, COPY_DEST);
                same_host_legacy_src = Some(src_host_sub);
            } else {
                uses(list, src.resource, COPY_SOURCE);
                uses(list, dst.resource, COPY_DEST);
            }
        } else {
            uses(list, src.resource, COPY_SOURCE);
            uses(list, dst.resource, COPY_DEST);
        }
        _src_copy = src_copy;
    }
    crate::Graphics::Texture::host_written(dst.resource);
    const _: () = assert!(size_of::<CopyLocation>() == size_of::<D3D12_TEXTURE_COPY_LOCATION>());
    if let Some(src_sub) = same_host_legacy_src {
        let to_src = subresource_transition(to, src_sub, COPY_DEST, COPY_SOURCE);
        let to_dst = subresource_transition(to, src_sub, COPY_SOURCE, COPY_DEST);
        // SAFETY: an open list, live texture tracked in `COPY_DEST`, bracketing

        unsafe {
            list.list.ResourceBarrier(&[to_src]);
            list.list.CopyTextureRegion(
                (&raw const to_location).cast(),
                x,
                y,
                z,
                (&raw const from).cast(),
                host_box,
            );
            list.list.ResourceBarrier(&[to_dst]);
        }
        return;
    }
    // SAFETY: an open list; both locations in host layout, naming

    unsafe {
        list.list.CopyTextureRegion(
            (&raw const to_location).cast(),
            x,
            y,
            z,
            (&raw const from).cast(),
            host_box,
        )
    };
}

pub(in crate::Graphics::Commands::List) fn owned_footprint_source(
    list: &crate::Graphics::Host::HostList,
    host: &crate::Graphics::Host::Host,
    data: u64,
    bytes: u64,
) -> Option<(windows::Win32::Graphics::Direct3D12::ID3D12Resource, u64)> {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE,
        D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT,
    };
    let Some(shadow) = crate::Graphics::Shadow::find(data, bytes).filter(|s| s.left(data) >= bytes)
    else {
        crate::Graphics::Regions::refused(
            crate::Graphics::Regions::Refused::Copy,
            data as usize,
            bytes as usize,
        );
        return None;
    };
    shadow.refresh(
        list,
        data,
        bytes,
        crate::Graphics::AskWhy::Ask::sized(crate::Graphics::AskWhy::Who::CopySource, bytes),
    );
    let at = shadow.offset(data);
    crate::Graphics::Barriers::wait(list, crate::Graphics::Barriers::Wait::CopyBefore);
    if at.is_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT)) {
        return Some((shadow.buffer.clone(), at));
    }
    let Some(through) = host.uav_buffer(crate::Graphics::HostMemory::Pool::Bind, bytes) else {
        crate::Graphics::Regions::refused(
            crate::Graphics::Regions::Refused::Copy,
            data as usize,
            bytes as usize,
        );
        return None;
    };
    // SAFETY: an open list; the range lies in the live copy (checked

    unsafe {
        list.list
            .CopyBufferRegion(&through, 0, &shadow.buffer, at, bytes);
        list.list.ResourceBarrier(&[crate::Graphics::Host::transition(
            &through,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
    }
    list.keep(&through);
    Some((through, 0))
}

#[allow(clippy::too_many_arguments)]
pub(in crate::Graphics::Commands::List) fn read_back(
    list: &crate::Graphics::Host::HostList,
    dst: CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: CopyLocation,
    source_box: *const [u32; 6],
) -> Result<(), &'static str> {
    use windows::Win32::Graphics::Direct3D12::D3D12_BOX;
    use windows::core::Interface;
    const FOOTPRINT: u32 = 1;
    if dst.kind != FOOTPRINT || src.kind == FOOTPRINT {
        return Err("not a texture subresource into a placed footprint");
    }
    if (x, y, z) != (0, 0, 0) {
        return Err("a destination corner other than the footprint's");
    }
    let host = crate::Graphics::Host::host().ok_or("no host")?;
    let (footprint, [size, row, rows, pitch]) =
        dst.footprint.host_rows().ok_or("an unknown format")?;

    let bytes = pitch * (rows - 1) + row;
    let data = buffer_range(dst.resource, dst.footprint.offset, bytes)
        .ok_or("a destination outside its buffer")?;

    crate::Graphics::BufferObjects::destination(data as usize, bytes as usize);
    let texture = crate::Graphics::Resource::host_resource(src.resource).ok_or("no host texture")?;

    let owned = if crate::Graphics::Regions::owned(data as usize, bytes as usize) {
        use windows::Win32::Graphics::Direct3D12::D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT;
        let mut title = dst.footprint;
        title.offset = 0;
        let copy =
            crate::Graphics::Shadow::find(data as u64, bytes).filter(|s| s.left(data as u64) >= bytes);
        let Some(copy) = copy.filter(|c| {
            title == footprint
                && c.offset(data as u64)
                    .is_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT))
        }) else {
            crate::Graphics::Regions::refused(
                crate::Graphics::Regions::Refused::ReadBack,
                data as usize,
                bytes as usize,
            );
            return Err("into memory the GPU owns, with rows or an offset the host cannot copy to");
        };
        copy.refresh(
            list,
            data as u64,
            bytes,
            crate::Graphics::AskWhy::Ask::sized(crate::Graphics::AskWhy::Who::CopyDest, bytes as u64),
        );
        copy.gpu_writes(list, data as u64, bytes);
        title.offset = copy.offset(data as u64);
        Some((copy.buffer.clone(), title))
    } else {
        None
    };
    if let Some((buffer, placed)) = owned {
        uses(list, src.resource, COPY_SOURCE);
        let mut from = src;
        from.resource = texture.as_raw().cast_const().cast();
        let mut to = dst;
        to.resource = buffer.as_raw().cast_const().cast();
        to.footprint = placed;
        let host_box = (!source_box.is_null()).then(|| source_box.cast::<D3D12_BOX>());
        crate::Graphics::Barriers::wait(list, crate::Graphics::Barriers::Wait::CopyBefore);
        // SAFETY: an open list; both locations in host layout, naming

        unsafe {
            list.list.CopyTextureRegion(
                (&raw const to).cast(),
                0,
                0,
                0,
                (&raw const from).cast(),
                host_box,
            )
        };
        crate::Graphics::Barriers::wait(list, crate::Graphics::Barriers::Wait::CopyAfter);
        return Ok(());
    }
    let buffer = host
        .read_back_buffer(crate::Graphics::HostMemory::Pool::ReadBack, size)
        .ok_or("no read-back buffer")?;
    uses(list, src.resource, COPY_SOURCE);
    let mut from = src;
    from.resource = texture.as_raw().cast_const().cast();
    let mut to = dst;
    to.resource = buffer.as_raw().cast_const().cast();
    to.footprint = footprint;
    let host_box = (!source_box.is_null()).then(|| source_box.cast::<D3D12_BOX>());
    // SAFETY: an open list; both locations in host layout (asserted

    unsafe {
        list.list.CopyTextureRegion(
            (&raw const to).cast(),
            0,
            0,
            0,
            (&raw const from).cast(),
            host_box,
        )
    };
    list.defer_read_back(buffer, data, [row as usize, rows as usize, pitch as usize]);
    Ok(())
}

pub(crate) fn copy_into_block(
    this: This,
    resource: This,
    subresource: u32,
    buffer: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    footprint: windows::Win32::Graphics::Direct3D12::D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
) -> bool {
    use windows::Win32::Graphics::Direct3D12::*;
    let (Some(list), Some(texture)) = (
        host_list(this),
        crate::Graphics::Resource::host_resource(resource),
    ) else {
        return false;
    };
    uses(list, resource, COPY_SOURCE);
    crate::Graphics::Barriers::wait(list, crate::Graphics::Barriers::Wait::CopyBefore);
    // SAFETY: an open list; a live texture and our buffer, which the list

    unsafe {
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: footprint,
            },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: subresource,
            },
        };
        list.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
    }
    crate::Graphics::Barriers::wait(list, crate::Graphics::Barriers::Wait::CopyAfter);
    list.keep(buffer);
    true
}

#[allow(clippy::too_many_arguments)]
pub(in crate::Graphics::Commands::List) extern "system" fn copy_texture_region_x(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
    _flags: u32,
) {
    copy_texture_region(this, dst, x, y, z, src, source_box);
}

pub(in crate::Graphics::Commands::List) extern "system" fn resolve(
    this: This,
    dst: This,
    dst_sub: u32,
    src: This,
    src_sub: u32,
    format: u32,
) {
    let _zone = crate::Profiling::zone_fine!("list: resolve");
    if let Some(list) = host_list(this)
        && let (Some(to), Some(from)) = (
            crate::Graphics::Resource::host_resource(dst),
            crate::Graphics::Resource::host_resource(src),
        )
    {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Direct3D12::{
            D3D12_RESOLVE_MODE_AVERAGE, ID3D12GraphicsCommandList1,
        };
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
        use windows::core::Interface;
        const RESOLVE_DEST: u32 = 0x1000;
        const RESOLVE_SOURCE: u32 = 0x2000;
        if unlike(dst, src) {
            return;
        }
        uses(list, dst, RESOLVE_DEST);
        uses(list, src, RESOLVE_SOURCE);
        crate::Graphics::Texture::host_written(dst);
        // SAFETY: an open list and live textures; the region is inside both.
        unsafe {
            let (a, b) = (to.GetDesc(), from.GetDesc());
            let format = if crate::Graphics::Resource::stands_in(dst) {
                a.Format
            } else {
                DXGI_FORMAT(format as i32)
            };
            if (a.Width, a.Height) == (b.Width, b.Height) {
                list.list
                    .ResolveSubresource(to, dst_sub, from, src_sub, format);
            } else if let Ok(list1) = list.list.cast::<ID3D12GraphicsCommandList1>() {
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: a.Width.min(b.Width) as i32,
                    bottom: a.Height.min(b.Height) as i32,
                };
                list1.ResolveSubresourceRegion(
                    to,
                    dst_sub,
                    0,
                    0,
                    from,
                    src_sub,
                    Some(&rect),
                    format,
                    D3D12_RESOLVE_MODE_AVERAGE,
                );
            }
        }
    }
}

#[repr(C)]
pub(crate) struct Rect {
    pub(in crate::Graphics::Commands::List) left: i32,
    pub(in crate::Graphics::Commands::List) top: i32,
    pub(in crate::Graphics::Commands::List) right: i32,
    pub(in crate::Graphics::Commands::List) bottom: i32,
}

pub(in crate::Graphics::Commands::List) extern "system" fn clear_rtv(
    this: This,
    handle: u64,
    color: *const [f32; 4],
    count: u32,
    rects: *const Rect,
) {
    let _zone = crate::Profiling::zone_fine!("list: clear");
    let (Some(list), Some(record)) = (host_list(this), crate::Graphics::Descriptor::rtv_record(handle))
    else {
        return;
    };
    let (Some(texture), Some(host)) = (
        crate::Graphics::Resource::host_resource(record.resource),
        crate::Graphics::Host::host(),
    ) else {
        return;
    };
    // SAFETY: the title passes four floats (null is tolerated).
    let Some(color) = (unsafe { color.as_ref() }) else {
        return;
    };
    let rects = (count > 0 && !rects.is_null()).then(|| {
        // SAFETY: the title passes `count` rectangles, laid out as the host's.
        unsafe { std::slice::from_raw_parts(rects.cast(), count as usize) }
    });
    const RENDER_TARGET: u32 = 0x4;
    let rtv = host.rtv(0, Some(texture), record.desc().as_ref());
    // SAFETY: an open list, a fresh view of a live texture.
    unsafe {
        uses(list, record.resource, RENDER_TARGET);
        list.list.ClearRenderTargetView(rtv, color, rects);
    }
}

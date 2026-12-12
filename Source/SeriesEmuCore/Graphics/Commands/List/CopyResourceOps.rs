use super::*;

pub(in crate::Graphics::Commands::List) fn map_host_subresource(
    this: This,
    host_copy: &crate::Graphics::Resource::HostTexture,
    sub: u32,
) -> Option<u32> {
    use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE3D;
    // SAFETY: a live host texture.
    let host = unsafe { host_copy.texture.GetDesc() };
    let host_mips = u32::from(host.MipLevels).max(1);
    let host_slices = if host.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        1
    } else {
        u32::from(host.DepthOrArraySize).max(1)
    };
    let planes = host_copy.shape()[2].max(1);
    let Some(title) = title_resource_desc(this) else {
        let total = host_mips.checked_mul(host_slices)?.checked_mul(planes)?;
        return (sub < total).then_some(sub);
    };
    let (base, title_mips, title_slices) = host_mip_base(&title, &host)?;
    let level = sub % title_mips;
    let rest = sub / title_mips;
    let slice = rest % title_slices;
    let plane = rest / title_slices;
    let host_level = level.checked_sub(base)?;
    if host_level >= host_mips || slice >= host_slices || plane >= planes {
        return None;
    }
    if !same_extent(
        (title.Width, title.Height),
        level,
        (host.Width, host.Height),
        host_level,
    ) {
        return None;
    }
    Some(host_level + slice * host_mips + plane * host_mips * host_slices)
}

pub(in crate::Graphics::Commands::List) fn subresource_transition(
    resource: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    subresource: u32,
    before: u32,
    after: u32,
) -> windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_BARRIER {
    use windows::Win32::Graphics::Direct3D12::*;
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: borrowed pointer; the barrier never releases it.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresource: subresource,
                StateBefore: D3D12_RESOURCE_STATES(before as i32),
                StateAfter: D3D12_RESOURCE_STATES(after as i32),
            }),
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::Graphics::Commands::List) fn stage_same_subresource_copy(
    list: &crate::Graphics::Host::HostList,
    dst_copy: &crate::Graphics::Resource::HostTexture,
    resource: This,
    sub: u32,
    x: u32,
    y: u32,
    z: u32,
    host_box: Option<*const windows::Win32::Graphics::Direct3D12::D3D12_BOX>,
) {
    use windows::Win32::Graphics::Direct3D12::*;
    let Some(host) = crate::Graphics::Host::host() else {
        return;
    };
    let tex = &dst_copy.texture;
    // SAFETY: a live texture.
    let desc = unsafe { tex.GetDesc() };
    let mips = u32::from(desc.MipLevels).max(1);
    let slices = if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        1
    } else {
        u32::from(desc.DepthOrArraySize).max(1)
    };
    let level = sub % mips;
    let plane = sub / (mips * slices);
    let mip_w = (desc.Width >> level.min(63)).max(1);
    let mip_h = (desc.Height >> level.min(31)).max(1);
    let mip_d = if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        (u32::from(desc.DepthOrArraySize) >> level.min(31)).max(1)
    } else {
        1
    };
    let (w, h, d) = match host_box {
        Some(b) => {
            // SAFETY: caller verified non-null `D3D12_BOX`.
            let b = unsafe { *b };
            (
                u64::from(b.right.saturating_sub(b.left)),
                b.bottom.saturating_sub(b.top),
                b.back.saturating_sub(b.front),
            )
        }
        None => (mip_w, mip_h, mip_d),
    };
    if w == 0 || h == 0 || d == 0 {
        return;
    }
    let box_desc = D3D12_RESOURCE_DESC {
        Dimension: desc.Dimension,
        Alignment: 0,
        Width: w,
        Height: h,
        DepthOrArraySize: if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
            u16::try_from(d).unwrap_or(1)
        } else {
            1
        },
        MipLevels: 1,
        Format: desc.Format,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_NONE,
    };
    let mut fp = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut total = 0u64;
    // SAFETY: plain query for 1 subresource footprint.
    unsafe {
        host.device.GetCopyableFootprints(
            &box_desc,
            plane,
            1,
            0,
            Some(&mut fp),
            None,
            None,
            Some(&mut total),
        );
    }
    if total == 0 {
        return;
    }
    let Some(scratch) = host.uav_buffer(crate::Graphics::HostMemory::Pool::Textures, total) else {
        return;
    };
    let sub_loc = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: borrowed pointer; never released.
        pResource: unsafe { std::mem::transmute_copy(tex) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: sub,
        },
    };
    let buf_loc = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: borrowed pointer; never released.
        pResource: unsafe { std::mem::transmute_copy(&scratch) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: fp,
        },
    };
    uses(list, resource, COPY_SOURCE);
    // SAFETY: open list and live resources; `scratch` starts and ends in COMMON.
    unsafe {
        list.list.ResourceBarrier(&[crate::Graphics::Host::transition(
            &scratch,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_COPY_DEST,
        )]);
        list.list
            .CopyTextureRegion(&buf_loc, 0, 0, 0, &sub_loc, host_box);
        list.list.ResourceBarrier(&[crate::Graphics::Host::transition(
            &scratch,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
    }
    if dst_copy.rest().is_none() {
        crate::Graphics::Barriers::wait(list, crate::Graphics::Barriers::Wait::CopyBetween);
    }
    uses(list, resource, COPY_DEST);
    crate::Graphics::Texture::host_written(resource);
    // SAFETY: open list and live resources.
    unsafe {
        list.list
            .CopyTextureRegion(&sub_loc, x, y, z, &buf_loc, None);
        list.list.ResourceBarrier(&[crate::Graphics::Host::transition(
            &scratch,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_COMMON,
        )]);
    }
    list.keep(&scratch);
}

pub(in crate::Graphics::Commands::List) extern "system" fn copy_resource(this: This, dst: This, src: This) {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_DIMENSION_TEXTURE3D, D3D12_TEXTURE_COPY_LOCATION,
        D3D12_TEXTURE_COPY_LOCATION_0, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
    };
    use windows::core::Interface;
    let _zone = crate::Profiling::zone_fine!("list: copy resource");
    let Some(list) = host_list(this) else {
        return;
    };
    if let (Some((to_copy, _)), Some((from_copy, _))) = (
        crate::Graphics::Resource::host_side(dst),
        crate::Graphics::Resource::host_side(src),
    ) {
        let (to, from) = (&to_copy.texture, &from_copy.texture);
        if to.as_raw() == from.as_raw() || unlike(dst, src) {
            return;
        }
        // SAFETY: live textures.
        let (a, b) = unsafe { (to.GetDesc(), from.GetDesc()) };

        if (
            a.Dimension,
            a.Width,
            a.Height,
            a.DepthOrArraySize,
            a.MipLevels,
        ) == (
            b.Dimension,
            b.Width,
            b.Height,
            b.DepthOrArraySize,
            b.MipLevels,
        ) {
            uses(list, dst, COPY_DEST);
            uses(list, src, COPY_SOURCE);
            crate::Graphics::Texture::host_written(dst);
            // SAFETY: an open list and live textures of identical layout.
            unsafe { list.list.CopyResource(to, from) };
            return;
        }

        if a.Dimension == b.Dimension
            && (a.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D
                || a.DepthOrArraySize == b.DepthOrArraySize)
            && crate::Graphics::Resource::family(a.Format.0 as u32)
                == crate::Graphics::Resource::family(b.Format.0 as u32)
            && let (Some(ta), Some(tb)) = (title_resource_desc(dst), title_resource_desc(src))
            && let (Some((base_to, mips_to, slices_to)), Some((base_from, mips_from, slices_from))) =
                (host_mip_base(&ta, &a), host_mip_base(&tb, &b))
            && slices_to == slices_from
        {
            let host_mips_to = u32::from(a.MipLevels).max(1);
            let host_mips_from = u32::from(b.MipLevels).max(1);
            let is_3d = a.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
            let slices = if is_3d {
                1
            } else {
                u32::from(a.DepthOrArraySize).max(1)
            };
            let planes = to_copy.shape()[2].min(from_copy.shape()[2]).max(1);
            let common_mips = mips_to.min(mips_from);
            let mut copied_any = false;
            for plane in 0..planes {
                for slice in 0..slices {
                    for level in 0..common_mips {
                        let (Some(hl_to), Some(hl_from)) =
                            (level.checked_sub(base_to), level.checked_sub(base_from))
                        else {
                            continue;
                        };
                        let same_depth = !is_3d
                            || (u32::from(a.DepthOrArraySize) >> hl_to.min(31)).max(1)
                                == (u32::from(b.DepthOrArraySize) >> hl_from.min(31)).max(1);
                        if hl_to >= host_mips_to
                            || hl_from >= host_mips_from
                            || !same_depth
                            || !same_extent(
                                (a.Width, a.Height),
                                hl_to,
                                (b.Width, b.Height),
                                hl_from,
                            )
                        {
                            continue;
                        }
                        if !copied_any {
                            uses(list, dst, COPY_DEST);
                            uses(list, src, COPY_SOURCE);
                            crate::Graphics::Texture::host_written(dst);
                            copied_any = true;
                        }
                        let sub_to = hl_to + slice * host_mips_to + plane * host_mips_to * slices;
                        let sub_from =
                            hl_from + slice * host_mips_from + plane * host_mips_from * slices;
                        let loc =
                            |tex: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
                             sub: u32| D3D12_TEXTURE_COPY_LOCATION {
                                // SAFETY: borrowed pointer; never released.
                                pResource: unsafe { std::mem::transmute_copy(tex) },
                                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                                    SubresourceIndex: sub,
                                },
                            };
                        // SAFETY: open list, live textures, matching extents.
                        unsafe {
                            list.list.CopyTextureRegion(
                                &loc(to, sub_to),
                                0,
                                0,
                                0,
                                &loc(from, sub_from),
                                None,
                            );
                        }
                    }
                }
            }
            return;
        }
        static SKIPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SKIPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n <= 16 || n.is_multiple_of(1024) {
            tracing::debug!(
                ?dst,
                ?src,
                dst_shape = ?(a.Width, a.Height, a.DepthOrArraySize, a.MipLevels, a.Format.0),
                src_shape = ?(b.Width, b.Height, b.DepthOrArraySize, b.MipLevels, b.Format.0),
                skipped = n,
                "copies: CopyResource between differently laid out host textures skipped"
            );
        }
    } else if let (Some((to, a)), Some((from, b))) = (
        crate::Graphics::Resource::buffer_bytes(dst),
        crate::Graphics::Resource::buffer_bytes(src),
    ) && !copy_owned(list, to as u64, from as u64, a.min(b))
    {
        list.defer_copy(
            to,
            from,
            a.min(b) as usize,
            crate::Graphics::Host::StepFrom::CopyResource,
        );
    }
}

pub(in crate::Graphics::Commands::List) extern "system" fn copy_resource_x(this: This, dst: This, src: This, _flags: u32) {
    copy_resource(this, dst, src);
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct CopyLocation {
    pub(in crate::Graphics::Commands::List) resource: This,
    pub(in crate::Graphics::Commands::List) kind: u32,
    pub(in crate::Graphics::Commands::List) footprint: crate::Graphics::Resource::PlacedFootprint,
}

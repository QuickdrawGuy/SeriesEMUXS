use super::*;

use std::sync::atomic::Ordering::Relaxed;

pub(in crate::Graphics::Resources::Descriptor::Host) fn buffer_srv_on(
    shadow: &crate::Graphics::Shadow::Shadow,
    address: u64,
    len: u64,
    mut desc: D3D12_SHADER_RESOURCE_VIEW_DESC,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<(Option<ID3D12Resource>, u32)> {
    use BufferNull as w;
    let offset = shadow.offset(address);

    // SAFETY: buffer SRV union member.
    let structured = unsafe { desc.Anonymous.Buffer };
    let title_raw = desc.Format == DXGI_FORMAT_R32_TYPELESS
        && (structured.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0) != 0;
    let element = if title_raw {
        4
    } else if desc.Format == DXGI_FORMAT_UNKNOWN {
        structured.StructureByteStride
    } else {
        0
    };
    let window = raw_window(
        offset,
        structured.FirstElement,
        structured.NumElements,
        element,
    );
    if let Some((first, count, _)) = window {
        desc.Format = DXGI_FORMAT_R32_TYPELESS;
        desc.Anonymous.Buffer = D3D12_BUFFER_SRV {
            FirstElement: first,
            NumElements: count,
            StructureByteStride: 0,
            Flags: D3D12_BUFFER_SRV_FLAG_RAW,
        };
    }
    let shift = window.map_or(0, |w| w.2);

    // SAFETY: buffer SRV union member.
    let typed = window.is_none() && {
        let b = unsafe { desc.Anonymous.Buffer };
        b.StructureByteStride == 0 && (b.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0) == 0
    };
    if typed && let Some(float) = typeless_as_float(desc.Format) {
        desc.Format = float;
    }
    let element = element_size(&desc);
    let format = desc.Format;
    // SAFETY: buffer SRV union member.
    let buffer = unsafe { &mut desc.Anonymous.Buffer };

    let mut on_grid: Option<(ID3D12Resource, u64)> = None;
    if window.is_none() {
        let mut start = offset;
        if element == 0 || (offset % element) != 0 {
            let grid = (element > 0)
                .then(|| shadow.on_element(address, element))
                .flatten();
            let Some((grid, at_grid, bytes)) = grid else {
                if typed
                    && element == 12
                    && (offset & 3) == 0
                    && matches!(
                        format,
                        DXGI_FORMAT_R32G32B32_FLOAT
                            | DXGI_FORMAT_R32G32B32_UINT
                            | DXGI_FORMAT_R32G32B32_SINT
                    )
                    && let Some(start_byte) = buffer
                        .FirstElement
                        .checked_mul(12)
                        .and_then(|b| offset.checked_add(b))
                {
                    let width = shadow.host_shape().0;
                    if start_byte < width {
                        let room = (width - start_byte) / 12;
                        let count = u32::try_from(room)
                            .map_or(buffer.NumElements, |r| buffer.NumElements.min(r));
                        let size_bytes = u64::from(count) * 12;
                        if count > 0
                            && start_byte.saturating_add(size_bytes) <= width
                            && let Some(host) = host()
                            && try_byte_offset_srv(
                                &host.device,
                                &shadow.buffer,
                                format,
                                start_byte,
                                size_bytes,
                                at,
                            )
                        {
                            crate::Graphics::Shows::wrote(
                                at,
                                Some(&shadow.buffer),
                                "as a 12-byte offset buffer view",
                            );
                            return Some((None, 0));
                        }
                    }
                }
                once!(
                    offset,
                    element,
                    "buffer view: not on an element of its host copy, left null"
                );
                let why = if element == 0 {
                    w::REFUSED
                } else if shadow.has_grids() {
                    w::OFF_ELEMENT_NO_ALIAS
                } else {
                    w::OFF_ELEMENT
                };
                left_null(why, false, address, len, element, buffer.FirstElement);
                null_buffer(why);
                return None;
            };
            start = at_grid;
            on_grid = Some((grid, bytes));
        }
        buffer.FirstElement += start / element;
    }

    let width = on_grid
        .as_ref()
        .map_or_else(|| shadow.host_shape().0, |g| g.1);
    let unit = if window.is_some() { 4 } else { element };
    buffer.NumElements = elements_inside(buffer.FirstElement, buffer.NumElements, unit, width);
    let (first, count, stride) = (
        buffer.FirstElement,
        buffer.NumElements,
        buffer.StructureByteStride,
    );
    let raw = (buffer.Flags.0 & D3D12_BUFFER_SRV_FLAG_RAW.0) != 0;
    if !buffer_view_ok(desc.Format, first, count, stride, raw, width) {
        REFUSED_VIEWS.fetch_add(1, Relaxed);
        let why = refusal(desc.Format, first, count, raw, unit, width);
        left_null(why, false, address, len, element, first);
        null_buffer(why);
        once!(
            format = desc.Format.0,
            first,
            count,
            stride,
            raw,
            width,
            "buffer view: the host would refuse it, left null"
        );
        return None;
    }

    if desc.Shader4ComponentMapping != D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING {
        desc.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
    }
    let host = host()?;
    let on_grid = on_grid.map(|g| g.0);

    let bytes = if raw {
        4
    } else if stride > 0 {
        u64::from(stride)
    } else {
        crate::Graphics::Resource::element(desc.Format.0 as u32).map_or(0, |e| e.0)
    };
    if srv_exceeds_element_limit(&host.device, first, count, bytes) {
        REFUSED_VIEWS.fetch_add(1, Relaxed);
        left_null(w::REFUSED, false, address, len, bytes, first);
        null_buffer(w::REFUSED);
        return None;
    }
    crate::Graphics::ByteViews::srv(
        &host.device,
        on_grid.as_ref().unwrap_or(&shadow.buffer),
        &desc,
        bytes,
        at,
    );
    Some((on_grid, shift))
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn buffer_uav(
    address: u64,
    len: u64,
    mut desc: D3D12_UNORDERED_ACCESS_VIEW_DESC,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<(Kept, u32)> {
    use BufferNull as w;
    let Some(shadow) = crate::Graphics::Shadow::found(address, len) else {
        null_buffer(w::NO_COPY);
        return None;
    };
    let (width, flags) = shadow.host_shape();
    if (flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0) == 0 {
        once!("unordered buffer view: shaders cannot write its host copy, left null");
        null_buffer(w::NOT_WRITABLE);
        return None;
    }

    let format = desc.Format;
    // SAFETY: buffer UAV union member.
    let buffer = unsafe { &mut desc.Anonymous.Buffer };
    let title_raw = format == DXGI_FORMAT_R32_TYPELESS
        && (buffer.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0) != 0;
    let element = if buffer.StructureByteStride > 0 {
        u64::from(buffer.StructureByteStride)
    } else if (buffer.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0) != 0 {
        4
    } else {
        crate::Graphics::Resource::element(format.0 as u32).map_or(0, |(bytes, _)| bytes)
    };
    let offset = shadow.offset(address);

    let untyped = if title_raw {
        4
    } else if format == DXGI_FORMAT_UNKNOWN {
        buffer.StructureByteStride
    } else {
        0
    };
    let window = raw_window(offset, buffer.FirstElement, buffer.NumElements, untyped);
    let shift = window.map_or(0, |w| w.2);
    if let Some((first, count, _)) = window {
        buffer.FirstElement = first;
        buffer.NumElements = count;
        buffer.StructureByteStride = 0;
        buffer.Flags = D3D12_BUFFER_UAV_FLAG_RAW;
    } else {
        if element == 0 || (offset % element) != 0 {
            once!(
                offset,
                element,
                "unordered buffer view: not on an element of its host copy, left null"
            );
            left_null(
                w::OFF_ELEMENT,
                true,
                address,
                len,
                element,
                buffer.FirstElement,
            );
            null_buffer(w::OFF_ELEMENT);
            return None;
        }
        buffer.FirstElement += offset / element;
    }

    buffer.CounterOffsetInBytes = 0;
    let unit = if window.is_some() { 4 } else { element };
    buffer.NumElements = elements_inside(buffer.FirstElement, buffer.NumElements, unit, width);
    let (first, count, stride) = (
        buffer.FirstElement,
        buffer.NumElements,
        buffer.StructureByteStride,
    );
    let raw = (buffer.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0) != 0;
    if window.is_some() {
        desc.Format = DXGI_FORMAT_R32_TYPELESS;
    }
    if !buffer_view_ok(desc.Format, first, count, stride, raw, width) {
        REFUSED_VIEWS.fetch_add(1, Relaxed);
        let why = refusal(desc.Format, first, count, raw, unit, width);
        left_null(why, true, address, len, element, first);
        null_buffer(why);
        once!(
            format = desc.Format.0,
            first,
            count,
            stride,
            raw,
            width,
            "unordered buffer view: the host would refuse it, left null"
        );
        return None;
    }

    let host = host()?;
    // SAFETY: live buffer and valid heap slot.
    unsafe {
        host.device.CreateUnorderedAccessView(
            &shadow.buffer,
            None::<&ID3D12Resource>,
            Some(&desc),
            at,
        );
    }
    crate::Graphics::Shows::wrote(at, Some(&shadow.buffer), "as an unordered buffer view");
    Some((Some(shadow.buffer.clone()), shift))
}

#[cold]
#[inline(never)]
fn warn_out_of_bounds_texture_view(
    unordered: bool,
    words: &[u32; 10],
    d: &D3D12_RESOURCE_DESC,
) {
    static LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if LOGGED.load(Relaxed) < 64 && LOGGED.fetch_add(1, Relaxed) < 64 {
        tracing::warn!(
            unordered,
            view = ?words,
            width = d.Width,
            height = d.Height,
            depth_or_array = d.DepthOrArraySize,
            mips = d.MipLevels,
            format = d.Format.0,
            "texture view: of a mip or slice its host texture does not have, left null"
        );
    }
}

#[inline]
pub(crate) fn in_texture(
    texture: &ID3D12Resource,
    words: &[u32; 10],
    at: usize,
    unordered: bool,
) -> bool {
    // SAFETY: live D3D12 resource.
    let d = unsafe { texture.GetDesc() };
    let mips = u32::from(d.MipLevels).max(1);
    let depth = u32::from(d.DepthOrArraySize).max(1);
    let within = |first: u32, count: u32, of: u32| {
        first < of && (count == u32::MAX || (count > 0 && count <= of - first))
    };
    let dimension = words[1];
    let ok = if unordered {
        let mip = words[at];
        match dimension {
            2 | 4 => mip < mips,
            3 | 5 => mip < mips && within(words[at + 1], words[at + 2], depth),
            8 => mip < mips && within(words[at + 1], words[at + 2], (depth >> mip.min(31)).max(1)),
            _ => true,
        }
    } else {
        match dimension {
            2 | 4 | 8 | 9 => within(words[at], words[at + 1], mips),
            3 | 5 => {
                within(words[at], words[at + 1], mips)
                    && within(words[at + 2], words[at + 3], depth)
            }
            10 => {
                within(words[at], words[at + 1], mips)
                    && words[at + 2] < depth
                    && words[at + 3] > 0
                    && u64::from(words[at + 3]) * 6 <= u64::from(depth - words[at + 2])
            }
            _ => true,
        }
    };
    if !ok {
        warn_out_of_bounds_texture_view(unordered, words, &d);
    }
    ok
}

#[inline(always)]
pub(crate) fn view_words<T>(desc: &T) -> [u32; 10] {
    let mut words = [0u32; 10];
    let n = std::mem::size_of::<T>().min(40);
    // SAFETY: POD descriptor struct of at most 40 bytes copied into 10 dwords.
    unsafe {
        std::ptr::copy_nonoverlapping(
            std::ptr::from_ref(desc).cast::<u8>(),
            words.as_mut_ptr().cast::<u8>(),
            n,
        );
    }
    words
}

pub(in crate::Graphics::Resources::Descriptor::Host) const ELEMENT_SRV_LIMIT: u64 = 0xFFFF_FFC0;

#[repr(C)]
pub(in crate::Graphics::Resources::Descriptor::Host) struct ByteOffsetDesc {
    pub(in crate::Graphics::Resources::Descriptor::Host) format: DXGI_FORMAT,
    pub(in crate::Graphics::Resources::Descriptor::Host) dimension: D3D12_SRV_DIMENSION,
    pub(in crate::Graphics::Resources::Descriptor::Host) mapping: u32,
    pub(in crate::Graphics::Resources::Descriptor::Host) offset: u64,
    pub(in crate::Graphics::Resources::Descriptor::Host) size: u64,
    pub(in crate::Graphics::Resources::Descriptor::Host) stride: u32,
    pub(in crate::Graphics::Resources::Descriptor::Host) flags: D3D12_BUFFER_SRV_FLAGS,
}

const _: () = assert!(size_of::<ByteOffsetDesc>() == size_of::<D3D12_SHADER_RESOURCE_VIEW_DESC>());

pub(in crate::Graphics::Resources::Descriptor::Host) type TryCreateByteOffsetSrv =
    unsafe extern "system" fn(
        *mut std::ffi::c_void,
        *mut std::ffi::c_void,
        *const ByteOffsetDesc,
        D3D12_CPU_DESCRIPTOR_HANDLE,
    ) -> windows::core::HRESULT;

pub(in crate::Graphics::Resources::Descriptor::Host) struct ByteOffsetSupport {
    pub(in crate::Graphics::Resources::Descriptor::Host) device: windows::core::IUnknown,
    pub(in crate::Graphics::Resources::Descriptor::Host) create: TryCreateByteOffsetSrv,
}

// SAFETY: D3D12 device COM objects are free-threaded.
unsafe impl Send for ByteOffsetSupport {}
// SAFETY: as above.
unsafe impl Sync for ByteOffsetSupport {}

#[cold]
#[inline(never)]
fn init_by_offset_support(device: &ID3D12Device) -> Option<ByteOffsetSupport> {
    use std::ffi::c_void;
    use windows::core::{GUID, IUnknown, Interface};

    const DEVICE15: GUID = GUID::from_u128(0x76cff76f_1e9b_4450_8cdc_34f1af788e5b);
    const OPTIONS22: D3D12_FEATURE = D3D12_FEATURE(65);

    let mut options = [0i32; 4];
    // SAFETY: valid D3D12 feature query buffer.
    let asked = unsafe {
        device.CheckFeatureSupport(
            OPTIONS22,
            options.as_mut_ptr().cast(),
            size_of_val(&options) as u32,
        )
    };
    if asked.is_err() || options[1] == 0 {
        return None;
    }
    let mut raw: *mut c_void = std::ptr::null_mut();
    // SAFETY: live device; `raw` receives a new COM reference on success.
    let dev15 = unsafe { device.query(&DEVICE15, &mut raw) }
        .ok()
        .ok()
        .filter(|()| !raw.is_null())
        // SAFETY: `query` succeeded with a valid `IUnknown` reference.
        .map(|()| unsafe { IUnknown::from_raw(raw) })?;
    let index = size_of::<ID3D12Device14_Vtbl>() / size_of::<usize>() + 2;
    // SAFETY: `ID3D12Device15::TryCreateShaderResourceView` sits at vtable slot `index`.
    let create = unsafe { *(*dev15.as_raw().cast::<*const TryCreateByteOffsetSrv>()).add(index) };
    Some(ByteOffsetSupport {
        device: dev15,
        create,
    })
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn by_offset_support(
    device: &ID3D12Device,
) -> Option<&'static ByteOffsetSupport> {
    static BY_OFFSET: std::sync::OnceLock<Option<ByteOffsetSupport>> = std::sync::OnceLock::new();
    BY_OFFSET
        .get_or_init(|| init_by_offset_support(device))
        .as_ref()
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) const fn exceeds_element_srv_limit(
    first: u64,
    count: u32,
    element: u64,
    has_byte_offset_views: bool,
    on_wine: bool,
) -> bool {
    if element == 0 || has_byte_offset_views || on_wine {
        return false;
    }
    first.saturating_add(count as u64).saturating_mul(element) > ELEMENT_SRV_LIMIT
}

#[cold]
#[inline(never)]
fn warn_element_srv_limit(first: u64, count: u32, element: u64) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if !SAID.is_completed() {
        let end = first
            .saturating_add(u64::from(count))
            .saturating_mul(element);
        SAID.call_once(|| {
            tracing::warn!(
                end = format_args!("{end:#x}"),
                first,
                count,
                element,
                "buffer view by element ending past 4 GiB (no byte offset views on this device): made null (said once)"
            );
        });
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn srv_exceeds_element_limit(
    device: &ID3D12Device,
    first: u64,
    count: u32,
    element: u64,
) -> bool {
    let over = exceeds_element_srv_limit(
        first,
        count,
        element,
        by_offset_support(device).is_some(),
        crate::Graphics::Host::on_wine(),
    );
    if over {
        warn_element_srv_limit(first, count, element);
    }
    over
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn try_byte_offset_srv(
    device: &ID3D12Device,
    buffer: &ID3D12Resource,
    format: DXGI_FORMAT,
    offset: u64,
    size: u64,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> bool {
    use windows::core::Interface;

    const BYTE_OFFSET: D3D12_SRV_DIMENSION = D3D12_SRV_DIMENSION(12);

    let Some(by_offset) = by_offset_support(device) else {
        return false;
    };
    let desc = ByteOffsetDesc {
        format,
        dimension: BYTE_OFFSET,
        mapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        offset,
        size,
        stride: 0,
        flags: D3D12_BUFFER_SRV_FLAG_NONE,
    };
    // SAFETY: live device, live buffer, valid heap descriptor slot.
    unsafe { (by_offset.create)(by_offset.device.as_raw(), buffer.as_raw(), &desc, at) }.is_ok()
}

#[cold]
#[inline(never)]
fn init_casting_fully_typed() -> bool {
    let Some(host) = host() else { return false };
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
    // SAFETY: valid D3D12_OPTIONS3 feature query buffer.
    let ok = unsafe {
        host.device
            .CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS3,
                (&raw mut options).cast(),
                size_of_val(&options) as u32,
            )
            .is_ok()
    };
    let supported = ok && options.CastingFullyTypedFormatSupported.as_bool();
    tracing::info!(
        supported,
        "format views: casting fully typed sRGB/UNORM texture views (D3D12_OPTIONS3)"
    );
    supported
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn casting_fully_typed() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(init_casting_fully_typed)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn srgb_unorm_pair(a: u32, b: u32) -> bool {
    matches!(
        (a, b),
        (28, 29)
            | (29, 28)
            | (71, 72)
            | (72, 71)
            | (74, 75)
            | (75, 74)
            | (77, 78)
            | (78, 77)
            | (87, 91)
            | (91, 87)
            | (88, 93)
            | (93, 88)
            | (98, 99)
            | (99, 98)
    )
}

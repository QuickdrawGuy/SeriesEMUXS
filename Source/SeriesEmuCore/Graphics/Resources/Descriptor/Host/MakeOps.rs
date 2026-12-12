use super::*;

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn fits(
    texture: &ID3D12Resource,
    mut format: Option<&mut DXGI_FORMAT>,
    unordered: bool,
    casts: &[u32],
) -> bool {
    use crate::Graphics::Resource::{DEPTH_FORMATS, family};
    // SAFETY: live D3D12 texture resource.
    let d = unsafe { texture.GetDesc() };
    let allowed = if unordered {
        (d.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0) != 0
    } else {
        (d.Flags.0 & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0) == 0
    };
    let own = d.Format.0 as u32;
    if !allowed || DEPTH_FORMATS.iter().any(|&(typed, _)| typed == own) {
        if unordered {
            crate::Graphics::Resource::DEPTH_UNORDERED[3].fetch_add(1, Relaxed);
        }
        once!(
            unordered,
            format = own,
            flags = d.Flags.0,
            "texture view: the host does not allow it for its texture, not made"
        );
        return false;
    }

    let typeless = family(own) == own && family(own + 1) == own;
    if let Some(format) = format.as_deref_mut()
        && unordered
        && let Some(&(_, linear)) = crate::Graphics::Resource::SRGB
            .iter()
            .find(|&&(s, _)| s == format.0 as u32)
    {
        format.0 = linear as i32;
    }
    let view = format.as_ref().map_or(0, |f| f.0 as u32);
    if view == 0 {
        return !typeless && stores(own, unordered);
    }
    if view != own && casts.contains(&view) {
        return stores(view, unordered);
    }

    if view != own && crate::Graphics::Resource::target_format(view) == own {
        if let Some(format) = format {
            *format = d.Format;
        }
        return stores(own, unordered);
    }
    if family(view) != family(own) {
        crate::Graphics::FormatViews::add(crate::Graphics::FormatViews::N::OtherFamily, 1);
        once!(
            view,
            own,
            "texture view: its format is of another family than its texture's, not made"
        );
        return false;
    }
    if let Some(format) = format
        && !typeless
    {
        if !unordered
            && casts.is_empty()
            && view != own
            && srgb_unorm_pair(own, view)
            && casting_fully_typed()
        {
            return stores(view, unordered);
        }
        *format = d.Format;
        return stores(own, unordered);
    }
    stores(view, unordered)
}

/// Lock-free cache for standard DXGI formats (`0..256`): 0 = unknown, 1 = unsupported, 2 = supported.
static TYPED_STORE_CACHE: [AtomicU8; 256] = [const { AtomicU8::new(0) }; 256];

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn typed_store(format: u32) -> bool {
    if let Some(slot) = TYPED_STORE_CACHE.get(format as usize) {
        let cached = slot.load(Relaxed);
        if cached != 0 {
            return cached == 2;
        }
    }
    typed_store_slow(format)
}

#[cold]
#[inline(never)]
fn typed_store_slow(format: u32) -> bool {
    static KNOWN: Mutex<Vec<(u32, bool)>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, ok)) = known.iter().find(|(f, _)| *f == format) {
        if let Some(slot) = TYPED_STORE_CACHE.get(format as usize) {
            slot.store(if ok { 2 } else { 1 }, Relaxed);
        }
        return ok;
    }
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: DXGI_FORMAT(format as i32),
        ..Default::default()
    };
    let ok = host().is_some_and(|h| {
        // SAFETY: valid D3D12 format support query buffer.
        unsafe {
            h.device.CheckFeatureSupport(
                D3D12_FEATURE_FORMAT_SUPPORT,
                (&raw mut support).cast(),
                size_of_val(&support) as u32,
            )
        }
        .is_ok()
            && (support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0) != 0
    });
    known.push((format, ok));
    if let Some(slot) = TYPED_STORE_CACHE.get(format as usize) {
        slot.store(if ok { 2 } else { 1 }, Relaxed);
    }
    ok
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn stores(
    format: u32,
    unordered: bool,
) -> bool {
    if !unordered || typed_store(format) {
        return true;
    }
    once!(
        format,
        "unordered texture view: in a format the host cannot store, its writes are dropped"
    );
    false
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn twin_uav(
    twin: &ID3D12Resource,
    desc: Option<&D3D12_UNORDERED_ACCESS_VIEW_DESC>,
) -> Option<D3D12_UNORDERED_ACCESS_VIEW_DESC> {
    // SAFETY: live D3D12 resource.
    let d = unsafe { twin.GetDesc() };
    let mut desc = desc.cloned().unwrap_or_else(|| {
        let mut all = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        if d.DepthOrArraySize > 1 {
            all.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2DARRAY;
            all.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_UAV {
                ArraySize: u32::from(d.DepthOrArraySize),
                ..Default::default()
            };
        }
        all
    });

    if d.Format.0 == 60 {
        let mut plane = 0;
        match desc.ViewDimension {
            D3D12_UAV_DIMENSION_TEXTURE2D => {
                // SAFETY: matches `ViewDimension`.
                let mut view = unsafe { desc.Anonymous.Texture2D };
                plane = std::mem::take(&mut view.PlaneSlice);
                desc.Anonymous.Texture2D = view;
            }
            D3D12_UAV_DIMENSION_TEXTURE2DARRAY => {
                // SAFETY: matches `ViewDimension`.
                let mut view = unsafe { desc.Anonymous.Texture2DArray };
                plane = std::mem::take(&mut view.PlaneSlice);
                desc.Anonymous.Texture2DArray = view;
            }
            _ => {}
        }
        if plane != 1 && !matches!(desc.Format.0, 22 | 47) {
            return None;
        }
        desc.Format.0 = 62;
        return Some(desc);
    }

    desc.Format.0 = match (desc.Format.0, d.Format.0) {
        (0 | 53 | 55 | 19..=21 | 44..=46, 53) => 56,
        (0 | 39 | 40 | 19..=21 | 44..=46, 39) => 41,
        (other, _) => other,
    };
    Some(desc)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) const fn constant_bytes(size: u32) -> u32 {
    const LARGEST: u32 = 64 << 10;
    let clamped = if size > LARGEST { LARGEST } else { size };
    clamped.next_multiple_of(256)
}

#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn constant_view_desc(
    address: u64,
    size: u32,
    gpu: u64,
) -> D3D12_CONSTANT_BUFFER_VIEW_DESC {
    if address == 0 || size == 0 {
        D3D12_CONSTANT_BUFFER_VIEW_DESC::default()
    } else {
        D3D12_CONSTANT_BUFFER_VIEW_DESC {
            BufferLocation: gpu,
            SizeInBytes: constant_bytes(size),
        }
    }
}

#[cold]
#[inline(never)]
fn log_depth_uav(resource: crate::Graphics::ComObjects::This, desc: &Option<[u32; 10]>) {
    static LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if LOGGED.load(Relaxed) < 512 && LOGGED.fetch_add(1, Relaxed) < 512 {
        tracing::debug!(
            ?resource,
            view = ?desc,
            "unordered texture view: of a depth texture"
        );
    }
}

pub(in crate::Graphics::Resources::Descriptor) fn make(
    view: &View,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<(Kept, u32)> {
    let host = host()?;
    let device = &host.device;
    match view {
        &View::Constant(address, size) => {
            if address == 0 || size == 0 {
                let desc = constant_view_desc(address, size, 0);
                // SAFETY: valid heap slot; zero location/size creates a null CBV.
                unsafe { device.CreateConstantBufferView(Some(&desc), at) };
                crate::Graphics::Shows::wrote(at, None, "null");
                return Some((None, 0));
            }
            let shadow = crate::Graphics::Shadow::find(address, u64::from(size))?;
            let gpu = shadow.gpu(address);
            if (gpu & 255) != 0 {
                once!(
                    address = format_args!("{address:#x}"),
                    "constant view: not on 256 bytes on the host, not made"
                );
                return None;
            }
            let desc = constant_view_desc(address, size, gpu);
            // SAFETY: valid heap slot and aligned GPU VA inside `shadow.buffer`.
            unsafe { device.CreateConstantBufferView(Some(&desc), at) };
            crate::Graphics::Shows::wrote(at, Some(&shadow.buffer), "as a constant view");
            Some((Some(shadow.buffer.clone()), 0))
        }
        View::Shader(resource, desc) => {
            let resource = *resource as crate::Graphics::ComObjects::This;
            if let Some(copy) = crate::Graphics::Resource::host_copy(resource) {
                let texture = &copy.texture;
                let mut desc = desc.as_ref().map(srv_desc);
                if !fits(
                    texture,
                    desc.as_mut().map(|d| &mut d.Format),
                    false,
                    copy.casts(),
                ) {
                    return None;
                }
                if let Some(d) = &desc
                    && !in_texture(texture, &view_words(d), 4, false)
                {
                    return None;
                }
                // SAFETY: live texture and valid heap slot.
                unsafe {
                    device.CreateShaderResourceView(
                        texture,
                        desc.as_ref().map(std::ptr::from_ref),
                        at,
                    );
                }
                crate::Graphics::Shows::wrote(at, Some(texture), "as a shader view of an object");
                Some((Some(texture.clone()), 0))
            } else if let (Some((data, len)), Some(desc)) =
                (crate::Graphics::Resource::buffer_bytes(resource), desc)
            {
                buffer_srv(data as u64, len, srv_desc(desc), at)
            } else {
                None
            }
        }
        View::Unordered(resource, _counter, desc) => {
            let resource = *resource as crate::Graphics::ComObjects::This;
            let Some(texture) = crate::Graphics::Resource::host_resource(resource) else {
                return match (crate::Graphics::Resource::buffer_bytes(resource), desc) {
                    (Some((data, len)), Some(desc)) => {
                        buffer_uav(data as u64, len, uav_desc(desc), at)
                    }
                    _ => None,
                };
            };

            if crate::Graphics::Resource::depth_and_unordered(resource) {
                log_depth_uav(resource, desc);
            }
            let mut desc = desc.as_ref().map(uav_desc);

            let twin = crate::Graphics::Resource::twin_resource(resource)
                .and_then(|twin| Some((twin, twin_uav(twin, desc.as_ref())?)))
                .or_else(|| {
                    let twin = crate::Graphics::Resource::twin_plane_resource(resource)?;
                    Some((twin, twin_uav(twin, desc.as_ref())?))
                });
            let texture = match twin {
                Some((twin, view)) => {
                    desc = Some(view);
                    twin
                }
                None => texture,
            };
            if !fits(texture, desc.as_mut().map(|d| &mut d.Format), true, &[]) {
                return None;
            }
            if let Some(d) = &desc
                && !in_texture(texture, &view_words(d), 2, true)
            {
                return None;
            }
            // SAFETY: live texture and valid heap slot.
            unsafe {
                device.CreateUnorderedAccessView(
                    texture,
                    None::<&ID3D12Resource>,
                    desc.as_ref().map(std::ptr::from_ref),
                    at,
                );
            }
            crate::Graphics::Shows::wrote(at, Some(texture), "as an unordered view of an object");
            Some((Some(texture.clone()), 0))
        }
        View::Sampler(words) => {
            // SAFETY: 13 dwords match `D3D12_SAMPLER_DESC`.
            let desc = unsafe {
                std::ptr::from_ref(words)
                    .cast::<D3D12_SAMPLER_DESC>()
                    .read_unaligned()
            };
            // SAFETY: valid sampler heap slot.
            unsafe { device.CreateSampler(&desc, at) };
            Some((None, 0))
        }
        View::ConsoleSampler(words) => {
            let desc = crate::Graphics::Sampler::console(words);
            // SAFETY: valid sampler heap slot.
            unsafe { device.CreateSampler(&desc, at) };
            Some((None, 0))
        }
        View::Placed(unordered, resource, desc) => {
            if crate::Graphics::TextureEvents::takes(view) {
                return make_event(view, at).map(|(kept, _)| (kept, 0));
            }
            if let Some(view) = placed_texture_with(view, true) {
                return make(&view, at);
            }
            const BUFFER: u32 = 1;
            if resource[0] != BUFFER {
                once!(
                    dimension = resource[0],
                    "unordered texture view: of a texture the title placed, not mirrored, not made"
                );
                return None;
            }

            let (address, len) = buffer_extent(view)?;
            let words: &[u32; 10] = desc[..10].try_into().unwrap_or(&[0; 10]);
            if *unordered {
                buffer_uav(address, len, uav_desc(words), at)
            } else {
                buffer_srv(address, len, srv_desc(words), at)
            }
        }
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn make_event(
    view: &View,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> Option<(Kept, std::sync::Arc<crate::Graphics::TextureEvents::Hosted>)> {
    make_event_found(at, crate::Graphics::TextureEvents::lookup(view))
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn make_event_found(
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
    found: Result<
        (std::sync::Arc<crate::Graphics::TextureEvents::Hosted>, [u32; 10]),
        crate::Graphics::TextureEvents::Miss,
    >,
) -> Option<(Kept, std::sync::Arc<crate::Graphics::TextureEvents::Hosted>)> {
    let host = host()?;
    let Ok((hosted, words)) = found else {
        return None;
    };

    let Some(texture) = hosted.texture(crate::Graphics::TextureEvents::Maker::Slot) else {
        return None;
    };
    let mut desc = srv_desc(&words);
    if !fits(texture, Some(&mut desc.Format), false, &[])
        || !in_texture(texture, &view_words(&desc), 4, false)
    {
        return None;
    }
    // SAFETY: live texture and valid heap slot.
    unsafe {
        host.device
            .CreateShaderResourceView(texture, Some(&desc), at);
    }
    crate::Graphics::Shows::wrote(at, Some(texture), "as a view of a placed texture");
    Some((Some(texture.clone()), hosted))
}

#[inline]
pub(crate) fn placed_texture(view: &View) -> Option<View> {
    placed_texture_with(view, false)
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn placed_texture_with(
    view: &View,
    making: bool,
) -> Option<View> {
    const BUFFER: u32 = 1;
    use crate::Graphics::FormatViews::{N, add};
    let View::Placed(false, resource, desc) = view else {
        return None;
    };

    if resource[0] == BUFFER || crate::Graphics::TextureEvents::takes(view) {
        return None;
    }
    let address = u64::from(desc[10]) | (u64::from(desc[11]) << 32);
    let words: Option<[u32; 10]> = desc[..10].try_into().ok();

    let format = if desc[0] != 0 { desc[0] } else { resource[8] };
    match crate::Graphics::Resource::cast_at(address, resource, format) {
        Some(Ok((written, copy))) => {
            if making {
                add(N::Views, 1);
                copy.note_cast_view();
            }
            return Some(View::Shader(written as usize, words));
        }
        Some(Err(why)) if making => add(
            match why {
                crate::Graphics::Resource::Left::Shape => N::LeftShape,
                crate::Graphics::Resource::Left::NotCastable => N::LeftNotCastable,
            },
            1,
        ),
        _ => {}
    }
    let texture = crate::Graphics::Resource::texture_at(address, resource)?;
    Some(View::Shader(texture as usize, words))
}

pub(crate) struct TextureUse {
    pub(crate) placed: Option<View>,
    pub(crate) side: TextureSide,
}

#[derive(Default)]
pub(crate) struct TextureSide {
    pub(crate) cast: bool,
    pub(crate) copy: Option<std::sync::Arc<crate::Graphics::Resource::HostTexture>>,
    pub(crate) twin: Option<std::sync::Arc<crate::Graphics::Resource::Twin>>,
    pub(crate) alias: Option<usize>,
}

impl TextureSide {
    #[inline]
    pub(crate) fn of(view: &View, placed: bool) -> Self {
        match view {
            View::Shader(resource, _) => {
                let this = *resource as crate::Graphics::ComObjects::This;
                TextureSide {
                    cast: placed && !crate::Graphics::Resource::made_for_views(this),
                    copy: crate::Graphics::Resource::host_side(this).map(|(copy, _)| copy),
                    twin: None,
                    alias: crate::Graphics::Resource::alias_of(this).map(|source| source as usize),
                }
            }
            View::Unordered(resource, ..) => match crate::Graphics::Resource::host_side(
                *resource as crate::Graphics::ComObjects::This,
            ) {
                Some((copy, twin)) => TextureSide {
                    copy: Some(copy),
                    twin,
                    ..TextureSide::default()
                },
                None => TextureSide::default(),
            },
            _ => TextureSide::default(),
        }
    }
}

#[inline]
pub(crate) fn texture_use(view: &View) -> Option<TextureUse> {
    const BUFFER: u32 = 1;
    let placed = placed_texture(view);
    let shown = placed.as_ref().unwrap_or(view);
    let texture = match shown {
        View::Shader(r, _) | View::Unordered(r, ..) => {
            *r != 0
                && crate::Graphics::Resource::buffer_bytes(*r as crate::Graphics::ComObjects::This)
                    .is_none()
        }
        View::Placed(false, resource, _) => resource[0] != BUFFER,
        _ => false,
    };
    if !texture {
        return None;
    }
    let side = TextureSide::of(shown, placed.is_some());
    Some(TextureUse { placed, side })
}

pub(in crate::Graphics::Resources::Descriptor) fn null_for(
    view: &View,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let Some(host) = host() else { return };
    let is_buffer = |r: &usize| {
        crate::Graphics::Resource::buffer_bytes(*r as crate::Graphics::ComObjects::This).is_some()
    };

    let (buffer, dimension, uav_words): (bool, Option<u32>, Option<&[u32; 10]>) = match view {
        View::Unordered(r, _, desc) => (
            is_buffer(r) || desc.is_some_and(|d| d[1] == 1),
            desc.map(|d| d[1]),
            desc.as_ref(),
        ),
        View::Placed(true, resource, desc) => {
            (resource[0] == 1, Some(desc[1]), desc[..10].try_into().ok())
        }
        View::Shader(r, desc) if is_buffer(r) || desc.is_some_and(|d| d[1] == 1) => {
            return null_buffer_view(at);
        }
        View::Placed(false, resource, _) if resource[0] == 1 => return null_buffer_view(at),
        View::Shader(_, Some(desc)) => return null_like(desc, at),
        View::Placed(false, resource, desc) => {
            let words: &[u32; 10] = desc[..10].try_into().unwrap_or(&[0; 10]);
            if try_neutral_placed(resource, words, at) {
                return;
            }
            return null_like(words, at);
        }
        View::Constant(..) => {
            let desc = D3D12_CONSTANT_BUFFER_VIEW_DESC::default();
            // SAFETY: valid heap slot; zero location creates a null CBV.
            unsafe { host.device.CreateConstantBufferView(Some(&desc), at) };
            return crate::Graphics::Shows::wrote(at, None, "null");
        }
        _ => return null_view(at),
    };
    let desc = if buffer {
        null_buffer_uav_desc(uav_words)
    } else {
        null_uav_desc(dimension)
    };
    // SAFETY: valid heap slot; null resource is permitted with an explicit desc.
    unsafe {
        host.device.CreateUnorderedAccessView(
            None::<&ID3D12Resource>,
            None::<&ID3D12Resource>,
            Some(&desc),
            at,
        );
    }
    crate::Graphics::Shows::wrote(at, None, "null");
}

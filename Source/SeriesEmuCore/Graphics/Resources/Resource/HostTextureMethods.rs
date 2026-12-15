use super::*;

pub(crate) fn alias_of(this: This) -> Option<This> {
    use std::sync::atomic::Ordering::Relaxed;
    if this.is_null() {
        return None;
    }
    let r = resource(this);
    if !r.host.placed.load(Relaxed) || !fills(&r.desc) || !one_texture(&r.desc) {
        return None;
    }

    let targets = TARGETS_AT.lock().unwrap_or_else(|e| e.into_inner());
    let other = *targets.get(&(r.data() as u64))? as This;
    same_shape(&resource(other).desc, &r.desc).then_some(other)
}

pub(in crate::Graphics::Resources::Resource) fn one_texture(d: &ResourceDesc) -> bool {
    d.dimension != BUFFER && d.mip_levels >= 1 && d.depth_or_array_size >= 1 && d.sample_count <= 1
}

pub(in crate::Graphics::Resources::Resource) fn same_shape(written: &ResourceDesc, read: &ResourceDesc) -> bool {
    const DEPTH: u32 = 0x2;
    one_texture(written)
        && written.dimension == read.dimension
        && written.width == read.width
        && written.height == read.height
        && written.mip_levels == read.mip_levels
        && written.depth_or_array_size == read.depth_or_array_size
        && written.flags & DEPTH == 0
        && target_format(written.format) == written.format
        && element(written.format).is_some_and(|e| e.1 == 1 && Some(e) == element(read.format))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Left {
    Shape,

    NotCastable,
}

pub(crate) fn cast_at(
    address: u64,
    desc: &[u32; 14],
    format: u32,
) -> Option<Result<(This, std::sync::Arc<HostTexture>), Left>> {
    // SAFETY: 56 bytes in the description's layout.
    let read = unsafe { desc.as_ptr().cast::<ResourceDesc>().read_unaligned() };
    let written = {
        let targets = TARGETS_AT.lock().unwrap_or_else(|e| e.into_inner());
        let written = *targets.get(&address)? as This;
        let w = &resource(written).desc;
        if !crate::Graphics::FormatViews::pair(w.format, format) {
            return None;
        }
        if !fills(&read) || !one_texture(&read) || !same_shape(w, &read) {
            return Some(Err(Left::Shape));
        }
        written
    };

    match hosted(written, true) {
        Some((copy, _)) if copy.casts().contains(&format) => Some(Ok((written, copy))),
        _ => Some(Err(Left::NotCastable)),
    }
}

pub(crate) fn made_for_views(this: This) -> bool {
    !this.is_null()
        && resource(this)
            .host
            .placed
            .load(std::sync::atomic::Ordering::Relaxed)
}

pub(in crate::Graphics::Resources::Resource) fn fills(desc: &ResourceDesc) -> bool {
    const TARGET_DEPTH_UNORDERED: u32 = 0x7;
    desc.dimension != BUFFER && desc.flags & TARGET_DEPTH_UNORDERED == 0
}

pub(crate) fn title_fills(this: This) -> bool {
    !this.is_null() && fills(&resource(this).desc)
}

pub(crate) fn follow_locks(this: This) -> bool {
    !this.is_null()
        && !resource(this)
            .host
            .locked
            .swap(true, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn lock_excluded(this: This) -> Option<&'static str> {
    const DEPTH: u32 = 0x2;
    let d = &resource(this).desc;
    if d.flags & DEPTH != 0 {
        Some("depth")
    } else if d.sample_count > 1 {
        Some("multisampled")
    } else {
        None
    }
}

pub(crate) fn shape(this: This) -> String {
    let d = &resource(this).desc;
    let dimension = match d.dimension {
        2 => "1D",
        3 => "2D",
        TEXTURE_3D => "3D",
        _ => "?",
    };
    format!(
        "{dimension} {}x{}x{} levels {} format {} flags {:#x} samples {}",
        d.width, d.height, d.depth_or_array_size, d.mip_levels, d.format, d.flags, d.sample_count
    )
}

pub(crate) fn host_waits(this: This) -> bool {
    if this.is_null() {
        return false;
    }
    let r = resource(this);
    r.desc.dimension != BUFFER
        && !r.host.refused.load(std::sync::atomic::Ordering::Relaxed)
        && r.host
            .made
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none()
}

pub(in crate::Graphics::Resources::Resource) fn hosted(this: This, make: bool) -> Option<Made> {
    use std::sync::atomic::Ordering::Relaxed;
    let r = resource(this);
    if r.desc.dimension == BUFFER {
        return None;
    }
    if let Some(found) = r.host.fast.get() {
        return Some(found.clone());
    }
    if !make || r.host.refused.load(Relaxed) {
        return None;
    }
    let mut made = r.host.made.lock().unwrap_or_else(|e| e.into_inner());
    if made.is_none() {
        if r.host.refused.load(Relaxed) {
            return None;
        }
        let clear = r
            .host
            .clear
            .as_ref()
            .map_or(std::ptr::null(), |c| std::ptr::from_ref(c).cast::<c_void>());

        let layout = crate::Graphics::Barriers::made_in(r.host.layout, r.desc.flags & 6 == 6);

        let at = match r.backing {
            Backing::Address(at) if !r.host.placed.load(Relaxed) => at as usize,
            _ => 0,
        };
        let Some((texture, casts)) = host_texture(&r.desc, layout, clear, Some(&r.host.casts), at)
        else {
            r.host.refused.store(true, Relaxed);
            return None;
        };

        crate::Graphics::Host::name(&texture, || {
            format!(
                "title texture {this:p} {}x{} f{} flags {:#x}{}",
                r.desc.width,
                r.desc.height,
                r.desc.format,
                r.desc.flags,
                crate::Graphics::ComObjects::title_name(this)
                    .map(|n| format!(" \"{n}\""))
                    .unwrap_or_default()
            )
        });
        let twin = twin_texture(&r.desc, &texture);

        if r.desc.flags & 6 == 6 {
            tracing::debug!(
                resource = ?this,
                desc = ?r.desc,
                twin = twin.is_some(),
                "depth textures: one with unordered access made"
            );
        }
        let mut host = HostTexture::new(texture, layout);
        host.filled = fills(&r.desc);
        if !casts.is_empty() {
            use crate::Graphics::FormatViews::{N, add};
            add(N::Made, 1);
            add(N::Alive, 1);
            add(N::AliveBytes, host.bytes);
            host.casts = casts;
        }
        COPIES_MADE.fetch_add(1, Relaxed);
        let host = std::sync::Arc::new(host);

        if r.host.evented.load(Relaxed) || r.host.locked.load(Relaxed) {
            crate::Graphics::TextureEvents::object_made(this, &host);
        }
        let pair = (host, twin);
        let _ = r.host.fast.set(pair.clone());
        *made = Some(pair);

        crate::Graphics::Descriptor::texture_made(this as usize);
    }
    made.clone()
}

pub(crate) fn host_copy_stated(resource: This) -> bool {
    let all = textures();
    all.contains(&(resource as usize))
        && crate::Graphics::Descriptor::waits(resource as usize)
        && host_waits(resource)
        && hosted(resource, true).is_some()
}

pub(crate) static HOST_TEXTURES: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Resources::Resource) fn host_bytes(desc: windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC) -> u64 {
    let Some(host) = crate::Graphics::Host::host() else {
        return 0;
    };
    // SAFETY: a plain query on a live device.
    unsafe {
        host.device
            .GetResourceAllocationInfo(0, &[desc])
            .SizeInBytes
    }
}

impl HostTexture {
    pub(in crate::Graphics::Resources::Resource) fn new(
        texture: windows::Win32::Graphics::Direct3D12::ID3D12Resource,
        layout: u32,
    ) -> HostTexture {
        use std::sync::atomic::Ordering::Relaxed;
        // SAFETY: a plain query on a live resource.
        let desc = unsafe { texture.GetDesc() };
        let bytes = host_bytes(desc);
        HOST_TEXTURES[0].fetch_add(1, Relaxed);
        HOST_TEXTURES[1].fetch_add(bytes, Relaxed);
        HostTexture {
            layouts: std::sync::Mutex::new(Layouts {
                all: layout,
                each: Vec::new(),
            }),
            shape: shape_of(&texture, &desc),
            texture,
            bytes,
            flags: desc.Flags.0 as u32,
            filled: false,
            fed: std::sync::atomic::AtomicBool::new(false),
            casts: Box::default(),
            cast_viewed: std::sync::atomic::AtomicBool::new(false),
            rest: None,
        }
    }

    pub(in crate::Graphics::Resources::Resource) fn own(
        texture: windows::Win32::Graphics::Direct3D12::ID3D12Resource,
        rest: u32,
    ) -> HostTexture {
        let mut own = HostTexture::new(texture, crate::Graphics::Barriers::LAYOUT_COMMON);
        own.rest = Some(rest);
        own
    }

    pub(in crate::Graphics::Resources::Resource) fn at_handle(
        texture: windows::Win32::Graphics::Direct3D12::ID3D12Resource,
        rest: u32,
    ) -> HostTexture {
        use std::sync::atomic::Ordering::Relaxed;
        let mut own = HostTexture::own(texture, rest);
        HOST_TEXTURES[1].fetch_sub(own.bytes, Relaxed);
        own.bytes = 0;
        own
    }

    pub(crate) fn rest(&self) -> Option<u32> {
        self.rest
    }

    pub(crate) fn layouts(&self) -> Vec<([u32; 6], u32)> {
        let layouts = self.layouts.lock().unwrap_or_else(|e| e.into_inner());
        if layouts.each.is_empty() {
            vec![(crate::Graphics::Barriers::WHOLE, layouts.all)]
        } else {
            layouts
                .each
                .iter()
                .enumerate()
                .map(|(i, &layout)| ([i as u32, 0, 0, 0, 0, 0], layout))
                .collect()
        }
    }

    pub(crate) fn stated(&self, sub: [u32; 6], layout: u32) {
        let [mips, slices, planes] = self.shape;
        let mut layouts = self.layouts.lock().unwrap_or_else(|e| e.into_inner());
        if sub[1] == 0 && sub[0] == u32::MAX {
            layouts.all = layout;
            layouts.each.clear();
            return;
        }
        if layouts.each.is_empty() {
            if layouts.all == layout {
                return;
            }
            layouts.each = vec![layouts.all; (mips * slices * planes) as usize];
        }
        if sub[1] == 0 {
            if let Some(l) = layouts.each.get_mut(sub[0] as usize) {
                *l = layout;
            }
        } else {
            for plane in sub[4]..(sub[4] + sub[5]).min(planes) {
                for slice in sub[2]..(sub[2] + sub[3]).min(slices) {
                    for mip in sub[0]..(sub[0] + sub[1]).min(mips) {
                        layouts.each[(mip + slice * mips + plane * mips * slices) as usize] =
                            layout;
                    }
                }
            }
        }
        if layouts.each.iter().all(|&l| l == layout) {
            layouts.all = layout;
            layouts.each.clear();
        }
    }

    pub(crate) fn shape(&self) -> [u32; 3] {
        self.shape
    }

    pub(crate) fn casts(&self) -> &[u32] {
        &self.casts
    }

    pub(crate) fn note_cast_view(&self) {
        if !self
            .cast_viewed
            .swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            crate::Graphics::FormatViews::add(crate::Graphics::FormatViews::N::AliveViewed, 1);
        }
    }

    pub(crate) fn flags(&self) -> u32 {
        self.flags
    }


    pub(crate) fn fed(&self) -> bool {
        self.fed.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn feed(&self) -> bool {
        self.fed.swap(true, std::sync::atomic::Ordering::Relaxed)
    }


}

impl Drop for HostTexture {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::Relaxed;
        HOST_TEXTURES[0].fetch_sub(1, Relaxed);
        HOST_TEXTURES[1].fetch_sub(self.bytes, Relaxed);
        if !self.casts.is_empty() {
            use crate::Graphics::FormatViews::{N, sub};
            sub(N::Alive, 1);
            sub(N::AliveBytes, self.bytes);
            if self.cast_viewed.load(Relaxed) {
                sub(N::AliveViewed, 1);
            }
        }
    }
}

pub(in crate::Graphics::Resources::Resource) fn shape_of(
    texture: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    desc: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
) -> [u32; 3] {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_FEATURE_DATA_FORMAT_INFO, D3D12_FEATURE_FORMAT_INFO,
        D3D12_RESOURCE_DIMENSION_TEXTURE3D, ID3D12Device,
    };
    let mut info = D3D12_FEATURE_DATA_FORMAT_INFO {
        Format: desc.Format,
        PlaneCount: 1,
    };
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: plain queries: the texture's device, and a format's planes

    unsafe {
        if texture.GetDevice(&mut device).is_ok()
            && let Some(device) = &device
        {
            let asked = device.CheckFeatureSupport(
                D3D12_FEATURE_FORMAT_INFO,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
            );
            if asked.is_err() {
                info.PlaneCount = 1;
            }
        }
    }
    let slices = if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        1
    } else {
        u32::from(desc.DepthOrArraySize)
    };
    [
        u32::from(desc.MipLevels).max(1),
        slices.max(1),
        u32::from(info.PlaneCount).max(1),
    ]
}

pub(crate) fn host_resource<'a>(
    this: This,
) -> Option<&'a windows::Win32::Graphics::Direct3D12::ID3D12Resource> {
    if this.is_null() {
        return None;
    }
    let r = resource(this);
    if r.desc.dimension == BUFFER {
        return None;
    }
    if let Some((host, _)) = r.host.fast.get() {
        // SAFETY: `r.host.fast` holds `HostTexture` for the lifetime of `Resource` (`this`).
        return Some(unsafe { &*std::ptr::from_ref(&host.texture) });
    }
    let (host, _) = hosted(this, true)?;
    // SAFETY: the resource holds the host copy until the title releases it.
    Some(unsafe { &*std::ptr::from_ref(&host.texture) })
}

pub(crate) fn host_copy(this: This) -> Option<std::sync::Arc<HostTexture>> {
    if this.is_null() {
        return None;
    }
    hosted(this, true).map(|made| made.0)
}

pub(crate) fn host_side(this: This) -> Option<Made> {
    if this.is_null() {
        return None;
    }
    hosted(this, true)
}

pub(crate) fn host_wrote(this: This) -> bool {
    !this.is_null()
        && resource(this)
            .host
            .host_written
            .load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn note_host_written(this: This) -> bool {
    !this.is_null()
        && !resource(this)
            .host
            .host_written
            .swap(true, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn host_copy_made(this: This) -> Option<std::sync::Arc<HostTexture>> {
    if this.is_null() {
        return None;
    }
    hosted(this, false).map(|made| made.0)
}

pub(crate) fn is_resource(this: This) -> bool {
    // SAFETY: the caller's pointer is an object of ours or null.
    !this.is_null() && unsafe { (*this).table() } == RESOURCE_FUNCTIONS.0.as_ptr()
}

pub(in crate::Graphics::Resources::Resource) fn host_desc(desc: &ResourceDesc) -> ResourceDesc {
    const PC_FLAGS: u32 = 0xf;
    let mut d = *desc;
    d.layout = 0;
    d.alignment = 0;
    d.flags &= PC_FLAGS;

    const DEPTH: u32 = 2;
    const UNORDERED: u32 = 4;
    if d.flags & DEPTH != 0 {
        d.flags &= !UNORDERED;
    }
    d.format = pc_format(d.format);
    const TARGET: u32 = 1;
    if d.flags & (TARGET | UNORDERED) != 0 {
        d.format = target_format(d.format);
    }
    const DENY_SHADER_RESOURCE: u32 = 8;
    if d.flags & DENY_SHADER_RESOURCE == 0
        && let Some(&(_, typeless)) = DEPTH_FORMATS.iter().find(|&&(f, _)| f == d.format)
    {
        d.format = typeless;
    }

    if d.flags & UNORDERED != 0 && SRGB.iter().any(|&(srgb, _)| srgb == d.format) {
        d.format = family(d.format);
    }
    d
}

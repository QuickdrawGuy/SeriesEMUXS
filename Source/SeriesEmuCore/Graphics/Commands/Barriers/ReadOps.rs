use super::*;

pub(crate) const SYNC_NONE: u32 = 0;

pub(crate) const SYNC_ALL: u32 = 0x1;

pub(in crate::Graphics::Commands::Barriers) const SYNC_DEPTH_STENCIL: u32 = 0x20;

pub(in crate::Graphics::Commands::Barriers) const SYNC_COMPUTE_SHADING: u32 = 0x80;

pub(crate) const SYNC_COPY: u32 = 0x200;

pub(crate) const SYNC_EXECUTE_INDIRECT: u32 = 0x800;

pub(crate) const SYNC_ALL_SHADING: u32 = 0x1000;

pub(crate) const ACCESS_COMMON: u32 = 0;

pub(crate) const ACCESS_UNORDERED_ACCESS: u32 = 0x10;

pub(in crate::Graphics::Commands::Barriers) const ACCESS_DEPTH_STENCIL_WRITE: u32 = 0x20;

pub(crate) const ACCESS_SHADER_RESOURCE: u32 = 0x80;

pub(crate) const ACCESS_INDIRECT_ARGUMENT: u32 = 0x200;

pub(crate) const ACCESS_COPY_DEST: u32 = 0x400;

pub(crate) const ACCESS_COPY_SOURCE: u32 = 0x800;

pub(in crate::Graphics::Commands::Barriers) const ACCESS_NO_ACCESS: u32 = 0x8000_0000;

pub(crate) const LAYOUT_UNDEFINED: u32 = u32::MAX;

pub(crate) const LAYOUT_COMMON: u32 = 0;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_GENERIC_READ: u32 = 1;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_RENDER_TARGET: u32 = 2;

pub(crate) const LAYOUT_UNORDERED_ACCESS: u32 = 3;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_DEPTH_STENCIL_WRITE: u32 = 4;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_DEPTH_STENCIL_READ: u32 = 5;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_SHADER_RESOURCE: u32 = 6;

pub(crate) const LAYOUT_COPY_SOURCE: u32 = 7;

pub(crate) const LAYOUT_COPY_DEST: u32 = 8;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_RESOLVE_SOURCE: u32 = 9;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_RESOLVE_DEST: u32 = 10;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_SHADING_RATE_SOURCE: u32 = 11;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_DIRECT_COMMON: u32 = 18;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_DIRECT_GENERIC_READ: u32 = 19;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_DIRECT_UNORDERED_ACCESS: u32 = 20;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_DIRECT_SHADER_RESOURCE: u32 = 21;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_COMPUTE_COMMON: u32 = 24;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_COMPUTE_GENERIC_READ: u32 = 25;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_COMPUTE_UNORDERED_ACCESS: u32 = 26;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_COMPUTE_SHADER_RESOURCE: u32 = 27;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_COMPUTE_COPY_SOURCE: u32 = 28;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_COMPUTE_COPY_DEST: u32 = 29;

pub(in crate::Graphics::Commands::Barriers) const LAYOUT_DISPLAYED: u32 = 31;

pub(in crate::Graphics::Commands::Barriers) const SYNC_IMAGE: u32 =
    0x1 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x200 | 0x400 | 0x800 | 0x1000;

pub(in crate::Graphics::Commands::Barriers) const ACCESS_IMAGE: u32 = 0x1
    | 0x2
    | 0x4
    | 0x8
    | 0x10
    | 0x20
    | 0x40
    | 0x80
    | 0x200
    | 0x400
    | 0x800
    | 0x1000
    | 0x2000
    | 0x10000;

pub(in crate::Graphics::Commands::Barriers) const LAYOUTS: [u32; 5] = [
    0x80 | 0x400 | 0x800 | 0x10,
    0x80 | 0x800 | 0x40 | 0x2000 | 0x10000,
    0x8,
    0x20 | 0x40,
    0x1000,
];

pub(in crate::Graphics::Commands::Barriers) const MOST_GROUPS: u32 = 256;

pub(in crate::Graphics::Commands::Barriers) const MOST_RECORDS: u32 = 1024;

pub(in crate::Graphics::Commands::Barriers) const GROUP_TEXTURE: u32 = 1;

pub(in crate::Graphics::Commands::Barriers) const GROUP_BUFFER: u32 = 2;

#[repr(C)]
pub(in crate::Graphics::Commands::Barriers) struct Group {
    pub(in crate::Graphics::Commands::Barriers) kind: u32,
    pub(in crate::Graphics::Commands::Barriers) count: u32,
    pub(in crate::Graphics::Commands::Barriers) records: *const u8,
}

#[repr(C)]
pub(in crate::Graphics::Commands::Barriers) struct BufferRecord {
    pub(in crate::Graphics::Commands::Barriers) sync: [u32; 2],
    pub(in crate::Graphics::Commands::Barriers) access: [u32; 2],
    pub(in crate::Graphics::Commands::Barriers) resource: usize,
    pub(in crate::Graphics::Commands::Barriers) offset: u64,
    pub(in crate::Graphics::Commands::Barriers) size: u64,
}

#[repr(C)]
pub(in crate::Graphics::Commands::Barriers) struct TextureRecord {
    pub(in crate::Graphics::Commands::Barriers) sync: [u32; 2],
    pub(in crate::Graphics::Commands::Barriers) access: [u32; 2],
    pub(in crate::Graphics::Commands::Barriers) layout: [u32; 2],
    pub(in crate::Graphics::Commands::Barriers) resource: usize,
    pub(in crate::Graphics::Commands::Barriers) sub: [u32; 6],
    pub(in crate::Graphics::Commands::Barriers) flags: u32,
    pub(in crate::Graphics::Commands::Barriers) _pad: u32,
}

pub(in crate::Graphics::Commands::Barriers) const ALL_SUBRESOURCES: u32 = u32::MAX;

const _: () = assert!(size_of::<Group>() == 16);

const _: () = assert!(size_of::<BufferRecord>() == 40);

const _: () = assert!(size_of::<TextureRecord>() == 64);

const _: () = assert!(size_of::<Global>() == size_of::<D3D12_GLOBAL_BARRIER>());

const _: () = assert!(size_of::<Texture>() == size_of::<D3D12_TEXTURE_BARRIER>());

const _: () = assert!(size_of::<Texture>() == size_of::<TextureRecord>());

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Texture {
    pub(crate) sync: [u32; 2],
    pub(crate) access: [u32; 2],
    pub(crate) layout: [u32; 2],
    pub(in crate::Graphics::Commands::Barriers) resource: *mut core::ffi::c_void,
    pub(crate) sub: [u32; 6],
    pub(in crate::Graphics::Commands::Barriers) flags: u32,
}

pub(crate) const WHOLE: [u32; 6] = [ALL_SUBRESOURCES, 0, 0, 0, 0, 0];

pub(in crate::Graphics::Commands::Barriers) fn written_layout(layout: u32) -> bool {
    matches!(layout, 2 | 3 | 4 | 8 | 10 | 20 | 23 | 26 | 29)
}

pub(in crate::Graphics::Commands::Barriers) fn side(layout: u32, access: u32, sync: u32, depth_unordered: bool) -> (u32, u32, u32) {
    let with_copy = |sync: u32| {
        if sync & SYNC_ALL != 0 || sync == SYNC_NONE {
            sync
        } else {
            sync | SYNC_COPY
        }
    };
    match layout {
        LAYOUT_DISPLAYED => (LAYOUT_COMMON, ACCESS_COMMON, SYNC_ALL),
        LAYOUT_COMPUTE_COMMON => (LAYOUT_DIRECT_COMMON, access, sync),
        LAYOUT_UNORDERED_ACCESS
        | LAYOUT_DIRECT_UNORDERED_ACCESS
        | LAYOUT_COMPUTE_UNORDERED_ACCESS
            if depth_unordered =>
        {
            if sync == SYNC_NONE || access == ACCESS_NO_ACCESS {
                (LAYOUT_COMMON, ACCESS_NO_ACCESS, SYNC_NONE)
            } else {
                (LAYOUT_COMMON, ACCESS_COMMON, with_copy(sync))
            }
        }
        LAYOUT_COMPUTE_UNORDERED_ACCESS => (LAYOUT_UNORDERED_ACCESS, access, sync),
        LAYOUT_COMPUTE_COPY_SOURCE => (LAYOUT_COPY_SOURCE, access, sync),
        LAYOUT_COMPUTE_COPY_DEST => (LAYOUT_COPY_DEST, access, sync),
        LAYOUT_SHADER_RESOURCE
        | LAYOUT_DIRECT_SHADER_RESOURCE
        | LAYOUT_GENERIC_READ
        | LAYOUT_DIRECT_GENERIC_READ
        | LAYOUT_COMPUTE_SHADER_RESOURCE
        | LAYOUT_COMPUTE_GENERIC_READ => {
            let layout = match layout {
                LAYOUT_SHADER_RESOURCE
                | LAYOUT_COMPUTE_SHADER_RESOURCE
                | LAYOUT_COMPUTE_GENERIC_READ => LAYOUT_GENERIC_READ,
                LAYOUT_DIRECT_SHADER_RESOURCE => LAYOUT_DIRECT_GENERIC_READ,
                _ => layout,
            };
            if sync != SYNC_NONE
                && access != ACCESS_NO_ACCESS
                && access & ACCESS_SHADER_RESOURCE != 0
            {
                (layout, access | ACCESS_COPY_SOURCE, with_copy(sync))
            } else {
                (layout, access, sync)
            }
        }
        _ => (layout, access, sync),
    }
}

pub(crate) fn made_in(layout: u32, depth_unordered: bool) -> u32 {
    match side(layout, ACCESS_COMMON, SYNC_ALL, depth_unordered).0 {
        LAYOUT_UNDEFINED => LAYOUT_COMMON,
        layout => layout,
    }
}

pub(crate) fn state_layout(state: u32) -> u32 {
    match crate::Graphics::Host::texture_state(state) {
        0 => LAYOUT_COMMON,
        0x4 => LAYOUT_RENDER_TARGET,
        0x8 => LAYOUT_UNORDERED_ACCESS,
        0x10 => LAYOUT_DEPTH_STENCIL_WRITE,
        0x20 => LAYOUT_DEPTH_STENCIL_READ,
        0x40 | 0x80 | 0xc0 => LAYOUT_SHADER_RESOURCE,
        0x400 => LAYOUT_COPY_DEST,
        0x800 => LAYOUT_COPY_SOURCE,
        0x1000 => LAYOUT_RESOLVE_DEST,
        0x2000 => LAYOUT_RESOLVE_SOURCE,
        0x100_0000 => LAYOUT_SHADING_RATE_SOURCE,

        state if state & 0x20 != 0 => LAYOUT_DIRECT_GENERIC_READ,
        _ => LAYOUT_GENERIC_READ,
    }
}

pub(in crate::Graphics::Commands::Barriers) fn holds(layout: u32, access: u32) -> bool {
    match access {
        ACCESS_SHADER_RESOURCE => matches!(layout, 0 | 1 | 6 | 18 | 19 | 21 | 24 | 25 | 27),
        ACCESS_COPY_SOURCE => matches!(layout, 0 | 1 | 7 | 18 | 19 | 22 | 24 | 25 | 28),
        ACCESS_COPY_DEST => matches!(layout, 0 | 8 | 18 | 23 | 24 | 29),
        _ => false,
    }
}

pub(crate) fn bracket(
    texture: &crate::Graphics::Resource::HostTexture,
    access: u32,
) -> (Vec<Texture>, Vec<Texture>) {
    let mut there = Vec::new();
    let mut back = Vec::new();
    for (sub, layout) in texture.layouts() {
        if holds(layout, access) {
            continue;
        }
        let [to, from] = around(&texture.texture, sub, layout, access);
        there.push(to);
        back.push(from);
    }
    (there, back)
}

pub(crate) fn around(
    texture: &ID3D12Resource,
    sub: [u32; 6],
    layout: u32,
    access: u32,
) -> [Texture; 2] {
    use windows::core::Interface;
    let (to, used) = match access {
        ACCESS_COPY_DEST => (LAYOUT_COPY_DEST, SYNC_COPY),
        ACCESS_SHADER_RESOURCE => (LAYOUT_SHADER_RESOURCE, SYNC_ALL_SHADING),
        _ => (LAYOUT_COPY_SOURCE, SYNC_COPY),
    };
    let resource = texture.as_raw();

    let held = if layout == LAYOUT_UNDEFINED {
        ACCESS_NO_ACCESS
    } else {
        ACCESS_COMMON
    };
    /*Never use SYNC_NONE on either side so resources accessed earlier or later in the same ExecuteCommandLists stay synchronized (fixes D3D12 ERROR ID=1417).*/
    let back_layout = if layout == LAYOUT_UNDEFINED {
        LAYOUT_COMMON
    } else {
        layout
    };
    [
        Texture {
            sync: [SYNC_ALL, used],
            access: [held, access],
            layout: [layout, to],
            resource,
            sub,
            flags: 0,
        },
        Texture {
            sync: [used, SYNC_ALL],
            access: [access, ACCESS_COMMON],
            layout: [to, back_layout],
            resource,
            sub,
            flags: 0,
        },
    ]
}

pub(crate) fn record_textures(list: &ID3D12GraphicsCommandList, barriers: &[Texture]) {
    if barriers.is_empty() {
        return;
    }
    match list.cast::<ID3D12GraphicsCommandList7>() {
        Ok(list7) => record(&list7, &[], barriers),
        Err(e) => crate::Graphics::Host::fail(format_args!(
            "a host list is no ID3D12GraphicsCommandList7 ({e})"
        )),
    }
}

pub(crate) fn depth_written(texture: &crate::Graphics::Resource::HostTexture) -> [Texture; 2] {
    use windows::core::Interface;
    let resource = texture.texture.as_raw();
    let (common, write) = (LAYOUT_COMMON, LAYOUT_DEPTH_STENCIL_WRITE);
    [
        Texture {
            sync: [SYNC_ALL, SYNC_DEPTH_STENCIL],
            access: [ACCESS_COMMON, ACCESS_DEPTH_STENCIL_WRITE],
            layout: [common, write],
            resource,
            sub: WHOLE,
            flags: 0,
        },
        Texture {
            sync: [SYNC_DEPTH_STENCIL, SYNC_ALL],
            access: [ACCESS_DEPTH_STENCIL_WRITE, ACCESS_COMMON],
            layout: [write, common],
            resource,
            sub: WHOLE,
            flags: 0,
        },
    ]
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Global {
    pub(crate) sync: [u32; 2],
    pub(crate) access: [u32; 2],
}

pub(crate) const FULL: Global = Global {
    sync: [SYNC_ALL, SYNC_ALL],
    access: [ACCESS_COMMON, ACCESS_COMMON],
};

impl Global {
    pub(crate) fn orders_indirect(&self) -> bool {
        self.sync[1] & (SYNC_ALL | SYNC_EXECUTE_INDIRECT) != 0
            && (self.access[1] == ACCESS_COMMON || self.access[1] & ACCESS_INDIRECT_ARGUMENT != 0)
    }

    pub(in crate::Graphics::Commands::Barriers) fn global_takes(&self) -> bool {
        let [before, after] = self.access;
        if before == ACCESS_NO_ACCESS || after == ACCESS_NO_ACCESS {
            return false;
        }
        if before == ACCESS_COMMON {
            return after == ACCESS_COMMON;
        }
        let all_textures = LAYOUTS.iter().fold(0, |all, l| all | l);
        if after == ACCESS_COMMON {
            return (before & all_textures) & !LAYOUTS[0] == 0;
        }
        let textures = (before | after) & all_textures;
        LAYOUTS.iter().any(|layout| textures & !layout == 0)
    }

    pub(in crate::Graphics::Commands::Barriers) fn known(&self) -> bool {
        let access = |a: u32| a == ACCESS_NO_ACCESS || a & !ACCESS_IMAGE == 0;
        self.sync.iter().all(|&s| s & !SYNC_IMAGE == 0) && self.access.iter().all(|&a| access(a))
    }

}

#[derive(Default)]
pub(crate) struct Read {
    pub(crate) kept: Vec<Global>,

    pub(crate) dropped: [u32; 2],

    pub(crate) orders_indirect: bool,

    pub(in crate::Graphics::Commands::Barriers) widened: u32,

    pub(in crate::Graphics::Commands::Barriers) any_access: u32,

    pub(in crate::Graphics::Commands::Barriers) textures: Vec<Texture>,
    pub(in crate::Graphics::Commands::Barriers) copies: Vec<std::sync::Arc<crate::Graphics::Resource::HostTexture>>,

    pub(in crate::Graphics::Commands::Barriers) says: Vec<(usize, bool)>,

    pub(in crate::Graphics::Commands::Barriers) twins: Vec<(
        bool,
        usize,
        std::sync::Arc<crate::Graphics::Resource::Twin>,
        [u32; 6],
    )>,

    pub(in crate::Graphics::Commands::Barriers) refused: u32,

}

pub(crate) fn read(count: u32, groups: *const u8, read: &mut Read) {
    read.kept.clear();
    read.dropped = [0; 2];
    read.orders_indirect = false;
    read.widened = 0;
    read.any_access = 0;
    read.textures.clear();
    read.copies.clear();
    read.says.clear();
    read.twins.clear();
    read.refused = 0;
    if groups.is_null() || count > MOST_GROUPS {
        read.keep(FULL);
    } else {
        // SAFETY: the title passes `count` groups.
        let groups = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
        for group in groups {
            if group.records.is_null() || group.count == 0 || group.count > MOST_RECORDS {
                read.keep(FULL);
                continue;
            }
            match group.kind {
                GROUP_BUFFER => {
                    // SAFETY: the group holds `count` buffer barriers.
                    let records = unsafe {
                        std::slice::from_raw_parts(
                            group.records.cast::<BufferRecord>(),
                            group.count as usize,
                        )
                    };
                    for r in records {
                        let g = Global {
                            sync: r.sync,
                            access: r.access,
                        };
                        read.take(g);
                    }
                }
                GROUP_TEXTURE => {
                    // SAFETY: the group holds `count` texture barriers.
                    let records = unsafe {
                        std::slice::from_raw_parts(
                            group.records.cast::<TextureRecord>(),
                            group.count as usize,
                        )
                    };
                    for r in records {
                        read.texture(r);
                    }
                }
                _ => {
                    read.keep(FULL);
                }
            }
        }
    }
}

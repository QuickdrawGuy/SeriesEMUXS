use super::*;

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn null_buffer_uav_desc(
    words: Option<&[u32; 10]>,
) -> D3D12_UNORDERED_ACCESS_VIEW_DESC {
    let typed = words.is_some_and(|w| {
        let d = uav_desc(w);
        if d.ViewDimension != D3D12_UAV_DIMENSION_BUFFER {
            return false;
        }
        // SAFETY: `ViewDimension` verified as `D3D12_UAV_DIMENSION_BUFFER`.
        let b = unsafe { d.Anonymous.Buffer };
        let raw = (b.Flags.0 & D3D12_BUFFER_UAV_FLAG_RAW.0) != 0;
        !raw && b.StructureByteStride == 0
            && d.Format != DXGI_FORMAT_UNKNOWN
            && d.Format != DXGI_FORMAT_R32_TYPELESS
    });
    if typed {
        D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_UINT,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            ..Default::default()
        }
    } else {
        D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV {
                    NumElements: 1,
                    Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                    ..Default::default()
                },
            },
        }
    }
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn null_uav_desc(
    dimension: Option<u32>,
) -> D3D12_UNORDERED_ACCESS_VIEW_DESC {
    let mut desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT_R32_UINT,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        ..Default::default()
    };
    match dimension.map(|d| D3D12_UAV_DIMENSION(d as i32)) {
        Some(D3D12_UAV_DIMENSION_TEXTURE1D) => {
            desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE1D;
        }
        Some(D3D12_UAV_DIMENSION_TEXTURE1DARRAY) => {
            desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE1DARRAY;
            desc.Anonymous.Texture1DArray = D3D12_TEX1D_ARRAY_UAV {
                ArraySize: 1,
                ..Default::default()
            };
        }
        Some(D3D12_UAV_DIMENSION_TEXTURE2DARRAY) => {
            desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2DARRAY;
            desc.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_UAV {
                ArraySize: 1,
                ..Default::default()
            };
        }
        Some(D3D12_UAV_DIMENSION_TEXTURE3D) => {
            desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE3D;
            desc.Anonymous.Texture3D = D3D12_TEX3D_UAV {
                WSize: u32::MAX,
                ..Default::default()
            };
        }
        _ => {}
    }
    desc
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn null_buffer_view(
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let Some(host) = host() else { return };
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV {
                NumElements: 1,
                Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                ..Default::default()
            },
        },
    };
    // SAFETY: valid descriptor slot; null resource is permitted with an explicit desc.
    unsafe {
        host.device
            .CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at);
    }
    crate::Graphics::Shows::wrote(at, None, "null");
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::Graphics::Resources::Descriptor::Host) enum Neutral {
    Flat = 0,
    Line = 1,
    Volume = 2,
    Cube = 3,
}

pub(in crate::Graphics::Resources::Descriptor::Host) struct NeutralTexture(
    pub(in crate::Graphics::Resources::Descriptor::Host) ID3D12Resource,
);

// SAFETY: D3D12 resources are free-threaded and immutable after initial upload.
unsafe impl Send for NeutralTexture {}
// SAFETY: as above.
unsafe impl Sync for NeutralTexture {}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn neutral_format_ok(fmt: u32) -> bool {
    matches!(
        fmt,
        2 | 6
            | 10
            | 11
            | 13
            | 16
            | 24
            | 26
            | 28
            | 29
            | 31
            | 34
            | 35
            | 37
            | 41
            | 49
            | 51
            | 54
            | 56
            | 58
            | 61
            | 63
            | 66
            | 67
            | 71
            | 72
            | 74
            | 75
            | 77
            | 78
            | 80
            | 81
            | 83
            | 84
            | 85
            | 86
            | 87
            | 88
            | 89
            | 91
            | 93
            | 95
            | 96
            | 98
            | 99
            | 115
    )
}

pub(in crate::Graphics::Resources::Descriptor::Host) const ALL_NEUTRALS: [Neutral; 4] =
    [Neutral::Flat, Neutral::Line, Neutral::Volume, Neutral::Cube];

pub(in crate::Graphics::Resources::Descriptor::Host) static NEUTRALS: std::sync::OnceLock<
    [Option<NeutralTexture>; 4],
> = std::sync::OnceLock::new();

pub(crate) fn prewarm_neutral_stand_ins(device: &ID3D12Device) {
    let _ = NEUTRALS.get_or_init(|| make_all_neutrals(device));
}

#[cold]
#[inline(never)]
fn init_neutrals_from_host() -> [Option<NeutralTexture>; 4] {
    let Some(host) = host() else {
        return [const { None }; 4];
    };
    make_all_neutrals(&host.device)
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn neutral_of(
    kind: Neutral,
) -> Option<&'static ID3D12Resource> {
    NEUTRALS.get_or_init(init_neutrals_from_host)[kind as usize]
        .as_ref()
        .map(|t| &t.0)
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn make_all_neutrals(
    device: &ID3D12Device,
) -> [Option<NeutralTexture>; 4] {
    make_all_neutrals_inner(device).unwrap_or([const { None }; 4])
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn make_all_neutrals_inner(
    device: &ID3D12Device,
) -> Option<[Option<NeutralTexture>; 4]> {
    use windows::core::Interface;

    // SAFETY: D3D12 resource creation, mapping, single-batch upload, and fence wait.
    unsafe {
        let mut upload: Option<ID3D12Resource> = None;
        device
            .CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_UPLOAD,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: 256,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: DXGI_FORMAT_UNKNOWN,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
                &mut upload,
            )
            .ok()?;
        let upload = upload?;
        let mut mapped: *mut std::ffi::c_void = std::ptr::null_mut();
        upload.Map(0, None, Some(&mut mapped)).ok()?;
        let pixels = std::slice::from_raw_parts_mut(mapped.cast::<[u8; 4]>(), 64);
        pixels.fill([0x80, 0x80, 0x80, 0xFF]);
        upload.Unmap(0, None);

        let queue: ID3D12CommandQueue = device
            .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COPY,
                ..Default::default()
            })
            .ok()?;
        let allocator: ID3D12CommandAllocator = device
            .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY)
            .ok()?;
        let list: ID3D12GraphicsCommandList = device
            .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None)
            .ok()?;
        let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                Width: 1,
                Height: 1,
                Depth: 1,
                RowPitch: 256,
            },
        };
        let source = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&upload),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: footprint,
            },
        };

        let mut created: [Option<NeutralTexture>; 4] = [const { None }; 4];
        for kind in ALL_NEUTRALS {
            let (dimension, depth_or_array) = match kind {
                Neutral::Flat => (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 1u16),
                Neutral::Line => (D3D12_RESOURCE_DIMENSION_TEXTURE1D, 1),
                Neutral::Volume => (D3D12_RESOURCE_DIMENSION_TEXTURE3D, 1),
                Neutral::Cube => (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 6),
            };
            let mut made: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES {
                        Type: D3D12_HEAP_TYPE_DEFAULT,
                        ..Default::default()
                    },
                    D3D12_HEAP_FLAG_NONE,
                    &D3D12_RESOURCE_DESC {
                        Dimension: dimension,
                        Width: 1,
                        Height: 1,
                        DepthOrArraySize: depth_or_array,
                        MipLevels: 1,
                        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        ..Default::default()
                    },
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut made,
                )
                .ok()?;
            let made = made?;
            crate::Graphics::Host::name(&made, || format!("neutral stand-in {kind:?}"));
            let subresources = if dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
                1
            } else {
                u32::from(depth_or_array)
            };
            for sub in 0..subresources {
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&made),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        SubresourceIndex: sub,
                    },
                };
                list.CopyTextureRegion(&to, 0, 0, 0, &source, None);
            }
            created[kind as usize] = Some(NeutralTexture(made));
        }

        list.Close().ok()?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
        let cmd: ID3D12CommandList = list.cast().ok()?;
        queue.ExecuteCommandLists(&[Some(cmd)]);
        queue.Signal(&fence, 1).ok()?;
        if fence.GetCompletedValue() < 1 {
            fence
                .SetEventOnCompletion(1, windows::Win32::Foundation::HANDLE::default())
                .ok()?;
        }
        tracing::info!(
            "textures: neutral 0.5-grey stand-ins prewarmed for Flat/Line/Volume/Cube placed SRVs"
        );
        Some(created)
    }
}

pub(in crate::Graphics::Resources::Descriptor::Host) fn try_neutral_placed(
    resource: &[u32; 14],
    words: &[u32; 10],
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) -> bool {
    const BUFFER: u32 = 1;
    const TEXTURE1D: u32 = 2;
    const TEXTURE1D_ARRAY: u32 = 3;
    const TEXTURE2D: u32 = 4;
    const TEXTURE2D_ARRAY: u32 = 5;
    const TEXTURE3D: u32 = 8;
    const TEXTURECUBE: u32 = 9;
    const TEXTURECUBE_ARRAY: u32 = 10;

    if resource[0] == BUFFER {
        return false;
    }
    let raw_fmt = if words[0] != 0 { words[0] } else { resource[8] };
    if !neutral_format_ok(crate::Graphics::Resource::pc_format(raw_fmt)) {
        return false;
    }
    let srv = |dimension, anonymous| D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        ViewDimension: dimension,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: anonymous,
    };
    let (kind, desc) = match words[1] {
        TEXTURE1D => (
            Neutral::Line,
            srv(
                D3D12_SRV_DIMENSION_TEXTURE1D,
                D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture1D: D3D12_TEX1D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            ),
        ),
        TEXTURE1D_ARRAY => (
            Neutral::Line,
            srv(
                D3D12_SRV_DIMENSION_TEXTURE1DARRAY,
                D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture1DArray: D3D12_TEX1D_ARRAY_SRV {
                        MipLevels: 1,
                        ArraySize: 1,
                        ..Default::default()
                    },
                },
            ),
        ),
        TEXTURE2D => (
            Neutral::Flat,
            srv(
                D3D12_SRV_DIMENSION_TEXTURE2D,
                D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            ),
        ),
        TEXTURE2D_ARRAY => (
            Neutral::Flat,
            srv(
                D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
                D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2DArray: D3D12_TEX2D_ARRAY_SRV {
                        MipLevels: 1,
                        ArraySize: 1,
                        ..Default::default()
                    },
                },
            ),
        ),
        TEXTURE3D => (
            Neutral::Volume,
            srv(
                D3D12_SRV_DIMENSION_TEXTURE3D,
                D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture3D: D3D12_TEX3D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            ),
        ),
        TEXTURECUBE | TEXTURECUBE_ARRAY => (
            Neutral::Cube,
            srv(
                D3D12_SRV_DIMENSION_TEXTURECUBEARRAY,
                D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    TextureCubeArray: D3D12_TEXCUBE_ARRAY_SRV {
                        MipLevels: 1,
                        NumCubes: 1,
                        ..Default::default()
                    },
                },
            ),
        ),
        _ => return false,
    };
    let (Some(texture), Some(host)) = (neutral_of(kind), host()) else {
        return false;
    };
    // SAFETY: valid heap slot and immutable process-lifetime stand-in texture.
    unsafe {
        host.device
            .CreateShaderResourceView(texture, Some(&desc), at);
    }
    crate::Graphics::Shows::wrote(at, Some(texture), "neutral stand-in");
    true
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor::Host) fn null_like(
    words: &[u32; 10],
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    if !(2..=10).contains(&words[1]) {
        return null_view(at);
    }
    let Some(host) = host() else { return };

    let mut w = [0u32; 10];
    w[1] = words[1];
    match words[1] {
        6 => {}
        7 => w[5] = 1,
        3 | 5 | 10 => (w[5], w[7]) = (1, 1),
        _ => w[5] = 1,
    }
    let mut desc = srv_desc(&w);
    desc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    desc.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
    // SAFETY: valid heap slot; null resource is permitted with an explicit desc.
    unsafe {
        host.device
            .CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at);
    }
    crate::Graphics::Shows::wrote(at, None, "null");
}

#[inline]
pub(in crate::Graphics::Resources::Descriptor) fn null_view(at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let Some(host) = host() else { return };
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    // SAFETY: valid heap slot; null resource is permitted with an explicit desc.
    unsafe {
        host.device
            .CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at);
    }
    crate::Graphics::Shows::wrote(at, None, "null");
}

#[allow(clippy::too_many_arguments)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn release_dynamic_range<T>(
    next: &Mutex<(u32, Slots)>,
    free: &std::sync::atomic::AtomicU32,
    too_long: &std::sync::atomic::AtomicU32,
    dynamic_base: u32,
    dynamic: u32,
    kept: &[Mutex<Option<T>>],
    first: u32,
    n: u32,
) -> Vec<T> {
    use std::sync::atomic::Ordering::Relaxed;

    let Some(at) = first.checked_sub(dynamic_base) else {
        return Vec::new();
    };
    let start = at as usize;
    let end = at.saturating_add(n).min(dynamic) as usize;
    if start >= end {
        return Vec::new();
    }
    let mut retired = Vec::new();
    let mut guard = next.lock().unwrap_or_else(|e| e.into_inner());
    let slots = &mut guard.1;
    let end = end.min(slots.len());
    let mut given = 0u32;
    for pos in start..end {
        if !slots.get(pos) {
            continue;
        }
        if let Some(slot) = kept.get(dynamic_base as usize + pos)
            && let Some(old) = slot.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            retired.push(old);
        }
        slots.set(pos, false);
        given += 1;
    }
    if given > 0 {
        free.fetch_add(given, Relaxed);
        if too_long.load(Relaxed) != u32::MAX {
            too_long.store(u32::MAX, Relaxed);
        }
    }
    retired
}

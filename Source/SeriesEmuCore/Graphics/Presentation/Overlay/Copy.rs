use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::{SHOWN, Texel, encode, next_picture, squeeze, squeeze_of};

const BLIT_HLSL: &str = r#"
#define RS "DescriptorTable(SRV(t0, numDescriptors=1), visibility=SHADER_VISIBILITY_PIXEL), RootConstants(num32BitConstants=2, b0, visibility=SHADER_VISIBILITY_PIXEL)"
Texture2D<float4> hud : register(t0);
cbuffer Params : register(b0) { float2 origin; };
struct V { float4 pos : SV_Position; };
[RootSignature(RS)]
V vs(uint id : SV_VertexID) {
    V v;
    float2 uv = float2((id << 1) & 2, id & 2);
    v.pos = float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return v;
}
[RootSignature(RS)]
float4 ps(V v) : SV_Target {
    int2 p = int2(v.pos.xy - origin);
    return hud.Load(int3(p, 0));
}
"#;

const BLIT_SLOTS: u32 = 4;

struct Blitter {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    step: u32,
    slot: u32,
    format: DXGI_FORMAT,
    tex: Option<(ID3D12Resource, u32, u32, bool)>,
}

// SAFETY: D3D12 interfaces are free-threaded; mutated only under DRAWN's lock.
unsafe impl Send for Blitter {}

impl Blitter {
    fn new(host: &crate::Graphics::Host::Host, format: DXGI_FORMAT) -> windows::core::Result<Self> {
        use windows::core::s;
        let vs = crate::Graphics::Host::compile(BLIT_HLSL, s!("vs"), s!("vs_5_1"))?;
        let ps = crate::Graphics::Host::compile(BLIT_HLSL, s!("ps"), s!("ps_5_1"))?;
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
            pShaderBytecode: bytes.as_ptr().cast(),
            BytecodeLength: bytes.len(),
        };
        // SAFETY: live D3D12 device and valid compiled shader blobs.
        unsafe {
            let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &ps)?;
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                VS: code(&vs),
                PS: code(&ps),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                ..Default::default()
            };
            desc.RTVFormats[0] = format;
            let rt = &mut desc.BlendState.RenderTarget[0];
            rt.BlendEnable = true.into();
            rt.SrcBlend = D3D12_BLEND_SRC_ALPHA;
            rt.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
            rt.BlendOp = D3D12_BLEND_OP_ADD;
            rt.SrcBlendAlpha = D3D12_BLEND_ONE;
            rt.DestBlendAlpha = D3D12_BLEND_INV_SRC_ALPHA;
            rt.BlendOpAlpha = D3D12_BLEND_OP_ADD;
            rt.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let pso: ID3D12PipelineState = host.device.CreateGraphicsPipelineState(&desc)?;

            let heap: ID3D12DescriptorHeap =
                host.device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: BLIT_SLOTS,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })?;
            let step = host
                .device
                .GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            Ok(Self {
                root,
                pso,
                heap,
                step,
                slot: 0,
                format,
                tex: None,
            })
        }
    }

    fn ensure_tex(
        &mut self,
        host: &crate::Graphics::Host::Host,
        w: u32,
        h: u32,
    ) -> windows::core::Result<(ID3D12Resource, bool, u32)> {
        let need_new = self
            .tex
            .as_ref()
            .is_none_or(|(_, tw, th, _)| *tw != w || *th != h);
        if need_new {
            let mut tex: Option<ID3D12Resource> = None;
            // SAFETY: live device creating a standard 2D texture for overlay blending.
            unsafe {
                host.device.CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES {
                        Type: D3D12_HEAP_TYPE_DEFAULT,
                        ..Default::default()
                    },
                    D3D12_HEAP_FLAG_NONE,
                    &D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                        Width: u64::from(w),
                        Height: h,
                        DepthOrArraySize: 1,
                        MipLevels: 1,
                        Format: self.format,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                        ..Default::default()
                    },
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut tex,
                )?;
            }
            let tex = tex.ok_or_else(windows::core::Error::empty)?;
            self.slot = (self.slot + 1) % BLIT_SLOTS;
            let srv_desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: self.format,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            };
            // SAFETY: valid ring slot in our shader-visible SRV heap.
            unsafe {
                let base = self.heap.GetCPUDescriptorHandleForHeapStart();
                let cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
                    ptr: base.ptr + (self.slot * self.step) as usize,
                };
                host.device
                    .CreateShaderResourceView(Some(&tex), Some(&srv_desc), cpu);
            }
            self.tex = Some((tex, w, h, false));
        }
        let (tex, _, _, used) = self.tex.as_ref().expect("set above");
        Ok((tex.clone(), *used, self.slot))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        host: &crate::Graphics::Host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        upload: &ID3D12Resource,
        footprint: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        x: u32,
        y: u32,
        need_upload: bool,
    ) -> Option<Vec<ID3D12Resource>> {
        let f = footprint.Footprint;
        let (tex, was_used, slot) = self.ensure_tex(host, f.Width, f.Height).ok()?;
        let mut keep = Vec::with_capacity(2);
        // SAFETY: open command list; `back` arrives & leaves in COPY_DEST.
        unsafe {
            if need_upload || !was_used {
                let before = if was_used {
                    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE
                } else {
                    D3D12_RESOURCE_STATE_COMMON
                };
                list.ResourceBarrier(&[crate::Graphics::Host::transition(
                    &tex,
                    before,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                )]);
                let src = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(upload),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: *footprint,
                    },
                };
                let dst = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&tex),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        SubresourceIndex: 0,
                    },
                };
                list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
                list.ResourceBarrier(&[crate::Graphics::Host::transition(
                    &tex,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                )]);
                if let Some((_, _, _, used)) = self.tex.as_mut() {
                    *used = true;
                }
                keep.push(upload.clone());
            }

            list.ResourceBarrier(&[crate::Graphics::Host::transition(
                back,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            )]);
            let rtv = host.rtv(0, Some(back), None);
            list.OMSetRenderTargets(1, Some(&rtv), false, None);
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetGraphicsRootSignature(&self.root);
            list.SetPipelineState(&self.pso);
            let gpu_base = self.heap.GetGPUDescriptorHandleForHeapStart();
            let gpu = D3D12_GPU_DESCRIPTOR_HANDLE {
                ptr: gpu_base.ptr + u64::from(slot * self.step),
            };
            list.SetGraphicsRootDescriptorTable(0, gpu);
            list.SetGraphicsRoot32BitConstant(1, (x as f32).to_bits(), 0);
            list.SetGraphicsRoot32BitConstant(1, (y as f32).to_bits(), 1);
            list.IASetPrimitiveTopology(
                windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            );
            list.RSSetViewports(&[D3D12_VIEWPORT {
                TopLeftX: x as f32,
                TopLeftY: y as f32,
                Width: f.Width as f32,
                Height: f.Height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]);
            list.RSSetScissorRects(&[windows::Win32::Foundation::RECT {
                left: x as i32,
                top: y as i32,
                right: (x + f.Width) as i32,
                bottom: (y + f.Height) as i32,
            }]);
            list.DrawInstanced(3, 1, 0, 0);
            list.ResourceBarrier(&[crate::Graphics::Host::transition(
                back,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )]);
        }
        keep.push(tex);
        Some(keep)
    }
}

struct Drawn {
    output: (u32, u32, i32, (u32, u32)),
    buffer: Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
    number: u64,
    uploaded_number: u64,
    alpha_blend: bool,
    blitter: Option<Blitter>,
    blitter_failed: bool,
    inset: u32,
}

static DRAWN: Mutex<Option<Drawn>> = Mutex::new(None);

fn texel(format: DXGI_FORMAT) -> Option<Texel> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => Texel::Rgba8,
        DXGI_FORMAT_B8G8R8A8_UNORM => Texel::Bgra8,
        DXGI_FORMAT_R10G10B10A2_UNORM => Texel::Rgb10a2,
        DXGI_FORMAT_R16G16B16A16_FLOAT => Texel::Rgba16f,
        _ => return None,
    })
}

pub(crate) fn record(
    host: &crate::Graphics::Host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    width: u32,
    height: u32,
) -> Option<Vec<ID3D12Resource>> {
    if !SHOWN.load(std::sync::atomic::Ordering::Acquire) {
        return None;
    }
    let texel = texel(format)?;
    let mut drawn = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    let sq = squeeze_of(width, height);
    let output = (width, height, format.0, sq);
    if drawn.as_ref().is_some_and(|d| d.output != output) {
        *drawn = None;
    }
    let d = drawn.get_or_insert_with(|| Drawn {
        output,
        buffer: None,
        number: 0,
        uploaded_number: 0,
        alpha_blend: false,
        blitter: None,
        blitter_failed: false,
        inset: 0,
    });

    let (fx, fy) = (sq.0 as f32 / 4096.0, sq.1 as f32 / 4096.0);
    let draw = |data: &super::Hud::HudData| {
        let (picture, inset) = super::Hud::raster_hud(data, height)?;
        Some((squeeze(picture, fx, fy), inset))
    };

    if let Some((number, picture, inset)) = next_picture(d.number, draw) {
        let use_blitter = if picture.alpha_blend && !d.blitter_failed {
            if d.blitter.is_none() {
                match Blitter::new(host, format) {
                    Ok(b) => d.blitter = Some(b),
                    Err(e) => {
                        tracing::warn!(
                            ?e,
                            "overlay: alpha-blitter unavailable, using opaque copy fallback"
                        );
                        d.blitter_failed = true;
                    }
                }
            }
            d.blitter.is_some()
        } else {
            false
        };

        let pitch = (picture.width as u64 * texel.bytes() as u64)
            .next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
        let (resource, data) = host.upload_buffer(
            crate::Graphics::HostMemory::Pool::Upload,
            pitch * u64::from(picture.height),
        )?;
        let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: format,
                Width: picture.width,
                Height: picture.height,
                Depth: 1,
                RowPitch: pitch as u32,
            },
        };
        // SAFETY: fresh upload buffer sized `pitch * height`, unused yet.
        unsafe { encode(&picture, texel, data, pitch as usize, !use_blitter) };
        d.buffer = Some((resource, footprint));
        d.number = number;
        d.alpha_blend = use_blitter;
        d.inset = inset;
    }

    let (buffer, footprint) = d.buffer.as_ref()?;
    let f = footprint.Footprint;
    let inset = d.inset;
    if f.Width + inset > width || f.Height + inset > height {
        return None;
    }
    let x = width.saturating_sub(f.Width + inset);
    let y = inset;

    if d.alpha_blend {
        let need_upload = d.uploaded_number != d.number;
        let upload_buf = buffer.clone();
        let fp = *footprint;
        if let Some(blitter) = d.blitter.as_mut()
            && let Some(kept) =
                blitter.draw(host, list, back, &upload_buf, &fp, x, y, need_upload)
        {
            d.uploaded_number = d.number;
            return Some(kept);
        }
    }

    let from = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: *footprint,
        },
    };
    let to = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: as above.
        pResource: unsafe { std::mem::transmute_copy(back) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: 0,
        },
    };
    // SAFETY: open list; back buffer is COPY_DEST and holds the footprint at (x, y).
    unsafe { list.CopyTextureRegion(&to, x, y, 0, &from, None) };
    Some(vec![buffer.clone()])
}

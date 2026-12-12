use super::*;

impl Context {
    pub(crate) fn make(
        size: [u32; 2],
        format: DXGI_FORMAT,
        render: [u32; 2],
    ) -> Result<Context, String> {
        let host = crate::Graphics::Host::host().ok_or("no host device")?;
        shared(&host.device)?;
        let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let state = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let dilated = make_resource(
            &texture_desc(render, DXGI_FORMAT_R16G16B16A16_FLOAT, uav),
            state,
            "the dilated motion",
        )?;
        let elements = u64::from(render[0].max(1)) * u64::from(render[1].max(1));
        let keys_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: elements * 4,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: uav,
            ..Default::default()
        };
        let keys = make_resource(&keys_desc, state, "the scatter keys")?;
        let mut levels = Vec::with_capacity(LEVELS + 1);
        let mut level_size = Vec::with_capacity(LEVELS + 1);
        let mut s = render;
        for l in 0..=LEVELS {
            if l > 0 {
                s = [s[0].div_ceil(2).max(1), s[1].div_ceil(2).max(1)];
            }
            levels.push(make_resource(
                &texture_desc(s, DXGI_FORMAT_R16G16B16A16_FLOAT, uav),
                state,
                "a motion level",
            )?);
            level_size.push(s);
        }
        let picture = make_resource(
            &texture_desc(size, format, D3D12_RESOURCE_FLAG_NONE),
            HISTORY_REST,
            "the picture before",
        )?;
        let memory = 8 * u64::from(render[0]) * u64::from(render[1]) * 2
            + elements * 4
            + 4 * u64::from(size[0]) * u64::from(size[1]);
        Ok(Context {
            size,
            format,
            render,
            dilated,
            keys,
            levels,
            level_size,
            history: Mutex::new(History {
                picture,
                depth: None,
                vectors: None,
                render: [0, 0],
                vectors_scale: [0.0, 0.0],
                valid: false,
            }),
            memory,
        })
    }

    pub(crate) fn generate(
        &self,
        list: &ID3D12GraphicsCommandList,
        f: &Frame,
    ) -> Result<(), String> {
        let host = crate::Graphics::Host::host().ok_or("no host device")?;
        let device = &host.device;
        let shared = shared(device)?;
        if f.size != self.size
            || f.format != self.format
            || f.render[0] > self.render[0]
            || f.render[1] > self.render[1]
        {
            return Err(format!(
                "the frame ({}x{} format {}, render {}x{}) does not fit the context",
                f.size[0], f.size[1], f.format.0, f.render[0], f.render[1]
            ));
        }
        let count = f.outputs.len().min(MOST as usize);
        if count == 0 {
            return Ok(());
        }
        let mut history = self.history.lock().unwrap_or_else(|e| e.into_inner());

        let like = |r: &ID3D12Resource| {
            // SAFETY: a live resource.
            let mut d = unsafe { r.GetDesc() };
            d.Alignment = 0;
            d.Flags &= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
            d
        };
        let fits = |ours: &Option<ID3D12Resource>, theirs: &ID3D12Resource| {
            ours.as_ref().is_some_and(|o| {
                // SAFETY: live resources.
                let (a, b) = unsafe { (o.GetDesc(), theirs.GetDesc()) };
                (a.Width, a.Height, a.Format) == (b.Width, b.Height, b.Format)
            })
        };
        if !fits(&history.depth, f.depth) || !fits(&history.vectors, f.vectors) {
            history.depth = Some(make_resource(
                &like(f.depth),
                HISTORY_REST,
                "the depth before",
            )?);
            history.vectors = Some(make_resource(
                &like(f.vectors),
                HISTORY_REST,
                "the motion vectors before",
            )?);
            history.valid = false;
        }
        let (Some(depth_a), Some(vectors_a)) = (history.depth.clone(), history.vectors.clone())
        else {
            return Err("no copies of the frame before".to_owned());
        };
        let show_b = !history.valid || f.reset;
        let mut flags = switches();
        if f.depth_inverted {
            flags |= F_DEPTH_INVERTED;
        }
        if read_format(f.format) == DXGI_FORMAT_R16G16B16A16_FLOAT {
            flags |= F_HDR;
        }
        if show_b {
            flags |= F_SHOW_B;
        }
        let vscale = f
            .vectors_scale
            .map(|v| if v.is_finite() && v != 0.0 { v } else { 1.0 });
        let a_render = if history.valid {
            history.render
        } else {
            f.render
        };
        let a_scale = if history.valid {
            history.vectors_scale
        } else {
            vscale
        };
        let base = Constants {
            rsz: [f.render[0].max(1), f.render[1].max(1)],
            rsz_a: [a_render[0].max(1), a_render[1].max(1)],
            osz: f.size,
            vscale,
            vscale_a: a_scale,
            t: 0.5,
            level: 0,
            flags,
            near: f.planes[0],
            far: f.planes[1],
            pad: 0,
        };

        let first = shared.next.fetch_add(count as u32, Relaxed);
        let srv =
            |resource: &ID3D12Resource, format: DXGI_FORMAT, at: D3D12_CPU_DESCRIPTOR_HANDLE| {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: read_format(format),
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV {
                            MostDetailedMip: 0,
                            MipLevels: 1,
                            ..Default::default()
                        },
                    },
                };
                // SAFETY: a live resource and a slot of our heap.
                unsafe { device.CreateShaderResourceView(resource, Some(&desc), at) };
            };
        let uav_tex = |resource: &ID3D12Resource,
                       format: DXGI_FORMAT,
                       at: D3D12_CPU_DESCRIPTOR_HANDLE| {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_UAV {
                        MipSlice: 0,
                        PlaneSlice: 0,
                    },
                },
            };
            // SAFETY: a live resource and a slot of our heap.
            unsafe {
                device.CreateUnorderedAccessView(resource, None::<&ID3D12Resource>, Some(&desc), at)
            };
        };
        let format_of = |r: &ID3D12Resource| {
            // SAFETY: a live resource.
            unsafe { r.GetDesc() }.Format
        };
        let mut tables = Vec::with_capacity(count);
        for k in 0..count {
            let slot = (first + k as u32) % TABLES * TABLE;
            let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: shared.cpu + ((slot + at) * shared.step) as usize,
            };
            srv(&history.picture, f.format, cpu(0));
            srv(f.picture, f.format, cpu(1));
            srv(f.depth, format_of(f.depth), cpu(2));
            srv(f.vectors, format_of(f.vectors), cpu(3));
            srv(&depth_a, format_of(&depth_a), cpu(4));
            srv(&vectors_a, format_of(&vectors_a), cpu(5));
            uav_tex(&self.dilated, DXGI_FORMAT_R16G16B16A16_FLOAT, cpu(6));
            let keys = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_UINT,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: 0,
                        NumElements: self.render[0].max(1) * self.render[1].max(1),
                        ..Default::default()
                    },
                },
            };
            // SAFETY: a live buffer and a slot of our heap.
            unsafe {
                device.CreateUnorderedAccessView(
                    &self.keys,
                    None::<&ID3D12Resource>,
                    Some(&keys),
                    cpu(7),
                )
            };
            for (l, level) in self.levels.iter().enumerate() {
                uav_tex(level, DXGI_FORMAT_R16G16B16A16_FLOAT, cpu(8 + l as u32));
            }
            uav_tex(&f.outputs[k], write_format(f.format), cpu(15));
            tables.push(D3D12_GPU_DESCRIPTOR_HANDLE {
                ptr: shared.gpu + u64::from(slot * shared.step),
            });
        }

        let groups = |s: [u32; 2]| (s[0].div_ceil(8), s[1].div_ceil(8));
        let all_uav = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                    pResource: std::mem::ManuallyDrop::new(None),
                }),
            },
        };
        // SAFETY: an open list; our heap, root signature and pipelines, live for the run; tables written above;

        unsafe {
            let dispatch = |pass: usize,
                            table: D3D12_GPU_DESCRIPTOR_HANDLE,
                            c: &Constants,
                            size: [u32; 2]| {
                list.SetPipelineState(&shared.pipelines[pass]);
                list.SetComputeRoot32BitConstants(0, CONSTANTS, (c as *const Constants).cast(), 0);
                list.SetComputeRootDescriptorTable(1, table);
                let (x, y) = groups(size);
                list.Dispatch(x, y, 1);
                list.ResourceBarrier(std::slice::from_ref(&all_uav));
            };
            list.SetDescriptorHeaps(&[Some(shared.views.clone())]);
            list.SetComputeRootSignature(&shared.root);
            if !show_b {
                dispatch(PREP, tables[0], &base, f.render);
            }
            for (k, &table) in tables.iter().enumerate() {
                let mut c = base;
                c.t = (k + 1) as f32 / (count + 1) as f32;
                if !show_b {
                    dispatch(CLEAR, table, &c, f.render);
                    dispatch(KEYS, table, &c, f.render);
                    dispatch(SCATTER, table, &c, f.render);
                    for l in 0..LEVELS {
                        c.level = l as u32;
                        dispatch(DOWN, table, &c, self.level_size[l + 1]);
                    }
                    for l in (0..LEVELS).rev() {
                        c.level = l as u32;
                        dispatch(UP, table, &c, self.level_size[l]);
                    }
                    c.level = 0;
                }
                dispatch(RESOLVE, table, &c, f.size);
            }

            let copy = |from: &ID3D12Resource, to: &ID3D12Resource| {
                list.ResourceBarrier(&[
                    transition(
                        from,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    ),
                    transition(to, HISTORY_REST, D3D12_RESOURCE_STATE_COPY_DEST),
                ]);
                list.CopyResource(to, from);
                list.ResourceBarrier(&[
                    transition(
                        from,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    ),
                    transition(to, D3D12_RESOURCE_STATE_COPY_DEST, HISTORY_REST),
                ]);
            };
            copy(f.picture, &history.picture);
            copy(f.depth, &depth_a);
            copy(f.vectors, &vectors_a);
        }
        history.render = f.render;
        history.vectors_scale = vscale;
        history.valid = true;
        Ok(())
    }
}

#[cfg(test)]
pub(in crate::Graphics::Presentation::Mvfg) mod Tests {
    use super::*;

    #[test]
    fn parse_semu_mvfg_and_vfg_x_aliases() {
        assert_eq!(parse_multiplier(None), None);
        assert_eq!(parse_multiplier(Some("")), None);
        assert_eq!(parse_multiplier(Some("0")), Some(0));
        assert_eq!(parse_multiplier(Some("off")), Some(0));
        assert_eq!(parse_multiplier(Some("false")), Some(0));
        assert_eq!(parse_multiplier(Some("1")), Some(1));
        assert_eq!(parse_multiplier(Some("on")), Some(1));
        assert_eq!(parse_multiplier(Some("2")), Some(1));
        assert_eq!(parse_multiplier(Some("2x")), Some(1));
        assert_eq!(parse_multiplier(Some("3")), Some(2));
        assert_eq!(parse_multiplier(Some("3X")), Some(2));
        assert_eq!(parse_multiplier(Some("4")), Some(3));
        assert_eq!(parse_multiplier(Some("4x")), Some(3));
        assert_eq!(parse_multiplier(Some("6")), Some(3));
        assert_eq!(parse_multiplier(Some("bogus")), None);
    }

    #[test]
    fn parse_mvfg_off_switches() {
        assert_eq!(parse_switches(""), 0);
        assert_eq!(
            parse_switches("nogap, mvflip, nofringe"),
            8 | 256 | 0x8000_0000
        );
    }
}

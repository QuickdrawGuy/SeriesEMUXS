use super::*;

impl Host {
    pub(crate) fn mesh_shaders(&self) -> bool {
        static MESH: OnceLock<bool> = OnceLock::new();
        *MESH.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
            let mut model = D3D12_FEATURE_DATA_SHADER_MODEL {
                HighestShaderModel: D3D_SHADER_MODEL_6_6,
            };
            // SAFETY: each query writes its own structure of the given size.
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS7,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
                    && self
                        .device
                        .CheckFeatureSupport(
                            D3D12_FEATURE_SHADER_MODEL,
                            (&raw mut model).cast(),
                            size_of_val(&model) as u32,
                        )
                        .is_ok()
            };
            let mesh = ok
                && options.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED
                && model.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_6.0;
            tracing::info!(supported = mesh, "host device: mesh shaders");
            mesh
        })
    }

    pub(crate) fn format_casting(&self) -> (Option<&'static ID3D12Device10>, bool, bool) {
        static CASTING: OnceLock<(Option<ID3D12Device10>, bool, bool)> = OnceLock::new();
        let (device, relaxed, device10) = CASTING.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
            // SAFETY: writes `options` of the given size.
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS12,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
            };
            let relaxed = ok && options.RelaxedFormatCastingSupported.as_bool();
            let device = self.device.cast::<ID3D12Device10>().ok();
            let device10 = device.is_some();
            (device.filter(|_| relaxed), relaxed, device10)
        });
        (device.as_ref(), *relaxed, *device10)
    }

    pub(crate) fn device2(&self) -> Option<&'static ID3D12Device2> {
        static DEVICE: OnceLock<Option<ID3D12Device2>> = OnceLock::new();
        DEVICE.get_or_init(|| self.device.cast().ok()).as_ref()
    }

    pub(crate) fn device10(&self) -> Option<&'static ID3D12Device10> {
        static DEVICE: OnceLock<Option<ID3D12Device10>> = OnceLock::new();
        DEVICE.get_or_init(|| self.device.cast().ok()).as_ref()
    }

    pub(crate) fn driver_stamp(&self) -> [u8; 32] {
        static STAMP: OnceLock<[u8; 32]> = OnceLock::new();
        *STAMP.get_or_init(|| {
            let mut h = blake3::Hasher::new();
            h.update(b"semu-driver-stamp-v1\0");
            if let Some(adapter) = &self.adapter {
                // SAFETY: plain DXGI descriptor query on our live adapter.
                if let Ok(desc) = unsafe { adapter.GetDesc1() } {
                    h.update(&desc.VendorId.to_le_bytes());
                    h.update(&desc.DeviceId.to_le_bytes());
                    h.update(&desc.SubSysId.to_le_bytes());
                    h.update(&desc.Revision.to_le_bytes());
                }
                // SAFETY: `CheckInterfaceSupport` writes the 64-bit UMD driver version.
                if let Ok(ver) = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) } {
                    h.update(&ver.to_le_bytes());
                }
            }
            *h.finalize().as_bytes()
        })
    }

    pub(crate) fn depth_bounds(&self) -> bool {
        static BOUNDS: OnceLock<bool> = OnceLock::new();
        *BOUNDS.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS2::default();
            // SAFETY: writes `options` of the given size.
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS2,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
            };
            let supported = ok && options.DepthBoundsTestSupported.as_bool();
            tracing::info!(supported, "host device: depth bounds test");
            supported
        })
    }

    #[track_caller]
    pub(crate) fn new_list(&self) -> windows::core::Result<HostList> {
        self.counted_list(true)
    }

    #[track_caller]
    pub(crate) fn new_closed_list(&self) -> windows::core::Result<HostList> {
        self.counted_list(false)
    }

    #[track_caller]
    pub(in crate::Graphics::Host) fn counted_list(&self, open: bool) -> windows::core::Result<HostList> {
        crate::Graphics::Made::at("host list", 0);
        let list = self.make_list(open);
        LISTS[0].fetch_add(1, Ordering::Relaxed);

        list
    }

    #[track_caller]
    pub(in crate::Graphics::Host) fn own_pair(&self) -> Option<Prelude> {
        crate::Graphics::Made::at("allocator and list", 0);
        // SAFETY: plain object creation.
        let made: windows::core::Result<Prelude> = unsafe {
            (|| {
                let allocator: ID3D12CommandAllocator = self
                    .device
                    .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(
                    0,
                    D3D12_COMMAND_LIST_TYPE_DIRECT,
                    &allocator,
                    None,
                )?;
                list.Close()?;
                Ok((allocator, list))
            })()
        };
        match made {
            Ok(pair) => Some(pair),
            Err(e) => {
                tracing::warn!(error = %e, "copies in the card's memory: no allocator and list");
                None
            }
        }
    }

    #[track_caller]
    pub(in crate::Graphics::Host) fn closed_list(&self, kind: usize) -> Option<ID3D12GraphicsCommandList> {
        crate::Graphics::Made::at(
            if kind == crate::Graphics::Allocators::COPY {
                "copy list"
            } else {
                "list"
            },
            0,
        );
        match crate::Graphics::Allocators::closed_list(kind, &self.device) {
            Ok(list) => Some(list),
            Err(e) => {
                tracing::warn!(error = %e, "host lists: no list of our own");
                None
            }
        }
    }

    #[track_caller]
    pub(in crate::Graphics::Host) fn prelude_list(&self) -> Option<ID3D12GraphicsCommandList> {
        LISTS[1].fetch_add(1, Ordering::Relaxed);
        self.closed_list(crate::Graphics::Allocators::DIRECT)
    }

    pub(in crate::Graphics::Host) fn make_list(&self, open: bool) -> windows::core::Result<HostList> {
        let _zone = crate::Profiling::zone!("host list made");
        let (lease, list) = if open {
            let (lease, list) =
                crate::Graphics::Allocators::create(crate::Graphics::Allocators::DIRECT, &self.device)?;
            (Some(lease), list)
        } else {
            (
                None,
                crate::Graphics::Allocators::closed_list(crate::Graphics::Allocators::DIRECT, &self.device)?,
            )
        };
        {
            let prelude = OnceLock::new();
            let list7 = list.cast::<ID3D12GraphicsCommandList7>()?;
            Ok(HostList {
                list,
                list7,
                deferred: Mutex::default(),
                held_lately: Default::default(),
                kept_lately: Default::default(),
                textures_lately: Default::default(),
                dirty_mask: std::sync::atomic::AtomicU32::new(0),
                scratch: Mutex::default(),
                named: Mutex::default(),
                entries: Mutex::default(),
                away: Mutex::default(),
                twins: Mutex::default(),
                pass_state: std::sync::atomic::AtomicBool::new(false),
                uses_changed: std::sync::atomic::AtomicU64::new(0),
                texture_writes: std::sync::atomic::AtomicU64::new(0),
                prelude,
                behind: OnceLock::new(),
                leases: Mutex::new([lease, None, None]),
                pipelines: Mutex::default(),
                cleared: std::sync::atomic::AtomicBool::new(!open),
                budget: OnceLock::new(),
                card_budget: OnceLock::new(),
                indirect_args: Mutex::default(),
                card_constants: Mutex::default(),
                card_reads: Mutex::default(),
                repeat: std::sync::atomic::AtomicU8::new(0),
                hudless: std::sync::atomic::AtomicU64::new(0),
                card_fills: Mutex::default(),
                card_declared: Mutex::default(),
                card_closed: Mutex::default(),
                id: std::sync::atomic::AtomicU64::new(fresh_id()),
                refresh_epoch: std::sync::atomic::AtomicU64::new(0),
                _alive: Counted::new(),
                queries: crate::Graphics::Query::OnList::default(),
                zones: crate::Graphics::CardZones::OnList::default(),
                notes: Mutex::default(),
            })
        }
    }

    pub(in crate::Graphics::Host) fn card_clock(&self) -> Option<&'static CardClock> {
        static CLOCK: OnceLock<Option<CardClock>> = OnceLock::new();
        static WATCH: std::sync::Once = std::sync::Once::new();
        let clock = CLOCK
            .get_or_init(|| {
                // SAFETY: plain fences on our device.
                let fence = || {
                    unsafe {
                        self.device
                            .CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE)
                    }
                    .ok()
                };
                let now = std::time::Instant::now();
                Some(CardClock {
                    fences: [fence()?, fence()?],
                    host: self.fences.clone(),
                    state: Mutex::new(ClockState {
                        sent: [0; 2],
                        idle: [Some(now); 2],
                        none: None,
                        waits: Default::default(),
                        held: [None; 2],
                        both: None,
                    }),
                    sent: [std::sync::Condvar::new(), std::sync::Condvar::new()],
                    waits: [std::sync::Condvar::new(), std::sync::Condvar::new()],
                })
            })
            .as_ref()?;
        WATCH.call_once(|| {
            for queue in [crate::Graphics::Queues::GRAPHICS, crate::Graphics::Queues::COMPUTE] {
                let name = format!("SeriesEmu-card-clock-{}", crate::Graphics::Queues::name(queue));
                if let Err(e) = std::thread::Builder::new().name(name).spawn(move || {
                    crate::System::Threads::hint_background();
                    card_clock_watch(clock, queue);
                }) {
                    tracing::warn!(error = %e, "card's clock: no thread; its idle times stay 0");
                }
                let name = format!("SeriesEmu-card-clock-{}-held", crate::Graphics::Queues::name(queue));
                if let Err(e) = std::thread::Builder::new().name(name).spawn(move || {
                    crate::System::Threads::hint_background();
                    card_clock_held(clock, queue);
                }) {
                    tracing::warn!(error = %e, "card's clock: no thread; its held times stay 0");
                }
            }
        });
        Some(clock)
    }

    pub(in crate::Graphics::Host) fn small_list(&self) -> Option<Small> {
        let finished = FINISHED.load(Ordering::Acquire);
        let kept = {
            let mut pool = SMALL_LISTS.lock().unwrap_or_else(|e| e.into_inner());

            for (_, lease, ..) in pool.iter_mut().filter(|(n, ..)| *n <= finished) {
                *lease = None;
            }
            pool.iter()
                .position(|(n, ..)| *n <= finished)
                .map(|i| pool.swap_remove(i).2)
        };
        let list = match kept {
            Some(list) => list,
            None => self.closed_list(crate::Graphics::Allocators::DIRECT)?,
        };
        match crate::Graphics::SubmitZones::host(|| {
            crate::Graphics::Allocators::open(crate::Graphics::Allocators::DIRECT, &list)
        }) {
            Ok(lease) => Some((lease, list)),
            Err(e) => {
                tracing::warn!(error = %e, "submissions: a list sent ahead of one did not open");
                None
            }
        }
    }

    pub(in crate::Graphics::Host) fn sync_list(&self, number: u64) -> Option<ID3D12CommandList> {
        let (lease, list) = self.small_list()?;
        crate::Graphics::CardZones::layer(
            &list,
            false,
            "layer: title's waits for earlier work, recorded again",
        );
        let recorded = crate::Graphics::Barriers::sync_on(&list).is_ok();

        if recorded {
            crate::Graphics::CardZones::layer_close(&list);
        }
        // SAFETY: an open list of ours; closed also where nothing was

        let closed = unsafe { list.Close() }.is_ok();
        let out = if recorded && closed {
            list.cast().ok()
        } else {
            None
        };
        keep_small(number, (lease, list), Vec::new());
        out
    }

    pub(in crate::Graphics::Host) fn batch_copy_sends(&self, number: u64) {
        let _zone = crate::Profiling::zone!("small_send");
        use crate::Graphics::SubmitZones::part;
        let p = part(4);
        let pieces = crate::Graphics::Pieces::take();
        if !pieces.is_empty()
        {
            crate::Graphics::Sparse::send(self);
            self.copies_behind_tiles();
            self.copies_behind_graphics();
        }
        drop(p);
        let p = part(5);
        let owned = if crate::Graphics::Shadow::owned_sends_waiting() {
            crate::Graphics::Shadow::owned_sends(number)
        } else {
            Vec::new()
        };
        drop(p);
        let (readback_owned, up): (Vec<_>, Vec<_>) = owned
            .into_iter()
            .partition(|send| send.copy.readback().is_some());
        let p = part(6);
        let heap = if crate::Graphics::HeapFeed::queued() {
            crate::Graphics::HeapFeed::take_queued(number)
        } else {
            None
        };
        drop(p);
        let p = part(7);

        let piece_len = pieces.len();
        let heap_len = heap.as_ref().map_or(0, |(c, _)| c.len());
        let total = piece_len + up.len() + heap_len;
        if total > 0 {
            if piece_len == 0 {
                /*Synchronize copy queue behind graphics even when only owned/heap copies are queued.*/
                self.copies_behind_graphics();
            }
            let mut merged = Vec::with_capacity(total);
            merged.extend(pieces);
            for send in &up {
                merged.push(CopyUp {
                    class: if send.copy.uploaded() {
                        CopyClass::Object
                    } else {
                        CopyClass::Taken
                    },
                    to: send.copy.buffer.clone(),
                    from: send.upload.clone(),
                    offset: send.offset,
                    at: 0,
                    len: send.len,
                });
            }
            let heap_retire = if let Some((copies, to_retire)) = heap {
                merged.extend(copies);
                to_retire
            } else {
                Vec::new()
            };
            self.copy_send(number, &merged);
            if piece_len > 0 {
                crate::Graphics::Pieces::sent(&merged[..piece_len]);
                for c in merged.drain(..piece_len) {
                    retire(c.from);
                    retire(c.to);
                }
            }
            for send in up {
                if send.own_buffer() {
                    retire(send.upload);
                }
                retire(send.copy);
            }
            for buf in heap_retire {
                retire(buf);
            }
        }
        drop(p);
        if readback_owned.is_empty() {
            return;
        }
        let _p = part(8);
        self.graphics_send(crate::Graphics::Queues::SEND_READBACK, |t| {
            readback_owned
                .iter()
                .any(|send| t.names(std::sync::Arc::as_ptr(&send.copy) as usize))
        });
        let Some((lease, list)) = self.small_list() else {
            fail(format_args!(
                "no host list to send readback objects' bytes up"
            ));
        };
        crate::Graphics::CardZones::layer(&list, true, "layer: readback objects' bytes up");
        // SAFETY: the list's last submission finished; live buffers (held

        let sent = unsafe {
            (|| -> windows::core::Result<()> {
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                    ..Default::default()
                }]);

                for send in &readback_owned {
                    list.CopyBufferRegion(
                        &send.copy.buffer,
                        0,
                        &send.upload,
                        send.offset,
                        send.len,
                    );
                }
                crate::Graphics::CardZones::layer_close(&list);
                crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                    list.Close()?;
                    self.queues[crate::Graphics::Queues::GRAPHICS]
                        .ExecuteCommandLists(&[Some(list.cast()?)]);
                    Ok(())
                })?;
                Ok(())
            })()
        };
        if let Err(e) = sent {
            fail(format_args!(
                "readback objects' bytes could not be sent up ({e})"
            ));
        }
        self.card_sent(crate::Graphics::Queues::GRAPHICS);
        let mut held: Vec<std::sync::Arc<crate::Graphics::Shadow::Shadow>> = Vec::new();
        for send in readback_owned {
            if send.own_buffer() {
                retire(send.upload);
            }
            held.push(send.copy);
        }
        keep_small(number, (lease, list), held);
    }

    pub(in crate::Graphics::Host) fn copy_list(&self) -> Option<Small> {
        let finished = FINISHED.load(Ordering::Acquire);
        let kept = {
            let mut pool = COPY_LISTS.lock().unwrap_or_else(|e| e.into_inner());

            for (_, lease, _) in pool.iter_mut().filter(|(n, ..)| *n <= finished) {
                *lease = None;
            }
            pool.iter()
                .position(|(n, ..)| *n <= finished)
                .map(|i| pool.swap_remove(i).2)
        };
        let list = match kept {
            Some(list) => list,
            None => self.closed_list(crate::Graphics::Allocators::COPY)?,
        };
        match crate::Graphics::SubmitZones::host(|| {
            crate::Graphics::Allocators::open(crate::Graphics::Allocators::COPY, &list)
        }) {
            Ok(lease) => Some((lease, list)),
            Err(e) => {
                tracing::warn!(error = %e, "copy queue: no list");
                None
            }
        }
    }

    pub(in crate::Graphics::Host) fn send_copy_run(&self, number: u64, copies: &[CopyUp], indices: &[usize]) {
        let Some((lease, list)) = self.copy_list() else {
            fail(format_args!("no list for the copy queue"));
        };
        // SAFETY: the list's last submission finished; live buffers (the

        let sent = unsafe {
            crate::Graphics::SubmitZones::host(|| -> windows::core::Result<()> {
                for &i in indices {
                    let copy = &copies[i];
                    list.CopyBufferRegion(&copy.to, copy.at, &copy.from, copy.offset, copy.len);
                }
                list.Close()?;
                self.copy_queue.ExecuteCommandLists(&[Some(list.cast()?)]);
                Ok(())
            })
        };
        if let Err(e) = sent {
            fail(format_args!(
                "copies could not be sent on the copy queue ({e})"
            ));
        }
        keep_copy(number, (lease, list));
        for &i in indices {
            let copy = &copies[i];
            COPY_COUNTS[2 * copy.class as usize].fetch_add(1, Ordering::Relaxed);
            COPY_COUNTS[2 * copy.class as usize + 1].fetch_add(copy.len, Ordering::Relaxed);
        }
        COPY_COUNTS[COPY_LIST_COUNT].fetch_add(1, Ordering::Relaxed);
        COPIES_UNSIGNALLED.store(true, Ordering::Relaxed);
    }

    
}

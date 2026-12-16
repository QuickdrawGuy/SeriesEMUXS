use super::*;

pub(crate) fn send(host: &crate::Graphics::Host::Host) {
    if !PENDING.load(Ordering::Acquire) {
        return;
    }
    let now = crate::Graphics::Host::now_us();
    let idle_timeout = idle_us(host);
    let max_unmaps = max_unmaps_per_submit(host);
    let (mut maps, mut unmaps) = (Vec::new(), Vec::new());

    let mut geometry = false;
    let mut back: Vec<crate::Graphics::Heaps::Tiles> = Vec::new();
    let mut ended: Vec<ID3D12Resource> = Vec::new();
    {
        let mut r = registry();
        let Registry {
            buffers,
            to_map,
            idle,
            dead,
            ..
        } = &mut *r;
        for (id, c) in std::mem::take(to_map) {
            let Some(e) = buffers.get_mut(&id) else {
                continue;
            };
            let Some(k) = e.chunks.get_mut(&c) else {
                continue;
            };
            if k.mapped {
                continue;
            }
            k.mapped = true;
            geometry |= e.class == Class::Geometry;
            let tiles = (e.chunk / TILE) as u32;
            maps.push(Op {
                resource: e.resource.clone(),
                tile: c * tiles,
                tiles,
                heap: Some((k.tiles.heap().clone(), (k.tiles.at() / TILE) as u32)),
            });
            MAPPED[e.class as usize].fetch_add(1, Ordering::Relaxed);
            MAPS[e.class as usize].fetch_add(1, Ordering::Relaxed);
        }
        let mut idle_unmapped = 0usize;
        while idle_unmapped < max_unmaps {
            let Some(&(at, id, c)) = idle.front() else {
                break;
            };
            if at.saturating_add(idle_timeout) > now {
                break;
            }
            idle.pop_front();
            let Some(e) = buffers.get_mut(&id).filter(|e| !e.dead) else {
                continue;
            };
            if !e
                .chunks
                .get(&c)
                .is_some_and(|k| k.mapped && k.users == 0 && k.idle_at == Some(at))
            {
                continue;
            }
            let Some(k) = e.chunks.remove(&c) else {
                continue;
            };
            let tiles = (e.chunk / TILE) as u32;
            unmaps.push(Op {
                resource: e.resource.clone(),
                tile: c * tiles,
                tiles,
                heap: None,
            });
            back.push(k.tiles);
            let class = e.class as usize;
            MAPPED[class].fetch_sub(1, Ordering::Relaxed);
            UNMAPS[class].fetch_add(1, Ordering::Relaxed);
            HELD[class].fetch_sub(e.chunk, Ordering::Relaxed);
            idle_unmapped += 1;
        }
        for id in std::mem::take(dead) {
            let Some(e) = buffers.remove(&id) else {
                continue;
            };
            let (tiles, class) = ((e.chunk / TILE) as u32, e.class as usize);
            for (c, k) in e.chunks {
                unmaps.push(Op {
                    resource: e.resource.clone(),
                    tile: c * tiles,
                    tiles,
                    heap: None,
                });
                back.push(k.tiles);
                MAPPED[class].fetch_sub(1, Ordering::Relaxed);
                UNMAPS[class].fetch_add(1, Ordering::Relaxed);
                HELD[class].fetch_sub(e.chunk, Ordering::Relaxed);
            }
            RESERVED[class].fetch_sub(e.width, Ordering::Relaxed);
            BUFFERS[class].fetch_sub(1, Ordering::Relaxed);
            ended.push(e.resource);
        }
        PENDING.store(
            !to_map.is_empty() || !idle.is_empty() || !dead.is_empty(),
            Ordering::Release,
        );
    }
    if !unmaps.is_empty() {
        host.tiles_send(true, |queue| update(queue, &mut unmaps));
    }
    if !maps.is_empty() {
        host.tiles_send(false, |queue| update(queue, &mut maps));
    }
    if geometry || !maps.is_empty() || !unmaps.is_empty() {
        host.geometry_tiles_sent();
    }

    if !back.is_empty() || !ended.is_empty() {
        crate::Graphics::Host::retire((ended, back));
    }
}

pub(in crate::Graphics::MemoryManagement::Sparse) fn update(queue: &ID3D12CommandQueue, ops: &mut [Op]) {
    let key = |o: &Op| {
        (
            o.resource.as_raw() as usize,
            o.heap.as_ref().map_or(0, |h| h.0.as_raw() as usize),
        )
    };
    ops.sort_by_key(key);
    for group in ops.chunk_by(|a, b| key(a) == key(b)) {
        let coords: Vec<D3D12_TILED_RESOURCE_COORDINATE> = group
            .iter()
            .map(|o| D3D12_TILED_RESOURCE_COORDINATE {
                X: o.tile,
                Y: 0,
                Z: 0,
                Subresource: 0,
            })
            .collect();
        let sizes: Vec<D3D12_TILE_REGION_SIZE> = group
            .iter()
            .map(|o| D3D12_TILE_REGION_SIZE {
                NumTiles: o.tiles,
                UseBox: false.into(),
                ..Default::default()
            })
            .collect();
        let flags: Vec<D3D12_TILE_RANGE_FLAGS> = group
            .iter()
            .map(|o| {
                if o.heap.is_some() {
                    D3D12_TILE_RANGE_FLAG_NONE
                } else {
                    D3D12_TILE_RANGE_FLAG_NULL
                }
            })
            .collect();
        let offsets: Vec<u32> = group
            .iter()
            .map(|o| o.heap.as_ref().map_or(0, |h| h.1))
            .collect();
        let counts: Vec<u32> = group.iter().map(|o| o.tiles).collect();
        let n = group.len() as u32;
        // SAFETY: our queue, a live reserved buffer and heap; arrays of `n` each; the regions lie

        unsafe {
            queue.UpdateTileMappings(
                &group[0].resource,
                n,
                Some(coords.as_ptr()),
                Some(sizes.as_ptr()),
                group[0].heap.as_ref().map(|h| &h.0),
                n,
                Some(flags.as_ptr()),
                Some(offsets.as_ptr()),
                Some(counts.as_ptr()),
                D3D12_TILE_MAPPING_FLAG_NONE,
            );
        }
    }
}

#[cfg(test)]
pub(in crate::Graphics::MemoryManagement::Sparse) mod Tests {
    use super::*;

    #[test]
    fn sparse_idle_timeout_scales_by_vram_and_honors_override() {
        let gib = 1u64 << 30;

        assert_eq!(resolve_idle_us(None, None, None), 5_000_000);
        assert_eq!(resolve_idle_us(None, Some(8_192), None), 5_000_000);
        assert_eq!(
            resolve_idle_us(None, Some(8_192), Some((6 * gib, 8 * gib))),
            6_000_000
        );
        assert_eq!(
            resolve_idle_us(None, Some(8_192), Some((7_100 << 20, 8_000 << 20))),
            6_000_000
        );
        assert_eq!(
            resolve_idle_us(None, Some(8_192), Some((7_200 << 20, 8_000 << 20))),
            2_000_000
        );
        assert_eq!(
            resolve_idle_us(None, Some(10_240), Some((8 * gib, 10 * gib))),
            6_000_000
        );
        assert_eq!(
            resolve_idle_us(None, Some(10_067), Some((9_500 << 20, 10_000 << 20))),
            2_000_000
        );
        assert_eq!(resolve_idle_us(None, Some(11_264), None), 15_000_000);
        assert_eq!(resolve_idle_us(None, Some(12_000), None), 15_000_000);
        assert_eq!(resolve_idle_us(None, Some(14_336), None), 15_000_000);
        assert_eq!(resolve_idle_us(None, Some(15_360), None), 60_000_000);
        assert_eq!(resolve_idle_us(None, Some(16_050), None), 60_000_000);
        assert_eq!(resolve_idle_us(None, Some(20_480), None), 60_000_000);
        assert_eq!(resolve_idle_us(None, Some(21_504), None), 300_000_000);
        assert_eq!(resolve_idle_us(None, Some(24_142), None), 300_000_000);
        assert_eq!(resolve_idle_us(None, Some(32_200), None), 300_000_000);
        assert_eq!(resolve_idle_us(Some("5000"), Some(32_768), None), 5_000_000);
        assert_eq!(resolve_idle_us(Some("0"), Some(24_576), None), 0);
        assert_eq!(
            resolve_idle_us(Some("99999999"), Some(8_192), None),
            3_600_000_000
        );

        assert_eq!(resolve_max_unmaps_per_submit(None), 4);
        assert_eq!(resolve_max_unmaps_per_submit(Some(8_192)), 4);
        assert_eq!(resolve_max_unmaps_per_submit(Some(10_240)), 4);
        assert_eq!(resolve_max_unmaps_per_submit(Some(12_288)), 6);
        assert_eq!(resolve_max_unmaps_per_submit(Some(14_336)), 6);
        assert_eq!(resolve_max_unmaps_per_submit(Some(16_384)), 8);
        assert_eq!(resolve_max_unmaps_per_submit(Some(24_576)), 8);
    }
}

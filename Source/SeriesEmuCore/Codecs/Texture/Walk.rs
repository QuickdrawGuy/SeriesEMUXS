use super::*;

impl Layout {
/// Copies contiguous runs in one direction between the two layouts.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::Codecs::Texture) fn walk<const DETILE: bool>(
        &self,
        src: &[u8],
        dst: &mut [u8],
        mip: u32,
        slice: u32,
        row_pitch: usize,
        depth_pitch: usize,
    ) -> Result<(), Error> {
        let m = self.mips.get(mip as usize).ok_or(Error::Invalid)?;
        let depth = m.depth;
        let first = if self.desc.dimension == Dimension::Tex3d {
            if slice != 0 {
                return Err(Error::Invalid);
            }
            0
        } else {
            slice
        };
        if first >= self.slices {
            return Err(Error::Invalid);
        }
        if !self.addressable() {
            return Err(Error::Unsupported);
        }
        let n = self.desc.element_bytes as usize;
        let bytes = m.width as usize * n;
        let need = (depth as usize - 1)
            .checked_mul(depth_pitch)
            .zip((m.height as usize - 1).checked_mul(row_pitch))
            .and_then(|(depth_offset, row_offset)| depth_offset.checked_add(row_offset))
            .and_then(|offset| offset.checked_add(bytes))
            .ok_or(Error::TooSmall)?;
        let (tiled_len, linear_len) = if DETILE {
            (src.len(), dst.len())
        } else {
            (dst.len(), src.len())
        };
        if tiled_len < self.bytes_from(mip) as usize || linear_len < need || row_pitch < bytes {
            return Err(Error::TooSmall);
        }
        if self.desc.swizzle == Swizzle::LINEAR {
            for z in 0..depth {
                let (s, _) = self.split(first + z);
                let base = u64::from(s) * self.slice_size + m.offset;
                for y in 0..m.height {
                    let linear_row = z as usize * depth_pitch + y as usize * row_pitch;
                    let tiled_row = (base + u64::from(y) * u64::from(m.pitch) * n as u64) as usize;
                    copy_run::<DETILE>(src, dst, tiled_row, linear_row, bytes);
                }
            }
            return Ok(());
        }

        let table = self.table.ok_or(Error::Unsupported)?.0;
        let block_log2 = self.alignment.trailing_zeros();
        let block_bytes = self.alignment as usize;
        let slab = u64::from(m.pitch) * u64::from(m.rows) * u64::from(self.block[2]) * n as u64;

        if let Some(tail) = m.tail {
            // Mip tails always lie inside a single block of `block_bytes`.
            // The column runs are the same on every row and slice (column
            // bits never overlap the row and depth bits they are or'ed with),
            // so they are found once and equal aligned runs are copied as
            // fixed-size chunks.
            thread_local! {
                static TAIL_RUNS: std::cell::RefCell<Vec<(usize, usize, usize)>> =
                    const { std::cell::RefCell::new(Vec::new()) };
            }
            let [tx, ty, tz] = [tail.x as usize, tail.y as usize, tail.z as usize];
            let w = m.width as usize;
            TAIL_RUNS.with(|runs| {
                let mut runs = runs.borrow_mut();
                runs.clear();
                let mut x = 0;
                while x < w {
                    let o = table.axes[0][tx + x] as usize;
                    let mut k = 1;
                    while x + k < w && table.axes[0][tx + x + k] as usize == o + k * n {
                        k += 1;
                    }
                    runs.push((o, x * n, k * n));
                    x += k;
                }
                // A mip can end partway through the last run. Check the other
                // runs once so each row can copy them as fixed-size chunks.
                let (body, last) = runs.split_at(runs.len().saturating_sub(1));
                let chunk_size = body.first().map(|run| run.2).filter(|&size| {
                    body.iter().all(|&(offset, _, len)| len == size && offset.is_multiple_of(size))
                });
                for z in 0..depth {
                    let (s, inner) = self.split(first + z);
                    let base = if self.thick {
                        m.offset + u64::from(s) * slab
                    } else {
                        u64::from(s) * self.slice_size + m.offset
                    } as usize;
                    let z_off = table.axes[2][tz + inner as usize] as usize;
                    let linear_z = z as usize * depth_pitch;
                    for y in 0..m.height as usize {
                        let tiled_row = base + ((table.axes[1][ty + y] as usize) | z_off);
                        let linear_row = linear_z + y * row_pitch;
                        match chunk_size {
                            Some(8) if tiled_row.is_multiple_of(8) => {
                                copy_runs::<8, DETILE>(src, dst, body, tiled_row, linear_row)
                            }
                            Some(16) if tiled_row.is_multiple_of(16) => {
                                copy_runs::<16, DETILE>(src, dst, body, tiled_row, linear_row)
                            }
                            Some(32) if tiled_row.is_multiple_of(32) => {
                                copy_runs::<32, DETILE>(src, dst, body, tiled_row, linear_row)
                            }
                            Some(64) if tiled_row.is_multiple_of(64) => {
                                copy_runs::<64, DETILE>(src, dst, body, tiled_row, linear_row)
                            }
                            Some(128) if tiled_row.is_multiple_of(128) => {
                                copy_runs::<128, DETILE>(src, dst, body, tiled_row, linear_row)
                            }
                            _ => copy_runs::<0, DETILE>(src, dst, body, tiled_row, linear_row),
                        }
                        copy_runs::<0, DETILE>(src, dst, last, tiled_row, linear_row);
                    }
                }
            });
            return Ok(());
        }

        // Process one macro-tile at a time so each block stays hot in L1/L2
        // cache, bounds are checked once per block, and adjacent rows sharing
        // a 64-byte cache line are copied together in a single pass.
        let bw = self.block[0] as usize;
        let bh = self.block[1] as usize;
        let blocks_per_row = (m.pitch >> self.block_log2[0]) as usize;
        let tile_rows = (m.height as usize).div_ceil(bh);
        let tile_cols = (m.width as usize).div_ceil(bw);

        for z in 0..depth {
            let (s, inner) = self.split(first + z);
            let base = if self.thick {
                m.offset + u64::from(s) * slab
            } else {
                u64::from(s) * self.slice_size + m.offset
            } as usize;
            let z_off = table.axes[2][inner as usize] as usize;
            let linear_z = z as usize * depth_pitch;

            for by in 0..tile_rows {
                let y0 = by * bh;
                let tile_h = (m.height as usize - y0).min(bh);
                let tile_row_base = base + ((by * blocks_per_row) << block_log2);

                for bx in 0..tile_cols {
                    let x0 = bx * bw;
                    let tile_w = (m.width as usize - x0).min(bw);
                    let block_start = tile_row_base + (bx << block_log2);
                    let lin_base = linear_z + y0 * row_pitch + x0 * n;

                    let block = BlockCopy {
                        block_start,
                        block_bytes,
                        lin_base,
                        row_pitch,
                        elem_bytes: n,
                        z_off,
                        table,
                    };
                    copy_block::<DETILE>(src, dst, &block, tile_w, tile_h, block_log2);
                }
            }
        }
        Ok(())
    }
}

pub(in crate::Codecs::Texture) struct BlockCopy<'a> {
    pub(in crate::Codecs::Texture) block_start: usize,
    pub(in crate::Codecs::Texture) block_bytes: usize,
    pub(in crate::Codecs::Texture) lin_base: usize,
    pub(in crate::Codecs::Texture) row_pitch: usize,
    pub(in crate::Codecs::Texture) elem_bytes: usize,
    pub(in crate::Codecs::Texture) z_off: usize,
    pub(in crate::Codecs::Texture) table: &'a SwizzleTable,
}


pub(in crate::Codecs::Texture) fn copy_run<const DETILE: bool>(
    src: &[u8],
    dst: &mut [u8],
    tiled: usize,
    linear: usize,
    len: usize,
) {
    let (from, to) = if DETILE {
        (tiled, linear)
    } else {
        (linear, tiled)
    };
    dst[to..][..len].copy_from_slice(&src[from..][..len]);
}


/// A row of equal runs is contiguous in linear memory. Treat it as a
/// slice of arrays so only the tiled chunk needs a bounds check per copy.
/// Use the byte ranges for irregular runs and the last run of each row.
pub(in crate::Codecs::Texture) fn copy_runs<const N: usize, const DETILE: bool>(
    src: &[u8],
    dst: &mut [u8],
    runs: &[(usize, usize, usize)],
    tiled_row: usize,
    linear_row: usize,
) {
    if N == 0 {
        for &(tiled, linear, len) in runs {
            copy_run::<DETILE>(src, dst, tiled_row + tiled, linear_row + linear, len);
        }
    } else if DETILE {
        let tiled = src.as_chunks::<N>().0;
        let linear = dst[linear_row..][..runs.len() * N].as_chunks_mut::<N>().0;
        for (out, &(offset, ..)) in linear.iter_mut().zip(runs) {
            *out = tiled[(tiled_row + offset) / N];
        }
    } else {
        let tiled = dst.as_chunks_mut::<N>().0;
        let linear = src[linear_row..][..runs.len() * N].as_chunks::<N>().0;
        for (input, &(offset, ..)) in linear.iter().zip(runs) {
            tiled[(tiled_row + offset) / N] = *input;
        }
    }
}


pub(in crate::Codecs::Texture) fn copy_block<const DETILE: bool>(
    src: &[u8],
    dst: &mut [u8],
    block: &BlockCopy<'_>,
    tile_w: usize,
    tile_h: usize,
    block_log2: u32,
) {
    let table = block.table;
    let full_cols = tile_w / table.run_elems;
    let rem_start = full_cols * table.run_elems;
    let mut ly = 0usize;

    if full_cols > 0 {
        let col_strips = &table.col_strips[..full_cols.min(table.col_strips.len())];
        let strip_ok = !col_strips.is_empty()
            && match table.strip {
                StripKind::Rows4x16 | StripKind::Rows2x32 => block.z_off.is_multiple_of(64),
                StripKind::Rows2x16 => block.z_off.is_multiple_of(32),
                StripKind::SingleRow => false,
            };
        if strip_ok {
            ly = match block_log2 {
                16 => copy_strips::<1024, 2048, DETILE>(src, dst, block, tile_h, col_strips),
                12 => copy_strips::<64, 128, DETILE>(src, dst, block, tile_h, col_strips),
                8 => copy_strips::<4, 8, DETILE>(src, dst, block, tile_h, col_strips),
                _ => 0,
            };
        }

        // Remaining rows (bottom edge or SingleRow patterns) in `run_bytes` chunks.
        let col_runs = &table.col_runs[..full_cols];
        let row_bytes = full_cols * table.run_bytes;
        while ly < tile_h {
            let yz = (table.axes[1][ly] as usize) | block.z_off;
            let lin_row = block.lin_base + ly * block.row_pitch;
            match table.run_bytes {
                32 => copy_row_runs::<32, DETILE>(
                    src,
                    dst,
                    block,
                    col_runs,
                    yz >> 5,
                    lin_row,
                    row_bytes,
                ),
                16 => copy_row_runs::<16, DETILE>(
                    src,
                    dst,
                    block,
                    col_runs,
                    yz >> 4,
                    lin_row,
                    row_bytes,
                ),
                8 => copy_row_runs::<8, DETILE>(
                    src,
                    dst,
                    block,
                    col_runs,
                    yz >> 3,
                    lin_row,
                    row_bytes,
                ),
                4 => copy_row_runs::<4, DETILE>(
                    src,
                    dst,
                    block,
                    col_runs,
                    yz >> 2,
                    lin_row,
                    row_bytes,
                ),
                // `swizzle_tables_select_coalesced_strips_for_all_thin_patterns`
                // checks every table a layout can select.
                other => unreachable!("run_bytes {other} is not 4, 8, 16 or 32"),
            }
            ly += 1;
        }
    }

    // Trailing partial-run elements on the rightmost column of an unaligned width.
    if rem_start < tile_w {
        for y in 0..tile_h {
            let yz = (table.axes[1][y] as usize) | block.z_off;
            let lin_row = block.lin_base + y * block.row_pitch;
            for x in rem_start..tile_w {
                let off = block.block_start + ((table.axes[0][x] as usize) | yz);
                copy_run::<DETILE>(
                    src,
                    dst,
                    off,
                    lin_row + x * block.elem_bytes,
                    block.elem_bytes,
                );
            }
        }
    }
}


pub(in crate::Codecs::Texture) fn copy_strips<const LINES64: usize, const CHUNKS32: usize, const DETILE: bool>(
    src: &[u8],
    dst: &mut [u8],
    block: &BlockCopy<'_>,
    tile_h: usize,
    col_strips: &[u16],
) -> usize {
    let table = block.table;
    let block_end = block.block_start + block.block_bytes;
    let mut ly = 0;
    match table.strip {
        StripKind::Rows4x16 => {
            let end = tile_h & !3;
            if DETILE {
                let tile64 = src[block.block_start..block_end].as_chunks::<64>().0;
                while ly < end {
                    let y_line = ((table.axes[1][ly] as usize) | block.z_off) >> 6;
                    detile_strip_4x16::<LINES64>(
                        tile64,
                        col_strips,
                        y_line,
                        &mut dst[block.lin_base + ly * block.row_pitch..],
                        block.row_pitch,
                    );
                    ly += 4;
                }
            } else {
                let tile64 = dst[block.block_start..block_end].as_chunks_mut::<64>().0;
                while ly < end {
                    let y_line = ((table.axes[1][ly] as usize) | block.z_off) >> 6;
                    tile_strip_4x16::<LINES64>(
                        tile64,
                        col_strips,
                        y_line,
                        &src[block.lin_base + ly * block.row_pitch..],
                        block.row_pitch,
                    );
                    ly += 4;
                }
            }
        }
        StripKind::Rows2x32 => {
            let end = tile_h & !1;
            if DETILE {
                let tile64 = src[block.block_start..block_end].as_chunks::<64>().0;
                while ly < end {
                    let y_line = ((table.axes[1][ly] as usize) | block.z_off) >> 6;
                    detile_strip_2::<64, 32, LINES64>(
                        tile64,
                        col_strips,
                        y_line,
                        &mut dst[block.lin_base + ly * block.row_pitch..],
                        block.row_pitch,
                    );
                    ly += 2;
                }
            } else {
                let tile64 = dst[block.block_start..block_end].as_chunks_mut::<64>().0;
                while ly < end {
                    let y_line = ((table.axes[1][ly] as usize) | block.z_off) >> 6;
                    tile_strip_2::<64, 32, LINES64>(
                        tile64,
                        col_strips,
                        y_line,
                        &src[block.lin_base + ly * block.row_pitch..],
                        block.row_pitch,
                    );
                    ly += 2;
                }
            }
        }
        StripKind::Rows2x16 => {
            let end = tile_h & !1;
            if DETILE {
                let tile32 = src[block.block_start..block_end].as_chunks::<32>().0;
                while ly < end {
                    let y_chunk = ((table.axes[1][ly] as usize) | block.z_off) >> 5;
                    detile_strip_2::<32, 16, CHUNKS32>(
                        tile32,
                        col_strips,
                        y_chunk,
                        &mut dst[block.lin_base + ly * block.row_pitch..],
                        block.row_pitch,
                    );
                    ly += 2;
                }
            } else {
                let tile32 = dst[block.block_start..block_end].as_chunks_mut::<32>().0;
                while ly < end {
                    let y_chunk = ((table.axes[1][ly] as usize) | block.z_off) >> 5;
                    tile_strip_2::<32, 16, CHUNKS32>(
                        tile32,
                        col_strips,
                        y_chunk,
                        &src[block.lin_base + ly * block.row_pitch..],
                        block.row_pitch,
                    );
                    ly += 2;
                }
            }
        }
        StripKind::SingleRow => {}
    }
    ly
}


#[inline(always)]
pub(in crate::Codecs::Texture) fn detile_strip_4x16<const BLOCK_LINES: usize>(
    tile64: &[[u8; 64]],
    col_strips: &[u16],
    y_line: usize,
    dst: &mut [u8],
    row_pitch: usize,
) {
    let mask = BLOCK_LINES - 1;
    let n = col_strips.len();
    let strip_bytes = n * 16;
    let (row0, rest) = dst.split_at_mut(row_pitch);
    let (row1, rest) = rest.split_at_mut(row_pitch);
    let (row2, row3) = rest.split_at_mut(row_pitch);
    let d0 = row0[..strip_bytes].as_chunks_mut::<16>().0;
    let d1 = row1[..strip_bytes].as_chunks_mut::<16>().0;
    let d2 = row2[..strip_bytes].as_chunks_mut::<16>().0;
    let d3 = row3[..strip_bytes].as_chunks_mut::<16>().0;
    assert!(tile64.len() == BLOCK_LINES);
    assert!(d0.len() == n && d1.len() == n && d2.len() == n && d3.len() == n);
    for i in 0..n {
        let idx = y_line | usize::from(col_strips[i]);
        debug_assert!(idx < BLOCK_LINES);
        let chunks = tile64[idx & mask].as_chunks::<16>().0;
        d0[i] = chunks[0];
        d1[i] = chunks[1];
        d2[i] = chunks[2];
        d3[i] = chunks[3];
    }
}


#[inline(always)]
pub(in crate::Codecs::Texture) fn tile_strip_4x16<const BLOCK_LINES: usize>(
    tile64: &mut [[u8; 64]],
    col_strips: &[u16],
    y_line: usize,
    src: &[u8],
    row_pitch: usize,
) {
    let mask = BLOCK_LINES - 1;
    let n = col_strips.len();
    let strip_bytes = n * 16;
    let s0 = src[..strip_bytes].as_chunks::<16>().0;
    let s1 = src[row_pitch..][..strip_bytes].as_chunks::<16>().0;
    let s2 = src[2 * row_pitch..][..strip_bytes].as_chunks::<16>().0;
    let s3 = src[3 * row_pitch..][..strip_bytes].as_chunks::<16>().0;
    assert!(tile64.len() == BLOCK_LINES);
    assert!(s0.len() == n && s1.len() == n && s2.len() == n && s3.len() == n);
    for i in 0..n {
        let idx = y_line | usize::from(col_strips[i]);
        debug_assert!(idx < BLOCK_LINES);
        let chunks = tile64[idx & mask].as_chunks_mut::<16>().0;
        chunks[0] = s0[i];
        chunks[1] = s1[i];
        chunks[2] = s2[i];
        chunks[3] = s3[i];
    }
}


#[inline(always)]
pub(in crate::Codecs::Texture) fn detile_strip_2<const STRIP: usize, const RUN: usize, const BLOCK_CHUNKS: usize>(
    tile: &[[u8; STRIP]],
    col_strips: &[u16],
    y_chunk: usize,
    dst: &mut [u8],
    row_pitch: usize,
) {
    let mask = BLOCK_CHUNKS - 1;
    let n = col_strips.len();
    let strip_bytes = n * RUN;
    let (row0, row1) = dst.split_at_mut(row_pitch);
    let d0 = row0[..strip_bytes].as_chunks_mut::<RUN>().0;
    let d1 = row1[..strip_bytes].as_chunks_mut::<RUN>().0;
    assert!(tile.len() == BLOCK_CHUNKS && d0.len() == n && d1.len() == n);
    for i in 0..n {
        let idx = y_chunk | usize::from(col_strips[i]);
        debug_assert!(idx < BLOCK_CHUNKS);
        let chunks = tile[idx & mask].as_chunks::<RUN>().0;
        d0[i] = chunks[0];
        d1[i] = chunks[1];
    }
}


#[inline(always)]
pub(in crate::Codecs::Texture) fn tile_strip_2<const STRIP: usize, const RUN: usize, const BLOCK_CHUNKS: usize>(
    tile: &mut [[u8; STRIP]],
    col_strips: &[u16],
    y_chunk: usize,
    src: &[u8],
    row_pitch: usize,
) {
    let mask = BLOCK_CHUNKS - 1;
    let n = col_strips.len();
    let strip_bytes = n * RUN;
    let s0 = src[..strip_bytes].as_chunks::<RUN>().0;
    let s1 = src[row_pitch..][..strip_bytes].as_chunks::<RUN>().0;
    assert!(tile.len() == BLOCK_CHUNKS && s0.len() == n && s1.len() == n);
    for i in 0..n {
        let idx = y_chunk | usize::from(col_strips[i]);
        debug_assert!(idx < BLOCK_CHUNKS);
        let chunks = tile[idx & mask].as_chunks_mut::<RUN>().0;
        chunks[0] = s0[i];
        chunks[1] = s1[i];
    }
}


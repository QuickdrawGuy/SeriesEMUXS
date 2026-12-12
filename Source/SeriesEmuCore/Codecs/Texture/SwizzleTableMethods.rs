use super::*;

/// A swizzle mode, by its hardware number (addrlib's `ADDR_SW_*` order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Swizzle(pub u32);


impl Swizzle {
    pub const LINEAR: Swizzle = Swizzle(0);
    pub const SW_256B_S: Swizzle = Swizzle(1);
    pub const SW_256B_D: Swizzle = Swizzle(2);
    pub const SW_4KB_S: Swizzle = Swizzle(5);
    pub const SW_4KB_D: Swizzle = Swizzle(6);
    pub const SW_64KB_S: Swizzle = Swizzle(9);
    pub const SW_64KB_D: Swizzle = Swizzle(10);
    pub const SW_64KB_S_T: Swizzle = Swizzle(17);
    pub const SW_64KB_D_T: Swizzle = Swizzle(18);
    pub const SW_4KB_S_X: Swizzle = Swizzle(21);
    pub const SW_4KB_D_X: Swizzle = Swizzle(22);
    pub const SW_4KB_R_X: Swizzle = Swizzle(23);
    pub const SW_64KB_Z_X: Swizzle = Swizzle(24);
    pub const SW_64KB_S_X: Swizzle = Swizzle(25);
    pub const SW_64KB_D_X: Swizzle = Swizzle(26);
    pub const SW_64KB_R_X: Swizzle = Swizzle(27);

    /// log2 of the block size in bytes (0 for linear); `None` for modes
    /// GFX10 does not have.
    pub fn block_log2(self) -> Option<u32> {
        Some(match self.0 {
            0 => 0,
            1 | 2 => 8,
            5 | 6 | 21..=23 => 12,
            9 | 10 | 17 | 18 | 24..=27 => 16,
            _ => return None,
        })
    }

    pub(in crate::Codecs::Texture) fn standard(self) -> bool {
        matches!(self.0, 1 | 5 | 9 | 17 | 21 | 25)
    }

    pub(in crate::Codecs::Texture) fn display(self) -> bool {
        matches!(self.0, 2 | 6 | 10 | 18 | 22 | 26)
    }

    pub(in crate::Codecs::Texture) fn z_order(self) -> bool {
        self.0 == 24
    }

    /// Pipe and bank XOR modes (`_T`, `_X`): their addresses depend on the
    /// GPU's pipe configuration.
    pub fn xor(self) -> bool {
        self.0 >= 16
    }
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    Tex1d,
    Tex2d,
    Tex3d,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The description makes no texture (zero size, bad element size, a
    /// mode this dimension cannot use, too many mips).
    Invalid,
    /// A valid layout whose addressing is not implemented here.
    Unsupported,
    /// A buffer is smaller than the layout or the rows need.
    TooSmall,
}


/// One plane of a texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Desc {
    pub dimension: Dimension,
    /// In texels.
    pub width: u32,
    pub height: u32,
    /// Depth of a 3D texture, else the array size.
    pub depth: u32,
    pub mips: u32,
    /// 1, 2, 4, 8 or 16.
    pub element_bytes: u32,
    /// Texels per element side: 1, or 4 for block compression.
    pub block: u32,
    pub samples: u32,
    pub swizzle: Swizzle,
}


/// Elements along one side of mip `mip`, as data and copies see it: texels
/// halve rounding down (to at least 1), then round up to whole elements.
pub(in crate::Codecs::Texture) fn dim(texels: u32, mip: u32, block: u32) -> u32 {
    (texels >> mip).max(1).div_ceil(block)
}


/// Elements along one side of mip `mip` for placement (padding, tail,
/// offsets): addrlib halves mip 0's elements rounding up, which can be one
/// more than [`dim`] for odd sizes.
pub(in crate::Codecs::Texture) fn padded_dim(texels: u32, mip: u32, block: u32) -> u32 {
    texels.max(1).div_ceil(block).div_ceil(1 << mip)
}


/// Where one mip lives inside a slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mip {
    /// Size in elements (depth 1 unless the texture is 3D).
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    /// Padded size in elements: whole blocks, or the tail's share of one.
    pub pitch: u32,
    pub rows: u32,
    pub depth_pitch: u32,
    /// Byte offset of its first block in the slice (0 in the tail).
    pub offset: u64,
    /// In the mip tail: byte offset inside the tail block and the element
    /// position the mip starts at.
    pub tail: Option<Tail>,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tail {
    pub offset: u32,
    pub x: u32,
    pub y: u32,
    pub z: u32,
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub desc: Desc,
    /// Block dimensions in elements (linear: the pitch alignment, 1, 1).
    pub block: [u32; 3],
    /// `log2(block[i])` cached for shift/mask coordinate math.
    pub(in crate::Codecs::Texture) block_log2: [u8; 3],
    /// 3D blocks span `block[2]` depth slices (GFX10 3D `S` and `D` modes).
    pub thick: bool,
    /// Array slices, depth slabs of `block[2]` slices (thick), or depth
    /// slices (thin and linear 3D).
    pub slices: u32,
    /// Bytes of one slice: its whole mip chain.
    pub slice_size: u64,
    pub size: u64,
    pub alignment: u64,
    /// The first mip in the tail; `mips.len()` without one.
    pub first_tail_mip: u32,
    pub mips: Vec<Mip>,
    /// Precomputed block-local byte offsets and strip plan; `None` for linear
    /// and unsupported modes.
    pub(in crate::Codecs::Texture) table: Option<TableRef>,
}


/// Coalesced multi-row strip geometry inside a macro-tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::Codecs::Texture) enum StripKind {
    /// 4 consecutive rows × 16 bytes form one contiguous 64-byte cache line
    /// (all 5 thin Standard `_S` element sizes, plus 2B and 4B Display `_D`).
    Rows4x16,
    /// 2 consecutive rows × 32 bytes form one contiguous 64-byte cache line
    /// (16B Display `_D`).
    Rows2x32,
    /// 2 consecutive rows × 16 bytes form one contiguous 32-byte chunk
    /// (8B Display `_D`).
    Rows2x16,
    /// One row at a time in `run_bytes` chunks.
    SingleRow,
}


/// Precomputed per-axis byte offsets and macro-tile copy plan for one
/// `(kind, element_log2, block_log2)` combination.
pub(in crate::Codecs::Texture) struct SwizzleTable {
    /// Byte offsets inside a block for coordinates along X, Y, and Z.
    pub(in crate::Codecs::Texture) axes: [Box<[u32]>; 3],
    /// Contiguous X run length in bytes (`4`, `8`, `16`, or `32`).
    pub(in crate::Codecs::Texture) run_bytes: usize,
    /// Elements per contiguous X run.
    pub(in crate::Codecs::Texture) run_elems: usize,
    /// Aligned X run byte offsets inside a macro-tile divided by `run_bytes`.
    pub(in crate::Codecs::Texture) col_runs: Box<[u16]>,
    /// Aligned X run byte offsets inside a macro-tile divided by 64 (`Rows4x16`,
    /// `Rows2x32`) or 32 (`Rows2x16`); empty for `SingleRow`.
    pub(in crate::Codecs::Texture) col_strips: Box<[u16]>,
    pub(in crate::Codecs::Texture) strip: StripKind,
}


#[derive(Clone, Copy)]
pub(in crate::Codecs::Texture) struct TableRef(pub(in crate::Codecs::Texture) &'static SwizzleTable);


impl PartialEq for TableRef {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}


impl Eq for TableRef {}


impl std::fmt::Debug for TableRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SwizzleTable")
            .field("run_bytes", &self.0.run_bytes)
            .field("strip", &self.0.strip)
            .finish()
    }
}


impl SwizzleTable {
    pub(in crate::Codecs::Texture) fn build(kind: usize, element_log2: u32, block_log2: u32) -> Self {
        let axes =
            pattern(kind, element_log2, block_log2).map(|bits| spread(&bits).into_boxed_slice());
        let elem_bytes = 1usize << element_log2;
        let bw = axes[0].len();
        let bh = axes[1].len();
        let mut run_elems = 1usize;
        while run_elems * 2 <= bw && axes[0][run_elems] as usize == run_elems * elem_bytes {
            run_elems *= 2;
        }
        let mut run_bytes = run_elems * elem_bytes;
        let runs_valid = run_bytes.is_power_of_two()
            && matches!(run_bytes, 4 | 8 | 16 | 32)
            && bw.is_multiple_of(run_elems)
            && (0..bw / run_elems).all(|c| {
                let base = axes[0][c * run_elems];
                (base as usize).is_multiple_of(run_bytes)
                    && (0..run_elems)
                        .all(|k| axes[0][c * run_elems + k] == base + (k * elem_bytes) as u32)
            })
            && axes[1]
                .iter()
                .all(|&o| (o as usize).is_multiple_of(run_bytes))
            && axes[2]
                .iter()
                .all(|&o| (o as usize).is_multiple_of(run_bytes));
        if !runs_valid {
            run_elems = 1;
            run_bytes = elem_bytes;
        }
        let col_runs: Box<[u16]> = (0..bw / run_elems)
            .map(|c| (axes[0][c * run_elems] as usize / run_bytes) as u16)
            .collect();

        let matches_strip = |rows: usize, strip_bytes: usize| {
            runs_valid
                && run_bytes * rows == strip_bytes
                && bh >= rows
                && bh.is_multiple_of(rows)
                && axes[0]
                    .iter()
                    .step_by(run_elems)
                    .all(|&o| (o as usize).is_multiple_of(strip_bytes))
                && (0..bh).step_by(rows).all(|y| {
                    let base = axes[1][y];
                    (base as usize).is_multiple_of(strip_bytes)
                        && (1..rows).all(|k| axes[1][y + k] == base + (k * run_bytes) as u32)
                })
        };
        let (strip, strip_div) = if run_bytes == 16 && matches_strip(4, 64) {
            (StripKind::Rows4x16, 64)
        } else if run_bytes == 32 && matches_strip(2, 64) {
            (StripKind::Rows2x32, 64)
        } else if run_bytes == 16 && matches_strip(2, 32) {
            (StripKind::Rows2x16, 32)
        } else {
            (StripKind::SingleRow, 0)
        };
        let col_strips: Box<[u16]> = if strip_div != 0 {
            (0..bw / run_elems)
                .map(|c| (axes[0][c * run_elems] as usize / strip_div) as u16)
                .collect()
        } else {
            Box::from([])
        };
        Self {
            axes,
            run_bytes,
            run_elems,
            col_runs,
            col_strips,
            strip,
        }
    }
}


/// All 3 kinds × 5 element sizes × 3 block sizes (256 B, 4 KiB, 64 KiB).
pub(in crate::Codecs::Texture) static SWIZZLE_TABLES: LazyLock<[[[SwizzleTable; 3]; 5]; 3]> = LazyLock::new(|| {
    std::array::from_fn(|kind| {
        std::array::from_fn(|elem_log2| {
            std::array::from_fn(|block_idx| {
                SwizzleTable::build(kind, elem_log2 as u32, 8 + 4 * block_idx as u32)
            })
        })
    })
});


pub(in crate::Codecs::Texture) fn swizzle_table(kind: usize, element_log2: u32, block_log2: u32) -> TableRef {
    let block_idx = ((block_log2 - 8) / 4) as usize;
    TableRef(&SWIZZLE_TABLES[kind][element_log2 as usize][block_idx])
}


/// Micro tile (256 bytes) patterns by log2 of the element size: for each
/// address bit, the element coordinate bit it takes (`x0`, `y1`, `z0`...),
/// `--` for the bits inside an element. Thin `S`, thin `D`, thick `S`
/// (also the `D` 3D modes). From addrlib's `GFX10_SW_256_S_RBPLUS`,
/// `GFX10_SW_256_D_RBPLUS` and `GFX10_SW_4K_S3_RBPLUS` patterns; the larger
/// blocks add bits Y, X (thin) or Y, X, Z (thick) in turn.
pub(in crate::Codecs::Texture) const MICRO: [[&[u8; 16]; 5]; 3] = [
    [
        b"x0x1x2x3y0y1y2y3",
        b"--x0x1x2y0y1y2x3",
        b"----x0x1y0y1y2x2",
        b"------x0y0y1x1x2",
        b"--------y0y1x0x1",
    ],
    [
        b"x0x1x2y1y0y2x3y3",
        b"--x0x1x2y0y1y2x3",
        b"----x0x1y0y1x2y2",
        b"------x0y0x1x2y1",
        b"--------x0y0x1y1",
    ],
    [
        b"x0x1z0y0z1y1x2z2",
        b"--x0z0y0z1y1x1z2",
        b"----x0y0z0y1x1z1",
        b"------x0z0y0x1z1",
        b"--------z0y0x0z1",
    ],
];


/// For each axis, the address bit each coordinate bit lands on.
pub(in crate::Codecs::Texture) fn pattern(kind: usize, element_log2: u32, block_log2: u32) -> [Vec<u32>; 3] {
    let mut axes: [Vec<u32>; 3] = Default::default();
    let micro = MICRO[kind][element_log2 as usize];
    for bit in 0..8u32 {
        let (axis, index) = (micro[2 * bit as usize], micro[2 * bit as usize + 1]);
        let axis = match axis {
            b'x' => 0,
            b'y' => 1,
            b'z' => 2,
            _ => continue,
        };
        let index = usize::from(index - b'0');
        let to = &mut axes[axis];
        if to.len() <= index {
            to.resize(index + 1, 0);
        }
        to[index] = bit;
    }
    let order: &[usize] = if kind == 2 { &[1, 0, 2] } else { &[1, 0] };
    for (bit, axis) in (8..block_log2).zip(order.iter().cycle()) {
        axes[*axis].push(bit);
    }
    axes
}


/// Byte offsets inside a block for coordinates 0..2^bits of one axis.
pub(in crate::Codecs::Texture) fn spread(bits: &[u32]) -> Vec<u32> {
    (0..1u32 << bits.len())
        .map(|c| {
            bits.iter()
                .enumerate()
                .map(|(i, &to)| ((c >> i) & 1) << to)
                .sum()
        })
        .collect()
}


pub(in crate::Codecs::Texture) const MAX_MIPS: u32 = 16;


/// The largest width, height and depth (or array size) accepted, in texels.
/// GFX10's image descriptors hold at most 16384 texels per side, so no
/// texture the GPU can use is refused. The bound also keeps every size
/// computed below within `u64` (and its `u32` steps), which unchecked
/// values from a title would otherwise overflow.
pub(in crate::Codecs::Texture) const MAX_EXTENT: u32 = 1 << 14;


/// 256-byte micro tile dimensions by log2 element size, 2D and 3D.
pub(in crate::Codecs::Texture) const BLOCK_256_2D: [[u32; 2]; 5] = [[16, 16], [16, 8], [8, 8], [8, 4], [4, 4]];

pub(in crate::Codecs::Texture) const BLOCK_256_3D: [[u32; 3]; 5] = [[8, 4, 8], [4, 4, 8], [4, 4, 4], [4, 2, 4], [2, 2, 4]];

pub(in crate::Codecs::Texture) const BLOCK_1K_3D: [[u32; 3]; 5] = [[16, 8, 8], [8, 8, 8], [8, 8, 4], [8, 4, 4], [4, 4, 4]];


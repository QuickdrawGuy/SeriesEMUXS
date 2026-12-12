use super::*;

pub(in crate::Icons) const TAG: &[u8] = b"platform_xbsx.input_icons.Main_Button_30";

pub(in crate::Icons) const MAX_STREAM_READ: usize = 256 * 1024;

pub(in crate::Icons) const BACKUP_MAGIC: &[u8; 8] = b"SEMUICO1";

pub(in crate::Icons) const TW: f32 = 20.0; // twips per unit (0..64 coordinate space)

pub(in crate::Icons) const WHITE: [u8; 3] = [255, 255, 255];

pub(in crate::Icons) const BLACK: [u8; 3] = [0, 0, 0];

pub(in crate::Icons) const GRAY: [u8; 3] = [103, 103, 103];

#[derive(Clone, Debug)]
pub(crate) struct IconBackup {
    pub offset: u64,
    pub compressed: Vec<u8>,
}

pub(crate) fn backup_file_path() -> PathBuf {
    if let Some(dir) = SeriesEmuCore::System::AppPaths::ConfigDir() {
        let _ = std::fs::create_dir_all(&dir);
        return dir.join("XboxIcons.bak");
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("XboxIcons.bak")))
        .unwrap_or_else(|| PathBuf::from("XboxIcons.bak"))
}

pub(crate) fn data_rpf_from_exe(exe_path: &str) -> Option<PathBuf> {
    let p = Path::new(exe_path.trim());
    let dir = p.parent()?;
    let candidate = dir.join("data.rpf");
    candidate.exists().then_some(candidate)
}

pub(in crate::Icons) fn inflate_at(buf: &[u8]) -> Option<(Vec<u8>, usize)> {
    let mut decomp = Decompress::new(true);
    let mut out = Vec::with_capacity(65536);
    let mut chunk = [0u8; 16384];
    let mut in_pos = 0usize;
    loop {
        let before_in = decomp.total_in();
        let before_out = decomp.total_out();
        let status = decomp
            .decompress(&buf[in_pos..], &mut chunk, FlushDecompress::None)
            .ok()?;
        let produced = (decomp.total_out() - before_out) as usize;
        let consumed = (decomp.total_in() - before_in) as usize;
        out.extend_from_slice(&chunk[..produced]);
        in_pos += consumed;
        match status {
            Status::StreamEnd => return Some((out, decomp.total_in() as usize)),
            Status::Ok if consumed == 0 && produced == 0 => return None,
            Status::BufError if produced == 0 => return None,
            _ => {
                if out.len() > 8 * 1024 * 1024 {
                    return None;
                }
            }
        }
    }
}

pub(in crate::Icons) fn is_zlib_hdr(b0: u8, b1: u8) -> bool {
    b0 == 0x78 && matches!(b1, 0x01 | 0x5E | 0x9C | 0xDA)
}

pub(crate) fn find_icons_stream(rpf_path: &Path) -> Result<IconBackup> {
    let mut file = File::open(rpf_path).with_context(|| format!("opening {}", rpf_path.display()))?;
    let total_len = file.metadata()?.len();
    if total_len < 16 {
        bail!("data.rpf is too small");
    }
    let mut hdr = [0u8; 8];
    file.read_exact(&mut hdr)?;
    let toc_end = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as u64;
    let mut pos = (toc_end + 15) & !15;

    const CHUNK: usize = 4 << 20;
    const OVERLAP: usize = MAX_STREAM_READ;
    let mut buf = vec![0u8; CHUNK + OVERLAP];

    while pos < total_len {
        file.seek(SeekFrom::Start(pos))?;
        let to_read = ((total_len - pos) as usize).min(buf.len());
        let mut read_total = 0;
        while read_total < to_read {
            let n = file.read(&mut buf[read_total..to_read])?;
            if n == 0 {
                break;
            }
            read_total += n;
        }
        if read_total < 16 {
            break;
        }
        let scan_end = if pos + (read_total as u64) < total_len {
            read_total.saturating_sub(OVERLAP)
        } else {
            read_total.saturating_sub(16)
        };

        let mut i = 0usize;
        while i < scan_end {
            if is_zlib_hdr(buf[i], buf[i + 1]) {
                let slice_end = (i + MAX_STREAM_READ).min(read_total);
                if let Some((out, used)) = inflate_at(&buf[i..slice_end]) {
                    if out.len() >= 16
                        && (out.starts_with(b"GFX") || out.starts_with(b"CFX"))
                        && out.windows(TAG.len()).any(|w| w == TAG)
                    {
                        return Ok(IconBackup {
                            offset: pos + i as u64,
                            compressed: buf[i..i + used].to_vec(),
                        });
                    }
                }
            }
            i += 16;
        }
        pos += scan_end.max(16) as u64;
    }

    bail!("Could not find input_icons.gfx stream in {}", rpf_path.display())
}

pub(crate) fn save_backup(b: &IconBackup) -> Result<PathBuf> {
    let path = backup_file_path();
    let mut f = File::create(&path)?;
    f.write_all(BACKUP_MAGIC)?;
    f.write_all(&b.offset.to_le_bytes())?;
    f.write_all(&(b.compressed.len() as u32).to_le_bytes())?;
    f.write_all(&b.compressed)?;
    Ok(path)
}

pub(crate) fn load_backup() -> Result<IconBackup> {
    let path = backup_file_path();
    let mut f = File::open(&path).with_context(|| format!("No Xbox icon backup at {}", path.display()))?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic)?;
    if &magic != BACKUP_MAGIC && &magic != SeriesEmuCore::System::LegacyMigration::LEGACY_ICON_MAGIC {
        bail!("Invalid backup file header");
    }
    let mut off_b = [0u8; 8];
    let mut len_b = [0u8; 4];
    f.read_exact(&mut off_b)?;
    f.read_exact(&mut len_b)?;
    let offset = u64::from_le_bytes(off_b);
    let len = u32::from_le_bytes(len_b) as usize;
    let mut compressed = vec![0u8; len];
    f.read_exact(&mut compressed)?;
    Ok(IconBackup { offset, compressed })
}

pub(crate) fn ensure_backup(rpf_path: &Path) -> Result<IconBackup> {
    if let Ok(b) = load_backup() {
        return Ok(b);
    }
    let found = find_icons_stream(rpf_path)?;
    save_backup(&found)?;
    Ok(found)
}

pub(crate) fn restore_xbox_icons(rpf_path: &Path) -> Result<String> {
    let backup = load_backup()?;
    let mut f = OpenOptions::new().read(true).write(true).open(rpf_path)?;
    f.seek(SeekFrom::Start(backup.offset))?;
    f.write_all(&backup.compressed)?;
    f.flush()?;
    Ok(format!(
        "Restored original Xbox icons ({} B at 0x{:x}).",
        backup.compressed.len(),
        backup.offset
    ))
}

// ============================================================================
// Pure-Rust Scaleform SWF DefineShape3 & PC Icon Generator
// ============================================================================

pub(in crate::Icons) struct BitW {
    pub(in crate::Icons) bits: Vec<u8>,
}

impl BitW {
    pub(in crate::Icons) fn new() -> Self {
        Self { bits: Vec::with_capacity(256) }
    }
    pub(in crate::Icons) fn u(&mut self, v: u32, n: usize) {
        for i in (0..n).rev() {
            self.bits.push(((v >> i) & 1) as u8);
        }
    }
    pub(in crate::Icons) fn s(&mut self, v: i32, n: usize) {
        let mask = if n >= 32 { u32::MAX } else { (1u32 << n) - 1 };
        self.u((v as u32) & mask, n);
    }
    pub(in crate::Icons) fn finish(mut self) -> Vec<u8> {
        while !self.bits.len().is_multiple_of(8) {
            self.bits.push(0);
        }
        let mut out = Vec::with_capacity(self.bits.len() / 8);
        for chunk in self.bits.chunks_exact(8) {
            let mut b = 0u8;
            for &bit in chunk {
                b = (b << 1) | bit;
            }
            out.push(b);
        }
        out
    }
}

pub(in crate::Icons) fn sbits(vals: &[i32]) -> usize {
    let mut m = 0i32;
    for &v in vals {
        let a = if v < 0 { !v } else { v };
        m = m.max(a);
    }
    if m == 0 {
        1
    } else {
        (32 - m.leading_zeros() as usize) + 1
    }
}

pub(in crate::Icons) fn rect_bytes(xmin: i32, xmax: i32, ymin: i32, ymax: i32) -> Vec<u8> {
    let n = sbits(&[xmin, xmax, ymin, ymax]);
    let mut w = BitW::new();
    w.u(n as u32, 5);
    w.s(xmin, n);
    w.s(xmax, n);
    w.s(ymin, n);
    w.s(ymax, n);
    w.finish()
}

pub(in crate::Icons) fn swf_tag(code: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 6);
    if body.len() < 0x3F && code != 32 && code != 39 {
        let h = (code << 6) | (body.len() as u16);
        out.extend_from_slice(&h.to_le_bytes());
    } else {
        let h = (code << 6) | 0x3F;
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(body);
    out
}

#[derive(Clone)]
pub(in crate::Icons) struct Subpath {
    pub(in crate::Icons) start: (f32, f32),
    pub(in crate::Icons) segs: Vec<(Option<(f32, f32)>, (f32, f32))>,
    pub(in crate::Icons) closed: bool,
}

#[derive(Clone)]
pub(in crate::Icons) struct ShapeSpec {
    pub(in crate::Icons) subs: Vec<Subpath>,
    pub(in crate::Icons) fill: Option<[u8; 3]>,
    pub(in crate::Icons) stroke: Option<[u8; 3]>,
    pub(in crate::Icons) sw: f32,
}

pub(in crate::Icons) fn tw(p: (f32, f32)) -> (i32, i32) {
    ((p.0 * TW).round() as i32, (p.1 * TW).round() as i32)
}

pub(in crate::Icons) fn signed_area(pts: &[(i32, i32)]) -> f64 {
    let mut a = 0.0;
    let n = pts.len();
    for i in 0..n {
        let p0 = pts[(i + n - 1) % n];
        let p1 = pts[i];
        a += (p0.0 as f64) * (p1.1 as f64) - (p0.1 as f64) * (p1.0 as f64);
    }
    a * 0.5
}

pub(in crate::Icons) fn build_shape_tag(sid: u16, spec: &ShapeSpec) -> Vec<u8> {
    let mut tsubs: Vec<((i32, i32), Vec<(Option<(i32, i32)>, (i32, i32))>, bool)> = spec
        .subs
        .iter()
        .map(|s| {
            let s0 = tw(s.start);
            let segs = s.segs.iter().map(|&(c, p)| (c.map(tw), tw(p))).collect();
            (s0, segs, s.closed)
        })
        .collect();

    if spec.fill.is_some() {
        for (s0, segs, closed) in &mut tsubs {
            if !*closed {
                continue;
            }
            let mut pts = vec![*s0];
            for &(c, p) in segs.iter() {
                if let Some(cp) = c {
                    pts.push(cp);
                }
                pts.push(p);
            }
            if signed_area(&pts) < 0.0 {
                // Reverse winding to clockwise for fillStyle0
                let mut all_pts = vec![*s0];
                let mut ctrls = Vec::with_capacity(segs.len());
                for &(c, p) in segs.iter() {
                    ctrls.push(c);
                    all_pts.push(p);
                }
                let new_start = *all_pts.last().unwrap();
                let mut new_segs = Vec::with_capacity(segs.len());
                for i in (0..segs.len()).rev() {
                    new_segs.push((ctrls[i], all_pts[i]));
                }
                *s0 = new_start;
                *segs = new_segs;
            }
        }
    }

    let lw = if spec.stroke.is_some() {
        (spec.sw * TW).round() as i32
    } else {
        0
    };
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    for (s0, segs, _) in &tsubs {
        for &(x, y) in std::iter::once(s0)
            .chain(segs.iter().flat_map(|(c, p)| c.iter().chain(std::iter::once(p))))
        {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let h = lw / 2;
    let mut body = Vec::new();
    body.extend_from_slice(&sid.to_le_bytes());
    body.extend_from_slice(&rect_bytes(min_x - h, max_x + h, min_y - h, max_y + h));

    if let Some(rgb) = spec.fill {
        body.push(1);
        body.push(0x00);
        body.extend_from_slice(&rgb);
        body.push(0xFF);
    } else {
        body.push(0);
    }
    if let Some(rgb) = spec.stroke {
        body.push(1);
        body.extend_from_slice(&(lw as u16).to_le_bytes());
        body.extend_from_slice(&rgb);
        body.push(0xFF);
    } else {
        body.push(0);
    }

    let nf = usize::from(spec.fill.is_some());
    let nl = usize::from(spec.stroke.is_some());
    let mut w = BitW::new();
    w.u(nf as u32, 4);
    w.u(nl as u32, 4);

    let mut first = true;
    for (s0, segs, _) in &tsubs {
        w.u(0, 1); // non-edge
        w.u(0, 1); // StateNewStyles
        w.u(u32::from(first && nl > 0), 1);
        w.u(0, 1); // StateFillStyle1
        w.u(u32::from(first && nf > 0), 1);
        w.u(1, 1); // StateMoveTo
        let n = sbits(&[s0.0, s0.1]);
        w.u(n as u32, 5);
        w.s(s0.0, n);
        w.s(s0.1, n);
        if first && nf > 0 {
            w.u(1, nf);
        }
        if first && nl > 0 {
            w.u(1, nl);
        }
        first = false;
        let mut cur = *s0;
        for &(c, p) in segs {
            if let Some(cp) = c {
                let (cx, cy) = (cp.0 - cur.0, cp.1 - cur.1);
                let (ax, ay) = (p.0 - cp.0, p.1 - cp.1);
                let n = sbits(&[cx, cy, ax, ay]).max(2);
                w.u(1, 1);
                w.u(0, 1);
                w.u((n - 2) as u32, 4);
                w.s(cx, n);
                w.s(cy, n);
                w.s(ax, n);
                w.s(ay, n);
            } else {
                let (dx, dy) = (p.0 - cur.0, p.1 - cur.1);
                if dx == 0 && dy == 0 {
                    continue;
                }
                let n = sbits(&[dx, dy]).max(2);
                w.u(1, 1);
                w.u(1, 1);
                w.u((n - 2) as u32, 4);
                if dx != 0 && dy != 0 {
                    w.u(1, 1);
                    w.s(dx, n);
                    w.s(dy, n);
                } else {
                    w.u(0, 1);
                    w.u(u32::from(dx == 0), 1);
                    w.s(if dx == 0 { dy } else { dx }, n);
                }
            }
            cur = p;
        }
    }
    w.u(0, 6); // EndShapeRecord
    body.extend_from_slice(&w.finish());
    swf_tag(32, &body)
}

pub(in crate::Icons) fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32, fill: [u8; 3], stroke: [u8; 3], sw: f32) -> ShapeSpec {
    let r = r.min(w * 0.5).min(h * 0.5);
    let sub = Subpath {
        start: (x + r, y),
        segs: vec![
            (None, (x + w - r, y)),
            (Some((x + w, y)), (x + w, y + r)),
            (None, (x + w, y + h - r)),
            (Some((x + w, y + h)), (x + w - r, y + h)),
            (None, (x + r, y + h)),
            (Some((x, y + h)), (x, y + h - r)),
            (None, (x, y + r)),
            (Some((x, y)), (x + r, y)),
        ],
        closed: true,
    };
    ShapeSpec {
        subs: vec![sub],
        fill: Some(fill),
        stroke: Some(stroke),
        sw,
    }
}

pub(in crate::Icons) fn tri_shape(cx: f32, cy: f32, dir: &str, a: f32, b: f32, fill: [u8; 3], stroke: Option<[u8; 3]>, sw: f32) -> ShapeSpec {
    let pts = match dir {
        "up" => [(cx, cy - b), (cx + a, cy + b), (cx - a, cy + b)],
        "down" => [(cx, cy + b), (cx - a, cy - b), (cx + a, cy - b)],
        "left" => [(cx - b, cy), (cx + b, cy - a), (cx + b, cy + a)],
        _ => [(cx + b, cy), (cx - b, cy + a), (cx - b, cy - a)],
    };
    ShapeSpec {
        subs: vec![Subpath {
            start: pts[0],
            segs: vec![(None, pts[1]), (None, pts[2]), (None, pts[0])],
            closed: true,
        }],
        fill: Some(fill),
        stroke,
        sw,
    }
}

/// Clean geometric stroke glyphs in normalized 0..1 x 0..1 coordinates.
pub(in crate::Icons) fn glyph_strokes(ch: char) -> Vec<Vec<(f32, f32)>> {
    match ch.to_ascii_uppercase() {
        'A' => vec![vec![(0.0, 1.0), (0.5, 0.0), (1.0, 1.0)], vec![(0.2, 0.68), (0.8, 0.68)]],
        'B' => vec![vec![(0.0, 1.0), (0.0, 0.0), (0.75, 0.0), (0.9, 0.25), (0.7, 0.5), (0.0, 0.5)], vec![(0.7, 0.5), (0.95, 0.75), (0.75, 1.0), (0.0, 1.0)]],
        'C' => vec![vec![(0.95, 0.18), (0.6, 0.0), (0.15, 0.2), (0.0, 0.5), (0.15, 0.8), (0.6, 1.0), (0.95, 0.82)]],
        'D' => vec![vec![(0.0, 1.0), (0.0, 0.0), (0.65, 0.0), (0.95, 0.3), (0.95, 0.7), (0.65, 1.0), (0.0, 1.0)]],
        'E' => vec![vec![(0.95, 0.0), (0.0, 0.0), (0.0, 1.0), (0.95, 1.0)], vec![(0.0, 0.5), (0.75, 0.5)]],
        'F' => vec![vec![(0.95, 0.0), (0.0, 0.0), (0.0, 1.0)], vec![(0.0, 0.5), (0.75, 0.5)]],
        'H' => vec![vec![(0.0, 0.0), (0.0, 1.0)], vec![(1.0, 0.0), (1.0, 1.0)], vec![(0.0, 0.5), (1.0, 0.5)]],
        'I' => vec![vec![(0.5, 0.0), (0.5, 1.0)], vec![(0.2, 0.0), (0.8, 0.0)], vec![(0.2, 1.0), (0.8, 1.0)]],
        'L' => vec![vec![(0.1, 0.0), (0.1, 1.0), (0.95, 1.0)]],
        'P' => vec![vec![(0.0, 1.0), (0.0, 0.0), (0.75, 0.0), (0.95, 0.25), (0.75, 0.55), (0.0, 0.55)]],
        'Q' => vec![vec![(0.5, 0.0), (0.95, 0.3), (0.95, 0.7), (0.5, 1.0), (0.05, 0.7), (0.05, 0.3), (0.5, 0.0)], vec![(0.6, 0.65), (1.0, 1.05)]],
        'R' => vec![vec![(0.0, 1.0), (0.0, 0.0), (0.75, 0.0), (0.95, 0.25), (0.75, 0.52), (0.0, 0.52)], vec![(0.5, 0.52), (0.95, 1.0)]],
        'S' => vec![vec![(0.95, 0.15), (0.55, 0.0), (0.1, 0.18), (0.15, 0.42), (0.85, 0.58), (0.95, 0.82), (0.5, 1.0), (0.05, 0.85)]],
        'T' => vec![vec![(0.0, 0.0), (1.0, 0.0)], vec![(0.5, 0.0), (0.5, 1.0)]],
        'V' => vec![vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]],
        'W' => vec![vec![(0.0, 0.0), (0.22, 1.0), (0.5, 0.35), (0.78, 1.0), (1.0, 0.0)]],
        _ => vec![],
    }
}

pub(in crate::Icons) fn text_shapes(cx: f32, cy: f32, label: &str, h: f32, sw: f32) -> Vec<ShapeSpec> {
    let chars: Vec<char> = label.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let cw = h * 0.62;
    let gap = h * 0.22;
    let total_w = (chars.len() as f32) * cw + ((chars.len() - 1) as f32) * gap;
    let x0 = cx - total_w * 0.5;
    let y0 = cy - h * 0.5;

    let mut subs = Vec::new();
    for (idx, ch) in chars.into_iter().enumerate() {
        let ox = x0 + (idx as f32) * (cw + gap);
        for stroke in glyph_strokes(ch) {
            if stroke.len() < 2 {
                continue;
            }
            let start = (ox + stroke[0].0 * cw, y0 + stroke[0].1 * h);
            let segs = stroke[1..]
                .iter()
                .map(|&(px, py)| (None, (ox + px * cw, y0 + py * h)))
                .collect();
            subs.push(Subpath { start, segs, closed: false });
        }
    }
    if subs.is_empty() {
        return Vec::new();
    }
    vec![ShapeSpec {
        subs,
        fill: None,
        stroke: Some(BLACK),
        sw,
    }]
}

pub(in crate::Icons) fn keycap(label: &str, wide: bool) -> Vec<ShapeSpec> {
    let mut out = Vec::new();
    if wide {
        out.push(rounded_rect(1.5, 9.5, 61.0, 45.0, 9.0, WHITE, BLACK, 3.0));
        let h = if label.len() >= 5 { 13.5 } else if label.len() == 4 { 15.5 } else { 18.0 };
        out.extend(text_shapes(32.0, 32.0, label, h, 3.6));
    } else {
        out.push(rounded_rect(1.5, 1.5, 61.0, 61.0, 12.0, WHITE, BLACK, 3.0));
        out.extend(text_shapes(32.0, 32.0, label, 24.0, 4.8));
    }
    out
}

pub(in crate::Icons) fn keycap_arrow(dir: &str) -> Vec<ShapeSpec> {
    vec![
        rounded_rect(1.5, 1.5, 61.0, 61.0, 12.0, WHITE, BLACK, 3.0),
        tri_shape(32.0, 32.0, dir, 13.0, 11.0, BLACK, None, 0.0),
    ]
}

use super::*;

pub(in crate::Icons) fn t_cluster(labels: [&str; 4], active: &[&str], arrows: bool) -> Vec<ShapeSpec> {
    let mut out = Vec::new();
    let mini = 21.0;
    let gap = 2.0;
    let top_x = 32.0 - mini * 0.5;
    let top_y = 11.0;
    let bot_y = top_y + mini + gap;
    let dirs = ["up", "left", "down", "right"];
    let coords = [
        (top_x, top_y),
        (top_x - mini - gap, bot_y),
        (top_x, bot_y),
        (top_x + mini + gap, bot_y),
    ];
    for i in 0..4 {
        let on = active.is_empty() || active.contains(&dirs[i]);
        let fill = if on { WHITE } else { GRAY };
        let (x, y) = coords[i];
        out.push(rounded_rect(x, y, mini, mini, 4.5, fill, BLACK, 2.4));
        if arrows {
            out.push(tri_shape(x + mini * 0.5, y + mini * 0.5, dirs[i], 5.5, 4.5, BLACK, None, 0.0));
        } else {
            out.extend(text_shapes(x + mini * 0.5, y + mini * 0.5, labels[i], 10.5, 2.4));
        }
    }
    out
}

pub(in crate::Icons) fn mouse_icon(highlight: Option<&str>, arrows: &[&str]) -> Vec<ShapeSpec> {
    let mut out = Vec::new();
    // Main mouse body
    out.push(rounded_rect(14.0, 4.0, 36.0, 56.0, 17.0, GRAY, BLACK, 3.0));
    // Left button
    let lfill = if highlight == Some("left") || highlight.is_none() { WHITE } else { GRAY };
    out.push(rounded_rect(14.0, 4.0, 18.0, 26.0, 9.0, lfill, BLACK, 2.8));
    // Right button
    let rfill = if highlight == Some("right") || highlight.is_none() { WHITE } else { GRAY };
    out.push(rounded_rect(32.0, 4.0, 18.0, 26.0, 9.0, rfill, BLACK, 2.8));
    // Scroll wheel
    out.push(rounded_rect(29.5, 11.0, 5.0, 11.0, 2.5, BLACK, BLACK, 1.0));
    // Directional arrows around mouse
    for &d in arrows {
        let (cx, cy) = match d {
            "up" => (32.0, -4.0),
            "down" => (32.0, 68.0),
            "left" => (4.0, 32.0),
            _ => (60.0, 32.0),
        };
        out.push(tri_shape(cx, cy, d, 8.0, 5.5, WHITE, Some(BLACK), 2.2));
    }
    out
}

pub(in crate::Icons) fn design_for_button(n: u32) -> Option<Vec<ShapeSpec>> {
    Some(match n {
        4 => keycap_arrow("up"),
        5 => keycap_arrow("down"),
        6 => keycap_arrow("left"),
        7 => keycap_arrow("right"),
        8 => t_cluster(["", "", "", ""], &["none"], true),
        9 => t_cluster(["", "", "", ""], &[], true),
        10 => t_cluster(["", "", "", ""], &["up", "down"], true),
        11 => t_cluster(["", "", "", ""], &["left", "right"], true),
        12 => keycap("W", false),
        13 => keycap("S", false),
        14 => keycap("A", false),
        15 => keycap("D", false),
        16 => keycap("CTRL", true),
        17 | 20 | 58 => t_cluster(["W", "A", "S", "D"], &[], false),
        18 => t_cluster(["W", "A", "S", "D"], &["up", "down"], false),
        19 => t_cluster(["W", "A", "S", "D"], &["left", "right"], false),
        21 => mouse_icon(None, &["up"]),
        22 => mouse_icon(None, &["down"]),
        23 => mouse_icon(None, &["left"]),
        24 => mouse_icon(None, &["right"]),
        25 => keycap("C", false),
        26 => mouse_icon(None, &[]),
        27 => mouse_icon(None, &["up", "down"]),
        28 => mouse_icon(None, &["left", "right"]),
        29 | 59 => mouse_icon(None, &["up", "down", "left", "right"]),
        30 => keycap("SHIFT", true),
        31 => keycap("R", false),
        32 => keycap("SPACE", true),
        33 => keycap("F", false),
        34 => keycap("TAB", true),
        35 => mouse_icon(Some("right"), &[]),
        36 => keycap("Q", false),
        37 => mouse_icon(Some("left"), &[]),
        38 => keycap("ESC", true),
        39 => keycap("V", false),
        _ => return None,
    })
}

pub(in crate::Icons) fn read_swf_tags(d: &[u8], mut pos: usize) -> Vec<(u16, usize, usize, usize)> {
    let mut out = Vec::new();
    while pos + 2 <= d.len() {
        let tag_start = pos;
        let h = u16::from_le_bytes([d[pos], d[pos + 1]]);
        let code = h >> 6;
        let mut ln = (h & 0x3F) as usize;
        pos += 2;
        if ln == 0x3F {
            if pos + 4 > d.len() {
                break;
            }
            ln = u32::from_le_bytes([d[pos], d[pos + 1], d[pos + 2], d[pos + 3]]) as usize;
            pos += 4;
        }
        let body_start = pos;
        let end = (pos + ln).min(d.len());
        out.push((code, tag_start, body_start, end));
        pos = end;
        if code == 0 {
            break;
        }
    }
    out
}

pub(in crate::Icons) fn rebuild_pc_gfx(orig_gfx: &[u8]) -> Result<Vec<u8>> {
    let d: Vec<u8> = if orig_gfx.starts_with(b"CFX") {
        let (uncomp, _) = inflate_at(&orig_gfx[8..]).context("decompressing CFX movie")?;
        let mut v = Vec::with_capacity(8 + uncomp.len());
        v.extend_from_slice(&orig_gfx[..8]);
        v.extend_from_slice(&uncomp);
        v
    } else {
        orig_gfx.to_vec()
    };

    if d.len() < 16 {
        bail!("input_icons.gfx is truncated");
    }
    let nb = (d[8] >> 3) as usize;
    let hdr_end = 8 + (5 + 4 * nb).div_ceil(8) + 4;
    let tags = read_swf_tags(&d, hdr_end);

    // Map sprite_id -> Main_Button_N from ExportAssets (tag 56)
    let mut names: HashMap<u16, u32> = HashMap::new();
    let mut used_ids: HashSet<u16> = HashSet::new();
    for &(code, _, p, end) in &tags {
        if (code == 32 || code == 39) && p + 2 <= end {
            used_ids.insert(u16::from_le_bytes([d[p], d[p + 1]]));
        }
        if code == 56 && p + 2 <= end {
            let count = u16::from_le_bytes([d[p], d[p + 1]]);
            let mut q = p + 2;
            for _ in 0..count {
                if q + 2 > end {
                    break;
                }
                let id = u16::from_le_bytes([d[q], d[q + 1]]);
                q += 2;
                let nul = d[q..end].iter().position(|&b| b == 0).unwrap_or(end - q);
                let name = &d[q..q + nul];
                if let Some(pos) = name.windows(12).rposition(|w| w == b"Main_Button_") {
                    if let Ok(s) = std::str::from_utf8(&name[pos + 12..]) {
                        if let Ok(n) = s.parse::<u32>() {
                            names.insert(id, n);
                        }
                    }
                }
                q += nul + 1;
            }
        }
    }

    let mut next_id = used_ids.into_iter().max().unwrap_or(100) + 1;
    let mut out_tags: Vec<u8> = Vec::with_capacity(d.len());

    for &(code, start, p, end) in &tags {
        if code == 32 {
            // Drop old Xbox shapes (replaced below)
            continue;
        }
        if code == 39 && p + 4 <= end {
            let sid = u16::from_le_bytes([d[p], d[p + 1]]);
            let frames = u16::from_le_bytes([d[p + 2], d[p + 3]]);
            if let Some(&n) = names.get(&sid) {
                if let Some(shapes) = design_for_button(n) {
                    let mut places = Vec::new();
                    for (idx, spec) in shapes.iter().enumerate() {
                        let depth = (idx + 1) as u16;
                        out_tags.extend_from_slice(&build_shape_tag(next_id, spec));
                        // PlaceObject2: HasCharacter | HasMatrix, minimal identity matrix (0x00)
                        let mut pb = Vec::with_capacity(6);
                        pb.push(0x06);
                        pb.extend_from_slice(&depth.to_le_bytes());
                        pb.extend_from_slice(&next_id.to_le_bytes());
                        pb.push(0x00);
                        places.extend_from_slice(&swf_tag(26, &pb));
                        next_id += 1;
                    }
                    let mut spr = Vec::with_capacity(4 + places.len() + 2);
                    spr.extend_from_slice(&sid.to_le_bytes());
                    spr.extend_from_slice(&frames.to_le_bytes());
                    spr.extend_from_slice(&places);
                    spr.extend_from_slice(&[0x00, 0x00]); // End tag inside sprite
                    out_tags.extend_from_slice(&swf_tag(39, &spr));
                    continue;
                }
            }
        }
        out_tags.extend_from_slice(&d[start..end]);
    }

    let mut body = Vec::with_capacity(d.len());
    body.extend_from_slice(&d[8..hdr_end]);
    body.extend_from_slice(&out_tags);
    if 8 + body.len() > d.len() {
        bail!("Generated PC icons ({} B) exceed original GFX size ({} B)", 8 + body.len(), d.len());
    }
    body.resize(d.len() - 8, 0);

    let mut res = Vec::with_capacity(d.len());
    res.extend_from_slice(&d[..4]);
    res.extend_from_slice(&(d.len() as u32).to_le_bytes());
    res.extend_from_slice(&body);
    Ok(res)
}

/// 1-click automatic PC button prompt patcher:
/// 1. Backs up original Xbox icons from `data.rpf` to `SeriesEmu-xbox-icons.bak` (if not already backed up).
/// 2. Generates the PC `input_icons.gfx` directly in memory in pure Rust.
/// 3. Compresses with zlib, verifies round-trip integrity, and writes into `data.rpf`.
pub(crate) fn patch_pc_icons_auto(rpf_path: &Path) -> Result<String> {
    let backup = ensure_backup(rpf_path)?;
    let (orig_gfx, _) = inflate_at(&backup.compressed).context("decompressing backed-up Xbox icons")?;
    let new_gfx = rebuild_pc_gfx(&orig_gfx)?;

    let level = match backup.compressed.get(1).copied().unwrap_or(0xDA) {
        0x01 => Compression::fast(),
        0x5E => Compression::new(4),
        0x9C => Compression::default(),
        _ => Compression::best(),
    };
    let mut comp = Vec::with_capacity(new_gfx.len());
    let mut encoder = Compress::new(level, true);
    let mut out_chunk = [0u8; 16384];
    let mut pos = 0usize;
    loop {
        let before_in = encoder.total_in();
        let before_out = encoder.total_out();
        let flush = if pos >= new_gfx.len() {
            FlushCompress::Finish
        } else {
            FlushCompress::None
        };
        let status = encoder.compress(&new_gfx[pos..], &mut out_chunk, flush)?;
        pos += (encoder.total_in() - before_in) as usize;
        let produced = (encoder.total_out() - before_out) as usize;
        comp.extend_from_slice(&out_chunk[..produced]);
        if status == Status::StreamEnd {
            break;
        }
    }

    if comp.len() > backup.compressed.len() {
        bail!(
            "Compressed PC icons ({} B) exceed original Xbox stream slot ({} B)",
            comp.len(),
            backup.compressed.len()
        );
    }

    let mut padded = comp.clone();
    padded.resize(backup.compressed.len(), 0);
    let (roundtrip, _) = inflate_at(&padded).context("round-trip decompression failed")?;
    if roundtrip != new_gfx {
        bail!("Round-trip verification mismatch");
    }

    let mut f = OpenOptions::new().read(true).write(true).open(rpf_path)?;
    f.seek(SeekFrom::Start(backup.offset))?;
    f.write_all(&padded)?;
    f.flush()?;

    Ok(format!(
        "Patched PC button prompts automatically! ({} / {} B at 0x{:x}, Xbox backup saved)",
        comp.len(),
        backup.compressed.len(),
        backup.offset
    ))
}

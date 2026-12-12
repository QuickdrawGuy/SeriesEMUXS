use super::*;

pub(in crate::Runtime::Settings::SaveShare) const PARTS: [&str; 2] = ["saves", "storage"];

pub(in crate::Runtime::Settings::SaveShare) const NEEDED: &str = "saves";

pub(in crate::Runtime::Settings::SaveShare) const PENDING: &str = "import-pending";

pub(in crate::Runtime::Settings::SaveShare) const BACKUPS: &str = "save-backups";

pub(in crate::Runtime::Settings::SaveShare) const SETTINGS_PREFIX: &str = "SettingsProfileSettings";

pub(in crate::Runtime::Settings::SaveShare) const MAX_UNPACK_BYTES: u64 = 1 << 30;

pub const DEFAULT_TITLE_ID: &str = "7952987A";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedImport {
    pub backup: Option<PathBuf>,

    pub parts: Vec<String>,
}

pub fn default_user() -> String {
    format!("{:016X}", crate::Runtime::Modules::XUser::XUID)
}

pub fn scid_for_title(title_id: &str) -> String {
    format!(
        "00000000-0000-0000-0000-0000{}",
        title_id.trim().to_ascii_lowercase()
    )
}

pub(in crate::Runtime::Settings::SaveShare) fn current_title_id() -> String {
    let id = crate::Runtime::Runtime::title().id;
    if id != 0 {
        format!("{id:08X}")
    } else {
        DEFAULT_TITLE_ID.to_owned()
    }
}

pub(in crate::Runtime::Settings::SaveShare) fn is_settings(name: &str) -> bool {
    name.starts_with(SETTINGS_PREFIX)
}

pub(in crate::Runtime::Settings::SaveShare) fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(in crate::Runtime::Settings::SaveShare) fn is_scid(name: &str) -> bool {
    let mut segs = name.split('-');
    matches!(
        (
            segs.next(),
            segs.next(),
            segs.next(),
            segs.next(),
            segs.next(),
            segs.next()
        ),
        (Some(a), Some(b), Some(c), Some(d), Some(e), None)
            if is_hex(a, 8)
                && is_hex(b, 4)
                && is_hex(c, 4)
                && is_hex(d, 4)
                && is_hex(e, 12)
    )
}

pub(in crate::Runtime::Settings::SaveShare) fn is_other_scid(name: &str, title_id: &str) -> bool {
    is_scid(name) && !name.eq_ignore_ascii_case(&scid_for_title(title_id))
}

pub(in crate::Runtime::Settings::SaveShare) fn is_container_dir(name: &str) -> bool {
    name.split_once('~')
        .is_some_and(|(kind, id)| !kind.is_empty() && is_hex(id, 16))
}

pub(in crate::Runtime::Settings::SaveShare) fn is_bad_segment(p: &str) -> bool {
    p == ".."
        || p.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c))
        || p.ends_with([' ', '.'])
}

pub(in crate::Runtime::Settings::SaveShare) fn data_dir() -> Option<PathBuf> {
    if let Some(v) = None::<std::ffi::OsString>.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    let saves = crate::Runtime::Runtime::title().saves();
    saves
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

pub(in crate::Runtime::Settings::SaveShare) fn share_dir() -> Option<PathBuf> {
    if let Some(v) = None::<std::ffi::OsString>.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    if let Some(base) = crate::Runtime::Runtime::main_image()
        && let Some(exe) = crate::Runtime::Runtime::image_path(base)
        && let Some(dir) = exe.parent()
    {
        return Some(dir.join("Saves"));
    }
    data_dir().map(|d| d.join("Saves"))
}

pub fn stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02} {h:02}-{m:02}-{s:02}")
}

pub(in crate::Runtime::Settings::SaveShare) fn collect_files(root: &Path, rel: &Path, out: &mut Vec<(String, Vec<u8>)>) -> io::Result<()> {
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if is_settings(name_str) {
            continue;
        }
        let path = entry.path();
        let next = rel.join(name_str);
        let ft = entry.file_type()?;
        if ft.is_dir() {
            collect_files(&path, &next, out)?;
        } else if ft.is_file() {
            let key = next.to_string_lossy().replace('\\', "/");
            out.push((key, std::fs::read(&path)?));
        }
    }
    Ok(())
}

pub(in crate::Runtime::Settings::SaveShare) fn write_zip(dest: &Path, entries: &[(String, Vec<u8>)]) -> io::Result<()> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let crc = zlib_rs::crc32::crc32(0, data);
        let mut comp_buf = vec![0u8; zlib_rs::compress_bound(data.len())];
        let cfg = zlib_rs::DeflateConfig {
            window_bits: -15,
            ..zlib_rs::DeflateConfig::new(6)
        };
        let (packed, rc) = zlib_rs::compress_slice(&mut comp_buf, data, cfg);
        let (method, body): (u16, &[u8]) =
            if rc == zlib_rs::ReturnCode::Ok && packed.len() < data.len() {
                (8, packed)
            } else {
                (0, data.as_slice())
            };
        let offset = out.len() as u32;
        let name_bytes = name.as_bytes();
        let comp_len = body.len() as u32;
        let orig_len = data.len() as u32;

        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_len.to_le_bytes());
        out.extend_from_slice(&orig_len.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(body);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&comp_len.to_le_bytes());
        central.extend_from_slice(&orig_len.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);

    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp_os = dest.as_os_str().to_os_string();
    tmp_os.push(".new");
    let tmp = PathBuf::from(tmp_os);
    std::fs::write(&tmp, &out)?;
    std::fs::rename(&tmp, dest).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

pub fn write_zip_file(dest: &Path, entries: &[(String, Vec<u8>)]) -> io::Result<()> {
    write_zip(dest, entries)
}

pub(in crate::Runtime::Settings::SaveShare) fn inflate_raw(packed: &[u8], expected_len: usize) -> Option<Vec<u8>> {
    let mut state = zlib_rs::Inflate::new(false, 15);
    let mut out = vec![0u8; expected_len.max(1)];
    let mut in_pos = 0usize;
    let mut out_pos = 0usize;
    loop {
        if out_pos == expected_len {
            let mut extra = [0u8; 1];
            let status = state
                .decompress(
                    &packed[in_pos..],
                    &mut extra,
                    zlib_rs::InflateFlush::NoFlush,
                )
                .ok()?;
            if status == zlib_rs::Status::StreamEnd
                && state.total_out() as usize == expected_len
            {
                out.truncate(expected_len);
                return Some(out);
            }
            return None;
        }
        let status = state
            .decompress(
                &packed[in_pos..],
                &mut out[out_pos..],
                zlib_rs::InflateFlush::NoFlush,
            )
            .ok()?;
        in_pos = state.total_in() as usize;
        out_pos = state.total_out() as usize;
        match status {
            zlib_rs::Status::StreamEnd => {
                return (out_pos == expected_len).then(|| {
                    out.truncate(expected_len);
                    out
                });
            }
            zlib_rs::Status::Ok => continue,
            _ => return None,
        }
    }
}

pub(in crate::Runtime::Settings::SaveShare) fn read_zip(bytes: &[u8]) -> io::Result<Vec<(String, Vec<u8>)>> {
    let bad = |msg: &str| io::Error::new(io::ErrorKind::InvalidData, msg);
    let eocd = bytes
        .windows(4)
        .rposition(|w| w == 0x0605_4b50u32.to_le_bytes())
        .ok_or_else(|| bad("not a valid zip archive"))?;
    if eocd + 22 > bytes.len() {
        return Err(bad("truncated zip end record"));
    }
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let u32_at = |at: usize| {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    let count = usize::from(u16_at(eocd + 10));
    let mut pos = u32_at(eocd + 16) as usize;
    let mut entries = Vec::with_capacity(count);
    let mut total_bytes = 0u64;

    for _ in 0..count {
        if pos + 46 > bytes.len() || u32_at(pos) != 0x0201_4b50 {
            return Err(bad("corrupt zip central directory"));
        }
        let flags = u16_at(pos + 8);
        let method = u16_at(pos + 10);
        let crc = u32_at(pos + 16);
        let comp_len = u32_at(pos + 20) as usize;
        let orig_len = u32_at(pos + 24) as usize;
        let name_len = usize::from(u16_at(pos + 28));
        let extra_len = usize::from(u16_at(pos + 30));
        let comment_len = usize::from(u16_at(pos + 32));
        let local_off = u32_at(pos + 42) as usize;
        if pos + 46 + name_len + extra_len + comment_len > bytes.len() {
            return Err(bad("truncated zip entry"));
        }
        let name = String::from_utf8_lossy(&bytes[pos + 46..pos + 46 + name_len]).into_owned();
        pos += 46 + name_len + extra_len + comment_len;

        if flags & 1 != 0 {
            return Err(bad("encrypted zip archives are not supported"));
        }
        if comp_len == 0xffff_ffff || orig_len == 0xffff_ffff {
            return Err(bad("zip64 archives are not supported"));
        }
        if name.ends_with('/') || name.ends_with('\\') {
            continue;
        }
        total_bytes = total_bytes.saturating_add(orig_len as u64);
        if total_bytes > MAX_UNPACK_BYTES {
            return Err(bad("save zip exceeds size limit"));
        }
        if local_off + 30 > bytes.len() || u32_at(local_off) != 0x0403_4b50 {
            return Err(bad("corrupt local header"));
        }
        let l_name = usize::from(u16_at(local_off + 26));
        let l_extra = usize::from(u16_at(local_off + 28));
        let data_start = local_off + 30 + l_name + l_extra;
        if data_start + comp_len > bytes.len() {
            return Err(bad("truncated entry data"));
        }
        let body = &bytes[data_start..data_start + comp_len];
        let data = match method {
            0 if comp_len == orig_len => body.to_vec(),
            8 => inflate_raw(body, orig_len).ok_or_else(|| bad("deflate decode failed"))?,
            _ => return Err(bad("unsupported zip compression method")),
        };
        if zlib_rs::crc32::crc32(0, &data) != crc {
            return Err(bad("crc mismatch in save zip"));
        }
        entries.push((name, data));
    }
    Ok(entries)
}

pub fn read_zip_bytes(bytes: &[u8]) -> io::Result<Vec<(String, Vec<u8>)>> {
    read_zip(bytes)
}

pub(in crate::Runtime::Settings::SaveShare) fn inside_saves(parts: &[&str], title_id: &str) -> Option<PathBuf> {
    let user = default_user();
    let scid = scid_for_title(title_id);
    let search_limit = parts.len().min(3);

    if let Some(at) = (0..search_limit).find(|&i| {
        i + 1 < parts.len()
            && ((parts[i].eq_ignore_ascii_case(&user)
                && !is_other_scid(parts[i + 1], title_id))
                || (is_hex(parts[i], 16) && parts[i + 1].eq_ignore_ascii_case(&scid)))
    }) {
        let mut out = PathBuf::from(NEEDED);
        out.push(&user);
        if parts[at + 1].eq_ignore_ascii_case(&scid) {
            out.push(&scid);
            for p in &parts[at + 2..] {
                out.push(p);
            }
        } else {
            for p in &parts[at + 1..] {
                out.push(p);
            }
        }
        return Some(out);
    }

    if let Some(at) =
        (0..search_limit).find(|&i| i + 1 < parts.len() && parts[i].eq_ignore_ascii_case(&scid))
    {
        let mut out = PathBuf::from(NEEDED);
        out.push(&user);
        out.push(&scid);
        for p in &parts[at + 1..] {
            out.push(p);
        }
        return Some(out);
    }

    if let Some(at) =
        (0..search_limit).find(|&i| i + 1 < parts.len() && is_container_dir(parts[i]))
    {
        let mut out = PathBuf::from(NEEDED);
        out.push(&user);
        out.push(&scid);
        for p in &parts[at..] {
            out.push(p);
        }
        return Some(out);
    }

    None
}

pub fn normalize_save_entry_for_title(raw_name: &str, title_id: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = raw_name
        .split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|&p| is_bad_segment(p) || is_settings(p) || is_other_scid(p, title_id))
    {
        return None;
    }

    let out = if let Some((start, canonical_part)) =
        parts.iter().enumerate().find_map(|(i, &p)| {
            PARTS
                .iter()
                .find(|&&want| p.eq_ignore_ascii_case(want))
                .map(|&want| (i, want))
        }) {
        let rest = &parts[start + 1..];
        if rest.is_empty() {
            return None;
        }
        let mut out = PathBuf::from(canonical_part);
        if canonical_part == NEEDED {
            let user = default_user();
            let scid = scid_for_title(title_id);
            if rest.len() >= 2 && is_hex(rest[0], 16) && rest[1].eq_ignore_ascii_case(&scid) {
                out.push(&user);
                out.push(&scid);
                for p in &rest[2..] {
                    out.push(p);
                }
            } else {
                for p in rest {
                    out.push(p);
                }
            }
        } else {
            for p in rest {
                out.push(p);
            }
        }
        out
    } else {
        inside_saves(&parts, title_id)?
    };

    (!out.as_os_str().is_empty() && out.components().all(|c| matches!(c, Component::Normal(_))))
        .then_some(out)
}

pub fn normalize_save_entry(raw_name: &str) -> Option<PathBuf> {
    normalize_save_entry_for_title(raw_name, DEFAULT_TITLE_ID)
}

pub(in crate::Runtime::Settings::SaveShare) struct WorkDir {
    pub(in crate::Runtime::Settings::SaveShare) path: PathBuf,
    pub(in crate::Runtime::Settings::SaveShare) keep: bool,
}

impl WorkDir {
    pub(in crate::Runtime::Settings::SaveShare) fn new_in(parent: &Path, prefix: &str) -> io::Result<Self> {
        let pid = std::process::id();
        for n in 0..1000u32 {
            let dir = parent.join(format!("{prefix}{pid}-{n}"));
            match std::fs::create_dir(&dir) {
                Ok(()) => {
                    return Ok(Self {
                        path: dir,
                        keep: false,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate temporary staging directory",
        ))
    }

    pub(in crate::Runtime::Settings::SaveShare) fn path(&self) -> &Path {
        &self.path
    }

    pub(in crate::Runtime::Settings::SaveShare) fn into_kept_path(mut self) -> PathBuf {
        self.keep = true;
        self.path.clone()
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

pub(in crate::Runtime::Settings::SaveShare) fn copy_dir(from: &Path, to: &Path, include_settings: bool) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let target = to.join(&name);
        let ft = entry.file_type()?;
        if ft.is_dir() {
            if !include_settings && is_settings(&name.to_string_lossy()) {
                continue;
            }
            copy_dir(&entry.path(), &target, include_settings)?;
        } else if ft.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub(in crate::Runtime::Settings::SaveShare) fn keep_settings(old: &Path, new: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(old)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let target = new.join(&name);
        if is_settings(&name.to_string_lossy()) {
            if !target.exists() {
                copy_dir(&entry.path(), &target, true)?;
            }
        } else {
            keep_settings(&entry.path(), &target)?;
        }
    }
    Ok(())
}

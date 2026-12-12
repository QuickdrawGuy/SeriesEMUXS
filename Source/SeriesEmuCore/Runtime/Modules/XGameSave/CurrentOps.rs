use super::*;

pub const PROVIDER: Guid = Guid::new(
    0x704c_3f58,
    0xe629,
    0x4cc2,
    [0xb1, 0x97, 0x30, 0x51, 0x1b, 0x99, 0x6f, 0xe2],
);

pub const IID_2026: Guid = Guid::new(
    0x1bff_f3af,
    0xf14a,
    0x40a3,
    [0x8e, 0x35, 0x9a, 0xda, 0x90, 0x65, 0x93, 0xf9],
);

pub static OBJECT: Object = Object::new("game save", &VTABLE);

pub const INTERFACES: &[Interface] =
    &[(PROVIDER, PROVIDER, &OBJECT), (PROVIDER, IID_2026, &OBJECT)];

pub const INVALID_CONTAINER_NAME: HRESULT = 0x8083_0001_u32 as i32;

pub const NO_ACCESS: HRESULT = 0x8083_0002_u32 as i32;

pub const OUT_OF_LOCAL_STORAGE: HRESULT = 0x8083_0003_u32 as i32;

pub const UPDATE_TOO_BIG: HRESULT = 0x8083_0005_u32 as i32;

pub const QUOTA_EXCEEDED: HRESULT = 0x8083_0006_u32 as i32;

pub const BUFFER_TOO_SMALL: HRESULT = 0x8083_0007_u32 as i32;

pub const BLOB_NOT_FOUND: HRESULT = 0x8083_0008_u32 as i32;

pub(in crate::Runtime::Modules::XGameSave) const QUOTA: u64 = 256 << 20;

pub(in crate::Runtime::Modules::XGameSave) const MAX_UPDATE: usize = 16 << 20;

pub(in crate::Runtime::Modules::XGameSave) const MANIFEST: &str = "manifest";

pub(in crate::Runtime::Modules::XGameSave) const READABLE: usize = 100;

pub(in crate::Runtime::Modules::XGameSave) static SAVES: Mutex<()> = Mutex::new(());

pub(in crate::Runtime::Modules::XGameSave) fn saves_lock() -> std::sync::MutexGuard<'static, ()> {
    SAVES.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in crate::Runtime::Modules::XGameSave) fn file_name(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub(in crate::Runtime::Modules::XGameSave) fn decode(file: &str) -> Option<String> {
    if file.contains('.') {
        return None;
    }
    let mut out = Vec::new();
    let mut bytes = file.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

pub(in crate::Runtime::Modules::XGameSave) fn container_dir(root: &Path, name: &str) -> PathBuf {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    let mut readable = file_name(name);
    readable.truncate(READABLE);
    root.join(format!("{readable}~{hash:016x}"))
}

pub(in crate::Runtime::Modules::XGameSave) fn valid_container(name: &str) -> bool {
    let (path, file) = name.rsplit_once('/').unwrap_or(("", name));
    name.len() <= 256
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'/')
        && !file.is_empty()
        && !file.ends_with('.')
        && !file.contains("..")
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

pub(in crate::Runtime::Modules::XGameSave) struct Version {
    pub(in crate::Runtime::Modules::XGameSave) dir: PathBuf,
    pub(in crate::Runtime::Modules::XGameSave) number: u64,

    pub(in crate::Runtime::Modules::XGameSave) highest: u64,
    pub(in crate::Runtime::Modules::XGameSave) name: String,
    pub(in crate::Runtime::Modules::XGameSave) display: String,

    pub(in crate::Runtime::Modules::XGameSave) blobs: Vec<String>,
}

impl Version {
    pub(in crate::Runtime::Modules::XGameSave) fn blob(&self, i: usize) -> PathBuf {
        self.dir.join(i.to_string())
    }

    pub(in crate::Runtime::Modules::XGameSave) fn sizes(&self) -> Vec<(String, u64)> {
        let size = |i| std::fs::metadata(self.blob(i)).map_or(0, |m| m.len());
        let blobs = self.blobs.iter().enumerate();
        blobs.map(|(i, n)| (n.clone(), size(i))).collect()
    }
}

pub(in crate::Runtime::Modules::XGameSave) fn manifest(name: &str, display: &str, blobs: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in [name, display].into_iter().chain(blobs.iter().copied()) {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }
    out
}

pub(in crate::Runtime::Modules::XGameSave) fn parse_manifest(bytes: &[u8]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let len = u32::from_le_bytes(*len) as usize;
        out.push(String::from_utf8(tail.get(..len)?.to_vec()).ok()?);
        rest = &tail[len..];
    }
    (out.len() >= 2).then_some(out)
}

pub(in crate::Runtime::Modules::XGameSave) fn version_number(name: &str) -> Option<u64> {
    let rest = name.strip_prefix('v')?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if rest.len() > 1 && rest.starts_with('0') {
        return None;
    }
    rest.parse::<u64>().ok()
}

pub(in crate::Runtime::Modules::XGameSave) fn highest_version(dir: &Path) -> std::io::Result<Option<u64>> {
    let mut highest: Option<u64> = None;
    for entry in std::fs::read_dir(dir)?.flatten() {
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if let Some(n) = version_number(&file) {
            highest = Some(highest.map_or(n, |cur| cur.max(n)));
        }
    }
    Ok(highest)
}

pub(in crate::Runtime::Modules::XGameSave) fn dir_matches_name(dir: &Path, name: &str) -> bool {
    let expected = container_dir(Path::new(""), name);
    match (
        dir.file_name().and_then(|s| s.to_str()),
        expected.file_name().and_then(|s| s.to_str()),
    ) {
        (Some(actual), Some(expected)) => actual.eq_ignore_ascii_case(expected),
        _ => false,
    }
}

pub(in crate::Runtime::Modules::XGameSave) fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    const MAX_RETRIES: usize = 8;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;

    let mut attempt = 0;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let transient = e.kind() == std::io::ErrorKind::PermissionDenied
                    || matches!(
                        e.raw_os_error(),
                        Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
                    );
                if !transient || attempt >= MAX_RETRIES {
                    return Err(e);
                }
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        }
    }
}

pub(in crate::Runtime::Modules::XGameSave) fn gone_path(dir: &Path) -> PathBuf {
    let mut gone = dir.as_os_str().to_os_string();
    gone.push(".gone");
    PathBuf::from(gone)
}

pub(in crate::Runtime::Modules::XGameSave) fn current(dir: &Path) -> std::io::Result<Option<Version>> {
    let mut committed = Vec::new();
    for entry in std::fs::read_dir(dir)?.flatten() {
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if file.ends_with(".new") {
            std::fs::remove_dir_all(entry.path())?;
        } else if let Some(n) = version_number(&file) {
            committed.push(n);
        }
    }
    committed.sort_unstable();
    committed.dedup();
    let Some(&highest) = committed.last() else {
        return Ok(None);
    };
    let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "bad save manifest");
    let mut last_err = None;
    for &number in committed.iter().rev() {
        let version = dir.join(format!("v{number}"));
        let bytes = match std::fs::read(version.join(MANIFEST)) {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::warn!(
                    dir = %version.display(),
                    %e,
                    "game save: unreadable manifest, trying older version"
                );

                last_err = Some(
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) {
                        bad()
                    } else {
                        e
                    },
                );
                continue;
            }
        };
        let Some(mut names) = parse_manifest(&bytes) else {
            tracing::warn!(
                dir = %version.display(),
                "game save: corrupt manifest, trying older version"
            );
            last_err = Some(bad());
            continue;
        };
        let blobs = names.split_off(2);
        let Ok([name, display]) = <[String; 2]>::try_from(names) else {
            last_err = Some(bad());
            continue;
        };
        let blobs_ok = (0..blobs.len()).all(|i| {
            version
                .join(i.to_string())
                .metadata()
                .is_ok_and(|m| m.is_file())
        });
        if !blobs_ok {
            tracing::warn!(
                dir = %version.display(),
                expected_blobs = blobs.len(),
                "game save: missing or invalid blob file, trying older version"
            );
            last_err = Some(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "missing save blob",
            ));
            continue;
        }

        if dir_matches_name(dir, &name) {
            for &old in &committed {
                if old < number {
                    let _ = std::fs::remove_dir_all(dir.join(format!("v{old}")));
                }
            }
        }
        return Ok(Some(Version {
            dir: version,
            number,
            highest,
            name,
            display,
            blobs,
        }));
    }
    Err(last_err.unwrap_or_else(bad))
}

pub(in crate::Runtime::Modules::XGameSave) fn current_named(dir: &Path, name: &str) -> std::io::Result<Option<Version>> {
    match current(dir) {
        Ok(v) => Ok(v.filter(|v| v.name == name)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(in crate::Runtime::Modules::XGameSave) enum Source<'a> {
    Data(&'a [u8]),
    Kept(PathBuf),
}

pub(in crate::Runtime::Modules::XGameSave) fn commit(
    dir: &Path,
    number: u64,
    name: &str,
    display: &str,
    blobs: &[(&str, Source<'_>)],
) -> std::io::Result<()> {
    let staged = dir.join(format!("v{number}.new"));
    if staged.exists() {
        std::fs::remove_dir_all(&staged)?;
    }
    std::fs::create_dir_all(&staged)?;
    let write = |path: PathBuf, data: &[u8]| -> std::io::Result<()> {
        let mut file = std::fs::File::create(path)?;
        file.write_all(data)?;
        file.sync_all()
    };
    for (i, (_, source)) in blobs.iter().enumerate() {
        let path = staged.join(i.to_string());
        match source {
            Source::Data(data) => write(path, data)?,

            Source::Kept(from) => {
                std::fs::hard_link(from, &path).or_else(|_| std::fs::copy(from, &path).map(drop))?
            }
        }
    }
    let names: Vec<&str> = blobs.iter().map(|(n, _)| *n).collect();
    write(staged.join(MANIFEST), &manifest(name, display, &names))?;
    rename_with_retry(&staged, &dir.join(format!("v{number}")))?;
    Ok(())
}

pub(in crate::Runtime::Modules::XGameSave) fn containers(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        let file = entry.file_name().to_string_lossy().into_owned();
        if !path.is_dir() {
            continue;
        }
        if file.ends_with(".gone") {
            let _ = std::fs::remove_dir_all(&path);
        } else if file.contains('~') {
            if let Ok(Some(v)) = current(&path) {
                out.push((v.name, path));
            }
        } else if let Some(name) = decode(&file)
            && let Some(dir) = migrate(root, &name, &path)
        {
            out.push((name, dir));
        }
    }
    out.sort();
    out
}

pub(in crate::Runtime::Modules::XGameSave) fn migrate(root: &Path, name: &str, old: &Path) -> Option<PathBuf> {
    let dir = container_dir(root, name);
    let done = current_named(&dir, name).ok()?.is_some();
    if !done {
        let display = std::fs::read_to_string(old.join(".display")).unwrap_or_default();
        let mut blobs: Vec<(String, Vec<u8>)> = std::fs::read_dir(old)
            .ok()?
            .flatten()
            .filter_map(|e| {
                let blob = decode(e.file_name().to_str()?)?;
                Some((blob, std::fs::read(e.path()).ok()?))
            })
            .collect();
        blobs.sort();
        let sources: Vec<_> = blobs
            .iter()
            .map(|(n, d)| (n.as_str(), Source::Data(d)))
            .collect();
        commit(&dir, 1, name, &display, &sources).ok()?;
    }
    std::fs::remove_dir_all(old).ok()?;
    tracing::debug!(container = name, "game save: moved to the versioned layout");
    Some(dir)
}

pub(in crate::Runtime::Modules::XGameSave) fn used_bytes(root: &Path) -> u64 {
    containers(root)
        .iter()
        .filter_map(|(name, dir)| current_named(dir, name).ok().flatten())
        .map(|v| v.sizes().iter().map(|(_, size)| size).sum::<u64>())
        .sum()
}

pub(in crate::Runtime::Modules::XGameSave) struct Provider {
    pub(in crate::Runtime::Modules::XGameSave) root: PathBuf,
}

pub(in crate::Runtime::Modules::XGameSave) struct Container {
    pub(in crate::Runtime::Modules::XGameSave) name: String,
    pub(in crate::Runtime::Modules::XGameSave) dir: PathBuf,
}

pub(in crate::Runtime::Modules::XGameSave) struct Update {
    pub(in crate::Runtime::Modules::XGameSave) name: String,
    pub(in crate::Runtime::Modules::XGameSave) dir: PathBuf,
    pub(in crate::Runtime::Modules::XGameSave) display: Option<String>,

    pub(in crate::Runtime::Modules::XGameSave) changes: Vec<(String, Option<Vec<u8>>)>,
}

pub(in crate::Runtime::Modules::XGameSave) fn get<'a, T>(handle: *const T) -> Option<&'a T> {
    // SAFETY: handles are boxes we created and the title has not closed.
    unsafe { handle.as_ref() }
}

pub(in crate::Runtime::Modules::XGameSave) fn give<T>(value: T) -> *mut T {
    Box::into_raw(Box::new(value))
}

pub(in crate::Runtime::Modules::XGameSave) fn take<T>(handle: *mut T) {
    if !handle.is_null() {
        // SAFETY: as in `get`; closing ends the handle.
        drop(unsafe { Box::from_raw(handle) });
    }
}

impl Provider {
    pub(in crate::Runtime::Modules::XGameSave) fn open(saves: &Path, config: Option<&str>) -> Result<Provider, HRESULT> {
        let config = config.filter(|c| !c.is_empty()).unwrap_or("default");
        let root = saves
            .join(format!("{:016X}", XUser::XUID))
            .join(file_name(config));
        std::fs::create_dir_all(&root).map_err(|_| NO_ACCESS)?;
        let _saves = saves_lock();
        containers(&root);
        Ok(Provider { root })
    }

    pub(in crate::Runtime::Modules::XGameSave) fn remaining(&self) -> u64 {
        let _saves = saves_lock();
        remaining(&self.root)
    }

    pub(in crate::Runtime::Modules::XGameSave) fn container(&self, name: &str) -> Container {
        Container {
            name: name.to_owned(),
            dir: container_dir(&self.root, name),
        }
    }
}

pub(in crate::Runtime::Modules::XGameSave) fn remaining(root: &Path) -> u64 {
    QUOTA
        .saturating_sub(used_bytes(root))
        .min(Storage::disk_free(root))
}

pub(in crate::Runtime::Modules::XGameSave) fn no_room(written: u64, replaced: u64, used: u64, free: u64) -> Option<HRESULT> {
    if written > QUOTA.saturating_sub(used) + replaced {
        Some(QUOTA_EXCEEDED)
    } else if written > free {
        Some(OUT_OF_LOCAL_STORAGE)
    } else {
        None
    }
}

pub(in crate::Runtime::Modules::XGameSave) fn io_error(dir: &Path, e: &std::io::Error) -> HRESULT {
    tracing::warn!(dir = %dir.display(), %e, "game save: failed");
    if e.kind() == std::io::ErrorKind::StorageFull {
        OUT_OF_LOCAL_STORAGE
    } else {
        NO_ACCESS
    }
}

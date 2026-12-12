use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result};

use crate::PipelineCache::Converter;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey(blake3::Hash);

impl CacheKey {
    pub fn new(converter: &dyn Converter, input: &[u8]) -> Self {
        Self::from_parts(converter.id(), converter.version(), &[input])
    }

    pub fn from_parts(id: &str, version: u32, parts: &[&[u8]]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(id.as_bytes());
        h.update(&[0]);
        h.update(&version.to_le_bytes());
        for part in parts {
            h.update(part);
        }
        CacheKey(h.finalize())
    }

    pub fn to_hex(&self) -> String {
        self.0.to_hex().to_string()
    }
}

#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
    shards_ready: std::sync::Arc<OnceLock<()>>,
}

impl Cache {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        crate::System::ensure_outside_repo(&root)?;
        std::fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        Ok(Cache {
            root,
            shards_ready: std::sync::Arc::new(OnceLock::new()),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path_for(&self, key: &CacheKey) -> PathBuf {
        let hex = key.to_hex();
        self.root.join(&hex[..2]).join(&hex[2..])
    }

    pub fn ensure_shard_dirs(&self) {
        self.shards_ready.get_or_init(|| {
            let _ = std::fs::create_dir_all(&self.root);
            for b in 0u8..=255 {
                let sub = self.root.join(format!("{b:02x}"));
                if !sub.is_dir() {
                    let _ = std::fs::create_dir_all(&sub);
                }
            }
        });
    }

    pub fn read_bytes(&self, key: &CacheKey) -> Option<Vec<u8>> {
        std::fs::read(self.path_for(key)).ok()
    }

    pub fn write_bytes(&self, key: &CacheKey, output: &[u8]) -> Result<()> {
        self.ensure_shard_dirs();
        let path = self.path_for(key);
        let dir = path.parent().expect("hashed path has a parent");
        let tmp = tempfile_in(dir);
        let write_once = |tmp: &Path| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(tmp)?;
            file.write_all(output)
        };
        let written = write_once(&tmp).or_else(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                let _ = std::fs::create_dir_all(dir);
                write_once(&tmp)
            } else {
                Err(e)
            }
        });
        let published = written.and_then(|()| match std::fs::rename(&tmp, &path) {
            Ok(()) => Ok(()),
            Err(_) if path.is_file() => {
                let _ = std::fs::remove_file(&tmp);
                Ok(())
            }
            Err(e) => Err(e),
        });
        if published.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        published?;
        Ok(())
    }

    pub fn remove(&self, key: &CacheKey) {
        let _ = std::fs::remove_file(self.path_for(key));
    }

    pub fn get_or_convert(&self, converter: &dyn Converter, input: &[u8]) -> Result<PathBuf> {
        let looking = crate::Profiling::zone!("cache: look up");
        let key = CacheKey::new(converter, input);
        let path = self.path_for(&key);
        let found = path.is_file();
        drop(looking);
        if found {
            tracing::trace!(converter = converter.id(), key = %key.to_hex(), "cache: hit");
            return Ok(path);
        }
        let output = converter
            .convert(input)
            .with_context(|| format!("converter {} v{}", converter.id(), converter.version()))?;
        let _zone = crate::Profiling::zone!("cache: write");
        self.write_bytes(&key, &output)?;
        Ok(path)
    }
}

fn tempfile_in(dir: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".tmp-{}-{n}", std::process::id()))
}

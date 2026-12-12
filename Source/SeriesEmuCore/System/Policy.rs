use std::path::{Component, Path, PathBuf};

pub const ROOT_MARKER: &str = ".SeriesEmu-root";

const ROOT_MARKERS: [&str; 3] = [ROOT_MARKER, ".SeriesEmu-root", ".SeriesEmu-root"];

fn has_root_marker(dir: &Path) -> bool {
    ROOT_MARKERS.iter().any(|m| dir.join(m).is_file())
}

fn compiled_workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error(
        "refusing to use {path} for game-derived data: it is inside the SeriesEmu source tree \
         ({root}). Keep game files, caches and outputs outside the repository"
    )]
    InsideRepo { path: PathBuf, root: PathBuf },
    #[error("cannot resolve {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

pub fn ensure_outside_repo(path: &Path) -> Result<(), PolicyError> {
    let resolved = resolve(path)?;

    if let Ok(root) = std::fs::canonicalize(compiled_workspace_root())
        && has_root_marker(&root)
        && resolved.starts_with(&root)
    {
        return Err(PolicyError::InsideRepo {
            path: path.to_path_buf(),
            root,
        });
    }

    for ancestor in resolved.ancestors() {
        if has_root_marker(ancestor) {
            return Err(PolicyError::InsideRepo {
                path: path.to_path_buf(),
                root: ancestor.to_path_buf(),
            });
        }
    }
    Ok(())
}

pub fn is_within(path: &Path, root: &Path) -> Result<bool, PolicyError> {
    Ok(resolve(path)?.starts_with(resolve(root)?))
}

fn resolve(path: &Path) -> Result<PathBuf, PolicyError> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|source| PolicyError::Io {
                path: path.to_path_buf(),
                source,
            })?
            .join(path)
    };

    let mut existing = absolute.as_path();
    let mut rest = Vec::new();
    loop {
        match std::fs::canonicalize(existing) {
            Ok(canon) => {
                let mut out = canon;
                for component in rest.iter().rev() {
                    out.push(component);
                }
                return Ok(normalize(&out));
            }
            Err(source) => match (existing.parent(), existing.file_name()) {
                (Some(parent), Some(name)) => {
                    rest.push(name.to_os_string());
                    existing = parent;
                }

                (Some(parent), None) if existing.ends_with("..") => {
                    rest.push("..".into());
                    existing = parent;
                }
                _ => {
                    return Err(PolicyError::Io {
                        path: path.to_path_buf(),
                        source,
                    });
                }
            },
        }
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod Tests {
    use super::*;

    #[test]
    fn rejects_paths_inside_this_repo() {
        let inside = compiled_workspace_root().join("cache").join("textures");
        assert!(matches!(
            ensure_outside_repo(&inside),
            Err(PolicyError::InsideRepo { .. })
        ));
    }

    #[test]
    fn resolves_dot_dot_in_missing_tail() {
        let base = std::env::temp_dir().join("SeriesEmu-policy-no-such");
        let path = base.join("a").join("..").join("b");
        let resolved = resolve(&path).expect("a `..` in the missing tail must resolve lexically");
        assert_eq!(resolved, resolve(&base.join("b")).unwrap());
    }

    #[test]
    fn is_within_compares_whole_components() {
        let base = std::env::temp_dir().join("SeriesEmu-policy-within");
        assert!(is_within(&base.join("cache").join("sub"), &base.join("cache")).unwrap());
        assert!(!is_within(&base.join("cache-v3"), &base.join("cache")).unwrap());
    }
}

use super::*;

pub(in crate::Graphics::Presentation::Ffx) fn load() -> Result<String, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
    };
    crate::Graphics::Host::host().ok_or("no host D3D12 device")?;
    let (dir, source) = find_loader_dir()?;
    let dir = std::path::absolute(&dir).unwrap_or(dir);

    let mut preloaded: Vec<&str> = Vec::new();
    for dll in [UPSCALER_DLL, FRAMEGEN_DLL] {
        let p = dir.join(dll);
        if p.is_file() {
            let w = wide(p.as_os_str());
            // SAFETY: NUL-terminated absolute path to an existing DLL.
            let h = unsafe {
                LoadLibraryExW(
                    w.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_WITH_ALTERED_SEARCH_PATH,
                )
            };
            if !h.is_null() {
                preloaded.push(dll);
            } else {
                tracing::warn!(
                    dll = %p.display(),
                    error = %std::io::Error::last_os_error(),
                    "SeriesEmu FidelityFX: optional effect library did not pre-load"
                );
            }
        }
    }

    let path = dir.join(LOADER_DLL);
    let w = wide(path.as_os_str());
    // SAFETY: a terminated absolute path. The altered search finds the effect

    let module = unsafe {
        LoadLibraryExW(
            w.as_ptr(),
            std::ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    };
    if module.is_null() {
        return Err(format!(
            "no FidelityFX loader at {} ({})",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    let module = module as usize;
    let (create, destroy, configure, query, dispatch) = (
        export(module, c"ffxCreateContext")?,
        export(module, c"ffxDestroyContext")?,
        export(module, c"ffxConfigure")?,
        export(module, c"ffxQuery")?,
        export(module, c"ffxDispatch")?,
    );
    // SAFETY: the loader's exports, of these signatures (`ffx_api.h`).
    let api = unsafe {
        Api {
            create: std::mem::transmute::<usize, Create>(create),
            destroy: std::mem::transmute::<usize, Destroy>(destroy),
            configure: std::mem::transmute::<usize, Configure>(configure),
            query: std::mem::transmute::<usize, Query>(query),
            dispatch: std::mem::transmute::<usize, Dispatch>(dispatch),
        }
    };
    let _ = API.set(api);
    let _ = LOADER_DIR.set(dir);
    let names = |kind| {
        let v: Vec<String> = versions(kind).into_iter().map(|(_, name)| name).collect();
        if v.is_empty() {
            "none".to_owned()
        } else {
            v.join(", ")
        }
    };
    let upscaler = names(CREATE_UPSCALE);
    let framegeneration = names(CREATE_FRAMEGENERATION);
    tracing::info!(
        source,
        loader = %path.display(),
        preloaded = ?preloaded,
        upscaler = %upscaler,
        framegeneration = %framegeneration,
        "SeriesEmu FidelityFX SDK runtime loaded"
    );
    Ok(format!(
        "FidelityFX loader {} ({source}); upscaler versions {upscaler}; frame generation versions {framegeneration}",
        path.display()
    ))
}

#[cfg(test)]
pub(in crate::Graphics::Presentation::Ffx) mod Tests {
    use super::*;

    #[test]
    fn pick_provider_prefers_newest_fsr4_then_fsr31_and_respects_major_cap() {
        let offered = vec![
            (1, "3.1.4".to_owned()),
            (2, "4.0.2".to_owned()),
            (3, "4.1.2".to_owned()),
            (4, "3.1.6".to_owned()),
            (5, "2.3.4".to_owned()),
        ];
        assert_eq!(pick_provider(&offered, None), Some((3, "4.1.2")));
        assert_eq!(pick_provider(&offered, Some(3)), Some((4, "3.1.6")));
        assert_eq!(pick_provider(&offered[..1], None), Some((1, "3.1.4")));
        assert_eq!(pick_provider(&offered[4..], None), Some((5, "2.3.4")));
        assert_eq!(pick_provider(&offered[4..], Some(3)), Some((5, "2.3.4")));
        assert_eq!(pick_provider(&[], None), None);
    }

    #[test]
    fn resolve_loader_finds_direct_and_fidelityfx_bin_layouts() {
        let root = std::env::temp_dir().join(format!("semu_ffx_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("FidelityFX").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(resolve_loader_in_dir(&root), None);
        std::fs::write(bin.join(LOADER_DLL), b"").unwrap();
        assert_eq!(resolve_loader_in_dir(&root), Some(bin.clone()));
        assert_eq!(resolve_loader_in_dir(&bin), Some(bin));
        let _ = std::fs::remove_dir_all(&root);
    }
}

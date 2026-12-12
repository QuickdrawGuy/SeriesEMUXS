use std::collections::HashSet;
use std::ffi::{CString, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::Binary::{ImageInfo, ImportSymbol};
use anyhow::{Context, Result, bail};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

use crate::Execution::Thunks::{ImportSite, ThunkBlock, UnimplementedPolicy};
use crate::Execution::{
    DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH, ImportResolver, PreparedImage, Provenance, Resolution,
    prepare,
};

#[derive(Debug, Clone)]
pub struct LoadedImage {
    module: HMODULE,
    path: PathBuf,
    info: ImageInfo,
}

// SAFETY: HMODULE is a process-wide handle (the base address); using it from

unsafe impl Send for LoadedImage {}
// SAFETY: as above; `LoadedImage` has no interior mutability.
unsafe impl Sync for LoadedImage {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingImport {
    pub dll: String,
    pub symbol: String,
}

#[derive(Debug, Default, Clone)]
pub struct BindReport {
    pub hle: usize,
    pub host: usize,
    pub title: usize,
    pub missing: Vec<MissingImport>,
}

pub fn load(prepared: &PreparedImage, dir: &Path) -> Result<LoadedImage> {
    crate::System::ensure_outside_repo(dir)?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(prepared.file_name());
    write_if_changed(&path, &prepared.bytes)?;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is a NUL-terminated path. The image has no entry point

    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if module.is_null() {
        bail!(
            "LoadLibraryExW({}) failed: {}{}",
            path.display(),
            std::io::Error::last_os_error(),
            if prepared.info.has_relocations {
                ""
            } else {
                " (image has no relocations; its preferred base may be taken)"
            }
        );
    }
    let loaded = LoadedImage {
        module,
        path,
        info: prepared.info.clone(),
    };

    if !loaded.info.is_dll() {
        // SAFETY: just mapped, and no title code has run.
        unsafe { crate::Execution::Tls::redirect(loaded.base(), &loaded.info) }?;
    }
    tracing::info!(
        base = format_args!("{:#x}", loaded.base()),
        preferred = format_args!("{:#x}", loaded.info.image_base),
        path = %loaded.path.display(),
        "image mapped"
    );
    crate::Execution::Threads::mapped(&loaded);
    Ok(loaded)
}

pub fn load_title_dlls(
    main: &ImageInfo,
    title_dir: &Path,
    cache_dir: &Path,
    wanted: &dyn Fn(&str) -> bool,
) -> Result<Vec<(String, LoadedImage)>> {
    let mut loaded = Vec::new();
    let dirs = (title_dir, cache_dir);
    map_imports(main, dirs, wanted, &mut HashSet::new(), &mut loaded)?;
    Ok(loaded)
}

pub fn load_title_dll(
    name: &str,
    title_dir: &Path,
    cache_dir: &Path,
    wanted: &dyn Fn(&str) -> bool,
) -> Result<Vec<(String, LoadedImage)>> {
    let mut loaded = Vec::new();
    let dirs = (title_dir, cache_dir);
    map_dll(name, dirs, wanted, &mut HashSet::new(), &mut loaded)?;
    Ok(loaded)
}

fn map_imports(
    info: &ImageInfo,
    dirs: (&Path, &Path),
    wanted: &dyn Fn(&str) -> bool,
    seen: &mut HashSet<String>,
    loaded: &mut Vec<(String, LoadedImage)>,
) -> Result<()> {
    for module in info.imports.iter().chain(&info.delay_imports) {
        map_dll(&module.dll, dirs, wanted, seen, loaded)?;
    }
    Ok(())
}

fn map_dll(
    name: &str,
    dirs: (&Path, &Path),
    wanted: &dyn Fn(&str) -> bool,
    seen: &mut HashSet<String>,
    loaded: &mut Vec<(String, LoadedImage)>,
) -> Result<()> {
    let name = name.to_ascii_lowercase();
    let path = dirs.0.join(&name);
    if !seen.insert(name.clone()) || !wanted(&name) || !path.is_file() {
        return Ok(());
    }
    let original = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    let prepared = prepare(&original).with_context(|| format!("preparing {}", path.display()))?;
    let image = load(&prepared, dirs.1).with_context(|| format!("loading {}", path.display()))?;
    map_imports(&image.info, dirs, wanted, seen, loaded)?;
    loaded.push((name, image));
    Ok(())
}

pub struct WithTitleDlls<'a> {
    pub inner: &'a dyn ImportResolver,
    pub dlls: &'a [(String, LoadedImage)],
}

impl ImportResolver for WithTitleDlls<'_> {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        let found = self.inner.resolve(dll, symbol);
        if found != Resolution::Missing {
            return found;
        }
        self.dlls
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(dll))
            .and_then(|(_, image)| image.export_symbol(symbol))
            .map_or(Resolution::Missing, |address| Resolution::Found {
                address,
                provenance: Provenance::Title,
            })
    }
}

static NEXT_STAGING: AtomicU64 = AtomicU64::new(0);

fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<()> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() == bytes.len() as u64)
        && std::fs::read(path).is_ok_and(|existing| existing == bytes)
    {
        return Ok(());
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("image");
    let seq = NEXT_STAGING.fetch_add(1, Ordering::Relaxed);
    let staging = path.with_file_name(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    std::fs::write(&staging, bytes).with_context(|| format!("writing {}", staging.display()))?;
    if let Err(error) = std::fs::rename(&staging, path) {
        let _ = std::fs::remove_file(&staging);
        return Err(error).with_context(|| format!("renaming to {}", path.display()));
    }
    Ok(())
}

impl LoadedImage {
    pub fn base(&self) -> usize {
        self.module as usize
    }

    pub fn info(&self) -> &ImageInfo {
        &self.info
    }

    pub fn export(&self, name: &str) -> Option<usize> {
        let name = CString::new(name).ok()?;
        // SAFETY: valid module handle and NUL-terminated name.
        unsafe { GetProcAddress(self.module, name.as_ptr().cast()) }
            .map(|f| f as *const () as usize)
    }

    pub fn export_symbol(&self, symbol: &ImportSymbol) -> Option<usize> {
        match symbol {
            ImportSymbol::Name { name, .. } => self.export(name),
            // SAFETY: MAKEINTRESOURCE-style ordinal lookup on a valid module.
            ImportSymbol::Ordinal(o) => unsafe { GetProcAddress(self.module, *o as usize as _) }
                .map(|f| f as *const () as usize),
        }
    }

    pub fn bind_imports(
        &self,
        resolver: &dyn ImportResolver,
        policy: UnimplementedPolicy,
    ) -> Result<BindReport> {
        let mut report = BindReport::default();
        let mut slots: Vec<(u32, usize)> = Vec::with_capacity(self.info.import_count());
        let mut unresolved: Vec<(u32, &str, &ImportSymbol)> = Vec::new();

        for module in self.info.imports.iter().chain(&self.info.delay_imports) {
            for entry in &module.entries {
                match resolver.resolve(&module.dll, &entry.symbol) {
                    Resolution::Found {
                        address,
                        provenance,
                    } => {
                        match provenance {
                            Provenance::Hle => report.hle += 1,
                            Provenance::Host => report.host += 1,
                            Provenance::Title => report.title += 1,
                        }
                        slots.push((entry.iat_slot_rva, address));
                    }
                    Resolution::Missing => {
                        unresolved.push((entry.iat_slot_rva, &module.dll, &entry.symbol));
                    }
                }
            }
        }

        if !unresolved.is_empty() {
            let mut block = ThunkBlock::new(unresolved.len())?;
            for (slot, dll, symbol) in unresolved {
                let site: &'static ImportSite = Box::leak(Box::new(ImportSite {
                    dll: dll.to_owned(),
                    symbol: symbol.to_string(),
                    policy,
                    calls: AtomicU64::new(0),
                }));
                slots.push((slot, block.emit(site)?));
                report.missing.push(MissingImport {
                    dll: site.dll.clone(),
                    symbol: site.symbol.clone(),
                });
            }
            block.seal()?;
        }

        self.write_slots(&slots)?;
        tracing::info!(
            hle = report.hle,
            host = report.host,
            title = report.title,
            missing = report.missing.len(),
            "imports bound"
        );
        Ok(report)
    }

    pub fn bound_import(&self, dll: &str, symbol: &str) -> Option<(u32, usize)> {
        let dll = dll.to_ascii_lowercase();
        let entry = self
            .info
            .imports
            .iter()
            .filter(|m| m.dll.to_ascii_lowercase().contains(&dll))
            .flat_map(|m| &m.entries)
            .find(
                |e| matches!(&e.symbol, ImportSymbol::Name { name, .. } if name.contains(symbol)),
            )?;
        let slot = (self.base() + entry.iat_slot_rva as usize) as *const u64;
        // SAFETY: the parser only yields slots inside the image, which are

        Some((entry.iat_slot_rva, unsafe { slot.read_volatile() } as usize))
    }

    pub fn hook_import(&self, dll: &str, symbol: &str, hook: usize) -> Result<Option<usize>> {
        let Some((rva, original)) = self.bound_import(dll, symbol) else {
            return Ok(None);
        };
        self.write_slots(&[(rva, hook)])?;
        Ok(Some(original))
    }

    fn in_code(&self, rva: u32, len: u32) -> Option<bool> {
        const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
        let end = rva.checked_add(len)?;
        self.info
            .sections
            .iter()
            .find(|section| {
                let section_end = section.rva.checked_add(section.virtual_size);
                rva >= section.rva && section_end.is_some_and(|section_end| end <= section_end)
            })
            .map(|section| section.characteristics & SCN_MEM_EXECUTE != 0)
    }

    fn pointer_slot(&self, rva: u32) -> Result<*mut usize, SlotError> {
        if !rva
            .checked_add(8)
            .is_some_and(|end| end <= self.info.size_of_image)
        {
            return Err(SlotError::OutsideImage { rva });
        }
        if !rva.is_multiple_of(8) {
            return Err(SlotError::Misaligned { rva });
        }
        if self.in_code(rva, 8) != Some(false) {
            return Err(SlotError::NotData { rva });
        }
        Ok((self.base() + rva as usize) as *mut usize)
    }

    pub fn code_address(&self, rva: u32) -> Result<usize, SlotError> {
        if rva >= self.info.size_of_image {
            return Err(SlotError::OutsideImage { rva });
        }
        if self.in_code(rva, 1) != Some(true) {
            return Err(SlotError::NotCode { rva });
        }
        Ok(self.base() + rva as usize)
    }

    pub unsafe fn read_pointer(&self, rva: u32) -> Result<usize, SlotError> {
        let slot = self.pointer_slot(rva)?;
        Ok(unsafe { slot.read_volatile() })
    }

    pub unsafe fn write_pointer(&self, rva: u32, pointer: usize) -> Result<(), SlotError> {
        let slot = self.pointer_slot(rva)?;
        unsafe { write_slot(slot, rva, pointer) }
    }

    fn write_slots(&self, slots: &[(u32, usize)]) -> Result<()> {
        const PAGE_SIZE: usize = 0x1000;
        let mut by_page: std::collections::BTreeMap<usize, Vec<(u32, usize)>> =
            std::collections::BTreeMap::new();
        let mut straddling: Vec<(u32, usize)> = Vec::new();
        for &(rva, address) in slots {
            let addr = self.base() + rva as usize;
            let page = addr & !(PAGE_SIZE - 1);
            if ((addr + 7) & !(PAGE_SIZE - 1)) == page {
                by_page.entry(page).or_default().push((rva, address));
            } else {
                straddling.push((rva, address));
            }
        }
        for (page, page_slots) in by_page {
            let mut old = 0;
            // SAFETY: every slot in `page_slots` lies inside the mapped image on `page`.
            if unsafe { VirtualProtect(page as *const c_void, PAGE_SIZE, PAGE_READWRITE, &mut old) }
                == 0
            {
                let first_rva = page_slots[0].0;
                bail!(
                    "VirtualProtect(IAT page for slot {first_rva:#x}) failed: {}",
                    std::io::Error::last_os_error()
                );
            }
            for (rva, address) in page_slots {
                let slot = (self.base() + rva as usize) as *mut u64;
                // SAFETY: inside the image, now writable, 8-byte aligned by the PE format.
                unsafe { slot.write_volatile(address as u64) };
            }
            let mut ignored = 0;
            // SAFETY: restoring the exact original protection of `page`.
            unsafe { VirtualProtect(page as *const c_void, PAGE_SIZE, old, &mut ignored) };
        }
        for (rva, address) in straddling {
            let slot = (self.base() + rva as usize) as *mut u64;
            let mut old = 0;
            // SAFETY: the parser only yields slots inside the image.
            if unsafe { VirtualProtect(slot as *const c_void, 8, PAGE_READWRITE, &mut old) } == 0 {
                bail!(
                    "VirtualProtect(IAT slot {rva:#x}) failed: {}",
                    std::io::Error::last_os_error()
                );
            }
            // SAFETY: inside the image, now writable.
            unsafe { slot.write_volatile(address as u64) };
            let mut ignored = 0;
            // SAFETY: restoring the protection we just changed.
            unsafe { VirtualProtect(slot as *const c_void, 8, old, &mut ignored) };
        }
        Ok(())
    }

    pub unsafe fn run_tls_callbacks(&self, reason: u32) {
        // SAFETY: forwarded from the caller.
        unsafe { self.tls_callbacks(reason, std::ptr::null_mut()) }
    }

    unsafe fn tls_callbacks(&self, reason: u32, reserved: *mut c_void) {
        let Some(tls) = &self.info.tls else { return };
        for &rva in &tls.callback_rvas {
            type TlsCallback = unsafe extern "system" fn(*mut c_void, u32, *mut c_void);
            // SAFETY: the RVA came from the image's own TLS directory.
            let callback: TlsCallback = unsafe { std::mem::transmute(self.base() + rva as usize) };
            // SAFETY: the caller guarantees imports are bound.
            unsafe { callback(self.module, reason, reserved) };
        }
    }

    pub unsafe fn attach(&self) -> Result<()> {
        // SAFETY: forwarded from the caller.
        if unsafe { self.notify(DLL_PROCESS_ATTACH, true, std::ptr::null_mut()) } == Some(0) {
            bail!("DllMain returned FALSE");
        }
        crate::Execution::Threads::attached(self.base());
        Ok(())
    }

    pub unsafe fn detach(&self) {
        crate::Execution::Threads::detached(self.base());
        // SAFETY: forwarded from the caller.
        unsafe { self.notify(DLL_PROCESS_DETACH, true, std::ptr::null_mut()) };
    }

    pub(crate) unsafe fn notify(
        &self,
        reason: u32,
        dll_main: bool,
        reserved: *mut c_void,
    ) -> Option<i32> {
        // SAFETY: forwarded from the caller.
        unsafe { self.tls_callbacks(reason, reserved) };
        if !dll_main || !self.info.is_dll() || self.info.entry_rva == 0 {
            return None;
        }
        type DllMain = unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> i32;
        // SAFETY: the entry RVA came from the original image header.
        let main: DllMain =
            unsafe { std::mem::transmute(self.base() + self.info.entry_rva as usize) };
        // SAFETY: forwarded from the caller.
        Some(unsafe { main(self.module, reason, reserved) })
    }

    pub unsafe fn spawn_main(
        self: Arc<Self>,
        dlls: Vec<(String, LoadedImage)>,
        on_start: fn(),
    ) -> Result<std::thread::JoinHandle<Result<u32>>> {
        if self.info.entry_rva == 0 {
            bail!("image has no entry point");
        }
        let stack = usize::try_from(self.info.stack_reserve)
            .unwrap_or(usize::MAX)
            .max(1 << 20);
        std::thread::Builder::new()
            .name("title-main".into())
            .stack_size(stack)
            .spawn(move || {
                on_start();
                for (name, dll) in &dlls {
                    // SAFETY: forwarded from the caller of `spawn_main`.
                    unsafe { dll.attach() }.with_context(|| format!("attaching {name}"))?;
                }
                // SAFETY: forwarded from the caller of `spawn_main`.
                unsafe { self.run_tls_callbacks(DLL_PROCESS_ATTACH) };
                crate::Execution::Threads::attached(self.base());
                type Entry = unsafe extern "system" fn(*mut c_void) -> u32;
                // SAFETY: the entry RVA came from the original image header.
                let entry: Entry =
                    unsafe { std::mem::transmute(self.base() + self.info.entry_rva as usize) };
                // SAFETY: forwarded from the caller of `spawn_main`.
                Ok(unsafe { entry(std::ptr::null_mut()) })
            })
            .context("spawning title main thread")
    }

    pub unsafe fn unload(self) {
        crate::Execution::Threads::unmapped(self.base());
        // SAFETY: guaranteed by the caller.
        unsafe { FreeLibrary(self.module) };
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SlotError {
    #[error("{rva:#x} is outside the image")]
    OutsideImage { rva: u32 },
    #[error("the pointer slot at {rva:#x} is not 8-byte aligned")]
    Misaligned { rva: u32 },
    #[error("the pointer slot at {rva:#x} is not in a data section")]
    NotData { rva: u32 },
    #[error("{rva:#x} is not in a code section")]
    NotCode { rva: u32 },
    #[error("the page of the slot at {rva:#x} could not be made writable: {error}")]
    Unwritable { rva: u32, error: std::io::Error },
}

unsafe fn write_slot(slot: *mut usize, rva: u32, value: usize) -> Result<(), SlotError> {
    let mut old = 0;
    if unsafe { VirtualProtect(slot as *const c_void, 8, PAGE_READWRITE, &mut old) } == 0 {
        return Err(SlotError::Unwritable {
            rva,
            error: std::io::Error::last_os_error(),
        });
    }
    unsafe { slot.write_volatile(value) };
    let mut ignored = 0;
    unsafe { VirtualProtect(slot as *const c_void, 8, old, &mut ignored) };
    Ok(())
}

#[cfg(test)]
mod SlotTests;

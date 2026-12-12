use super::*;

pub fn apply(hash: &str, stage: &str, host: &mut HostShader) -> Option<&'static Path> {
    let file = file(hash, stage)?;
    if file.is_rt() && !crate::ShaderIr::Emit::hw_rt() {
        return None;
    }
    let skipped = skip_for_driver(hash, stage);
    let small = skipped.then_some(()).and(file.small.as_ref());
    if skipped && small.is_none() {
        return None;
    }
    let with = match with_views(host, &file.views) {
        Ok(with) => with,
        Err(why) => {
            REFUSED.fetch_add(1, Relaxed);
            tracing::warn!(
                hash,
                stage,
                file = %file.path.display(),
                "shader replacement refused: {why}; the translation is used"
            );
            return None;
        }
    };
    let undeclared = file.bindings.iter().find_map(|b| {
        let unbounded = b.upper < b.lower || b.upper - b.lower >= 256;
        (unbounded || (b.lower..=b.upper).any(|r| !declared(&with, b, r))).then_some(b)
    });
    if let Some(b) = undeclared {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(
            hash,
            stage,
            file = %file.path.display(),
            "shader replacement refused: it binds {b}, which the host does not declare for this program (it \
             declares: {}); the translation is used",
            interface(&with)
        );
        return None;
    }
    *host = with;
    host.dxil = small.cloned().unwrap_or_else(|| file.bytes.clone());

    host.half_views.clear();
    host.half_accesses = 0;

    host.slot_views = host
        .user_data
        .iter()
        .filter(|u| u.root == RootType::Table)
        .map(|u| (u.slot, crate::ShaderIr::Emit::EVERY_ENTRY))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();

    host.lds_meetings = [0; 2];
    REPLACED.fetch_add(1, Relaxed);
    if file.heap {
        let mut heap = HEAP.lock().unwrap_or_else(|e| e.into_inner());
        if !heap.iter().any(|h| h == hash) {
            heap.push(hash.to_owned());
        }
        HAS_HEAP.store(true, Release);
    }
    tracing::info!(
        hash,
        stage,
        file = %file.path.display(),
        size = host.dxil.len(),
        small = small.is_some(),
        blake3 = %&blake3::hash(&file.bytes).to_hex()[..16],
        vkd3d_hash = format_args!("{:016x}", fnv1(&file.bytes)),
        digest = if file.digest_set { "set (the file's did not match)" } else { "kept" },
        structure_views = %views_text(&file.views),
        heap_structures = file.heap,
        positions = if reads_positions(file) { "read" } else { "not read" },
        interface = %interface(host),
        "shader replaced"
    );
    Some(&file.path)
}

pub fn untranslated(hash: &str, stage: &str) {
    let Some(file) = file(hash, stage) else {
        return;
    };
    if file.is_rt() && !crate::ShaderIr::Emit::hw_rt() {
        return;
    }
    if skip_for_driver(hash, stage) {
        return;
    }
    if file.interface.is_some() {
        return;
    }
    UNTRANSLATED.fetch_add(1, Relaxed);
    tracing::warn!(
        hash,
        stage,
        file = %file.path.display(),
        "shader replacement not used: the program does not translate, and its binding interface comes from the \
         translation"
    );
}

pub fn without_translation(hash: &str, stage: &str, native: &NativeProgram) -> Option<HostShader> {
    let file = file(hash, stage)?;
    if file.is_rt() && !crate::ShaderIr::Emit::hw_rt() {
        return None;
    }
    if skip_for_driver(hash, stage) {
        return None;
    }
    let f = file.interface.as_ref()?;
    let refuse = |why: String| {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(hash, stage, file = %file.path.display(), "shader replacement refused: {why}");
        None
    };
    if crate::ShaderIr::Spill::is_spilled(native) {
        return refuse(
            "the program does not translate and has a spilled user-data table".to_owned(),
        );
    }
    let mut host = HostShader {
        stage: native.stage,
        dxil: Vec::new(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
    };
    for p in &native.layout {
        match p.root {
            RootType::Constants | RootType::Table => {
                for dword in 0..p.sgprs.max(1) {
                    let index = u32::from(p.user_data) + dword;
                    if !host.user_data.iter().any(|u| u.index == index) {
                        host.user_data.push(UserData {
                            index,
                            slot: p.slot,
                            root: p.root,
                            dword,
                        });
                    }
                }
            }
            RootType::Descriptor => {
                let kinds: Vec<ResourceType> = native
                    .used
                    .iter()
                    .filter(|u| u.slot == p.slot && u.root == p.root)
                    .map(|u| u.kind)
                    .collect();
                let list = match kinds.first() {
                    Some(ResourceType::Cbv) => &mut host.root_cbvs,
                    Some(ResourceType::Srv) => &mut host.root_srvs,
                    Some(ResourceType::Uav) => &mut host.root_uavs,
                    _ => {
                        return refuse(format!(
                            "root descriptor parameter {} is read as {kinds:?}",
                            p.slot
                        ));
                    }
                };
                if !list.contains(&p.slot) {
                    list.push(p.slot);
                }
            }
            RootType::ImmediateSampler | RootType::ResourceHeap | RootType::SamplerHeap => {}
            RootType::Other(n) => return refuse(format!("a layout parameter of kind {n}")),
        }
    }
    let views_in_tables = native
        .used
        .iter()
        .any(|u| u.root == RootType::Table && !matches!(u.kind, ResourceType::Sampler));
    if views_in_tables {
        host.root_srvs.push(SLOT_TABLES);
    }
    if f.strides {
        host.root_srvs.push(SLOT_STRIDES);
    }

    if views_in_tables || f.strides {
        host.root_srvs.push(SLOT_SHIFTS);
    }
    if let Some(index) = f.group_base {
        if host.user_data.iter().any(|u| u.index == index) {
            return refuse(format!(
                "user-data dword {index} is the layout's and the group base's"
            ));
        }
        host.user_data.push(UserData {
            index,
            slot: 0,
            root: RootType::Other(USER_GROUP_BASE),
            dword: 0,
        });
    }
    for &(words, compare) in &f.samplers {
        let mut s = StaticSampler::from_words(words);
        if compare {
            s.filter |= 0x80;
        }
        host.samplers.push(words);
        host.static_samplers.push(s);
    }
    host.user_data.sort_by_key(|u| u.index);
    WITHOUT.fetch_add(1, Relaxed);
    tracing::debug!(
        hash,
        stage,
        file = %file.path.display(),
        interface = %interface(&host),
        "shader replacement: the program does not translate, the replacement's interface is made from the console \
         layout and its .interface file"
    );
    Some(host)
}

pub fn heap_structures(hash: &str) -> bool {
    if !HAS_HEAP.load(Acquire) {
        return false;
    }
    HEAP.lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|h| h == hash)
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn hash_files(map: &HashMap<(String, &'static str), File>, hw_rt: bool) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"semu-shader-replace-digest-v2\0");
    h.update(&[u8::from(hw_rt)]);
    let mut entries: Vec<(&(String, &'static str), &File)> = map.iter().collect();
    entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
    for ((hash, stage), file) in entries {
        if file.is_rt() && !hw_rt {
            continue;
        }
        if skipped_driver_version(hash, stage).is_some() {
            continue;
        }
        h.update(hash.as_bytes());
        h.update(b":");
        h.update(stage.as_bytes());
        h.update(b"\0");
        h.update(&(file.bytes.len() as u64).to_le_bytes());
        h.update(&file.bytes);
        if let Some(small) = &file.small {
            h.update(b"small");
            h.update(&(small.len() as u64).to_le_bytes());
            h.update(small);
        }
        h.update(&[u8::from(file.heap), u8::from(file.interface.is_some())]);
        h.update(&(file.views.len() as u32).to_le_bytes());
        for v in &file.views {
            h.update(&[v.k, v.slot, u8::from(v.positions)]);
            h.update(&v.dword.to_le_bytes());
        }
        if let Some(iface) = &file.interface {
            h.update(&[
                u8::from(iface.group_base.is_some()),
                u8::from(iface.strides),
            ]);
            if let Some(gb) = iface.group_base {
                h.update(&gb.to_le_bytes());
            }
            h.update(&(iface.samplers.len() as u32).to_le_bytes());
            for &(words, compare) in &iface.samplers {
                for w in words {
                    h.update(&w.to_le_bytes());
                }
                h.update(&[u8::from(compare)]);
            }
        }
    }
    *h.finalize().as_bytes()
}

pub fn digest_for_hw_rt(hw_rt: bool) -> [u8; 32] {
    let _ = open();
    hash_files(files(), hw_rt)
}

pub fn digest() -> [u8; 32] {
    static DIGEST: OnceLock<[u8; 32]> = OnceLock::new();
    *DIGEST.get_or_init(|| {
        let _ = open();
        hash_files(files(), crate::ShaderIr::Emit::hw_rt())
    })
}

pub fn counts() -> [u64; 3] {
    [
        REPLACED.load(Relaxed),
        REFUSED.load(Relaxed),
        UNTRANSLATED.load(Relaxed),
    ]
}

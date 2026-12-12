use super::*;

pub(in crate::Graphics::Pipelines::ShaderReplace) fn read(dir: &Path) -> Result<HashMap<(String, &'static str), File>, String> {
    let mut files = HashMap::new();
    let mut refused = 0u64;
    let entries = std::fs::read_dir(dir).map_err(|e| {
        format!(
            "the replacement shaders' folder {} cannot be read: {e}",
            dir.display()
        )
    })?;
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    let (declarations, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths
        .into_iter()
        .partition(|p| p.extension().is_some_and(|e| e == "views"));
    let (interfaces, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths
        .into_iter()
        .partition(|p| p.extension().is_some_and(|e| e == "interface"));
    for path in paths {
        if path.extension().is_some_and(|e| e == "part") {
            continue;
        }
        match load(&path) {
            Ok((key, file)) => {
                files.insert(key, file);
            }
            Err(why) => {
                refused += 1;
                tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
            }
        }
    }
    for path in declarations {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let declared = key(name, ".views").ok_or_else(|| {
            "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.views".to_owned()
        });
        let declared = declared.and_then(|(hash, stage, _)| {
            let key = (hash, stage);
            if !files.contains_key(&key) {
                return Err(format!(
                    "a declaration of structure views with no usable {}.{}.dxil beside it",
                    key.0, key.1
                ));
            }
            let views = views(&path);
            match views {
                Ok((views, heap)) => {
                    let file = files.get_mut(&key).expect("checked above");
                    file.views = views;
                    file.heap = heap;
                    Ok(())
                }
                Err(why) => {
                    let name = files
                        .remove(&key)
                        .map(|f| f.path.display().to_string())
                        .unwrap_or_default();
                    Err(format!(
                        "{why}; the replacement {name} beside it is not used"
                    ))
                }
            }
        });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
        }
    }
    small_beside(dir, &mut files);
    for path in interfaces {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let declared = key(name, ".interface")
            .ok_or_else(|| {
                "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.interface"
                    .to_owned()
            })
            .and_then(|(hash, stage, _)| {
                let key = (hash, stage);
                if !files.contains_key(&key) {
                    return Err(format!(
                        "an interface with no usable {}.{}.dxil beside it",
                        key.0, key.1
                    ));
                }
                let interface = read_interface(&path)?;
                files.get_mut(&key).expect("checked above").interface = Some(interface);
                Ok(())
            });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement interface refused: {why}");
        }
    }
    REFUSED.fetch_add(refused, Relaxed);
    tracing::info!(
        folder = %dir.display(),
        usable = files.len(),
        with_structure_views = files.values().filter(|f| !f.views.is_empty()).count(),
        with_interface = files.values().filter(|f| f.interface.is_some()).count(),
        hw_rt = crate::ShaderIr::Emit::hw_rt(),
        refused,
        "shader replacements: folder read"
    );
    Ok(files)
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn key(name: &str, suffix: &str) -> Option<(String, &'static str, ShaderKind)> {
    name.strip_suffix(suffix)
        .and_then(|stem| stem.split_once('.'))
        .filter(|(hash, _)| {
            hash.len() == 16 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
        .and_then(|(hash, stage)| {
            STAGES
                .iter()
                .find(|s| s.0 == stage)
                .map(|s| (hash.to_owned(), s.0, s.1))
        })
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn views(path: &Path) -> Result<(Vec<View>, bool), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    views_str(&text)
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn views_str(text: &str) -> Result<(Vec<View>, bool), String> {
    let mut views: Vec<View> = Vec::new();
    let mut heap = false;
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if line == "heap" {
            heap = true;
            continue;
        }
        let bad = |what: &str| {
            format!(
                "line {}: {what} (a line is `<k> <root parameter> <dword>` [positions])",
                n + 1
            )
        };
        let mut words: Vec<&str> = line.split_whitespace().collect();
        let positions = words.len() == 4 && words[3] == "positions";
        if positions {
            words.pop();
        }
        let words: Vec<u32> = words
            .into_iter()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| bad("not three decimal numbers"))?;
        let &[k, slot, dword] = words.as_slice() else {
            return Err(bad("not three numbers"));
        };
        if k >= u32::from(RTAS_VIEWS) {
            return Err(bad(&format!(
                "structure view {k}: there are {RTAS_VIEWS} (t{SLOT_RTAS}..)"
            )));
        }
        let slot = u8::try_from(slot).map_err(|_| bad(&format!("root parameter {slot}")))?;
        if dword % 8 != 0 {
            return Err(bad(&format!(
                "dword {dword} is not the start of a descriptor (a multiple of 8)"
            )));
        }
        if views.iter().any(|v| u32::from(v.k) == k) {
            return Err(bad(&format!("structure view {k} declared twice")));
        }
        views.push(View {
            k: k as u8,
            slot,
            dword,
            positions,
        });
    }
    if views.is_empty() {
        return Err("it declares no structure view".to_owned());
    }
    Ok((views, heap))
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn read_interface(path: &Path) -> Result<Interface, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    read_interface_str(&text)
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn read_interface_str(text: &str) -> Result<Interface, String> {
    let mut f = Interface::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| format!("line {}: {what}", n + 1);
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["user", index, "group-base"] => {
                let index = index
                    .parse()
                    .map_err(|_| bad("not a decimal user-data dword"))?;
                if f.group_base.replace(index).is_some() {
                    return Err(bad("the group base declared twice"));
                }
            }
            ["strides"] => f.strides = true,
            ["sampler", at, w @ ..] if (4..=5).contains(&w.len()) => {
                let at: usize = at
                    .parse()
                    .map_err(|_| bad("not a decimal sampler number"))?;
                if at != f.samplers.len() {
                    return Err(bad(&format!(
                        "sampler {at} where s{} comes next",
                        f.samplers.len()
                    )));
                }
                let compare = match w.get(4) {
                    None => false,
                    Some(&"compare") => true,
                    Some(_) => {
                        return Err(bad("the word after the sampler's four is not `compare`"));
                    }
                };
                let mut words = [0u32; 4];
                for (k, word) in w[..4].iter().enumerate() {
                    words[k] = u32::from_str_radix(word.trim_start_matches("0x"), 16)
                        .map_err(|_| bad("a sampler word that is not hex"))?;
                }
                f.samplers.push((words, compare));
            }
            _ => {
                return Err(bad(
                    "not `user <index> group-base`, `strides` or `sampler <n> <four hex words> [compare]`",
                ));
            }
        }
    }
    Ok(f)
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn load(path: &Path) -> Result<((String, &'static str), File), String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let Some((hash, stage, kind)) = key(name, ".dxil") else {
        return Err(
            "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.dxil (or .views, a declaration)".to_owned()
        );
    };
    let bytes = std::fs::read(path).map_err(|e| format!("unreadable: {e}"))?;
    load_bytes(hash, stage, kind, path.to_owned(), bytes)
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn load_bytes(
    hash: String,
    stage: &'static str,
    kind: ShaderKind,
    path: PathBuf,
    mut bytes: Vec<u8>,
) -> Result<((String, &'static str), File), String> {
    let c = Container::parse(&bytes).map_err(|e| format!("its container does not parse ({e})"))?;
    if c.size != bytes.len() {
        return Err(format!("{} bytes, its container {}", bytes.len(), c.size));
    }
    let part = c
        .part(FourCC::DXIL)
        .ok_or("a container without a DXIL part")?;
    let program =
        DxilProgram::parse(part.data).map_err(|e| format!("its DXIL part does not parse: {e}"))?;
    if program.kind != kind {
        return Err(format!("a {:?} program, named {stage}", program.kind));
    }
    if c.part(FourCC::RTS0).is_some() {
        return Err(
            "it has a root signature of its own (RTS0); host is made from the translation"
                .to_owned(),
        );
    }
    let bindings = bindings(&c)?;
    let digest = crate::ShaderIr::Emit::container_digest(&bytes);
    let digest_set = bytes[4..20] != digest;
    if digest_set {
        bytes[4..20].copy_from_slice(&digest);
    }
    let file = File {
        path: path.to_owned(),
        bytes,
        digest_set,
        bindings,
        views: Vec::new(),
        heap: false,
        interface: None,
        small: None,
    };
    Ok(((hash, stage), file))
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn bindings(c: &Container) -> Result<Vec<Binding>, String> {
    let psv = c
        .part(FourCC::PSV0)
        .ok_or("no PSV0 part: its bindings cannot be checked")?
        .data;
    let word = |at: usize| {
        psv.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
            .ok_or_else(|| "a PSV0 part cut short".to_owned())
    };
    let info = word(0)? as usize;
    let count = word(4 + info)? as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let stride = word(8 + info)? as usize;
    if stride < 16 {
        return Err(format!("PSV0 resource records of {stride} bytes"));
    }
    (0..count)
        .map(|i| {
            let at = 12 + info + i * stride;
            Ok(Binding {
                kind: word(at)?,
                space: word(at + 4)?,
                lower: word(at + 8)?,
                upper: word(at + 12)?,
                structure: stride >= 24 && word(at + 16)? == KIND_STRUCTURE,
            })
        })
        .collect()
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn declared(host: &HostShader, b: &Binding, register: u32) -> bool {
    let root = |slots: &[u8]| {
        b.space == ROOT_CBV_SPACE && u8::try_from(register).is_ok_and(|r| slots.contains(&r))
    };
    match b.kind {
        2 => {
            (b.space == USER_DATA_SPACE && register == 0 && host.user_data_dwords() > 0)
                || root(&host.root_cbvs)
        }
        4 => root(&host.root_srvs) && u8::try_from(register).is_ok_and(is_rtas_slot) == b.structure,
        7 => root(&host.root_uavs),
        1 => b.space == SAMPLER_SPACE && (register as usize) < host.static_samplers.len(),
        _ => false,
    }
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn interface(host: &HostShader) -> String {
    let slots = |s: &[u8]| s.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
    let user = host
        .user_data
        .iter()
        .map(|u| format!("{}:{}/{:?}/{}", u.index, u.slot, u.root, u.dword))
        .collect::<Vec<_>>()
        .join(" ");
    let (structures, raw): (Vec<u8>, Vec<u8>) =
        host.root_srvs.iter().partition(|&&s| is_rtas_slot(s));
    format!(
        "user data b0 space0 {} dwords [dword:root parameter/type/dword {user}]; root CBVs b space1 [{}]; raw SRVs t \
         space1 [{}]; structures t space1 [{}]; raw UAVs u space1 [{}]; immediate samplers s0..s{} space0",
        host.user_data_dwords(),
        slots(&host.root_cbvs),
        slots(&raw),
        slots(&structures),
        slots(&host.root_uavs),
        host.static_samplers.len() as i64 - 1,
    )
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn views_text(views: &[View]) -> String {
    if views.is_empty() {
        return "none declared".to_owned();
    }
    let positions = |v: &View| {
        if v.positions {
            format!(
                "+positions(u{},u{})",
                crate::Graphics::RayTracing::SLOT_INSTANCES + v.k,
                crate::Graphics::RayTracing::SLOT_POOL
            )
        } else {
            String::new()
        }
    };
    views
        .iter()
        .map(|v| {
            format!(
                "t{}={}/{}{}",
                SLOT_RTAS + v.k,
                v.slot,
                v.dword,
                positions(v)
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn reads_positions(file: &File) -> bool {
    file.bindings.iter().any(|b| {
        b.kind == 7
            && b.space == ROOT_CBV_SPACE
            && (b.lower..=b.upper).contains(&u32::from(crate::Graphics::RayTracing::SLOT_POOL))
    })
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn fnv1(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        h.wrapping_mul(0x0000_0100_0000_01b3) ^ u64::from(b)
    })
}

pub(in crate::Graphics::Pipelines::ShaderReplace) fn with_views(host: &HostShader, views: &[View]) -> Result<HostShader, String> {
    let mut with = HostShader {
        stage: host.stage,
        dxil: Vec::new(),
        user_data: host.user_data.clone(),
        samplers: host.samplers.clone(),
        static_samplers: host.static_samplers.clone(),
        root_cbvs: host.root_cbvs.clone(),
        root_srvs: host.root_srvs.clone(),
        root_uavs: host.root_uavs.clone(),
        root_indexed_views: host.root_indexed_views.clone(),
        half_views: host.half_views.clone(),
        half_accesses: host.half_accesses,
        lds_meetings: host.lds_meetings,
        constant_reads: host.constant_reads.clone(),
        slot_views: host.slot_views.clone(),
    };
    if !views.is_empty() {
        let rtas_end = USER_RTAS + u32::from(RTAS_VIEWS);
        with.user_data.retain(|u| {
            !matches!(
                u.root,
                RootType::Other(n) if (USER_RTAS..rtas_end).contains(&n) || n == USER_RTAS_HEAP
            )
        });
        with.root_srvs.retain(|&s| !is_rtas_slot(s));
    }
    for v in views {
        let root = RootType::Other(USER_RTAS + u32::from(v.k));
        let index = with
            .user_data
            .iter()
            .map(|u| u.index + 1)
            .max()
            .unwrap_or(0);
        with.user_data.push(UserData {
            index,
            slot: v.slot,
            root,
            dword: v.dword,
        });
        let slot = SLOT_RTAS + v.k;
        if !with.root_srvs.contains(&slot) {
            with.root_srvs.push(slot);
        }
        if v.positions {
            for slot in [
                crate::Graphics::RayTracing::SLOT_INSTANCES + v.k,
                crate::Graphics::RayTracing::SLOT_POOL,
                SLOT_RT_COUNTS,
            ] {
                if !with.root_uavs.contains(&slot) {
                    with.root_uavs.push(slot);
                }
            }
        }
    }
    Ok(with)
}

use anyhow::{Context, Result, bail};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

pub fn selected_exe(args: &[OsString]) -> Result<Option<PathBuf>> {
    if args.first().is_none_or(|arg| arg != "run") {
        return Ok(None);
    }
    if args.len() < 2 {
        bail!("Expected run <game.exe> --execute --console <series-s|series-x>");
    }
    let mut execute = false;
    let mut console = false;
    let mut i = 2;
    while i < args.len() {
        match args[i].to_str() {
            Some("--execute") if !execute => execute = true,
            Some("--console") if !console => {
                i += 1;
                if !matches!(
                    args.get(i).and_then(|v| v.to_str()),
                    Some("series-s" | "series-x")
                ) {
                    bail!("XSEmu supplied an invalid console model");
                }
                // SeriesEmu's own launcher remains the authority for settings.
                console = true;
            }
            _ => bail!("Unsupported XSEmu runner argument: {:?}", args[i]),
        }
        i += 1;
    }
    if !execute {
        bail!("XSEmu's run command must include --execute");
    }
    let path = Path::new(&args[1]);
    if !path.is_file()
        || !path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("game_scarlett_master.exe"))
    {
        bail!("Select the original game_scarlett_master.exe in XSEmu");
    }
    // Avoid adding a verbatim Windows prefix to ordinary local paths: the
    // title can append forward slashes, which that prefix stops normalizing.
    Ok(Some(
        dunce::canonicalize(path).context("cannot resolve the selected game executable")?,
    ))
}

pub fn select_game(config: &Path, exe: &Path) -> Result<()> {
    let before = match fs::read_to_string(config) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).context("cannot read SeriesEmu's existing launcher settings"),
    };
    let mut doc: toml_edit::DocumentMut = before
        .parse()
        .context("SeriesEmu's launcher.toml is invalid; leaving it unchanged")?;
    let exe = exe
        .to_str()
        .context("the game path cannot be represented in SeriesEmu's launcher settings")?;
    // v1.7.2 keeps a game library as well as the active executable. Select the
    // matching entry, or add the supplied game using the current launcher
    // choices. Keep every other entry, cover and graphics option intact.
    let console = doc.get("console").and_then(|v| v.as_integer()).unwrap_or(0);
    let profile = doc
        .get("graphics_profile")
        .and_then(|v| v.as_integer())
        .unwrap_or(2);
    let selection = match doc.get_mut("library") {
        Some(toml_edit::Item::ArrayOfTables(library)) if !library.is_empty() => {
            let existing = library.iter().position(|entry| {
                entry
                    .get("exe")
                    .and_then(|v| v.as_str())
                    .is_some_and(|stored| stored.eq_ignore_ascii_case(exe))
            });
            let index = existing.unwrap_or_else(|| {
                let path = Path::new(exe);
                let title = path
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .map(str::trim)
                    .filter(|n| {
                        !n.is_empty()
                            && !n.eq_ignore_ascii_case("bin")
                            && !n.eq_ignore_ascii_case("x64")
                    })
                    .or_else(|| path.file_stem().and_then(|n| n.to_str()))
                    .unwrap_or("Untitled");
                let mut entry = toml_edit::Table::new();
                entry["title"] = toml_edit::value(title);
                entry["exe"] = toml_edit::value(exe);
                entry["console"] = toml_edit::value(console);
                entry["graphics_profile"] = toml_edit::value(profile);
                library.push(entry);
                library.len() - 1
            });
            let entry = library.get(index).expect("selected library entry");
            Some((
                index,
                entry
                    .get("console")
                    .and_then(|v| v.as_integer())
                    .unwrap_or(0),
                entry
                    .get("graphics_profile")
                    .and_then(|v| v.as_integer())
                    .unwrap_or(2),
            ))
        }
        // The original launcher imports an old single-game config itself.
        None => None,
        Some(item)
            if item.as_array().is_some_and(|v| v.is_empty())
                || item.as_array_of_tables().is_some_and(|v| v.is_empty()) =>
        {
            None
        }
        _ => bail!("SeriesEmu's game library is invalid; leaving launcher settings unchanged"),
    };
    if let Some((index, console, profile)) = selection {
        doc["selected_game"] = toml_edit::value(index as i64);
        doc["console"] = toml_edit::value(console);
        doc["graphics_profile"] = toml_edit::value(profile);
    }
    doc["exe"] = toml_edit::value(exe);
    let after = doc.to_string();
    if after == before {
        return Ok(());
    }
    super::payload::replace_file(config, after.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "SeriesEMUXS {name} é {} {unique}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn preserves_settings_and_passes_native_commands_through() {
        let dir = fixture("settings");
        let config = dir.join("launcher.toml");
        let before = "# user's settings\nconsole = 1\nfg_times = 0\nresolution = 3\nunknown_future_option = 'keep me'\n";
        fs::write(&config, before).unwrap();
        let exe = dir.join("game_scarlett_master.exe");
        fs::write(&exe, b"fixture").unwrap();
        select_game(&config, &exe).unwrap();
        let after = fs::read_to_string(&config).unwrap();
        assert!(after.starts_with(before));
        let doc = after.parse::<toml_edit::DocumentMut>().unwrap();
        assert_eq!(doc["exe"].as_str(), exe.to_str());
        for command in [
            vec![],
            vec!["play".into(), exe.clone().into_os_string()],
            vec!["preload".into(), "--used".into()],
            vec!["--version".into()],
        ] {
            assert!(selected_exe(&command).unwrap().is_none());
        }
        let invalid = "[broken";
        fs::write(&config, invalid).unwrap();
        assert!(select_game(&config, &exe).is_err());
        assert_eq!(fs::read_to_string(&config).unwrap(), invalid);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn xsemu_handshake_preserves_usable_asset_paths() {
        let dir = fixture("game path");
        let exe = dir.join("game_scarlett_master.exe");
        fs::write(&exe, b"fixture").unwrap();
        fs::create_dir_all(dir.join("data/ttdb/graphics")).unwrap();
        fs::write(
            dir.join("data/ttdb/graphics/ttdb_graphics.ttpf"),
            b"fixture",
        )
        .unwrap();
        let supplied = fs::canonicalize(&exe).unwrap().into_os_string();
        for flags in [
            ["--execute", "--console", "series-s"],
            ["--console", "series-x", "--execute"],
        ] {
            let mut args = vec!["run".into(), supplied.clone()];
            args.extend(flags.map(OsString::from));
            let selected = selected_exe(&args).unwrap().unwrap();
            let asset = format!(
                "{}/data/ttdb/graphics/ttdb_graphics.ttpf",
                selected.parent().unwrap().display()
            );
            assert_eq!(fs::read(asset).unwrap(), b"fixture");
        }
        for flags in [
            vec![],
            vec!["--console", "series-s"],
            vec!["--execute", "--console", "bad"],
            vec!["--execute", "--execute"],
        ] {
            let mut args = vec!["run".into(), supplied.clone()];
            args.extend(flags.into_iter().map(OsString::from));
            assert!(selected_exe(&args).is_err());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn selects_existing_v172_library_entry_without_changing_other_settings() {
        let dir = fixture("library");
        let config = dir.join("launcher.toml");
        let exe = dir.join("game_scarlett_master.exe");
        let mut doc: toml_edit::DocumentMut = r#"console = 0
graphics_profile = 1
selected_game = 0
dlss_mode = 4
fg_times = 0
ray_tracing = true
unknown_future_option = 'keep me'
[[library]]
title = 'Other game'
exe = 'other.exe'
console = 0
graphics_profile = 1
cover = 'other.png'
[[library]]
title = 'Selected game'
exe = 'placeholder'
console = 1
graphics_profile = 3
cover = 'selected.png'
future_entry_option = 'preserved'
"#
        .parse()
        .unwrap();
        doc["library"][1]["exe"] = toml_edit::value(exe.to_str().unwrap());
        let expected_other = doc["library"][0].to_string();
        fs::write(&config, doc.to_string()).unwrap();
        select_game(&config, &exe).unwrap();
        let after = fs::read_to_string(&config).unwrap();
        let selected: toml_edit::DocumentMut = after.parse().unwrap();
        assert_eq!(selected["selected_game"].as_integer(), Some(1));
        assert_eq!(selected["console"].as_integer(), Some(1));
        assert_eq!(selected["graphics_profile"].as_integer(), Some(3));
        assert_eq!(selected["library"][0].to_string(), expected_other);
        assert_eq!(
            selected["library"][1]["cover"].as_str(),
            Some("selected.png")
        );
        assert_eq!(
            selected["library"][1]["future_entry_option"].as_str(),
            Some("preserved")
        );
        for key in [
            "dlss_mode",
            "fg_times",
            "ray_tracing",
            "unknown_future_option",
        ] {
            assert_eq!(selected[key].to_string(), doc[key].to_string());
        }
        select_game(&config, &exe).unwrap();
        assert_eq!(fs::read_to_string(&config).unwrap(), after);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn adds_missing_v172_game_without_replacing_existing_library() {
        let dir = fixture("new library game");
        let config = dir.join("launcher.toml");
        let exe = dir.join("game_scarlett_master.exe");
        fs::write(&config, "console = 0\ngraphics_profile = 3\nfg_times = 0\n[[library]]\ntitle = 'Keep me'\nexe = 'other.exe'\ncover = 'cover.png'\n").unwrap();
        select_game(&config, &exe).unwrap();
        let after = fs::read_to_string(&config).unwrap();
        let doc: toml_edit::DocumentMut = after.parse().unwrap();
        assert_eq!(doc["library"].as_array_of_tables().unwrap().len(), 2);
        assert_eq!(doc["library"][0]["cover"].as_str(), Some("cover.png"));
        assert_eq!(doc["library"][1]["exe"].as_str(), exe.to_str());
        assert_eq!(doc["library"][1]["graphics_profile"].as_integer(), Some(3));
        assert_eq!(doc["selected_game"].as_integer(), Some(1));
        assert_eq!(doc["fg_times"].as_integer(), Some(0));
        select_game(&config, &exe).unwrap();
        assert_eq!(fs::read_to_string(&config).unwrap(), after);
        fs::write(&config, "library = 42\n").unwrap();
        assert!(select_game(&config, &exe).is_err());
        assert_eq!(fs::read_to_string(&config).unwrap(), "library = 42\n");
        fs::remove_dir_all(dir).unwrap();
    }
}

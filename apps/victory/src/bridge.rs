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
    if doc.get("exe").and_then(|v| v.as_str()) == Some(exe) {
        return Ok(());
    }
    doc["exe"] = toml_edit::value(exe);
    super::payload::replace_file(config, doc.to_string().as_bytes())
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
}

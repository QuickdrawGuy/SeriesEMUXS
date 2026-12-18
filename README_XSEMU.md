# SeriesEMUXS

XSEmu packaging for the clean [SnakeEmus PR2 validation engine](https://github.com/QuickdrawGuy/SnakeEmus/tree/5d9231d44c28a12fa4445c878b0f33e54336f232), pinned to commit `5d9231d44c28a12fa4445c878b0f33e54336f232`.

All engine files match that revision, including its launcher, settings, automatic hardware presets, source lockfile, build script and default configuration. The adapter adds no rendering, memory-budget or shader changes. SnakeEmus's reviewed general explicit-mip rounding correction and original 1536 MiB streaming cap on 8 GB cards are retained. Older compatibility workarounds remain. The separately preserved uncommitted performance snapshot is excluded.

## Add to XSEmu

Use this custom runner URL and update/build its default branch:

```text
https://github.com/QuickdrawGuy/SeriesEMUXS
```

XSEmu builds the `victory` adapter using its normal locked Windows command. The adapter packages a separately compiled SnakeEmus engine, still named `SeriesEmu.exe`, with the original release's runtime companions. Keep `victory.exe` in the writable runner installation folder so the companion files can be installed beside it.

## Launcher and settings

XSEmu's `run <exe> --execute --console <model>` handshake selects the requested executable and opens SeriesEmu's own launcher. The matching library entry is selected, or added if needed; other entries, covers and settings are preserved. Console and graphics choices in the original launcher remain authoritative. XSEmu's generic runner environment settings do not replace them.

The launcher, automatic hardware presets, shader prewarm, frame generation, diagnostics, saves and configuration paths are the same as in the pinned SnakeEmus engine. Prewarming runs through the original launcher or native `preload` command. The adapter stays attached to the launcher and its game/prewarm children; stopping it stops that process group.

Settings, saves and logs continue to use `%LOCALAPPDATA%\SeriesEmu`. Use the launcher's Debug & Diagnostics Mode and its log-folder button for engine diagnostics.

Native commands also pass through:

```powershell
.\victory.exe
.\victory.exe --version
.\victory.exe play C:\Games\Title\game.exe
.\victory.exe preload --used
```

The original standalone `./build.ps1` remains unchanged and builds the same engine directly.

## Build and preservation checks

The outer Cargo workspace contains only XSEmu's app and format compatibility crates and a committed lockfile. The `Source` workspace and its lockfile stay independent. The nested engine build matches the original build script: x86-64-v3, fat LTO, one codegen unit and line-table debug information. The wrapper uses Rust 1.98.1.

CI fetches the exact public SnakeEmus commit from `SNAKE_ENGINE.json` and checks every engine Git blob, file mode, checked-out file and source-tree inventory before and after building. CI metadata is excluded from engine identity; engine files have no exceptions. The BCPack table is checked separately. CI runs XSEmu's exact locked release build, adapter settings/library/process tests, the unchanged codec baseline and a packaged `--version` smoke test with companion-file checks.

```powershell
python scripts/verify-preservation.py
cargo build --locked --release --target x86_64-pc-windows-msvc --target-dir target -p victory --bin victory
```

For a fresh manual checkout, fetch the pinned commit before running the preservation script:

```powershell
git fetch --no-tags https://github.com/QuickdrawGuy/SnakeEmus.git 5d9231d44c28a12fa4445c878b0f33e54336f232
```

Companions come from upstream `v1.7.2/release.zip`, SHA-256 `35becb5623606b553af6fc113e0d8e599950130286d07854e09a3550b23ffd4d`. The archive is verified before packaging. Its prebuilt executable is excluded; the engine is compiled from the preserved source. Existing companions are kept, and missing files are installed.

Passing source/build/packaging checks does not establish in-game image quality, GPU edge-rounding behavior, FPS or VRAM use on target hardware. Those checks still require the target GPU and gameplay workload. No shader-cache version was changed; the engine's source-based shader key invalidates translated shaders affected by the correction.

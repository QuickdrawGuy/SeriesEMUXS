# SeriesEMUXS

XSEmu packaging for the original [SeriesEmu v1.7.2](https://github.com/ultimateskidder69420/SeriesEmu/releases/tag/v1.7.2), pinned to upstream commit `ae53ab4e560249e31709b5fdd42eecd844198d49`.

All 751 files from that upstream snapshot are preserved, including the full engine, launcher, hardware presets, original source lockfile, build script and default configuration. There are no SeriesEMUXS engine patches, shader overrides, lighting changes or custom runtime logging. Earlier SeriesEMUXS engine experiments have been removed.

## Add to XSEmu

Use this custom runner URL and update/build its default branch:

```text
https://github.com/QuickdrawGuy/SeriesEMUXS
```

XSEmu builds the small `victory` adapter using its normal locked Windows command. The adapter packages a separately compiled, unmodified SeriesEmu executable and the original release's runtime companions. Keep `victory.exe` in the writable runner installation folder so its companion files can be installed beside it.

## Original launcher and settings

XSEmu's `run <exe> --execute --console <model>` handshake selects the requested executable and opens SeriesEmu's own launcher. The v1.7.2 library entry is selected, or added if needed; other entries, covers and settings are preserved. The console and graphics choices in SeriesEmu's launcher remain authoritative. XSEmu's generic VIctory environment settings do not replace them.

The original launcher, hardware choices, shader prewarm, frame generation, debug mode, saves and graphics behavior remain upstream code. Prewarming runs through SeriesEmu's own launcher or its native `preload` command. The adapter stays attached to the launcher and its game/prewarm children; stopping it stops that process group.

SeriesEmu uses its original `%LOCALAPPDATA%\SeriesEmu` folders. Earlier `seriesemuxs-play-*` automatic diagnostics and the custom GPU-timing marker are no longer active. Use the original launcher's Debug & Diagnostics Mode and its log-folder button for upstream diagnostics.

Native commands also pass through:

```powershell
.\victory.exe
.\victory.exe --version
.\victory.exe play C:\Games\Title\game_scarlett_master.exe
.\victory.exe preload --used
```

The original standalone `./build.ps1` remains unchanged and builds the same engine directly.

## Build and preservation checks

The outer Cargo workspace contains only XSEmu's app and format compatibility crates. The original `Source` workspace and its lockfile stay independent. The nested engine build matches the original build script: AVX2/x86-64-v3, fat LTO, one codegen unit and line-table debug information. The wrapper uses Rust 1.98.1.

CI checks all original Git blob IDs and modes, the checked-out file contents and the exact file inventory before and after building. It accepts zero modifications or extra files in the upstream source tree. It also checks the BCPack table, runs XSEmu's exact locked release build, tests the adapter's settings/library handoff and process lifetime, checks the unchanged codec baseline, and runs the packaged original executable with `--version` while checking its companion files.

```powershell
python scripts/verify-preservation.py
cargo build --locked --release --target x86_64-pc-windows-msvc --target-dir target -p victory --bin victory
```

Companions come from upstream `v1.7.2/release.zip`, SHA-256 `35becb5623606b553af6fc113e0d8e599950130286d07854e09a3550b23ffd4d`. The downloaded archive is verified before packaging. Its prebuilt executable is excluded; the engine is compiled from the preserved source. Existing companion files are kept, and missing files, including the new D3D12 SDK layers DLL, are installed.

## Upstream rendering changes

The imported update includes the developer's shader-specific lowering rules, texture-sampling and synchronization corrections, water-reflection temporal-resolve guard, and non-RT ambient/reflection history changes. These are imported unchanged; no previous SeriesEMUXS rendering patch is layered over them.

Upstream v1.7.2 still lists occasional ground flickering when moving the camera. Build and packaging checks cannot establish game-specific image quality or frame rate.

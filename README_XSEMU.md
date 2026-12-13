# SeriesEMUXS

XSEmu packaging for [SeriesEmu](https://github.com/ultimateskidder69420/SeriesEmu/releases/tag/v1.6), pinned to upstream commit `ede6f8e205eb64d72c0514bd93311b913de28e45` (v1.6).

This includes the redesigned launcher and all upstream changes through v1.6: AMD shader/queue stability changes, direct mouse movement and UMA support, together with the earlier stutter, alias-pool and upscaling fixes. The original v1.6 source snapshot is preserved exactly, including its settings and defaults. Upstream still reports Cargo version `1.0.0`; the pinned source commit identifies this release.

## Install in XSEmu

Add this repository's public GitHub URL in **Runners → Add custom runner**, check the repository, and build/install it. Select SeriesEMUXS for your game and launch it. SeriesEmu's original graphical launcher opens with the selected `game_scarlett_master.exe`; use its original settings and press Play there.

The initial build also downloads the original v1.6 release's companion bundle, checking its SHA-256 before embedding it. XSEmu only installs `victory.exe`, so the adapter places the source-built `SeriesEmu.exe` and missing companion files beside it at first launch. It does not execute the release archive's prebuilt executable. The original D3D12, NVIDIA, AMD, overlay config and shipped notice files are included. Existing companion files are preserved, including manually installed SDK versions. Every companion file in v1.6 is byte-identical to v1.0, so this preservation also works when updating an existing installation.

Keep `victory.exe` in the runner's writable installation folder. Moving it alone makes the adapter restore missing companion files on its next start. The original GUI can also be opened directly from the installed `SeriesEmu.exe`.

## Original behavior

Every file under `Source/`, including its engine, launcher, defaults, dependencies and lockfile, is unchanged. The engine is compiled separately with the original `build.ps1` settings: Rust 1.98.1, AVX2/x86-64-v3, fat LTO, one codegen unit and line-table debug info.

Settings remain in `%LOCALAPPDATA%\SeriesEmu\config\launcher.toml`. Saves remain in `%LOCALAPPDATA%\SeriesEmu\saves`, caches in `cache`, and crash reports in `crash`. The adapter runs the original save/settings migration before inserting the selected executable path. It preserves the other TOML values and comments, and refuses to replace malformed settings.

XSEmu's console argument is accepted for compatibility; the console and graphics choices in SeriesEmu's own launcher remain authoritative. XSEmu's generic VIctory environment variables do not override SeriesEmu's settings. Shader preload remains the original launcher's **Preload Shaders** feature and the native `preload` command; the adapter does not advertise another shader compiler to XSEmu.

The adapter waits for the original launcher and its game/preload children, so XSEmu continues to track the run after SeriesEmu closes its launcher. Stopping the adapter also stops that process group.

Native commands are forwarded without translation:

```powershell
.\victory.exe
.\victory.exe play 'D:\My Game\game_scarlett_master.exe'
.\victory.exe preload --used
```

The original standalone build still works with `./build.ps1`; it produces the original `executable/SeriesEmu.exe` and uses the same settings and saves.

## Build and verification

XSEmu's exact build command is:

```powershell
cargo build --locked --release --target x86_64-pc-windows-msvc --target-dir target -p victory --bin victory
```

The root compatibility workspace is separate from the unchanged `Source` workspace. `victory-formats` exposes the original pure codec modules; its BCPack table is an exact copy of the original table so XSEmu does not download an unrelated one.

Run `python scripts/verify-preservation.py`, `cargo test --locked -p victory --lib -- --test-threads=1`, and `python scripts/check-codec-baseline.py`. Windows tests cover the launcher's descendant-process lifetime and argument quoting; other platforms can run the path/settings/bundle and original codec tests. CI uses Windows for the actual XSEmu build command and these integration checks. No included test executes a game or proves game-specific rendering, stability or frame rates.

One existing upstream XMA continuation-packet fixture fails in the unchanged source (`the_frame_after_continuation_packets_starts_in_the_next_packet_with_frames`, expected 49184, received 32864). The baseline checker reports that failure explicitly and rejects any additional codec failures. The integration preserves the original codec implementation rather than changing audio behavior.

Pinned companion bundle: upstream `v1.6/release.zip`, SHA-256 `4415f8a586b494483ddf25bb06555f8d8b959c53cff265f1b59dc53c45ae0fe1`. The archive is downloaded during the build, not committed to this repository. A changed archive is rejected until explicitly reviewed and repinned.

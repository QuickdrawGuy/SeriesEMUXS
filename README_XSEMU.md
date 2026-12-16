# SeriesEMUXS

XSEmu packaging for [SeriesEmu](https://github.com/ultimateskidder69420/SeriesEmu/releases/tag/v1.6), pinned to upstream commit `ede6f8e205eb64d72c0514bd93311b913de28e45` (v1.6).

This includes the redesigned launcher and all upstream changes through v1.6: AMD shader/queue stability changes, direct mouse movement and UMA support, together with the earlier stutter, alias-pool and upscaling fixes. It also applies the developer-recommended RT-off lighting correction described below. Upstream still reports Cargo version `1.0.0`; the pinned source commit identifies this release.

## Install in XSEmu

Add this repository's public GitHub URL in **Runners → Add custom runner**, check the repository, and build/install it. Select SeriesEMUXS for your game and launch it. SeriesEmu's original graphical launcher opens with the selected `game_scarlett_master.exe`; use its original settings and press Play there.

The initial build also downloads the original v1.6 release's companion bundle, checking its SHA-256 before embedding it. XSEmu only installs `victory.exe`, so the adapter places the source-built `SeriesEmu.exe` and missing companion files beside it at first launch. It does not execute the release archive's prebuilt executable. The original D3D12, NVIDIA, AMD, overlay config and shipped notice files are included. Existing companion files are preserved, including manually installed SDK versions. Every companion file in v1.6 is byte-identical to v1.0, so this preservation also works when updating an existing installation.

Keep `victory.exe` in the runner's writable installation folder. Moving it alone makes the adapter restore missing companion files on its next start. The original GUI can also be opened directly from the installed `SeriesEmu.exe`.

## Original behavior

The launcher UI, saved settings, hardware presets, dependencies and lockfile are unchanged. Changes under `Source/` are restricted to the reviewed RT-off lighting policies, opaque reflection-output initialization and validation, command handling, pixel-export validity, session diagnostics, and their tests. The preservation checker pins all modified and added source files by SHA-256 and checks every other original file against v1.6. The engine is compiled separately with the original `build.ps1` settings: Rust 1.98.1, AVX2/x86-64-v3, fat LTO, one codegen unit and line-table debug info.

## Automatic diagnostics

Each game process saves a log in `%LOCALAPPDATA%\SeriesEmu\diagnostics`, named `seriesemuxs-play-YYYYMMDD-HHMMSS-PID.log` (UTC). No console command is needed. Logging uses a bounded background queue; render threads do not wait for disk writes. Each log is limited to 8 MiB, with the five most recent session logs retained. Completed lines are flushed as they are written so they remain available after force-closing a game; the last queued messages can be lost when a process is killed. Initialization or disk failures do not prevent launching.

The log records the selected console/profile and memory budget requests, existing reflection fallback warnings, aggregated resource reports, actual frame-generation status, present-interval percentiles, and Windows' local/shared video-memory usage and budgets. Ordinary per-draw debug/trace messages are filtered out. These reports help distinguish missing resources, memory pressure, and slow passes; they do not establish which draw caused a visual defect by themselves.

For an opt-in GPU timing capture, create an empty `%LOCALAPPDATA%\SeriesEmu\config\seriesemuxs-gpu-times.enable` file, then restart the game. This enables the engine's existing GPU timestamp collector and records its pass timings in the same session log. Capture approximately 30–60 seconds in the affected scene, then stop the game, remove the marker, and send the newest log. Timestamp collection adds measurement overhead; use a normal run to assess final performance. The marker is read once per game process. Shader caches and launcher quality selections are unaffected.

## Conditional pixel exports

The shader translator now preserves export validity along the path each pixel invocation took. Previously, if one branch completed a colour export and another wrote nothing, joining at a common return could unconditionally discard both branches. Valid colour is now retained while non-exporting paths still discard. Coverage follows the emitted control-flow graph, including loop back-edges and blocks introduced during lowering. Existing explicit discard conditions, quad masks, early-depth/stencil rules, and RT settings are preserved.

Regression tests exercise mixed exporting/non-exporting branches, empty shared returns, and an export carried through a loop. Windows CI requires the SDK DXIL validator to accept these emitted shaders before running XSEmu's exact build command. This fixes a reproduced translator defect; the reported boat and eye artifacts still need verification in game. The normal shader source fingerprint selects new translations automatically; shader-cache deletion is unnecessary.

## RT-off lighting correction

When hardware ray tracing is disabled, the indoor bloom correction and the known RT traced-shadow skip now default to enabled, and the opaque ray-miss pass defaults to skipped. This activates the existing room-light limits, reflection luminance clamp, and GPU-readiness guards instead of adding a global brightness adjustment. Hardware RT behavior is unchanged: these two corrections stay disabled and the ray-miss pass remains enabled. The existing alpha, water and unknown-layer exclusions are preserved.

The helpers retain their explicit true/false parsing, including case-insensitive on/off and yes/no; an absent or invalid value uses the corrected defaults. The original launcher currently calls these helpers without raw overrides, so no new environment variable or launcher setting is introduced.

When skipping the opaque ray-miss pass, the runner now clears its compatible R11G11B10_FLOAT radiance output instead of leaving stale data for later reflection passes. The clear is ordered against earlier and later GPU work with UAV barriers. Direct and indirect command paths share the replacement logic and run the original shader if replacement is unavailable; the warning includes the shader hash and layer. Unsupported formats, arrays, MSAA views and out-of-range mip levels are rejected. Water, alpha and unknown layers retain their existing behavior. The change targets unstable or excessively bright material reflections; it does not change cinematic depth of field, upscaler settings or texture quality.

Update/build the runner in XSEmu, fully stop the running game and SeriesEmu, then relaunch. The affected passes are selected at command dispatch or compiled afresh in memory, so existing translated game shaders remain valid; no shader-cache deletion or fresh preload is required. Automated tests cover the policies, RT gating, opaque-layer scope, and compilation of the legacy, custom and corrected-default ambient HLSL variants. Visual confirmation still requires replaying the affected scene on the user's GPU.

Settings remain in `%LOCALAPPDATA%\SeriesEmu\config\launcher.toml`. Saves remain in `%LOCALAPPDATA%\SeriesEmu\saves`, caches in `cache`, and crash reports in `crash`. The adapter runs the original save/settings migration before inserting the selected executable path. It preserves the other TOML values and comments, and refuses to replace malformed settings.

XSEmu's console argument is accepted for compatibility; the console and graphics choices in SeriesEmu's own launcher remain authoritative. XSEmu's generic VIctory environment variables do not override SeriesEmu's settings. Shader preload remains the original launcher's **Preload Shaders** feature and the native `preload` command; the adapter does not advertise another shader compiler to XSEmu.

The adapter waits for the original launcher and its game/preload children, so XSEmu continues to track the run after SeriesEmu closes its launcher. Stopping the adapter also stops that process group.

Native commands are forwarded without translation:

```powershell
.\victory.exe
.\victory.exe play 'D:\My Game\game_scarlett_master.exe'
.\victory.exe preload --used
```

The standalone build still works with `./build.ps1`; it produces `executable/SeriesEmu.exe` with the same lighting correction and uses the same settings and saves.

## Build and verification

XSEmu's exact build command is:

```powershell
cargo build --locked --release --target x86_64-pc-windows-msvc --target-dir target -p victory --bin victory
```

The root compatibility workspace is separate from the native `Source` workspace. `victory-formats` exposes the original pure codec modules; its BCPack table is an exact copy of the original table so XSEmu does not download an unrelated one.

Run `python scripts/verify-preservation.py`, `cargo test --locked -p victory --lib -- --test-threads=1`, and `python scripts/check-codec-baseline.py`. Windows tests cover the launcher's descendant-process lifetime and argument quoting; other platforms can run the path/settings/bundle and original codec tests. Windows CI also runs the native Ambient, ReflectAmbientTests, ReflectFast and System::Logging test groups before the actual XSEmu build command and integration checks. No included test executes a game or proves game-specific rendering, stability or frame rates.

One existing upstream XMA continuation-packet fixture fails in the unchanged source (`the_frame_after_continuation_packets_starts_in_the_next_packet_with_frames`, expected 49184, received 32864). The baseline checker reports that failure explicitly and rejects any additional codec failures. The integration preserves the original codec implementation rather than changing audio behavior.

Pinned companion bundle: upstream `v1.6/release.zip`, SHA-256 `4415f8a586b494483ddf25bb06555f8d8b959c53cff265f1b59dc53c45ae0fe1`. The archive is downloaded during the build, not committed to this repository. A changed archive is rejected until explicitly reviewed and repinned.

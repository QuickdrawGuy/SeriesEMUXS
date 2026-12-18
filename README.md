# SnakeEmus

SnakeEmus publishes the clean SeriesEmu PR2 validation revision, retaining the original launcher, settings, automatic hardware presets and native command-line interface.

The source starts at `1a6c9c8` and applies the reviewed correction previously validated as `6cf2661`. PR #2's corner-sample hash hook is replaced with a 1/512-texel bias for non-AMD explicit-level 2D sampling. Gather, comparison, cube and integer-addressed reads are excluded. The original multi-wave barrier/LDS behavior and 1536 MiB automatic streaming cap for 8 GB cards remain unchanged. Older compatibility rules remain; this is not a claim that every application-specific workaround has been removed.

The separately supplied uncommitted performance snapshot is preserved separately. This published branch matches the clean validation source.

## Build and launch

Use Windows x64 with Visual Studio C++ build tools and Rust 1.98.1. The executable remains `SeriesEmu.exe`, with the original launcher and configuration folders.

```powershell
./build.ps1
```

The original `Source` workspace and lockfile are retained. Runtime companions come from the original v1.7.2 archive, SHA-256 `35becb5623606b553af6fc113e0d8e599950130286d07854e09a3550b23ffd4d`. Retain those companions and use the source-built executable rather than the archive's executable.

Windows CI builds the source, validates synthetic shader output, compares full test failures against the original PR2 baseline, and smoke-tests the packaged launcher with `--version`. Build/test success does not establish in-game image quality, real GPU rounding, FPS or VRAM usage on an 8 GB card.

XSEmu packaging is maintained in [SeriesEMUXS](https://github.com/QuickdrawGuy/SeriesEMUXS), using the same engine source with its original launcher/settings.

Upstream: [SeriesEmu](https://github.com/ultimateskidder69420/SeriesEmu). Original attribution and source history are retained.

---

## Original project documentation and attribution

# SeriesEmu

Experimental Xbox Series (Scarlett / GDK) compatibility layer and Direct3D 12 graphics translator for Windows, written in Rust.

> **Legal Notice:** SeriesEmu is an independent, clean-room interoperability project and is not affiliated with, sponsored by, or endorsed by Microsoft, NVIDIA, AMD, or any software publisher. This repository contains source code only. It does **not** include, distribute, or link to copyrighted game files, console firmware, decryption keys, shader caches, artwork, or proprietary SDK binaries. Users must supply their own legally obtained, unencrypted title files.

---

## Overview

SeriesEmu implements console system services in Rust alongside a native Direct3D 12 Enhanced Barriers renderer. It translates console shader containers to host DXIL and maps GPU command streams directly to D3D12, with optional upscaling and frame generation.

- **Multi-Title Launcher:** Console-style home dashboard with a multi-title library, per-title profile and preset selection, save backup/import, shader cache management, and keyboard/mouse/XInput controller navigation.
- **Upscaling & Frame Generation:** Supports NVIDIA DLSS, AMD FSR, and native output. Enabling Frame Generation automatically routes to NVIDIA DLSS Frame Generation on supported RTX GPUs and AMD FSR 3 Frame Generation on AMD, Intel, or FSR paths.
- **Automatic VRAM Scaling:** Keeps the same launcher presets across all hardware while silently scaling streaming budgets, mip retention, and idle heap release for 4 GB, 6 GB, 8 GB, and 12+ GB GPUs.
- **Shader Prewarming:** Overlaps IR translation with multithreaded D3D12 pipeline compilation to reduce runtime stutter.
- **Diagnostics Mode:** Off by default (zero runtime overhead, crash-only logging). When enabled in the launcher or via `--debug-mode`, writes D3D12 validation, stutter snapshots, per-frame metrics, CPU zone timings, and VRAM telemetry to `%LOCALAPPDATA%\SeriesEmu\logs\`.

---

## Requirements

| Component | Requirement |
| --- | --- |
| Operating System | Windows 10 or Windows 11 (`x86_64`) |
| GPU | Direct3D 12 Feature Level 12_0+ (NVIDIA, AMD, or Intel) |
| Rust Toolchain | Rust `1.88` or newer |
| Optional Runtimes | User-supplied D3D12 Agility SDK, NVIDIA Streamline / DLSS, or AMD FidelityFX SDK DLLs |

### VRAM Tier Behavior

| Detected VRAM | Automatic Behavior |
| --- | --- |
| 4 GB / 6 GB | Tightened streaming & mip budgets; Series X profile, hardware ray tracing, and incompatible frame-generation modes are disabled automatically |
| 8 GB | Series S profile and 2x frame generation supported with automatic streaming headroom |
| 12 GB+ | Unthrottled streaming budgets, Series X profile, and hardware ray tracing |

---

## Build & Run

### Build from Source

```powershell
./build.ps1
```

Outputs `executable/SeriesEmu.exe`.

### Usage

```powershell
# Open the launcher dashboard
./executable/SeriesEmu.exe

# Launch a user-supplied title executable directly
./executable/SeriesEmu.exe play <path-to-title-executable>

# Precompile recorded Tier-1 pipelines
./executable/SeriesEmu.exe preload --used
```

---

## Hotkeys

| Key | Action |
| --- | --- |
| `F10` | Toggle performance overlay |
| `F11` | Toggle borderless fullscreen |
| `F12` | Save PNG screenshot to `%LOCALAPPDATA%\SeriesEmu\screenshots\` |

---

## Legal, Copyright & DMCA Compliance

This software is developed solely for research, preservation, and software interoperability purposes. All compatibility behavior is derived from public documentation and clean-room analysis.

- **No Content or Proprietary Binaries:** Nothing playable ships with this repository. All third-party runtime DLLs (Agility SDK, DLSS, FidelityFX) are loaded dynamically at runtime and must be supplied separately by the user.
- **No Circumvention:** SeriesEmu contains no DRM bypasses, decryption routines, key material, or package-dumping utilities.
- **Independent Shaders:** Any optional replacement HLSL shaders included in the repository are independently authored for PC Direct3D 12 compatibility.
- **Trademarks:** All product names, console names, and trademarks belong to their respective owners and are used strictly for technical identification.
- **Contributions:** Pull requests or issues containing copyrighted assets, firmware, encryption keys, package dumps, or links to such material will be rejected immediately.
- **Rights Holders:** If you believe any material in this repository infringes on your rights, open an issue with specifics for prompt review and removal.

---

## Credits

SeriesEmu is originally based on **xcl** by **Ivall**.

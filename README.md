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

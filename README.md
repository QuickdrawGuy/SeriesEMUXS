# SeriesEmu

Experimental Xbox Series (Scarlett / GDK) runtime and GPU translation layer for Windows, written in Rust.

`SeriesEmu` provides an independent Rust implementation of console system services alongside a Direct3D 12 graphics backend. It translates title shader containers into host DXIL and maps the GPU command stream directly to D3D12, with optional support for DLSS/FSR upscaling and frame generation.

> **Note:** This repository contains source code only. It does not include or distribute game files, firmware, system libraries, or encryption keys.

---

## Showcase
<img width="800" height="500" alt="Screenshot 2026-12-12 224732" src="https://github.com/user-attachments/assets/836c758b-be7b-47f4-9772-3741c7972b26" />


## Architecture & Scope

* **System Runtime:** Independent Rust implementation of core GDK / console OS services.
* **Shader Translation:** Converts console shader containers into host-compatible DXIL.
* **Graphics Backend:** Native D3D12 renderer with optional DLSS and FSR integration.

### Out of Scope

* **No Content Distribution:** Nothing playable ships with this repository.
* **No Circumvention:** Contains no decryption routines, key management, or package-dumping utilities.
* **No Affiliation:** Independent project; not affiliated with or endorsed by Microsoft, NVIDIA, AMD, or any publisher.

---

## Prerequisites

* **OS:** Windows 10 or Windows 11 (`x86_64`)
* **Hardware:** D3D12-capable GPU (hardware ray tracing and DLSS require corresponding GPU support)
* **Toolchain:** Rust `1.88` or newer
* **Software:** Legally obtained game binaries

---

## Build & Usage

### Building from Source

```powershell
./build.ps1
```

The compiled binary is output to `executable/SeriesEmu.exe`.

### Running

Launch a title directly from the command line:

```powershell
./executable/SeriesEmu.exe play <path-to-title-executable>
```

Alternatively, run `SeriesEmu.exe` without arguments to open the launcher interface.

---

## Credits

SeriesEmu is originally based on **xcl** by **Ivall**.

---

## Legal & Contributions

This software is developed strictly for research and interoperability purposes. All compatibility behavior is derived from public documentation and black-box hardware observation.

* **Rights Holders:** If you believe any material in this repository infringes on your rights, please open an issue for prompt review and removal.
* **Contributions:** Pull requests or issues containing copyrighted assets, firmware, encryption keys, package dumps, or links to such material will be rejected immediately.

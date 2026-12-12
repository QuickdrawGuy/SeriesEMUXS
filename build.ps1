# Build SeriesEmu (release) into executable\
$ErrorActionPreference = 'Stop'
$b = "$PSScriptRoot\Build"; $r = "$b\release"; $x = "$PSScriptRoot\executable"

# AVX2 baseline (x86-64-v3); line tables go to the PDB for crash reports.
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3 --remap-path-prefix=$PSScriptRoot=SeriesEmu"
$env:CARGO_PROFILE_RELEASE_DEBUG = 'line-tables-only'
$env:CARGO_PROFILE_RELEASE_STRIP = 'none'
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'

cargo build --manifest-path "$PSScriptRoot\Source\Cargo.toml" --target-dir $b --release --bin SeriesEmu
if ($LASTEXITCODE) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force $x | Out-Null
Copy-Item -Force "$r\SeriesEmu.exe" $x
Copy-Item -Force "$r\SeriesEmu.pdb" $x -ErrorAction SilentlyContinue
if (-not (Test-Path "$x\D3D12")) { Copy-Item -Recurse "$r\D3D12" $x -ErrorAction SilentlyContinue }
Write-Host "[SeriesEmu] Ready -> $x\SeriesEmu.exe" -ForegroundColor Green
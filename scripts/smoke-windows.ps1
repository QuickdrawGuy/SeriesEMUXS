param([Parameter(Mandatory = $true)][string]$Runner)
$ErrorActionPreference = 'Stop'
$Runner = (Resolve-Path $Runner).Path
$root = Split-Path $Runner
$temp = Join-Path $env:TEMP ('SeriesEMUXS-smoke-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $temp | Out-Null
$oldLocal = $env:LOCALAPPDATA
try {
    # Keep CI's smoke test independent of any real SeriesEmu settings or saves.
    $env:LOCALAPPDATA = Join-Path $temp 'local'
    $stdout = Join-Path $temp 'version.txt'
    $stderr = Join-Path $temp 'error.txt'
    $process = Start-Process -FilePath $Runner -ArgumentList '--version' -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    if (-not $process.WaitForExit(60000)) {
        $process.Kill()
        throw 'The adapter did not finish the original SeriesEmu --version command.'
    }
    $process.Refresh()
    if ($process.ExitCode -ne 0) { throw "SeriesEmu --version failed: $(Get-Content $stderr -Raw)" }
    $text = Get-Content $stdout -Raw
    if ($text -notmatch 'SeriesEmu 1\.0\.0') { throw "Unexpected original version output: $text" }
    foreach ($file in @(
        'SeriesEmu.exe', 'D3D12/D3D12Core.dll', 'D3D12/d3d12SDKLayers.dll', 'config/SeriesEmu.toml',
        'nvidia-sdk/Streamline/bin/x64/nvngx_dlss.dll',
        'nvidia-sdk/Streamline/bin/x64/nvngx_dlssg.dll',
        'amd-sdk/FidelityFX/bin/amd_fidelityfx_loader_dx12.dll',
        'amd-sdk/FidelityFX/bin/amd_fidelityfx_upscaler_dx12.dll',
        'amd-sdk/FidelityFX/bin/amd_fidelityfx_framegeneration_dx12.dll',
        'amd-sdk/FidelityFX/bin/amd-fidelityfx-license.md'
    )) {
        if (-not (Test-Path -LiteralPath (Join-Path $root $file) -PathType Leaf)) { throw "Missing original companion: $file" }
    }
    Write-Host 'PASS: source-built SeriesEmu --version ran through the adapter; original runtime companions installed.'
} finally {
    $env:LOCALAPPDATA = $oldLocal
    Remove-Item -LiteralPath $temp -Force -Recurse
}

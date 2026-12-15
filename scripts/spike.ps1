# Builds and runs the libvips feasibility spike (spikes/libvips-check) with
# the libvips DLLs from third_party/libvips/windows-x86_64/bin on PATH.
#
# Usage: pwsh scripts/spike.ps1 probe
#        pwsh scripts/spike.ps1 load samples/fh.png

$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
$Vips = if ($env:LIBVIPS_DIR) { $env:LIBVIPS_DIR } else { Join-Path $RepoRoot 'third_party/libvips/windows-x86_64' }
$Bin = Join-Path $Vips 'bin'
if (-not (Test-Path (Join-Path $Bin 'libvips-42.dll'))) {
    throw "libvips not found in $Bin; run scripts/fetch-libvips.ps1 first"
}

$env:PATH = "$Bin;$env:PATH"
# Paths in the arguments are relative to the caller's folder, so resolve
# them before moving into the spike folder (where rust-toolchain.toml
# applies).
# The first argument is the subcommand, never a path.
$Resolved = @(for ($i = 0; $i -lt $args.Count; $i++) {
    $a = $args[$i]
    if ($i -gt 0 -and $a -notlike '-*' -and (Test-Path $a)) { (Resolve-Path $a).ProviderPath } else { $a }
})
Push-Location (Join-Path $RepoRoot 'spikes/libvips-check')
try {
    cargo run --quiet --release -- @Resolved
    $Code = $LASTEXITCODE
}
finally {
    Pop-Location
}
exit $Code

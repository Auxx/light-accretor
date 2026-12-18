# Builds the preview prototype, deploys Qt next to the binary and runs it.
#
#   ./scripts/run.ps1 [-Release] [preview arguments: [<file>] [--profile <name>] [--output <name>] [--store <folder>] [--quit-after <seconds>]]

param(
    [switch]$Release,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$AppArgs
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$repo = Split-Path (Split-Path $root)
. (Join-Path $PSScriptRoot 'dev-env.ps1')

Push-Location $root
try {
    $profileDir = if ($Release) { 'release' } else { 'debug' }
    $cargoArgs = @('build') + $(if ($Release) { @('--release') } else { @() })
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

    $outDir = Join-Path $root "target\$profileDir"
    $exe = Join-Path $outDir 'preview.exe'

    # Deploy the Qt runtime once, and again whenever the exe is newer than the stamp.
    $stamp = Join-Path $outDir '.windeployqt.stamp'
    if (-not (Test-Path $stamp) -or (Get-Item $exe).LastWriteTime -gt (Get-Item $stamp).LastWriteTime) {
        $windeployqt = Join-Path (Split-Path $env:QMAKE) 'windeployqt.exe'
        # cxx-qt links the release Qt libraries even in debug builds.
        & $windeployqt --release --no-translations --qmldir (Join-Path $root 'qml') $exe | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'windeployqt failed' }
        New-Item -ItemType File -Force $stamp | Out-Null
    }

    # libvips' DLLs, which the core links dynamically.
    $env:PATH = "$(Join-Path $repo 'third_party\libvips\windows-x86_64\bin');$env:PATH"
    if (-not $env:RUST_LOG) { $env:RUST_LOG = 'info' }

    & $exe @AppArgs
}
finally {
    Pop-Location
}

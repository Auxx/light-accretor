# Downloads the official libvips Windows build pinned in
# third_party/libvips.toml ([windows-x86_64]), checks its SHA-256 and that
# its versions.json lists the versions in [windows-x86_64.versions], and
# unpacks it into third_party/libvips/windows-x86_64/ (or the folder
# LIBVIPS_DIR names). REQ-REL-002, REQ-REL-004, D-1.2.
#
# Usage (from anywhere): pwsh scripts/fetch-libvips.ps1 [-Force]

param(
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
$PinFile = Join-Path $RepoRoot 'third_party/libvips.toml'
$Dest = if ($env:LIBVIPS_DIR) { $env:LIBVIPS_DIR } else { Join-Path $RepoRoot 'third_party/libvips/windows-x86_64' }
$Marker = Join-Path $Dest '.sha256'

# The flat `key = "value"` lines of one [section] of the pin file.
function Read-PinSection([string]$Section) {
    $values = [ordered]@{}
    $inside = $false
    foreach ($line in Get-Content $PinFile) {
        if ($line -match '^\[(.+)\]\s*$') {
            $inside = $Matches[1] -eq $Section
        }
        elseif ($inside -and $line -match '^\s*([A-Za-z0-9_-]+)\s*=\s*"([^"]*)"') {
            $values[$Matches[1]] = $Matches[2]
        }
    }
    if ($values.Count -eq 0) {
        throw "${PinFile}: [$Section] is missing or empty"
    }
    $values
}

$Pin = Read-PinSection 'windows-x86_64'
$Versions = Read-PinSection 'windows-x86_64.versions'
$Url = $Pin['url']
$Sha256 = $Pin['sha256']
if (-not $Url -or -not $Sha256) {
    throw "${PinFile}: [windows-x86_64] needs url and sha256"
}
$ZipName = Split-Path -Leaf $Url

if ((Test-Path $Marker) -and ((Get-Content $Marker -Raw).Trim() -eq $Sha256) -and -not $Force) {
    Write-Host "libvips $($Versions['vips']) is already in $Dest (use -Force to fetch again)"
    exit 0
}

$Temp = Join-Path ([System.IO.Path]::GetTempPath()) "fetch-libvips-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $Temp | Out-Null
try {
    $Zip = Join-Path $Temp $ZipName
    Write-Host "Downloading $Url"
    # Invoke-WebRequest is slow with its progress bar.
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $Url -OutFile $Zip

    $Actual = (Get-FileHash -Algorithm SHA256 $Zip).Hash.ToLowerInvariant()
    if ($Actual -ne $Sha256) {
        throw "SHA-256 mismatch for ${ZipName}: expected $Sha256, got $Actual"
    }

    $Unpacked = Join-Path $Temp 'unpacked'
    Expand-Archive -Path $Zip -DestinationPath $Unpacked
    # The zip holds a single top-level folder (vips-dev-8.19).
    $Top = @(Get-ChildItem -Path $Unpacked -Directory)
    if ($Top.Count -ne 1) {
        throw "Expected one top-level folder in $ZipName, found $($Top.Count)"
    }

    # The archive must contain the library versions the pin file records
    # (AC-REL-002.3).
    $Json = Get-Content (Join-Path $Top[0].FullName 'versions.json') -Raw | ConvertFrom-Json
    $Wrong = @(foreach ($name in $Versions.Keys) {
        $got = $Json.$name
        if ($got -ne $Versions[$name]) { "$name is $got in versions.json, $($Versions[$name]) in the pin file" }
    })
    if ($Wrong.Count -gt 0) {
        throw "$ZipName doesn't match [windows-x86_64.versions]: $($Wrong -join '; ')"
    }

    # The JPEG XL loader and saver are a module DLL, which must stay next to
    # libvips (D-1.2).
    $Module = "bin/vips-modules-$((($Versions['vips'] -split '\.')[0..1]) -join '.')/vips-jxl.dll"
    if (-not (Test-Path (Join-Path $Top[0].FullName $Module))) {
        throw "$ZipName has no $Module"
    }

    if (Test-Path $Dest) {
        Remove-Item -Recurse -Force $Dest
    }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Dest) | Out-Null
    Move-Item -Path $Top[0].FullName -Destination $Dest
    Set-Content -Path $Marker -Value $Sha256 -NoNewline
    Write-Host "libvips $($Versions['vips']) unpacked into $Dest"
}
finally {
    Remove-Item -Recurse -Force $Temp -ErrorAction SilentlyContinue
}

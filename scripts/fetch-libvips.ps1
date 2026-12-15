# Downloads the official libvips Windows build (x64, "all" variant) and
# unpacks it into third_party/libvips/windows-x86_64/.
#
# Usage (from anywhere): pwsh scripts/fetch-libvips.ps1 [-Force]

param(
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$Version = '8.19.0'
$ZipName = "vips-dev-x64-all-$Version.zip"
$Url = "https://github.com/libvips/build-win64-mxe/releases/download/v$Version/$ZipName"
$Sha256 = '93ec360ed025340fc50772a1cf708713c2b2f0031f79aaa56887073ec9ca49e9'

$RepoRoot = Split-Path -Parent $PSScriptRoot
$Dest = Join-Path $RepoRoot 'third_party/libvips/windows-x86_64'
$Marker = Join-Path $Dest '.version'

if ((Test-Path $Marker) -and ((Get-Content $Marker -Raw).Trim() -eq $Version) -and -not $Force) {
    Write-Host "libvips $Version is already in $Dest (use -Force to fetch again)"
    exit 0
}

$Temp = Join-Path ([System.IO.Path]::GetTempPath()) "fetch-libvips-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $Temp | Out-Null
try {
    $Zip = Join-Path $Temp $ZipName
    Write-Host "Downloading $Url"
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

    if (Test-Path $Dest) {
        Remove-Item -Recurse -Force $Dest
    }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Dest) | Out-Null
    Move-Item -Path $Top[0].FullName -Destination $Dest
    Set-Content -Path $Marker -Value $Version -NoNewline
    Write-Host "libvips $Version unpacked into $Dest"
}
finally {
    Remove-Item -Recurse -Force $Temp -ErrorAction SilentlyContinue
}

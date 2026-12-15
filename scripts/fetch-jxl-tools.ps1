# Downloads the libjxl command-line tools (jxlinfo, djxl, cjxl) for Windows
# x64 and unpacks them into third_party/libjxl/windows-x86_64/. The spike uses
# jxlinfo to check the colour encoding that libvips writes into JPEG XL files.
#
# The version matches the libjxl in the libvips 8.19.0 Windows build.
#
# Usage (from anywhere): pwsh scripts/fetch-jxl-tools.ps1 [-Force]

param(
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$Version = '0.13.0'
$ZipName = 'jxl-x64-windows-static.zip'
$Url = "https://github.com/libjxl/libjxl/releases/download/v$Version/$ZipName"
$Sha256 = 'e394519c05ea9e5b83947f89b40afbf1ea7c631a608406c5de945a4c5bdcdcb7'

$RepoRoot = Split-Path -Parent $PSScriptRoot
$Dest = Join-Path $RepoRoot 'third_party/libjxl/windows-x86_64'
$Marker = Join-Path $Dest '.version'

if ((Test-Path $Marker) -and ((Get-Content $Marker -Raw).Trim() -eq $Version) -and -not $Force) {
    Write-Host "libjxl tools $Version are already in $Dest (use -Force to fetch again)"
    exit 0
}

$Temp = Join-Path ([System.IO.Path]::GetTempPath()) "fetch-jxl-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $Temp | Out-Null
try {
    $Zip = Join-Path $Temp $ZipName
    Write-Host "Downloading $Url"
    Invoke-WebRequest -Uri $Url -OutFile $Zip

    $Actual = (Get-FileHash -Algorithm SHA256 $Zip).Hash.ToLowerInvariant()
    if ($Actual -ne $Sha256) {
        throw "SHA-256 mismatch for ${ZipName}: expected $Sha256, got $Actual"
    }

    if (Test-Path $Dest) {
        Remove-Item -Recurse -Force $Dest
    }
    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    Expand-Archive -Path $Zip -DestinationPath $Dest
    Set-Content -Path $Marker -Value $Version -NoNewline
    Write-Host "libjxl tools $Version unpacked into $Dest"
}
finally {
    Remove-Item -Recurse -Force $Temp -ErrorAction SilentlyContinue
}

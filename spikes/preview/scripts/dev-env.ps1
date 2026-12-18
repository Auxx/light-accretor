# Loads the build environment for the preview prototype into the current
# PowerShell session (as Kinoteka's scripts/dev-env.ps1 does):
# - the x64 C++ toolchain of the newest Visual Studio that has one;
# - QMAKE pointing at the MSVC build of Qt.
#
# Usage: . ./scripts/dev-env.ps1

$ErrorActionPreference = 'Stop'

if (-not $env:PREVIEW_DEV_ENV) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $vs = & $vswhere -products * `
        -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
        -latest -property installationPath
    if (-not $vs) { throw 'No Visual Studio with the x64 C++ build tools found.' }

    $vcvars = Join-Path $vs 'VC\Auxiliary\Build\vcvars64.bat'
    $env:PATH = "$(Split-Path $vswhere);$env:PATH"   # vcvars itself calls vswhere
    # Run vcvars in cmd and copy the resulting environment into this session.
    cmd /c "`"$vcvars`" >nul && set" | ForEach-Object {
        if ($_ -match '^([^=]+)=(.*)$') { Set-Item -Path "env:$($Matches[1])" -Value $Matches[2] }
    }
    $env:PREVIEW_DEV_ENV = '1'
}

if (-not $env:QMAKE) {
    $env:QMAKE = 'C:\Qt\6.12.1\msvc2022_64\bin\qmake.exe'
}
if (-not (Test-Path $env:QMAKE)) { throw "qmake not found at $env:QMAKE" }

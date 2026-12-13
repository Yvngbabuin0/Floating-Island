# Compiles the installer from the release executable. Run it after
# `cargo build --release`. Needs Inno Setup 6, which CI installs if missing.

$ErrorActionPreference = 'Stop'

function Find-Compiler {
    @("$env:LOCALAPPDATA\Programs", ${env:ProgramFiles(x86)}, $env:ProgramFiles) |
        ForEach-Object { Join-Path $_ 'Inno Setup 6\ISCC.exe' } |
        Where-Object { Test-Path $_ } |
        Select-Object -First 1
}

$compiler = Find-Compiler
if (-not $compiler -and $env:CI) {
    choco install innosetup --version 6.7.3 --yes --no-progress
    $compiler = Find-Compiler
}
if (-not $compiler) {
    throw 'Inno Setup 6 is missing. Install it with: winget install JRSoftware.InnoSetup'
}

& $compiler /Qp (Join-Path $PSScriptRoot 'floating-island.iss')
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with code $LASTEXITCODE" }

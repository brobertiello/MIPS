# Build the Windows installer: release binaries, then Inno Setup.
# Usage (from anywhere): powershell -ExecutionPolicy Bypass -File packaging/windows/build-installer.ps1
# Needs Rust and Inno Setup 6 (winget install JRSoftware.InnoSetup). Output: target/installer/.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
Push-Location $root
try {
    $version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
    cargo build --release -p mips-gui -p mips-cli
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    $iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
    if (-not $iscc) {
        $iscc = @(
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
        ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    }
    if (-not $iscc) { throw 'Inno Setup 6 not found: winget install JRSoftware.InnoSetup' }
    & $iscc "/DAppVersion=$version" (Join-Path $PSScriptRoot 'mips-sim.iss')
    if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }
    Get-ChildItem target\installer\*.exe | ForEach-Object { "Built $($_.FullName)" }
} finally {
    Pop-Location
}

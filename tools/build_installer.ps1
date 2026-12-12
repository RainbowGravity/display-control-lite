# Builds the release binaries and the setup in target\installer.
# Needs Inno Setup 6 (winget install JRSoftware.InnoSetup).
# exit codes are checked by hand: Windows PowerShell treats cargo's stderr progress as errors
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    $version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    $iscc = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) { throw 'Inno Setup 6 not found' }
    & $iscc /Q "/DAppVersion=$version" installer\DisplayControlLite.iss
    if ($LASTEXITCODE -ne 0) { throw 'ISCC failed' }
    Get-Item "target\installer\DisplayControlLite-$version-setup.exe"
} finally {
    Pop-Location
}

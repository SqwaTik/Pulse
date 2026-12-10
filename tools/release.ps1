# Build, sign and publish a Pulse release to GitHub.
#   powershell -File tools/release.ps1
# Needs: cargo, gh (logged in), the signing key in %USERPROFILE%\.pulse-release\signing.key
# (never commit it). The version comes from Cargo.toml [workspace.package].
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$key = Join-Path $env:USERPROFILE '.pulse-release\signing.key'
if (-not (Test-Path $key)) { throw "signing key not found: $key" }
$ver = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $root 'target' }
Push-Location $root
try {
    # Low priority, 2 jobs: don't take the machine away from whoever is using it.
    $p = Start-Process cargo -ArgumentList 'build','--release','-p','pulse','-j','2' -NoNewWindow -PassThru -Wait
    if ($p.ExitCode -ne 0) { throw 'build failed' }
    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force $dist | Out-Null
    $exe = Join-Path $dist 'pulse.exe'
    Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'release\pulse.exe') $exe -Force
    & $exe --sign-release $key $exe $ver | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'signing failed' }
    $assets = @($exe, "$exe.sig")
    $core = Join-Path $dist 'pulse-core-windows-x64.zip'
    if (Test-Path $core) { $assets += $core }
    gh release create "v$ver" @assets --title "Pulse v$ver" --generate-notes
} finally { Pop-Location }

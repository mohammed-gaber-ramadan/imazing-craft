param([switch]$ApprovedNetworkHost)
$ErrorActionPreference = 'Stop'
$localTools = Join-Path (Split-Path $PSScriptRoot -Parent) '.build-tools'
if (Test-Path -LiteralPath (Join-Path $localTools 'cargo\bin\rustup.exe')) {
    $env:CARGO_HOME = Join-Path $localTools 'cargo'
    $env:RUSTUP_HOME = Join-Path $localTools 'rustup'
    $env:PATH = "$(Join-Path $env:CARGO_HOME 'bin');$env:PATH"
}
. "$PSScriptRoot\record-step.ps1"
if (-not $ApprovedNetworkHost) { throw 'Use only on an approved network-enabled Windows host with -ApprovedNetworkHost.' }
Push-Location (Split-Path $PSScriptRoot -Parent)
try {
    # Install the pinned Rust MSVC toolchain with rustfmt on the approved host first.
    if (-not (Get-Command rustup -ErrorAction SilentlyContinue)) { throw 'Rust via rustup is required.' }
    $pin = '1.98.1-x86_64-pc-windows-msvc'
    $installed = & rustup toolchain list
    if ($LASTEXITCODE -ne 0 -or -not ($installed -match [regex]::Escape($pin))) { throw "Install pinned $pin on this approved host first." }
    if (-not (Test-Path -LiteralPath Cargo.lock)) {
        & rustup run $pin cargo generate-lockfile
        if ($LASTEXITCODE -ne 0) { throw 'Lockfile resolution failed.' }
    }
    & rustup run $pin cargo fetch --locked --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Dependency download failed.' }
    $config = & rustup run $pin cargo vendor --locked --versioned-dirs --no-delete vendor
    if ($LASTEXITCODE -ne 0) { throw 'Dependency vendoring failed.' }
    [System.IO.File]::WriteAllText((Join-Path (Get-Location) '.cargo\offline.toml'), ($config -join [Environment]::NewLine), (New-Object System.Text.UTF8Encoding $false))
    & rustup run $pin cargo --config .cargo/offline.toml metadata --frozen --format-version 1 --filter-platform x86_64-pc-windows-msvc > docs\resolved-dependencies.json
    if ($LASTEXITCODE -ne 0) { throw 'Offline dependency preflight failed.' }
    (Get-FileHash -LiteralPath Cargo.lock -Algorithm SHA256).Hash | Set-Content -LiteralPath docs\Cargo.lock.sha256 -Encoding ASCII
    Record-Step dependencies passed 'Real Cargo.lock resolved, sources fetched and vendored, offline metadata verified.'
    Write-Host 'Prepared Cargo.lock, vendor/, .cargo/offline.toml and the lock hash. Retain them together with this source.'
} finally { Pop-Location }

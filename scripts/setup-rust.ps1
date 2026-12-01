# Run on a network-enabled Windows x64 host. Installs only under app/.
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path $PSScriptRoot -Parent
$toolsRoot = Join-Path $projectRoot '.build-tools'
$env:CARGO_HOME = Join-Path $toolsRoot 'cargo'
$env:RUSTUP_HOME = Join-Path $toolsRoot 'rustup'
$cargoBin = Join-Path $env:CARGO_HOME 'bin'
$env:PATH = "$cargoBin;$env:PATH"
$channelLine = Get-Content (Join-Path $projectRoot 'rust-toolchain.toml') |
    Where-Object { $_ -match '^channel\s*=' }
if ($channelLine -notmatch '^channel\s*=\s*"([^"]+)"') { throw 'Missing pinned Rust channel.' }
$pin = $Matches[1] + '-x86_64-pc-windows-msvc'
New-Item -ItemType Directory -Path $toolsRoot -Force | Out-Null
$rustup = Join-Path $cargoBin 'rustup.exe'
if (-not (Test-Path -LiteralPath $rustup)) {
    $installer = Join-Path $toolsRoot 'rustup-init.exe'
    $url = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe'
    Invoke-WebRequest -Uri $url -OutFile $installer -UseBasicParsing
    $checksum = (Invoke-WebRequest -Uri ($url + '.sha256') -UseBasicParsing).Content
    $expectedHash = ($checksum.Trim() -split '\s+')[0]
    if ($expectedHash -notmatch '^[a-fA-F0-9]{64}$' -or
        (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash -ne $expectedHash) {
        throw 'Rust installer checksum verification failed; installer was not executed.'
    }
    & $installer -y --no-modify-path --default-toolchain none
    if ($LASTEXITCODE -ne 0) { throw 'Local Rust installer failed.' }
}
& $rustup toolchain install $pin --profile minimal --component rustfmt --component clippy --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw "Could not install pinned toolchain $pin." }
& $rustup run $pin cargo --version
if ($LASTEXITCODE -ne 0) { throw 'Installed Cargo did not run successfully.' }
Write-Host 'Project-local Rust is ready. Run scripts\prepare-online.ps1 -ApprovedNetworkHost, then scripts\build-windows.ps1.'

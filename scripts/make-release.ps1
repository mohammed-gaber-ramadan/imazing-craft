# Build the final release: a Setup program and a portable ZIP in app\dist, with SHA-256
# checksums, then launch-check both. Publishes nothing.
$ErrorActionPreference = 'Stop'
$app = Split-Path $PSScriptRoot -Parent
Push-Location $app
try {
    $version = (Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
    Write-Host "Release $version"
    # cmd's own 2>&1 keeps compiler progress (written to stderr) from stopping PowerShell.
    & cmd /d /c "call `"$app\scripts\build-env.cmd`" >nul 2>&1 && powershell -NoProfile -ExecutionPolicy Bypass -File `"$app\scripts\notices.ps1`" 2>&1" | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Notices could not be generated.' }
    & cmd /d /c "`"$app\build.cmd`" 2>&1" | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Build or tests failed. No release made.' }
    $exe = 'target\x86_64-pc-windows-msvc\release\stillport.exe'

    # Each version gets its own folder, so earlier packages in dist\ are kept as they are.
    $dist = Join-Path $app "dist\$version"
    if (Test-Path -LiteralPath $dist) { Remove-Item -LiteralPath $dist -Recurse -Force }
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $name = "iMazingCraft-$version-portable-win-x64"
    $stage = Join-Path $dist $name
    New-Item -ItemType Directory -Path $stage | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'iMazingCraft.exe')
    Copy-Item -LiteralPath 'LICENSE' -Destination (Join-Path $stage 'LICENSE.txt')
    Copy-Item -LiteralPath 'assets\THIRD-PARTY-NOTICES.txt' -Destination $stage
    foreach ($doc in @('docs\VERIFICATION-1.1.md', 'docs\VERIFICATION-MEDIA-REPAIR.md')) {
        if (Test-Path -LiteralPath $doc) { Copy-Item -LiteralPath $doc -Destination $stage }
    }
    (Get-Content -LiteralPath 'docs\RELEASE-README.txt' -Raw).Replace('@VERSION@', $version) |
        Set-Content -LiteralPath (Join-Path $stage 'README.txt') -Encoding UTF8
    $zip = Join-Path $dist "$name.zip"
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
    $setup = Join-Path $dist "iMazingCraft-$version-Setup-win-x64.exe"
    Copy-Item -LiteralPath $exe -Destination $setup
    Copy-Item -LiteralPath (Join-Path $stage 'README.txt') -Destination (Join-Path $dist 'README.txt')
    Remove-Item -LiteralPath $stage -Recurse -Force

    # Checks: the extracted portable program and a setup run into a scratch folder
    # (no shortcuts or Settings entry) must both start and draw their window.
    $scratch = Join-Path ([IO.Path]::GetTempPath()) "imazingcraft-release-$PID"
    New-Item -ItemType Directory -Path $scratch | Out-Null
    try {
        Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $scratch 'portable')
        $setupRun = Start-Process -FilePath $setup -ArgumentList @('--install-test-dir', ('"' + (Join-Path $scratch 'installed') + '"'), '/S') -PassThru -Wait
        if ($setupRun.ExitCode -ne 0) { throw "Setup check failed (exit $($setupRun.ExitCode))." }
        foreach ($check in @(@{n='portable'; p=(Join-Path $scratch 'portable\iMazingCraft.exe')}, @{n='installed'; p=(Join-Path $scratch 'installed\iMazingCraft.exe')})) {
            $picture = Join-Path $scratch "$($check.n).png"
            $run = Start-Process -FilePath $check.p -ArgumentList @('--screenshot', ('"' + $picture + '"')) -PassThru
            if (-not $run.WaitForExit(60000)) { Stop-Process -Id $run.Id; throw "$($check.n) launch timed out." }
            if ($run.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $picture)) { throw "$($check.n) launch failed." }
            $version_info = (Get-Item -LiteralPath $check.p).VersionInfo.ProductVersion
            if ($version_info -ne $version) { throw "$($check.n) reports version $version_info." }
            Write-Host "$($check.n): starts, draws and reports version $version_info"
        }
        foreach ($f in @('LICENSE.txt', 'THIRD-PARTY-NOTICES.txt')) {
            if (-not (Test-Path -LiteralPath (Join-Path $scratch "installed\$f"))) { throw "Setup did not install $f." }
        }
    } finally {
        Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
    }

    $sums = Get-ChildItem -LiteralPath $dist -File | Where-Object { $_.Extension -in '.zip', '.exe' } | ForEach-Object {
        "{0}  {1}" -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
    }
    $sums | Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS.txt') -Encoding ASCII
    Get-ChildItem -LiteralPath $dist | Select-Object Name, Length | Format-Table -AutoSize | Out-String | Write-Host
    $sums | Write-Host
} finally { Pop-Location }

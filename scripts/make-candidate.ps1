param([switch]$Build)
$ErrorActionPreference='Stop'
$app=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if ($Build) { & (Join-Path $app 'build.cmd'); if ($LASTEXITCODE -ne 0) { throw 'Build failed' } }
$version=(Select-String -LiteralPath (Join-Path $app 'Cargo.toml') -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$exe=Join-Path $app 'target\x86_64-pc-windows-msvc\release\stillport.exe'
if ((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $version) { throw 'Build the current release first.' }
$dist=Join-Path $app 'dist'
$name="iMazingCraft-$version-rc1-portable-win-x64"
$stage=Join-Path $dist $name
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'iMazingCraft.exe') -Force
Copy-Item -LiteralPath (Join-Path $app 'LICENSE') -Destination (Join-Path $stage 'LICENSE.txt') -Force
Copy-Item -LiteralPath (Join-Path $app 'assets\THIRD-PARTY-NOTICES.txt') -Destination $stage -Force
Copy-Item -LiteralPath (Join-Path $app 'docs\VERIFICATION-1.1.md') -Destination $stage -Force
(Get-Content -LiteralPath (Join-Path $app 'docs\RELEASE-README.txt') -Raw).Replace('@VERSION@',$version).Replace("iMazingCraft-$version-Setup","iMazingCraft-$version-rc1-Setup").Replace("iMazingCraft-$version-portable","iMazingCraft-$version-rc1-portable") | Set-Content -LiteralPath (Join-Path $stage 'README.txt') -Encoding UTF8
$zip=Join-Path $dist "$name.zip"
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
$setup=Join-Path $dist "iMazingCraft-$version-rc1-Setup-win-x64.exe"
Copy-Item -LiteralPath $exe -Destination $setup -Force
# Extract the actual ZIP and launch only that copy. No installation or Windows settings changes.
$check=Join-Path $app ("target\candidate-launch-" + [DateTime]::Now.ToString('yyyyMMdd-HHmmss'))
Expand-Archive -LiteralPath $zip -DestinationPath $check
$picture=Join-Path $check 'launch.png'
$run=Start-Process -FilePath (Join-Path $check 'iMazingCraft.exe') -ArgumentList @('--screenshot',('"'+$picture+'"')) -PassThru -WindowStyle Hidden
if (-not $run.WaitForExit(55000)) { Stop-Process -Id $run.Id; throw 'Portable launch timed out.' }
if ($run.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $picture)) { throw 'Portable launch failed.' }
$results=@{version=$version;portable_launch_exit=$run.ExitCode;portable_picture=$picture;published=$false;physical_device_verified=$false;files=@()}
foreach ($f in @($zip,$setup)) {$results.files+=@{name=[IO.Path]::GetFileName($f);sha256=(Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLower();bytes=(Get-Item -LiteralPath $f).Length}}
$results | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $dist "candidate-$version-verification.json") -Encoding UTF8
$results | ConvertTo-Json -Depth 5 | Write-Host

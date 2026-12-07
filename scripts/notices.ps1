# Regenerate assets\THIRD-PARTY-NOTICES.txt from the locked dependencies' own license
# files in the local Cargo cache (never downloads). Identical texts are listed once.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    $raw = & cargo metadata --frozen --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Locked offline dependency metadata failed.' }
    $metadata = ($raw -join [Environment]::NewLine) | ConvertFrom-Json
    $upstream = @{
        'ecolor' = 'egui'; 'eframe' = 'egui'; 'egui' = 'egui'; 'egui-winit' = 'egui'; 'egui_glow' = 'egui'
        'emath' = 'egui'; 'epaint' = 'egui'; 'clipboard-win' = 'clipboard-win'; 'gl_generator' = 'gl-rs'
        'khronos_api' = 'gl-rs'; 'epaint_default_fonts' = 'egui'; 'profiling' = 'profiling'; 'zune-core' = 'zune-image'; 'zune-jpeg' = 'zune-image'
    }
    $texts = [ordered]@{}
    $missing = @()
    foreach ($package in $metadata.packages | Where-Object { $_.source } | Sort-Object name, version) {
        $label = "$($package.name) $($package.version) ($($package.license))"
        $sourceRoot = Split-Path $package.manifest_path -Parent
        $files = @(Get-ChildItem -LiteralPath $sourceRoot -File | Where-Object {
            $_.Name -match '(?i)^(license|licence|copying|notice|copyright|ofl|ufl)'
        })
        if ($package.license_file) {
            $explicit = Join-Path $sourceRoot $package.license_file
            if (Test-Path -LiteralPath $explicit -PathType Leaf) { $files += Get-Item -LiteralPath $explicit }
        }
        $files = @($files | Sort-Object FullName -Unique)
        if (-not $files.Count -and $upstream.Contains($package.name)) {
            # The crate archive has no license file: use the text from its upstream repository,
            # kept in assets\upstream-licenses (SOURCE.txt there says where each came from).
            $files = @(Get-ChildItem -LiteralPath (Join-Path $root "assets\upstream-licenses\$($upstream[$package.name])") -File |
                Where-Object { $_.Name -match '(?i)^licen' } | Sort-Object Name)
            $label = "$label [license text from the upstream repository]"
        }
        # Bundled font licences (OFL, Ubuntu, Hack, emoji) live in a fonts\ subfolder.
        $fontDir = Join-Path $sourceRoot 'fonts'
        if (Test-Path -LiteralPath $fontDir -PathType Container) {
            $files += @(Get-ChildItem -LiteralPath $fontDir -File -Filter '*.txt' | Sort-Object Name)
        }
        if (-not $files.Count) { $missing += $label; continue }
        foreach ($file in $files) {
            $text = ((Get-Content -LiteralPath $file.FullName -Raw -Encoding UTF8) -replace "`r`n", "`n").Trim()
            $key = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([Text.Encoding]::UTF8.GetBytes($text)))
            if (-not $texts.Contains($key)) { $texts[$key] = @{ text = $text; users = New-Object System.Collections.Generic.List[string] } }
            if (-not $texts[$key].users.Contains($label)) { $texts[$key].users.Add($label) }
        }
    }
    $out = New-Object System.Text.StringBuilder
    [void]$out.AppendLine('iMazing Craft - third-party notices')
    [void]$out.AppendLine('iMazing Craft is built with the open-source libraries below. Each license text is followed by the libraries it covers.')
    [void]$out.AppendLine('')
    foreach ($entry in $texts.Values) {
        [void]$out.AppendLine(('=' * 78))
        [void]$out.AppendLine('Used by: ' + ($entry.users -join ', '))
        [void]$out.AppendLine(('-' * 78))
        [void]$out.AppendLine($entry.text)
        [void]$out.AppendLine('')
    }
    if ($missing.Count) {
        [void]$out.AppendLine(('=' * 78))
        [void]$out.AppendLine('Libraries whose package carries no separate license file (license named in their package metadata):')
        foreach ($m in $missing) { [void]$out.AppendLine("  $m") }
    }
    $target = Join-Path $root 'assets\THIRD-PARTY-NOTICES.txt'
    [IO.File]::WriteAllText($target, $out.ToString().Replace("`r`n", "`n"), (New-Object Text.UTF8Encoding($false)))
    Write-Host "Wrote $target with $($texts.Count) distinct texts; $($missing.Count) without a separate file."
} finally { Pop-Location }

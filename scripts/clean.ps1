# Remove development leftovers from app\ (old check logs, one-off scripts, old packages,
# test pictures). Source, build scripts and current documentation are kept.
$ErrorActionPreference = 'Stop'
$app = Split-Path $PSScriptRoot -Parent
$leftovers = @(
    'docs\device-current-20261130-183644', 'docs\device-current-20261130-183704',
    'docs\device-ready-2026-11-30T16-41-03-037Z', 'docs\ALBUM-PREVIEW-EXPORT-FIXES-2026-12-01.md',
    'docs\build-current.log', 'docs\build-status.json', 'docs\Cargo.lock.sha256',
    'docs\CHECK-13.md', 'docs\CHECK-14.md', 'docs\CHECK-15.md', 'docs\COMMENT-REVIEW-2026-12-01.md',
    'docs\comment-review-archives-after.json', 'docs\comment-review-archives-before.json',
    'docs\comment-review-icon-verification.json', 'docs\current-zip-before.sha256',
    'docs\device-current.log', 'docs\execution.jsonl', 'docs\IMPROVEMENTS-2026-11-30.md',
    'docs\IMPROVEMENTS-status.json', 'docs\local-fixture-archives-before.json',
    'docs\LOCAL-FIXTURE-VERIFICATION-2026-12-01.md', 'docs\ready-delivery-packaging.log',
    'docs\ready-final-packaging.log', 'docs\ready-final-verification.json', 'docs\ready-packaging.log',
    'docs\READY-VERIFICATION-2026-11-30.md', 'docs\resume-checker-log.txt',
    'docs\VERIFICATION-earlier.md', 'docs\WINDOWS-HANDOFF.md',
    'scripts\build-candidate.ps1', 'scripts\build-windows.ps1', 'scripts\collect-licenses.ps1',
    'scripts\package-improvements.ps1', 'scripts\package-modern.ps1', 'scripts\record-step.ps1',
    'scripts\review-screens.ps1', 'scripts\verify-device-current.cmd', 'scripts\verify-improvements.ps1',
    'shots', 'checks', 'test-results'
)
foreach ($item in $leftovers) {
    $path = Join-Path $app $item
    if (Test-Path -LiteralPath $path) {
        Remove-Item -LiteralPath $path -Recurse -Force
        Write-Host "Removed $item"
    }
}

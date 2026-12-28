# KaelOS - comprobaciones de un cambio: licencias, catálogo, frontend, clippy y pruebas de la app y del shell.
# Se para en la primera que falla. Uso: scripts\verify.cmd
Set-Location (Split-Path $PSScriptRoot -Parent)

function Step([string]$Cmd) {
    Write-Host "`n>> $Cmd" -ForegroundColor Cyan
    cmd /d /c "$Cmd 2>&1"
    if ($LASTEXITCODE) { Write-Host "FALLO ($LASTEXITCODE): $Cmd" -ForegroundColor Red; exit $LASTEXITCODE }
}

Step 'python scripts/third_party.py --check'
Step 'python scripts/audit_tweaks.py'
Step 'npm run build'   # antes que Rust: la app incrusta `dist`
foreach ($m in 'src-tauri\Cargo.toml', 'crates\kael_shell\Cargo.toml') {
    Step "cargo clippy --all-targets --locked --manifest-path $m -- -D warnings"
    Step "cargo test --locked --manifest-path $m -- --test-threads=1"
}
Write-Host "`nTodo bien." -ForegroundColor Green

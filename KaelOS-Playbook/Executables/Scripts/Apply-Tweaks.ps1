# KaelOS - aplica el perfil de KaelOS con la propia app, como el usuario que va a usar el
# equipo (AME: currentUserElevated). Así cada ajuste queda en %APPDATA%\KaelOS\backups.db
# y se puede revertir uno a uno desde KaelOS Manager o desde C:\KaelOS_Tools.
. "$PSScriptRoot\Common.ps1"
$exe = Join-Path $env:ProgramFiles 'KaelOS\kael_optimizer.exe'
if (-not (Test-Path $exe)) { Write-Fail 'Optimizaciones no aplicadas: falta kael_optimizer.exe'; exit 1 }
$log = Join-Path $env:APPDATA 'KaelOS\optimizer.log'
$before = @(Get-Content $log -ErrorAction SilentlyContinue).Count   # solo cuentan los fallos de esta pasada
$p = Start-Process $exe -ArgumentList '--firstboot' -PassThru
$null = $p.Handle   # sin esto, ExitCode sale vacío en Windows PowerShell 5.1
# Con límite: si algo se cuelga, el Playbook sigue y el motivo queda en optimizer.log.
$code = if ($p.WaitForExit(15 * 60000)) { $p.ExitCode } else { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; 'sin terminar tras 15 min' }
# 0 = aplicado; el detalle paso a paso queda en %APPDATA%\KaelOS\optimizer.log
Write-Log "Optimizaciones (--firstboot): código $code"
if ($code -ne 0) { Write-Fail "Optimizaciones: el perfil terminó con código $code (detalle en $log)" }
Get-Content $log -Encoding UTF8 -ErrorAction SilentlyContinue | Select-Object -Skip $before |
    ForEach-Object { if ($_ -match '--firstboot: Failed (.+)') { Write-Fail "Ajuste no aplicado: $($Matches[1])" } }

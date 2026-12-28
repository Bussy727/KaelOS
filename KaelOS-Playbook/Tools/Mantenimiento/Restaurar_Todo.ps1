# Deshace TODOS los ajustes que KaelOS aplicó con respaldo (backups.db), en orden inverso.
# Cierra antes KaelOS Manager (también de la bandeja).
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Start-Process powershell.exe -Verb RunAs -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`""; return }
if ((Read-Host 'Escribe RESTAURAR para deshacer todos los ajustes de KaelOS') -cne 'RESTAURAR') { return }
Get-Process kael_optimizer -ErrorAction SilentlyContinue | Stop-Process -Force
$code = (Start-Process "$env:ProgramFiles\KaelOS\kael_optimizer.exe" -ArgumentList '--restore-all' -Wait -PassThru).ExitCode
Write-Host $(if ($code -eq 0) { 'Todo restaurado. Reinicia Windows.' } else { "Hubo fallos (código $code): revísalo en Copias de seguridad." })
Read-Host 'Enter para salir'

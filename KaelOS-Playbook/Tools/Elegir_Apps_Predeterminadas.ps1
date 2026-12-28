# KaelOS - ayuda a elegir las apps predeterminadas. Clic derecho > Ejecutar con PowerShell.
# Windows no deja que un programa las cambie por ti: este script mira qué falta y abre
# Configuración en la página de cada app, una tras otra. No cambia nada por su cuenta.
. "$PSScriptRoot\_lib\KaelAsociaciones.ps1"
# MPC-HC admite más de cien formatos: aquí solo los habituales. Los demás, con Abrir con > Siempre.
$mpc = '.mp4', '.mkv', '.avi', '.mov', '.webm', '.mp3', '.flac', '.wav', '.m4a', '.ogg'
function Get-Pending { Get-KaelAssociations | Where-Object { -not $_.Ok -and ($_.App -ne 'MPC-HC' -or $_.Tipo -in $mpc) } }

# Nombre con el que cada app está registrada en Windows; hace falta para abrir su página.
function Get-SettingsUri([string]$App) {
    $match = if ($App -eq 'MPC-HC') { 'MPC-HC*', 'Media Player Classic*' } else { , "$App*" }
    foreach ($h in @{ Hive = 'HKLM'; Query = 'registeredAppMachine' }, @{ Hive = 'HKCU'; Query = 'registeredAppUser' }) {
        $key = Get-Item "$($h.Hive):\SOFTWARE\RegisteredApplications" -ErrorAction SilentlyContinue
        $name = if ($key) { $key.GetValueNames() | Where-Object { $n = $_; $match | Where-Object { $n -like $_ } } | Select-Object -First 1 }
        if ($name) { return "ms-settings:defaultapps?$($h.Query)=$([Uri]::EscapeDataString($name))" }
    }
}

if (-not (Test-Path "$env:ProgramData\KaelOS\DefaultApps.xml")) { Read-Host 'No está la lista de KaelOS (DefaultApps.xml). Enter para salir'; return }
$apps = @(Get-Pending | Group-Object App)
if (-not $apps) { Read-Host 'Los formatos habituales ya abren con las apps de KaelOS. Enter para salir'; return }
Write-Host "`n  Se abrirá Configuración para $($apps.Count) apps. Cambia solo lo que quieras.`n"
foreach ($g in $apps) {
    Write-Host "  $($g.Name)" -ForegroundColor Magenta
    Write-Host "    Pendientes: $($g.Group.Tipo -join '  ')"
    $uri = Get-SettingsUri $g.Name
    if (-not $uri) {
        Write-Host '    No tiene página propia: escribe cada extensión en el cuadro de arriba de Configuración.'
        $uri = 'ms-settings:defaultapps'
    }
    if ((Read-Host '    Enter para abrir, S para saltarla') -eq 's') { continue }
    Start-Process $uri
    $null = Read-Host '    Enter cuando termines'
}
$left = @(Get-Pending)
Write-Host $(if ($left) { "`n  Siguen con otra app: $($left.Tipo -join '  ')" } else { "`n  Listo: los formatos habituales ya abren con las apps de KaelOS." })
Read-Host '  Enter para salir'

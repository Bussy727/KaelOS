# KaelOS - deshace el diseño de Inicio y de la barra de tareas del Playbook (Set-Layout.ps1).
# Quita las directivas de anclajes y devuelve start2.bin si se guardó. Con la sesión del usuario
# que instaló KaelOS; los cambios se ven al cerrar sesión o reiniciar.
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Start-Process powershell.exe -Verb RunAs -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`""; return }
$ErrorActionPreference = 'Stop'

function Remove-Values([string]$path, [string[]]$names) {
    $key = Get-Item -LiteralPath $path -ErrorAction SilentlyContinue
    foreach ($name in $names) {
        if ($key -and $key.GetValueNames() -contains $name) { Remove-ItemProperty -LiteralPath $path -Name $name; $script:removed++ }
    }
}

$removed = 0
try {
    Remove-Values 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Explorer' 'StartLayoutFile', 'LockedStartLayout'
    Remove-Values 'HKLM:\SOFTWARE\Microsoft\PolicyManager\current\device\Start' 'ConfigureStartPins', 'ConfigureStartPins_ProviderSet', 'ConfigureStartPins_WinningProvider'
    Remove-Values 'HKLM:\SOFTWARE\Microsoft\PolicyManager\providers\B5292708-1619-419B-9923-E5D9F3925E71\default\Device\Start' 'ConfigureStartPins', 'ConfigureStartPins_LastWrite'
    $start2 = "$env:LOCALAPPDATA\Packages\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\LocalState\start2.bin"
    if (Test-Path "$start2.kael-orig") { Move-Item "$start2.kael-orig" $start2 -Force; $removed++ }
    Write-Host $(if ($removed) { 'Diseño de Inicio y barra de tareas devuelto a Windows. Reinicia la sesión para verlo.' } else { 'No había nada que deshacer.' })
} catch {
    Write-Host "No se pudo deshacer del todo: $($_.Exception.Message)" -ForegroundColor Red
}
Read-Host 'Enter para salir'

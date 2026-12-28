# Vuelve a activar (o desactiva) el almacenamiento reservado de Windows (~7 GB).
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Start-Process powershell.exe -Verb RunAs -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`""; return }
Dism.exe /Online /Get-ReservedStorageState
$state = @{ '1' = 'Enabled'; '2' = 'Disabled' }[(Read-Host '[1] Activar  [2] Desactivar')]
if ($state) { Dism.exe /Online /Set-ReservedStorageState /State:$state }
Read-Host 'Enter para salir'

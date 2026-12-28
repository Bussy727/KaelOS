# KaelOS Tools - aplica, revierte o consulta UN ajuste del catálogo con KaelOS Manager.
# No escribe nada por su cuenta: la app guarda el valor original en backups.db antes de
# cambiar nada, así que también se puede revertir desde la ventana de la app.
function Invoke-KaelTweak([string]$Id, [string]$Nombre, [string]$Accion, [string]$Script) {
    $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if (-not $admin) {
        # La app exige administrador; relanzarse elevado conserva el código de salida.
        $relaunch = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$Script`"")
        if ($Accion) { $relaunch += @('-Accion', $Accion) }
        Start-Process powershell.exe -Verb RunAs -ArgumentList $relaunch
        return
    }
    if (-not $Accion) {
        Write-Host "`n  $Nombre`n  ($Id)`n"
        Write-Host '  [1] Aplicar   [2] Revertir   [3] Ver estado'
        $Accion = @{ '1' = 'Aplicar'; '2' = 'Revertir'; '3' = 'Estado' }[(Read-Host '  Elige')]
        if (-not $Accion) { return }
    }
    $exe = Join-Path $env:ProgramFiles 'KaelOS\kael_optimizer.exe'
    if (-not (Test-Path $exe)) { Write-Host 'No se encuentra KaelOS Manager.'; Read-Host 'Enter para salir'; return }
    $verb = @{ Aplicar = 'apply'; Revertir = 'revert'; Estado = 'status' }[$Accion]
    $code = (Start-Process $exe -ArgumentList '--tweak', $verb, $Id -Wait -PassThru).ExitCode
    $text = switch ($code) {
        0 { if ($verb -eq 'status') { 'Aplicado por KaelOS (con respaldo).' } else { 'Hecho.' } }
        2 { 'KaelOS Manager está abierto (o en la bandeja): ciérralo y vuelve a intentarlo.' }
        3 { 'Hace falta ejecutar como administrador.' }
        4 { if ($verb -eq 'status') { 'No está aplicado por KaelOS.' } else { 'No aplica en este equipo o está bloqueado (mira el motivo en la app).' } }
        5 { 'Este ajuste no se puede cambiar desde los scripts.' }
        default { "Error (código $code). Detalles en %APPDATA%\KaelOS\optimizer.log" }
    }
    Write-Host "`n  $text`n"
    Read-Host 'Enter para salir'
}

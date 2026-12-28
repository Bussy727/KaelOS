# KaelOS - desinstala Microsoft Edge (el navegador) y sus accesos.
#
# SE CONSERVAN a propósito EdgeWebView, EdgeCore y EdgeUpdate: el runtime WebView2 vive ahí
# y se actualiza con EdgeUpdate. KaelOS Manager (Tauri) y muchos lanzadores de juegos lo
# usan: quitarlo rompería la app de control de KaelOS.
$ErrorActionPreference = 'Continue'
. "$PSScriptRoot\Common.ps1"

$x86 = ${env:ProgramFiles(x86)}
$edgeDir = Join-Path $x86 'Microsoft\Edge'
$edgeId = '{56EB18F8-B008-4CBD-B6D2-8C97FE7E9062}'

# Que Windows Update no lo vuelva a instalar. `DoNotUpdateToEdgeWithChromium` no se escribe aquí: lo
# pone el ajuste `privacy.bloat.reinstall_block` (paso 6), con respaldo del valor original.
foreach ($key in 'HKLM:\SOFTWARE\Microsoft\EdgeUpdate', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate') {
    if (-not (Test-Path $key)) { New-Item -Path $key -Force | Out-Null }
    # Solo el canal estable del navegador; WebView2 ({F3017226-...}) sigue actualizándose.
    Set-ItemProperty -Path $key -Name "Install$edgeId" -Value 0 -Type DWord
}
# El desinstalador oficial se niega fuera de la región EEE salvo con esta marca.
if (-not (Test-Path 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdateDev')) { New-Item -Path 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdateDev' -Force | Out-Null }
Set-ItemProperty -Path 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdateDev' -Name 'AllowUninstall' -Value 1 -Type DWord
# setup.exe comprueba que exista este archivo del Edge antiguo antes de desinstalar.
$legacy = "$env:SystemRoot\SystemApps\Microsoft.MicrosoftEdge_8wekyb3d8bbwe"
New-Item -ItemType Directory -Path $legacy -Force | Out-Null
$stub = Join-Path $legacy 'MicrosoftEdge.exe'
$createdStub = -not (Test-Path $stub)
if ($createdStub) { New-Item -ItemType File -Path $stub -Force | Out-Null }

# También el actualizador y lo que esté instalando: un Windows recién instalado suele estar poniendo Edge
# al día, y si eso termina después de borrarlo, lo repone. El actualizador vuelve a arrancar solo.
Get-Process | Where-Object { $_.Path -like "$edgeDir\*" -or $_.Path -like "$x86\Microsoft\EdgeUpdate\*" } |
    Stop-Process -Force -ErrorAction SilentlyContinue
foreach ($setup in Get-ChildItem "$edgeDir\Application\*\Installer\setup.exe" -ErrorAction SilentlyContinue) {
    $code = Invoke-Waited $setup.FullName @('--uninstall', '--msedge', '--channel=stable', '--system-level', '--force-uninstall', '--verbose-logging') 5
    Write-Log "Edge: setup.exe salió con $code"
}
if ($createdStub) { Remove-Item $stub -Force -ErrorAction SilentlyContinue }

# Si el desinstalador se negó (código 532 conocido), se borra la carpeta del navegador.
if (Test-Path $edgeDir) {
    Remove-Item $edgeDir -Recurse -Force -ErrorAction SilentlyContinue
    Write-Log "Edge: carpeta borrada a mano ($(-not (Test-Path $edgeDir)))"
}
if (-not (Test-Path "$edgeDir\Application\msedge.exe")) {
    # Sin navegador, su entrada de «Aplicaciones instaladas» quedaría huérfana.
    Remove-Item 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Microsoft Edge' -Recurse -Force -ErrorAction SilentlyContinue
    # Y su ficha en EdgeUpdate: con ella lo da por instalado y, al salir otra versión, lo instala entero
    # aunque `Install...` valga 0 (comprobado). La de WebView2 no se toca.
    foreach ($sub in 'Clients', 'ClientState', 'ClientStateMedium') {
        Remove-Item "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\$sub\$edgeId" -Recurse -Force -ErrorAction SilentlyContinue
    }
}
if ((Test-Path "$edgeDir\Application\msedge.exe") -or (Test-Path "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$edgeId")) {
    Write-Fail 'Edge: no se pudo quitar del todo; sigue instalado o puede volver con su próxima actualización.'
}

# Accesos directos en escritorios, menú Inicio y barras de tareas de todos los perfiles.
$links = @("$env:PUBLIC\Desktop\Microsoft Edge.lnk", "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\Microsoft Edge.lnk")
foreach ($user in Get-ChildItem "$env:SystemDrive\Users" -Directory -ErrorAction SilentlyContinue) {
    $links += "$($user.FullName)\Desktop\Microsoft Edge.lnk"
    $links += "$($user.FullName)\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\Microsoft Edge.lnk"
    $links += "$($user.FullName)\AppData\Roaming\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\Microsoft Edge.lnk"
    $links += "$($user.FullName)\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Microsoft Edge.lnk"
}
$links | Where-Object { Test-Path $_ } | Remove-Item -Force -ErrorAction SilentlyContinue

Write-Log "Edge: navegador presente = $(Test-Path "$edgeDir\Application\msedge.exe"); WebView2 presente = $(Test-Path "$x86\Microsoft\EdgeWebView\Application")"

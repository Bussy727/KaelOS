# KaelOS - lo que Windows solo permite cambiar fuera de la app (TrustedInstaller).
# El almacenamiento reservado y las tareas de telemetría se deshacen desde C:\KaelOS_Tools\Mantenimiento.
# El bloqueo de Teams y los fondos de serie, no: LEEME.txt lo dice y explica cómo hacerlo a mano.
. "$PSScriptRoot\Common.ps1"

# Almacenamiento reservado (~7 GB). Falla si hay actualizaciones pendientes: se intenta igual.
$out = Dism.exe /Online /Set-ReservedStorageState /State:Disabled /NoRestart 2>&1
Write-Log "Almacenamiento reservado: código $LASTEXITCODE"

# Windows no reinstala Teams. La clave es de TrustedInstaller: la app (administrador) no puede
# escribirla en un sistema en marcha («Acceso denegado»), este script sí.
reg.exe add 'HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Communications' /v ConfigureChatAutoInstall /t REG_DWORD /d 0 /f | Out-Null
Write-Log "Teams sin reinstalación automática: código $LASTEXITCODE"

# Fondos de serie de Windows (escritorio y bloqueo) por los de KaelOS, para cualquier cuenta
# nueva o si se vuelve al tema de Windows. Son de TrustedInstaller; el original queda al lado.
$branding = Join-Path (Split-Path $PSScriptRoot -Parent) 'Branding'
foreach ($pair in @(
        @("$env:SystemRoot\Web\Wallpaper\Windows\img0.jpg", 'KaelOS_Wallpaper.jpg'),
        @("$env:SystemRoot\Web\Screen\img100.jpg", 'KaelOS_Lock.jpg'))) {
    $target, $source = $pair[0], (Join-Path $branding $pair[1])
    if (-not (Test-Path $target) -or -not (Test-Path $source)) { continue }
    if (-not (Test-Path "$target.kael-orig")) { Copy-Item $target "$target.kael-orig" -Force }
    Copy-Item $source $target -Force
    Write-Log "Fondo de Windows sustituido: $target"
}

# Tareas de telemetría: solo las que existen en esta compilación.
foreach ($task in @(
        '\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser',
        '\Microsoft\Windows\Application Experience\ProgramDataUpdater',
        '\Microsoft\Windows\Autochk\Proxy',
        '\Microsoft\Windows\Customer Experience Improvement Program\Consolidator',
        '\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip',
        '\Microsoft\Windows\DiskDiagnostic\Microsoft-Windows-DiskDiagnosticDataCollector',
        '\Microsoft\Windows\Feedback\Siuf\DmClient',
        '\Microsoft\Windows\Feedback\Siuf\DmClientOnScenarioDownload',
        '\Microsoft\Windows\Windows Error Reporting\QueueReporting')) {
    Get-ScheduledTask -TaskPath "$(Split-Path $task -Parent)\" -TaskName (Split-Path $task -Leaf) -ErrorAction SilentlyContinue |
        Disable-ScheduledTask -ErrorAction SilentlyContinue | Out-Null
}
Write-Log 'Tareas de telemetría desactivadas.'

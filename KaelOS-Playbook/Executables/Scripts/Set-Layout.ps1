# KaelOS - deja Inicio, la barra de tareas y el escritorio solo con lo que instala KaelOS.
# Se ejecuta al final, como el usuario (AME: currentUserElevated). No reinicia explorer.exe (sin
# shell = pantalla negra): todo surte efecto con el reinicio con el que termina el Playbook.
# Se deshace con C:\KaelOS_Tools\Mantenimiento\Restaurar_Barra_e_Inicio.ps1.
$ErrorActionPreference = 'Continue'
. "$PSScriptRoot\Common.ps1"

# Accesos del menú Inicio de las apps (de todos y del usuario), sin los de «Desinstalar».
$links = Get-ChildItem "$env:ProgramData\Microsoft\Windows\Start Menu\Programs", "$env:APPDATA\Microsoft\Windows\Start Menu\Programs" -Filter *.lnk -Recurse -ErrorAction SilentlyContinue |
    Where-Object BaseName -NotMatch '^(Uninstall|Desinstalar)\b|\bUninstall$'
function Find-Link([string]$pattern) { $links | Where-Object BaseName -Like $pattern | Select-Object -First 1 }
# Rutas con variables (%APPDATA%, %ALLUSERSPROFILE%): así las entiende Windows en los dos formatos.
function Portable([string]$path) { $path.Replace($env:APPDATA, '%APPDATA%').Replace($env:ProgramData, '%ALLUSERSPROFILE%') }

$taskbarApps = 'Vivaldi', 'Spotifast*', 'Yapfast*', 'rustyfiles*'
$startApps = $taskbarApps + 'Everything*', 'BCUninstaller*', 'Snapt*', 'KaelOS Manager'
$found = @{}
foreach ($p in $startApps) {
    $l = Find-Link $p
    if ($l) { $found[$p] = Portable $l.FullName } else { Write-Log "Diseño: no hay acceso de Inicio para '$p'." }
}

# --- Barra de tareas: solo las 4 apps (sin Explorador, Tienda ni Edge) -----------------------
# Directiva oficial «diseño de Inicio» (Windows 11 la usa para la barra) con PinListPlacement=Replace.
$pins = foreach ($p in $taskbarApps) { if ($found[$p]) { "        <taskbar:DesktopApp DesktopApplicationLinkPath=`"$($found[$p])`" />" } }
$xml = Join-Path $KaelData 'TaskbarLayout.xml'
@(
    '<?xml version="1.0" encoding="utf-8"?>'
    '<LayoutModificationTemplate xmlns="http://schemas.microsoft.com/Start/2014/LayoutModification" xmlns:defaultlayout="http://schemas.microsoft.com/Start/2014/FullDefaultLayout" xmlns:start="http://schemas.microsoft.com/Start/2014/StartLayout" xmlns:taskbar="http://schemas.microsoft.com/Start/2014/TaskbarLayout" Version="1">'
    '  <CustomTaskbarLayoutCollection PinListPlacement="Replace">'
    '    <defaultlayout:TaskbarLayout>'
    '      <taskbar:TaskbarPinList>'
) + $pins + @(
    '      </taskbar:TaskbarPinList>'
    '    </defaultlayout:TaskbarLayout>'
    '  </CustomTaskbarLayoutCollection>'
    '</LayoutModificationTemplate>'
) | Set-Content $xml -Encoding UTF8
$explorerPolicy = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Explorer'
if (-not (Test-Path $explorerPolicy)) { New-Item -Path $explorerPolicy -Force | Out-Null }
Set-ItemProperty -Path $explorerPolicy -Name StartLayoutFile -Value $xml -Type ExpandString
Set-ItemProperty -Path $explorerPolicy -Name LockedStartLayout -Value 1 -Type DWord
# Anclajes que ya tenía el usuario (los «fantasma»): fuera, para que mande el diseño.
Remove-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband' -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item "$env:APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\*.lnk" -Force -ErrorAction SilentlyContinue
Write-Log "Barra de tareas: $(@($pins).Count) anclajes."

# --- Inicio: solo las apps de KaelOS ---------------------------------------------------------
# ConfigureStartPins (directiva de Windows 11) más el borrado de start2.bin, que es donde Inicio
# guarda sus anclajes: sin él, Inicio reconstruye la lista a partir de la directiva.
# applyOnce: se fijan una vez y el usuario puede cambiarlos (24H2 con KB5062660; antes se ignora y
# Windows los repone en cada inicio de sesión).
$json = '{"applyOnce":true,"pinnedList":[' + (($startApps | Where-Object { $found[$_] } | ForEach-Object {
    '{"desktopAppLink":"' + $found[$_].Replace('\', '\\') + '"}' }) -join ',') + ']}'
$provider = 'B5292708-1619-419B-9923-E5D9F3925E71'
try {
    $current = 'HKLM:\SOFTWARE\Microsoft\PolicyManager\current\device\Start'
    if (-not (Test-Path $current)) { New-Item -Path $current -Force | Out-Null }
    Set-ItemProperty -Path $current -Name ConfigureStartPins -Value $json -Type String
    Set-ItemProperty -Path $current -Name ConfigureStartPins_ProviderSet -Value 1 -Type DWord
    Set-ItemProperty -Path $current -Name ConfigureStartPins_WinningProvider -Value $provider -Type String
    $prov = "HKLM:\SOFTWARE\Microsoft\PolicyManager\providers\$provider\default\Device\Start"
    if (-not (Test-Path $prov)) { New-Item -Path $prov -Force | Out-Null }
    Set-ItemProperty -Path $prov -Name ConfigureStartPins -Value $json -Type String
    Set-ItemProperty -Path $prov -Name ConfigureStartPins_LastWrite -Value 1 -Type DWord
    $start2 = "$env:LOCALAPPDATA\Packages\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\LocalState\start2.bin"
    if (Test-Path $start2) { Move-Item $start2 "$start2.kael-orig" -Force }
    Write-Log "Inicio: $(@($found.Keys).Count) anclajes."
} catch {
    Write-Fail "Inicio: no se pudo fijar la directiva - $($_.Exception.Message)"
}

# --- Escritorio: solo Everything y BCUninstaller ----------------------------------------------
$keep = 'Everything*', 'BCUninstaller*'
$desktops = "$env:PUBLIC\Desktop", [Environment]::GetFolderPath('Desktop')
# Vivaldi deja una orden que Windows ejecuta en el siguiente inicio de sesión de cada usuario (Active Setup) y
# que repone su acceso. Se anota como ya hecha para este usuario, igual que hace Windows al ejecutarla.
# (`do_not_create_desktop_shortcut` de Chromium no sirve: Vivaldi no la respeta.)
$setup = 'SOFTWARE\Microsoft\Active Setup\Installed Components'
foreach ($c in Get-ItemProperty "HKLM:\$setup\*" -ErrorAction SilentlyContinue | Where-Object StubPath -Like '*\Vivaldi\*') {
    $done = "HKCU:\$setup\$($c.PSChildName)"
    if (-not (Test-Path $done)) { New-Item $done -Force -ErrorAction SilentlyContinue | Out-Null }
    Set-ItemProperty $done -Name Version -Value $c.Version -Type String -ErrorAction SilentlyContinue
    if (-not $?) { Write-Fail 'Vivaldi: su acceso directo puede volver al escritorio en el próximo inicio de sesión' }
}
foreach ($desktop in $desktops) {
    Get-ChildItem $desktop -Filter *.lnk -ErrorAction SilentlyContinue |
        Where-Object { $name = $_.BaseName; -not ($keep | Where-Object { $name -like $_ }) } |
        Remove-Item -Force -ErrorAction SilentlyContinue
}
foreach ($p in $keep) {
    $onDesktop = Get-ChildItem $desktops -Filter $p -ErrorAction SilentlyContinue |
        Where-Object Extension -EQ '.lnk'
    $l = Find-Link $p
    if (-not $onDesktop -and $l) { Copy-Item $l.FullName "$env:PUBLIC\Desktop" -Force }
}
$left = @(Get-ChildItem $desktops -Filter *.lnk -ErrorAction SilentlyContinue |
    Where-Object { $name = $_.BaseName; -not ($keep | Where-Object { $name -like $_ }) })
if ($left) { Write-Fail "Escritorio: no se pudieron quitar estos accesos: $($left.FullName -join ', ')" }
else { Write-Log 'Escritorio: solo Everything y BCUninstaller.' }

# --- Avisos: solo si algo falló ----------------------------------------------------------------
$notice = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Avisos de KaelOS.txt'
Remove-Item $notice -Force -ErrorAction SilentlyContinue   # el de otra pasada
if (Test-Path $KaelFailures) {
    @('KaelOS se instaló, pero esto no salió bien:', '') + (Get-Content $KaelFailures -Encoding UTF8) +
        @('', "Registro completo: $(Join-Path $KaelData 'playbook.log')", 'Puedes borrar este archivo.') | Set-Content $notice -Encoding UTF8
}

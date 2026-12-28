# KaelOS - instala KaelOS Manager, C:\KaelOS_Tools, la firma de KaelOS y la marca.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Common.ps1"
$root = Split-Path $PSScriptRoot -Parent   # Executables\

# 1. La app, en Archivos de programa (requisito del inicio con Windows de la app).
$appDir = Join-Path $env:ProgramFiles 'KaelOS'
$exe = Join-Path $appDir 'kael_optimizer.exe'
New-Item -ItemType Directory -Path $appDir -Force | Out-Null
Copy-Item (Join-Path $root 'kael_optimizer.exe') $exe -Force
New-Shortcut "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\KaelOS Manager.lnk" $exe
Write-Log "KaelOS Manager instalado en $exe"
# El shell de KaelOS va junto a la app; lo arranca al iniciar sesión el ajuste `ui.shell.kael_shell`
# del perfil Mega (entrada `Run` de HKCU, con respaldo en backups.db).
Copy-Item (Join-Path $root 'kael_shell.exe') (Join-Path $appDir 'kael_shell.exe') -Force
New-KeyboardShortcut $appDir
if (Test-Path (Join-Path $root 'kaelfetch.exe')) { Copy-Item (Join-Path $root 'kaelfetch.exe') (Join-Path $appDir 'kaelfetch.exe') -Force }

# 2. Firma de KaelOS: la app solo muestra el panel completo dentro de KaelOS.
$sig = 'HKLM:\SOFTWARE\KaelOS'
if (-not (Test-Path $sig)) { New-Item -Path $sig -Force | Out-Null }
Set-ItemProperty -Path $sig -Name Edition -Value 'KaelOS' -Type String
Set-ItemProperty -Path $sig -Name InstalledByIso -Value 1 -Type DWord   # nombre histórico: «instalado como KaelOS»
Set-ItemProperty -Path $sig -Name InstalledBy -Value 'Playbook' -Type String
Set-ItemProperty -Path $sig -Name DefaultProfile -Value 'Mega' -Type String
Set-ItemProperty -Path $sig -Name Version -Value (Get-Item $exe).VersionInfo.ProductVersion -Type String

# 3. C:\KaelOS_Tools: un script por ajuste (aplicar, revertir, estado) más mantenimiento.
$tools = "$env:SystemDrive\KaelOS_Tools"
New-Item -ItemType Directory -Path $tools -Force | Out-Null
Copy-Item (Join-Path $root 'Tools\*') $tools -Recurse -Force
# Los scripts se elevan solos y una carpeta en C:\ hereda permiso de modificación para cualquier
# usuario: sin esto, otro programa podría cambiarlos. SID: SYSTEM, Administradores y Usuarios.
icacls.exe $tools /setowner '*S-1-5-32-544' /T /C /Q | Out-Null
icacls.exe $tools /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-32-545:(OI)(CI)RX' /Q | Out-Null
if ($LASTEXITCODE) { Write-Fail "C:\KaelOS_Tools quedó sin proteger (icacls, código $LASTEXITCODE)" }
icacls.exe "$tools\*" /reset /T /C /Q | Out-Null
# Sin accesos en el escritorio (Set-Layout.ps1 solo deja Everything y BCUninstaller).
New-Shortcut "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\KaelOS Tools.lnk" $tools
Write-Log "Scripts copiados a $tools"

# 4. Fondos 4K e iconos .ico del dock junto a la app. La pantalla de bloqueo
#    y la calidad de importación las pone el ajuste `ui.wallpaper.kaelos_4k` del perfil Mega,
#    con respaldo en backups.db; el fondo del escritorio, la acción de fondo del mismo perfil.
foreach ($dir in 'wallpapers', 'icons') {
    New-Item -ItemType Directory -Path (Join-Path $appDir $dir) -Force | Out-Null
    Copy-Item (Join-Path $root "Branding\$dir\*") (Join-Path $appDir $dir) -Force
}
Write-Log 'Marca de KaelOS aplicada.'

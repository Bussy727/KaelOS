# KaelOS - quita el bloatware para todos los usuarios y lo marca como desaprovisionado
# para que Windows Update no lo vuelva a instalar. Solo nombres exactos de esta tabla.
# Nunca se tocan Store, Xbox Identity/Gaming Services, App Installer (winget), WebView2,
# fotos, calculadora ni el bloc de notas: juegos y anti-cheats los necesitan.
$ErrorActionPreference = 'Continue'
. "$PSScriptRoot\Common.ps1"

$packages = @(
    'MSTeams', 'MicrosoftTeams',                          # Microsoft Teams
    'Microsoft.Copilot', 'Microsoft.Windows.Ai.Copilot.Provider', # Copilot
    'Clipchamp.Clipchamp',                                 # Clipchamp
    'Disney.37853FC22B2CE',                                # Disney+
    'Microsoft.549981C3F5F10',                             # Cortana
    'Microsoft.XboxApp',                                   # Xbox Console Companion
    'microsoft.windowscommunicationsapps',                 # Correo y Calendario
    'Microsoft.OutlookForWindows',                         # Outlook (nuevo)
    'Microsoft.Getstarted',                                # Consejos
    'Microsoft.ZuneVideo', 'Microsoft.ZuneMusic',          # Películas y TV, Reproductor
    'MicrosoftCorporationII.MicrosoftFamily',              # Family Safety
    'Microsoft.Windows.DevHome',                           # Dev Home
    'Microsoft.BingWeather', 'Microsoft.BingNews', 'Microsoft.BingSearch', # Tiempo, Noticias, Bing
    'Microsoft.GetHelp',                                   # Obtener ayuda
    'Microsoft.Microsoft3DViewer',                         # Visor 3D
    'Microsoft.MicrosoftOfficeHub',                        # Office Hub
    'Microsoft.MicrosoftStickyNotes',                      # Sticky Notes
    'Microsoft.Office.OneNote',                            # OneNote
    'Microsoft.People',                                    # Contactos
    'Microsoft.SkypeApp',                                  # Skype
    'Microsoft.Todos',                                     # To Do
    'Microsoft.WindowsAlarms',                             # Alarmas y reloj
    'Microsoft.WindowsFeedbackHub',                        # Centro de opiniones
    'Microsoft.WindowsMaps',                               # Mapas
    'Microsoft.WindowsSoundRecorder',                      # Grabadora de voz
    'Microsoft.YourPhone',                                 # Vincular teléfono
    'Microsoft.ScreenSketch',                              # Recortes (Snipping Tool); lo sustituye Snapt
    'Microsoft.MicrosoftSolitaireCollection',
    'Microsoft.PowerAutomateDesktop',
    'Microsoft.MicrosoftEdge.Stable',                      # Edge como paquete (el resto, en Remove-Edge.ps1)
    'MicrosoftWindows.Client.WebExperience',               # Widgets
    'MicrosoftWindows.CrossDevice',                        # Vínculo móvil en Inicio (proceso de fondo)
    'MicrosoftCorporationII.QuickAssist',                  # Asistencia rápida
    'Microsoft.Edge.GameAssist'                            # Game Assist de Edge (sin Edge no sirve)
)

$deprovisioned = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned'
$provisioned = @(Get-AppxProvisionedPackage -Online -ErrorAction SilentlyContinue)

foreach ($name in $packages) {
    $installed = @(Get-AppxPackage -AllUsers -Name $name -ErrorAction SilentlyContinue)
    foreach ($pkg in $installed) {
        # Marca primero: si Windows Update corre a la vez, no lo reinstala.
        if (-not (Test-Path "$deprovisioned\$($pkg.PackageFamilyName)")) { New-Item -Path "$deprovisioned\$($pkg.PackageFamilyName)" -Force -ErrorAction SilentlyContinue | Out-Null }
        Remove-AppxPackage -Package $pkg.PackageFullName -AllUsers -ErrorAction SilentlyContinue
    }
    foreach ($p in $provisioned | Where-Object DisplayName -EQ $name) {
        Remove-AppxProvisionedPackage -Online -PackageName $p.PackageName -AllUsers -ErrorAction SilentlyContinue | Out-Null
    }
    $left = @(Get-AppxPackage -AllUsers -Name $name -ErrorAction SilentlyContinue).Count
    Write-Log "Bloat $name : $($installed.Count) instalados, quedan $left"
}

# OneDrive (no es un paquete Appx).
taskkill.exe /f /im OneDrive.exe 2>$null | Out-Null
foreach ($setup in "$env:SystemRoot\System32\OneDriveSetup.exe", "$env:SystemRoot\SysWOW64\OneDriveSetup.exe") {
    if (Test-Path $setup) { Write-Log "OneDrive: $(Split-Path $setup -Leaf) salió con $(Invoke-Waited $setup '/uninstall' 5)" }
}
Write-Log 'Bloatware: terminado.'

# KaelOS - instala las aplicaciones de KaelOS para el usuario actual (AME: currentUserElevated).
#
# Solo tablas cerradas: identificadores exactos de winget (winget comprueba el SHA-256
# de su manifiesto) y releases de GitHub con versión y SHA-256 FIJOS, comprobados a mano.
# Un archivo con otro hash no se ejecuta. Para actualizar una versión: cambiar
# Url y Sha256 juntos (los sacas del archivo de sumas de la release o con Get-FileHash).
$ErrorActionPreference = 'Continue'
# La barra de progreso de Invoke-WebRequest (PowerShell 5.1) hace las descargas muchísimo más lentas.
$ProgressPreference = 'SilentlyContinue'
. "$PSScriptRoot\Common.ps1"

$winget = @(
    # Runtime de WebView2 (Evergreen): KaelOS Manager no abre sin él. Si ya está, winget lo da por bueno.
    @{ Id = 'Microsoft.EdgeWebView2Runtime'; Args = @('--scope', 'machine') }
    @{ Id = 'Vivaldi.Vivaldi'; Args = @('--scope', 'machine') }
    @{ Id = 'voidtools.Everything' }
    @{ Id = 'Klocman.BulkCrapUninstaller' }
    @{ Id = 'abbodi1406.vcredist' }                       # Visual C++ 2005-2022 AIO
    @{ Id = 'Microsoft.DotNet.DesktopRuntime.8' }
    @{ Id = 'Microsoft.DotNet.DesktopRuntime.9' }
    @{ Id = 'Microsoft.DirectX' }
    # Pack base de utilidades nativas (C/C++, sin procesos en reposo ni controladores):
    @{ Id = '7zip.7zip' }                                 # archivos comprimidos
    @{ Id = 'SumatraPDF.SumatraPDF' }                     # PDF (antes lo abría Vivaldi)
    @{ Id = 'sylikc.JPEGView' }                           # imágenes (en lugar de Fotos)
    @{ Id = 'Rizonesoft.Notepad3' }                       # texto (en lugar del Bloc de notas)
    @{ Id = 'clsid2.mpc-hc' }                             # vídeo y audio (el Reproductor se quita)
)

$github = @(
    @{ Name = 'Spotifast'   # https://spotifast.rocks/ · github.com/crmne/spotifast (sustituto ligero de Spotify)
       Url = 'https://github.com/crmne/spotifast/releases/download/v0.18.0/spotifast-v0.18.0-x86_64-pc-windows-msvc.msi'
       Sha256 = 'a1731c6378de74914f00cf92ab3db011a88487ef419adda2c4f8571e1227fd29'; Args = @('/qn', '/norestart') }
    @{ Name = 'Yapfast'     # https://yapfast.com/ · github.com/yapfast/yapfast (sustituto ligero de Discord, Inno Setup)
       Url = 'https://github.com/yapfast/yapfast/releases/download/v0.5.1/Yapfast-0.5.1-windows-x64-setup.exe'
       Sha256 = '40e70bffd1e6ec5121e09da69c42964c7761ef9e2c0b987fd5d2167dd588b92a'; Args = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') }
    @{ Name = 'rustyfiles'  # https://rustyfiles.com/ · github.com/gelenmedya/rustyfiles (Velopack, por usuario)
       Url = 'https://github.com/gelenmedya/rustyfiles/releases/download/v1.2.2/rustyfiles-win-Setup.exe'
       Sha256 = '5d12f9819dbb656915d5dcd049e8496f92ff52c086ec0248dea7a66b075c5d22'; Args = @('--silent') }
    @{ Name = 'Snapt'       # github.com/vkardin/snapt (capturas; sustituye a Recortes; instalador NSIS)
       Url = 'https://github.com/vkardin/snapt/releases/download/v3.0.2/snapt_3.0.2_x64-setup.exe'
       Sha256 = '87ebc93b21b1ab8fa59cd588c87532622ba68e2aae79c5e4e36f4c3d4ef0b2a7'; Args = @('/S') }
)

# Sin red, winget falla con códigos opacos: se espera hasta 5 min.
for ($i = 0; $i -lt 60 -and -not (Resolve-DnsName github.com -ErrorAction SilentlyContinue); $i++) { Start-Sleep 5 }

# --- winget ---------------------------------------------------------------------------------
# 0 = instalada; 0x8A150061 = ya estaba; 0x8A15002B = sin versión más nueva.
$okCodes = 0, -1978335135, -1978335189, -1978334967   # la última: instalada, falta reiniciar
$common = '--exact', '--source', 'winget', '--silent', '--accept-package-agreements', '--accept-source-agreements', '--disable-interactivity'
foreach ($app in $winget) {
    $wingetArgs = @('install', '--id', $app.Id) + $common
    if ($app.Args) { $wingetArgs += $app.Args }
    $code = Invoke-Waited winget $wingetArgs
    if ($okCodes -contains $code) { Write-Log "winget $($app.Id): OK" } else { Write-Fail "$($app.Id) no se instaló (winget, código $code)" }
}

# --- GitHub (versión y hash fijos) ------------------------------------------------------------
# Carpeta propia de esta ejecución: un instalador de una pasada anterior que siga abierto
# bloqueaba el archivo («está siendo utilizado en otro proceso», rustyfiles en la VM).
$tmp = Join-Path $env:TEMP "KaelOS-apps-$PID"
New-Item -ItemType Directory -Path $tmp -Force | Out-Null
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
foreach ($app in $github) {
    $file = Join-Path $tmp ([IO.Path]::GetFileName($app.Url))
    try {
        Write-Log "$($app.Name): descargando"
        Invoke-WebRequest -Uri $app.Url -OutFile $file -UseBasicParsing -TimeoutSec 300 -ErrorAction Stop
        Write-Log "$($app.Name): instalando"
        $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
        if ($hash -ne $app.Sha256) { throw "SHA-256 distinto ($hash): no se ejecuta" }
        $code = if ($file.EndsWith('.msi')) {
            # Registro detallado de Windows Installer, para saber dónde se para si vuelve a pasar.
            $msiLog = Join-Path $KaelData "$($app.Name)-msi.log"
            Invoke-Waited msiexec.exe (@('/i', "`"$file`"") + $app.Args + @('/l*v', "`"$msiLog`"")) 10
        } else {
            Invoke-Waited $file $app.Args 10
        }
        if ($code -notin 0, 1641, 3010) { throw "el instalador devolvió: $code" }   # 1641/3010: instalada, falta reiniciar
        Write-Log "$($app.Name): código $code"
    } catch {
        Write-Fail "$($app.Name) no se instaló: $($_.Exception.Message)"
    } finally {
        Remove-Item $file -Force -ErrorAction SilentlyContinue
    }
}

# --- Configuración ---------------------------------------------------------------------------
# Apps predeterminadas. Windows protege la elección del usuario (UserChoice va firmado) y la directiva
# de asociaciones solo se procesa en equipos unidos a un dominio, así que aquí solo se preparan:
# cada app queda en «Abrir con» y la lista, en DefaultApps.xml. Las confirma el usuario con
# C:\KaelOS_Tools\Elegir_Apps_Predeterminadas.ps1.
# Cada app aporta solo lo que ella misma declara en «Capabilities» (nada inventado),
# filtrado por `Only` donde hace falta. Gana la primera de la lista: Vivaldi solo se queda el PDF si
# SumatraPDF no se instaló, y Notepad3 nunca recibe .bat, .cmd, .ps1 ni .reg (abrirlos cambiaría
# de «ejecutar» a «editar»). Fotos y el Bloc de notas siguen instalados, solo dejan de ser los de serie.
$psProps = 'PSPath', 'PSParentPath', 'PSChildName', 'PSDrive', 'PSProvider'
function Get-Values([string]$path) {
    $item = Get-ItemProperty $path -ErrorAction SilentlyContinue
    if ($item) { $item.PSObject.Properties | Where-Object { $_.Name -notin $psProps -and $_.Value } }
}
$defaults = @(
    @{ App = 'SumatraPDF'; Match = 'SumatraPDF*'; Only = '.pdf', '.epub', '.mobi', '.cbz', '.cbr', '.djvu', '.xps', '.oxps' }
    @{ App = 'Vivaldi'; Match = 'Vivaldi*'; Only = 'http', 'https', '.htm', '.html', '.pdf' }
    @{ App = 'JPEGView'; Match = 'JPEGView*'; Only = '.jpg', '.jpeg', '.jfif', '.png', '.bmp', '.gif', '.webp', '.tif', '.tiff', '.jxl', '.heic', '.avif', '.tga'
       ProgId = 'JPEGView.Document'; Exe = 'JPEGView.exe' }
    @{ App = 'Notepad3'; Match = 'Notepad3*'; Only = '.txt', '.log', '.ini', '.cfg', '.conf', '.json', '.xml', '.md', '.csv', '.yml', '.yaml', '.toml'
       ProgId = 'Applications\Notepad3.exe' }
    @{ App = 'MPC-HC'; Match = 'MPC-HC*', 'Media Player Classic*' }
    @{ App = 'Spotifast'; Match = 'Spotifast*' }
    @{ App = 'Yapfast'; Match = 'Yapfast*' }
    @{ App = 'rustyfiles'; Match = 'rustyfiles*' }
)
# El instalador silencioso de MPC-HC no registra formatos: lo hace la propia app con sus
# parámetros de línea de órdenes, que crean sus ProgIDs y sus «Capabilities».
$mpc = "$env:ProgramFiles\MPC-HC\mpc-hc64.exe"
if (Test-Path $mpc) { Write-Log ("MPC-HC registrar formatos: " + (Invoke-Waited $mpc @('/regvid', '/regaud') 1)) }

$assoc = [ordered]@{}
foreach ($d in $defaults) {
    foreach ($hive in 'HKLM', 'HKCU') {
        $regs = Get-Values "${hive}:\SOFTWARE\RegisteredApplications" | Where-Object { $n = $_.Name; $d.Match | Where-Object { $n -like $_ } }
        foreach ($reg in $regs) {
            foreach ($kind in 'URLAssociations', 'FileAssociations') {
                foreach ($a in Get-Values "${hive}:\$($reg.Value)\$kind") {
                    if ($d.Only -and $a.Name -notin $d.Only) { continue }
                    if (-not $assoc.Contains($a.Name)) { $assoc[$a.Name] = $a.Value, $d.App }
                }
            }
        }
    }
    # Apps que no declaran «Capabilities» completas (JPEGView solo declara .jpg; Notepad3, nada):
    # su ProgId propio, solo si existe, y solo para los tipos que la app dice admitir (SupportedTypes).
    if ($d.ProgId -and (Test-Path -LiteralPath "Registry::HKEY_CLASSES_ROOT\$($d.ProgId)")) {
        $st = if ($d.Exe) { Get-ItemProperty -LiteralPath "Registry::HKEY_CLASSES_ROOT\Applications\$($d.Exe)\SupportedTypes" -ErrorAction SilentlyContinue }
        $supported = if ($st) { @($st.PSObject.Properties.Name | Where-Object { $_ -notin $psProps }) } else { @() }
        foreach ($ext in $d.Only) {
            if (($d.Exe -and $ext -notin $supported) -or $assoc.Contains($ext)) { continue }
            $assoc[$ext] = $d.ProgId, $d.App
        }
    }
}
# Cada ProgId elegido se registra en «Abrir con» de su tipo; uno que no exista se descarta.
foreach ($ext in @($assoc.Keys | Where-Object { $_ -like '.*' })) {
    $progId = $assoc[$ext][0]
    # SumatraPDF declara «SumatraPDF» en «Capabilities», pero los ProgId que crea son «SumatraPDF.pdf», etc.
    if (-not (Test-Path -LiteralPath "Registry::HKEY_CLASSES_ROOT\$progId") -and (Test-Path -LiteralPath "Registry::HKEY_CLASSES_ROOT\$progId$ext")) {
        $progId += $ext
        $assoc[$ext] = $progId, $assoc[$ext][1]
    }
    if (-not (Test-Path -LiteralPath "Registry::HKEY_CLASSES_ROOT\$progId")) {
        Write-Log "Apps predeterminadas: $ext descartado, no existe $progId"
        $assoc.Remove($ext); continue
    }
    $key, $name = if ($progId -like 'Applications\*') { "HKLM:\SOFTWARE\Classes\$progId\SupportedTypes", $ext }
                  else { "HKLM:\SOFTWARE\Classes\$ext\OpenWithProgids", $progId }
    if (-not (Test-Path $key)) { New-Item -Path $key -Force | Out-Null }   # solo si no existe: -Force vaciaría una clave existente
    Set-ItemProperty -Path $key -Name $name -Value ''
}
if ($assoc.Count) {
    $xml = Join-Path $KaelData 'DefaultApps.xml'
    $lines = foreach ($id in $assoc.Keys) { "  <Association Identifier=`"$id`" ProgId=`"$($assoc[$id][0])`" ApplicationName=`"$($assoc[$id][1])`" />" }
    @('<?xml version="1.0" encoding="UTF-8"?>', '<DefaultAssociations>') + $lines + '</DefaultAssociations>' | Set-Content $xml -Encoding UTF8
    Dism.exe /Online /Import-DefaultAppAssociations:"$xml" | Out-Null   # solo cuentas creadas después
    Write-Log ('Apps predeterminadas propuestas: ' + (($assoc.Keys | ForEach-Object { "$_=$($assoc[$_][1])" }) -join ', '))
} else {
    Write-Fail 'Apps predeterminadas: ninguna app declaró asociaciones (¿falta Vivaldi?).'
}
# rustyfiles como gestor de archivos: lo activa su propio ajuste (Ajustes › Avanzado › «Set as
# default file manager»), que se deshace solo al desinstalarla. No se imitan sus claves sin
# conocerlas: un fallo ahí dejaría el equipo sin poder abrir carpetas.

# Everything arranca con Windows en la bandeja (búsqueda de archivos; el indexador de Windows sigue activo).
$everything = Get-ChildItem "$env:ProgramFiles\Everything\Everything.exe", "${env:ProgramFiles(x86)}\Everything\Everything.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
if ($everything) {
    # Sin lanzarlo ahora: un proceso residente abierto desde aquí deja a AME Wizard esperando.
    # Arranca solo tras el reinicio con el que termina el Playbook.
    $null = Invoke-Waited $everything.FullName @('-install-run-on-system-startup') 2
    Write-Log 'Everything: inicio con Windows activado.'
}

# Snapt arranca con la sesión, listo para su atajo de captura.
$snapt = Get-ChildItem "$env:LOCALAPPDATA\snapt\snapt.exe", "$env:LOCALAPPDATA\Programs\snapt\snapt.exe", "$env:ProgramFiles\snapt\snapt.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
if ($snapt) {
    New-Shortcut "$([Environment]::GetFolderPath('Startup'))\Snapt.lnk" $snapt.FullName
    Write-Log 'Snapt: inicio con la sesión activado.'
} else {
    Write-Log 'Snapt: ejecutable no encontrado; no se añade al inicio.'
}
Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue

# Lo que algún instalador haya abierto al terminar se cierra: si queda vivo, AME Wizard puede
# seguir esperando a este script. Vuelven a abrirse tras el reinicio final.
# shortcut: nombres de proceso deducidos de cada app; si alguno cambia, revisar playbook.log.
Get-Process -Name 'rustyfiles*', 'Yapfast*', 'spotifast*', 'snapt*', 'Everything*', 'vivaldi*', 'BCUninstaller*', 'SumatraPDF*', 'JPEGView*', 'Notepad3*', 'mpc-hc*', '7zFM*' -ErrorAction SilentlyContinue |
    Stop-Process -Force -ErrorAction SilentlyContinue

# WebView2 operativo: lo mismo que mira su cargador (versión registrada y ejecutable en disco).
$wvKey = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
$pv = (Get-ItemProperty $wvKey -ErrorAction SilentlyContinue).pv
$wvExe = "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application\$pv\msedgewebview2.exe"
if ($pv -and $pv -ne '0.0.0.0' -and (Test-Path $wvExe)) {
    Write-Log "WebView2: operativo ($pv)."
} else {
    Write-Fail "WebView2: NO operativo (pv=$pv). KaelOS Manager no abrirá: winget install Microsoft.EdgeWebView2Runtime"
}
Write-Log 'Aplicaciones: terminado.'

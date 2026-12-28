# KaelOS - utilidades comunes de los scripts del Playbook.
$KaelData = Join-Path $env:ProgramData 'KaelOS'
New-Item -ItemType Directory -Path $KaelData -Force -ErrorAction SilentlyContinue | Out-Null

# Registro de la instalación: C:\ProgramData\KaelOS\playbook.log
function Write-Log([string]$text) {
    $line = '{0:yyyy-MM-dd HH:mm:ss}  {1}' -f (Get-Date), $text
    Write-Host $line
    Add-Content -Path (Join-Path $KaelData 'playbook.log') -Value $line -Encoding UTF8 -ErrorAction SilentlyContinue
}

# Lleva el teclado a la barra (para manejar el shell sin ratón o con Narrador). La tecla rápida la escucha
# el Explorador: el shell no registra ningún atajo.
function New-KeyboardShortcut([string]$appDir) {
    New-Shortcut "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\Barra de KaelOS.lnk" `
        (Join-Path $appDir 'kael_shell.exe') '--teclado' 'CTRL+ALT+K' (Join-Path $appDir 'kael_optimizer.exe')
}

# Fallos que el usuario debe conocer: Set-Layout.ps1 (último paso) los deja en el escritorio.
$KaelFailures = Join-Path $KaelData 'fallos.txt'
function Write-Fail([string]$text) {
    Write-Log "FALLO: $text"
    Add-Content -Path $KaelFailures -Value "- $text" -Encoding UTF8 -ErrorAction SilentlyContinue
}

# Espera solo al proceso lanzado, con límite. `Start-Process -Wait` espera también a todo lo que
# abra el instalador (Velopack abre rustyfiles al terminar), y el Playbook se quedaba parado.
function Invoke-Waited([string]$file, [string[]]$arguments, [int]$minutes = 20) {
    $p = Start-Process $file -ArgumentList $arguments -WindowStyle Hidden -PassThru
    $null = $p.Handle   # sin esto, ExitCode sale vacío en Windows PowerShell 5.1
    if ($p.WaitForExit($minutes * 60000)) { return $p.ExitCode }
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    return "sin terminar tras $minutes min"
}

function New-Shortcut([string]$path, [string]$target, [string]$arguments = '', [string]$hotkey = '', [string]$icon = '') {
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($path)
    $link.TargetPath = $target
    $link.Arguments = $arguments
    $link.WorkingDirectory = Split-Path $target -Parent
    if ($hotkey) { $link.Hotkey = $hotkey }
    if ($icon) { $link.IconLocation = $icon }
    $link.Save()
}

# KaelOS - empaqueta el Playbook de AME Wizard (.apbx) listo para GitHub Releases.
#
#   .\build-playbook.ps1              compila kael_optimizer.exe y kael_shell.exe (release) y empaqueta
#   .\build-playbook.ps1 -SkipBuild   usa el release ya compilado (falla si el código es más nuevo)
#
# Un .apbx es un archivo comprimido con la contraseña «malte» (la que espera AME Wizard).
# Requiere 7-Zip (winget install 7zip.7zip). Salida: KaelOS-Playbook\dist\KaelOS-<versión>.apbx
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$repo = Split-Path $here -Parent
$exec = Join-Path $here 'Executables'

# Un .apbx con un ejecutable anterior al código publicaría funciones ya retiradas: mejor no empaquetar.
function Assert-Fresh([string]$Exe, [string[]]$Sources) {
    if (-not $SkipBuild) { return }   # recién compilado: manda Cargo
    $built = (Get-Item $Exe).LastWriteTimeUtc
    # Get-ChildItem -Recurse con un archivo suelto buscaría ese nombre en todo el árbol: solo en carpetas.
    $newer = Get-Item $Sources | ForEach-Object { if ($_.PSIsContainer) { Get-ChildItem $_.FullName -Recurse -File } else { $_ } } | Where-Object { $_.LastWriteTimeUtc -gt $built } | Select-Object -First 1
    if ($newer) { throw "$(Split-Path $Exe -Leaf) es anterior a $($newer.FullName): compila sin -SkipBuild." }
}

# Los mensajes de error de las dependencias llevan la ruta de su código, con el nombre de usuario de quien compila.
# shortcut: `trim-paths` de Cargo haría lo mismo sin esta función; usarlo cuando sea estable.
function Invoke-Build([string]$Dir, [scriptblock]$Cmd) {
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$cargo=cargo"
    Push-Location $Dir
    try { & $Cmd; if ($LASTEXITCODE) { throw "«$Cmd» falló ($LASTEXITCODE)" } } finally { Pop-Location; Remove-Item Env:CARGO_ENCODED_RUSTFLAGS }
}

# 1. kael_optimizer.exe (release, requireAdministrator).
if (-not $SkipBuild) {
    # La CLI de Tauri solo acepta CI=true/false; algunos entornos ponen CI=1.
    if ($env:CI -and $env:CI -notin 'true', 'false') { $env:CI = 'true' }
    Invoke-Build $repo { npx tauri build --no-bundle }
}
$exe = Join-Path $repo 'src-tauri\target\release\kael_optimizer.exe'
if (-not (Test-Path $exe)) { throw "No existe ${exe}: compila sin -SkipBuild." }
Assert-Fresh $exe ('src', 'index.html', 'package-lock.json', 'data\tweaks_catalog.json', 'data\playbooks', 'data\branding', 'src-tauri\src', 'src-tauri\build.rs', 'src-tauri\Cargo.toml', 'src-tauri\Cargo.lock', 'src-tauri\tauri.conf.json', 'src-tauri\windows', 'src-tauri\icons' | ForEach-Object { Join-Path $repo $_ })
Copy-Item $exe (Join-Path $exec 'kael_optimizer.exe') -Force

# 1b. kael_shell.exe (barra superior, centro de control y dock; Rust nativo, sin elevar ni WebView2).
$shellDir = Join-Path $repo 'crates\kael_shell'
if (-not $SkipBuild) { Invoke-Build $shellDir { cargo build --release --locked } }
$shell = Join-Path $shellDir 'target\release\kael_shell.exe'
if (-not (Test-Path $shell)) { throw "No existe ${shell}: compila sin -SkipBuild." }
Assert-Fresh $shell ('src', 'Cargo.toml', 'Cargo.lock' | ForEach-Object { Join-Path $shellDir $_ })
Copy-Item $shell (Join-Path $exec 'kael_shell.exe') -Force
# kaelfetch.exe sale de la misma compilación (resumen del equipo para Windows Terminal).
Copy-Item (Join-Path $shellDir 'target\release\kaelfetch.exe') (Join-Path $exec 'kaelfetch.exe') -Force

$latin1 = [Text.Encoding]::GetEncoding(28591)
foreach ($f in Get-ChildItem $exec -Filter *.exe) {
    if ($latin1.GetString([IO.File]::ReadAllBytes($f.FullName)).IndexOf($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$($f.Name) lleva dentro rutas de $env:USERPROFILE." }
}

# 2. Marca.
New-Item -ItemType Directory -Path (Join-Path $exec 'Branding') -Force | Out-Null
foreach ($f in 'KaelOS_Lock.jpg', 'KaelOS_Wallpaper.jpg') { Copy-Item (Join-Path $repo "data\branding\$f") (Join-Path $exec 'Branding') -Force }
New-Item -ItemType Directory -Path (Join-Path $exec 'Branding\wallpapers'), (Join-Path $exec 'Branding\icons') -Force | Out-Null
foreach ($f in 'kaelos_desktop_4k.png', 'kaelos_lockscreen_4k.png') { Copy-Item (Join-Path $repo "data\branding\$f") (Join-Path $exec 'Branding\wallpapers') -Force }
Copy-Item (Join-Path $repo 'data\branding\gallery\*') (Join-Path $exec 'Branding\wallpapers') -Force
Copy-Item (Join-Path $repo 'data\branding\icons\*.ico') (Join-Path $exec 'Branding\icons') -Force

# 3. C:\KaelOS_Tools: lo fijo de Tools\ más un script por ajuste, generado del catálogo.
#    Misma regla que la app (`cli_eligible`): solo Safe/Moderate compatibles con anti-cheat.
$tools = Join-Path $exec 'Tools'
if (Test-Path $tools) { Remove-Item $tools -Recurse -Force }
Copy-Item (Join-Path $here 'Tools') $tools -Recurse
# Las licencias de lo que va dentro de los ejecutables viajan con ellos.
Copy-Item (Join-Path $repo 'LICENSE'), (Join-Path $repo 'THIRD-PARTY-NOTICES.txt') $tools
$groups = @{
    system = '1_Sistema_y_Kernel'; storage = '1_Sistema_y_Kernel'; memory = '1_Sistema_y_Kernel'; cpu_topology = '1_Sistema_y_Kernel'
    input = '2_Latencia_e_Input'; network = '2_Latencia_e_Input'
    power = '3_Energia_y_GPU'; gpu = '3_Energia_y_GPU'
    privacy = '4_Privacidad_y_Servicios'; services = '4_Privacidad_y_Servicios'
    ui = '5_Interfaz'
}
$utf8Bom = New-Object System.Text.UTF8Encoding $true
$catalog = Get-Content (Join-Path $repo 'data\tweaks_catalog.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$count = 0
foreach ($t in $catalog | Where-Object { $_.anticheat_safe -and $_.risk -ne 'advanced' }) {
    # Id y textos vienen del catálogo propio; aun así se limitan a lo que no rompe un literal.
    if ($t.id -notmatch '^[a-z0-9._]{1,64}$') { throw "id no válido: $($t.id)" }
    $folder = Join-Path $tools ($groups[$t.category] | ForEach-Object { if ($_) { $_ } else { '1_Sistema_y_Kernel' } })
    New-Item -ItemType Directory -Path $folder -Force | Out-Null
    $file = ($t.name.Normalize([Text.NormalizationForm]::FormD) -replace '\p{Mn}', '' -replace '[^A-Za-z0-9]+', '_').Trim('_') + '.ps1'
    $name = $t.name -replace "'", "''"
    $lines = @(
        "# $($t.name)"
        "# $($t.description)"
        "# Id: $($t.id) | Riesgo: $($t.risk) | Reinicio: $(if ($t.needs_reboot) { 'sí' } else { 'no' })"
        "param([ValidateSet('Aplicar', 'Revertir', 'Estado')][string]`$Accion)"
        ". `"`$PSScriptRoot\..\_lib\KaelTweak.ps1`""
        "Invoke-KaelTweak -Id '$($t.id)' -Nombre '$name' -Accion `$Accion -Script `$PSCommandPath"
    )
    [IO.File]::WriteAllText((Join-Path $folder $file), ($lines -join "`r`n") + "`r`n", $utf8Bom)
    $count++
}
Write-Host "Tools: $count scripts de ajustes generados."

# 4. Paquete .apbx.
$version = ([xml](Get-Content (Join-Path $here 'playbook.conf') -Raw -Encoding UTF8)).Playbook.Version
$sevenZip = @("$env:ProgramFiles\7-Zip\7z.exe", "${env:ProgramFiles(x86)}\7-Zip\7z.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $sevenZip) { throw '7-Zip no está instalado: winget install 7zip.7zip' }
$dist = Join-Path $here 'dist'
New-Item -ItemType Directory -Path $dist -Force | Out-Null
$apbx = Join-Path $dist "KaelOS-$version.apbx"
Remove-Item $apbx -Force -ErrorAction SilentlyContinue
Push-Location $here
try {
    & $sevenZip a -tzip -mx1 -pmalte -y $apbx 'playbook.conf' 'Configuration' 'Executables' | Out-Null
    if ($LASTEXITCODE) { throw "7-Zip falló ($LASTEXITCODE)" }
} finally { Pop-Location }
$hash = (Get-FileHash $apbx -Algorithm SHA256).Hash.ToLower()
# Con `\n`: `sha256sum -c` no admite `\r\n`.
[IO.File]::WriteAllText((Join-Path $dist 'SHA256SUMS'), "$hash  $(Split-Path $apbx -Leaf)`n")
Write-Host "Listo: $apbx`nSHA-256: $hash"

# KaelOS Playbook

Playbook de [AME Wizard](https://ameliorated.io/) que convierte un Windows 11 recién instalado en
**KaelOS**: sin bloatware ni Edge, con un conjunto de aplicaciones ligeras y todas las
optimizaciones de KaelOS **con respaldo**, revertibles una a una.

No toca TPM, Arranque seguro, VBS/HVCI, Defender ni servicios de anti-cheat. Está diseñado para no
interferir con Riot Vanguard, FACEIT, Easy Anti-Cheat y BattlEye, pero **todavía no se ha validado**
con juegos reales.

## Uso

1. Haz una **instalación limpia** de Windows 11 (23H2, 24H2 o 25H2), conéctate a Internet y termina de
   actualizarlo. Es lo recomendado y el único caso en el que se prueba: en un Windows ya usado,
   `Set-Layout.ps1` borra los accesos directos del escritorio y los anclajes, y no los devuelve.
2. Descarga `KaelOS-<versión>.apbx` de [Releases](../../../releases) y comprueba su hash con `SHA256SUMS`.
3. Abre AME Wizard, arrastra el `.apbx` y sigue los pasos. El equipo se reinicia al terminar.

## Qué hace, en orden

| Módulo (`Configuration/tasks`) | Script (`Executables/Scripts`) | Qué hace |
| --- | --- | --- |
| `1-preparar` | `New-RestorePoint.ps1` | Punto de restauración y cierre de Edge, OneDrive y Teams. |
| `2-bloatware` | `Remove-Bloat.ps1` | Quita ~35 apps de serie para **todos** los usuarios y las marca como desaprovisionadas (Windows Update no las reinstala). Quita OneDrive. |
| `3-edge` | `Remove-Edge.ps1` | Desinstala el navegador Edge, sus accesos y bloquea su reinstalación. **Conserva WebView2** (EdgeWebView, EdgeCore y EdgeUpdate): KaelOS Manager y muchos lanzadores lo necesitan. |
| `4-kaelos` | `Install-KaelOS.ps1` | `C:\Program Files\KaelOS\kael_optimizer.exe` con acceso en el escritorio público, `C:\KaelOS_Tools` y pantalla de bloqueo. |
| `5-aplicaciones` | `Install-Apps.ps1` | Vivaldi (web), Everything (con Windows), BCUninstaller, 7-Zip, SumatraPDF (PDF), JPEGView (imágenes), Notepad3 (texto), MPC-HC (vídeo y audio), VC++ AIO, .NET 8 y 9, DirectX con `winget`; Spotifast, Yapfast, rustyfiles y Snapt desde GitHub con **versión y SHA-256 fijos**. |
| `6-optimizaciones` | `Apply-Tweaks.ps1`, `System-Extras.ps1` | `kael_optimizer.exe --firstboot` aplica el perfil de KaelOS (49 ajustes, tema oscuro, fondo, HUD minimalista) guardando cada valor original en `backups.db`. Después: almacenamiento reservado y tareas de telemetría. |
| `7-finalizar` | `Set-Layout.ps1` | Deja Inicio, la barra de tareas y el escritorio solo con las apps de KaelOS. Lo aplica el reinicio final. |

**Apps predeterminadas:** Windows no deja que un programa las cambie, y la directiva que lo hace solo
funciona en equipos unidos a un dominio. Al terminar, ejecuta
`C:\KaelOS_Tools\Elegir_Apps_Predeterminadas.ps1`: abre Configuración en la página de cada app.

Si algo falla, queda un archivo «Avisos de KaelOS» en el escritorio con lo que faltó.
Registro de la instalación: `C:\ProgramData\KaelOS\playbook.log`. Detalle de cada ajuste:
`%APPDATA%\KaelOS\optimizer.log`.

## Volver atrás

- **Un ajuste:** KaelOS Manager › Optimizaciones (apaga el interruptor) o
  `C:\KaelOS_Tools\<categoría>\<ajuste>.ps1` › Revertir.
- **Todos los ajustes:** `C:\KaelOS_Tools\Mantenimiento\Restaurar_Todo.ps1`.
- **Apps quitadas, Edge, almacenamiento reservado, telemetría:** `C:\KaelOS_Tools\Mantenimiento`.
- **Cifrado automático del dispositivo:** KaelOS Manager › Copias de seguridad.
- **Todo de golpe:** el punto de restauración «KaelOS - antes del Playbook».

## Barra y dock con teclado

`Ctrl+Alt+K` lleva el teclado a la barra (es el acceso «Barra de KaelOS» de Inicio; la combinación se cambia en
sus Propiedades). Narrador lee todo lo que se alcanza así.

| Tecla | Qué hace |
|---|---|
| `Tab`, flechas, `Inicio`, `Fin` | Moverse. En un deslizador, izquierda y derecha cambian el valor |
| `Intro` o `Espacio` | Pulsar |
| `F6` | Pasar de la barra al dock y al revés |
| Tecla de menú o `Mayús+F10` | Menú de la app, en el dock |
| `RePág` y `AvPág` | Cambiar de mes, en el calendario |
| `Esc` | Volver atrás; en la barra o el dock, a la ventana en la que estabas |

Con algo a pantalla completa no hace nada.

## Limitaciones conocidas

- **Anclajes de Inicio:** se aplican una sola vez en Windows 11 24H2 con KB5062660 o posterior. En
  versiones anteriores Windows los repone en cada inicio de sesión; para evitarlo,
  `C:\KaelOS_Tools\Mantenimiento\Restaurar_Barra_e_Inicio.ps1`.
- **Varias pantallas:** la barra superior sale solo en la principal. El dock, también, salvo que actives en
  Windows «Mostrar mi barra de tareas en todas las pantallas»: entonces sale en todas (hasta 8). Aún no se ha
  probado con monitores físicos ni con juegos. Con el teclado se llega solo al dock de la principal.
- **Binarios sin firmar:** SmartScreen o Smart App Control pueden avisar o bloquearlos.

## Compilar

```powershell
winget install 7zip.7zip          # una vez
.\build-playbook.ps1              # compila kael_optimizer.exe y genera dist\KaelOS-<versión>.apbx
.\build-playbook.ps1 -SkipBuild   # reutiliza el release ya compilado
```

El `.apbx` es un ZIP con contraseña `malte` (la que espera AME Wizard). `build-playbook.ps1`
genera `Executables\Tools` (un script por ajuste, a partir de `data/tweaks_catalog.json`),
copia el ejecutable y la marca, y escribe `SHA256SUMS` junto al paquete. Al subir una etiqueta
`vX.Y.Z`, GitHub Actions hace lo mismo y deja el resultado en un borrador de release.

### Actualizar una app de GitHub

Las direcciones y hashes de `Install-Apps.ps1` son fijos a propósito: un instalador con otro hash
no se ejecuta. Para subir de versión, cambia `Url` y `Sha256` juntos (el hash sale del archivo de
sumas de la release o de `Get-FileHash`).

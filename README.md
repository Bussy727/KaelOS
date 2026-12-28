# KaelOS

Un Windows 11 más limpio para jugar y para el día a día, en el que cada ajuste se puede deshacer.

![El escritorio de KaelOS, con la barra arriba, el dock abajo y KaelOS Manager abierto](docs/escritorio.webp)

**[Guía de instalación paso a paso](https://bussy727.github.io/KaelOS/)**

https://github.com/user-attachments/assets/1f12ea66-6abc-4fef-b2f6-9336ac8fef75

KaelOS no es una imagen de Windows: es un **Playbook** que se aplica con
[AME Wizard](https://ameliorated.io/) sobre un Windows 11 recién instalado. Trae dos programas
propios, escritos en Rust:

- **KaelOS Manager:** centro de control con 61 ajustes reversibles, limpieza, Game Booster, prueba de
  rendimiento, galería de fondos y copias de seguridad.
- **kael_shell:** barra superior, centro de control, calendario y dock, también con teclado (`Ctrl+Alt+K`) y con
  Narrador. No inyecta nada en Windows.

![Pantalla de inicio de KaelOS Manager](docs/manager.webp)

> [!WARNING]
> **Léelo antes de instalar**
> - **Instálalo en un Windows 11 recién instalado.** Es lo recomendado y el único caso en el que se prueba.
>   En un Windows que ya usas también borra los accesos directos del escritorio, vacía los anclajes de Inicio
>   y de la barra de tareas y quita aplicaciones que quizá utilices. Haz antes una copia de tus archivos.
> - **Quita aplicaciones que no vuelven solas**, entre ellas Microsoft Edge, OneDrive y Cámara. La lista
>   completa está en la [guía](https://bussy727.github.io/KaelOS/#cambios).
> - Los ejecutables **no están firmados**: SmartScreen puede avisar y Smart App Control, bloquearlos.
> - Está diseñado para no interferir con Vanguard, FACEIT, Easy Anti-Cheat y BattlEye, pero **todavía no
>   se ha probado con ellos**. No hay garantía de compatibilidad.
> - No se promete ninguna mejora de FPS. La prueba de rendimiento sirve para medir tu propio equipo.

## Instalar

Admite Windows 11 23H2 o posterior (compilaciones 22631, 26100, 26200 y 26300), con Internet.

1. Haz una [instalación limpia de Windows 11](https://www.microsoft.com/software-download/windows11) y
   termina de actualizarlo: AME Wizard no empieza con actualizaciones pendientes.
2. Descarga `KaelOS-<versión>.apbx` y `SHA256SUMS` de [Releases](../../releases).
3. Comprueba el archivo: suéltalo en la [guía](https://bussy727.github.io/KaelOS/#instalar) o mira que su hash
   coincide con el de `SHA256SUMS`:

   ```powershell
   Get-FileHash .\KaelOS-1.2.0.apbx -Algorithm SHA256
   ```

4. Abre AME Wizard, arrastra el `.apbx` y sigue los pasos. El equipo se reinicia al terminar.

Si algo falla durante la instalación, aparece un archivo «Avisos de KaelOS» en el escritorio.

## Deshacer

Antes de cambiar un ajuste, KaelOS guarda su valor original en `%APPDATA%\KaelOS\backups.db`.

- **Un ajuste:** apaga su interruptor en KaelOS Manager, o usa «Copias de seguridad».
- **Todos:** `C:\KaelOS_Tools\Mantenimiento\Restaurar_Todo.ps1`.
- **Todo el equipo:** el punto de restauración «KaelOS - antes del Playbook».

Las aplicaciones quitadas se reinstalan desde Microsoft Store. `C:\KaelOS_Tools\LEEME.txt` explica qué
no se puede deshacer con un script.

## Qué no hace

- No toca TPM, Arranque seguro, VBS/HVCI, Microsoft Defender ni los servicios anti-cheat.
- No modifica archivos de arranque ni archivos firmados de Windows.
- No envía datos: no hay telemetría, cuentas ni servidores de KaelOS. El Playbook sí descarga las
  aplicaciones que instala, con `winget` y desde GitHub.

## Compilar

Hace falta Windows 11, [Rust](https://rustup.rs/) con las herramientas de C++ de Visual Studio, Node.js,
Python 3 y 7-Zip.

```powershell
npm install
```

```powershell
.\KaelOS-Playbook\build-playbook.ps1
```

El segundo paso compila los programas y deja el paquete en `KaelOS-Playbook\dist`. Para comprobar todo
(auditoría del catálogo, frontend, `clippy` y pruebas de la app y del shell):

```powershell
.\scripts\verify.cmd
```

Fuera de KaelOS, el Manager solo muestra las copias de seguridad. Para ver el resto mientras desarrollas,
define la variable `KAELOS_DEV=1` antes de abrirlo.

| Carpeta | Contenido |
|---|---|
| `src/`, `src-tauri/` | KaelOS Manager (React y Tauri) |
| `crates/kael_shell/` | Barra, dock y `kaelfetch` |
| `KaelOS-Playbook/` | Playbook de AME Wizard y `C:\KaelOS_Tools` |
| `data/` | Catálogo de ajustes, perfil de instalación y marca |
| `docs/` | Página web con la guía de instalación (GitHub Pages) |
| `scripts/` | Comprobaciones y generadores de imágenes |

## Licencia

[MIT](LICENSE) para el código de KaelOS. Los componentes de terceros conservan la suya:
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Windows, Microsoft Edge y los demás nombres e iconos son de sus dueños. KaelOS no está asociado a
Microsoft, a AME Wizard ni a los autores de las aplicaciones que instala. Ver también
[cambios](CHANGELOG.md) y [seguridad](SECURITY.md).

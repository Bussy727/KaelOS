# Formato de playbook (versión 1)

Un playbook es un archivo JSON de hasta 64 KB y 150 acciones. Es declarativo: no
admite comandos, scripts, ejecutables ni rutas de archivo. Ante una acción, un
campo o un dato que la app no conozca, se rechaza **entero**.

```json
{
  "formatVersion": 1,
  "id": "mio.escritorio",
  "name": "Mi escritorio",
  "description": "Lo que me gusta encontrar tras instalar Windows.",
  "author": "Yo",
  "version": "1.0.0",
  "actions": [{ "type": "tweak", "id": "system.gamemode.enable" }]
}
```

Todos los campos de la cabecera son obligatorios.

## Acciones

| `type` | Campos | Admite |
|---|---|---|
| `tweak` | `id` | un id de `data/tweaks_catalog.json` |
| `registry` | `hive`, `path`, `value`, `data` (`{"dword": 0}` o `{"string": "0"}`) | solo los valores de la tabla `REGISTRY` |
| `disable_service` | `name` | solo la tabla `SERVICES` |
| `power_plan` | `plan` | `balanced`, `high_performance` |
| `remove_app` | `package` | solo la tabla `APPS` (irreversible) |
| `theme` | `apps`, `system` (`dark`/`light`), `transparency` (booleano) | al menos uno |
| `wallpaper` | `bundled: "kaelos"` | solo el fondo de KaelOS que lleva la propia app; nunca una ruta |
| `oem_info` | `manufacturer`, `model`, `supportHours`, `supportPhone`, `supportUrl` | textos cortos; la URL, `https://` |
| `computer_name` | `name` | 1–15 letras, cifras o guiones; no solo cifras |

Las tablas están en `src-tauri/src/core/playbook/allowed.rs`.

## Lo que no se puede expresar

Microsoft Defender, VBS/HVCI, TPM, Secure Boot, arranque automático,
`Image File Execution Options`, definiciones de servicios, directivas de
seguridad y cualquier confirmación: las confirmaciones las da el usuario en la
app, nunca el archivo.

## Dónde se usa

Solo hay un playbook, `mega_optimizacion.json` (perfil Mega de KaelOS), incluido en la
app. El Playbook de AME Wizard lo aplica al instalar con `kael_optimizer.exe --firstboot`.
Este formato solo describe ese archivo, que se valida entero.

- **Ejecutar:** cada acción se vuelve a evaluar justo antes de aplicarla
  (hardware, elevación, cuenta, dueño en `backups.db`). Lo que ya no corresponda se
  omite y se cuenta en el informe. Todo pasa por `BackupEngine`: el respaldo se
  confirma antes de escribir y las acciones que no son de un tweak del catálogo
  quedan a nombre de `playbook:<id>`.
- **Confirmaciones:** nunca las da el archivo. En `--firstboot` valen las que el usuario
  aceptó en AME Wizard; quitar una app es irreversible.
- **Deshacer:** desde «Copias de seguridad» o con `Restaurar_Todo.ps1`: cada cambio tiene su
  respaldo. Las apps quitadas no vuelven.
- **Fondo de KaelOS:** la imagen va dentro del ejecutable (`data/branding/kaelos_desktop_4k.png`),
  se deja en `%APPDATA%\KaelOS\branding` y se respalda como cualquier otro cambio.
- **Nombre del equipo:** se escribe en el Registro y surte efecto al reiniciar;
  en un equipo de dominio no se aplica.

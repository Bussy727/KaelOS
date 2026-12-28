# Recursos de marca de KaelOS

- `kaelos_desktop_4k.png`: fondo de escritorio, PNG 3840×2160 sin pérdida. Va **dentro de
  kael_optimizer.exe** (`include_bytes!` en `src-tauri/src/core/branding.rs`, validado por test) y
  lo pone el perfil Mega con respaldo (acción `wallpaper` con `"bundled": "kaelos"`). Máximo 8 MiB.
- `kaelos_lockscreen_4k.png`: pantalla de bloqueo, PNG 3840×2160. El Playbook lo deja en
  `C:\Program Files\KaelOS\wallpapers` y lo activa el ajuste `ui.wallpaper.kaelos_4k`
  (PersonalizationCSP, con respaldo), que además sube `JPEGImportQuality` a 100 para que Windows
  no recomprima el fondo al 85 %.
- `KaelOS_Wallpaper.jpg` / `KaelOS_Lock.jpg`: los mismos en JPEG; solo sustituyen `img0.jpg` e
  `img100.jpg` de Windows (`System-Extras.ps1`), que tienen que ser `.jpg`.
- `gallery/`: los 18 fondos de la pantalla «Fondos» (con el de escritorio, 19), todos originales. Los siete PNG
  los genera `scripts/generate_gallery.py`; los once JPG, que tienen mucho más detalle, `scripts/generate_scenes.py`.

Para cambiar uno de los tres primeros: sustituye el original y vuelve a ejecutar `scripts/generate_wallpapers.py`, y recompila.

; KaelOS Manager: ganchos del instalador NSIS (tauri.conf.json → bundle.windows.nsis.installerHooks).
;
; Antes de desinstalar ofrece restaurar los cambios registrados en
; %APPDATA%\KaelOS\backups.db y quita la tarea de inicio con Windows
; (apuntaría a un ejecutable que ya no existe). En una actualización no hace nada.
; Las desinstalaciones silenciosas (/S) se saltan la pregunta.

!macro NSIS_HOOK_PREUNINSTALL
  StrCmp $UpdateMode 1 kael_done
  ; La plantilla de Tauri cierra la app DESPUÉS de este gancho. Se cierra antes:
  ; abierta en la bandeja, el Game Booster podría volver a aplicar cambios
  ; justo después de restaurarlos.
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  IfSilent kael_autostart
  MessageBox MB_YESNO|MB_ICONQUESTION "¿Quieres restaurar todos los cambios hechos por KaelOS Manager antes de desinstalar?$\r$\n$\r$\nRecomendado: deja Windows como estaba antes de usar la aplicación." IDNO kael_autostart
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --restore-all' $0
    StrCmp $0 "0" kael_autostart
      MessageBox MB_OK|MB_ICONEXCLAMATION "No se pudieron restaurar todos los cambios (código $0).$\r$\nTu historial se conserva en %APPDATA%\KaelOS\backups.db: reinstala la aplicación para revisarlo en «Copias de seguridad»."
  kael_autostart:
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-autostart' $0
  kael_done:
!macroend

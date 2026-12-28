# Cambios

## 1.2.0 (sin publicar)

**Nuevo**

- KaelOS Manager con ventana propia, cuatro temas y *Modo Rendimiento* para quitar las animaciones.
- Galería de 19 fondos 4K propios, con «Volver al original», y un botón para poner una imagen tuya.
- Dock que sustituye a la barra de tareas y maneja también las ventanas de administrador.
- Botón «Mostrar barra de Windows» en el centro de control: cambia el dock por la barra de tareas, con los
  iconos de la bandeja, y vuelve con otro clic.
- Con varias pantallas, un dock en cada una si Windows está puesto para mostrar su barra de tareas en todas.
- La barra, el dock, el centro de control y el calendario se manejan con el teclado (`Ctrl+Alt+K` para entrar) y
  los lee Narrador.
- La pantalla *Avanzado* nombra los anti-cheats que tienes antes de aplicar nada. Reconoce también EA Javelin,
  Ricochet y ACE.
- Asistente para elegir las aplicaciones predeterminadas.
- Vivaldi en la limpieza de cachés y en el ajuste de navegadores en segundo plano.

**Cambia**

- El perfil de instalación deja fuera los ajustes sin beneficio medido.
- Cerrar KaelOS Manager lo termina, salvo con el Game Booster encendido.
- La nota de rendimiento se calcula con CPU (60 %) y disco (40 %). El temporizador se sigue mostrando,
  medido con la espera de Windows, pero no puntúa.
- La ventana puede reducirse hasta 880×500 y nunca se abre más grande que la pantalla.
- El Playbook avisa de que se recomienda solo en un Windows 11 recién instalado.
- El Playbook declara que quita OneDrive y que desactiva el cifrado automático del dispositivo. Esto
  último ya se puede deshacer desde «Copias de seguridad».

**Corregido**

- `backups.db` solo puede restaurar destinos conocidos: una fila manipulada ya no puede ejecutar nada.
- El servicio de Ricochet entra en la lista de los que KaelOS nunca toca.
- Solo un administrador puede modificar los scripts de `C:\KaelOS_Tools`.
- Si el shell se cae por un fallo nativo, la barra de tareas de Windows vuelve en el momento.
- Con dos pantallas, usar la segunda ya no saca la barra ni el dock encima de lo que está a pantalla completa en
  la primera.
- `Alt+F4` con el centro de control abierto ya no lo deja sin poder abrirse hasta reiniciar la barra.
- Los diálogos retienen el foco del teclado y lo devuelven al cerrarse.
- Crear un punto de restauración ya no puede dejar la app esperando sin límite.
- El Playbook avisa en el escritorio de lo que no pudo aplicar.
- El acceso directo de Vivaldi ya no vuelve al escritorio después de instalar el Playbook.
- Edge ya no se reinstala solo cuando se actualiza WebView2.
- Los ejecutables ya no llevan dentro rutas del equipo donde se compilan.
- `serde_json` 1.0.157: corrige tres avisos de seguridad (RUSTSEC-2026-0649, 0650 y 0659).

## 1.1.0 (2026-12-20)

- Primera versión: Playbook de AME Wizard, KaelOS Manager y kael_shell.

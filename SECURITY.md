# Seguridad

KaelOS Manager se ejecuta como administrador, así que un fallo suyo importa. Se corrige solo la última
versión publicada.

## Avisar de un fallo

Usa **Security › Report a vulnerability** en este repositorio de GitHub. El aviso es privado. No abras
una incidencia pública para esto. Incluye la versión, los pasos para reproducirlo y qué permite hacer.

Interesan sobre todo:

- Que una cuenta sin permisos consiga que KaelOS ejecute algo o escriba en el sistema como administrador.
- Cambios sin respaldo, o que «Copias de seguridad» no pueda deshacer.
- Que el Playbook ejecute una descarga distinta de la prevista.

## Límites conocidos

- Los ejecutables no están firmados. Comprueba la descarga con `SHA256SUMS`.
- `backups.db` está en la carpeta del usuario y se puede modificar sin permisos de administrador. El
  Manager solo restaura destinos de una lista cerrada, pero una fila falsa aún podría cambiar el **valor**
  de uno de esos ajustes.
- Las aplicaciones que instala `winget` siguen las comprobaciones de `winget`. Las de GitHub llevan
  versión y SHA-256 fijos.

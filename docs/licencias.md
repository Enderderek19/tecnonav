# Licencias

## TECNO NAV

El código de este repositorio está bajo la Mozilla Public License 2.0 (`LICENSE`). Los nombres y logos no entran en esa licencia (`MARCA.md`).

## Software de terceros

La lista completa, con la licencia de cada biblioteca, la genera `scripts\empaquetar.ps1` en `LICENCIAS-TERCEROS.txt`, que viaja con cada ejecutable. `cargo deny` (`deny.toml`) solo admite estas licencias en las dependencias: MIT, Apache-2.0 (también con la excepción LLVM), BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0 y MPL-2.0.

| Componente | Licencia | Cómo se usa |
|---|---|---|
| Bibliotecas de Rust (crates.io) | Las de la lista de arriba | Se compilan dentro de `tecnonav.exe` |
| `adblock` (motor de Brave) | MPL-2.0 | Sin modificar |
| IBM Plex Sans y Mono | SIL Open Font License 1.1 | Fuentes de las páginas internas (`assets/fonts/`) |
| Inter | SIL Open Font License 1.1 | Fuente del instalador (`instalador/fuentes/`) |
| Runtime WebView2 | Términos de Microsoft | No se distribuye: lo trae Windows o lo instala Microsoft |
| Tor y lyrebird (Tor Expert Bundle) | Tor compilado con `--enable-gpl`: GPL-3.0; lyrebird: BSD | Programas aparte, sin modificar, en la carpeta `tor` del instalador; no están en este repositorio (`scripts\traer-tor.ps1` los baja y verifica) |

## Listas y recursos que se descargan al usarse

No están en este repositorio ni en el instalador: el escudo los baja por HTTPS y guarda una copia en el equipo.

| Lista | Licencia |
|---|---|
| EasyList, EasyPrivacy, EasyList Spanish | GPL-3.0 o posterior y CC BY-SA 3.0 |
| URLhaus (malware-filter) | Datos de abuse.ch, CC0 |
| Phishing (malware-filter) | Por confirmar con el proyecto |
| Recursos de uBlock Origin (scriptlets y redirecciones) | GPL-3.0 |

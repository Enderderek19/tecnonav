# TECNO NAV

Navegador de escritorio para Windows, liviano y simple, hecho por [TECNOSOFTT](https://tecnosoftt.com). Muestra las páginas con WebView2 (el motor de Microsoft Edge) y dibuja su propia interfaz con Win32, Direct2D y DirectWrite, sin otro marco de interfaz.

> **Estado:** versión preliminar en uso interno. El instalador todavía no tiene firma de código; Windows SmartScreen puede advertir al abrirlo. Las versiones nuevas se descargan de GitHub, se comprueban con la firma de TECNOSOFTT y se instalan al cerrar el navegador.

## Qué trae

- **Escudo:** bloqueo de anuncios y rastreadores con el motor de Brave (`adblock`), listas EasyList y EasyPrivacy, scriptlets de uBlock Origin y protección contra sitios de malware y phishing.
- **Perfiles aislados:** personas con clave opcional y perfiles (contextos) separados, cada uno con su propia ventana.
- **Ventana privada**, también con Tor (Alt+Shift+N).
- **Bóveda de contraseñas** propia, cifrada con clave maestra, con importación desde Proton Pass, Chrome y Brave.
- **Gestión de memoria:** las pestañas que no se ven se suspenden y se descargan; lo que no se ve no trabaja.
- Historial, marcadores, grupos de pestañas, descargas, impresión, avisos push de los sitios y modo nocturno.

## Requisitos

- Windows 10 u 11 de 64 bits con el runtime Evergreen de WebView2 (viene con Windows 11).
- Para compilar: Rust estable con la cadena `x86_64-pc-windows-msvc` (la versión exacta está en `rust-toolchain.toml`) y las herramientas de compilación de Visual Studio.
- Para el instalador: [Inno Setup 6](https://jrsoftware.org/isinfo.php).

## Compilar y probar

```powershell
cargo run -p tn-app                  # desarrollo
cargo build -p tn-app --release      # ejecutable: target\release\tecnonav.exe
.\scripts\check.ps1                  # fmt, clippy -D warnings, pruebas, cargo audit y cargo deny
.\scripts\empaquetar.ps1             # carpeta y .zip portables
.\scripts\instalador.ps1             # instalador de Inno Setup
```

`check.ps1` necesita `cargo-audit` y `cargo-deny`. La compilación ocupa varios GB: para sacarla del disco del código, copie `.cargo/config.toml.example` como `.cargo/config.toml` y ajuste la ruta.

Para probar sin tocar su perfil real, fije una carpeta de datos aparte antes de abrir el navegador:

```powershell
$env:TECNONAV_DATOS = 'D:\pruebas\tecnonav'
cargo run -p tn-app
```

## Estructura

| Crate | Qué hace |
|---|---|
| `tn-app` | El ejecutable `tecnonav.exe`: arranque, bucle de mensajes y cableado |
| `tn-shell` | Interfaz nativa: ventana, pestañas, barra, menús y paneles |
| `tn-webview` | Envoltura segura de WebView2: entorno, perfil, pestaña y eventos |
| `tn-shield` | Escudo: motor de bloqueo, listas y protección contra malware y phishing |
| `tn-tabs` | Modelo de pestañas, sesión y política de memoria (lógica pura) |
| `tn-store` | Almacén local SQLite: historial, marcadores, sesión, ajustes y migraciones |
| `tn-profiles` | Personas, contextos, bloqueo por clave y rutas de datos |
| `tn-pages` | Páginas internas (nueva pestaña, ajustes, historial, descargas...) |
| `tn-vault` | Bóveda de contraseñas |
| `tn-import` | Importación de marcadores e historial desde Brave y Chrome |
| `tn-push` | Avisos push de los sitios |

`unsafe` solo existe en `tn-webview` y `tn-shell`, con un comentario `// SAFETY:` en cada bloque; el resto de los crates lo prohíbe.

## Privacidad

Todo se guarda en el equipo, en `%LOCALAPPDATA%\TecnoNav`. TECNO NAV no tiene servidor propio ni envía estadísticas. Lo que sale del equipo, además de las páginas que usted abre:

- La descarga de las listas del escudo (HTTPS).
- El tráfico propio del runtime WebView2 hacia Microsoft.
- La consulta diaria de versiones nuevas a GitHub (HTTPS), encendida por defecto; se apaga en Ajustes.
- SmartScreen, solo si usted lo activa.
- La conexión con el servicio de push de Mozilla, solo para los sitios a los que usted les permite enviar avisos.

El detalle está en `docs/spec.md` y `docs/seguridad.md`. La pantalla de consentimiento de la primera ejecución lo explica antes de cualquier envío.

## Documentación

- `docs/spec.md`: qué es, arquitectura, modelo de datos y flujos.
- `docs/seguridad.md`: lista de seguridad adaptada a un navegador, superficie expuesta y deuda aceptada.
- `docs/rendimiento.md`: presupuesto de memoria y CPU.
- `docs/contrasenas.md`: diseño y amenazas de la bóveda.
- `docs/manual.md`: manual de uso.
- `docs/soluciones/`: fallos no obvios ya resueltos.

Algunos documentos citan notas internas (`docs/plan.md`, `docs/decisiones.md`, auditorías) que no se publican.

## Licencia

El código de TECNO NAV se publica bajo la [Mozilla Public License 2.0](LICENSE). El software de terceros conserva su licencia: vea [`docs/licencias.md`](docs/licencias.md).

La licencia del código no da derecho a usar el nombre TECNO NAV, el nombre TECNOSOFTT ni sus logos: vea [`MARCA.md`](MARCA.md).

## Seguridad

Para reportar una vulnerabilidad, vea [`SEGURIDAD.md`](SEGURIDAD.md). No la publique como incidencia abierta (issue) en GitHub.

# Especificación · TECNO NAV

Fecha del kickoff: 2026-11-23 · Estado: diseño aceptado, pendiente Fase 0.

## 1. Entendimiento

- **Qué:** navegador de escritorio para Windows con marca TECNOSOFTT. Estilo Brave, mucho más liviano, interfaz simple y sin distracciones.
- **Por qué:** el navegador actual del equipo (Brave) consume demasiada memoria y CPU. Medición del 2026-11-23 en el equipo de referencia (15,6 GB de RAM, i5-13420H): 29 procesos, 4,6 GB de memoria privada, 17 procesos de página y 4 de extensiones. Dolor secundario: anuncios y rastreadores, riesgo de phishing y malware, complejidad de la interfaz.
- **Para quién:** el equipo interno primero, de 1 a 5 personas. Debe funcionar bien en un equipo con 8 GB de RAM. Si hay oportunidad comercial, versión pública gratis y versión de paga.
- **Plazo:** versión 1 usable a diario en máximo un mes (fecha límite 2026-12-23).

## 2. Alcance de la versión 1

1. Navegación con pestañas, barra de direcciones, atajos de teclado, pantalla completa y restauración de sesión.
2. Bloqueador de anuncios y rastreadores integrado, antes de la red, con filtro cosmético.
3. Protección contra sitios de malware y phishing con listas locales y aviso a pantalla completa.
4. Gestor de memoria: suspensión y descarga de pestañas inactivas, con límite configurable de pestañas vivas.
5. Perfiles en dos niveles: personas (con clave opcional) y contextos aislados dentro de cada persona (Trabajo, Personal, Cliente X).
6. Historial, marcadores y sugerencias en la barra de direcciones.
7. Importación de marcadores e historial desde Brave y Chrome.
8. Video con DRM (Netflix, Disney+, Prime Video, Max, Spotify web).
9. Primera ejecución con pantalla de consentimiento transparente.
10. Medición automática de consumo contra Brave (`scripts\comparar-brave.ps1`).

Lo que el runtime WebView2 entrega sin construirlo: la descarga en sí, buscar en la página, visor de PDF, impresión, diálogos de permisos, guardado y autocompletado de contraseñas, herramientas de desarrollo.

## 3. No-objetivos de la versión 1

- Sincronización entre equipos. Fase 2: marcadores y ajustes, con cifrado de extremo a extremo.
- Extensiones de Chrome Web Store. WebView2 solo carga extensiones desempaquetadas y sin su interfaz en la barra.
- Gestor de contraseñas propio en las versiones que se reparten (se construye en la Etapa 8, apagado hasta la revisión G11 de `docs/contrasenas.md`).
- Inteligencia artificial.
- macOS, Linux, móvil.
- Perfiles gestionados por empresa, licenciamiento y cobro.
- Ventana privada (entra en la 1.13.0 por pedido del dueño; ver `docs/decisiones.md`).
- Soporte completo de lectores de pantalla. (La barra de título propia dejó de ser no-objetivo el 2026-11-23 por pedido del dueño.)
- Instalador firmado y actualización automática (obligatorios antes de la salida pública).

## 4. Supuestos

Lo no preguntado queda aquí. Se corrige si alguno falla.

| # | Supuesto |
|---|---|
| S1 | Solo Windows 10 y 11 de 64 bits. |
| S2 | Interfaz en español; inglés después. |
| S3 | Instalación y actualización manual dentro del equipo en la versión 1 (ejecutable portable). |
| S4 | Repositorio Git local; sin GitHub por ahora. |
| S5 | El equipo de TECNOSOFTT mantiene el código. |
| S6 | Confirmado por el dueño el 2026-11-23: buscador principal Google. Cambiable en ajustes cuando existan. |
| S7 | La importación de contraseñas desde Brave o Chrome se hace con el archivo CSV que esos navegadores exportan, no leyendo su almacén cifrado. |
| S8 | En la versión 1 no existe servidor propio ni reportes de fallos o estadísticas de uso: no se ofrecen en el consentimiento ni en Ajustes. Si algún día existen, volverán con su propio consentimiento. |
| S9 | Meta de trabajo: 30 % menos memoria que Brave con 15 pestañas. Es objetivo, no promesa; se reporta la cifra real de `scripts\comparar-brave.ps1`. |

## 5. Usuarios y roles

- **Persona:** quien usa el navegador en un equipo. Puede proteger su perfil con clave. No hay roles ni administrador en la versión 1.
- **Contexto (en la interfaz, «perfil», desde el 2026-11-27):** navegador aparte dentro de una persona, en su propia ventana, con sus cookies y cuentas, su historial, sus marcadores y sus íconos. Permite dos cuentas del mismo sitio abiertas a la vez. Se borra desde los ajustes o desde «Administrar perfiles» del selector: sale de la lista, su ventana se cierra y sus datos se borran del disco al abrir TECNO NAV sin otra ventana de la persona abierta.

## 6. Arquitectura

Opción elegida: shell nativo en Rust sobre WebView2. Ver alternativas en `docs/decisiones.md`.

```
tecnonav.exe (Rust, un proceso, hilo de interfaz Win32)
├─ Shell nativo: ventana, barra de pestañas, barra de direcciones, menús
├─ Gestor de pestañas: activa / suspendida / descargada
├─ Escudo: motor adblock + listas de malware y phishing (en memoria, compartido)
├─ Almacén: SQLite por persona (hilo de trabajo)
└─ WebView2 (runtime de Edge, procesos de Microsoft)
   └─ 1 entorno por persona abierta → 1 perfil WebView2 por contexto → 1 WebView por pestaña viva
```

- Un solo hilo de interfaz con bucle de mensajes Win32; todas las llamadas a WebView2 ocurren ahí. Disco y red van en hilos de trabajo que avisan por canal y mensaje de ventana. Sin runtime async.
- Interfaz dibujada con Direct2D y DirectWrite. El campo de dirección es un control EDIT nativo (teclado, selección, portapapeles e IME sin código propio). Menús y listas desplegables son ventanas emergentes reales para quedar por encima del WebView.
- Páginas internas servidas desde Rust en un origen interno. Hablan con Rust por mensajes (`WebMessageReceived`), nunca al revés desde páginas externas.

### Crates del workspace

| Crate | Responsabilidad |
|---|---|
| `tn-app` | Binario `tecnonav.exe`: arranque, bucle de mensajes, cableado. |
| `tn-shell` | Ventana, barra de pestañas, barra de direcciones, menús. |
| `tn-webview` | Envoltura segura de WebView2: entorno, perfil, pestaña, eventos, suspender y reanudar. |
| `tn-tabs` | Modelo de pestañas y política de memoria. Lógica pura, sin Windows. |
| `tn-shield` | Motor adblock, listas, protección contra malware y phishing, filtro cosmético. |
| `tn-store` | SQLite: historial, marcadores, sesión, ajustes, migraciones. |
| `tn-profiles` | Personas, contextos, bloqueo por clave, rutas de datos. |
| `tn-import` | Importación desde Brave y Chrome. |
| `tn-pages` | Páginas internas y puente de mensajes. |
| `scripts\comparar-brave.ps1` | Guion de medición de memoria y CPU contra Brave (reemplazó al crate `tn-bench`, ver `docs/decisiones.md`). |

### Gestión de memoria

Tres estados por pestaña:

1. **Activa:** visible o usada hace poco.
2. **Suspendida:** tras N minutos oculta se llama `TrySuspend`. Scripts y temporizadores en pausa; el sistema recupera memoria. Vuelve con `Resume` sin recargar.
3. **Descargada:** tras M minutos más, o al superar el límite de pestañas vivas, se cierra el WebView. La pestaña conserva dirección, título e ícono; al volver se recrea y recarga. Se pierden formularios sin enviar.

Reglas: nunca se suspende ni descarga una pestaña con audio, con descarga en curso o fijada por el usuario. Las pestañas ocultas no suspendidas usan `MemoryUsageTargetLevel` bajo. Al restaurar la sesión, todas las pestañas menos la activa nacen descargadas.

### Escudo

- Motor del crate `adblock` consultado en `WebResourceRequested` para toda petición. Una petición bloqueada se responde vacía sin llegar a la red y suma al contador del sitio.
- Filtro cosmético: CSS y scriptlets que el motor entrega por dirección, inyectados al crear el documento.
- Desde la Etapa 5: listas de uBlock Origin (uBlock filters, Privacy, Quick fixes, Unbreak) y sus recursos de scriptlets, fijos a una versión de uBlock Origin con huella por archivo. Todo se baja al usarse; nada de uBlock Origin va en el instalador. Solo esas listas pueden usar reglas «de confianza» (`trusted-*`).
- Estadísticas en la nueva pestaña: total histórico de bloqueos, más ancho de banda y tiempo ahorrados, marcados «estimado» y calculados con un promedio medido por el equipo.
- Segundo conjunto de listas para amenazas (malware y phishing). En navegación principal muestra el aviso de sitio peligroso.
- Listas descargadas por HTTPS a `shield\`, con actualización periódica y motor compilado en caché para arrancar rápido.
- SmartScreen de Microsoft apagado por defecto (`IsReputationCheckingRequired = false`). Se ofrece como opción en el consentimiento porque detecta phishing recién creado que las listas locales no ven.
- Limitación conocida: los anuncios de YouTube dependen de scriptlets que cambian con frecuencia; no se garantiza bloqueo total.

### Perfiles

- Una carpeta `UserDataFolder` de WebView2 por persona: aislamiento fuerte y base para bloquear el acceso.
- Dentro de la persona, cada contexto es un perfil de WebView2 en el mismo entorno. Comparten procesos de navegador y GPU; cookies y almacenamiento quedan separados. Así un contexto adicional no duplica el juego de procesos.
- El contexto principal usa el perfil por omisión (`EBWebView\Default`); los demás, el perfil `contexto-N` (`EBWebView\WV2Profile_contexto-N`). Cada pestaña nace en un contexto y no cambia de contexto: la pestaña nueva toma el de la activa y la ventana emergente el de la página que la abrió. Cada contexto se abre en su propia ventana, que es su propio `tecnonav.exe`, como dos navegadores distintos (decisión del 2026-11-26): todas las pestañas de una ventana son de su contexto, el selector abre o trae al frente la ventana del contexto elegido, y las ventanas de una persona comparten su entorno de WebView2 (los procesos del motor) y su base. Cada contexto guarda su sesión (`sesion.txt` el principal, `sesion-N.txt` los demás); al arrancar, la ventana principal reabre las de los contextos que quedaron abiertas. La sesión de antes de este cambio, con contextos mezclados, se reparte por contexto la primera vez. La pestaña de un contexto que ya no existe vuelve al principal.
- Clave de persona con argon2id. En la versión 1 es control de acceso al abrir el perfil, no cifrado del disco. Las cookies y contraseñas guardadas ya van cifradas por Chromium con la cuenta de Windows.

## 7. Modelo de datos

### Global: `%LOCALAPPDATA%\TecnoNav\personas.json` y `ajustes.json`

- `personas.json`: por persona id, nombre, color, hash argon2id de la clave (opcional), fecha de creación, intentos fallidos y fecha del último, y sus contextos (id, nombre, color; el orden es el de la lista). Decisión del 2026-11-25 en `docs/decisiones.md`.
- `ajustes.json`: el resto de esta lista.
- `consentimiento`: versión del texto, fecha y SmartScreen sí o no.
- `barra_marcadores`: barra de marcadores a la vista (sí de fábrica), para todas las ventanas.
- `descargas`: carpeta elegida, solo en este equipo (vacía: la carpeta normal de Windows; una de red se rechaza) y «preguntar dónde guardar cada archivo» (apagado de fábrica).
- `escudo`: listas activas, intervalo de actualización.
- `memoria`: máximo de pestañas vivas, minutos para suspender, minutos para descargar.

### Por persona: `personas\<id>\tecnonav.db` (SQLite, modo WAL)

| Tabla | Campos principales |
|---|---|
| `history_urls` | id, url única, título, visitas, veces escrita, última visita |
| `history_visits` | id, url_id, context_id, fecha, tipo de transición |
| `bookmarks` | id, parent_id, tipo (carpeta o enlace), título, url, orden, fecha, ícono (migración 2) |
| `favicons` | servidor, ícono (hasta 64 KiB), última vez visto; tope de 2000 servidores (migración 3, 2026-11-27) |
| `session_tabs` | id, ventana, context_id, url, título, orden, fijada, última actividad |
| `shield_exceptions` | host, tipo de excepción |
| `shield_stats` | día, anuncios, rastreadores y amenazas bloqueados |
| `downloads` | id, nombre de archivo, ruta, servidor de origen (sin la dirección completa), bytes, estado (lista, cancelada, fallida), fecha en milisegundos; índice por fecha, tope de 1000 filas (migración 5, 2026-12-01) |
| `settings` | clave, valor |
| `schema_migrations` | versión, fecha |

### Carpetas de datos

```
%LOCALAPPDATA%\TecnoNav\
├─ personas.json
├─ ajustes.json
├─ shield\            listas descargadas y motor compilado (compartido)
├─ personas\<id>\
│  ├─ tecnonav.db     historial, marcadores e íconos del contexto principal
│  ├─ tecnonav-N.db   los del contexto N (desde el 2026-11-27)
│  ├─ perfil-borrado-N  el contexto N se borró; sus datos esperan a que no quede ventana abierta
│  ├─ sesion.txt      pestañas abiertas del contexto principal
│  ├─ sesion-N.txt    pestañas abiertas del contexto N (su propia ventana)
│  ├─ instancia-N.lock  candado de la ventana abierta de cada contexto
│  ├─ ventana-N.abierta la ventana del contexto N quedó abierta: se reabre al arrancar
│  └─ webview\        UserDataFolder de WebView2, un perfil por contexto
└─ logs\
```

## 8. Pantallas

1. **Ventana principal.** Barra de pestañas en bloque navy. Barra de herramientas: atrás, adelante, recargar, dirección, escudo con contador del sitio, selector de contexto, menú.
2. **Selector de persona.** Al arrancar si hay más de una persona o hay clave.
3. **Primera ejecución.** Consentimiento con cada envío explicado y apagado por defecto; después, importación opcional.
4. **Nueva pestaña.** Búsqueda, sitios frecuentes arriba y, en una tarjeta clara (gris en oscuro), la cifra de bloqueos y memoria ahorrada en IBM Plex Mono.
5. **Ajustes.** General (tema, oscurecer páginas, barra de marcadores a la vista, navegador predeterminado, carpeta de descargas solo en este equipo y «preguntar dónde guardar»), Privacidad y escudo (SmartScreen, sitios en pausa, permisos de sitios, borrar datos de navegación), Rendimiento, Perfiles, Acerca de.
6. **Historial y marcadores.** El historial trae «Borrar datos de navegación» (historial, caché y cookies, por rango; Ctrl+Shift+Supr).
7. **Aviso de sitio peligroso.** Salir o continuar bajo riesgo.
8. **Panel del escudo.** Bloqueos del sitio actual, pausa del escudo en ese sitio y «Permisos de este sitio».
9. **Descargas.** Ctrl+J abre el panel de la ventana (las últimas de la sesión); la página `tecnonav://descargas` se abre desde «Ver todas las descargas» del panel, el menú lateral de las páginas o la nueva pestaña. La página trae la lista guardada en disco, agrupada por día, con búsqueda, abrir, mostrar en carpeta, quitar de la lista y vaciarla; se borra con el historial. Cerrar una pestaña (o que la página se cierre sola, como la ventana emergente que algunos sitios abren solo para bajar un archivo) no detiene lo que bajaba: su vista sigue oculta hasta que termine y el panel muestra el avance. Un cambio de esquema (migración 5) hace que una 1.11.x ya no abra la base: volver atrás exige copia previa de la carpeta de datos (`docs/lanzamiento.md`).
10. **Ayuda** (F1). Página estática, sin puente: lo básico, atajos y qué hacer si una página se ve rota.

En la barra: avisos al pasar el ratón sobre cada botón, señal «No seguro» o «Red local, sin cifrar» junto a la dirección (en ventanas angostas se acorta a «!»), nombre del perfil y texto guía en la dirección vacía. La luna oscurece ventana y páginas a la vez; en Ajustes se separan.

Marca TECNOSOFTT, modo claro por defecto, tratamiento de usted, sin degradados ni emojis, logo desde archivo. Antes de componer cada pantalla: `brand/ANTI-GENERICO.md` §6 y `JERARQUIA-PREMIUM.md` §8.

## 9. Flujos críticos

1. **Petición de recurso.** WebView2 dispara `WebResourceRequested` → el escudo decide → permitida sigue a la red; bloqueada recibe respuesta vacía y suma al contador.
2. **Navegación a sitio en lista de amenazas.** Se cancela la navegación y se muestra el aviso. Continuar exige una acción explícita y vale solo para esa sesión.
3. **Ciclo de pestaña.** Activa → suspendida → descargada → recreada al volver.
4. **Fallo de un proceso de página.** `ProcessFailed` → la pestaña muestra una página de recarga; el navegador sigue vivo.
5. **Fallo al actualizar listas.** Se conserva la última copia válida y se reintenta después.
6. **Apertura de persona con clave.** Clave incorrecta: espera creciente entre intentos.
7. **Ventana emergente de una página.** `NewWindowRequested` → se abre como pestaña en el mismo contexto.
8. **Cierre inesperado.** La sesión se guarda de forma periódica; al reabrir se ofrece restaurarla con las pestañas descargadas.
9. **Descarga.** Termina, se cancela o falla → se guarda una fila en `downloads` (nombre, ruta, servidor, tamaño, estado) y la lista de `tecnonav://descargas` se actualiza. Con «preguntar dónde guardar» el diálogo de guardado nativo decide la ruta; si no, va a la carpeta de descargas elegida.
10. **Borrar datos de navegación.** La página Historial envía `datos-borrar` {rango, historial, cache, cookies}: el almacén borra historial y descargas del rango, y WebView2 borra caché y cookies del perfil de la ventana.
11. **Permisos de un sitio.** El escudo y Ajustes listan lo que se respondió a cada sitio; quitar uno hace que vuelva a preguntar.
12. **Navegador predeterminado.** El instalador registra TECNO NAV como navegador en `HKCU`, sin administrador. Ajustes consulta el registro y, solo por clic, abre `ms-settings:defaultapps`. El instalador solo lo registra para `http`, `https`, `.htm` y `.html` (los `.pdf` y `.svg`, solo en «Abrir con»).

## 10. Privacidad

Principio: nada sale del equipo sin que el usuario lo sepa y lo haya aceptado. La primera ventana lo explica y cada opción se puede cambiar después en Ajustes.

| Qué sale | Hacia dónde | Cuándo | Se puede apagar |
|---|---|---|---|
| Descarga de listas de bloqueo | Servidores de cada lista | Periódica | Sí, pero el escudo deja de actualizarse |
| Tráfico propio del runtime WebView2 | Microsoft | Lo decide el runtime (actualización, configuración) | No por completo; se declara |
| Consulta de reputación SmartScreen | Microsoft | Solo si el usuario lo activa | Sí; apagado por defecto |
| Consulta y descarga de la versión nueva (1.16.0) | GitHub (repositorio público de TECNOSOFTT) | Al abrir, una vez al día como mucho | Sí; encendido por defecto, se declara en el consentimiento |

## 11. Pagos e IA

- **Pagos:** no cobra en la versión 1. Modelo previsto para después: versión gratis con el núcleo y versión de paga con perfiles gestionados, políticas centrales y sincronización. La pasarela se decide con `integraciones/references/pagos.md` cuando entre el cobro.
- **IA:** no lleva. Candidata futura para la versión de paga; exige `/tecnosoftt:ia` antes de diseñarla.

## 12. No funcionales

- **Consumo:** objetivo S9. Medido con `scripts\comparar-brave.ps1`.
- **Arranque:** ventana visible sin esperar la compilación del motor de listas (se usa la copia en caché).
- **Disponibilidad:** aplicación local; un fallo de página no tumba el navegador.
- **Mantenimiento del motor:** Microsoft actualiza el runtime WebView2; el equipo no parchea Chromium.
- **Licencias:** `adblock` es MPL-2.0 y se usa sin modificar. Cada lista de filtros tiene su licencia; se revisan antes de la versión comercial.
- **Entorno de desarrollo:** Build Tools de Visual Studio 18 con C++ (MSVC 14.50) y SDK de Windows, ya instalados. El código vive en C; la compilación va a `D:\TECNONAV-BUILD\target` porque C tiene poco espacio (23 GB libres) y D tiene 235 GB libres al 2026-11-23.

## 13. Riesgos

| Riesgo | Efecto | Respuesta |
|---|---|---|
| DRM no reproduce en WebView2 embebido | Cae un requisito de la versión 1 | Probado el 2026-11-23: Widevine y PlayReady disponibles y un video de demostración cifrado con Widevine reproduce. Queda por confirmar un servicio real con cuenta (Netflix, Disney+, Spotify) |
| La interfaz dibujada a mano consume más tiempo del previsto | Retraso | Versión 1 con barra de título estándar y menús nativos; lo estético avanzado va después |
| El ahorro frente a Brave resulta menor al objetivo | Expectativa no cumplida | Se reporta la cifra real; se ajustan los límites de pestañas vivas |
| Latencia por petición en `WebResourceRequested` | Carga más lenta | Motor en memoria, decisión en microsegundos; se mide en la etapa 2 |
| Alcance completo no cabe en un mes | Retraso | Cada etapa deja un navegador usable; importación y ajustes avanzados son lo último |
| Dependencia del runtime de Microsoft | Cambios fuera de nuestro control | Se registra; no hay alternativa con DRM y sin compilar un motor |

## 14. Registro de decisiones

Ver `docs/decisiones.md`.

# Consumo y fluidez: análisis y plan de medición (tarea 6.9, 2026-11-27)

Origen: el dueño ve «bastante consumo para lo poco que tengo» y siente «algo de lag, como si no fuera a la cantidad de Hz máxima». Equipo: Intel UHD a 60 Hz, 15,6 GB de RAM con 2 GB libres y Brave abierto con 5,2 GB.

Este documento es solo análisis de código y de lo ya medido, más lo medido sin lanzar el navegador (dos pruebas `#[ignore]` nuevas en `crates/tn-shield/src/engines/medicion.rs`). No cambia comportamiento ni toca `Cargo.toml`, política de memoria, banderas del motor ni línea base. **Nada de esto se ha probado todavía con la ventana viva**: las hipótesis de GPU y de fluidez se confirman con el plan de la sección 7.

## 1. Lo que ya estaba medido (punto de partida)

Fuente: `docs/rendimiento.md`, `docs/mediciones/linea-base.json` (runtime 158.0.4370.33, commit e73536f, el mismo equipo: 12 hilos, 15,6 GB) y los informes de `docs/mediciones/`.

| Cifra | Valor | Dónde |
|---|---|---|
| Línea base, 6 pestañas | 937,8 MB privados, 1 406 MB de conjunto de trabajo, 13 procesos | `linea-base.json` |
| Línea base, 15 pestañas | 954,6 MB privados, 1 555 MB de trabajo, 17 procesos | `linea-base.json` |
| Línea base, 6 suspendidas | 832,8 privados, 831,2 de trabajo (suspender baja RAM, no compromiso) | `linea-base.json` |
| `tecnonav.exe` sin pestañas, 90 s (v0.1, 3 listas) | 52,7 MB privados, 69 MB de trabajo | `docs/plan.md` 2.25 |
| `tecnonav.exe` con 15 pestañas (v0.1) | 56,9 MB privados, 74,2 de trabajo | `2026-11-24_1031-brave.md` |
| Proceso GPU, 15 pestañas, ventana de prueba | TECNO NAV 131,8 MB privados; Brave 173,4 (196,6 sin oclusión) | `2026-11-24_1031-brave.md` |
| Proceso GPU, 6 pestañas | 177 a 196 MB privados | `2026-11-23_1756-brave.md`, `2026-11-24_1031-brave.md` |
| GPU con un video 1080p | 169,5 MB, estable 18 min; con la pestaña tapada baja a unos 73 MB y vuelve a la meseta | `2026-11-24_r13.md` |
| Proceso del navegador (WebView2) | TECNO NAV 58,9 MB; Brave 158,3 | `2026-11-24_1031-brave.md` |
| Filtro de red por navegación (eltiempo, primera carga) | 6,6 ms (era 13,7); pico por petición 366 µs | `2026-11-27_etapa5-cierre.md` |
| Hoja cosmética por documento | 0,19 ms de mediana, 0,56 máximo | `2026-11-24_e7-s5.md` |
| Cortina de cambio de tema | 46 cuadros en 760 a 774 ms, intervalo máximo 18 a 23 ms (60 Hz sincronizado) | registro del dueño |

Lectura: en el equipo de pruebas, con ventana de 1280x800 y fuera de pantalla, el proceso GPU de TECNO NAV está en 130 a 200 MB y `tecnonav.exe` en 57 MB. Lo que ve el dueño es 458 MB de GPU y 98 MB propios: 2,3 a 3,5 veces y 1,7 veces más. Esa diferencia es lo que hay que explicar.

## 2. Lo que ve el dueño, repartido

Desglose del dueño (solo lectura): privados / en RAM.

| Grupo | Privados | En RAM | Parte del total |
|---|---|---|---|
| Páginas (9 procesos) | 2 245 MB | 864 MB | 76 % de lo privado |
| GPU | 458 MB | 490 MB | 15 % |
| Núcleo del motor | 116 MB | 245 MB | 4 % |
| `tecnonav.exe` | 98 MB | 127 MB | 3 % |
| Utilidades | 50 MB | 134 MB | 2 % |
| **Total** | **2 967 MB** | **1 860 MB** | |

- Tres de cada cuatro megabytes privados son las páginas de los sitios abiertos. Eso lo gasta el sitio, no el navegador, y Brave gasta lo mismo o más por página (informe contra Brave: 36 % a 49 % de su privada con 15 pestañas).
- Páginas: 2 245 privados contra 864 en RAM. Hay 1,4 GB de páginas fuera de la RAM (comprimidas o en el archivo de paginación). Es la huella de un equipo con presión de memoria: el sistema recorta los conjuntos de trabajo. El GPU (458 contra 490) no se recortó porque trabaja.
- Con los 2 GB libres y Brave en 5,2 GB, el equipo está a 85 a 94 % de carga desde el arranque en cada sesión del registro del 25 al 27 de noviembre (`memoria del equipo al 85 %…92 %`, `de High a Critical`). Eso por sí solo produce tirones en cualquier programa, incluido Brave, y es la primera sospecha del lag (H-L1).

## 3. `tecnonav.exe`: 98 MB privados

### 3.1 Medido (nuevo): los motores del escudo

Prueba `medir_memoria_motores` (`cargo-turno.ps1 test -p tn-shield -- --ignored medir_memoria_motores --nocapture`), con la copia de `D:\TECNONAV-BUILD\datos-prueba\escudo-fuerte\escudo` (7 listas de contenido, 2 de amenazas, 154 guiones y 48 redirecciones de uBlock Origin). Un proceso de prueba; la memoria se lee con `Get-Process` tras cada paso.

| Paso | Privada | Conjunto de trabajo |
|---|---|---|
| Archivos `.dat` leídos al búfer (8,03 MB contenido + 1,18 MB amenazas) | +9,2 MB | +9,3 MB |
| Deserializar (búferes vivos) | +19,0 MB | +19,2 MB |
| Soltar los búferes: **solo los motores** | **+9,8 MB** | **+10,0 MB** |
| `use_ubo` (154 guiones, 48 redirecciones, con la copia de la caché aún viva) | +0,9 MB | +1,2 MB |
| `warm_up` (tablas a pedido del motor) | +2,9 MB | +3,9 MB |
| 6 hojas cosméticas y guiones por host (hasta 64 en la caché de `Shield`) | +0,3 MB | +0,3 MB |
| 2 000 peticiones sintéticas (cachés por documento) | +0,5 MB | +0,9 MB |
| **Total en régimen** | **+15,2 MB** | **+21,8 MB** |

- Los motores en régimen cuestan unos **15 MB privados** (22 MB de trabajo). No son los 98.
- El pico existe y es transitorio: `medir_pico_reconstruccion` arma los motores desde las listas de texto (19,8 MB de texto) y llega a **56,9 MB privados** (60,7 de trabajo). El armado dura 237 ms en el hilo de listas, y tras soltar textos y serializados el proceso vuelve a +10,9 MB. Ocurre en el primer arranque, cuando alguna lista cambia (hoy 4 cambiaron el 27 de noviembre a las 17:01) y cada 24 h solo si cambia algo. No es memoria sostenida, pero en un equipo al 92 % de carga ese pico de 40 MB extra sí empuja al sistema.
- Instalar un juego nuevo (soltar el viejo) en el hilo de interfaz: 0,38 ms. No es un riesgo de lag.
- Hoja cosmética y guion por host, con los 154 guiones de uBlock Origin ya cargados: primera vez 0,37 a 0,85 ms; repetida, 1,6 a 2,3 µs (caché por host). Corre en el hilo de interfaz en cada `DOMContentLoaded`. Bajo un cuadro de 16 ms por mucho.
- La prueba corre en perfil de prueba optimizado (el `[profile.dev]` del workspace ya optimiza); la cifra de datos no cambia con el perfil release.

### 3.2 No medido: el resto (estimación)

98 MB menos 15 de motores deja unos **83 MB** que no son de las listas. Referencia: en v0.1 el proceso propio (con 3 listas, aún sin avatares, menús propios ni contextos) estaba en 52,7 MB sin pestañas y 56,9 con 15. De esos 41 a 45 MB que subió desde entonces, el escudo explica a lo sumo 10 (7 listas en vez de 3, más los recursos de uBlock Origin); quedan unos **30 MB sin explicar**. Candidatos, sin cifra todavía:

1. Destino de dibujo Direct2D (`ID2D1HwndRenderTarget` por hardware en `crates/tn-shell/src/paint.rs:255`): la memoria del controlador de gráficos Intel en modo usuario es comprometida en el proceso, y crece con el área de la ventana (el cálculo anterior, 8 MB a 1920x1080, es de v0.1 y no incluía el buffer de retención `RETAIN_CONTENTS`). Una ventana maximizada a 125 o 150 % puede pasar de 2 000 x 1 100 píxeles físicos.
2. Cada menú propio abre su propio `ID2D1HwndRenderTarget` (`crates/tn-shell/src/menu.rs:1379`), igual que el selector de persona (`crates/tn-shell/src/gate.rs:416`), el diálogo y los paneles. Si algún destino no se suelta al cerrar, la memoria sube con el uso.
3. Mapas de bits de íconos y avatares (`ferrav`, 120 px por avatar, `crates/tn-shell/src/avatar.rs:21`), caché de íconos de sitio (128 servidores, `crates/tn-app/src/favicon_cache.rs:14`), disposiciones de DirectWrite por título de pestaña (S5).
4. Un hilo `almacen` y su conexión SQLite abierta (sin `PRAGMA cache_size`, por defecto 2 MB por conexión; `crates/tn-store/src/*.rs` no fija nada) y las sentencias preparadas en caché (`prepare_cached`, decenas).
5. Mapeo del ejecutable (6,1 MB de `exeBytes` en la línea base), DLL de Windows (d2d1, d3d11, dwrite, dcomp, webview2 loader) y las pilas de los hilos. Es memoria que cualquier programa gráfico paga.

Como la hipótesis 1 y la 2 dependen de algo vivo, este es el experimento de la sección 7 (E1 y E2).

## 4. Proceso GPU: 458 MB

### 4.1 Cómo se ocultan las vistas (revisión de código)

| Caso | Qué hace el código | Veredicto |
|---|---|---|
| Cambio de pestaña (`crates/tn-app/src/app.rs:2166` `sync_active`) | La nueva se muestra y se pone en nivel normal; la anterior se oculta al final con `set_visible(false)` (`:2229`) y luego `set_low_memory(true)` (`:2232`) | Correcto. La vista de la pestaña nueva no queda con hueco |
| Vista nueva de una pestaña de fondo (`on_view_created`, `:1952`) | `place(&view, is_active && !minimized)` (`:1985`), es decir `SetIsVisible(false)` apenas nace, y `set_low_memory(true)` si no es la activa (`:2032`) | Correcto. Pero ocurre **después** de crearse: la vista nace visible por defecto en WebView2 y se oculta en el mismo turno del hilo de interfaz, sin que pinte |
| Ventana minimizada (`on_minimized`, `:2123`) | Oculta y baja la memoria solo de la activa (las otras ya lo estaban) | Correcto |
| Pestañas suspendidas | `TrySuspend` por la política (`crates/tn-tabs/src/memory.rs`); al activar, `resume()` y después `set_low_memory(false)` siempre | Correcto. Suspender libera RAM de la página, no compromiso (línea base: 832,8 contra 937,8 privada, 831 contra 1 406 de trabajo) |
| Tamaño de las ocultas | `layout()` (`:2700`) solo ajusta la activa; `place` da el tamaño vigente al activar | Correcto: no despierta páginas ocultas |
| Otras ventanas (contextos) | Cada contexto es otro proceso `tecnonav.exe` con su propia pestaña activa visible. No se oculta sola si queda tapada: depende de la oclusión nativa del motor | Hallazgo H-G5 abajo |
| Descarga | `discard_tab` suelta la vista (`:2654`). Bajo presión crítica el plazo es 30 min / 4 = 7,5 min (ajustes del dueño: `descartar_tras_segundos` 1 800, `suspender_tras_segundos` 600) | Suspender mantiene la memoria comprometida; solo descartar la libera. Cambiar esto es política de memoria (PUERTA) |

No se encontró una vista oculta que quede visible ni un `SetIsVisible(true)` fuera de `place`. Ningún caso del código mantiene visibles las vistas de pestañas inactivas.

### 4.2 Hipótesis, de mayor a menor impacto esperado

Todas son comprobables y ninguna cambia código; las pruebas de GPU requieren ventana viva.

- **H-G1 (alta): tamaño y escala de la ventana.** Las mediciones previas usan ventana de 1280x800 a escala 100 %. El dueño usa la ventana real, probablemente maximizada y con escala de 125 o 150 %. La GPU integrada reserva superficies de composición y mosaicos de trama proporcionales a los píxeles físicos de la vista visible. De 130 a 200 MB a 458 MB es plausible solo por área (2,3 a 2,5 veces más píxeles). Confirma: E3.
- **H-G2 (alta): contenido de las pestañas.** Un video 1080p ya fija 170 MB (R13); YouTube, mapas o páginas con canvas o WebGL en la pestaña activa o en otra «audible» (protegida de suspender, `memory_infos` `:2593`) suman. Con la comparación de la sección 7, Brave con el mismo conjunto debe marcar parecido. Confirma: E3 y E4.
- **H-G3 (media): presión del sistema.** Con 2 GB libres, el controlador gráfico comprime y fragmenta más; el GPU no recorta su conjunto de trabajo mientras trabaja. Confirma: repetir E3 con Brave cerrado.
- **H-G4 (media): superficies de vistas ocultas que no se liberan.** R13 mostró que un video tapado baja de 170 a 73 MB. Con 6 pestañas ocultas el comportamiento no está medido. Confirma: E5 (cuántas pestañas ocultas, GPU en cada paso).
- **H-G5 (baja): segunda ventana (contexto).** Si el dueño tiene dos ventanas abiertas, dos pestañas activas se componen a la vez. El registro dice `ventana del contexto 1`, así que probablemente es una sola, pero hay que confirmarlo (E3 lo anota).
- **H-G6 (baja): el destino Direct2D de la interfaz** vive en el mismo adaptador. Su parte es mucho menor que la de las páginas.

Lo que no sirve: bajar `MemoryUsageTargetLevel` de la activa (afecta renderers, no el GPU) y banderas de GPU (prohibidas por la regla 13).

## 5. Lag a 60 Hz

### 5.1 Lo que dicen los registros del dueño

Del 26 y 27 de noviembre (`%LOCALAPPDATA%\TecnoNav\logs\tecnonav.log`, 490 líneas, solo lectura):

- «evento lento: tipo=interfaz ms=…» de 314 ms a 6 191 ms, cada vez acompañado de «mensaje lento: id=0x8001» (`WM_WAKE`). Del 26 al 27 hay más de 40.
- «mensaje lento: id=0x00a1» (`WM_NCLBUTTONDOWN`, 297 a 1 629 ms), «0x0205» (`WM_RBUTTONUP`, 332 ms a **8 241 ms**) y «0x0105» (`WM_SYSKEYUP`, 707 y 872 ms).
- La versión instalada (1.5.2 y 1.6.0 del dueño) imprime «evento lento: tipo=interfaz ms=…» **sin el nombre del evento**; el código actual sí lo imprime (`crates/tn-app/src/app.rs:799`, `shell_event_name`).

Lectura, con la salvedad de que falta el nombre del evento: la gran mayoría son **falsos positivos de tiempo modal**, no bloqueos:

- `0x00a1` y `0x0205` son clics en la barra de título o clic derecho. Windows entra en un bucle modal de mover y dimensionar la ventana, o el menú propio abre su bucle (`crates/tn-shell/src/menu.rs:1275` `run_loop`, con su `GetMessageW` propio en `:1281`), y el `DispatchMessage` que mide `run_message_loop` (`crates/tn-shell/src/window.rs:4254`) no regresa hasta que la persona suelta el ratón o cierra el menú. Los 8 241 ms son un menú abierto 8 segundos.
- Los `0x8001` («tipo=interfaz») son el mismo caso con un evento de la interfaz que abre un menú o un diálogo dentro del manejador: `on_context_menu` → `pick_context` (`app.rs:2326`, `window.rs:3975`), menús de marcadores, menú de pestaña (`window.rs:2087`) y los diálogos de `crates/tn-shell/src/dialog.rs:478` corren su bucle modal dentro de `on_shell`. Mientras el menú está abierto el reloj de «evento lento» sigue corriendo.
- Las ráfagas del 26 a las 18:56 a 18:57 (de 957 a 5 425 ms, una cada 5 a 10 s) coinciden con alguien abriendo y cerrando menús, no con una página.
- No hay línea «filtro lento», ni «cambio_de_pestaña:», ni «cortina cortada» en el registro. El filtro de red (alarma siempre activa, `tn-webview/src/lib.rs:1289`), el cambio de pestaña (`EngineTimes`, `app.rs:181`) y la cortina no han tenido eventos por encima de su umbral. La cortina dibuja a 60 Hz sincronizada con el escritorio: 46 cuadros en 760 a 774 ms, intervalo máximo 18 a 23 ms.

Qué falta para cerrarlo: el nombre del evento (próxima compilación) y, para lo modal, excluir del cronómetro el tiempo de los bucles anidados. Propuesta P1 abajo.

### 5.2 Hipótesis de lag, de mayor a menor impacto esperado

- **H-L1 (alta): presión de memoria del sistema.** 85 a 94 % de carga en cada sesión, páginas con 1,4 GB fuera de RAM (sección 2). Cada pestaña que se activa debe leer de vuelta su memoria (`resume()` más `set_low_memory(false)`, `app.rs:2197` y `:2150`); cada llamada COM al proceso del navegador (`SetIsVisible`, `SetBounds`, `MoveFocus`) puede esperar a que ese proceso vuelva de la paginación. Ese costo está medido por `EngineTimes` (`cambio_de_pestaña: reanudar=… memoria=… ubicar=… foco=…`), pero solo se imprime si el evento pasa de 250 ms. Confirma: E6 (con y sin Brave abierto) y la salida de `Resource Monitor` (fallos graves por segundo).
- **H-L2 (alta): las animaciones de la interfaz no van a 60 cuadros.** `FRAME_MS = 16` con comentario «unos 60 por segundo» (`window.rs:167`), pero el temporizador es `SetTimer` (`window.rs:946`) y `WM_TIMER` solo se entrega al ritmo del reloj de Windows (15,6 ms): 16 ms cae en dos pasos, unos 31 ms (el propio comentario de `window.rs:105` y de `:170` lo dice). Medido en el repositorio: «unos 40 cuadros por segundo» (`2026-11-24_lote0.md`, `2026-11-24_lote6.md`) y 31 con el giro de carga (decisión del dueño, `plan.md` 2.39). Las animaciones del tema, del resaltado al pasar el ratón (160 ms), del indicador de pestaña activa (200 ms) y del desplazamiento (160 ms) duran de 5 a 6 cuadros a 31 fps: se ven escalonadas en una pantalla a 60 Hz. Solo la cortina usa el bucle `DwmFlush` sincronizado. El dibujo además presenta sin esperar al retrazo (`D2D1_PRESENT_OPTIONS_IMMEDIATELY`, `paint.rs:265`): es deliberado (R2), pero deja el ritmo en manos del temporizador. Confirma: E7. El cambio posible (llevar el bucle de la cortina a todas las animaciones) toca `tn-shell` y lo visual: PUERTA, con `presupuesto.ps1 -Rapido`.
- **H-L3 (media): el filtro de red retiene cada petición hasta que el hilo de interfaz responde.** `register_resource_filter` usa el patrón `*` con todos los contextos y todos los orígenes (`tn-webview/src/lib.rs:772-795`): cada petición de cada pestaña, también las de pestañas ocultas, trabajadores y marcos hijos, espera al hilo de interfaz (memoria «Hilo de interfaz sin esperas»). El costo del manejador es pequeño (6,6 ms por navegación de eltiempo, 366 µs el pico por petición), pero el **tiempo en cola** antes de que el manejador corra no está medido: si el hilo está en un bucle modal (menú abierto), dibujando o en un `WM_SIZE`, las peticiones de todas las pestañas esperan. Con muchas pestañas de fondo que sondean (anuncios, noticias en vivo) el hilo se despierta cientos de veces por segundo. Confirma: E8.
- **H-L4 (media): fluidez de las páginas depende del motor y la GPU, no del código propio.** Desplazamiento y video los pinta el proceso GPU de WebView2. Con GPU integrada bajo presión de memoria (H-G3), Chromium baja la calidad de trama. Brave comparte esta condición, así que la comparación justa (sección 7) separa lo propio de lo del equipo.
- **H-L5 (baja): cosas que sí corren en el hilo de interfaz pero son baratas.** Medidas arriba o en informes: instalar motores 0,38 ms; hoja y guion cosmético 0,4 a 0,9 ms la primera vez; cuadro de la interfaz 0,41 a 0,96 ms.

### 5.3 Sitios del código con riesgo de bloquear más de un cuadro (16 ms) en el hilo de interfaz

Ninguno tiene hoy evidencia de bloqueo. Se listan por si E6 y E8 encuentran algo.

| # | Dónde | Qué puede esperar | Riesgo |
|---|---|---|---|
| 1 | `crates/tn-webview/src/lib.rs:1242-1306` manejador de `WebResourceRequested` | Cada petición hace 3 a 4 llamadas COM (`Request`, `Uri`, `ResourceContext`, `Source` la primera vez) más `check_request`. Cualquier retraso se multiplica por el número de peticiones de todas las pestañas | Medio, por volumen; el pico medido es 366 µs |
| 2 | `crates/tn-app/src/app.rs:2166` `sync_active`: `reanudar`, `memoria`, `ubicar`, `foco`, `ocultar`, `memoria_oculta` | Llamadas COM síncronas al proceso del navegador; con el proceso paginado (H-L1) cada una puede tardar decenas de ms. Se cronometran en `EngineTimes` pero solo se registran sobre 250 ms | Medio bajo presión de memoria |
| 3 | `crates/tn-app/src/app.rs:2440` `run_memory_policy` → `act_on_memory` | Un `TrySuspend` o `set_low_memory` por pestaña en la misma pasada; con 10 pestañas, 10 llamadas síncronas seguidas | Bajo a medio |
| 4 | `crates/tn-webview/src/lib.rs:741-755` lectura del ícono (`IStream`, hasta 1 MB, `FAVICON_LIMIT`) | `Read` de un flujo que sirve el navegador; bloquea hasta que llegue | Bajo (íconos de 1 a 5 KB); no medido |
| 5 | `crates/tn-app/src/app.rs:2312` `Registry::load` | Lectura de `personas.json` en el hilo de interfaz al abrir el selector de contexto. Archivo pequeño (508 bytes) | Bajo; es disco con espera, el patrón que la memoria «Hilo de interfaz sin esperas» prohíbe |
| 6 | `crates/tn-shell/src/menu.rs:1281`, `dialog.rs:478`, `window.rs:3975` | Bucles modales anidados dentro de un manejador de eventos de la interfaz. Mientras están abiertos, `drain` y por tanto todos los eventos del motor (título, favicon, navegación) de todas las pestañas esperan al siguiente `WM_WAKE` que el bucle del menú despacha | Bajo: la persona está mirando el menú; pero explica los «eventos lentos» |
| 7 | `crates/tn-shell/src/window.rs:1071` y `:1075` cortina: `UpdateWindow` y `DwmFlush` (hasta 100 ms por cuadro, `CURTAIN_FLUSH_LIMIT`) | Espera deliberada al compositor del escritorio durante 0,77 s al cambiar de tema | Aceptado (cortina cortada si pasa de 100 ms) |
| 8 | `crates/tn-shell/src/window.rs:2661` `on_paint` | `BeginDraw`/`EndDraw` presentan el área cliente entera aunque se dibuje un trozo (R2: «lo que queda es presentar la superficie»). El costo depende del estado de la GPU y crece con el tamaño de la ventana | Medio en ventanas grandes con GPU integrada; no medido a 1920x1080 |
| 9 | `crates/tn-shield/src/loader.rs:108` `run`, `Engines::from_serialized` y el armado (237 ms) | Corren en el hilo de listas, no en el de interfaz. Solo compiten por memoria y CPU: el pico de 57 MB de la sección 3 | Bajo para el hilo; medio para la memoria en un equipo al 92 % |

El umbral de 250 ms de `SLOW_MESSAGE_MS` (`window.rs:129`) y de `SLOW_EVENT` (`app.rs:81`) oculta todo lo que está entre 16 y 250 ms, que es justo lo que se siente como lag. No hay hoy un número que diga cuántos mensajes pasan de 16 ms.

## 6. Propuestas (no hechas aquí)

Ordenadas por valor frente a riesgo. Ninguna se aplicó: tocan `tn-shell`, `tn-app` o política, y la regla 13 pide `presupuesto.ps1 -Rapido` y prueba visual.

- **P1. Medir lo que hoy no se ve.** Con `TECNONAV_PERF=1`, contar mensajes del bucle principal por encima de 16 ms (histograma 16, 32, 64, 128, 250+) y no sumar el tiempo que pasa dentro de un bucle modal (menú, diálogo, mover o dimensionar). Una línea cada 60 s o al cerrar, solo cifras y tipo de mensaje. Sin hilos ni temporizadores nuevos. Con esto los «eventos lentos» dejan de confundir y H-L1 y H-L3 se miden sin adivinar. Tamaño pequeño; vive en `tn-shell/src/window.rs` (pide `-Rapido`).
- **P2. Animaciones a 60 cuadros.** Reusar el bucle sincronizado con el escritorio de la cortina (`WM_CURTAIN_FRAME`, `DwmFlush`) para los resaltados y el indicador de pestaña mientras duran (ya se apaga al terminar, sin sondeo). Cambia lo visual (más fluido): decisión del dueño. Costo: 1 cuadro de interfaz cada 16,7 ms durante 160 a 200 ms; reposo igual.
- **P3. Presión de memoria: suspender no es descargar.** Bajo presión crítica, las suspendidas siguen comprometidas hasta descartarse a los 7,5 min. Una política que descarte antes bajo carga ≥ 90 % bajaría lo privado, a costa de recargar la pestaña. Es política de memoria: PUERTA y cifra de `presupuesto.ps1` antes y después.
- **P4. Pico del armado de listas.** 57 MB transitorios al reconstruir. Podría limitarse a pedirlo con la presión del equipo en Normal o leer las listas una a una. Solo vale la pena si E1 muestra que el pico empuja al sistema.
- **P5. Nombre del evento en el registro.** Ya está en el código; basta repartir la versión nueva al dueño para que el registro diga qué evento fue.

## 7. Plan de medición para la sesión principal

Reglas: una medición a la vez, sin compilar en paralelo (memoria «No compilar en paralelo»), ventana fuera de pantalla y sin foco, `TECNONAV_DATOS` apuntando a una carpeta de pruebas (por ejemplo `D:\TECNONAV-BUILD\datos-prueba\escudo-fuerte`), nunca el perfil real. Las mediciones largas las corre el dueño (memoria «Mediciones largas a mano»). Cada informe lleva versión del runtime y del commit.

Antes de empezar: construir release una sola vez (`cargo build -p tn-app --release` vía `cargo-turno.ps1`), cerrar Brave y cualquier otro navegador, y anotar la RAM libre (`(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory`).

| ID | Qué | Cómo | Número que confirma | Número que descarta |
|---|---|---|---|---|
| E1 | Cuánto de los 98 MB propios son del escudo | `scripts\desglose.ps1 -Datos <carpeta A> -Espera 90 -Muestreo 20`, donde A es una copia de `escudo-fuerte` y B es la misma sin la carpeta `escudo\` y sin red (cortar el Wi-Fi o `Disable-NetAdapter` solo si el dueño lo autoriza; si no, copiar solo `easylist.txt` y `easyprivacy.txt` con su `estado.txt`). Fila «propio» | `privada(A) − privada(B)` cerca de 15 MB (lo medido en 3.1): el resto es de otro lado | Una diferencia de más de 30 MB: el motor real pesa más que el de la prueba (tablas a pedido o fragmentación del montón) |
| E2 | Dónde nacieron los 41 MB de crecimiento de `tecnonav.exe` | Bisección con los portables ya hechos: `desglose.ps1 -Exe D:\TECNONAV-BUILD\entrega\TecnoNav-<versión>-<fecha>\tecnonav.exe -Datos <carpeta limpia>`, versiones 1.0.0, 1.2.0, 1.4.0, 1.5.2 y 1.6.0, mismo script, 45 s + 20 s. Primero la fila «propio» | El salto de más de 10 MB entre dos versiones señala el cambio (menús, avatares, contextos, listas de uBlock Origin) | Subida lineal sin saltos: es la suma de varias piezas pequeñas (DLL y destinos de dibujo) |
| E3 | GPU contra tamaño y escala de ventana | `D:\TECNONAV-BUILD\auditoria-fable\lib.ps1` `Start-Nav` acepta ancho y alto: abrir 6 pestañas (las de `comparar-brave.ps1`) con 1280x800, 1920x1080 y 2560x1440. Para la escala, repetir 1920x1080 con la escala de Windows a 125 % y 150 % (el dueño lo cambia; hay que volver a abrir la sesión). Fila `gpu-process` de `desglose.ps1`, más los contadores `\GPU Process Memory(pid_<pid>*)\Shared Usage` | La privada del GPU crece cercana a los píxeles físicos: 458 MB con 1920x1080 a 150 % o parecido | GPU igual (130 a 200 MB) a cualquier tamaño: la causa es el contenido (E4) o la presión (E6) |
| E4 | GPU por contenido | Mismo tamaño, tres corridas: (a) las 6 páginas de `comparar-brave.ps1`, (b) lo anterior sin la pestaña de video, (c) solo la página de video (`presupuesto.ps1` escenario `video`, o `auditoria-fable\video.ps1`) | La pestaña con video aporta 100 MB o más | Con y sin video, la diferencia queda en menos de 20 MB |
| E5 | Vistas ocultas y GPU | `auditoria-fable\fugas.ps1 -Ciclos 30` ya abre y cierra pestañas; añadir la muestra de GPU tras cada pestaña oculta nueva (1, 3, 6, 9 ocultas). `presupuesto.ps1` escenario `video-oculto` para el caso tapado | GPU crece con el número de ocultas | GPU plana: las ocultas liberan sus superficies |
| E6 | Presión de memoria contra lag | Con el dueño: medir `Get-Counter '\Memory\Pages/sec','\Memory\Available MBytes'` durante 60 s de uso normal con Brave abierto y con Brave cerrado, y registrar `TECNONAV_PERF=1` (cuadros de la interfaz y, tras P1, mensajes sobre 16 ms) en los dos casos. Pasos: abrir 6 pestañas, cambiar entre ellas 20 veces, desplazar una página larga | Con Brave abierto, páginas por segundo por encima de 1 000 y mensajes lentos o cambios de pestaña sobre 50 ms; con Brave cerrado desaparecen | Iguales con y sin Brave: la causa no es la memoria del equipo |
| E7 | Cuadros reales de las animaciones de la interfaz | `$env:TECNONAV_PERF = '1'` y ventana viva (la oclusión frena temporizadores en una ventana tapada). Provocar resaltados pasando el ratón de forma continua por la barra de pestañas durante 30 s (`SetCursorPos` en bucle) y leer las líneas «dibujo de la interfaz: cuadros=60 …» del registro: segundos entre líneas dan los cuadros por segundo. Control: el cambio de tema da «cortina: 46 cuadros en 764 ms» | Entre 30 y 45 cuadros por segundo en los resaltados contra 60 de la cortina | Cerca de 60 en los resaltados: el problema no es el temporizador |
| E8 | Tiempo en cola de las peticiones | `TECNONAV_PERF=1` ya suma el costo del manejador. Para el tiempo hasta cargar: el guion de ahorro del escudo (`2026-11-27_ahorro-escudo.md`: protocolo de depuración, 15 sitios, `Page.loadEventFired`), con el escudo activo y con los 15 sitios en pausa (el filtro sigue registrado). Comparar contra Brave con el mismo conjunto. También medir con una segunda pestaña cargando un sitio pesado | Carga mayor que en Brave en sitios con muchas peticiones (infobae, pulzo), crece al abrir otra pestaña | Cargas iguales o menores que Brave: el filtro de red no limita |
| E9 | Fluidez real de desplazamiento y rAF | Ventana viva en pantalla 30 s por navegador (el dueño). `cdp.mjs`/protocolo de depuración: `Input.synthesizeScrollGesture` 20 veces sobre una página larga mientras se registra `requestAnimationFrame`: intervalos medios, p95 y fotogramas con más de 20 ms. Mismo sitio y mismo tamaño en TECNO NAV y Brave, con la misma carga del sistema | TECNO NAV con más fotogramas lentos que Brave a igualdad de condiciones | Mismos números: el lag es del equipo o del sitio, no de TECNO NAV |

Qué decide qué: si E3 confirma el tamaño y E4 el video, el GPU de 458 MB no es un defecto y se explica al dueño con su propio desglose. Si E6 confirma la presión, la respuesta honesta es que el equipo está al límite y P3 es la palanca, no el código. Si E7 confirma 31 a 40 cuadros, P2 es el cambio con efecto visible directo en «no va a los Hz máximos».

### Comparación justa con Brave (regla 12)

Nada se promete sobre consumo sin cifra de `scripts\comparar-brave.ps1`. Procedimiento para esta pregunta:

1. Cerrar el Brave de uso diario antes de medir (si no, se suma a la memoria libre del equipo y mueve todas las cifras). Si el dueño quiere medir con su Brave abierto, es una segunda serie aparte y se rotula así.
2. `.\scripts\comparar-brave.ps1 -Tabs 6 -WaitSeconds 45 -SampleSeconds 20 -Runs 3 -BraveNoOcclusion` y la misma con `-Tabs 15`; después `-Minimized`. Informe y JSON en `docs/mediciones/`.
3. Para el caso del dueño (equipo cargado), repetir `-Tabs 6 -Runs 3` con Brave en su sesión normal pedida por el propio dueño, y anotar la RAM libre al empezar cada corrida.
4. Comparar cada fila de `gpu-process` de TECNO NAV contra la de Brave a **igual tamaño de ventana**: el informe usa `-Width` y `-Height` del lanzador, hay que fijarlos igual en los dos y no dejar que la ventana de Brave sea distinta.
5. La comparación debe separar: privada y trabajo del árbol, proceso GPU, proceso propio (donde Brave no tiene equivalente: `tecnonav.exe` frente a la parte de interfaz que en Brave va en el proceso del navegador), CPU en reposo.
6. Lo que aún no hay y se necesita para el cuadro de fluidez: E9 (rAF y desplazamiento). La memoria y la CPU no dicen nada de los Hz.
7. No se afirma «más liviano» ni «más fluido» hasta tener la cifra firme de `-Completo`. Lo que hoy se puede decir con respaldo: 36 a 49 % de la privada de Brave con 15 pestañas y 22 % de su CPU en reposo (`2026-11-24_1031-brave.md`, 1 corrida, runtime 158).

## 8. Resumen

1. `tecnonav.exe`: los motores del escudo pesan unos **15 MB** en régimen y 57 MB en el pico del armado. No explican los 98 MB. Unos 30 MB siguen sin explicar (dibujo, menús, íconos, SQLite, DLL): E1 y E2.
2. GPU: el código oculta bien las vistas; no se encontró ninguna que quede visible. Las mediciones previas son de ventana pequeña y escala 100 %; la causa más probable de los 458 MB es el tamaño y la escala de la ventana real más el contenido (video): E3, E4.
3. Lag: los «eventos lentos» del registro (de 0,3 a 8,2 s) son en su gran mayoría tiempo de menús y mover ventana, no bloqueos; faltaba el nombre del evento y el código nuevo lo trae. Las dos causas reales más probables son la presión de memoria del equipo (85 a 94 % de carga) y que las animaciones de la interfaz van a 31 a 40 cuadros en una pantalla de 60 Hz (el temporizador de Windows no da 16 ms): E6 y E7. Ningún sitio del código mostró un bloqueo de más de un cuadro, pero el umbral de 250 ms del registro impide verlo: P1.

## Cómo repetir lo medido aquí

```powershell
cd D:\TECNONAV-BUILD\wt\e6-consumo   # o la rama integrada
$env:TECNONAV_ESCUDO = 'D:\TECNONAV-BUILD\datos-prueba\escudo-fuerte\escudo'
.\..\cargo-turno.ps1 test -p tn-shield -- --ignored medir_memoria_motores --nocapture
.\..\cargo-turno.ps1 test -p tn-shield -- --ignored medir_pico_reconstruccion --nocapture
```

Cada prueba va en su propio proceso: no se corren juntas, porque la segunda vería la memoria de la primera.

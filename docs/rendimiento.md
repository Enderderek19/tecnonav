# Rendimiento: presupuesto y reglas

TECNO NAV se vende por ser liviano. Este documento fija cómo se mide, qué cifras no se pueden empeorar y qué se revisa en cada cambio, para que la optimización no se pierda con el desarrollo. Regla 13 de `CLAUDE.md`. Origen: auditoría del 2026-11-23 (informe en la sesión de ese día; resumen en `docs/plan.md`, tareas 2.16 a 2.22).

## Cómo se mide

| Guion | Qué hace | Cuándo |
|---|---|---|
| `scripts\presupuesto.ps1 -Rapido` | Sin Brave: arranque, 6 pestañas y reposo, una corrida. Compara contra `docs/mediciones/linea-base.json`; un escenario que se pasa de la tolerancia se completa a 3 corridas y falla si su mediana también se pasa | Antes del commit de un cambio que toque `tn-webview`, `tn-shield`, `tn-tabs`, `tn-shell`, el cableado de `tn-app` o las dependencias |
| `scripts\presupuesto.ps1 -Completo` | Todos los escenarios, 3 corridas con mediana, contra Brave | Cierre de etapa, antes de repartir un ejecutable, al cambiar la versión del runtime de WebView2 |
| `scripts\presupuesto.ps1 -FijarLineaBase` | Escribe la línea base | Solo tras PUERTA Presupuesto, con su fila en `docs/decisiones.md` |
| `scripts\comparar-brave.ps1` | Informe contra Brave en `docs/mediciones/` (Markdown y JSON) | Antes de cualquier afirmación pública de consumo (regla 12) |
| `scripts\medir-banderas.ps1` | Las banderas de la tabla, una por una contra el motor sin banderas, 3 corridas | Al cambiar la versión mayor del runtime de WebView2 o antes de proponer una bandera |
| `scripts\desglose.ps1` | Memoria privada, conjunto de trabajo y CPU por tipo de proceso | Para investigar de dónde sale una cifra |

Reglas de la medición:

- Siempre se informan las dos memorias: privada (compromiso) y conjunto de trabajo (RAM física, la que ve el Administrador de tareas). Suspender y bajar la memoria de una vista mueven sobre todo la segunda.
- Cada informe lleva la versión del runtime de WebView2, la de Brave, el commit y el tamaño del ejecutable. El runtime se actualiza solo: sin su versión no se distingue una regresión propia de una del motor.
- Las mediciones las corre la sesión principal, una a la vez, sin compilaciones en marcha. Dos mediciones simultáneas se falsean entre sí.
- Con `TECNONAV_PERF=1` el registro trae, solo con cifras, el coste del filtro por navegación del marco principal y el del dibujo de la interfaz (una línea cada 60 cuadros: media y máximo en microsegundos). El primer bloque incluye crear el destino de dibujo (unos 40 ms).
- Coste de la hoja del filtro cosmético por sitio: `cargo test -p tn-shield --release -- --ignored --nocapture medir_cosmetico`.
- Las ventanas se abren fuera de la pantalla y sin quitar el foco. Chromium puede frenar las páginas de una ventana tapada; por eso existe la corrida de validación con Brave sin detección de ventanas tapadas (`-BraveNoOcclusion`).

## Presupuesto por escenario

Tolerancias contra la línea base: memoria +5 %, CPU en reposo +0,05 puntos del equipo, procesos +1, tiempos +10 % o +30 ms, lo que sea mayor (el guion sondea la ventana cada 25 ms). Firme en todos los casos: `tecnonav.exe` en reposo gasta 20 ms de CPU o menos en 20 s.

| Escenario | Cómo se toma | Objetivo de la versión 1 |
|---|---|---|
| Arranque | Perfil ya usado, sin argumentos. Tiempo hasta ventana visible, memoria y procesos a los 10 s | Provisional: ventana en 500 ms o menos, 300 MB privados o menos |
| 1 pestaña | Una página, 45 s de espera, 20 s de muestreo | 90 % o menos de la memoria privada de Brave |
| 6 pestañas | Las seis direcciones del informe, 45 s + 20 s | 80 % o menos de Brave. Medido el 2026-11-23, 3 corridas con perfil usado, contra Brave sin detección de ventanas tapadas: 90 % de la privada, 85 % del conjunto de trabajo y 47 % de la CPU (`docs/mediciones/2026-11-23_1756-brave.md`) |
| 6 con suspendidas | Igual, con suspensión a 30 s; muestreo a los 2 min | Conjunto de trabajo en 65 % o menos del de 6 pestañas |
| 15 pestañas | 15 direcciones, política por defecto | 70 % o menos de Brave (meta S9 de `docs/spec.md`). Medido el 2026-11-24, 1 corrida, runtime 158, contra Brave sin detección de ventanas tapadas: 49 % de la privada, 53 % del conjunto de trabajo y 22 % de la CPU (`docs/mediciones/2026-11-24_1031-brave.md`) |
| Reposo visible | 6 pestañas tras 60 s de quietud | Árbol en 0,25 % o menos del equipo (provisional) |
| Reposo minimizado | 6 pestañas con la ventana minimizada | Árbol en 0,05 % o menos (provisional) |
| Cierre | 6 pestañas, 45 s de espera, sin muestreo; mide cuánto tarda en salir `tecnonav.exe` y en quedar vacío el árbol tras el cierre normal de la ventana | Tiempo hasta árbol vacío no mayor que el más grande entre la línea base +20 % y la línea base +250 ms; `tecnonav.exe` solo se informa |
| Video | Página local con un video VP9 de 1080p en bucle y en silencio, 30 s de espera, 20 s de muestreo | Tolerancias normales contra la línea base. Si el título de la ventana no empieza con «video reproduciendo», aviso: el video no arrancó y la cifra no sirve |
| Video oculto | Igual que Video, pero tras la espera se abre una pestaña nueva encima de la página (clic en «+» enviado a la ventana, sin mover el cursor) y se aguardan 15 s antes de muestrear | Tolerancias normales; mide que el video tapado deje de trabajar |
| Video minimizado | Igual que Video, con la ventana minimizada y 30 s de espera antes de muestrear | Tolerancias normales; mide que el video de una ventana minimizada deje de trabajar |
| Giro de carga | Una pestaña que apunta a un puerto local (127.0.0.1:18556) que acepta la conexión y nunca responde, de modo que queda cargando; 10 s de espera, 20 s de muestreo | `tecnonav.exe` con 400 ms de CPU o menos en 20 s: es el costo del indicador de carga, y mientras quede bajo ese tope no se ataca R2 (criterio del lote 0) |

Límites firmes de todos los escenarios, sin necesidad de línea base: cero avisos de proceso caído en el registro de la prueba y cero procesos forzados al cerrar. Los escenarios de video usan Big Buck Bunny (Blender Foundation, CC BY 3.0), que `presupuesto.ps1` baja a la carpeta de trabajo y verifica con SHA-256; nunca se guarda en el repositorio. Ese video no trae pista de sonido, y Chromium pausa por sí solo un video sin sonido que queda oculto. Por eso «Video oculto» y «Video minimizado» miden que ese caso no trabaje, no un video con audio de fondo (música o una llamada). Para el caso con audio sigue `D:\TECNONAV-BUILD\auditoria-fable\video.ps1`, que no es parte del presupuesto. Los escenarios nuevos corren solo con `-Completo`; `-Rapido` sigue con arranque, 6 pestañas y reposo.

Los objetivos provisionales se reemplazan por la línea base real en cuanto exista la mediana de 3 corridas.

## Lista de verificación por cambio

Si todas son "no", basta `scripts\check.ps1`:

1. ¿Añade o cambia un temporizador, un hilo, un `sleep` o un bucle de espera? Va a la tabla "Despertadores" con su condición de apagado.
2. ¿Corre algo por petición, por evento de página o por cuadro? Sin reservas de memoria ni disco en ese camino, o con la cifra que lo justifique.
3. ¿Repinta la interfaz o toca una vista web sin que cambie nada visible? Se compara antes de invalidar o de llamar al motor.
4. ¿Sigue trabajando algo que no se ve (pestaña oculta, ventana minimizada)? Se oculta, se baja o se suspende.
5. ¿Añade una dependencia, un activo embebido o una bandera del motor? Puerta, con tamaño del ejecutable y memoria antes y después.
6. ¿Toca `tn-webview`, `tn-shield`, `tn-tabs`, `tn-shell` o el cableado de `tn-app`? `presupuesto.ps1 -Rapido` y su tabla en el cierre.

## Despertadores

Todo lo que puede despertar el proceso. `scripts\check.ps1` busca estos patrones en `crates\` y falla si aparece uno que no está aquí. Nada de sondeos periódicos: cada entrada dice cuándo se apaga.

| Patrón | Archivo | Qué es | Cuándo se apaga |
|---|---|---|---|
| `SetTimer(` | `crates/tn-shell/src/window.rs` | Temporizador de animación (16 ms con resaltados o cortina; 31 ms cuando solo gira un indicador de carga; solo con la ventana visible y algo animado a la vista), temporizador de un disparo de la política de memoria (con varias ventanas del mismo perfil sigue siendo uno solo: la política corre una vez para todas, arma el temporizador en la ventana actual y cancela el de las demás; también lleva la revisión de listas del escudo cada 24 h, así que con el navegador abierto siempre hay uno armado a 24 h como máximo; también lleva, solo con el gestor de contraseñas encendido (función `boveda`), el plazo del bloqueo por inactividad de la bóveda (solo con la bóveda abierta; con ella bloqueada no hay plazo) y el vaciado del portapapeles 30 s después de copiar (solo mientras haya algo copiado por el gestor): ambos entran al `min` de `run_memory_policy` vía `vault_timers` en `tn-app/src/app/passwords_flow.rs`, sin temporizador propio; por ahí va también, solo tras entregar una passkey al motor, el plazo de 30 s para quitarla si la página no la usó (`ARMED_TIME` en `tn-app/src/app/passkey_flow.rs`); y, solo mientras una pestaña oculta tiene un video flotante abierto, una nueva pregunta a su página cada 5 min, `PIP_RECHECK` en `tn-app/src/app/pip_flow.rs`); también, mientras una pestaña carga, una sola revisión a los 10 s de empezar (`LOAD_CHECK_AFTER` en `tn-app/src/app.rs`: giro sin aviso de fin y service worker trabado), temporizador de un disparo de la sesión (`SAVE_TIMER_ID`: 3 s tras el último cambio, tope de 30 s, solo con la sesión sucia) y reintento de dibujo de un disparo (`RETRY_TIMER_ID`: solo tras la segunda pérdida seguida del dispositivo gráfico, espera de 100 a 2000 ms) | Animación: al quedar quieta o al minimizar. Un disparo: tras disparar; la sesión y el reintento, también al cerrar. El reintento deja de armarse con el primer dibujo exitoso |
| `thread::Builder` | `crates/tn-shield/src/loader.rs` | Hilo que lee, baja y compila las listas del escudo al arrancar; el mismo hilo de un disparo vuelve a lanzarse cada 24 h con el navegador abierto (`start_refresh`), pregunta a cada servidor si su lista cambió y solo recompila si alguna cambió | Termina al entregar los motores, o sin entregar nada si ninguna lista cambió |
| `thread::Builder` | `crates/tn-app/src/update.rs` | Hilo de un disparo `actualizacion` (1.16.0) al abrir la ventana principal, como mucho una vez al día y solo con la actualización automática encendida y en una copia instalada: baja el anuncio firmado de GitHub Releases y, si hay versión nueva, su instalador | Termina al acabar la consulta o la descarga. Sin reintentos ni temporizador: la próxima consulta es en otra apertura, pasadas 24 h |
| `thread::Builder` | `crates/tn-app/src/session_file.rs` | Hilo de un disparo `guardar-sesion` por cada guardado normal de la sesión, para no esperar al disco en el hilo de interfaz (el cierre guarda en el hilo de interfaz) | Termina al escribir el archivo |
| `thread::Builder` | `crates/tn-app/src/registry_file.rs` | Hilo de un disparo `guardar-personas` cada vez que cambia `personas.json` (hoy, al crear un contexto desde el selector), para no esperar al disco en el hilo de interfaz; un guardado viejo no pisa a uno nuevo | Termina al escribir el archivo |
| `thread::Builder` | `crates/tn-app/src/context_window.rs` | Hilo de un disparo `abrir-ventana` cuando la persona abre otro contexto desde el selector o al arrancar se reabren las ventanas que quedaron abiertas: guarda `personas.json` si hace falta, escribe el boleto y lanza el proceso de esa ventana, sin esperar al disco en el hilo de interfaz | Termina al lanzar el proceso |
| `thread::Builder` | `crates/tn-app/src/settings.rs` | Hilo de un disparo `guardar-ajustes` por cada cambio de ajustes: desde la página de ajustes, el consentimiento de la primera ejecución, el tema elegido en la barra, la pausa del escudo y mostrar u ocultar la barra de marcadores (tema, privacidad, memoria, sitios en pausa, barra de marcadores): escribe `ajustes.json` sin esperar al disco en el hilo de interfaz. Las escrituras van de una en una y una vieja no pisa a una nueva de su clase | Termina al escribir el archivo |
| `thread::Builder` | `crates/tn-app/src/persona_gate.rs` | Hilo de un disparo `abrir-persona` por cada clave que se escribe en el selector de persona: verifica con argon2id (decenas de milisegundos) fuera del hilo de interfaz y despierta la ventana | Termina al verificar; solo existe con el selector a la vista |
| `setTimeout` (página) | `crates/tn-pages/assets/historial.js` | Espera de 250 ms entre teclas del buscador del historial antes de pedir la lista; cada tecla cancela la anterior | Solo mientras se escribe; no queda nada vivo en reposo |
| `setTimeout` (página) | `crates/tn-webview/src/night.js` | Un repaso 1,5 s después de cargar, solo con el modo nocturno puesto, para las páginas que se arman solas; cada carga cancela el anterior | Tras disparar, y al apagar el modo |
| `thread::Builder` | `crates/tn-app/src/main.rs` | Hilo de un disparo `borrar-perfiles` al abrir una ventana, solo si hay perfiles borrados pendientes y ninguna otra ventana de la persona abierta: borra del disco su perfil de WebView2, su base y su sesión sin esperar al disco en el hilo de interfaz. Sin perfiles borrados no se crea. También el hilo de un disparo `borrar-privadas` al abrir la ventana principal: borra las carpetas de ventanas privadas que se cayeron (las de una ventana privada abierta tienen su candado tomado y no se tocan); sin carpeta `privada` termina al instante | Termina al borrar |
| `thread::Builder` | `crates/tn-app/src/tor.rs` | Solo con una ventana privada con Tor abierta (1.14.0): hilo `tor`, bloqueado leyendo lo que escribe `tor.exe` (sin sondeo); entrega el puerto SOCKS que anuncia Tor (al abrir la ventana se espera ese aviso, hasta 20 s, antes de crear la ventana; suele tardar menos de 1 s) y avisa a la ventana cuando cambia el avance de la conexión. Fuera de `tecnonav.exe` corren `tor.exe` y `lyrebird.exe`, también solo mientras esa ventana está abierta; la ventana normal y la línea base no los tienen | Termina cuando Tor termina: al cerrar la ventana se apaga Tor; si TECNO NAV se cae, Tor se apaga solo por `__OwningControllerProcess` (medido el 2026-12-02: entre 8 y 28 s) |
| `thread::Builder` | `crates/tn-app/src/push_service.rs` | Avisos push de las páginas (1.15.0). Hilo `tecnonav-push-escucha`: solo existe si la persona tiene al menos un sitio suscrito; duerme en la lectura del WebSocket del servicio de push de Mozilla y despierta cuando llega un mensaje o cada 240 s (`KEEPALIVE` en `tn-push/src/relay.rs`) para mandar `{}`. Al arrancar se crea un momento para leer `push.json` fuera del hilo de interfaz y termina al instante si no hay suscripciones. Hilos de un disparo `tecnonav-push-pedido` y `tecnonav-push-borrar` por cada `subscribe()`, `getSubscription()` o `unsubscribe()` de una página, o al quitar el permiso de avisos de un sitio | Escucha: al quedar sin suscripciones, en el siguiente latido como mucho (1.16.2: antes seguía hasta caerse la red). Pedidos: al responder |
| `sleep(` | `crates/tn-app/src/push_service.rs` | Solo con la conexión al servicio de push caída y al menos un sitio suscrito: espera de 5 s antes de reconectar, que se duplica hasta 5 min | Al reconectar, o al quedar sin suscripciones |
| `setTimeout` (página) | `crates/tn-webview/src/push.rs` | Solo durante la entrega de un push, dentro del trabajador de servicio del sitio (por `Runtime.evaluate`): tope de 8 s para esperar el aviso que pide la página y 300 ms de gracia para un segundo aviso | Al terminar la entrega. Sin pushes no existe |
| `thread::spawn` | `crates/tn-webview/examples/spike_push.rs` | Solo en la prueba de laboratorio de push (1.15.0): hilos del servidor HTTP local de prueba | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/spike_push.rs` | Solo en esa prueba: reloj del guion, que sale solo al terminar | No aplica |
| `sleep(` | `crates/tn-app/src/private_window.rs` | Solo al cerrar una ventana privada, después del bucle de mensajes: hasta 4 esperas de 200 ms si el motor todavía tiene tomado algún archivo de la carpeta temporal antes de borrarla. Nunca en reposo | Termina al borrar la carpeta o tras el quinto intento |
| `thread::Builder` | `crates/tn-app/src/importer.rs` | Hilo de un disparo `importar` cada vez que la persona abre la página de importar (lista de perfiles de Brave y Chrome) o pulsa Importar (lee `Bookmarks` y una copia temporal de `History`). Uno a la vez; el resultado vuelve por un canal y despierta la ventana, y el guardado corre en el hilo `almacen`. En reposo no hay ninguno | Termina al entregar su resultado |
| `thread::Builder` | `crates/tn-app/src/store_worker.rs` | Hilo de un disparo `almacen` por cada lote de la base de la persona: anotar visitas, poner títulos y buscar sugerencias mientras se escribe en la barra. Se lleva la conexión y la devuelve al terminar; con un lote en curso lo nuevo espera y de las búsquedas solo vale la última. En reposo no hay ninguno | Termina al acabar su lote |
| `thread::Builder` | `crates/tn-app/src/vault_flow.rs` | Hilo de un disparo `boveda` por cada pedido del gestor de contraseñas que toca disco o deriva claves (estado, crear, desbloquear, listar, ver, copiar, guardar, borrar, importar, exportar, cambiar clave, hoja, borrar bóveda) y por cada gesto de la llave de la barra de dirección (buscar las credenciales del sitio, descifrar la elegida, calcular el código de dos pasos, guardar o reemplazar; `vault_gesture.rs`). Buscar campos de contraseña al terminar cada carga es una sola llamada del motor sin hilo ni temporizador y solo con la función encendida. Se lleva el servicio de la bóveda con su propia conexión a la base (la abre en el primer pedido), corre el pedido (argon2id incluido) y devuelve servicio y respuesta por un canal despertando la ventana. Uno a la vez; el resto espera en una cola de 16. Desde 1.9.0 lo usa también el acceso en las páginas: una vez, al ver el primer campo de acceso, para saber si hay bóveda y qué avisos están encendidos (`GestureWork::State`), y después por cada envío visto o campo pulsado. Solo existe con la función `boveda` encendida; en reposo no hay ninguno | Termina al entregar su resultado |
| `thread::Builder` | `crates/tn-app/src/app/ortografia_flow.rs` | Hilo de un disparo `ortografia` cada vez que la persona abre el menú de clic derecho sobre una palabra mal escrita: pide las sugerencias al corrector de Windows (unos 220 ms, por eso no va en el hilo de interfaz) y despierta la ventana | Termina con la respuesta. Sin clic derecho sobre una palabra marcada no existe |
| `thread::Builder` | `crates/tn-app/src/app/descargas_flow.rs` | Hilo de un disparo `abrir-descarga` cada vez que la persona abre una descarga, la muestra en su carpeta o abre la carpeta desde el panel de descargas o desde la página Descargas (la página pide el id al hilo `almacen`, que devuelve la ruta, y este hilo la abre): Windows puede tardar segundos en arrancar el programa o el Explorador y en el hilo de interfaz congelaba la ventana. Desde la 1.12.0 corre en el mismo hilo la orden de abrir la configuración de Windows (aplicaciones predeterminadas, `ms-settings:`) cuando la persona pulsa «Elegirlo en Windows» en Ajustes: no es un patrón nuevo, usa `shell_job`. Hasta cuatro a la vez; si algo falla despierta la ventana para decirlo | Termina cuando Windows acepta la orden. Sin clic no existe |
| `thread::Builder` | `crates/tn-app/src/app/ajustes_flow.rs` | Hilo de un disparo `navegador-predeterminado` cuando se abre la página de ajustes o vuelve al frente: pregunta a Windows quién abre los enlaces (la primera consulta puede tardar y en el hilo de interfaz frenaba la apertura). Uno a la vez; si la respuesta cambió, la página se pone al día | Termina con la respuesta. Sin la página de ajustes no existe |
| `thread::Builder` | `crates/tn-app/src/app/iconos_archivo_flow.rs` | Hilo de un disparo `iconos-de-archivo` la primera vez que aparece un tipo de archivo en las descargas (panel o página): pide a Windows el icono de ese tipo, lo que lee el registro y el programa y puede tardar. Uno a la vez; cada tipo se pide una sola vez mientras TECNO NAV esté abierto, con tope de 64 tipos (unos 4 KB cada uno a escala 100 %) | Termina con los iconos. Sin descargas no existe |
| `setInterval` (página) | `crates/tn-pages/assets/contrasenas.js` | Reloj de 1 s del código TOTP en el detalle de un elemento: cuenta los segundos que le quedan y pide un código nuevo al vencer. Solo con el detalle de un elemento con segundo factor abierto y la pestaña a la vista (`document.hidden` lo deja quieto); solo existe con el gestor encendido | Al cerrar el detalle, al volver a la lista, al bloquearse la bóveda o al cerrar la pestaña |
| `thread::spawn` | `crates/tn-shell/examples/demo.rs` | Solo en el ejemplo de la interfaz, no en el navegador | No aplica |
| `sleep(` | `crates/tn-shell/examples/demo.rs` | Solo en el ejemplo de la interfaz | No aplica |
| `sleep(` | `crates/tn-app/src/instance.rs` | Solo en una segunda `tecnonav.exe` sobre la misma carpeta de datos: espera de 100 ms entre intentos de entregar sus direcciones mientras la primera termina de arrancar. Nunca en la instancia que navega | La segunda instancia sale al entregar, o tras 20 intentos (2 s) |
| `SetWinEventHook(` | `crates/tn-shell/src/engine_windows.rs` | Escucha, solo del proceso del motor, que una de sus ventanas pase al frente (las herramientas de desarrollo, F12), para ponerle el ícono de TECNO NAV. Fuera de contexto: Windows entrega el aviso al bucle de mensajes; no hay hilo ni sondeo, y las páginas no son ventanas del motor al frente, así que navegando no llega ninguno | Al cambiar de proceso del motor o al salir. Sin herramientas abiertas no despierta nada |
| `SetTimer(` | `crates/tn-shell/src/menu.rs` | Espera de 250 ms antes de abrir o cerrar un submenú del menú propio (carpetas de marcadores) cuando el puntero se queda sobre una fila; de un disparo y solo con un menú abierto | Al dispararse, al moverse a otra fila y al cerrar el menú |
| `SetTimer(` | `crates/tn-shell/src/dialog.rs` | Plazo del diálogo de la clave maestra (dos minutos, o lo que le quede a la contraseña capturada): lo cancela y borra lo escrito. De un disparo y solo con ese diálogo abierto; los demás diálogos no lo usan | Al cerrarse el diálogo |
| `SetTimer(` | `crates/tn-shell/src/window/avisos.rs` | Nota pasajera de la burbuja de abajo a la izquierda (`NOTICE_TIMER_ID` = 5 en `window.rs`, `flash`): confirma algo que se acaba de hacer y se quita a los 6 s (`NOTICE_MS`). De un disparo, solo en la ventana principal y solo mientras haya una nota a la vista. Los avisos de los botones y la barra no llevan temporizador propio: piden a Windows `WM_MOUSEHOVER` con `TrackMouseEvent` (`TME_HOVER`), que no despierta nada mientras el puntero no se detiene sobre un control con aviso | Al dispararse (`on_notice_timer` lo apaga con `KillTimer`), al ocultarse la burbuja, al mostrarse otra nota (reemplaza el plazo) al mover o redimensionar la ventana (`drop_notice`) y al destruirla. `flash` no la muestra con la ventana minimizada, en pantalla completa ni con el selector de persona a la vista |
| `SetTimer(` | `crates/tn-webview/examples/smoke.rs` | Solo en el ejemplo de humo del motor | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/spike_inyeccion.rs` | Solo en la prueba de laboratorio de inyección (temporizador de 10 ms mientras corre) | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/oscura_propia.rs` | Solo en la prueba del modo nocturno con una página ya oscura: reloj del guion de prueba, que sale solo a los 14 s | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/oscura_propia.rs` | Solo en esa prueba: hilos del servidor HTTP local de prueba | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/spike_inyeccion.rs` | Solo en la prueba de laboratorio: hilos del servidor HTTP local de prueba | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/prototipo_rellenado.rs` | Solo en el prototipo G8a del gestor de contraseñas: reloj del guion de prueba, que sale solo a los 60 s | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/prototipo_rellenado.rs` | Solo en el prototipo G8a: hilos de los dos servidores HTTP locales de prueba (dos orígenes) | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/rellenado.rs` | Solo en el laboratorio G8b del rellenado: reloj del guion de prueba, que sale solo al terminar los casos | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/vigilante.rs` | Solo en el laboratorio del vigilante de acceso (G12): reloj del guion de prueba, que sale solo al terminar los casos (o a los 150 s) | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/vigilante.rs` | Solo en el laboratorio G12: hilos de los servidores HTTP locales de prueba | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/spike_oscuro.rs` | Solo en la prueba de laboratorio del modo nocturno (G16): reloj del guion (250 ms), que sale solo al terminar los casos | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/spike_oscuro.rs` | Solo en la prueba de laboratorio del modo nocturno: hilos del servidor HTTP local | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/spike_passkeys.rs` | Solo en la prueba de laboratorio de passkeys (G14): reloj del guion, que sale solo al terminar los casos | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/spike_passkeys.rs` | Solo en la prueba de laboratorio de passkeys: hilo del servidor HTTP local | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/passkeys.rs` | Solo en el laboratorio de passkeys con el módulo real (G14): reloj del guion, que sale solo al terminar los casos (o a los 90 s) | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/passkeys.rs` | Solo en el laboratorio de passkeys: hilo del servidor HTTP local | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/ortografia.rs` | Solo en el laboratorio de ortografía: reloj de 500 ms del guion de prueba, que sale solo a los 35 s | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/ortografia.rs` | Solo en el laboratorio de ortografía: hilos del servidor HTTP local y de la consulta al corrector | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/rellenado.rs` | Solo en el laboratorio G8b: hilos de los servidores HTTP locales de prueba | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/rellenado_foco.rs` | Solo en el laboratorio G11-01 del rellenado con un iframe hostil: reloj de 250 ms del guion de prueba, que sale solo al terminar los casos (o a los 150 s) | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/rellenado_foco.rs` | Solo en el laboratorio G11-01: hilos de los tres servidores HTTP locales de prueba (principal, iframe en otro origen y iframe en el mismo sitio) | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/rellenado_segunda.rs` | Solo en el laboratorio de la segunda pasada G11: reloj del guion de prueba, que sale solo al terminar los casos | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/rellenado_segunda.rs` | Solo en el laboratorio de la segunda pasada G11: hilos de los servidores HTTP locales de prueba | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/interfaz_propia.rs` | Solo en el laboratorio de la interfaz propia (Etapa 10): reloj del guion de prueba, que sale solo al terminar los casos | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/pagina_error.rs` | Solo en el laboratorio de la página de error de red: reloj de 1 s del guion de prueba, que sale solo al terminar los casos (o a los 45 s) | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/interfaz_propia.rs` | Solo en el laboratorio de la interfaz propia: hilos del servidor HTTP local de prueba | No aplica |
| `sleep(` | `crates/tn-webview/examples/interfaz_propia.rs` | Solo en el laboratorio de la interfaz propia: el servidor local de prueba entrega la descarga lenta por partes | No aplica |
| `SetTimer(` | `crates/tn-webview/examples/carga_oculta.rs` | Solo en la prueba de laboratorio de carga oculta (6.2): reloj de 1 s que sale solo a los 16 s | No aplica |
| `thread::spawn` | `crates/tn-webview/examples/carga_oculta.rs` | Solo en la prueba de laboratorio de carga oculta: hilos del servidor HTTP local | No aplica |

### Sin hilo ni temporizador (1.12.0)

- **«Guardar como» de una descarga.** Con «Preguntar dónde guardar» encendido en Ajustes (apagado de fábrica), el diálogo de guardar de Windows corre modal dentro del vaciado de eventos del hilo de interfaz, una vez por descarga que empieza (`download_destination` en `app/descargas_flow.rs`). No crea hilo ni temporizador; sin la opción no existe. Mientras está abierto, la ventana espera a la persona, que es lo que se busca.
- **Elegir la carpeta de descargas.** El selector de carpetas de Windows es modal y solo se abre por una pulsación en Ajustes; una carpeta de red se rechaza sin abrirla como destino (`is_network_path`), porque una unidad caída congelaría la ventana.
- **Lista de permisos de sitios.** Una consulta al motor al abrir Ajustes, Privacidad; la respuesta llega por el bucle de mensajes. Sin sondeo.

## Banderas del motor

Microsoft no garantiza las banderas de WebView2 en producción. Se adoptan como máximo dos, una por una, con cifra antes y después y fila en `docs/decisiones.md`; el navegador debe funcionar igual si una deja de existir.

| Bandera | Estado | Cifra |
|---|---|---|
| `--disable-features=SpareRendererForSitePerProcess` | Descartada 2026-11-23, confirmado con runtime 158 | Privada -1,4 % (157) y +0,0 % (158), mismos procesos |
| `--enable-features=msWebView2SimulateMemoryPressureWhenInactive` | Descartada 2026-11-23, confirmado con runtime 158 | Privada -0,7 % (157) y +1,3 % (158) |
| `--enable-features=msWebView2TreatAppSuspendAsDeviceSuspend` | Descartada 2026-11-23, confirmado con runtime 158 | Privada -1,2 % (157) y +1,1 % (158) |
| `--enable-features=msWebView2CancelInitialNavigation` | Descartada 2026-11-23, confirmado con runtime 158 | Privada -1,0 % (157) y +0,4 % (158); probar en arranque en frío |

Medición de las cuatro: `docs/mediciones/2026-11-23_1827-banderas.md` (runtime 157) y `docs/mediciones/2026-11-24_0933-banderas.md` (runtime 158).

### Banderas de la ventana privada con Tor (1.14.0)

Solo en el proceso de la ventana privada con Tor (`tecnonav.exe --privada=tor`); la ventana normal arranca igual que antes, así que no mueven la línea base. Aprobadas por el dueño con PUERTA Bandera el 2026-12-02, como en la ventana con Tor de Brave.

| Bandera | Estado | Cifra |
|---|---|---|
| `--proxy-server=socks5://127.0.0.1:<puerto>` | Adoptada: todo el motor sale por el SOCKS de Tor, que resuelve los nombres del otro lado | `check.torproject.org/api/ip` da `IsTor: true`; la caché DNS de Windows no tiene los sitios abiertos |
| `--force-webrtc-ip-handling-policy=disable_non_proxied_udp` | Descartada el mismo día: en WebView2 se queda en el proceso del navegador y no llega a los de las páginas | Con ella, una página de prueba veía 2 candidatos WebRTC, uno con la IP pública por STUN. En su lugar va la preferencia del perfil del motor `webrtc.ip_handling_policy = disable_non_proxied_udp` (`tor::seed_engine_prefs`): 0 candidatos y browserleaks.com «No Leak» |

Sin banderas nuevas, la ventana con Tor nace además con dos preferencias del motor (`tor::seed_engine_prefs`): `net.network_prediction_options = 2` (sin predicción de red) en el perfil y `dns_over_https.mode = off` en `Local State`. Con el DNS seguro encendido, el NetLog del motor mostraba su sonda saliendo directo: consultas DNS al router por `dns.google` y conexiones a 8.8.8.8:443 y 8.8.4.4:443. Con las dos preferencias, el NetLog de una sesión con una página de prueba (prefetch, preconnect, STUN con nombre), check.torproject.org y wikipedia.org dio 0 consultas DNS locales, 0 sondas DoH y TCP solo al SOCKS de Tor y a 127.0.0.1 (laboratorio del 2026-12-02, `ux\netlog\tor2.json`, con una compilación aparte que agregaba `--log-net-log`; no se entregó). La ventana con Tor no hereda las banderas de Ajustes › Desarrollo ni `TECNONAV_MOTOR_ARGS`, y no abre si `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` o `WEBVIEW2_USER_DATA_FOLDER` están puestas.

### Banderas que enciende la persona (Ajustes › Desarrollo, 1.12.2)

No las adopta TECNO NAV: vienen apagadas y, sin ninguna encendida, el motor arranca sin argumentos, así que no mueven la línea base. Son de la tabla de Microsoft y no tocan aislamiento, sandbox, GPU, limitación de segundo plano ni actualizaciones. Se leen al arrancar (`dev_flags::DevSettings::engine_arguments`); «Reiniciar ahora» espera, solo al salir y con la ventana ya cerrada, a que termine el proceso del motor (hasta 10 s, sin temporizador ni hilo).

| Bandera | Opción en Ajustes | Cifra |
|---|---|---|
| `--unsafely-treat-insecure-origin-as-secure=<lista>` | Sitios http de su red tratados como seguros | Apagada de fábrica; sin cifra propia |
| `--allow-insecure-localhost` | Aceptar certificados no válidos en localhost | Apagada de fábrica; sin cifra propia |
| `--enable-experimental-web-platform-features` | Funciones web experimentales | Apagada de fábrica; puede cambiar el consumo de las páginas que usan esas funciones |
| `--use-fake-device-for-media-stream` | Cámara y micrófono de prueba | Apagada de fábrica; sin cifra propia |

Prohibidas (regla 4 y función): `--disable-web-security`, `--disable-site-isolation-trials`, `--no-sandbox`, `--single-process`, `--renderer-process-limit`, `--process-per-site`, `--disable-gpu`, `--disable-background-timer-throttling`, `--disable-component-update`. También se descartan apagar la prevención de seguimiento del motor y las banderas de V8 por defecto.

### Acceso en las páginas (Etapa G12, 1.9.0)

No suma temporizadores propios: usa el único temporizador de un disparo de la política (`SetTimer(` de `window.rs`).

- **Búsqueda de campos de acceso.** Una al terminar la carga de la pestaña a la vista. Si no hay campo, dos más por tiempo (1,5 s y 5 s después) y hasta cuatro por cambio de dirección o de título sin carga. Ahí termina: una página sin acceso no vuelve a costar nada.
- **Vigilante.** Solo en la pestaña a la vista y solo si hubo campo. Son escuchas de eventos en la página: en reposo no corre nada. No se pone hasta saber que hay bóveda y alguna opción encendida (antes de la primera respuesta no se vigila a ciegas). Se quita al cambiar de pestaña, al minimizar y con las dos opciones apagadas o sin bóveda. Con él puesto, `Runtime` queda activo en esa vista.
- **Lo capturado.** Vence a los dos minutos por el mismo temporizador, que solo se arma si hay algo capturado.

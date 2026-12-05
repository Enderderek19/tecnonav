# Gmail gira sin fin, sin íconos ni foto de cuenta

## Síntoma

En el equipo del dueño (2026-11-27, TECNO NAV 1.7.4 y 1.7.5, runtime 158.0.4370.45), Gmail mostraba el giro de carga todo el tiempo. Faltaban los íconos, la foto de cuenta y la barra de Google. La consola decía `Exceeded max retries while waiting for Gbar to load`. Con el escudo en pausa pasaba lo mismo. El registro de la 1.7.5 anotó `carga larga: readyState=interactive (documento confirmado: true, 33 s)`.

## Causa

El service worker de `mail.google.com` estaba trabado en `starting`: nunca arrancaba. Una página controlada por un service worker manda por él todas sus peticiones, también las de otros orígenes (`ssl.gstatic.com`, `fonts.gstatic.com`, `lh3.googleusercontent.com`). Todas quedaban esperando, el evento `load` no llegaba y el motor nunca avisaba `NavigationCompleted`.

Medido con CDP en la pestaña del dueño (solo servidor y tipo):

| Recarga | `readyState` | Peticiones | Colgadas más de 10 s |
|---|---|---|---|
| Con el worker trabado | `interactive` | 141 | 90 |
| Con `Network.setBypassServiceWorker(true)` | `complete` | 457 | 11 (marcos de Chat y Meet, que esperan siempre) |
| Tras borrar el worker, con el nuevo `running` | `complete` | 279 (66 respondidas por el worker) | 11 |

No se aisló por qué el registro quedó trabado. Puede venir de un cierre a la fuerza del proceso o de una suspensión en mal momento. Los workers de Chat y Meet del mismo perfil corrían bien. En un perfil de prueba, una página pesada de Google (227 peticiones) cargó completa: la red y el filtro de peticiones no eran la causa.

## Solución

Borrar solo el service worker y la caché sin conexión de ese origen. No se tocan las cookies, así que la sesión de Google sigue abierta. Gmail registra un worker nuevo en la siguiente recarga.

```js
// CDP, en la pestaña de Gmail
Storage.clearDataForOrigin({ origin: 'https://mail.google.com', storageTypes: 'service_workers,cache_storage' })
```

Guion usado: `cdp-sw-borrar.mjs` del diagnóstico (TECNO NAV del dueño abierto con `TECNONAV_MOTOR_ARGS=--remote-debugging-port=9340`, solo con su permiso). Después se cierra esa ventana y se abre TECNO NAV normal, para que el puerto desaparezca.

## No basta con borrarlo

Después de borrarlo, el worker nuevo funcionó en esa misma sesión del navegador. Al cerrar TECNO NAV y abrirlo otra vez, volvió a quedar en `starting` desde el primer segundo. Mientras tanto, el worker de Chat del mismo perfil pasaba a `running` en menos de 2 s. Un worker de prueba sencillo, en un perfil de prueba, no se trabó en 3 reinicios. La causa de fondo sigue sin aislar.

Detener el worker trabado (`ServiceWorker.stopWorker`) y recargar la página sí lo cura: el motor lo vuelve a arrancar, queda en `running` y la página llega a `complete` en unos 8 s.

## Cura automática (desde la 1.7.6)

1. A los 10 s de empezar una carga, la política de memoria revisa la pestaña con su mismo temporizador de un disparo (`LOAD_CHECK_AFTER` en `tn-app`).
2. Si `document.readyState` no es `complete` y el documento ya está confirmado, `tn-webview` revisa los workers (`probe_stuck_worker`).
3. Si el worker del mismo origen que la página sigue en `starting`, lo detiene y recarga la página. Como mucho 2 veces por vista.

Trampas de WebView2 158 encontradas al hacerlo:

- La sesión de depuración propia de la vista recibe `ServiceWorker.workerRegistrationUpdated`, pero **no** `ServiceWorker.workerVersionUpdated`. Hay que abrir una sesión hija sobre la misma página (`Target.getTargetInfo` y luego `Target.attachToTarget` con `flatten`) y activar `ServiceWorker` en ella.
- Los campos del aviso llegan en orden alfabético (`versionId` va al final) y `routerRules` es una cadena con comillas escapadas. Por eso `worker.rs` separa los objetos de la lista respetando las cadenas.

Laboratorio: un worker que en cada arranque se queda la mitad de las veces en un bucle infinito de su guion. Las navegaciones van a la red con `addRoutes`, como en Gmail, y las imágenes pasan por el worker. En 3 de 3 reinicios trabados, el registro anotó la cura. En 2 de ellos la página terminó `complete` a los 25 s. En el tercero, el worker se volvió a trabar al rearrancar (es el azar de la prueba).

## Cómo detectarlo antes

- En el registro: `service worker trabado al arrancar` (la cura, desde la 1.7.6) o `carga larga: readyState=interactive` en un sitio que antes cargaba bien (la red de seguridad de `load.rs`, desde la 1.7.5).
- Con CDP: `ServiceWorker.enable` muestra el worker del sitio en `starting` durante más de unos segundos. La prueba que lo confirma: recargar con `Network.setBypassServiceWorker(true)` y ver si termina.

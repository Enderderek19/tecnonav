# Avisos push: «AbortError: Registration failed - push service error»

## Síntoma

En la intranet de la empresa (2026-12-03, TECNO NAV 1.14.0, runtime 158.0.4370.45) la página decía «Este navegador no pudo activar los avisos (suscripción: AbortError Registration failed - push service error)». En Chrome, Edge y Firefox la misma página sí se suscribe.

## Causa

WebView2 no trae servicio de push (WebView2Feedback #5051): `pushManager.subscribe()` siempre falla con ese error, aunque el permiso de avisos esté concedido. No hay bandera ni ajuste que lo encienda.

## Solución

TECNO NAV hace el papel del servicio de push (1.15.0):

- `crates/tn-webview/src/push.js` reemplaza `PushManager.prototype.subscribe`, `getSubscription` y `permissionState` y le pide la suscripción al anfitrión (`push.rs`).
- `crates/tn-app/src/push_service.rs` genera las llaves, registra la suscripción en el servicio de push de Mozilla (autopush, el de Firefox; protocolo WebSocket abierto, sin cuenta) y escucha; `tn-push` descifra (RFC 8291, `aes128gcm`).
- La entrega va por CDP: `ServiceWorker.enable` (da el `registrationId`), `Target.attachToTarget` y `Runtime.runIfWaitingForDebugger` (un trabajador arrancado por el protocolo queda en pausa esperando al depurador), un gancho en `showNotification` y `ServiceWorker.deliverPushMessage`.
- Lo que pide la página sale con `tn-shell/src/toast.rs`. Windows solo muestra avisos de una aplicación con identidad registrada: el instalador escribe `HKCU\Software\Classes\AppUserModelId\TECNOSOFTT.TecnoNav`.

Trampas medidas en `crates/tn-webview/examples/spike_push.rs`: `NotificationReceived` no se dispara para avisos de un trabajador; envolver el guion del trabajador con `WebResourceRequested` no sirve porque la revisión de actualización va directo a la red; `importScripts` de la misma URL devuelve la copia en caché.

## Cómo detectarlo antes

Prueba de punta a punta con un sitio de prueba en `localhost` y TECNO NAV fuera de pantalla contra el servicio de Mozilla: suscribir, repetir, leer, otra clave, push con el trabajador vivo y detenido, baja y 410; y un push enviado con TECNO NAV cerrado que se entrega al abrirlo. Si una página dice «push service error», revisar primero que el permiso de avisos del sitio esté en «Permitir» y que `push.json` exista en la carpeta de la persona.

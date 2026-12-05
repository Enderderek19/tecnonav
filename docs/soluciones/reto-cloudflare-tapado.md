# La página de error tapa el reto de Cloudflare y las páginas 404 del servidor

## Síntoma

`https://clientes.latinoamericahosting.com/login` abre en Brave (Cloudflare muestra su reto «Un momento…», lo resuelve solo con Turnstile y pasa al inicio de sesión). En TECNO NAV salía nuestra página «No se pudo abrir clientes.latinoamericahosting.com · No fue posible conectarse con el servidor», con la pestaña titulada «Un momento…». El registro decía `una página no cargó: Other`. Lo mismo pasaba con cualquier 404 o 500 con página propia del servidor. Reportado por el dueño el 2026-12-02 en la 1.12.5.

## Causa

Con la página de error del motor apagada (`set_builtin_error_page(false)`), `NavigationCompleted` llega con `IsSuccess = false` también cuando el servidor sí respondió, pero con un código HTTP de error. El reto de Cloudflare responde 403 y `WebErrorStatus` llega como `0` (desconocido). `nav_error::classify` traducía ese `0` a `NavFailureKind::Other` y la aplicación cambiaba la página del servidor (que ya se estaba mostrando) por la nuestra. Sin la página del reto, Turnstile nunca corría y el sitio no dejaba pasar.

## Solución

`crates/tn-webview/src/lib.rs` (`read_failure`) lee `HttpStatusCode` de `ICoreWebView2NavigationCompletedEventArgs2`, y `crates/tn-webview/src/nav_error.rs` (`classify`) devuelve `None` si es mayor que 0:

```rust
if http_status > 0 {
    return None;
}
```

Si llegó una respuesta HTTP, se ve la página del servidor, como en Chrome. La página propia solo sale cuando no hubo respuesta (sin red, nombre que no existe, conexión rechazada, tiempo agotado, certificado).

## Cómo detectarlo antes

- Prueba `a_server_answer_is_not_a_failure_even_with_an_error_code` en `nav_error.rs`.
- En el escritorio aparte, abrir un 404 con página propia (`https://github.com/<ruta que no existe>`) y un sitio detrás de Cloudflare con reto: los dos deben verse como en Brave y el registro no debe decir `una página no cargó`.

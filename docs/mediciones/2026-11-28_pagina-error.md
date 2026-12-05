# Página de error de red propia: laboratorio fuera de pantalla (2026-11-28)

Ejemplo `crates/tn-webview/examples/pagina_error.rs`, corrido con
`cargo-turno build -p tn-webview --example pagina_error` y luego el ejecutable en `D:\TECNONAV-BUILD\target\debug\examples\pagina_error.exe`.
Ventana en x = -32000, sin foco, datos en `D:\TECNONAV-BUILD\datos-prueba\pagina-error`. Runtime de WebView2 del equipo de pruebas.

Casos: 1) `127.0.0.1` puerto cerrado, página del motor apagada; 2) `algo.invalid`, página del motor apagada; 3) control, puerto cerrado con la página del motor encendida; 4) como la aplicación, puerto cerrado con la página del motor apagada y `show_html` propio al recibir el fallo.

## Hallazgos

- Con `SetIsBuiltInErrorPageEnabled(false)` el documento queda vacío (título y texto vacíos); la página de Edge no aparece. Con ella encendida (caso 3) el motor pone título `127.0.0.1` y el texto "Vaya... no se puede obtener acceso a esta página".
- Nombre inexistente: estado 13 (`HOST_NAME_NOT_RESOLVED`) = `NameNotResolved`.
- Puerto cerrado: este runtime informa estado 0 (`UNKNOWN`), no `CANNOT_CONNECT`. Cae en `Other`. El tipo `Refused` queda para `CANNOT_CONNECT` y `SERVER_UNREACHABLE` cuando el motor los informe; el texto de `Other` ya cubre "servidor apagado o sin aceptar conexiones".
- Con la página del motor apagada y sin página propia, el motor reintenta solo (a ~1 s, luego a ~5 s) y cada reintento llega como un segundo fallo, estado 9 (`CONNECTION_ABORTED`) = `Interrupted`. Con `show_html` puesto en el primer fallo (caso 4) los reintentos dejan de llegar y la página propia se queda. Además la aplicación ignora un `Interrupted` de la misma dirección mientras la pestaña ya muestra su página de error.
- Certificado inválido: no se pudo probar contra un sitio real en este laboratorio (sin servidor TLS de prueba). Por diseño no hay camino a "continuar de todos modos": la aplicación no registra `ServerCertificateErrorDetected` y la página que lo ofrecía es la del motor, ahora apagada. Sin verificar en vivo.
- Con `show_html` la vista queda en `about:blank` (misma forma que la página de fallo de proceso): la aplicación fija la dirección que falló en la pestaña y la barra la sigue mostrando.

## Salida

```
[  798 ms] --- caso 1: navegar
[  802 ms] LoadingChanged(true)
[  846 ms] UrlChanged(http://127.0.0.1:59999/ruta-privada?q=secreto)
[  849 ms] TitleChanged("127.0.0.1:59999/ruta-privada?q=secreto")
[  849 ms] LoadingChanged(false)
[  849 ms] NavigationFailed kind=Other estado=0 (caso 1)
[ 1855 ms] LoadingChanged(true)
[ 1860 ms] LoadingChanged(false)
[ 1860 ms] NavigationFailed kind=Interrupted estado=9 (caso 1)
[ 5797 ms] --- caso 2: navegar
[ 5804 ms] LoadingChanged(true)
[ 5806 ms] documento caso 1: url=http://127.0.0.1:59999/ruta-privada?q=secreto título="" texto=""
[ 5888 ms] UrlChanged(http://algo.invalid/)
[ 5889 ms] TitleChanged("algo.invalid")
[ 5889 ms] LoadingChanged(false)
[ 5889 ms] NavigationFailed kind=NameNotResolved estado=13 (caso 2)
[ 6904 ms] LoadingChanged(true)
[ 6987 ms] LoadingChanged(false)
[ 6987 ms] NavigationFailed kind=Interrupted estado=9 (caso 2)
[11993 ms] LoadingChanged(true)
[12076 ms] LoadingChanged(false)
[12076 ms] NavigationFailed kind=Interrupted estado=9 (caso 2)
[13797 ms] --- se enciende la página de error del motor (control)
[13797 ms] --- caso 3: navegar
[13803 ms] LoadingChanged(true)
[13804 ms] documento caso 2: url=http://algo.invalid/ título="" texto=""
[13812 ms] UrlChanged(http://127.0.0.1:59999/ruta-privada?q=secreto)
[13814 ms] TitleChanged("127.0.0.1")
[13839 ms] LoadingChanged(false)
[13839 ms] NavigationFailed kind=Other estado=0 (caso 3)
[14823 ms] LoadingChanged(true)
[14828 ms] LoadingChanged(false)
[14828 ms] NavigationFailed kind=Interrupted estado=9 (caso 3)
[19801 ms] documento caso 3: url=http://127.0.0.1:59999/ruta-privada?q=secreto título="127.0.0.1" texto="Vaya… no se puede obtener acceso a esta página\\\\n\\\\n127.0.0.1 rechazó la c"
[19836 ms] LoadingChanged(true)
[19840 ms] LoadingChanged(false)
[19840 ms] NavigationFailed kind=Interrupted estado=9 (caso 3)
[21802 ms] --- caso 4 (como la aplicación): página propia en su lugar
[21802 ms] --- caso 4: navegar
[21809 ms] LoadingChanged(true)
[21818 ms] TitleChanged("127.0.0.1:59999/ruta-privada?q=secreto")
[21818 ms] LoadingChanged(false)
[21818 ms] NavigationFailed kind=Other estado=0 (caso 4)
[21826 ms] LoadingChanged(true)
[21871 ms] UrlChanged(about:blank)
[21873 ms] TitleChanged("pagina propia")
[21876 ms] LoadingChanged(false)
[24800 ms] documento caso 14: url=about:blank título="pagina propia" texto="pagina propia de error"
[30800 ms] documento caso 14: url=about:blank título="pagina propia" texto="pagina propia de error"
OK   : caso 1 llega NavigationFailed (puerto cerrado: UNKNOWN del motor = Other, o Refused)
OK   : caso 2 llega NavigationFailed NameNotResolved (o Offline sin red)
OK   : caso 1: el motor no muestra su página
OK   : caso 2: el motor no muestra su página
OK   : caso 4: la página propia reemplaza a la vacía y se queda pese a los reintentos del motor
OK   : caso 3 (control): con la página del motor encendida sí la muestra
OK   : caso 3 también avisa el fallo
RESULTADO: todo bien
```

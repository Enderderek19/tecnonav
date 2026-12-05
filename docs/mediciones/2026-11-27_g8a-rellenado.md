# G8a · Prototipo de rellenado seguro por CDP

Fecha: 2026-11-27. Ejemplo: `crates/tn-webview/examples/prototipo_rellenado.rs` (no se conecta a `tn-app`).
Runtime de WebView2 (Evergreen): **158.0.4370.45**. Datos del motor solo en `D:\TECNONAV-BUILD\datos-prueba\g8a`.

## Método

- Ventana fuera de la pantalla (x = -32000, `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`, `SW_SHOWNOACTIVATE`); nunca se llama a `focus()` de la vista.
- Dos servidores HTTP mínimos en `127.0.0.1`: puerto 18441 (página principal) y 18442 (iframe). Son orígenes distintos.
- La página principal define `window.secreto = 'x'`, un registro `window.__log` de eventos de los campos `p` y `p2` (con `isTrusted`) y un espía sobre el setter de `HTMLInputElement.prototype.value` en el mundo de la página.
- El iframe (otro origen) informa al servidor, cada 400 ms, el valor de su campo de contraseña y cuántos eventos `input` recibió.
- Todas las llamadas usan `WebView::call_devtools_method` (ya existía; no hizo falta tocar `lib.rs`).
- Valor de prueba ficticio: `clave-de-prueba-123`. Ninguna contraseña real.
- Sin guion permanente: el ejemplo no usa `AddScriptToExecuteOnDocumentCreated` (solo aparece nombrado en un comentario). El mundo aislado se crea tras el gesto simulado y no se registra nada que sobreviva a la navegación.

## Resultado por punto (salida real, recortada)

### 1. `Page.createIsolatedWorld` en el marco principal: OK

Antes, `Page.getFrameTree` (sin parámetros). Ojo: CDP ordena las claves alfabéticamente, así que `childFrames` aparece ANTES que `frame`; el marco principal es el que no tiene `parentId`.

```
marco principal: origen=http://127.0.0.1:18441; marcos hijos: 1
Page.createIsolatedWorld {"frameId":"<id>","worldName":"tn-gestor","grantUniveralAccess":false}
  -> {"executionContextId":4}
```
(`grantUniveralAccess` lleva esa errata en el protocolo de Chromium.)

### 2. `Runtime.evaluate` con `contextId`: ve el DOM, no las variables de la página: OK

```
aislado: typeof window.secreto | typeof window.__log | typeof window.__spy | document.title | getElementById('p')
  -> "undefined|undefined|undefined|G8a prueba|dom-ok"
control (mundo de la página, sin contextId): typeof window.secreto -> "string"
```
El mundo aislado ve el DOM (título, el campo) y no ve `secreto`, `__log` ni `__spy`.

### 3. `DOM.focus` + `Input.insertText`: OK, eventos de confianza

1. `Runtime.evaluate {expression:"document.getElementById('p')", contextId}` (sin `returnByValue`) -> `objectId` del `input#p`.
2. `DOM.focus {objectId}` -> `{}` (no hizo falta `DOM.enable`, `DOM.getDocument` ni `Emulation.setFocusEmulationEnabled`, ni que la ventana tenga el foco).
3. `Input.insertText {text:"clave-de-prueba-123"}` -> `{}`.

Lo que vio la página:

```
valor = clave-de-prueba-123
eventos = p:beforeinput:true:insertText ; p:input:true:insertText
espía del setter de value = []   (la página no vio ninguna asignación por JavaScript)
document.activeElement.id = p
```

`isTrusted` es `true` e `inputType` es `insertText`: igual que si la persona escribiera o pegara. El secreto no pasó por ninguna cadena de JavaScript de ningún mundo.

**Respaldo (asignar `value` desde el mundo aislado + `input`/`change`), campo `p2`:** el valor queda puesto, pero

```
eventos = p2:input:false:- ; p2:change:false:-
```

`isTrusted = false` en ambos eventos y sin `inputType`: un sitio que valide `isTrusted` lo rechazaría, y el secreto sí pasa por una cadena de JavaScript (en el mundo aislado). Aun así, el espía del setter instalado por la página en el mundo de la página **no se llamó** (`espía = []`): el aislamiento de prototipos funciona también en el respaldo.

### 4. Iframe de otro origen: se detecta y se niega: OK

```
Page.getFrameTree -> hijo origen http://127.0.0.1:18442 != http://127.0.0.1:18441
NEGADO: no se crea mundo aislado ni se envía ningún comando a ese marco
informes del iframe: 8; último = valor "" , eventos "0"   (campo vacío, ningún evento input)
```

El origen sale de `securityOrigin` del árbol de marcos del navegador, no de lo que diga la página. La regla compara byte a byte con el origen guardado (`http://127.0.0.1:18441`; en producción será `https` obligatorio).

## Conclusión

- Los cuatro puntos de la sección 3.5 pasan en el runtime 158.0.4370.45. La opción **C (mundo aislado para detectar + `DOM.focus` + `Input.insertText`)** es viable: sin guion permanente, secreto fuera de JavaScript, eventos de confianza.
- El respaldo "valor asignado desde el mundo aislado" funciona pero emite `isTrusted = false`; úsese solo si un sitio no acepta la opción C. El respaldo **E (copiar y pegar)** no hizo falta para esta página estándar y queda como último recurso.
- Límites de lo probado: un solo campo `type=password` estándar y un solo iframe. Sitios con componentes personalizados, Shadow DOM, iframes del mismo origen, `https` real y errores de certificado: **Sin verificar** (siguiente paso de G8b). Tampoco se ejercitó la comprobación de visibilidad y tamaño del campo (regla 5 de 3.5).
- El gesto de la persona en la interfaz nativa se simuló con el temporizador de la prueba; la integración con `tn-app` está fuera de esta tarea.

## Cómo repetirlo

```
powershell -NoProfile -File D:\TECNONAV-BUILD\wt\cargo-turno.ps1 build -p tn-webview --example prototipo_rellenado
D:\TECNONAV-BUILD\target\debug\examples\prototipo_rellenado.exe
```

Imprime los cuatro puntos y el resumen, y sale solo (código 0 si todo pasa; límite de 60 s).

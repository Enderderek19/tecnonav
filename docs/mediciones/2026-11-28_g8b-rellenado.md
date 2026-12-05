# G8b y G9 · Rellenado seguro y lectura por gesto (motor)

Fecha: 2026-11-28. Código: `crates/tn-webview/src/fill.rs` y tres métodos de `WebView` en `lib.rs`.
Laboratorio: `crates/tn-webview/examples/rellenado.rs` (no se conecta a `tn-app` ni a `tn-shell`).
Runtime de WebView2 (Evergreen): 158.0.4370.45. Datos del motor solo en `D:\TECNONAV-BUILD\datos-prueba\g8b`.

## Qué se hizo

- `find_login_fields(done)`: origen del marco principal desde `Page.getFrameTree`, mundo aislado nuevo `tn-gestor`,
  guion de detección solo de DOM. Devuelve `LoginForm` (origen, `secure`, `has_password_field`,
  `has_username_field`, `password_field_count`), sin valores.
- `fill_login(expected_origin, username, password, done)`: compara el origen byte a byte y exige origen seguro
  ANTES de crear el mundo; enfoca por `objectId` (`DOM.focus`), selecciona (`Runtime.callFunctionOn` con
  `this.select()`, sin valores) y escribe con `Input.insertText`. Vuelve a pedir el árbol de marcos justo antes de
  escribir (mismo origen y mismo `loaderId`; una navegación en medio aborta).
- `read_login_for_save(done)` (G9): único caso en que un valor pasa por el mundo aislado; `CapturedLogin` con
  `zeroize` al soltar y `Debug` sin contenido. Solo origen seguro.
- Nada permanente: sin `AddScriptToExecuteOnDocumentCreated`, sin `Runtime.addBinding`, sin mensajes por el puente
  de páginas, sin temporizadores ni hilos. Al terminar se borra `globalThis.__tnCampos` y se libera el grupo de
  objetos. Una sola operación por vista (`Busy`).
- Seguro: `https`, o `http` solo en `localhost` y `127.0.0.1` exactos.
- Visibilidad: tamaño mínimo 10x10, no `display:none`, no `visibility:hidden`, opacidad acumulada mayor que 0,05,
  sin `aria-hidden` ni `inert` en ancestros, no fuera del documento (coordenadas negativas) ni más allá de su
  extensión desplazable. Usuario: el último input text, email o tel visible ANTES de la contraseña en el mismo
  formulario (o en el documento si no hay formulario).
- Análisis de CDP con un lector JSON propio y pequeño (el crate no tiene `serde_json`); `objectId` y `frameId` se
  validan por conjunto de caracteres antes de reenviarlos.

## Pruebas unitarias (fill.rs)

14 pruebas: orígenes parecidos (subdominio, otro puerto, `http`, mayúsculas, punto final, barra final, dominio
colado), orígenes seguros e inseguros (`localhost.evil.test`, `localhost@evil.test`), árbol de marcos con claves en
orden alfabético y `childFrames` antes de `frame`, identificadores raros rechazados, `objectId` con caracteres
raros rechazado, metadatos de detección, `executionContextId`, lectura, escapes del analizador y de
`Input.insertText`, guiones sin valores ni persistencia, errores sin datos, `Debug` sin contenido.
Resultado: `cargo test -p tn-webview` 66 pruebas, 0 fallos. `cargo clippy -p tn-webview --all-targets -- -D warnings` limpio.

## Laboratorio (salida real)

Páginas en `127.0.0.1:18451` (principal) y `127.0.0.1:18452` (iframe de otro origen). La principal trae seis
campos de contraseña ocultos de seis maneras ANTES del formulario, un usuario oculto como señuelo entre el usuario
y la contraseña, valores previos en los campos, un espía del setter de `value` en el prototipo y un registro de
eventos. Clave de prueba ficticia con comillas y barra.

```
runtime de WebView2: 158.0.4370.45
--- caso 1: find_login_fields
==> 2 operacion simultanea devuelve Busy: OK | Err(Busy)
  resultado: Ok(LoginForm { origin: "http://127.0.0.1:18451", secure: true, has_password_field: true, has_username_field: true, password_field_count: 1 })
==> 1 busqueda (un solo campo visible, usuario asociado, origen seguro): OK | Ok(LoginForm { origin: "http://127.0.0.1:18451", secure: true, has_password_field: true, has_username_field: true, password_field_count: 1 })
==> 2b vista libre tras terminar: OK | Ok(LoginForm { origin: "http://127.0.0.1:18451", secure: true, has_password_field: true, has_username_field: true, password_field_count: 1 })
--- caso 3: fill_login con origen esperado de otro puerto
==> 3 otro puerto: OriginMismatch y nada escrito: OK | rechazado=true campos intactos y sin eventos=true
--- caso 4: fill_login con el origen exacto
  resultado: Ok(())
  usuario correcto=true clave correcta=true (sin mostrar valores) ocultos vacios=true activo=p
  eventos de la pagina: [u:beforeinput:true:insertText;u:input:true:insertText;u:change:true:-;p:beforeinput:true:insertText;p:input:true:insertText]
  espia del setter de value: []
==> 4a rellena usuario y clave (reemplaza lo previo): OK | llamada ok=true
==> 4b la pagina recibio input con isTrusted=true e inputType=insertText: OK | u:beforeinput:true:insertText;u:input:true:insertText;u:change:true:-;p:beforeinput:true:insertText;p:input:true:insertText
==> 4c el espia del setter de value no vio nada: OK | 
==> 4d campos ocultos sin rellenar: OK | vacios=true
--- caso 5: read_login_for_save
  Debug del resultado: Ok(CapturedLogin { .. })
==> 5a devuelve lo escrito y el origen exacto: OK | valores comparados
==> 5b Debug sin contenido: OK | Ok(CapturedLogin { .. })
--- caso 4e: iframe de otro origen: 7 informes; ultimo = Some(("", "0"))
==> 4e el iframe de otro origen no recibio nada: OK | Some(("", "0"))
--- caso 6: pagina con solo campos de contrasena ocultos
==> 6a busqueda sin campos visibles: OK | Ok(LoginForm { origin: "http://127.0.0.1:18451", secure: true, has_password_field: false, has_username_field: false, password_field_count: 0 })
==> 6b fill_login da NoFields: OK | Err(NoFields)
==> 6c ningun campo oculto recibio texto: OK | valores vacios
=== RESUMEN ===
2 operacion simultanea devuelve Busy: OK
1 busqueda (un solo campo visible, usuario asociado, origen seguro): OK
2b vista libre tras terminar: OK
3 otro puerto: OriginMismatch y nada escrito: OK
4a rellena usuario y clave (reemplaza lo previo): OK
4b la pagina recibio input con isTrusted=true e inputType=insertText: OK
4c el espia del setter de value no vio nada: OK
4d campos ocultos sin rellenar: OK
5a devuelve lo escrito y el origen exacto: OK
5b Debug sin contenido: OK
4e el iframe de otro origen no recibio nada: OK
6a busqueda sin campos visibles: OK
6b fill_login da NoFields: OK
6c ningun campo oculto recibio texto: OK
RESULTADO GLOBAL: OK
exit=0
```

## Sin verificar o fuera de alcance

- Origen `http` no local (caso `Insecure`) y `https` real con errores de certificado: solo cubiertos por pruebas
  unitarias, no por el laboratorio (no hay servidor `https` local).
- Shadow DOM, iframes del mismo origen (no se rellenan), campos sin `type=password` (por ejemplo "mostrar
  contraseña" que cambia a `text`) y componentes personalizados: sin probar.
- Sitios con varios campos de contraseña (registro): se rellena solo el primero visible; `password_field_count`
  permite a la interfaz decidir.
- El texto de `Input.insertText` viaja una vez como cadena COM hacia el motor; se borra la copia propia, no la
  del propio WebView2.
- Los pedidos de la interfaz nativa (botón, gesto) y la conexión a `tn-app`: otra tarea.

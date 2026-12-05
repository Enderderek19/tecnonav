# Etapa 10 · Interfaz propia, parte de motor (tn-webview)

Fecha: 2026-11-28. Código: `crates/tn-webview/src/{ui,context_menu,find,print,downloads,dialogs}.rs` y los métodos
nuevos de `WebView` en `lib.rs`. Sin dependencias nuevas. No se conecta a `tn-app` ni a `tn-shell` (lo hace otra tarea).
Laboratorio: `crates/tn-webview/examples/interfaz_propia.rs` (ventana fuera de pantalla en x=-32000, sin activar, sin foco;
datos del motor en `D:\TECNONAV-BUILD\datos-prueba\motor-ui`; página local en 127.0.0.1:18462).
Runtime de WebView2 (Evergreen): 158.0.4370.45. Pantalla del equipo de prueba: `devicePixelRatio` = 1.

## API nueva (todo opt-in por vista; por omisión el motor se comporta como antes)

- `WebView::set_ui_handler(FnMut(UiEvent) + 'static)` y `WebView::set_ui_options(UiOptions) -> Result<()>`.
  `UiOptions { context_menu, dialogs, status_bar, zoom_control, downloads, find_shortcuts, print_shortcut }`
  (`UiOptions::all()`, `Default` = todo apagado). Los eventos van por un manejador aparte para no tocar `WebViewEvent`.
- `UiEvent`: `ContextMenu(ContextMenuRequest)`, `FindMatchCount(i32)`, `FindActiveIndex(i32)`, `Shortcut(Shortcut)`,
  `Download(DownloadRequest)`, `DownloadProgress(DownloadProgress)`, `ScriptDialog(ScriptDialogRequest)`,
  `Auth(AuthRequest)`, `StatusText(String)`, `ZoomChanged(f64)`. El `Debug` de `UiEvent` solo dice el nombre.
- Menú: `ContextMenuRequest { x, y, target, editable, selection (<=256), link, image, items: Vec<MenuItem> }` con
  `choose(id)`, `dismiss()`, `use_engine_menu()`; soltarla sin responder deja salir el menú del motor (respaldo).
  `MenuItem { id, name (canónico en inglés), key: CommandKey, label, enabled, checked, kind, children }`.
- Buscar: `find_start(text, match_case, whole_word)`, `find_next()`, `find_previous()`, `find_stop()`. Ventana del motor
  siempre suprimida; resalta todas las coincidencias.
- Imprimir: `print_to_printer(&PrintSettings, done)`, `print_to_pdf(&Path, &PrintSettings, done)`,
  `show_system_print_dialog()`. `PrintSettings::validate()`; rango de páginas validado (`1-3, 5`).
- Descargas: `DownloadRequest { info, accept(), save_to(path), cancel() }` (soltarla guarda en la ruta propuesta),
  `DownloadProgress { id, bytes, total, state, path }`, `download_cancel/pause/resume(id)`,
  `engine_download_dialog_open()`, `close_engine_download_dialog()`.
- Avisos: `ScriptDialogRequest { kind, message (<=4096), default_text, origin, accept(Option<&str>), cancel() }`;
  `AuthRequest { origin, realm, submit(Credentials), cancel() }` con `Credentials` en `Zeroizing`, sin `Debug` con contenido.
- Zoom y estado: `zoom()`, `set_zoom(f) -> Result<f64>` (tope 0.25..=5.0), `UiEvent::ZoomChanged`, `UiEvent::StatusText`.
- Atajos: con `find_shortcuts` Ctrl+F, F3, Mayús+F3, Ctrl+G, Ctrl+Mayús+G; con `print_shortcut` Ctrl+P. Llegan como
  `UiEvent::Shortcut` y se marcan `Handled` en `AcceleratorKeyPressed`; los demás atajos del motor no se tocan.

## Hallazgos medidos en el motor real

1. El motor NO avisa `ZoomFactorChanged` cuando el cambio sale de `SetZoomFactor`. Por eso `set_zoom` avisa el suyo
   (sin repetir si el factor no cambió). El aviso del motor por zoom de la persona (Ctrl+rueda) no se pudo simular: el
   Ctrl+rueda sintético del protocolo de depuración no cuenta como zoom de la persona. Ese camino queda sin verificar.
2. `ContextMenuRequested.Location` viene relativa a la esquina de la vista; la API le suma el origen de la vista y entrega
   píxeles de la ventana (misma unidad que `set_bounds`). Comprobado con la vista en (40, 60): clic CSS (650, 500) llega
   como (690, 560), y igual en los otros cuatro objetivos.
3. `IsRequestedForMainFrame` salió `false` hasta en la página principal: se quitó de la API por no ser fiable.
4. `HasSourceUri` no alcanzó para la imagen: se lee `SourceUri` siempre que el objetivo es imagen.
5. La segunda descarga automática de una página dispara el permiso `MultipleDownloads` (`PermissionRequested`); la
   aplicación debe atenderlo (aquí `grant_once`) o la descarga no empieza.
6. Con `Handled(true)` en `DownloadStarting`, `IsDefaultDownloadDialogOpen` queda en `false` antes y después de terminar.
7. Nombres canónicos vistos (`MenuItem::name`): `back forward reload saveAs print moreTools share inspectElement
   openLinkInNewWindow saveLinkAs copyLinkLocation saveImageAs copyImage copyImageLocation magnifyImage emoji undo redo cut
   copy paste pasteAndMatchStyle selectAll copyLinkToHighlight`. Los elementos sin nombre canónico llegan como `other`
   (por ejemplo «Importar contraseñas» y «Dirección de escritura» en un campo editable): la app debe ocultarlos.
8. Seleccionar todo desde el menú propio (`choose(id)` del campo editable) lo ejecutó el motor: selección de 5 de 5.
9. Atajos: `SetAreBrowserAcceleratorKeysEnabled(false)` apaga TODOS los atajos de navegador (buscar, imprimir, recargar,
   zoom, DevTools, teclas de adelante y atrás), según la documentación de Microsoft; se descartó. Se usa
   `AcceleratorKeyPressed` tecla por tecla (la lógica pura está probada con unidad). Sin verificar en el motor: el
   laboratorio no puede pulsar teclas sin tomar el foco, así que Ctrl+F y Ctrl+P reales no se probaron.

## Registros (regla 6)

Los registros nuevos dicen solo conteos y tipos (`menú contextual pedido: N comandos`, `descarga nueva: id N`,
`diálogo de página pedido: tipo N`, `autenticación pedida`). Nunca direcciones, nombres de archivo, textos ni credenciales.
Sin temporizadores ni hilos nuevos en el producto: los manejadores son de eventos del motor; los de búsqueda se registran
la primera vez que se busca y los de estado solo mientras la barra de estado es propia.

## Salida real del laboratorio (`interfaz_propia.exe`, 40 de 40 comprobaciones)

```text
runtime: Ok("158.0.4370.45")
set_ui_options(all) = Ok(())
[   266 ms] --- paso Load
[   352 ms]   [OK ] la página local cargó: DomReady
[   475 ms] --- paso Dpr
[   541 ms]   [OK ] escala de la pantalla leída (devicePixelRatio): dpr:1
[   551 ms] --- paso FindAll
[   561 ms]   coincidencia activa: 1
[   561 ms]   coincidencias: 9
[   562 ms]   [OK ] find_start da 9 coincidencias: contador = 9
[   562 ms] --- paso FindCase
[   564 ms]   coincidencia activa: 1
[   564 ms]   coincidencias: 8
[   564 ms]   [OK ] find_start da 8 coincidencias: contador = 8
[   564 ms] --- paso FindWord
[   566 ms]   coincidencia activa: 1
[   566 ms]   coincidencias: 7
[   566 ms]   [OK ] find_start da 7 coincidencias: contador = 7
[   566 ms] --- paso FindNav
[   567 ms]   coincidencia activa: 2
[   567 ms]   [OK ] find_next mueve la coincidencia activa: índice 2
[   567 ms]   coincidencias: 7
[   568 ms]   coincidencia activa: 1
[   568 ms]   [OK ] find_previous mueve la coincidencia activa: índice 1
[   568 ms]   coincidencias: 7
[   568 ms] --- paso Pdf
[   601 ms]   [OK ] print_to_pdf escribe un PDF no vacío: resultado ok=true, 21462 bytes
[   602 ms] --- paso PrintChecks
[   602 ms]   [OK ] rango «3-1» rechazado: validate() = Err
[   602 ms]   [OK ] rango «1-2, 4» aceptado: validate() = Ok
[   602 ms]   [OK ] zoom 9.0 se topa en 5.0: clamp_zoom
[   611 ms]   resultado de imprimir a impresora inexistente: Ok(PrinterUnavailable)
[   611 ms]   [OK ] print_to_printer con impresora inexistente no imprime: Ok(PrinterUnavailable)
[   612 ms] --- paso Zoom
[   612 ms]   zoom: 1.5
[   612 ms]   zoom: 5
[   612 ms]   [OK ] set_zoom(9.0) se topa en 5.0: Some(5.0)
[   612 ms]   [OK ] zoom() lee de vuelta lo aplicado: Some(5.0)
[   612 ms]   [OK ] set_zoom avisa ZoomChanged 1.5 y 5.0: [1.5, 5.0]
[   612 ms]   zoom: 1
[   613 ms] --- paso ZoomUser
[  4001 ms]   zoom de la persona (Ctrl+rueda) NO simulable sin ratón real; sin aviso del motor
[  4003 ms] --- paso DialogAlert
[  4004 ms]   diálogo: Alert, mensaje de 20 caracteres, origen http://127.0.0.1:18462
[  4004 ms]   [OK ] alert llega al evento con mensaje y origen: «hola desde la pagina» de http://127.0.0.1:18462
[  4004 ms] --- paso DialogConfirmOk
[  4005 ms]   diálogo: Confirm, mensaje de 7 caracteres, origen http://127.0.0.1:18462
[  4006 ms]   [OK ] confirm aceptado devuelve true a la página: confirm:true
[  4006 ms] --- paso DialogConfirmCancel
[  4006 ms]   diálogo: Confirm, mensaje de 9 caracteres, origen http://127.0.0.1:18462
[  4007 ms]   [OK ] confirm cancelado devuelve false a la página: cancel:false
[  4007 ms] --- paso DialogPrompt
[  4007 ms]   diálogo: Prompt, mensaje de 6 caracteres, origen http://127.0.0.1:18462
[  4007 ms]   [OK ] prompt trae el texto por omisión: «x»
[  4008 ms]   [OK ] prompt devuelve el texto de la app a la página: prompt:Ana
[  4008 ms] --- paso Download
[  4013 ms]   descarga 1: nombre file.bin, total Some(600000), mime application/octet-stream, host 127.0.0.1
[  4013 ms]   [OK ] descarga nueva trae nombre, tamaño, MIME y host: DownloadInfo { id: 1 } / file.bin / Some(600000)
[  4013 ms]   [OK ] el globo de descargas del motor no está abierto: IsDefaultDownloadDialogOpen = Some(false)
[  4164 ms]   progreso id 1: 600000 de Some(600000) bytes, InProgress
[  4236 ms]   progreso id 1: 600000 de Some(600000) bytes, Completed
[  4237 ms]   [OK ] descarga llega a «terminada» con el archivo completo: 600000 bytes en disco, 2 avisos de progreso
[  4237 ms]   [OK ] hubo avisos de progreso antes de terminar: 2
[  4237 ms]   [OK ] sin globo del motor al terminar: Some(false)
[  4238 ms] --- paso DownloadCancel
[  4239 ms]   permiso pedido: MultipleDownloads (se concede una vez)
[  4242 ms]   descarga 2: nombre slow.bin, total Some(4000000), mime application/octet-stream, host 127.0.0.1
[  4755 ms]   progreso id 2: 1000000 de Some(4000000) bytes, InProgress
[  4756 ms]   download_cancel -> Some(true)
[  4757 ms]   progreso id 2: 0 de Some(4000000) bytes, Interrupted(Canceled)
[  4758 ms]   [OK ] download_cancel interrumpe con motivo «cancelada»: Canceled
[  4758 ms] --- paso Menu(0)
[  4761 ms]   menú: x=690 y=560 objetivo=Page editable=false selección=0 caracteres, enlace=false, imagen=false
[  4761 ms]     id  33000 | back                       | Back | Atrás | Command (apagado)
[  4762 ms]     id  33001 | forward                    | Forward | Avanzar | Command
[  4762 ms]     id  33002 | reload                     | Reload | Actualizar | Command
[  4762 ms]     id     -1 | other                      | Other |  | Separator
[  4762 ms]     id  35004 | saveAs                     | SaveAs | Guardar como | Command
[  4762 ms]     id  35003 | print                      | Print | Imprimir | Command
[  4762 ms]     id     -1 | other                      | Other |  | Separator
[  4763 ms]     id  52890 | moreTools                  | MoreTools | Más herramientas | Submenu
[  4763 ms]         hijo id 50460 | share | Share
[  4763 ms]     id     -1 | other                      | Other |  | Separator
[  4763 ms]     id  50162 | inspectElement             | InspectElement | Inspeccionar | Command
[  4763 ms]   [OK ] clic derecho en pagina: objetivo Page: Page
[  4763 ms]   [OK ] clic derecho en pagina: posición en píxeles de la ventana (escala 1): esperado (690,560) recibido (690,560)
[  4763 ms] --- paso Menu(1)
[  4765 ms]   menú: x=390 y=180 objetivo=Link editable=false selección=0 caracteres, enlace=true, imagen=false
[  4766 ms]     id  50101 | openLinkInNewWindow        | OpenLinkInNewWindow | Abrir vínculo en una nueva ventana | Command
[  4766 ms]     id     -1 | other                      | Other |  | Separator
[  4766 ms]     id  50103 | saveLinkAs                 | SaveLinkAs | Guardar vínculo como | Command
[  4766 ms]     id  50104 | copyLinkLocation           | CopyLinkLocation | Copiar vínculo | Command
[  4766 ms]     id     -1 | other                      | Other |  | Separator
[  4766 ms]     id  52890 | moreTools                  | MoreTools | Más herramientas | Submenu
[  4766 ms]         hijo id 50460 | share | Share
[  4766 ms]     id     -1 | other                      | Other |  | Separator
[  4766 ms]     id  50162 | inspectElement             | InspectElement | Inspeccionar | Command
[  4766 ms]   [OK ] clic derecho en enlace: objetivo Link: Link
[  4766 ms]   [OK ] clic derecho en enlace: posición en píxeles de la ventana (escala 1): esperado (390,180) recibido (390,180)
[  4766 ms]   [OK ] enlace trae su dirección: link
[  4766 ms] --- paso Menu(2)
[  4768 ms]   menú: x=390 y=310 objetivo=Image editable=false selección=0 caracteres, enlace=false, imagen=true
[  4768 ms]     id  50120 | saveImageAs                | SaveImageAs | Guardar imagen como | Command
[  4768 ms]     id  50122 | copyImage                  | CopyImage | Copiar imagen | Command
[  4768 ms]     id  50121 | copyImageLocation          | CopyImageLocation | Copiar vínculo de imagen | Command
[  4768 ms]     id     -1 | other                      | Other |  | Separator
[  4768 ms]     id  52890 | moreTools                  | MoreTools | Más herramientas | Submenu
[  4768 ms]         hijo id 52525 | magnifyImage | Other
[  4768 ms]         hijo id 50460 | share | Share
[  4768 ms]     id     -1 | other                      | Other |  | Separator
[  4769 ms]     id  50162 | inspectElement             | InspectElement | Inspeccionar | Command
[  4769 ms]   [OK ] clic derecho en imagen: objetivo Image: Image
[  4769 ms]   [OK ] clic derecho en imagen: posición en píxeles de la ventana (escala 1): esperado (390,310) recibido (390,310)
[  4769 ms]   [OK ] imagen trae su dirección: image
[  4769 ms] --- paso Menu(3)
[  4772 ms]   menú: x=390 y=395 objetivo=Editable editable=true selección=0 caracteres, enlace=false, imagen=false
[  4772 ms]     id  50220 | emoji                      | Emoji | Emoji | Command
[  4772 ms]     id     -1 | other                      | Other |  | Separator
[  4772 ms]     id  52999 | other                      | Other | Importar contraseñas | Command
[  4772 ms]     id     -1 | other                      | Other |  | Separator
[  4773 ms]     id  50154 | undo                       | Undo | Deshacer | Command (apagado)
[  4773 ms]     id  50155 | redo                       | Redo | Rehacer | Command (apagado)
[  4773 ms]     id     -1 | other                      | Other |  | Separator
[  4773 ms]     id  50151 | cut                        | Cut | Cortar | Command (apagado)
[  4773 ms]     id  50150 | copy                       | Copy | Copiar | Command (apagado)
[  4774 ms]     id  50152 | paste                      | Paste | Pegar | Command
[  4774 ms]     id  50157 | pasteAndMatchStyle         | PasteAsPlainText | Pegar como texto sin formato | Command
[  4774 ms]     id  50156 | selectAll                  | SelectAll | Seleccionar todo | Command
[  4774 ms]     id     -1 | other                      | Other |  | Separator
[  4774 ms]     id  57328 | other                      | Other | Dirección de escrituras | Submenu
[  4774 ms]         hijo id 57311 | other | Other
[  4774 ms]         hijo id 41122 | other | Other
[  4774 ms]         hijo id 41123 | other | Other
[  4775 ms]     id     -1 | other                      | Other |  | Separator
[  4775 ms]     id  52890 | moreTools                  | MoreTools | Más herramientas | Submenu
[  4775 ms]         hijo id 50460 | share | Share
[  4775 ms]         hijo id 50221 | other | Other
[  4775 ms]     id     -1 | other                      | Other |  | Separator
[  4776 ms]     id  50162 | inspectElement             | InspectElement | Inspeccionar | Command
[  4776 ms]   [OK ] clic derecho en campo editable: objetivo Editable: Editable
[  4776 ms]   [OK ] clic derecho en campo editable: posición en píxeles de la ventana (escala 1): esperado (390,395) recibido (390,395)
[  4776 ms] --- paso PrepSelect
[  4778 ms] --- paso Menu(4)
[  4780 ms]   menú: x=390 y=480 objetivo=Selection editable=false selección=29 caracteres, enlace=false, imagen=false
[  4780 ms]     id  50150 | copy                       | Copy | Copiar | Command
[  4780 ms]     id  50158 | copyLinkToHighlight        | Other | Copiar vínculo para resaltar | Command (apagado)
[  4780 ms]     id  35003 | print                      | Print | Imprimir | Command
[  4780 ms]     id     -1 | other                      | Other |  | Separator
[  4780 ms]     id  52890 | moreTools                  | MoreTools | Más herramientas | Submenu
[  4780 ms]         hijo id 50460 | share | Share
[  4780 ms]     id     -1 | other                      | Other |  | Separator
[  4780 ms]     id  50162 | inspectElement             | InspectElement | Inspeccionar | Command
[  4780 ms]   [OK ] clic derecho en texto seleccionado: objetivo Selection: Selection
[  4781 ms]   [OK ] clic derecho en texto seleccionado: posición en píxeles de la ventana (escala 1): esperado (390,480) recibido (390,480)
[  4781 ms]   [OK ] texto seleccionado recortado y presente: 29 caracteres
[  4781 ms] --- paso MenuChoose
[  4783 ms]   menú: x=390 y=395 objetivo=Editable editable=true selección=0 caracteres, enlace=false, imagen=false
[  4783 ms]     id  50220 | emoji                      | Emoji | Emoji | Command
[  4783 ms]     id     -1 | other                      | Other |  | Separator
[  4783 ms]     id  52999 | other                      | Other | Importar contraseñas | Command
[  4783 ms]     id     -1 | other                      | Other |  | Separator
[  4783 ms]     id  50154 | undo                       | Undo | Deshacer | Command (apagado)
[  4783 ms]     id  50155 | redo                       | Redo | Rehacer | Command (apagado)
[  4784 ms]     id     -1 | other                      | Other |  | Separator
[  4784 ms]     id  50151 | cut                        | Cut | Cortar | Command (apagado)
[  4784 ms]     id  50150 | copy                       | Copy | Copiar | Command (apagado)
[  4784 ms]     id  50152 | paste                      | Paste | Pegar | Command
[  4784 ms]     id  50157 | pasteAndMatchStyle         | PasteAsPlainText | Pegar como texto sin formato | Command
[  4784 ms]     id  50156 | selectAll                  | SelectAll | Seleccionar todo | Command
[  4784 ms]     id     -1 | other                      | Other |  | Separator
[  4784 ms]     id  57328 | other                      | Other | Dirección de escrituras | Submenu
[  4784 ms]         hijo id 57311 | other | Other
[  4784 ms]         hijo id 41122 | other | Other
[  4784 ms]         hijo id 41123 | other | Other
[  4784 ms]     id     -1 | other                      | Other |  | Separator
[  4784 ms]     id  52890 | moreTools                  | MoreTools | Más herramientas | Submenu
[  4784 ms]         hijo id 50460 | share | Share
[  4784 ms]         hijo id 50221 | other | Other
[  4784 ms]     id     -1 | other                      | Other |  | Separator
[  4785 ms]     id  50162 | inspectElement             | InspectElement | Inspeccionar | Command
[  5088 ms]   [OK ] comando elegido (selectAll) lo ejecuta el motor: sel:5
[  5089 ms] --- paso End
[  5089 ms] === RESULTADO: 40 de 40 comprobaciones bien
```

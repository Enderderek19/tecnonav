# Uso · actualización automática (1.16.0) · 2026-12-05

**Sin recorrido: auditado desde código.** TECNO NAV es una aplicación de escritorio; no se compiló ni se lanzó `tecnonav.exe` y no se abrió `%LOCALAPPDATA%\TecnoNav`. Lo que depende de ver la ventana o de correr el instalador va marcado «Sin verificar».

Alcance: `crates/tn-pages/assets/consentimiento.html` y `.js` (casilla nueva y su detalle), `crates/tn-pages/assets/ajustes.html` y `.js` (Ajustes › Privacidad y escudo), `crates/tn-pages/assets/ayuda.html#sale-del-equipo`, aviso de Windows de `crates/tn-app/src/app.rs` (`on_update_ready`) y lo que ese aviso promete (`crates/tn-app/src/update.rs`, `crates/tn-app/src/main.rs`, `crates/tn-shell/src/toast.rs`, `instalador/tecnonav.iss`).
Personas revisadas (las de `docs/auditorias/2026-12-01-experiencia.md`): Doña Marta (63, poco técnica), Julián (recepción), Carlos (viene de Brave), Ana (soporte, explica por teléfono).
Capturas: sin recorrido.

**Líneas:** tomadas del árbol de trabajo el 2026-12-05 a las 17:14. Otra sesión estaba cambiando `update.rs`, `main.rs` y `app.rs` mientras se auditaba; si una línea no coincide, ubique por el nombre de la función o por el texto citado.

## Resumen

La decisión de fábrica (encendida) es la correcta y nada sale del equipo antes de pulsar «Empezar» (comprobado en `app.rs:1048-1058` y `on_consent`). Lo que falla es lo que la persona lee y lo que pasa alrededor de la decisión: a quien ya usaba TECNO NAV se le da la «bienvenida» otra vez y se le apaga SmartScreen sin avisar; Ajustes puede guardar la actualización apagada sin que nadie lo decida; y el aviso de Windows trae dos botones («Abrir», «Cerrar») que aquí no significan nada.
Los textos usan «Instalar solas», «GitHub» e «IP» sin explicarlos y dicen «a mano» sin decir cómo. Con los cambios de abajo la persona entiende en una lectura qué pasa, cuándo, qué sale y cómo se deshace.

Ya resuelto mientras se auditaba (no es hallazgo): apagar la opción con una versión ya descargada. `install_pending_update` (`main.rs:797-805`) ahora lee el consentimiento y no instala si está apagada.

## Vocabulario único (vale para todos los hallazgos)

| Cosa | Palabra que se usa siempre | No usar |
|---|---|---|
| La función | «Actualización automática» | «Instalar solas las versiones nuevas» (se lee también como «instalar solo las versiones nuevas») |
| Lo que llega | «versión nueva», «versiones nuevas» | «update», «release» |
| Cuándo se instala | «cuando usted cierra TECNO NAV» (en el detalle: «todas las ventanas de TECNO NAV») | «al reiniciar» |
| A dónde se consulta | «GitHub, el sitio donde TECNOSOFTT las publica» la primera vez en cada pantalla | «GitHub» a secas |
| Lo que GitHub ve | «la dirección IP de este equipo» | «la IP» a secas |
| Estado de fábrica | «viene encendida», «viene apagada» | «encendido», «apagado» en textos fijos (dejan de ser verdad cuando la persona cambia la opción) |

## Flujos medidos

| Tarea | Rol | Pasos hoy | Pasos propuestos | Atasco principal |
|---|---|---|---|---|
| Primera vez: decidir y empezar | Doña Marta | 1 clic («Empezar») | 1 clic | No sabe qué es GitHub ni cuándo se instala; «Instalar solas» se lee de dos formas (U-3) |
| Ya usaba TECNO NAV y abre la 1.16.0 | Julián, Carlos | 1 clic («Empezar») | 1 clic («Guardar y continuar») | Cree que se reinició todo; SmartScreen se le apaga sin avisar (U-1) |
| Cambiar SmartScreen en Ajustes sin haber respondido la pantalla nueva | Carlos | Ajustes › Privacidad y escudo › interruptor | igual | La actualización queda guardada como apagada sin que la haya tocado (U-5) |
| Recibir una versión nueva | todos | 1 clic obligado para quitar el aviso fijo, entre «Abrir» y «Cerrar» | 0 | No sabe si debe cerrar ya ni qué hace cada botón (U-2) |
| Instalar a mano con la opción apagada | Ana | sin camino: ningún texto dice dónde | Ayuda › enlace › descargar › ejecutar | «a mano» sin instrucción (U-6) |
| Saber si ya se actualizó | Ana, Doña Marta | menú › Ajustes › Acerca de y recordar el número anterior | 0 (aviso al abrir) | Ninguna señal después de instalar (U-9) |

## Hallazgos

### U-1 · A quien ya usaba TECNO NAV se le da la «bienvenida» otra vez y se le apaga SmartScreen sin avisar · Importante

- Dónde: `crates/tn-app/src/app.rs:1048-1056` (abre el consentimiento si la versión guardada es menor que `CONSENT_VERSION`), `crates/tn-pages/assets/consentimiento.html:22` (título), `:39-40` (casilla de SmartScreen sin marcar y rótulo «apagada»), `:84` (botón «Empezar»), `crates/tn-pages/assets/consentimiento.js:19` (marca `empezar`) y `:23`, y el final de `on_consent` en `app.rs` (va a la nueva pestaña con `#empezar`).
- Quién lo sufre: todos los que ya tienen TECNO NAV instalado (el equipo interno entero al pasar a 1.16.0).
- Qué pasa: (a) la pantalla dice «Bienvenido a TECNO NAV» y «Empezar» a alguien que lleva semanas usándolo; Doña Marta entiende que se borró todo. (b) La casilla de SmartScreen sale sin marcar y rotulada «Opcional · apagada» aunque la persona la tenía encendida; al pulsar «Empezar» se guarda `smartscreen: false` y la protección se apaga sin que nadie lo haya decidido. (c) Después vuelve a salir la fila «Para empezar» (importar marcadores, navegador predeterminado) como si fuera la primera vez.
- Instrucción para el implementador:
  1. `app.rs:1055`: abrir la página con marcas en el ancla (`page_of` ya acepta `#`, `crates/tn-pages/src/bridge.rs:113-116`):
     ```rust
     let url = match self.consent.as_ref() {
         None => tn_pages::CONSENT_URL.to_owned(),
         Some(c) if c.smartscreen => format!("{}#novedad,smartscreen", tn_pages::CONSENT_URL),
         Some(_) => format!("{}#novedad", tn_pages::CONSENT_URL),
     };
     self.open_tab(&url, None, self.context);
     ```
     Cambiar el texto del registro de la línea 1054 a «se muestra el consentimiento».
  2. `consentimiento.html`: poner `id="titulo"` al `<h1>` (línea 22), `id="lineas"` al `<ul class="welcome-lines">` (línea 24), `id="tag-smartscreen"` al `<p class="tag">` de la línea 40, y añadir justo después del `</ul>` de la línea 28:
     `<p id="novedad" hidden>TECNO NAV ahora puede actualizarse solo. Es lo único que cambió: sus marcadores, su historial y sus contraseñas siguen igual. Revise las dos opciones y pulse «Guardar y continuar».</p>`
  3. `consentimiento.js`, al inicio de la función, después de declarar `boton`:
     ```js
     var marcas = location.hash.slice(1).split(',');
     var novedad = marcas.indexOf('novedad') !== -1;
     if (novedad) {
       document.title = 'Novedad en TECNO NAV';
       document.getElementById('titulo').textContent = 'Hay una opción nueva en TECNO NAV';
       document.getElementById('lineas').hidden = true;
       document.getElementById('novedad').hidden = false;
       boton.textContent = 'Guardar y continuar';
       if (marcas.indexOf('smartscreen') !== -1) {
         document.getElementById('smartscreen').checked = true;
         document.getElementById('tag-smartscreen').textContent =
           'Opcional · usted la tiene encendida · se cambia después en Ajustes';
       }
     }
     ```
     y en el `submit` dejar la marca `localStorage.setItem('empezar', '1')` solo si `!novedad`.
  4. `app.rs`, `on_consent`: guardar `let returning = self.consent.is_some();` antes de `self.consent = Some(consent)` y navegar a `tn_pages::NEW_TAB_URL` sin `#empezar` cuando `returning` es verdadero.
  El mensaje del puente no cambia (sigue siendo `consentimiento` con `version`, `smartscreen`, `actualizaciones`).
- Cómo verificar: carpeta de pruebas en `$env:TECNONAV_DATOS` con un `ajustes.json` cuyo bloque sea `"consentimiento": {"version": 1, "fecha": "2026-11-26T00:00:00Z", "smartscreen": true}`. Abrir con `scripts\capturar-ventana.ps1` (1280×800, fuera de pantalla): el título es «Hay una opción nueva en TECNO NAV», la casilla de SmartScreen sale marcada y el botón dice «Guardar y continuar». Pulsarlo: `ajustes.json` queda con `version: 2`, `smartscreen: true`, `actualizaciones: true` y la nueva pestaña no muestra «Para empezar». Repetir sin `ajustes.json`: sale «Bienvenido a TECNO NAV», «Empezar» y luego «Para empezar».

### U-2 · El aviso de Windows trae «Abrir» y «Cerrar», que aquí no significan nada, y no dice que no hay que hacer nada · Importante

- Dónde: `crates/tn-app/src/app.rs:2568-2578` (`on_update_ready`: «La versión X de TECNO NAV está lista» · «Se instala sola cuando cierre todas las ventanas de TECNO NAV.»), `crates/tn-shell/src/toast.rs:57-75` (`toast_xml`: `scenario="reminder"`, acciones «Abrir» y «Cerrar», sonido de recordatorio).
- Quién lo sufre: todos; sobre todo Doña Marta.
- Qué pasa: el aviso reutiliza la plantilla de los avisos de sitios. Queda fijo en pantalla con sonido hasta que la persona pulsa algo. «Abrir» no hace nada (`|| {}`). «Cerrar» está junto a un texto que dice «cuando cierre todas las ventanas de TECNO NAV»: unos lo pulsarán creyendo que cierra el navegador para instalar y otros no se atreverán por miedo a perder lo que tienen abierto. El texto no aclara que puede seguir trabajando ni que sus datos no se tocan, y empuja a cerrar ya.
- Instrucción para el implementador:
  1. `crates/tn-shell/src/toast.rs`: añadir `pub fn show_own_toast(title: &str, body: &str, attribution: &str) -> windows::core::Result<()>` para avisos del propio TECNO NAV. Mismo `binding` e imagen que `toast_xml`, pero con esta envoltura: `<toast duration="long" activationType="foreground" launch="propio">`, sin `scenario`, sin `<audio>`, y un solo botón: `<actions><action content="Entendido" arguments="dismiss" activationType="system"/></actions>`. Sin manejador `Activated`. Exportarla en `crates/tn-shell/src/lib.rs:68`. Añadir una prueba como `xml_escapes_page_text` que compruebe que el XML propio no contiene `scenario=` ni «Abrir» y sí «Entendido». `show_toast` (avisos de sitios) no se toca.
  2. `app.rs:2569-2574`: llamar a `tn_shell::show_own_toast` con estos textos literales:
     - título: `Hay una versión nueva de TECNO NAV`
     - cuerpo: `No tiene que hacer nada. La versión {version} se instala sola la próxima vez que cierre TECNO NAV. Sus datos no se tocan.`
     - atribución: `Actualización automática`
  3. Es un cambio en `tn-shell` y en el cableado de `tn-app`: corre `scripts\presupuesto.ps1 -Rapido` antes del commit (regla 13 del proyecto).
- Cómo verificar: prueba de XML en `cargo test -p tn-shell`. Con copia instalada de prueba (identidad de avisos registrada) y una versión mayor publicada: el aviso aparece unos 25 segundos, tiene un solo botón «Entendido», se va solo y queda en el centro de avisos de Windows. Hacerlo en escritorio aparte, sin quitar el foco al dueño.

### U-3 · La casilla y el detalle de la bienvenida no se entienden a la primera · Importante

- Dónde: `crates/tn-pages/assets/consentimiento.html:33` (casilla), `:34` (rótulo), `:53-55` (detalle), `:40` y `:66` (rótulos de SmartScreen, por coherencia en la misma pantalla).
- Quién lo sufre: Doña Marta al decidir; Ana al explicarlo por teléfono.
- Qué pasa: «Instalar solas las versiones nuevas» se lee también como «instalar solo las versiones nuevas». «Se consulta GitHub una vez al día» nombra algo que la persona no conoce sin decir qué es. La casilla no dice cuándo se instala (lo primero que alguien quiere saber: «¿me va a interrumpir?»). El detalle dice «tendrá que instalar las versiones nuevas a mano» sin decir cómo, y «la IP» sin explicar. Los rótulos «encendido» y «apagado» son texto fijo: dejan de ser verdad en cuanto la persona marca o desmarca.
- Instrucción para el implementador: reemplazar estos textos, literales:
  - Línea 33, contenido del `<span>`: `Actualizar TECNO NAV automáticamente. Las versiones nuevas y sus correcciones de seguridad se instalan solas al cerrar el navegador. Se consulta una vez al día GitHub, el sitio donde TECNOSOFTT las publica.`
  - Línea 34: `Recomendado · viene encendida · se cambia después en Ajustes`
  - Línea 40: `Opcional · viene apagada · se cambia después en Ajustes` (si aplica U-1, este es el texto por defecto del elemento `tag-smartscreen`).
  - Línea 53, `<h2>`: `Actualización automática de TECNO NAV`
  - Línea 54: `Recomendado · viene encendida`
  - Línea 55, `<p>`: `Una vez al día, al abrir el navegador, TECNO NAV pregunta a GitHub (github.com, el sitio donde TECNOSOFTT publica el programa) si hay una versión nueva. Si la hay, la descarga, comprueba que es la auténtica de TECNOSOFTT y la instala cuando usted cierra todas las ventanas de TECNO NAV. No le interrumpe ni toca sus datos. GitHub ve la dirección IP de este equipo, como cualquier sitio que usted visita; no se envía nada suyo. Si la apaga, TECNO NAV se queda en la versión que tiene, sin las correcciones nuevas, hasta que usted instale la siguiente a mano; en Ayuda se explica cómo.`
  - Línea 66: `Opcional · viene apagado`
  La casilla sigue marcada de fábrica (`checked`) y sigue primera. La línea 27 («Nada opcional sale sin su permiso.») se conserva: es verdad, la consulta no arranca hasta pulsar el botón. El texto cambia de redacción, no de contenido: `CONSENT_VERSION` se queda en 2.
- Cómo verificar: captura de la bienvenida a 1280×800 y a 360 px de ancho: la casilla ocupa como mucho cuatro renglones y el botón sigue a la vista (la barra `consent-bar` es fija abajo). Lectura en voz alta por alguien que no conozca el proyecto: debe poder decir qué pasa, cuándo y cómo se apaga.

### U-4 · La opción en Ajustes es una sola frase de cincuenta palabras y no se llama como la gente la busca · Importante

- Dónde: `crates/tn-pages/assets/ajustes.html:125` (cabecera), `:143` (nombre), `:144` (descripción).
- Quién lo sufre: quien entra a Ajustes buscando «actualizaciones»; Ana al guiar por teléfono.
- Qué pasa: el nombre «Instalar solas las versiones nuevas» tiene la misma doble lectura que en la bienvenida y no contiene la palabra «actualización», que es la que la gente conoce del celular. La descripción mete cinco ideas en una frase y usa «GitHub» e «IP» sin explicar. La cabecera dice «versiones nuevas … que se recomienda dejar encendidas», que no se entiende (las versiones no se encienden).
- Instrucción para el implementador: reemplazar, literales:
  - Línea 125: `Usted decide qué sale de este equipo. Lo opcional empieza apagado; solo la actualización automática viene encendida, porque trae las correcciones de seguridad.`
  - Línea 143, `set-name`: `Actualización automática`
  - Línea 144, descripción (añadir `id="actualizaciones-texto"` al `<span>`): `Las versiones nuevas de TECNO NAV se instalan solas cuando usted lo cierra, con sus correcciones de seguridad. Para buscarlas, una vez al día se consulta GitHub, el sitio donde TECNOSOFTT las publica. GitHub ve la dirección IP de este equipo; no se envía nada suyo. Si la apaga, TECNO NAV se queda en la versión que tiene hasta que usted instale la siguiente a mano; en Ayuda se explica cómo.`
  No poner enlaces dentro del `<label class="set">`; el enlace «Ver el detalle de lo que sale de este equipo» de la línea 132 ya lleva a Ayuda. El orden de las dos filas se invierte: primero «Actualización automática» (recomendada), después SmartScreen (opcional), igual que en la bienvenida.
- Cómo verificar: abrir `tecnonav:ajustes`, pestaña «Privacidad y escudo»: la primera fila es «Actualización automática» y su descripción son cuatro frases cortas. Cambiar el interruptor y volver a abrir Ajustes: conserva el valor.

### U-5 · Ajustes muestra la opción apagada a quien todavía no respondió, y la guarda apagada al tocar otra cosa · Importante

- Dónde: `crates/tn-app/src/app/ajustes_flow.rs:362-369` (`actualizaciones: consent.is_some_and(|c| c.updates)`, `consentimiento: consent.is_some()`), `crates/tn-pages/assets/ajustes.js:550-558` (`enviarPrivacidad` manda los dos valores), `crates/tn-pages/assets/ajustes.html:127` (aviso «Todavía no respondió…»).
- Quién lo sufre: quien entra a Ajustes antes de responder la bienvenida, y todo usuario existente que deje la pestaña de la novedad sin responder.
- Qué pasa: sin consentimiento, o con consentimiento de la versión 1, el interruptor sale apagado aunque la cabecera diga que viene encendido. Si la persona cambia SmartScreen, `enviarPrivacidad` manda también `actualizaciones: false` y `apply_privacy` lo guarda como consentimiento versión 2: la actualización queda apagada para siempre sin que nadie lo haya decidido, y la pantalla de la novedad ya no vuelve a salir. Además, con consentimiento de la versión 1 el aviso «Todavía no respondió la pantalla de bienvenida» no aparece.
- Instrucción para el implementador: en `ajustes_flow.rs`, antes de construir `SettingsState`:
  ```rust
  let answered = consent.filter(|c| c.version >= tn_pages::CONSENT_VERSION);
  ```
  y cambiar dos campos: `actualizaciones: answered.map_or(true, |c| c.updates),` y `consentimiento: answered.is_some(),`. `smartscreen` no cambia. Añadir una prueba: sin consentimiento y con consentimiento de versión 1, el estado de Ajustes trae `actualizaciones: true` y `consentimiento: false`.
- Cómo verificar: carpeta de pruebas sin `ajustes.json`; abrir Ajustes sin responder la bienvenida: el interruptor «Actualización automática» sale encendido y se ve el aviso «Todavía no respondió la pantalla de bienvenida». Encender SmartScreen: `ajustes.json` queda con `smartscreen: true` y `actualizaciones: true`. Repetir con consentimiento de versión 1.

### U-6 · Ayuda dice «encendido» como hecho fijo y nadie explica cómo instalar «a mano» · Importante

- Dónde: `crates/tn-pages/assets/ayuda.html:180` (párrafo nuevo), `:181` (SmartScreen «opcional, apagado», mismo defecto), y el texto «tendrá que instalar las versiones nuevas a mano» de `consentimiento.html:55` y `ajustes.html:144`.
- Quién lo sufre: quien apagó la opción (no vuelve a enterarse de que hay versión nueva: con la opción apagada no se consulta nada) y Ana cuando le preguntan «¿cómo la instalo?».
- Qué pasa: «a mano» es un callejón sin salida: ninguna pantalla dice de dónde se descarga el instalador ni qué hacer con él. El párrafo de Ayuda rotula «(recomendado, encendido)» aunque la persona lo haya apagado, no menciona el aviso de Windows que la persona va a ver y no dice cómo saber qué versión tiene.
- Instrucción para el implementador:
  1. Reemplazar el `<p>` de la línea 180 por: `<p><strong>Actualización automática de TECNO NAV (recomendada; viene encendida).</strong> Una vez al día, al abrir el navegador, TECNO NAV pregunta a GitHub (github.com, el sitio donde TECNOSOFTT publica el programa) si hay una versión nueva. Si la hay, la descarga, comprueba que es la auténtica de TECNOSOFTT y Windows le muestra el aviso «Hay una versión nueva de TECNO NAV». No tiene que hacer nada: se instala sola cuando usted cierra todas las ventanas de TECNO NAV, sin tocar sus datos. Espere unos segundos antes de volver a abrirlo. GitHub ve la dirección IP de este equipo, como cualquier sitio que usted visita; no se envía nada suyo. Se apaga en <a href="ajustes.html#privacidad">Ajustes, Privacidad y escudo</a>.</p>` (el nombre del aviso es el de U-2; si U-2 no se aplica, citar el título que tenga el aviso).
  2. En la línea 181 cambiar solo el rótulo a `(opcional; viene apagado)`.
  3. Añadir una fila nueva justo después del `</div>` que cierra `#sale-del-equipo` y antes de «Respaldarlos»:
     ```html
     <div id="actualizar-a-mano" class="set">
       <div class="set-text">
         <p class="set-name">Saber qué versión tiene y actualizar a mano</p>
         <p>Su versión está en <a href="ajustes.html#acerca">Ajustes, Acerca de</a>. Si apagó la actualización automática, descargue el instalador de la versión más nueva en <a href="https://github.com/Enderderek19/tecnonav/releases/latest">github.com/Enderderek19/tecnonav/releases</a>, cierre TECNO NAV y ábralo: se instala encima de la que tiene y sus datos se conservan. Una copia portátil (la carpeta sin instalador) no se actualiza sola: instale TECNO NAV con ese mismo instalador.</p>
       </div>
     </div>
     ```
     Es un enlace normal a un sitio externo, como los de `ajustes.html:297`; la página no carga contenido remoto.
- Cómo verificar: abrir `tecnonav:ayuda`, sección «Sus datos»: existe la fila «Saber qué versión tiene y actualizar a mano», su enlace abre la página de versiones y el de «Acerca de» lleva a esa pestaña de Ajustes. Desde Ajustes › Privacidad, «Ver el detalle de lo que sale de este equipo» sigue llevando a `#sale-del-equipo`.

### U-7 · En una copia portátil la opción promete algo que no ocurre · Importante

- Dónde: `crates/tn-app/src/update.rs:279-287` (`installed_copy`) y `:496-500` (`start_check`: una copia sin `unins000.exe` nunca consulta ni instala), frente a `consentimiento.html:33` y `ajustes.html:141-147`, que muestran la opción encendida igual.
- Quién lo sufre: quien usa la carpeta portátil de `scripts\empaquetar.ps1` (parte del equipo interno).
- Qué pasa: la bienvenida y Ajustes dicen que las versiones nuevas se instalan solas; en la copia portátil no pasa nunca y nada lo avisa. La persona cree estar al día y no recibe las correcciones de seguridad.
- Instrucción para el implementador: no ocultar ni deshabilitar la opción (la elección vale si luego se instala con el instalador); añadir una línea que diga la verdad.
  1. `update.rs`, `installed_copy`: guardar el resultado en un `static` de `std::sync::OnceLock<bool>` para que consultarlo desde la interfaz no vuelva al disco.
  2. `crates/tn-pages/src/bridge.rs`, `SettingsState`: campo nuevo `actualizaciones_posibles: bool` justo después de `actualizaciones`; llenarlo en `ajustes_flow.rs:363` con `crate::update::installed_copy()`. Actualizar la prueba del JSON de ajustes de `bridge.rs` (la que arma `SettingsState` con `tema: ThemeChoice::Dark`) y la fila `ajustes` de la tabla «Superficie expuesta» de `docs/seguridad.md`.
  3. `ajustes.html`, dentro del `set-text` de la fila de actualización, después de la descripción: `<span id="actualizaciones-portatil" hidden>Esta copia de TECNO NAV es portátil y no se actualiza sola. La opción vale cuando instale TECNO NAV con el instalador; en Ayuda se explica cómo.</span>` y en `ajustes.js`, donde se pinta el estado (línea 465): `document.getElementById('actualizaciones-portatil').hidden = datos.actualizaciones_posibles !== false;`
  4. Bienvenida: en `app.rs:1055` añadir la marca `portatil` al ancla cuando `!crate::update::installed_copy()` (queda, por ejemplo, `#portatil`, `#novedad,portatil` o `#novedad,smartscreen,portatil`); en `consentimiento.html`, después de la línea 34: `<p id="nota-portatil" hidden>Esta copia es portátil y no se actualiza sola. La opción vale cuando instale TECNO NAV con el instalador.</p>`; en `consentimiento.js`: `if (marcas.indexOf('portatil') !== -1) { document.getElementById('nota-portatil').hidden = false; }` (si U-1 no se aplica, declarar `marcas` igual que allí).
- Cómo verificar: compilación de desarrollo sin `TECNONAV_ACTUALIZACION_PRUEBA` (cuenta como portátil): la bienvenida y Ajustes muestran la línea de copia portátil. Con `$env:TECNONAV_ACTUALIZACION_PRUEBA=1` (cuenta como instalada): no la muestran.

### U-8 · Reabrir TECNO NAV justo después de cerrarlo puede chocar con la instalación · Importante · Sin verificar

- Dónde: `crates/tn-app/src/update.rs:59-64` (`/VERYSILENT`, sin ventana ni progreso), `:592-595` (lanza el instalador y sale) y `:53` (`MAX_ATTEMPTS`: tras tres intentos fallidos se descarta en silencio); `instalador/tecnonav.iss:61-62` (`CloseApplications=yes`, `RestartApplications=no`) y `:82` (`tecnonav.exe` sin `restartreplace`).
- Quién lo sufre: quien lee el aviso, cierra para «que se instale» y vuelve a abrir enseguida (lo que el texto actual invita a hacer).
- Qué pasa (deducido del código, no reproducido): durante los segundos que tarda el instalador no hay nada en pantalla. Si la persona abre TECNO NAV en ese rato, o el instalador encuentra `tecnonav.exe` en uso y abandona, o lo cierra por su cuenta y no lo vuelve a abrir. En ambos casos la persona ve algo que no entiende («se cerró solo», «sigue la versión vieja»). Un aviso desde el propio `tecnonav.exe` no sirve: ese proceso es el que bloquea el archivo.
- Instrucción para el implementador:
  1. Textos (obligatorio, ya incluidos en U-2 y U-6): el aviso dice «No tiene que hacer nada … la próxima vez que cierre TECNO NAV» en lugar de invitar a cerrar ahora, y Ayuda dice «Espere unos segundos antes de volver a abrirlo».
  2. Reproducir antes de tocar código: con una copia instalada de prueba y una versión mayor lista, cerrar y abrir de nuevo a los 2, 5 y 10 segundos. Anotar en este archivo, bajo este hallazgo, qué pasó en cada caso (se abrió la vieja, se cerró sola, quedó instalada o no) y cuánto tarda el instalador en silencio.
  3. Si en algún caso la ventana se cierra sola o la instalación no termina, el arreglo es del instalador y pasa por PUERTA del dueño (toca `instalador/tecnonav.iss` y el arranque): el resultado que se exige es que una ventana abierta durante la instalación se vuelva a abrir sola ya actualizada (mecanismo estándar: `RestartApplications=yes` más registro de reinicio de la aplicación en Windows) y que nunca quede una instalación a medias. No implementar el punto 3 sin esa puerta.
- Cómo verificar: la reproducción del punto 2, repetida después del arreglo: en los tres tiempos la persona termina con la versión nueva abierta, sin mensajes de error.

### U-9 · Después de instalar nada confirma que se actualizó · Mejora

- Dónde: `crates/tn-app/src/update.rs:434-445` (`check` ya detecta «lo pendiente ya quedó instalado» y lo limpia en silencio), `crates/tn-app/src/app.rs:2555-2578` (`poll_update`, `on_update_ready`).
- Quién lo sufre: Doña Marta (cerró, abrió y no sabe si pasó algo) y Ana (para confirmarlo tiene que mandar a Ajustes › Acerca de y comparar números).
- Qué pasa: la instalación no muestra progreso y al volver a abrir no hay ninguna señal. El primer aviso prometió algo y nadie cierra el ciclo.
- Instrucción para el implementador: en `check`, cuando la versión de `state.pendiente` validada con `checked` es igual a `current`, avisar de «instalada» además de limpiar. Cambiar el canal de `start_check` y `App::update_ready` de `String` a un enumerado `UpdateEvent { Ready(String), Installed(String) }` (el hilo puede mandar los dos). En `poll_update`: `Ready` llama a `on_update_ready` (U-2) e `Installed` muestra `tn_shell::show_own_toast` con título `TECNO NAV se actualizó`, cuerpo `Ya tiene la versión {version}. Sus marcadores, su historial y sus contraseñas siguen igual.` y atribución `Actualización automática`. Una sola vez: la limpieza de `pendiente` ya impide que se repita. Depende de U-2.
- Cómo verificar: prueba unitaria en `update.rs`: estado con `pendiente` de versión igual a la actual produce `Installed` y deja `pendiente: None`; con versión mayor no lo produce. A mano: tras actualizar una copia instalada de prueba, el primer arranque muestra el aviso y el segundo no.

## Para experto-visual

- `crates/tn-pages/assets/estilo.css:271`: `.check` pone toda la etiqueta en peso 600 y centra la casilla en vertical. Con el texto nuevo de U-3 (tres frases) la casilla de actualización queda como un bloque en negrita con el cuadro a media altura; conviene alinear el cuadro con el primer renglón y dejar en 600 solo la primera frase.
- Los párrafos nuevos `#novedad` (U-1), `#nota-portatil` y `#actualizaciones-portatil` (U-7) no tienen estilo propio: decidir si llevan `hint-box` (`estilo.css:765`) u otro tratamiento.
- No se revisó contraste ni color de los rótulos `.tag`.

## Visto de paso (fuera de este alcance, una línea cada uno)

- Quien nunca cierra TECNO NAV no recibe la versión nueva y el aviso sale una sola vez: proponer un recordatorio único a los siete días con la versión pendiente.
- Ajustes › Acerca de solo muestra el número de versión: proponer una línea de estado («Al día», «La versión X se instala al cerrar», «Actualización automática apagada»), útil cuando los avisos de Windows están silenciados.
- La instalación a mano choca con el aviso de SmartScreen de Windows porque el instalador no tiene firma (Fase 3 de `docs/lanzamiento.md`); la fila de Ayuda de U-6 tendrá que explicarlo o esperar la firma.
- Casilla marcada de fábrica: se mantiene la decisión de `docs/decisiones.md` (2026-12-05). Si la versión pública exige consentimiento expreso para compartir la IP con un tercero, lo decide la revisión legal de la Fase 3, no este informe.

## Orden de implementación

1. U-5 (Ajustes no guarda «apagada» por su cuenta). Sin dependencias.
2. U-2 (`show_own_toast` y textos del aviso). Base de U-9.
3. U-1 (pantalla de novedad para quien ya usaba TECNO NAV) y U-7 (marca `portatil`), juntos: tocan las mismas líneas de `app.rs:1055`, `consentimiento.html` y `consentimiento.js`.
4. U-3, U-4 y U-6 (textos de bienvenida, Ajustes y Ayuda), en un solo cambio para que el vocabulario quede igual en las tres páginas.
5. U-9 (aviso «se actualizó»).
6. U-8, punto 2 (reproducción); el punto 3 solo con PUERTA del dueño.

Todo lo que toca `tn-shell` o el cableado de `tn-app` (U-1, U-2, U-5, U-7, U-9) corre `scripts\check.ps1` y `scripts\presupuesto.ps1 -Rapido` antes del commit.

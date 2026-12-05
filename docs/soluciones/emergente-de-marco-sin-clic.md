# Ventana emergente de un marco que no sale

## Síntoma

Un sitio como ADRES (consulta BDUA) abre su resultado en una ventana emergente y en TECNO NAV no pasa nada: ni la ventana ni un aviso para permitirla. En Chrome sale el ícono de ventana bloqueada y se puede permitir.

## Causa

La consulta vive en un marco de otro origen (`aplicaciones.adres.gov.co` dentro de `www.adres.gov.co`). El marco envía un formulario y la página de respuesta llama `window.open` al cargar. WebView2 entrega esa petición en `NewWindowRequested` con `IsUserInitiated` falso, y hasta la 1.15.2 TECNO NAV soltaba toda petición sin clic, lo que la bloquea sin avisar.

Lo engañoso: una ventana que abre la página principal sola, incluso dos segundos después de cargar y tras un `fetch`, llega con `IsUserInitiated` verdadero. Probar con `window.open` en la página principal no reproduce el problema; hace falta el marco de otro origen con el envío de formulario.

## Solución

`crates/tn-app/src/app/permisos_flow.rs`, `on_popup_requested`: la petición sin clic de la pestaña activa queda en espera con su aplazamiento y el aviso de permisos pregunta «Abrir ventanas emergentes». «Permitir» la entrega (`NewWindowRequest::fulfill`, conserva el formulario enviado y `window.opener`) y guarda el sitio en `ventanas.emergentes_permitidas`.

## Cómo detectarlo antes

Página de prueba con un marco de otro origen (`http://localhost:...` dentro de `http://127.0.0.1:...`) que envía un formulario y abre la ventana al cargar la respuesta. El registro dice «ventana emergente con clic de la persona: se abre» o, si no hubo clic, muestra el aviso.

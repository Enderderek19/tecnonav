# Extensiones · diseño y viabilidad

Tarea 6.7 de la Etapa 6 · 2026-11-27 · Solo documento: no hay código de producto en este cambio.

Pedido del dueño: «falta también poder ponerle extensiones». Hasta hoy las extensiones son un no-objetivo (`CLAUDE.md`, y la decisión del 2026-11-23 en `docs/decisiones.md`: «WebView2 solo carga extensiones desempaquetadas y sin su interfaz en la barra»). Este documento comprueba qué ofrece WebView2 de verdad, qué costaría, qué riesgos trae y recomienda un alcance mínimo. El código entra después, con su propia PUERTA Fase aprobada por usted.

Marca de confirmación: lo que aparece como **Confirmado** se verificó el 2026-11-27 contra los enlaces citados o contra el código fuente de `webview2-com-sys` 0.39.1. Lo que aparece como **Sin verificar** no se pudo comprobar y hay que medirlo o leerlo antes de prometerlo.

## 1. Resumen para decidir

| Pregunta | Respuesta corta |
|---|---|
| ¿Se puede? | Sí, con límites. WebView2 carga extensiones **desempaquetadas** que usted entrega como carpeta. Está disponible desde el SDK 1.0.2210.55 y el runtime actual es el 158. |
| ¿Un clic desde la Chrome Web Store? | No. Microsoft lo dejó fuera a propósito. Habría que bajar el `.crx` por cuenta propia, con riesgos que se explican abajo. |
| ¿Aparece el botón de la extensión en la barra? | No. WebView2 no trae esa interfaz. Las extensiones con ventanita (popup) se cargan, pero «tendrán puntos de entrada de interfaz que faltan». Hay que construirlos o vivir sin ellos. |
| ¿Se actualizan solas? | No. La actualización la haría TECNO NAV, y eso es otra fase. |
| ¿Cuesta memoria? | Sí. Cada extensión agrega un service worker y sus scripts en cada página. Hoy la cifra es **Sin verificar**; el primer paso del plan la mide. |
| ¿Qué hace con el escudo? | Conviene que **no** se instale un bloqueador de anuncios como extensión: el escudo ya usa las listas de uBlock Origin. |
| Recomendación | Primera versión mínima: carpeta desempaquetada, apagada por defecto, con aviso de permisos, lista en página interna, activar, desactivar y quitar. Sin Web Store, sin descarga, sin botón en la barra. Unos 8 a 10 días de trabajo (sección 6). |

## 2. Qué ofrece WebView2 hoy

### 2.1 Las interfaces que existen

Las interfaces se confirmaron en dos lugares: en `webview2-com-sys` 0.39.1 (`src/bindings.rs`, que es lo que compila TECNO NAV) y en la referencia de Microsoft.

| Pieza | Para qué sirve | En `webview2-com-sys` 0.39.1 | Fuente |
|---|---|---|---|
| `ICoreWebView2EnvironmentOptions6::AreBrowserExtensionsEnabled` | Interruptor del **entorno**. Por defecto es `FALSE`: no se pueden instalar extensiones y las ya instaladas no están disponibles. Si se conecta a un entorno que ya corre con otro valor, falla con `ERROR_INVALID_STATE` | Sí (`AreBrowserExtensionsEnabled` / `SetAreBrowserExtensionsEnabled`). El envoltorio `CoreWebView2EnvironmentOptions` de `webview2-com` 0.39.1 ya trae `set_are_browser_extensions_enabled` | [Opciones6](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2environmentoptions6) |
| `ICoreWebView2Profile7::AddBrowserExtension(ruta, manejador)` | Agrega una extensión desempaquetada desde una carpeta local; queda corriendo de inmediato y se guarda en el perfil | Sí | [Profile7](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2profile7) |
| `ICoreWebView2Profile7::GetBrowserExtensions(manejador)` | Foto de las extensiones instaladas en ese momento (lista) | Sí (`ICoreWebView2BrowserExtensionList`: `Count`, `GetValueAtIndex`) | [Profile7](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2profile7) |
| `ICoreWebView2BrowserExtension` | `Id`, `Name`, `IsEnabled`, `Enable(bool)`, `Remove()` | Sí | [BrowserExtension](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2browserextension) |

Todo **Confirmado**: las cuatro familias existen en el crate fijado, así que no hace falta subir ninguna dependencia para usarlas.

### 2.2 Cómo se comportan (según Microsoft)

- La carpeta es la de más arriba de la extensión y debe contener `manifest.json`. Si no, devuelve `ERROR_FILE_NOT_FOUND`. Un nombre de archivo o carpeta que empiece con `_` da `E_ACCESSDENIED` (reservado para el sistema).
- **El contenido no se copia a la carpeta de datos.** Se queda donde está. Si después alguien cambia el contenido de esa carpeta, la extensión se quita del perfil. Consecuencia para nosotros: la carpeta tiene que vivir en un lugar estable y propio del programa (sección 3.2).
- Se guarda **por perfil de WebView2**. En TECNO NAV hay un perfil por contexto (spec, sección «Perfiles»), así que cada contexto tendría su propio juego de extensiones.
- Instalada, arranca activada. `Enable(false)` la apaga al instante en todos los documentos de ese perfil; `Remove()` la quita de inmediato y de forma permanente. El estado activada/desactivada se guarda por perfil.
- Dos extensiones con el mismo identificador: se queda la última. Agregar otra vez desde la misma carpeta es reinstalar.
- El `Id` es el mismo que ve la extensión en `chrome.runtime.id`.

### 2.3 Lo que NO se puede (o no viene hecho)

| Función | Estado | Detalle |
|---|---|---|
| Instalar desde la Chrome Web Store o la tienda de Edge con un clic | **No** | Personal de Microsoft: es «por diseño» y no planean permitirlo; el modelo es traer su propia extensión y cumplir su licencia ([discusión 3694](https://github.com/MicrosoftEdge/WebView2Feedback/issues/3694)) |
| Actualización automática de extensiones | **No** hay interfaz de actualización. Sin verificar si el motor mira `update_url` del manifiesto | Habría que construirla (fase 2) |
| Botón de la extensión en la barra, insignia (badge), ventanita (popup) | **No** hay interfaz de acogida | Microsoft: las extensiones con interfaz «se pueden cargar y usar, pero tendrán puntos de entrada de interfaz que faltan» ([Profile7](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2profile7)) |
| Página de opciones, menú contextual, atajos, panel lateral | **Sin verificar** | `chrome.contextMenus`, `chrome.sidePanel`, `chrome.windows` y parte de `chrome.tabs` dependen de interfaz del navegador; informes de la comunidad dicen que fallan en parte ([ejemplo](https://github.com/Lukas-Bohez/ConvertTheSpireFlutter/issues/10)). No se probó |
| Ventana privada | No aplica | Desde la 1.13.0 TECNO NAV tiene ventana privada propia (Ctrl+Shift+N) y desde la 1.14.0 la ventana privada con Tor (Alt+Shift+N); las extensiones no corren en ellas |
| Instalar por línea de comandos, o por política de empresa | No hay API | Solo `AddBrowserExtension` desde el código |

### 2.4 Qué APIs `chrome.*` funcionan

**Sin verificar para WebView2.** Microsoft publica la lista de APIs que soportan las extensiones de **Edge** ([Supported APIs for Microsoft Edge extensions](https://learn.microsoft.com/en-us/microsoft-edge/extensions/developer-guide/api-support)), con su manifiesto (MV2 o MV3) y plataforma. No encontré una lista equivalente propia de WebView2: su documentación de extensiones remite a esa de Edge y a la guía general ([Overview of WebView2 APIs](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/overview-features-apis)). Lo razonable es suponer que el **motor** de extensiones es el de Chromium y que lo que depende de **interfaz del navegador** (pestañas, ventanas, barra, menús) está recortado o no funciona, porque quien aloja ese navegador es TECNO NAV, no Edge.

La lista de Edge, resumida, para orientarse:

| Grupo | APIs (según Edge) | Esperable en TECNO NAV |
|---|---|---|
| Núcleo, sin interfaz | `runtime`, `storage`, `alarms`, `i18n`, `scripting`, `declarativeNetRequest`, `webRequest`, `webNavigation`, `cookies`, `permissions`, `idle`, `offscreen` | Probable que funcionen; es lo que usa casi toda extensión útil. **Sin verificar** |
| Dependen del navegador | `tabs`, `windows`, `action`, `contextMenus`, `commands`, `sidePanel`, `omnibox`, `bookmarks`, `history`, `downloads`, `sessions`, `topSites` | Parcial o nada: TECNO NAV tiene su propio modelo de pestañas, marcadores e historial, y no los expone a la extensión. **Sin verificar** |
| No soportadas ni en Edge | `gcm`, `instanceID`, `readingList`, `identity.getAuthToken`, `identity.getAccounts`, y las exclusivas de ChromeOS | No funcionan |

Manifest V2 contra V3: la lista de Edge marca cada API con MV2, MV3 o ambos (por ejemplo `action` y `scripting` solo MV3; `browserAction` solo MV2). Lo que sí sabemos del ecosistema es que las extensiones nuevas son MV3 y que Chrome retiró MV2; si el runtime 158 de WebView2 todavía carga extensiones MV2 es **Sin verificar** y se mide en el primer paso del plan. Para la primera versión se exige MV3 y se rechaza MV2 con un mensaje claro: es más seguro (sin páginas de fondo permanentes ni código remoto) y es lo que existirá a futuro.

## 3. Cómo se instalaría en TECNO NAV

### 3.1 Dos caminos

| Camino | Qué hace la persona | Qué construye TECNO NAV | Fase |
|---|---|---|---|
| A. Carpeta desempaquetada | Elige una carpeta con `manifest.json` (la bajó y descomprimió por su cuenta, o se la entregó el equipo) | Diálogo de carpeta, validación del manifiesto, copia a la carpeta propia, `AddBrowserExtension` | **1** (mínima) |
| B. Archivo `.crx` | Pega un enlace o elige un `.crx` | Lo anterior más: descarga, verificación de firma, descompresión segura | 2, solo si se pide |

### 3.2 Dónde se guardan

Una carpeta propia por persona, fuera de la de WebView2, de modo que nada del motor la toque:

```
%LOCALAPPDATA%\TecnoNav\personas\<id>\extensiones\<id-de-extensión>\   archivos desempaquetados (solo lectura para el programa tras la copia)
%LOCALAPPDATA%\TecnoNav\personas\<id>\extensiones.json                 qué extensión está instalada en qué contexto, huella y permisos aceptados
```

- Se **copia** la carpeta que la persona eligió, no se usa donde esté. Así un cambio posterior en su Escritorio no desinstala la extensión (porque, como se vio, WebView2 la quita si el contenido cambia) y no quedan rutas arbitrarias en el perfil.
- Al copiar se calcula una huella SHA-256 del conjunto y se guarda en `extensiones.json`. Al arrancar se compara; si no coincide, no se carga y se avisa. Esto detecta daño o manipulación, no a un atacante que ya controla la carpeta de datos (la misma deuda aceptada que el motor de amenazas, `docs/seguridad.md`).
- El identificador de la carpeta viene de lo que devuelve WebView2 (`Id`), nunca del texto de la persona: misma regla que `PersonaId::new` (regla 7 del checklist).
- La copia rechaza nombres que empiecen con `_`, enlaces simbólicos, rutas con `..`, y topes de tamaño y de cantidad de archivos (evita tanto la «zip bomb» como el recorrido de rutas).
- `extensiones.json` es un archivo de configuración como `ajustes.json`: **no hay cambio de esquema SQLite**, así que no abre PUERTA Esquema.

### 3.3 Activar y desactivar

- **Interruptor general, apagado por defecto**, en ajustes de la persona. Mientras esté apagado, el entorno se crea sin `AreBrowserExtensionsEnabled` y TECNO NAV es exactamente el de hoy en memoria y procesos (clave para la regla 13).
- Detalle técnico importante: las ventanas de una persona **comparten el entorno** de WebView2 (spec, «Perfiles»). Microsoft dice que conectarse a un entorno ya en marcha con otro valor falla con `ERROR_INVALID_STATE`. Por eso el interruptor es **por persona**, se lee antes de crear el entorno (junto con la compuerta de persona) y cambiarlo pide reiniciar las ventanas de esa persona. Hoy `build_options` en `tn-webview` solo crea opciones si hay argumentos del motor; habría que crearlas también cuando el interruptor esté encendido.
- Por extensión: `Enable(true/false)`, que Microsoft aplica al instante en todos los documentos del perfil.

### 3.4 Cómo se ven en la interfaz

| Elemento | Decisión | Estado |
|---|---|---|
| Página interna `extensiones` (como historial y marcadores) | Lista de las extensiones del contexto: nombre, versión, permisos que declara, interruptor, botón Quitar, y «Agregar desde carpeta». Mensajes con tipos estrictos por el puente; textos con `textContent` | Fase 1 |
| Botón en la barra | **No** en la fase 1. El menú principal tendrá la entrada «Extensiones» que abre esa página | Fase 1 |
| Abrir el popup de la extensión | Idea a probar en un experimento: la acción de la extensión suele ser una página `chrome-extension://<id>/popup.html`; se podría abrir en una pestaña o ventanita nuestra. Si WebView2 la deja navegar ahí, se construye un botón en la barra por extensión. **Sin verificar**; además exige ampliar lo que `address.rs` acepta (hoy solo `http` y `https`) y eso es superficie nueva | Fase 2, después del experimento |
| Aviso de permisos antes de instalar | Diálogo propio en español, en lenguaje llano: «Esta extensión puede leer y cambiar todo lo que usted ve en todos los sitios». Lista de cada permiso del manifiesto traducido | Fase 1 |

## 4. Seguridad

Lo central: **una extensión con permisos amplios ve y cambia todo lo que la persona navega**: contraseñas escritas, formularios, cookies, el contenido de cualquier página, y puede enviar todo eso a un servidor suyo. Es la mayor superficie de ataque que se agrega al navegador. Por eso es la parte donde más sentido tiene ir lento.

### 4.1 Riesgos y respuesta

| Riesgo | Qué puede pasar | Respuesta propuesta |
|---|---|---|
| Extensión maliciosa o comprada después por un tercero (ocurre en las tiendas) | Roba sesiones y datos, inyecta anuncios o código | Fase 1: solo carpetas que la persona entrega a conciencia. Sin tienda. Lista de permisos mostrada antes de instalar y guardada; si una actualización manual cambia los permisos, se vuelve a preguntar |
| Permisos excesivos | `<all_urls>`, `cookies`, `webRequest`, `history`, `debugger`, `nativeMessaging` | Tabla de permisos «altos»: aviso destacado. `nativeMessaging` y `debugger`: **bloqueados en la primera versión** (hablan con programas del equipo o controlan pestañas) |
| Código remoto | La extensión baja y ejecuta código nuevo | Solo MV3 (prohíbe código remoto en su política). MV2 se rechaza |
| Carpeta manipulada después de instalar | Alguien cambia los archivos | Huella SHA-256 al arrancar; WebView2 además quita la extensión si el contenido cambia |
| Instalar con `.crx` de origen dudoso | Ver 4.2 | Fase 2 con controles |
| Fuga de datos de navegación | La extensión manda todo afuera | Se declara en la pantalla de consentimiento y en `docs/seguridad.md`: lo que haga una extensión **no lo controla ni lo garantiza TECNO NAV**. Los registros siguen sin direcciones ni títulos (regla 6) |
| Una extensión llama al puente interno | Ejecuta acciones de las páginas internas | El puente ya acepta solo el origen interno (`interno.tecnonav.example`) y descarta el resto, y las extensiones corren en su propio origen `chrome-extension://`. Se agrega una prueba que lo confirme. Regla 2 |
| Debilitar el aislamiento para que funcionen | Quitar banderas de seguridad | Prohibido (regla 4). Ninguna extensión justifica `--disable-web-security` ni similares |

### 4.2 Descargar un `.crx` (fase 2): por qué es un destino de red nuevo y una superficie de ataque

Un `.crx` es el paquete que usan las tiendas. El formato actual es **CRX3**: una cabecera con el texto `Cr24`, la versión 3, el largo de un bloque de datos (protobuf) con las firmas y las claves públicas, y después un archivo ZIP con la extensión. El identificador de la extensión sale de la clave pública del editor (SHA-256 de la clave, los primeros 16 bytes, escritos con las letras `a` a `p`). La firma cubre el ZIP, de modo que verificarla prueba que el paquete no se alteró **y** que viene de quien tiene esa clave; **no** prueba que el editor sea de fiar. (Descripción del formato de memoria del equipo; **Sin verificar** contra la especificación de Chromium en esta sesión, hay que leerla antes de implementar.)

Qué trae de nuevo bajarlo desde TECNO NAV:

1. **Destino de red nuevo.** Hoy `ureq` solo baja listas del escudo, de una tabla corta de dominios fijos y con huella (`docs/seguridad.md`, «Destinos de red propios»). Un `.crx` se bajaría de la tienda de Chrome (`clients2.google.com`) o de la de Edge (`microsoftedge.microsoft.com` / `edge.microsoft.com`); las direcciones exactas de descarga y si sus condiciones de uso permiten bajarlas fuera del navegador son **Sin verificar**. Microsoft menciona que cada quien debe cumplir la licencia de la extensión que traiga.
2. **Interprete de un formato de un tercero con datos hostiles:** protobuf de la cabecera y ZIP. Un ZIP malicioso puede intentar escribir fuera de su carpeta (recorrido de rutas), crecer sin fin (bomba de descompresión) o traer nombres que Windows interpreta de forma especial. Se necesita lector de ZIP (dependencia nueva, PUERTA Dependencia) y verificación de firma (SHA-256 ya existe como código propio en `crates/tn-shield/src/sha256.rs`, sin dependencia; la firma RSA/ECDSA probablemente exige una dependencia criptográfica nueva, **Sin verificar**).
3. **Confianza.** No hay tienda propia que revise nada. Si la persona pega el enlace de una extensión, TECNO NAV baja código que luego ve todo. Controles mínimos: solo HTTPS, solo dominios de una lista fija, tope de tamaño, firma válida, identificador igual al pedido, mostrar el nombre y los permisos antes de aceptar, y no ejecutar nada durante la descompresión.

Por todo esto la fase 2 es opcional y viene después de usar la fase 1 en el equipo.

### 4.3 uBlock Origin como extensión contra el escudo integrado

**Recomendación: no instalar uBlock Origin (ni otro bloqueador de anuncios) como extensión; mantener el escudo integrado.**

| Razón | Detalle |
|---|---|
| Ya usamos sus listas | El escudo descarga `filters.min.txt`, `privacy.txt`, `quick-fixes.txt` y `unbreak.txt` de uBlock Origin y los scriptlets de la versión 1.77.4 (`docs/seguridad.md`). Una extensión duplicaría el trabajo con las mismas reglas |
| Costo | Se pagaría dos veces: el motor `adblock` en `WebResourceRequested` más el service worker, el DNR y los scripts de la extensión en cada página, que contradice la promesa de ser liviano (regla 13) |
| Conflictos | Dos bloqueadores a la vez pueden romper sitios o contar mal (el contador del escudo no vería lo que bloquea la extensión). Cómo interactúa `WebResourceRequested` con las peticiones que hace una extensión es **Sin verificar** |
| Versión | uBlock Origin original es MV2; la versión MV3 (uBlock Origin Lite) tiene menos capacidad de filtrado. Con MV3 el escudo propio sigue siendo mejor |
| Control | El escudo tiene pausa por sitio, estadísticas y pantalla de aviso; una extensión no se integra con eso |

Si algún día el equipo lo necesita, que sea una excepción consciente de una persona, no algo que TECNO NAV promueva.

### 4.4 Qué filas nuevas irían a `docs/seguridad.md`, «Superficie expuesta» (regla 11)

Solo cuando el código exista y en el mismo cambio. Propuesta, para que quede acordada de antemano:

| Tabla | Fila | Notas |
|---|---|---|
| Funciones del puente | `extensiones-pedir` | Solo la página de extensiones. Sin campos. Responde id, nombre, versión, activa, permisos |
| Funciones del puente | `extension-agregar` | Solo la página de extensiones. Sin ruta escrita por la página: el programa abre el diálogo nativo de carpeta; la página solo pide «agregar» |
| Funciones del puente | `extension-confirmar` | Id temporal de la solicitud pendiente; solo se atiende si hay una pendiente y los permisos mostrados coinciden con los del manifiesto |
| Funciones del puente | `extension-activar` | `id` validado contra la lista real; `activa` booleano |
| Funciones del puente | `extension-quitar` | Igual |
| Funciones del puente | `extensiones-ajuste` | Interruptor general de la persona; pide reinicio de ventanas |
| Interfaz nativa | Diálogo de carpeta del sistema | Solo se abre por la orden anterior |
| Archivos locales | `personas\<id>\extensiones\` y `extensiones.json` | Descritos en 3.2 |
| Destinos de red propios | **Ninguno en la fase 1**. Lo que la extensión haga por su cuenta se declara aparte: «tráfico de las extensiones que la persona instale» | Sin verificar si ese tráfico pasa por el filtro del escudo |
| Destinos de red propios (fase 2) | Dominio(s) de descarga de `.crx` | Con tope de tamaño, HTTPS y dominio fijo |
| Deuda aceptada | Lo que hagan las extensiones instaladas por la persona no lo garantiza TECNO NAV | Mientras no exista revisión de tienda |

Además: texto nuevo en la pantalla de consentimiento y en `VOZ.md` (aviso de permisos), y revisión de seguridad completa antes de entregar la fase 1.

## 5. Rendimiento

TECNO NAV se vende por ser liviano y la decisión original de dejar fuera las extensiones decía justo eso: «no tener procesos de extensiones ni servicios de fondo» (`docs/decisiones.md`, 2026-11-23).

### 5.1 Costo esperado

| Elemento | Costo |
|---|---|
| Interruptor general apagado | **Ninguno**. Sin opción en el entorno, sin procesos nuevos. La línea base de `docs/mediciones/linea-base.json` no se toca |
| Cada extensión MV3 | Un service worker (se duerme cuando no hay eventos; el plazo exacto es **Sin verificar**) más el motor de extensiones del navegador. Puede sumar al menos un proceso y decenas de MB cuando está activa. **Cifra Sin verificar**: no se midió. Hay que obtenerla en el primer paso con extensiones reales (una mínima y una pesada) |
| Scripts de contenido | Se inyectan en cada página que coincida con sus patrones; con `<all_urls>` se paga en cada pestaña viva. Es la parte que más escala con 15 pestañas |
| Pestañas suspendidas y ocultas | Hay que comprobar que una extensión no mantenga despiertas las vistas suspendidas ni impida bajar memoria (regla «lo que no se ve no trabaja») |
| Despertadores | Las alarmas (`chrome.alarms`) de una extensión despiertan su service worker; eso es del motor, no de TECNO NAV. El código propio no agrega temporizadores ni hilos permanentes. Si la fase 1 necesitara un hilo (por ejemplo, copiar y calcular la huella de una carpeta grande), va como de un disparo a la tabla «Despertadores» de `docs/rendimiento.md` en el mismo cambio, igual que `importar` |

### 5.2 Cómo encaja con la regla 13

- Cambia `tn-webview`, el cableado de `tn-app` y la creación del entorno: cada paso corre `scripts\presupuesto.ps1 -Rapido` y pega la tabla en `Verificado`. Con el interruptor apagado debe quedar **igual** a la línea base (es la prueba de que no se pagó nada).
- El umbral «1 proceso de más» de la regla 13 se pasaría con una sola extensión. No es una regresión; es otro escenario. Se propone un escenario nuevo «Con N extensiones» en `presupuesto.ps1` con su propia línea base, que no reemplaza a la actual. Mover o agregar línea base es PUERTA Presupuesto, con su fila en `docs/decisiones.md`.
- Se informa la cifra por extensión (memoria privada y conjunto de trabajo, procesos) en `docs/mediciones/` antes de decir nada al equipo sobre costo (regla 12).
- Si una extensión de prueba empeora el reposo minimizado, se documenta como límite de esa extensión y se muestra en la página de extensiones (por ejemplo, un aviso «esta extensión usa más memoria»), sin quitar funciones sin su aprobación.

## 6. Plan por tareas

Estimaciones en días de trabajo de un agente con revisión de la sesión principal, sin contar la espera de pruebas largas. Cada tarea va en su propia rama y su commit pequeño.

| # | Tarea | Cómo se verifica | Días | Puerta |
|---|---|---|---|---|
| E0 | **Experimento descartable** (sin entrar a `main`): activar la opción en una persona de pruebas, agregar a mano una extensión MV3 mínima, otra con `<all_urls>` y script de contenido, y una con popup; probar MV2; medir memoria y procesos con `scripts\desglose.ps1`; probar si el popup se abre en una pestaña | Informe en `docs/mediciones/` con cifras por extensión y qué `chrome.*` respondió. Cierra los «Sin verificar» de las secciones 2 a 5 | 1 a 1,5 | Fase (la de esta etapa) |
| E1 | Ajuste de la persona «extensiones activadas» en `ajustes.json`, leído antes de crear el entorno; `build_options` con `set_are_browser_extensions_enabled`; manejo de `ERROR_INVALID_STATE`; reinicio de ventanas al cambiar | Pruebas unitarias del ajuste; con el interruptor apagado `presupuesto.ps1 -Rapido` igual a la línea base; captura del ajuste en la página de ajustes | 1 | Fase |
| E2 | Envoltura segura en `tn-webview` de `Profile7` (agregar, listar, activar, quitar) con `// SAFETY:` por bloque, errores traducidos | Pruebas de la lógica pura; clippy `-D warnings`; la parte con WebView2 la prueba la sesión principal fuera de pantalla | 1 | Fase |
| E3 | Crate `tn-extensions` sin `unsafe`: lectura y validación del manifiesto (solo MV3; permisos altos; permisos bloqueados), copia segura a `personas\<id>\extensiones\`, huella SHA-256, `extensiones.json` | Pruebas: manifiesto roto, MV2, nombre con `_`, `..`, enlace simbólico, carpeta enorme, huella alterada | 1,5 a 2 | Fase. Sin dependencias nuevas: `serde_json` está en `Cargo.lock` y la huella reutiliza el SHA-256 propio de `tn-shield` (`sha256.rs`; habría que moverlo a un lugar compartido). `sha2` y lectores de ZIP no están en el árbol |
| E4 | Página interna `extensiones` y mensajes del puente (sección 4.4), diálogo nativo de carpeta, aviso de permisos en español, entrada en el menú | Pruebas de `tn-pages` por mensaje (campo de más, página equivocada, origen externo); captura en claro y nocturno; fila por mensaje en `docs/seguridad.md` | 2 | Fase |
| E5 | Por contexto y al arrancar: cargar las extensiones guardadas en cada perfil, comparar huellas, avisar si falta o cambió una | Prueba de arranque fuera de pantalla con dos contextos y una extensión en cada uno | 1 | Fase |
| E6 | Revisión de seguridad (`/tecnosoftt:check`, revisor), `presupuesto.ps1 -Completo` con escenario «N extensiones», actualización de `docs/seguridad.md`, `docs/rendimiento.md`, `docs/manual.md` y VOZ | Informe en `docs/mediciones/`; checklist sin puntos nuevos en rojo | 1,5 | Presupuesto (escenario nuevo), Fase |
| **Subtotal fase 1** | | | **8 a 10** | |
| E7 | **Botón de extensión en la barra** con su popup, si el experimento E0 mostró que se puede | Captura; el popup abre y cierra sin dejar vistas vivas | 2 a 3 | Fase; ampliar `address.rs` (superficie) |
| E8 | **Instalar desde `.crx`**: descarga HTTPS de dominio fijo, lectura de CRX3, verificación de firma, descompresión segura | Pruebas con paquetes malformados (cabecera mala, firma inválida, ZIP con `..`, bomba de descompresión, id distinto del pedido) | 3 a 4 | **Dependencia** (lector ZIP y, probablemente, criptografía de firma), **Estado externo** (destino de red nuevo a la tienda y posibles términos de uso) |
| E9 | Revisión de actualizaciones de extensiones (aviso manual, no automático) | Prueba con una versión nueva | 2 | Fase; Estado externo |

Cada tarea de código es un cambio que el dueño aprueba por separado; ninguna empieza sin un «sí» claro a la PUERTA Fase de las extensiones.

## 7. Recomendación de alcance

**Primera versión (fase 1, E0 a E6, unos 8 a 10 días):**

- Solo extensiones MV3 desempaquetadas, que la persona elige desde una carpeta.
- Apagado por defecto, por persona, con aviso de permisos antes de instalar.
- Página de extensiones para ver, activar, desactivar y quitar. Sin botón en la barra, sin ventanita.
- Sin Web Store, sin descarga, sin actualizaciones automáticas.
- Sin bloqueadores de anuncios como extensión: el escudo se queda.
- Permisos `nativeMessaging` y `debugger` bloqueados.

**Por qué mínimo:** ya hay un uso real para validar (probar la extensión de un cliente o una herramienta interna del equipo) con riesgo bajo, la ruta de código es pequeña, y el costo de memoria se mide antes de prometer nada. Si el experimento E0 muestra que casi nada útil funciona sin interfaz o que cada extensión pesa demasiado, se detiene ahí con poco gastado y esta decisión queda documentada.

**Qué decidir:** (1) si se aprueba E0 como paso previo y descartable; (2) para qué extensiones concretas se quiere esta función, porque define si el botón de la barra (E7) o la descarga (E8) son necesarios; (3) si el equipo acepta que lo que haga una extensión instalada por la persona queda fuera de la garantía de privacidad del navegador.

## Fuentes

- [ICoreWebView2EnvironmentOptions6](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2environmentoptions6): `AreBrowserExtensionsEnabled`, valor por defecto y error con entorno ya iniciado.
- [ICoreWebView2Profile7](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2profile7): `AddBrowserExtension`, `GetBrowserExtensions`, errores, contenido no copiado, interfaz que falta.
- [ICoreWebView2BrowserExtension](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2browserextension): `Id`, `Name`, `IsEnabled`, `Enable`, `Remove`.
- [Supported APIs for Microsoft Edge extensions](https://learn.microsoft.com/en-us/microsoft-edge/extensions/developer-guide/api-support): lista de APIs `chrome.*` (de Edge, no de WebView2) y APIs no soportadas.
- [Overview of WebView2 APIs](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/overview-features-apis): sección «Browser extensions».
- [WebView2Feedback #3694](https://github.com/MicrosoftEdge/WebView2Feedback/issues/3694): personal de Microsoft sobre la tienda («por diseño») y el modelo de traer su propia extensión.
- Código fuente: `webview2-com-sys` 0.39.1, `src/bindings.rs` (`ICoreWebView2Profile7`, `ICoreWebView2BrowserExtension`, `ICoreWebView2BrowserExtensionList`, `ICoreWebView2EnvironmentOptions6`) y `webview2-com` 0.39.1, `src/options.rs`.
- Documentos propios: `docs/spec.md` (perfiles y carpeta de datos), `docs/seguridad.md`, `docs/rendimiento.md`, `docs/decisiones.md`.

## Lo que quedó sin verificar

1. Qué APIs `chrome.*` funcionan de verdad dentro de TECNO NAV (no existe lista propia de WebView2; la de Edge es solo orientativa).
2. Si el runtime 158 carga extensiones MV2.
3. Memoria y procesos por extensión.
4. Si se puede abrir el popup de una extensión en una pestaña propia.
5. Si el tráfico de una extensión pasa por `WebResourceRequested` y por tanto por el escudo.
6. Si `update_url` del manifiesto hace algo en WebView2.
7. Detalles del formato CRX3 y direcciones y condiciones de descarga de las tiendas (solo relevante en la fase 2).

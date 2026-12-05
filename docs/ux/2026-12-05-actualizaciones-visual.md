# Visual · actualizaciones (bienvenida y Ajustes › Privacidad) · 2026-12-05

Alcance: `crates/tn-pages/assets/consentimiento.html` (dos casillas: actualizaciones marcada, SmartScreen apagada), la sección `#privacidad` de `crates/tn-pages/assets/ajustes.html` (interruptor nuevo `#actualizaciones`), `crates/tn-pages/assets/consentimiento.js` y las reglas de `crates/tn-pages/assets/estilo.css` que pintan esas partes. Tema claro y nocturno. No se auditó el resto del sistema.

Capturas: `docs/ux/capturas/actualizaciones/` (39 archivos). `bienvenida-*` y `privacidad-*` son el estado actual; `propuesta-*` es el resultado de aplicar este informe.

Cómo se obtuvieron: Chromium sin ventana (`playwright-cli`) sobre una copia de los archivos en la carpeta temporal, con la CSP retirada solo en la copia y un puente simulado con datos ficticios. No se lanzó `tecnonav.exe`, no se corrió `cargo` y no se abrió ningún perfil. Anchos 360, 768 y 1280, más 1366 × 590 (ver V-1). El ancho mínimo real de la ventana es 480 DIP (`docs/decisiones.md`, 2026-11-25); 360 se capturó por regla del kit.

Límite del método: el motor es Chromium, no WebView2 dentro del navegador; los colores leídos de las capturas coinciden con los tokens (`#F3F8FC`, `#FAFCFD`, `#D9E1E8`, `#232528`, `#2C2E32`, `#3A3D42`), así que las cifras valen. Contraste WCAG 2.2 y L* (CIELAB) calculados con un guion Node a partir de los hex.

## Resumen

Los colores están bien: ningún texto baja de 4,5:1 en claro ni en nocturno, el foco se ve en ambos temas y los dos estados del interruptor se distinguen por posición además del color. No se cambia ningún token ni ningún color de marca.

El problema está en la bienvenida y lo trae la segunda casilla: en un portátil de 1366 × 768 el enlace «Ver el detalle de lo que sale de este equipo» queda entero debajo de la barra de «Empezar», y el rótulo de cada casilla sigue diciendo «encendido» o «apagada» aunque la persona la cambie.

Arreglarlo deja la bienvenida en una pantalla con las dos decisiones, el enlace al detalle y el botón a la vista, con la misma jerarquía (nombre en seminegrita, explicación en texto normal) que ya tiene Ajustes.

Hallazgos: 0 bloqueantes, 2 importantes, 5 mejoras.

## Medición de capas y tokens (sin cambios)

Ningún token cambia. La tabla deja constancia de lo medido.

| Token o par | Modo | Actual | Contraste / ΔL* | Propuesto | Por qué |
|---|---|---|---|---|---|
| Tarjeta `--card` sobre fondo `--bg` | Claro | `#FAFCFD` / `#F3F8FC` | 1,04:1 · ΔL* 1,5 | igual | Por debajo del objetivo de 4, pero lleva borde `--line`. Blancos suaves aprobados por el dueño el 2026-11-23; `#F3F8FC` es de marca |
| Borde `--line` contra fondo y contra tarjeta | Claro | `#D9E1E8` | 1,24:1 y 1,28:1 · ΔL* 8,2 y 9,7 | igual | Es lo que separa las capas en claro |
| Cabecera de grupo `--soft` sobre panel `--panel` | Claro | `#F3F7FB` / `#FAFCFD` | 1,05:1 · ΔL* 1,8 | igual | Con `border-bottom` `--line` |
| Franja `.band` sobre fondo | Claro | `#16365F` / `#F3F8FC` | 11,37:1 · ΔL* 74,9 | igual | Único bloque navy de la pantalla |
| Tarjeta `--card` sobre fondo `--bg` | Nocturno | `#2C2E32` / `#232528` | 1,13:1 · ΔL* 4,3 | igual | Por debajo del objetivo de 6, con borde `--line`. Grises aprobados el 2026-11-23 |
| Borde `--line` contra fondo y contra tarjeta | Nocturno | `#3A3D42` | 1,41:1 y 1,25:1 · ΔL* 11,1 y 6,8 | igual | |
| Cabecera de grupo `--soft` sobre panel | Nocturno | `#313338` / `#2C2E32` | 1,08:1 · ΔL* 2,3 | igual | Con `border-bottom` `--line` |
| Texto de casilla `--strong` sobre tarjeta | Claro / Nocturno | `#0B1E37` / `#E6E8EA` | 16,26:1 / 11,07:1 | igual | |
| Rótulo `.tag` y enlace del detalle `--accent` sobre tarjeta | Claro / Nocturno | `#1E7A80` / `#59C7CF` | 4,92:1 / 6,80:1 | igual | Pasa 4,5:1 |
| Párrafo del detalle `--text` sobre tarjeta | Claro / Nocturno | `#3C4858` / `#B8BDC4` | 9,03:1 / 7,20:1 | igual | |
| Nombre de ajuste `--strong` sobre panel | Claro / Nocturno | `#0B1E37` / `#E6E8EA` | 16,26:1 / 11,07:1 | igual | |
| Descripción de ajuste `--muted` sobre panel (14 px) | Claro / Nocturno | `#586474` / `#AAB0B8` | 5,85:1 / 6,23:1 | igual | |
| Texto de la franja sobre la franja (15 px) | Claro / Nocturno | `#C3D1DF` sobre `#16365F` / `#B8BDC4` sobre `#2C2E32` | 7,82:1 / 7,20:1 | igual | |
| Botón «Empezar», tinta sobre relleno | Claro / Nocturno | `#FFFFFF` sobre `#16365F` / `#1B1C1F` sobre `#59C7CF` | 12,16:1 / 8,52:1 | igual | |
| Interruptor encendido: pista contra panel, perilla contra pista | Claro | `#16365F`, `#FFFFFF` | 11,82:1 y 12,16:1 | igual | |
| Interruptor encendido: pista contra panel, perilla contra pista | Nocturno | `#59C7CF`, `#1B1C1F` | 6,80:1 y 8,52:1 | igual | |
| Interruptor apagado: borde contra panel, perilla contra pista | Claro | `#8295A6` | 3,00:1 y 2,87:1 | igual | Ya revisado y aceptado en CO-08 (`docs/auditorias/2026-12-01-color.md`); el estado se lee también por la posición de la perilla |
| Interruptor apagado: borde contra panel, perilla contra pista | Nocturno | `#727983` | 3,09:1 y 2,88:1 | igual | Igual que arriba |
| Casilla nativa sin marcar: borde contra tarjeta | Claro / Nocturno | `#767676` / `#858585` (del motor) | 4,41:1 / 3,69:1 | igual | Supera 3:1 |
| Anillo de foco `--accent`, 2 px con separación de 3 px | Claro / Nocturno | `#1E7A80` / `#59C7CF` | 4,92:1 / 6,80:1 contra tarjeta y panel | igual | Visto en `privacidad-*-foco-*.png` y `bienvenida-*-foco-casilla.png`. Con el interruptor encendido en nocturno, el anillo y la pista son el mismo teal, pero los separan 3 px de panel |

## Hallazgos

Todas las instrucciones usan solo clases y archivos locales: no hace falta tocar la CSP ni el puente. Lo que se consiente no cambia, así que `VERSION` de `consentimiento.js` no se mueve.

### V-1 · El enlace al detalle queda debajo de la barra de «Empezar» en portátiles de 1366 × 768 · Importante

- Dónde: `crates/tn-pages/assets/estilo.css:252-254`, `:1154` y `:1163`; `crates/tn-pages/assets/consentimiento.html:11`, `:31-41` y `:44` (pantalla de bienvenida).
- Qué pasa: con la segunda tarjeta, el enlace «Ver el detalle de lo que sale de este equipo» ocupa de y 533 a y 577. La barra fija de «Empezar» mide 73 px. Con 590 px de alto de página la barra empieza en y 517 y tapa el enlace entero (`bienvenida-claro-1366x590.png`). Los 590 px salen de una pantalla de 1366 × 768 con la ventana maximizada: 720 px de ventana menos unos 138 px de pestañas y barra (en `docs/auditorias/2026-12-01-color.md` una ventana de 1280 × 800 deja 662 px de página). Con una sola tarjeta el enlace quedaba unos 130 px más arriba (y 402 a 446, calculado: una tarjeta de 114 px más 16 de separación) y se veía. A 720 px de alto o más todo cabe.
- Regla: `docs/auditorias/2026-12-01-experiencia.md:281` («La honestidad del consentimiento […] se conserva entero, solo plegado») y el propio comentario de `estilo.css:1153` («Bienvenida en una sola pantalla»): el enlace al detalle tiene que verse junto al botón. JERARQUIA-PREMIUM §3: en producto, separación de 32 a 48 px como máximo y todo espacio dentro de la escala 4/8/12/16/24/32.
- Instrucción para el implementador:
  1. En `consentimiento.html:11` cambiar `<body class="data-page">` por `<body class="data-page welcome">`. La clase nueva evita tocar `perfiles.html`, que comparte `.data-page` y `.doc`.
  2. En `estilo.css`, justo después de la línea 1163 (la regla `.consent-bar`), añadir:

     ```css
     /* Ventana de poca altura (portátil de 1366 x 768): el detalle no queda debajo de la barra de «Empezar» */
     @media (max-height: 680px) {
       .welcome { gap: 24px; padding-top: 16px; }
       .welcome .doc { gap: 12px; }
       .welcome .doc h1 { font-size: clamp(28px, 3.6vw, 32px); }
       .welcome .welcome-lines { gap: 0; font-size: 18px; }
       .welcome .consent-list { gap: 12px; }
       .welcome .consent-list > .consent-item { padding-top: 12px; padding-bottom: 12px; }
       .welcome .consent-bar { padding: 8px 0; }
     }
     ```

  3. Aplicar también V-3 y V-4: las medidas de «Cómo verificar» son con los tres juntos.
- Cómo verificar: con la página a 1366 × 590, `document.querySelector('.consent-detail > summary').getBoundingClientRect().bottom` da 487 y `document.querySelector('.consent-bar').getBoundingClientRect().top` da 500: el enlace queda entero por encima de la barra, con 13 px de aire. A 1366 × 560 quedan 8 px. A 1280 × 720 nada cambia de tamaño (el bloque solo actúa por debajo de 681 px de alto). Referencia: `propuesta-bienvenida-claro-1366x590.png` y `propuesta-bienvenida-nocturno-1366x590.png`. Caso límite que se acepta: con la ventana al ancho mínimo (480) y 590 de alto la barra tapa los últimos 8 px del enlace, que sigue legible (`propuesta-bienvenida-claro-480x590.png`).

### V-2 · El rótulo dice «encendido» o «apagada» aunque la casilla diga lo contrario · Importante

- Dónde: `crates/tn-pages/assets/consentimiento.html:34`, `:40`, `:54` y `:66`.
- Qué pasa: el rótulo es texto fijo. Al desmarcar la primera casilla se lee una casilla vacía con «Recomendado · encendido» debajo; al marcar la segunda, una casilla marcada con «Opcional · apagada» (`bienvenida-claro-invertidas.png`, `bienvenida-nocturno-invertidas.png`). Dos señales de estado que se contradicen en la misma tarjeta, justo antes de pulsar «Empezar». Los rótulos del detalle (`:54` y `:66`) repiten el mismo estado fijo.
- Regla: estado sin ambigüedad (DESIGN §7 «Estados»; criterio de este rol: cero ambigüedad entre dos estados). El estado lo muestra el control, una sola vez.
- Instrucción para el implementador: cambiar solo el texto de estas cuatro líneas, sin tocar las clases:
  - `:34`: `<p class="tag">Recomendado · se cambia después en Ajustes</p>`
  - `:40`: `<p class="tag">Opcional · se cambia después en Ajustes</p>`
  - `:54`: `<p class="tag">Recomendado · viene encendido</p>`
  - `:66`: `<p class="tag">Opcional · viene apagado</p>`

  En las tarjetas de arriba el estado lo da la casilla. En el detalle, «viene» nombra el estado de fábrica, que no depende de lo que la persona marque. Si `experto-uso` entrega otra redacción, manda la suya siempre que cumpla la regla: el rótulo no afirma un estado que la casilla pueda contradecir.
- Cómo verificar: desmarcar la primera casilla y marcar la segunda; ningún texto de la pantalla dice «encendido» ni «apagada» junto a una casilla en el estado contrario.

### V-3 · El rótulo `.tag` declara 12 px y se pinta a 15 px: tres líneas casi del mismo tamaño · Mejora

- Dónde: `crates/tn-pages/assets/estilo.css:265` y `:266-270`; se ve en `consentimiento.html:34`, `:40` y en los seis rótulos del detalle (`:48`, `:54`, `:60`, `:66`, `:72` y `:78`).
- Qué pasa: `.consent-item p { font-size: 15px; }` (línea 265) tiene más peso de selector que `.tag` (línea 268, 12 px). Tamaño calculado del rótulo: 15 px. En el detalle quedan título de 16 px, rótulo de 15 px en mono teal y párrafo de 15 px: tres escalones a 1 px de distancia, y el rótulo teal pesa lo mismo que el título (`bienvenida-nocturno-1280-detalle.png`). En las tarjetas de arriba el rótulo compite con el texto de la casilla.
- Regla: JERARQUIA-PREMIUM §2 (meta y caption 12 a 13 px; niveles separados por escala, no por peso). DESIGN §4 (ritmo: evitar bloques donde todo mide casi lo mismo).
- Instrucción para el implementador: en `estilo.css`, después de la línea 270 (cierre de `.tag`), añadir:

  ```css
  .consent-item .tag { font-size: 13px; }
  ```

  No cambiar el `.tag` global (lo usan Ajustes y el selector de perfiles a 12 px). Se elige 13 y no 12 porque estos rótulos llevan frases cortas («Necesario, no se puede apagar del todo») y no una sola palabra.
- Cómo verificar: `getComputedStyle(document.querySelector('.consent-item .tag')).fontSize` da `13px`. Contraste sin cambio: 4,92:1 en claro, 6,80:1 en nocturno.

### V-4 · Cada casilla es un bloque de dos frases en seminegrita, con la casilla flotando entre las dos líneas · Mejora

- Dónde: `crates/tn-pages/assets/consentimiento.html:33` y `:39`; `crates/tn-pages/assets/estilo.css:271-272`.
- Qué pasa: (a) las dos frases de cada casilla van enteras a 16 px seminegrita en `--strong`: son el texto más pesado de la pantalla después del título, y lo que se decide («Instalar solas las versiones nuevas…») no se separa de la explicación («Se consulta GitHub una vez al día.»). En Ajustes la misma opción ya va en nombre (15 px seminegrita) y descripción (14 px atenuada). (b) `.check` usa `align-items: center`: con dos líneas la casilla queda a media altura, entre renglones (centro en y 314, renglones en y 301 y 327 a 1280); con cuatro líneas a 360 queda 38 px por debajo del primer renglón. (c) el rótulo empieza en x 265, bajo la casilla (x 269), y el texto en x 300: la lectura va en zigzag.
- Regla: JERARQUIA-PREMIUM §1 (contraste de escala, no de peso; lo secundario se atenúa por color) y §8 (texto secundario atenuado). Misma opción, misma jerarquía en las dos superficies.
- Instrucción para el implementador:
  1. `consentimiento.html:33`, reemplazar la línea por:

     ```html
           <label class="check"><input id="actualizaciones" type="checkbox" checked> <span class="check-text"><span class="check-name">Instalar solas las versiones nuevas de TECNO NAV, con sus correcciones de seguridad.</span> <span class="check-note">Se consulta GitHub una vez al día.</span></span></label>
     ```

  2. `consentimiento.html:39`, reemplazar la línea por:

     ```html
           <label class="check"><input id="smartscreen" type="checkbox"> <span class="check-text"><span class="check-name">Activar la protección adicional de Microsoft (SmartScreen).</span> <span class="check-note">Microsoft recibe las direcciones que usted abre.</span></span></label>
     ```

     Las palabras son las mismas de hoy; solo se parten en dos `span`. Los `id` no cambian, así que `consentimiento.js` sigue igual.
  3. En `estilo.css`, después de la línea 272 (regla `.check input, .row input[type="checkbox"]`), añadir:

     ```css
     .consent-item .check { align-items: flex-start; }
     .consent-item .check input { margin: 4px 0 0; }
     .check-text { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
     .check-note { font-weight: 400; font-size: 15px; line-height: 1.5; color: var(--text); }
     .consent-list > .consent-item > .tag { margin-left: 28px; }
     ```

     `.check-name` no necesita regla: hereda 16 px, 600 y `--strong` de `.check`. El margen de 28 px es casilla (18) más separación (10) y solo alcanza a las dos tarjetas de arriba, no a los rótulos del detalle.
- Cómo verificar: a 1280, la casilla ocupa de y 292 a 310 y el primer renglón de y 288 a 314 (mismo centro, 301). Nombre, nota y rótulo empiezan los tres en x 293. Nota: `#3C4858` sobre `#FAFCFD` 9,03:1 en claro; `#B8BDC4` sobre `#2C2E32` 7,20:1 en nocturno. Referencia: `propuesta-bienvenida-claro-1280x720.png`, `propuesta-bienvenida-nocturno-1280x720.png`, `propuesta-bienvenida-claro-360x740.png`.

### V-5 · «Ver el detalle…» no muestra que se abre ni si está abierto · Mejora

- Dónde: `crates/tn-pages/assets/estilo.css:1156-1160`; `crates/tn-pages/assets/consentimiento.html:44`.
- Qué pasa: `display: flex` en el `summary` quita el triángulo del motor (valor calculado `flex`, sin marcador). Queda una línea teal en seminegrita dentro de una tarjeta: se reconoce como algo que se pulsa solo por el color y el peso de la letra, y abierto o cerrado se ve igual salvo por el contenido que aparece debajo. Los desplegables de Ajustes (`.more-box`, `estilo.css:796-800`) sí llevan flecha que gira.
- Regla: el estado abierto o cerrado tiene que verse en el propio control (DESIGN §12, WCAG 1.4.1 y 4.1.2 en su parte visual); mismo componente, misma señal en todo el sistema.
- Instrucción para el implementador: en `estilo.css`, después de la línea 1160 (regla `.consent-detail[open] > summary`), añadir:

  ```css
  .consent-detail > summary { list-style: none; }
  .consent-detail > summary::-webkit-details-marker { display: none; }
  .consent-detail > summary::after {
    content: ""; flex: none; width: 8px; height: 8px; margin-left: auto;
    border: solid var(--accent); border-width: 0 2px 2px 0;
    transform: translateY(-2px) rotate(45deg); transition: transform .16s ease-out;
  }
  .consent-detail[open] > summary::after { transform: translateY(2px) rotate(225deg); }
  ```

- Cómo verificar: la flecha queda a la derecha del enlace, apunta abajo cerrada y arriba abierta, en teal (`--accent`: 4,92:1 en claro, 6,80:1 en nocturno contra la tarjeta). Referencia: `propuesta-bienvenida-claro-1366x590.png`.

### V-6 · El error al guardar sale en el mismo teal que «Guardado» · Mejora

- Dónde: `crates/tn-pages/assets/consentimiento.js:14`; estilo en `crates/tn-pages/assets/estilo.css:273-274`.
- Qué pasa: «No se pudo guardar. Cierre y vuelva a abrir el navegador.» se escribe en `#estado` sin la clase `is-error`, así que sale en `--accent`, el mismo color de «Guardado» (línea 27). Éxito y error se distinguen solo leyendo la frase.
- Regla: DESIGN §7 «Estados» (el error va en `--danger`); JERARQUIA-PREMIUM §5 (estados semánticos visibles).
- Instrucción para el implementador: en `consentimiento.js`, insertar una línea antes de la 14, dentro del mismo `if`:

  ```js
        estado.classList.add('is-error');
  ```

  La regla `.status.is-error { color: var(--danger); }` ya existe (`estilo.css:274`). El color acompaña al texto, no lo reemplaza.
- Cómo verificar: abrir la página fuera del navegador (sin `window.chrome.webview`) y pulsar «Empezar»: el mensaje sale en `#AB2A26` (6,36:1 sobre el fondo claro) o `#F08A84` (6,35:1 sobre el fondo nocturno).

### V-7 · En Ajustes nada marca cuál de los dos interruptores es el recomendado · Mejora

- Dónde: `crates/tn-pages/assets/ajustes.html:143`; `crates/tn-pages/assets/estilo.css:621` (Ajustes › Privacidad y escudo).
- Qué pasa: las dos filas tienen el mismo aspecto. La bienvenida rotula la opción como «Recomendado»; en Ajustes esa señal solo está en el párrafo de la franja de arriba (`ajustes.html:125`), más de 300 px por encima de la fila. Si el interruptor queda apagado, nada en la fila dice que ese no es el estado aconsejado.
- Regla: la misma opción lleva la misma señal en las dos superficies; ANTI-GENERICO §1 fila 11 (el teal como texto solo en rótulos y enlaces: un rótulo, sin fondo ni borde).
- Instrucción para el implementador:
  1. `ajustes.html:143`, reemplazar la línea por:

     ```html
               <span class="set-name">Instalar solas las versiones nuevas <span class="set-tag">Recomendado</span></span>
     ```

  2. En `estilo.css`, después de la línea 621 (regla `.set-name`), añadir:

     ```css
     .set-tag { margin-left: 8px; font: 500 13px/1.4 "IBM Plex Mono", Consolas, monospace; color: var(--accent); white-space: nowrap; }
     ```

     Va dentro de `.set-name` a propósito: fuera de él, `.set-text > :not(.set-name)` (línea 619) le cambiaría tamaño y color.
- Cómo verificar: «Recomendado» en mono teal de 13 px a la derecha del nombre. Contraste `#1E7A80` 4,92:1 sobre el panel claro y 4,70:1 con el puntero encima de la fila; `#59C7CF` 6,80:1 y 6,32:1 en nocturno. Referencia: `propuesta-privacidad-claro.png`, `propuesta-privacidad-nocturno.png`.

## Lo que se revisó y está bien

- Contraste de todo el texto de las dos superficies, en claro y nocturno: mínimo 4,92:1 (tabla de arriba).
- Interruptor: encendido y apagado se distinguen por la posición de la perilla y por el relleno; se entiende sin color. Lo mismo la casilla (marca de verificación).
- Foco con teclado: anillo visible en casillas, interruptores (encendido y apagado), enlace del detalle y botón, en los dos temas.
- Franja de Privacidad: el párrafo nuevo ocupa dos líneas a 1280 y cinco a 360, sin desbordar; 7,82:1.
- Un solo botón relleno en la bienvenida («Empezar») y ninguno en la sección de Privacidad.
- Sin desbordamiento horizontal a 360, 768 ni 1280 (`scrollWidth` igual al ancho).
- Nocturno: nada roto. La franja pasa a tarjeta gris con borde y el teal queda como único acento.

## Visto fuera del alcance (para una auditoría de tokens)

- `label.set:hover` (`estilo.css:617`): la fila con el puntero encima cambia ΔL* 1,8 en claro y 2,3 en nocturno, casi imperceptible; en claro queda del mismo color que la cabecera del grupo. Afecta a todas las filas de Ajustes, no solo a la nueva.
- `estilo.css` solo empaqueta IBM Plex Sans 600 e IBM Plex Mono 500. Inter no viene: el texto se pinta en Segoe UI salvo que el equipo la tenga instalada.

## Para experto-uso

- El orden de las dos opciones es distinto en cada superficie: en la bienvenida va primero actualizaciones y después SmartScreen; en Ajustes, al revés (`ajustes.html:134-147`).
- «Nada opcional sale sin su permiso.» (`consentimiento.html:27`) convive con una casilla opcional que viene marcada. Lo mismo «solo sale esto, y solo con la opción activada» en `ajustes.html:131`.
- SmartScreen es «apagada» en la tarjeta (`consentimiento.html:40`) y «apagado» en el detalle (`:66`).
- La redacción final de los rótulos de V-2 es suya.
- Tras «Empezar» solo aparece «Guardado» a 14 px junto al botón deshabilitado; no se revisó si basta como confirmación.

## Orden de implementación

1. V-2 (texto de cuatro rótulos; no depende de nada).
2. V-3 y V-4 (rótulo a 13 px, casilla con nombre y nota). Van antes de V-1 porque cambian la altura de las tarjetas.
3. V-1 (clase `welcome` y bloque de poca altura). Medir a 1366 × 590 al terminar.
4. V-5 (flecha del detalle).
5. V-6 (clase de error en `consentimiento.js`).
6. V-7 (rótulo «Recomendado» en Ajustes).

No hay cambios de tokens ni de componentes compartidos: todas las reglas nuevas son propias de la bienvenida (`.consent-*`, `.check-*`, `.welcome`) o una clase nueva (`.set-tag`).

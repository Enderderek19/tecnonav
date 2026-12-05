# Gestor de contraseñas propio · TECNO NAV

Estado: diseño aprobado el 2026-11-27; en construcción en la Etapa 8 de `docs/plan.md`. Antes: diseño y modelo de amenazas (tarea 6.8 de la Etapa 6).
Fecha: 2026-11-27 · Responsable: equipo TECNOSOFTT.

Pedido del dueño: «nuestro propio gestor de contraseña seguro, realmente seguro, basándonos en Proton».

Hoy el gestor propio está en "No-objetivos" del `CLAUDE.md` y de `docs/spec.md`: se usa el guardado integrado de WebView2. Este documento es lo que hace falta aprobar para sacarlo de esa lista.

Marca de confianza: lo que no pude confirmar contra una fuente o contra el código dice **Sin verificar**.

---

## 0. Resumen para el dueño

1. **Se puede, y la parte criptográfica es la fácil.** Guardar contraseñas cifradas de forma robusta es un problema resuelto: clave maestra, derivación con argon2id, cifrado autenticado. Es el mismo diseño de Proton Pass, sin servidor.
2. **La parte difícil es rellenar formularios** en las páginas. WebView2 no ofrece una API de autocompletado para terceros ni mundos de JavaScript aislados propios. Se resuelve con el protocolo de depuración de Chromium (CDP) a través de WebView2, solo cuando la persona lo pide, solo en el origen exacto, sin rellenar al cargar la página (sección 3).
3. **Si olvida la clave maestra, las contraseñas se pierden.** No hay recuperación, porque no existe servidor ni copia de la clave. Es la consecuencia de que "ni siquiera nosotros podemos leerlas". Se puede ofrecer una hoja de recuperación impresa, opcional (sección 2.9).
4. **Lo que NO protege:** un programa malicioso que ya corre con la sesión de Windows de la persona mientras el gestor está desbloqueado (sección 4). Reduce el daño, no lo elimina. Ningún gestor lo elimina.
5. **Costo estimado:** unos 30 días de trabajo en agentes (4 a 5 semanas con lotes), con una revisión de seguridad obligatoria antes de usarlo con contraseñas reales (sección 6).
6. **Decisión que le toca:** aprobar la PUERTA Fase (sección 6) y elegir si se ofrece la hoja de recuperación y el desbloqueo con Windows Hello.

---

## 1. Qué hace Proton Pass en seguridad

Fuentes:

- Blog de Proton, «Proton Pass security model» (abril de 2023): <https://proton.me/blog/proton-pass-security-model>
- Página de seguridad de Proton Pass: <https://proton.me/pass/security>
- Código abierto de la biblioteca común (Android, iOS y web): <https://github.com/protonpass/proton-pass-common> (GPL-3.0)
- Bitwarden, para comparar el autocompletado: <https://bitwarden.com/help/auto-fill-browser/>

| Aspecto | Lo que hace Proton Pass | Fuente |
|---|---|---|
| Clave de la cuenta | Cada persona tiene una clave de usuario asimétrica. Proton la cifra con un hash bcrypt de la contraseña de la cuenta más la sal de la cuenta. El blog afirma que bcrypt es más robusto que PBKDF2 | Blog |
| Derivación | La contraseña no cifra los datos directamente: deriva una clave que abre la clave de usuario. Detalle actual de parámetros: Sin verificar (el blog es de 2023 y dice que puede haber cambiado) | Blog |
| Clave por bóveda | Cada bóveda tiene una clave aleatoria de 32 bytes, cifrada y firmada con la clave de usuario del dueño. Proton no puede leerla ni crearla. En una bóveda compartida, la clave se cifra con la clave pública de cada miembro | Blog, página de seguridad |
| Clave por elemento | Cada elemento (credencial) tiene su propia clave aleatoria de 32 bytes, cifrada con la clave de la bóveda. El elemento y su clave se cifran con AES-GCM de 256 bits. Sirve para compartir un solo elemento sin dar la bóveda entera | Blog |
| Qué ve el servidor | Solo datos cifrados. El cifrado y descifrado ocurren en el dispositivo. Proton afirma que ni siquiera ve qué servicios usa la persona (los metadatos también van cifrados) | Blog, página de seguridad |
| Compartir y OpenPGP | La protección de las claves de bóveda al compartir usa OpenPGP con curvas elípticas (Curve25519) | Página de seguridad |
| 2FA / TOTP | Una credencial puede guardar el secreto TOTP junto al usuario y la contraseña y mostrar el código. El blog no da más detalle; la página de seguridad no lo describe. Detalle: Sin verificar | Blog |
| Alias de correo | Crea direcciones de correo aleatorias por cuenta para no entregar el correo real; se apagan si el sitio se filtra o manda spam. Requiere el servicio de correo de Proton: **no aplica** a TECNO NAV sin servidor | Blog, página de seguridad |
| Passkeys | La página de seguridad enlaza a la función pero no la describe. Detalle: Sin verificar | Página de seguridad |
| Auditoría | Auditorías independientes con informes públicos y programa de recompensas por errores. Las aplicaciones son de código abierto | Página de seguridad |

**Licencia: Proton Pass es GPL-3.0.** TECNO NAV tomará **el diseño** (jerarquía de claves, cifrado por elemento, nada de claro en el servidor). **No se copia ni se adapta código de Proton**: un trozo copiado obligaría a publicar TECNO NAV bajo GPL-3.0 y `deny.toml` solo permite MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0 y MPL-2.0. Las ideas y los esquemas de claves no están protegidos por esa licencia, el código sí. El equipo implementa desde cero con crates de RustCrypto y este documento.

Diferencias con nuestro caso: Proton es multi-dispositivo y compartido, así que necesita claves asimétricas y OpenPGP. La versión 1 de TECNO NAV es solo local y de una persona, así que se queda con la parte simétrica y deja el esquema listo para que la Etapa 7 (sincronización) agregue el resto.

---

## 2. Diseño para TECNO NAV versión 1 (solo local)

### 2.1 Jerarquía de claves

```
Clave maestra (la teclea la persona; NUNCA se guarda)
   │  argon2id(sal 16 B, m=64 MiB, t=3, p=1)  → 32 B
   ▼
Clave de envoltura (KEK)            ← vive en memoria solo mientras se deriva
   │  descifra
   ▼
Clave de bóveda (VK, 32 B al azar, guardada envuelta con la KEK)
   │  descifra la clave de cada elemento
   ▼
Clave de elemento (IK, 32 B al azar por elemento, guardada envuelta con la VK)
   │  descifra
   ▼
Contenido del elemento (sitio, usuario, contraseña, nota, secreto TOTP)
```

- **La clave maestra no se guarda en ningún lado.** Solo existe en la cabeza de la persona y, un instante, en memoria al derivar.
- **Por qué una VK al azar y no cifrar con la KEK directamente:** cambiar la clave maestra solo vuelve a envolver la VK (un registro), no recifra todos los elementos; permite una segunda envoltura (hoja de recuperación, Windows Hello) sin duplicar datos; y deja el esquema listo para que la sincronización de la Etapa 7 comparta la VK cifrada.
- **Por qué clave por elemento (como Proton):** cuesta 32 bytes más la etiqueta por elemento y permite compartir o exportar un elemento sin tocar la bóveda. Si el equipo prefiere simplicidad y quita las IK, la VK cifra directo cada elemento; no cambia el modelo de amenazas de la versión 1. Recomendación: **mantenerlas**, porque quitarlas después cuesta una migración.
- **Verificación de la clave maestra sin guardar un hash:** si la KEK es la correcta, el descifrado autenticado de la VK funciona; si no, falla la etiqueta. No se guarda un verificador aparte (un verificador es un blanco más para el ataque de fuerza bruta fuera de línea).
- **Separación de claves:** de la VK se derivan subclaves con HKDF (por ejemplo una para el índice ciego de la sección 2.5). Una clave nunca sirve para dos usos.

### 2.2 Clave maestra distinta de la clave de persona

Hoy `tn-profiles` guarda un hash argon2id de la clave de persona (`crates/tn-profiles/src/password.rs`: 19 MiB, 2 pasadas, 1 hilo, límites contra hashes con parámetros enormes, espera creciente entre intentos). Eso es **control de acceso**, no cifrado, y su hash vive en `personas.json`, editable a mano.

La clave maestra del gestor **debe ser otra**, aunque la persona decida teclear lo mismo: nunca se deriva la KEK desde el hash guardado, porque ese hash es legible en disco. Se puede reutilizar el crate `argon2` (ya en el proyecto, versión exacta `=0.6.0`) y el patrón de límites de parámetros al leer, pero con parámetros más fuertes y una sal propia.

### 2.3 Derivación: argon2id

- Crate: `argon2 =0.6.0` (ya aprobado, no se añade dependencia). Licencia MIT OR Apache-2.0, aceptada por `deny.toml`.
- Parámetros iniciales propuestos: **m = 64 MiB, t = 3, p = 1**, sal de 16 bytes del generador del sistema (`getrandom`, ya en el proyecto). Es la zona de las recomendaciones de OWASP para argon2id (OWASP Password Storage Cheat Sheet: <https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html>; la combinación exacta recomendada: Sin verificar en este turno). Se afina con una medición en el equipo más débil objetivo (8 GB): objetivo de 0,5 a 1 s al desbloquear, siempre **fuera del hilo de interfaz** (regla del hilo de interfaz sin esperas).
- Los parámetros y la sal se guardan junto a la VK envuelta, con un número de versión del formato, para poder subirlos después (re-derivar al desbloquear si están por debajo del mínimo vigente).
- Al leer parámetros guardados se aplican **topes máximos**, igual que hace `tn-profiles`, porque la base se puede editar a mano y un `m` enorme congelaría el equipo.
- Largo mínimo de la clave maestra: más estricto que el de la clave de persona (hoy 4 caracteres). Propuesta: 12 caracteres, con medidor de fortaleza y recomendación de frase de varias palabras. La política exacta la decide el dueño.
- Límite de intentos: argon2id ya hace lento el ataque fuera de línea. Para el ataque en línea (alguien adivinando en la ventana) se reutiliza la espera creciente de `Lockout`.

### 2.4 Cifrado autenticado por elemento

Comparación de las dos opciones de RustCrypto:

| | AES-256-GCM (`aes-gcm`) | XChaCha20-Poly1305 (`chacha20poly1305`) |
|---|---|---|
| Nonce | 96 bits. Con claves de larga vida y nonces al azar hay riesgo de colisión tras muchas cifras; con una clave por elemento el riesgo es despreciable | 192 bits. Se puede elegir al azar sin riesgo práctico de colisión |
| Si el nonce se repite | Se rompe la confidencialidad y la autenticidad de esa clave | Mismo daño, pero la probabilidad es inalcanzable con 192 bits |
| Velocidad sin AES-NI | Lenta y más expuesta a canales laterales en software (mitigado por la implementación de RustCrypto) | Rápida y de tiempo constante por diseño en software |
| Compatibilidad con Proton | Es lo que usa Proton (AES-GCM de 256 bits) | Distinto de Proton; no importa porque no compartimos formato |
| Equipos objetivo | Windows 10 y 11 de 64 bits; casi todos con AES-NI | Igual de bien en todos |

**Recomendación: XChaCha20-Poly1305 con el crate `chacha20poly1305 0.11.0`** (versión estable más reciente en crates.io al 2026-11-27, licencia Apache-2.0 OR MIT según su ficha; la verificación exacta de licencia y de la superficie XChaCha en esa versión: Sin verificar hasta la PUERTA Dependencia). Motivo principal: nonce de 192 bits al azar sin pensar en colisiones, que elimina una clase entera de error de uso. AES-GCM sigue siendo aceptable si el dueño prefiere paridad con Proton: `aes-gcm 0.11.1` (Apache-2.0 OR MIT, requiere Rust 1.85, tiene las funciones `getrandom` y `zeroize` que usan `aead 0.6.1`).

Comprobación contra `deny.toml` (licencias permitidas: MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2/3, ISC, Zlib, Unicode-3.0, MPL-2.0):

- Las expresiones `MIT OR Apache-2.0` de los crates de RustCrypto (`aead 0.6.1`, `aes-gcm 0.11.1`, `hkdf 0.13.0`, `zeroize 1.9.2`, ya presente) se aceptan: basta que una de las alternativas esté permitida. Leí esos campos `license` en los `Cargo.toml` del registro local.
- `chacha20poly1305`, `chacha20`, `poly1305` y `universal-hash` son del mismo proyecto y de la misma licencia: Sin verificar hasta correr `cargo deny check` con el crate añadido en un cambio de prueba. Es parte de la PUERTA Dependencia.
- `multiple-versions = "warn"`: el árbol de RustCrypto de generación nueva ya está en el `Cargo.lock` (`digest 0.11.3`, `crypto-common 0.2.2`, `argon2 0.6.0`). Hay que elegir versiones de la misma generación para no duplicar `digest`/`crypto-common`. Sin verificar hasta `cargo tree -d` con el crate añadido.

Forma del formato (por elemento):

```
elemento = versión(1 B) ‖ nonce(24 B) ‖ texto cifrado ‖ etiqueta(16 B)
AAD = "tn-vault/1" ‖ id del elemento ‖ versión de formato
```

El AAD ata el texto cifrado a su id y versión: no se puede mover un registro cifrado a otra fila ni degradar la versión sin que falle la etiqueta. La IK envuelta con la VK usa un AAD distinto (`"tn-vault/1/ik"` ‖ id).

Nonce: siempre al azar del sistema (`getrandom`); nunca contador ni derivado del contenido. Una clave nueva por elemento y por cada recifrado.

### 2.5 Dónde se guarda: SQLite de la persona (PUERTA Esquema)

> **Desde la 1.12.4, una bóveda por perfil.** Cada perfil (contexto) guarda su bóveda en su propia base: el principal en `tecnonav.db` (la de siempre, con todo lo guardado antes) y cada perfil secundario en `tecnonav-{n}.db`, que empieza vacía y con su propia clave maestra. Antes todos los perfiles de la persona usaban la del principal. Decisión del dueño del 2026-12-02: lo ya guardado se queda en el principal; para pasar cuentas a otro perfil, exportar CSV en el principal e importarlo en el otro. Al borrar un perfil se borra su base, y con ella su bóveda. El esquema no cambia: las tablas de la bóveda ya existían en todas las bases.

Ya existe una base SQLite por persona (`tn-store`, `rusqlite` bundled). **Tocar el esquema exige PUERTA Esquema** y migración numerada (regla 5 del proyecto). Propuesta de tablas, para aprobar al abrir la etapa del gestor:

| Tabla | Columnas | Notas |
|---|---|---|
| `vault_meta` | `id` fijo 1, `formato`, `kdf_sal`, `kdf_m`, `kdf_t`, `kdf_p`, `vk_envuelta` (blob), `creada_en`, `cambio_maestra_en` | Una fila. Los parámetros se validan con topes al leer |
| `vault_item` | `id` (entero), `ik_envuelta` (blob), `datos` (blob cifrado), `tag_origen` (blob de 16 B, índice ciego), `creado_en`, `modificado_en`, `version` | Todo lo demás (título, usuario, contraseña, notas, TOTP, dirección exacta) va **dentro** de `datos`, cifrado |
| `vault_recup` (opcional) | `vk_envuelta_recup` | Solo si se acepta la hoja de recuperación (2.9) |
| `vault_hello` (opcional) | `vk_envuelta_dpapi` | Solo si se activa el desbloqueo cómodo (2.8) |

- **Índice ciego del origen:** para encontrar las credenciales de `https://ejemplo.com` sin descifrar toda la bóveda, `tag_origen = HMAC-SHA-256(subclave_indice, origen_exacto)`, recortado a 16 bytes. Con la bóveda bloqueada, quien lea la base ve etiquetas sin significado (sí puede ver qué elementos comparten origen y cuántos hay; es una fuga pequeña y aceptada, la declara el modelo de amenazas). Alternativa sin fuga: descifrar todo al desbloquear (bóvedas de cientos de elementos caben en memoria, pero se paga con más tiempo y más secretos vivos en memoria). Recomendación: índice ciego.
- **Qué no se guarda en claro:** ni dirección, ni nombre de usuario, ni título. El nombre del sitio sería un dato personal sensible (dice qué cuentas tiene la persona).
- **Registros (regla 6):** el gestor nunca escribe en el registro direcciones completas, usuarios, títulos, contraseñas ni nada de `datos`; a lo sumo "bóveda desbloqueada/bloqueada" y códigos de error.
- **Respaldos:** un robo de la carpeta `%LOCALAPPDATA%\TecnoNav\` entrega la base cifrada; es el escenario "copia de seguridad robada" de la sección 4.
- Alternativa descartada: un archivo aparte `boveda.tn` en lugar de SQLite. Ventaja: archivo único que se copia a mano y se comparte limpio en la Etapa 7. Desventaja: segundo motor de almacenamiento y de migraciones. Recomendación: SQLite de la persona, con las tablas separadas del historial para que se puedan exportar o borrar de una vez.

### 2.6 Bloqueo por tiempo e inactividad

- La bóveda **arranca bloqueada** en cada inicio de TECNO NAV y al cambiar de persona. Abrir el navegador no la abre.
- Se bloquea: por inactividad (propuesta: 5 minutos por omisión, configurable de 1 a 60; "nunca" no se ofrece en la versión 1), al bloquear la sesión de Windows (`WM_WTSSESSION_CHANGE`, requiere registrar la ventana), al minimizar si la persona lo marcó, al cerrar la ventana de la persona y a pedido ("Bloquear ahora").
- "Inactividad" se mide con el último uso del gestor (copiar, rellenar, abrir un elemento), no con la navegación.
- **Despertador:** el bloqueo por inactividad necesita un temporizador. Va como **un solo disparo que se rearma al usar el gestor y no existe con la bóveda bloqueada**, anotado en la tabla "Despertadores" de `docs/rendimiento.md` en el mismo cambio. Sin sondeo.
- Al bloquear: se descartan la VK y todas las IK en memoria (sección siguiente), se cierran las vistas del gestor y el menú de rellenado, y se limpia el portapapeles si lo escrito por el gestor sigue ahí.

### 2.7 Secretos en memoria

- Crate `zeroize 1.9.2` (**ya está en `Cargo.lock`**, solo falta declararlo directo en el crate nuevo: PUERTA Dependencia por ser dependencia directa nueva, aunque la versión no cambia).
- Todo tipo que guarde clave o contraseña (`Secret`, KEK, VK, IK, contraseña descifrada) implementa `Zeroize` y `ZeroizeOnDrop`; no implementa `Debug` ni `Display` ni `Clone` (se rodea con un envoltorio que imprime `***`). `tn-shell` ya tiene un `Secret` para la clave de persona: se evalúa reutilizar su patrón.
- Las contraseñas descifradas viven en un `Vec<u8>` o arreglo de tamaño fijo con `zeroize`, nunca en `String` que se copia y se reasigna sin control. Ningún secreto en variables de entorno, ni en argumentos, ni en el título de ventana.
- **Límite honesto:** `zeroize` borra el buffer que controlamos. No borra copias que ya hizo Windows (archivo de paginación, hibernación), el portapapeles, ni lo que el proceso de WebView2 reciba en el campo de la página. Opcional: bloquear páginas con `VirtualLock` para que la clave no vaya al archivo de paginación (código `unsafe` en `tn-shell`, con su `// SAFETY:`); su efecto real: Sin verificar.
- El crate de criptografía (`tn-vault`, nombre propuesto) declara `#![forbid(unsafe_code)]`. Todo lo que toque API de Windows (DPAPI, Windows Hello, portapapeles, bloqueo de sesión) va en `tn-shell` con los comentarios `SAFETY` que exige la regla 1.
- **Volcado de memoria:** si Windows genera un volcado de un fallo mientras la bóveda está abierta, el volcado puede contener secretos. Desde la 1.12.0 no existe informe de fallos remoto ni casilla de consentimiento para él; si algún día existe, nunca debe incluir memoria.

### 2.8 Windows Hello y DPAPI: desbloqueo cómodo, opcional

Idea: tras desbloquear una vez con la clave maestra, la persona puede activar "desbloquear con Windows Hello o PIN" para no teclear la maestra en cada bloqueo por inactividad. Mecanismo: se guarda una segunda copia de la VK **envuelta con una clave que Windows protege** (DPAPI ligada al usuario de Windows, o una credencial de Windows Hello), en `vault_hello`.

Riesgos, que hay que aceptar o rechazar de forma explícita:

- **DPAPI protege contra otro usuario de Windows y contra un disco robado, no contra un programa que corra como la misma persona.** Cualquier proceso con esa sesión puede pedir el descifrado. Con el desbloqueo cómodo activo, la fuerza del gestor frente a malware baja de "clave maestra" a "sesión de Windows". Por eso es **opcional y apagado por omisión**, con texto claro en Ajustes.
- Windows Hello (verificación de usuario con `UserConsentVerifier` o credenciales de clave, API `Windows.Security.Credentials.UI`): pide un gesto biométrico o PIN. Es más fuerte que DPAPI solo, pero depende de que el equipo tenga TPM y Hello configurado; en equipos de oficina sin ellos no funciona. Cómo se enlaza la VK a Hello (¿la credencial cifra la VK o solo autoriza leerla de DPAPI?): Sin verificar; se decide en el prototipo. Un "solo autoriza" es una puerta de interfaz que el malware puede saltarse llamando a DPAPI directo: no cuenta como cifrado.
- Tras 3 fallos de Hello, o tras reiniciar el equipo, o tras N días, se vuelve a pedir la clave maestra.
- Cambiar la clave maestra o desactivar Hello borra la envoltura de `vault_hello`.
- Recomendación: dejarlo para una segunda fase del gestor (tarea G9), después de la revisión de seguridad del núcleo. La versión 1 del gestor sale solo con clave maestra.

### 2.9 Hoja de recuperación (decisión del dueño)

Sin servidor no hay "olvidé mi contraseña". Opción para quien quiera red de seguridad: al crear la bóveda, generar una **clave de recuperación** de 256 bits al azar, mostrarla una vez (formato legible en grupos, con opción de imprimir), y guardar una segunda envoltura de la VK con ella (`vault_recup`). Quien tenga la hoja tiene acceso total: se guarda en un cajón, no en el mismo equipo. **Es opcional; si no se genera, olvidar la clave maestra significa perder las contraseñas.** Esa frase va, tal cual, en la pantalla de creación, con una casilla de "Entendí que no hay recuperación".

### 2.10 Exportar e importar

**Importar** (tarea G6):

- **Chrome, Brave y Edge:** archivo CSV que esos navegadores exportan desde Configuración, Contraseñas, Exportar. Columnas esperadas `name,url,username,password` y, en versiones recientes, `note` (el formato exacto y sus cambios entre versiones: Sin verificar; el lector se hace tolerante, ubica las columnas por el nombre del encabezado y rechaza lo que no reconoce). Coincide con el supuesto S7 de `docs/spec.md`.
- **El guardado actual de WebView2:** el motor guarda las contraseñas en `Login Data` (SQLite) dentro de la carpeta de datos de la persona, con una clave protegida por Windows. **No se descifra ese archivo.** Leerlo a mano es la técnica de los programas que roban contraseñas, depende de detalles internos de Chromium que cambian (por ejemplo el cifrado ligado a la aplicación de las versiones nuevas de Chrome; en WebView2: Sin verificar) y la decisión del 2026-11-25 ya lo descartó. Camino recomendado: la persona exporta desde la página de contraseñas del motor si esta se puede abrir en una pestaña (`edge://settings/passwords` u otra; que WebView2 la permita: Sin verificar, se prueba en la tarea G10) o desde Brave, Chrome o Edge, y importa el CSV.
- **El CSV es un archivo con contraseñas en claro.** La pantalla de importar avisa antes, lo lee en memoria, no lo copia, ofrece borrarlo al terminar (nota: en discos SSD un borrado normal no garantiza que los datos desaparezcan) y lo trata con topes de tamaño y de filas, contra archivos hostiles. El importador se fuzzea.
- **Proton Pass (1.9.1):** el ZIP cifrado con PGP que Proton recomienda, con su frase. La página saca del ZIP solo `Proton Pass/data.pgp` (va sin comprimir) y lo manda al servicio con la frase; `tn-vault::pgp` lo descifra en memoria y `proton_import.rs` lo convierte. En el disco queda siempre cifrado. Detalles:
  - `pgp.rs` acepta solo lo que escribe Proton: SKESK v4 con S2K iterado SHA-256, AES-256 y SEIPD v1. Comprueba el MDC antes de entregar un solo byte. Datos sin integridad, llaves públicas, AEAD (SEIPD v2), Argon2 y contenido comprimido se rechazan. El ZIP sin cifrar también: se pide exportar con PGP.
  - El usuario es el nombre de usuario o, si está vacío, el correo. Cada sitio distinto de un acceso da una entrada. El código de dos pasos y los campos propios de texto (a las notas) entran. Desde la 1.11.0 entran también las passkeys, cada una como elemento aparte (5.2). No entran: lo de la papelera, notas, tarjetas, alias, identidades ni los campos ocultos (las notas se ven sin volver a pedir la clave maestra). Todo lo omitido se cuenta en el resumen, por motivo.
  - Riesgo aceptado: el analizador de JSON deja en su memoria intermedia copias sin borrar de los textos con caracteres escapados, y la página tiene la frase en JavaScript hasta enviarla. Una dirección no válida en un acceso con otras válidas se descarta sin contarse.
  - Direcciones `http` al importar (1.10.0): las de la red local entran como están; las de internet sin puerto propio entran como `https` del mismo host, que es adonde llevan hoy esos sitios (la clave nunca se ofrece sin cifrar); las demás se cuentan como omitidas. Volver a importar el mismo archivo agrega solo lo que falte.
- Sin duplicar: mismo origen exacto y mismo usuario es una entrada ya existente (se pregunta, no se sobrescribe en silencio).

**Exportar** (tarea G6): CSV en claro con la misma forma que usan Chrome y Brave, para no dejar a la persona atada al producto. Es una acción peligrosa: pide la clave maestra de nuevo (aunque la bóveda esté desbloqueada), muestra una advertencia de que el archivo queda sin protección, y no se puede disparar desde una página. Variante cifrada de exportación propia: no en la versión 1.

### 2.11 Generador de contraseñas

- Fuente de azar: `getrandom` del sistema. Nunca `rand` sembrado con la hora.
- Elegir caracteres **sin sesgo de módulo** (rechazo de valores fuera de rango, no `% n`).
- Opciones: largo (por omisión 20), mayúsculas, minúsculas, dígitos, símbolos, excluir caracteres confusos (`0 O l 1 I`); modo frase de varias palabras (lista de palabras propia, licencia clara; cuál lista: Sin verificar). Muestra una estimación de entropía en bits.
- Lógica pura, sin I/O: se prueba con unidad (rango, distribución aproximada, que respete la política).
- Respeta reglas de sitios raros (máximo de largo, símbolos prohibidos) con opciones del usuario, no con adivinanza.

### 2.12 TOTP (código de segundo factor)

- RFC 6238 sobre RFC 4226: HMAC-SHA-1 por omisión (lo que usan casi todos los servicios), también SHA-256 y SHA-512, 6 u 8 dígitos, paso de 30 s. Lectura del secreto desde el URI `otpauth://` (se ingresa tecleado o pegado; escanear un QR de pantalla queda fuera de la versión 1).
- Implementación propia chica sobre `hmac 0.13.0` y `sha1 0.11.0`/`sha2 0.11.2` (crates de RustCrypto, MIT OR Apache-2.0) o el crate `totp-rs 6.0.0`. **Recomendación: implementación propia**: son 50 líneas con los vectores de prueba del RFC, y evita un crate más con su cadena de dependencias (el uso de SHA-1 aquí es el estándar de TOTP, no una elección de seguridad nuestra). Versiones y licencias: Sin verificar hasta la PUERTA Dependencia.
- El secreto TOTP se guarda **dentro del elemento cifrado**, con la misma protección que la contraseña. Aviso al usuario: guardar contraseña y segundo factor en el mismo gestor reduce el valor del segundo factor frente a quien abra la bóveda; Proton lo hace y lo permite; se deja a elección y se avisa.
- El código de TOTP nunca se rellena solo al cargar la página (Bitwarden tampoco lo hace en la carga). Solo por gesto.
- La pantalla muestra el código y su cuenta regresiva **solo mientras el elemento está abierto**: la cuenta regresiva es un temporizador de la interfaz que se apaga al cerrar (Despertadores).
- Salto de reloj: TOTP depende de la hora del equipo; mostrar la hora de Windows como pista cuando falle.

### 2.13 Passkeys y alias de correo

- **Alias de correo:** fuera. Exige un servicio de correo que TECNO NAV no tiene.
- **Passkeys (WebAuthn):** fuera de la versión 1; entraron en la 1.11.0 (Etapa G14, sección 5.2). WebView2 no deja registrar un proveedor propio, así que la bóveda guarda la clave y el autenticador virtual del motor firma.

### 2.14 Interfaz

- La pantalla del gestor es una **página interna** (`interno.tecnonav.example`, con CSP y sin contenido remoto, reglas 2 y 3). Las llamadas al puente (crear, desbloquear, bloquear, listar, copiar, borrar, generar, importar) se añaden a la tabla "Superficie expuesta" de `docs/seguridad.md` en el mismo cambio, con tipos estrictos `serde` y `deny_unknown_fields` (regla 11).
- La clave maestra se teclea en un campo de la interfaz **nativa** (como el selector de persona, que ya recibe un `Secret`) o en una página interna, **nunca en una página web externa**, y no viaja por el puente más allá de un mensaje de un solo uso. Preferencia: campo nativo, porque no pasa por un proceso de página.
- El menú de rellenado (sección 3) lo dibuja la interfaz nativa de TECNO NAV, fuera de la página. Es lo que impide el clickjacking.
- Copiar al portapapeles: al copiar, se marca el contenido con los formatos de Windows `ExcludeClipboardContentFromMonitorProcessing` y `CanIncludeInClipboardHistory = 0` (documentados por Microsoft; su efecto sobre el historial del portapapeles y sobre aplicaciones de terceros: Sin verificar) y se vacía a los 30 s si sigue ahí lo copiado (un temporizador de un disparo, a la tabla Despertadores).
- Sin emojis, textos en español, tratando de usted, según `DESIGN.md`.

---

## 3. La parte difícil: rellenar formularios

### 3.1 El problema

WebView2 no tiene una API de autocompletado para terceros. Lo que sí hay (leído en `webview2-com-sys 0.39.1`, `bindings.rs`):

- `AddScriptToExecuteOnDocumentCreated`: ejecuta un guion en **cada página y cada marco** al crearse el documento, antes que los guiones de la página. Corre en el **mismo mundo de JavaScript que la página**.
- `ExecuteScript` (en la vista y en `ICoreWebView2Frame`): ejecuta un guion, también en el mundo de la página.
- `PostWebMessageAsJson` y `WebMessageReceived`: puente entre la página y Rust. Un guion de la página ve `window.chrome.webview` y puede **hablar con nuestro puente** si no se filtra el origen.
- `CallDevToolsProtocolMethod`: envía comandos del protocolo de depuración de Chromium (CDP) y permite suscribirse a sus eventos.
- `ICoreWebView2Settings4`: `IsPasswordAutosaveEnabled` (hoy lo activa `tn-webview`, en `lib.rs`) e `IsGeneralAutofillEnabled`. Son interruptores del guardado del motor, no una API para que lo use otro gestor.
- **No hay API de "mundos aislados" propia.** Busqué `isolated` y `WorldId` en los enlaces y no aparece nada. Los mundos aislados existen en Chromium y se crean con CDP (`Page.createIsolatedWorld`, `Page.addScriptToEvaluateOnNewDocument` con `worldName`, `Runtime.evaluate` con `contextId`) y se pueden alcanzar desde WebView2 con `CallDevToolsProtocolMethod`. Que WebView2 acepte esos comandos CDP sin restricciones y que se comporten así en el runtime Evergreen vigente: **Sin verificar; es lo primero que prueba el prototipo (G7a).**

Referencias: <https://learn.microsoft.com/microsoft-edge/webview2/reference/win32/icorewebview2> (interfaz y `CallDevToolsProtocolMethod`); <https://chromedevtools.github.io/devtools-protocol/tot/Page/> (comandos `Page.*`; no la leí completa en este turno).

### 3.2 Amenazas propias del rellenado

1. **La página lee lo rellenado.** Cualquier valor que se ponga en un campo vive en el DOM. JavaScript de la página (o de un script de terceros que la página cargó) puede leer `input.value`. Ningún aislamiento lo evita: si se rellena, la página lo puede ver. Por eso la defensa real es **a quién se rellena** (origen exacto), no cómo.
2. **Guion inyectado en el mundo de la página.** Si el detector de formularios corre donde corre la página, la página puede reemplazar funciones, observar el guion o suplantar los mensajes. Un mundo aislado lo evita: comparte el DOM, no las variables ni los prototipos.
3. **Página que habla con nuestro puente.** `window.chrome.webview.postMessage` está disponible a la página. El puente del gestor debe aceptar mensajes **solo** de nuestro origen interno y **nunca** pedidos de "dame la credencial de X" desde una página web.
4. **Formulario falso o dominio parecido.** `bancoejemplo.com` frente a `bancoejernplo.com` (rn por m), subdominios (`login.ejemplo.com.atacante.com`), o un formulario inyectado en una página legítima con XSS. Defensa: origen **exacto** (esquema, host y puerto), no coincidencia por dominio base.
5. **Iframes de otro origen.** Un iframe del atacante incrustado en una página legítima, o un formulario de pago de un tercero. Defensa: el origen que cuenta es el del **marco donde está el campo**, obtenido por el navegador y no por lo que la página dice. Un marco cuyo origen no coincide no recibe nada.
6. **Clickjacking.** Una página que superpone un campo invisible bajo un botón. Defensa: el gesto ocurre **fuera** de la página, en la interfaz nativa.
7. **Rellenado automático al cargar.** Es el modo en que los gestores filtraron credenciales a terceros (iframes y guiones de publicidad en páginas legítimas). Bitwarden lo trae apagado y advierte que "sitios comprometidos o no confiables podrían aprovecharlo para robar credenciales" (<https://bitwarden.com/help/auto-fill-browser/>). **No existe en TECNO NAV.**
8. **HTTP o certificado inválido.** Nunca rellenar en `http` de internet ni en una página con error de certificado, aunque la persona haya aceptado continuar (1.11.2, solo red local). Desde la 1.10.0, por orden del dueño, sí en `http` de la red local (regla 4 de la sección 3.5). Bitwarden advierte antes de rellenar en HTTP un sitio guardado como HTTPS.
9. **Campos ocultos.** Campos con `display:none` o fuera de la pantalla que los gestores rellenan y la página lee. Se rellenan solo campos visibles, con tamaño y posición razonables, y de tipo `password` o de usuario identificados por el propio navegador.
10. **Eventos falsos.** Una página que ve `isTrusted = false` o su ausencia para detectar que lo rellenó un programa. Los sitios que la usan lo hacen para sus propias validaciones; la inserción por CDP (`Input.insertText` o eventos del sistema) produce eventos de confianza.

### 3.3 Opciones

| Opción | Cómo | Pros | Contras |
|---|---|---|---|
| **A. Guion permanente en el mundo de la página** (`AddScriptToExecuteOnDocumentCreated`) que detecta formularios, pide la credencial por el puente y la escribe | La más simple | La página ve y puede manipular el guion y el puente. Corre en **todas** las páginas aunque no haya credencial (costo de CPU y memoria, choca con la regla 13). Es la peor para un gestor "realmente seguro". **Descartada.** |
| **B. Mundo aislado por CDP** (`Page.createIsolatedWorld` o `Page.addScriptToEvaluateOnNewDocument` con `worldName`) creado **solo cuando la persona pide rellenar**, con un guion que lista los campos y devuelve metadatos | La página no ve el guion ni sus variables; el DOM es compartido | Depende de CDP desde WebView2 (Sin verificar); cada marco necesita su propio mundo; un guion en el mundo aislado sigue pudiendo ser engañado por un DOM falso |
| **C. B para detectar, y escribir el valor con entrada simulada del sistema por CDP** (`Input.insertText`, o eventos `Input.dispatchKeyEvent`) con el campo ya enfocado (`DOM.focus`), sin pasar el secreto por un guion | El secreto nunca está en una cadena de JavaScript de ningún mundo; no se puede interceptar con `Object.defineProperty`/prototipos; los eventos son de confianza | Funciona campo por campo; depende de CDP (Sin verificar); la contraseña igual termina en el DOM, que es inevitable; sitios con campos personalizados (componentes no estándar) a veces no responden |
| **D. Rellenado por interfaz de accesibilidad de Windows (UI Automation)** | No usa JavaScript | No ve el contenido de WebView2 con la fiabilidad necesaria, es frágil e invasivo. **Descartada** |
| **E. Sin rellenado: solo copiar y pegar** | Cero riesgo de rellenado | Incómodo; no cumple el pedido del dueño. Sirve de **respaldo** cuando B/C no funcionan en un sitio |

### 3.4 Cómo lo hacen Proton Pass y Bitwarden

- Ambos son **extensiones de navegador** y usan *content scripts*, que Chromium ejecuta en un **mundo aislado** propio de la extensión. Es la misma garantía que se busca con la opción B, y viene gratis con el sistema de extensiones, que WebView2 no ofrece como interfaz (decisión del kickoff: extensiones fuera de la versión 1).
- Bitwarden: el rellenado exige un gesto (elegir una entrada del menú en línea, atajo `Ctrl/Cmd+Shift+L` o menú contextual); el rellenado al cargar está apagado por omisión; todos los métodos exigen que el elemento tenga una dirección guardada; la coincidencia por omisión es el **dominio base**, no el origen exacto (más cómodo, más riesgo); en marcos cuyo origen no coincide, el rellenado al cargar se desactiva en silencio y los manuales avisan; no rellena TOTP al cargar; avisa si rellena una página HTTP guardada como HTTPS (<https://bitwarden.com/help/auto-fill-browser/>). El mecanismo interno de inyección: Sin verificar, la página consultada no lo detalla.
- Proton Pass (extensión): detalle del mecanismo de rellenado y de coincidencia de dominios: **Sin verificar**. Lo que sí documenta es el cifrado de extremo a extremo (sección 1), no cómo inyecta en la página.
- **Lo que TECNO NAV copia de ellos:** gesto obligatorio, apagado al cargar, aviso en marcos de otro origen, TOTP solo por gesto. **Lo que hace más estricto:** origen exacto en vez de dominio base, y ningún rellenado en marcos de otro origen (en la versión 1).

### 3.5 Recomendación

**Opción C con respaldo E**, con estas reglas duras:

1. **Origen exacto.** La credencial se guarda con el origen exacto (`https://acceso.ejemplo.com`, con esquema, host y puerto). Solo se ofrece cuando el origen **del marco** coincide byte a byte (host en minúsculas, punycode normalizado; sin comodines ni "dominio base"). Un subdominio distinto es otra credencial; el menú puede sugerirlo como "otra dirección guardada" sin rellenar. El origen sale del navegador (la dirección del marco que WebView2 ya conoce), no de lo que informe la página.
2. **Solo con un gesto de la persona**, hecho **en la interfaz nativa** de TECNO NAV (botón del gestor en la barra, atajo de teclado, o elegir en el menú nativo). No hay menú dibujado dentro de la página, para que no haya clickjacking. No hay rellenado al cargar ni "rellenado automático" en ninguna configuración.
3. **Solo marco principal en la versión 1.** Los iframes de otro origen no reciben nada; los de mismo origen, tampoco al principio (se evalúa en una segunda fase).
4. **Solo `https`, o `http` en la red local (1.10.0, orden del dueño, 2026-12-01).** Red local: IPv4 privada (10/8, 172.16/12, 192.168/16), nombre de una sola etiqueta que empieza por letra, o `.local`, `.lan`, `.internal` y `.home.arpa` (`es_red_local` en `tn-vault` e `is_local_network_host` en `tn-webview`, con una prueba que exige que digan lo mismo). `localhost` y `127.0.0.1` siguen fuera (G11-16: cualquier programa del equipo puede escuchar ahí). El `http` de internet y los errores de certificado se bloquean y se explican. Un origen `http` nunca casa con el `https` del mismo equipo. **Riesgo aceptado:** en `http` la contraseña viaja sin cifrar y quien esté en esa red puede leerla o hacerse pasar por el equipo; el aviso de guardar, el panel de cuentas y la ficha lo dicen («Red local · sin cifrar»).
5. **Solo campos visibles**, tipo `password` y el campo de usuario identificado por el guion aislado, comprobando tamaño y visibilidad.
6. **Nada permanente** (hasta la 1.8.2; lo que cambió está en 5.1). No se registra ningún guion que corra en todas las páginas. El mundo aislado se crea con el gesto y el motor puede reutilizarlo mientras viva el documento; lo que se limpia al terminar el rellenado (milisegundos) es su contenido (el guion no deja nada en él); entre gestos, cero costo y cero superficie. Esto respeta la regla "lo que no se ve no trabaja" y la regla de que no haya sondeos.
7. **El puente del gestor solo acepta mensajes del origen interno** (regla 2). La página no puede pedir credenciales. Si el guion aislado necesita hablar con Rust, lo hace por canales de CDP (resultados de `Runtime.evaluate` o `Runtime.addBinding` en ese mundo; este último: Sin verificar) y no por el puente que ven las páginas.
8. **El secreto no pasa por JavaScript** cuando sea posible: se enfoca el campo con CDP y se escribe con `Input.insertText` (opción C). Si el sitio no acepta ese método, el respaldo es un valor asignado desde el mundo aislado con eventos `input` y `change`, o copiar y pegar (E). **Cambio G11-01 (2026-11-28):** `Input.insertText` escribe en lo que tenga el foco y un iframe hostil puede robarlo, así que el rellenado ya no lo usa: el respaldo pasó a ser el método único (valor asignado sobre el campo exacto, por su `objectId`, desde el mundo aislado, con el setter nativo y eventos `input` y `change`; sin foco). El secreto pasa por el mundo aislado en un búfer que se borra. Ver `docs/mediciones/2026-11-28_g11-rellenado.md`.
9. **Aviso al estilo de Bitwarden** cuando el origen no coincida exacto pero se parezca (otro subdominio, otro puerto): "Esta página no es la dirección guardada".
10. **Guardar una credencial nueva** (detectar que la persona acaba de iniciar sesión) necesita observar el envío del formulario: eso sí pide un guion que viva en la página. Para la versión 1 se recomienda **no auto-detectar**: botón "Guardar esta contraseña" en la interfaz nativa que, en ese momento y por gesto, lee del campo con el mundo aislado. Si el dueño lo quiere automático, es una fase posterior (G8) con un guion en un mundo aislado que solo escucha `submit` y se mide contra el presupuesto de rendimiento. Detección de cambios de contraseña: igual, fase posterior. **Cambio Etapa G12 (1.9.0):** el dueño lo pidió automático; la fase posterior está hecha, sección 5.1.

Qué NO resuelve nada de esto: una página legítima comprometida en el origen exacto (por ejemplo un script de terceros con XSS en `https://acceso.ejemplo.com`) puede leer el valor ya rellenado. Es el límite de cualquier gestor: protege contra páginas falsas, no contra una página verdadera hackeada.

**Prototipo previo (G7a, antes de gastar días en el resto):** en una página de prueba local, comprobar con `CallDevToolsProtocolMethod` que (1) `Page.createIsolatedWorld` funciona en el marco principal, (2) un `Runtime.evaluate` en ese mundo ve el DOM pero no las variables globales de la página, (3) `DOM.focus` + `Input.insertText` rellena un `<input type=password>` y dispara los eventos de confianza, (4) un marco de otro origen se detecta y se rechaza. Si (1) o (3) fallan, el plan cae a la variante de valor asignado desde el mundo aislado o, en el peor caso, a copiar y pegar solo (E) mientras se replantea.

---

## 4. Modelo de amenazas

Método: STRIDE simplificado por escenario. "Qué protege" es lo que el diseño cumple; "qué NO" es lo que queda fuera o es deuda.

| # | Escenario | Qué puede intentar | Qué protege el diseño | Qué NO protege |
|---|---|---|---|---|
| 1 | **Malware en el equipo, con la sesión de la persona**, bóveda **bloqueada** | Leer la base SQLite; registrar teclas; hacer fuerza bruta fuera de línea | Contenido cifrado con XChaCha20-Poly1305; sin la maestra no se descifra; argon2id (64 MiB, t=3) encarece cada intento | Contraseñas débiles (ataque de diccionario viable). Un registrador de teclas captura la maestra al teclearla. Malware que se instala y espera. Con PIN puesto, durante una pausa, leer la memoria del proceso permite probar PIN (5.3) |
| 2 | **Malware con la sesión, bóveda desbloqueada** | Leer la memoria del proceso; leer el portapapeles; capturar la pantalla; inyectar en el proceso | Poco: la VK está en memoria. Se acorta la ventana con el bloqueo por inactividad y de sesión, `zeroize` al bloquear, el portapapeles se limpia | **Es el límite de cualquier gestor local.** Un atacante con ejecución de código en la misma cuenta lo supera. Si se activa Windows Hello/DPAPI, también puede pedirle a DPAPI que abra la envoltura sin la maestra |
| 3 | **Otra persona con acceso físico al equipo** (la persona se levanta) | Abrir el navegador, mirar la bóveda, usar el rellenado | Bóveda bloqueada al iniciar y tras inactividad; bloqueo con la sesión de Windows; acciones peligrosas (exportar, ver contraseña) vuelven a pedir la maestra; el rellenado exige el gestor desbloqueado | Otra persona con el equipo **ya desbloqueado y la bóveda abierta** durante la ventana de inactividad; hombro mirando la pantalla (se oculta la contraseña por omisión) |
| 4 | **Otra persona con acceso al disco** (equipo apagado, copia del disco) | Copiar `%LOCALAPPDATA%\TecnoNav\` y atacar fuera de línea | Todo cifrado con la VK; solo `tag_origen` (HMAC) y metadatos mínimos legibles | Qué cantidad de elementos hay y cuáles comparten origen. La carpeta de WebView2 (cookies, sesiones) **sigue sin cifrar** por la deuda aceptada del `docs/seguridad.md`: las cookies de sesión abiertas valen tanto como la contraseña |
| 5 | **Página maliciosa** | Leer lo rellenado; engañar al rellenado con un dominio parecido o iframe; llamar al puente; clickjacking | Origen exacto, gesto nativo, sin rellenado al cargar, solo marco principal, el puente rechaza orígenes externos, mundo aislado para el detector, nada permanente en la página | La página **verdadera** hackeada en el origen exacto; que lo rellenado queda en el DOM; páginas que piden la contraseña con un formulario propio (phishing donde la persona teclea a mano) |
| 6 | **Red** | Interceptar tráfico; reemplazar descargas | El gestor no usa la red en la versión 1: ninguna contraseña sale del equipo. La comprobación de contraseñas filtradas (HIBP) **no entra** en la versión 1 (si entra: solo el prefijo del hash SHA-1 de 5 caracteres, modelo k-anonimato; Sin verificar su API vigente) | Lo que la persona escribe en una página sin HTTPS (por eso se bloquea el rellenado en HTTP) |
| 7 | **Copia de seguridad robada** (copia de la carpeta o del equipo en la nube, imagen del disco) | Igual que el 4, pero a lo largo del tiempo; un robo antiguo con la clave maestra antigua | Igual que el 4; cambiar la maestra vuelve a envolver la VK **pero una copia antigua con la maestra vieja sigue abriéndose con la maestra vieja**: se avisa, y para invalidarla hay que **rotar la VK** (recifrar todo) | Una copia vieja con una maestra débil. Rotación de VK: opción en Ajustes, con costo de recifrar |
| 8 | **Olvido de la clave maestra** | — | — | **Sin recuperación.** Las contraseñas guardadas se pierden de forma definitiva. Nosotros tampoco podemos abrirlas. Mitigaciones opcionales: hoja de recuperación (2.9), exportación periódica protegida a mano, guardar la maestra en un sobre. Hay que decirlo en pantalla al crearla |
| 9 | **Archivo CSV de importar o exportar** | Quedar en disco con contraseñas en claro; sincronizarse a la nube; hostil (CSV malicioso) | Aviso y ofrecimiento de borrar; análisis con topes; sin evaluar fórmulas; exportar pide la maestra de nuevo | Un CSV exportado que la persona deja en el escritorio; los SSD no garantizan el borrado |
| 10 | **Registro y fallos** | Contraseñas o direcciones en los registros, informes de fallos o volcados | Regla 6; ningún secreto en `Debug`; el informe de fallos nunca incluye memoria | Un volcado de memoria que haga Windows por su cuenta mientras está desbloqueada |
| 11 | **Dependencias** | Compromiso de un crate de criptografía o de TOTP | Solo crates de RustCrypto de versión exacta; `cargo audit` y `cargo deny` por cada cierre; PUERTA Dependencia por cada uno; revisión de la cadena | Un compromiso de la cadena de suministro antes de que lo detecten |
| 12 | **Errores de implementación propia** (nonce, comparación, formato) | Debilitar el cifrado sin que se note | Una sola construcción (XChaCha20-Poly1305 con nonce al azar, AAD), vectores de prueba, pruebas de propiedad (cifrar y descifrar, alterar un bit y verificar el fallo), revisión de seguridad independiente antes de usarlo | Fallos que ninguna prueba cubra: por eso la revisión obligatoria de la sección 6 |
| 13 | **Ataque de rebaja** (versión del formato más débil, parámetros argon2id de 1 iteración) | Editar la base para bajar los parámetros | Topes **mínimos** y máximos de parámetros al leer; si están por debajo del mínimo, se rechaza o se re-deriva al desbloquear | Un atacante con escritura en la base **y** acceso a la maestra tecleada |

Qué protege en una frase: **un robo del disco o de una copia de seguridad, y las páginas falsas**. Qué no protege: **un programa malicioso que ya corre como la persona con la bóveda abierta**, y **el olvido de la maestra**.

---

## 5. Convivencia con el guardado de contraseñas de WebView2

Desde la 1.8.2 (2026-11-30, pedido del dueño: «elimina el del navegador de toda la vida, que solo esté disponible la bóveda») el único gestor es la bóveda de TECNO NAV. No hay ajuste para elegir otro.

1. **El guardado del motor está apagado siempre.** `tn-webview` crea cada vista con `SetIsPasswordAutosaveEnabled(false)` (Settings4, `apply_settings` en `crates/tn-webview/src/lib.rs`) y ya no hay código que lo encienda. El motor no ofrece guardar contraseñas nuevas.
2. **Lo que el motor guardó antes se sigue ofreciendo al rellenar.** Según la documentación de Microsoft de `IsPasswordAutosaveEnabled`, apagarlo no borra ni oculta lo ya guardado: lo sigue sugiriendo y rellenando (sin probar en el equipo). Así se pasa a la bóveda: abrir el sitio, dejar que el motor escriba y pulsar la llave de la barra, «Guardar esta contraseña…».
3. **Borrado del motor, solo a mano.** «Ajustes del gestor», sección «Contraseñas que guardó el navegador antes», borra el almacén del motor de cada perfil abierto con `ClearBrowsingData` y `COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE`, tras una confirmación. No se hace solo al actualizar: borraría contraseñas que la persona todavía no pasó a la bóveda. Mientras no lo haga, esas contraseñas quedan en disco protegidas solo con la cuenta de Windows.
4. `SetIsGeneralAutofillEnabled` (direcciones y tarjetas) es otro ajuste y no se toca.
5. **Archivos de versiones anteriores:** la clave `gestor_contrasenas` de `ajustes.json` (1.8.0 y 1.8.1) se ignora al leer y ya no se escribe.
6. **Por perfil:** el almacén de WebView2 es por carpeta de datos de persona (y por perfil interno de contexto); el borrado recorre una vista viva de cada perfil abierto.
7. **Con la función `boveda` apagada** (`--no-default-features`) no queda ningún gestor de contraseñas: ni bóveda ni guardado del motor.

Historia: hasta la 1.8.1 había un ajuste «Gestor de contraseñas» con tres valores: `navegador` (de fábrica), `tecnonav` y `ninguno`. Confundía: con el de fábrica, lo guardado iba al motor y no aparecía en la página de contraseñas. Además, elegir un valor cerraba el navegador (`docs/soluciones/ajuste-sin-casilla-aborta.md`).

### 5.1 Ofrecer guardar y sugerir cuentas (Etapa G12, 1.9.0)

Pedido del dueño (2026-11-30): «la idea es que sea como el motor anterior pero mejorado con más seguridad» y «que tome los oauth y demás como Proton». No confundir con la tarea G12 de la tabla de la sección 6 (Windows Hello), que sigue pendiente.

**Qué hace**

1. Al enviar un acceso en una página `https` (o `http` de la red local) ofrece guardar: «Guardar», «Ahora no» y «Nunca en este sitio». Si ya hay un elemento con ese usuario y otra contraseña, ofrece actualizarlo; si es la misma, no dice nada. Cubre accesos en dos pasos (usuario en una página, contraseña en la siguiente).
2. Al hacer clic en un campo de usuario, contraseña o código, muestra un panel nativo junto al campo con las cuentas de ese origen exacto (o el código de dos pasos). Un clic rellena, con las reglas de la sección 3.5. Lo escrito va al primer campo visible de ese tipo (usuario, contraseña o código) del origen exacto, que no siempre es el campo donde se hizo clic si la página tiene varios (G12-08).
3. Con la bóveda bloqueada, la clave maestra se pide en un diálogo nativo (resuelve G11-02 en este camino: no pasa por ninguna página). Después vuelve lo que la persona estaba haciendo.
4. «Usted entra con Google, Microsoft, Apple, Facebook o GitHub»: al volver de la página de autorización ofrece recordar con qué proveedor se entra a ese sitio. Guarda solo eso (sin contraseña): **ni tokens ni cookies**. Solo se ofrece al volver al sitio desde el que se salió, o al de `redirect_uri` si es del mismo sitio (la página elige ese dato: uno de otro sitio no cuenta, G12-03). Si la autorización va en una ventana emergente, se ofrece al volver ella o al cerrarse; que la pestaña del sitio cambie de dirección no dice nada.
5. Se apaga en «Ajustes del gestor»: ofrecer guardar y sugerir cuentas, por separado.

**Cómo lo detecta** (`tn-webview/src/watch.rs`)

- Un guion en un mundo aislado (`tn-vigilante`) del marco principal, solo en la pestaña a la vista, solo si la búsqueda encontró un campo de acceso y solo tras saber que hay bóveda con alguna de las dos opciones encendida (si nadie ha abierto la base, se pregunta antes de poner nada en la página). Al salir de la vista se quita. Sin `MutationObserver`, sin temporizadores en la página, sin red.
- Solo eventos de confianza (`isTrusted`) sobre campos visibles. Un `submit` de confianza no prueba nada, porque `form.requestSubmit()` llamado por la página también lo produce (G12-01): cada envío consume un gesto, un clic de confianza en algo con forma de botón o un Enter de confianza en un campo, del mismo formulario y de hace menos de 3 s. Los marcos internos no se vigilan.
- El panel sale solo si el puntero se apretó sobre el propio campo: el clic que le llega por su etiqueta no cuenta (G12-07).
- Ritmo en el anfitrión: 12 avisos por segundo y vista antes de analizarlos, y un segundo entre dos envíos. Lo demás se descarta.
- Habla con Rust por un enlace (`Runtime.addBinding`) limitado a ese mundo y con nombre al azar: la página no lo ve.
- **El origen no viene en el mensaje.** Se ata al contexto al instalar: marco principal según el navegador (`Page.getFrameTree`), `https` o `http` de la red local, sin error de certificado, y el guion solo se instala si el origen real del documento (`self.origin`) es ese, así que un documento apartado con `sandbox` queda fuera (G11B-01). Un contexto es de un solo documento; un aviso de otro contexto se descarta. Para abrir el panel de cuentas, además, la página debe seguir en el mismo documento.
- Topes: usuario y contraseña de 1024 bytes, mensaje de 16 KiB, claves exactas; un solo aviso de guardar a la vez. El `Debug` no muestra contenido.

**Aplicaciones de una sola página (1.10.0).** Un cambio de dirección sin carga (`#/Home`, `pushState`) o de título vuelve a buscar el campo de acceso, con un segundo entre búsquedas y 60 por documento como tope; sin sondeo: solo con los avisos `SourceChanged` y `DocumentTitleChanged` del motor. Un campo que fue de contraseña y que la página muestra como texto («ver contraseña») sigue contando como contraseña y no como usuario.

**Varias cuentas en un sitio (1.10.0).** El panel muestra el nombre guardado en la primera línea y el usuario en la segunda. Si dos quedan iguales se numeran («Cuenta 2»). Con un sitio sin cifrar, el título del panel lo dice.

**Dónde vive lo capturado.** En memoria, en `Zeroizing`, hasta que la persona responde: se borra con «Ahora no», a los dos minutos de capturado (los mismos dos minutos aunque la persona pulse «Guardar» y se quede en el diálogo de la clave, que se cierra solo), al cerrar la pestaña o al bloquear la bóveda. El usuario del primer paso vence a los cinco minutos. En disco solo cifrado y solo tras el clic en «Guardar». Límite conocido: las copias que hacen el motor de JavaScript y la entrega del aviso (COM) no se pueden borrar desde TECNO NAV.

**Contra diálogos que se hacen pasar por el nuestro (G12-02).** El de la clave maestra lleva una franja navy con la llave y «TECNO NAV» y sale pegado a la barra de direcciones; un aviso de página sale centrado y nunca la lleva. Todo aviso de página con un campo (`prompt` y usuario y contraseña del sitio) empieza con «Esto lo pide el sitio, no TECNO NAV. No escriba aquí su clave maestra.», antes de cualquier texto del sitio.

**Contra clics robados.** El aviso y el panel son ventanas nativas que no toman el foco e ignoran los clics de los primeros 500 ms. El panel solo se abre con un clic de la persona en el campo, nunca por foco puesto por la página. Con la bóveda bloqueada sale en cada clic y lleva a desbloquear; la clave o el PIN se piden en el diálogo propio, no en el panel.

**«Nunca en este sitio».** Se guardan etiquetas ciegas (HMAC del origen con una subclave de la bóveda), hasta 500, en `settings` (`boveda.nunca`). Con la bóveda cerrada no dicen qué sitios son; al rotar la clave interna la lista empieza de nuevo. Dicho con la bóveda bloqueada, vale hasta cerrar el navegador.

**Formato: etiqueta 7.** El contenido cifrado de un elemento suma una etiqueta opcional 7 (`proveedor`, 16 bytes como máximo, uno de cinco códigos fijos). Un elemento con proveedor puede no tener contraseña. No toca el esquema SQLite. Los elementos anteriores se leen igual y, sin proveedor, se escriben byte por byte como antes. **La 1.8.x rechaza los elementos que traigan la etiqueta 7** (los da por dañados, no los borra): volver a una versión anterior los deja ilegibles hasta actualizar de nuevo.

**Fuera de alcance.** Tarjetas e identidades, alias de correo (exigen servidor propio). Las passkeys quedaron fuera de la G12 y entraron en la G14 (5.2).

### 5.2 Passkeys (Etapa G14, 1.11.0)

**Qué hace.** Cuando un sitio pide una passkey, TECNO NAV ofrece la de la bóveda; cuando crea una, ofrece guardarla. La que el sitio espera en el campo de usuario sale en el panel de cuentas. Siempre se puede elegir «Usar Windows». Se apaga en «Ajustes del gestor» («Usar passkeys de la bóveda»). Sin bóveda creada no se pone nada en las páginas.

**Quién hace qué.** La bóveda solo guarda. Firmar, comprobar que el sitio puede usar esa passkey y armar la respuesta lo hace Chromium con su autenticador virtual (`WebAuthn` del protocolo de depuración): no hay criptografía de curvas propia ni dependencias nuevas.

1. `passkeys.js` se pone al crear cada documento principal y envuelve `navigator.credentials.get` y `create`. Corre en el mundo de la página: la página puede verlo, quitarlo o fingir sus mensajes. Lo más que consigue es que salga la pregunta nativa.
2. El origen sale del motor (`Source` del mensaje), nunca de lo que dice la página. Solo `https`, y el `rpId` debe ser el servidor o un dominio superior suyo (`rp_cubre`); el motor lo vuelve a comprobar, con la lista de sufijos públicos, al firmar.
3. Con un «sí» en la interfaz nativa, el hilo de la bóveda entrega esa passkey, la vista pone el autenticador con esa sola clave, le dice a la página que siga y, al terminar, al cambiar de documento, al llegar otro pedido o al bloquearse la bóveda, lo vacía y lo quita. También si la pestaña deja de verse o pasan 30 s sin que la página lo use. La clave va solo con el pedido que se aceptó: mismo documento, mismo sitio y mismo gesto (entrar o crear).
4. Para crear no sale ninguna clave: el motor necesita saber qué passkeys hay ya (lista de excluidas) y recibe solo sus identificadores con una clave de relleno, que no vale en ningún sitio. Firmar con lo aceptado para crear, o al revés, quita todo y corta el pedido. Al crear, el sitio recibe la passkey solo cuando ya quedó guardada. Si no se pudo guardar, el sitio recibe un error.

**Contra la insistencia.** Una pregunta a la vez por pestaña, solo en la pestaña a la vista y con su ventana al frente; un segundo de calma tras cada negativa; tras tres del mismo sitio en diez minutos, o seis en la pestaña, la página sigue sin la bóveda. Recargar no las borra. «Usar Windows», dejar vencer la pregunta y no terminar de abrir la bóveda cuentan como negativa; aceptar borra las de ese sitio. La vista atiende 8 pedidos a la vez, 10 por segundo y 60 mensajes por segundo; el resto sigue sin la bóveda.

**Contra la aceptación sin querer.** Las preguntas propias sin campos y el menú de varias passkeys ignoran clics y Enter los primeros 500 ms; el Enter que ya venía apretado no cuenta, y el botón hay que apretarlo y soltarlo sobre sí mismo. El menú dice el sitio.

**Importación de Proton.** El sitio de una passkey lo dice ella misma, no el acceso que la trae. El resumen dice de qué sitios son las que entraron y señala las que no van con ninguna dirección de su acceso: una exportación hecha con mala fe podría traer una passkey de otro sitio, de la cuenta del atacante.

**Bóveda bloqueada.** No se sabe qué passkeys hay (los sitios van cifrados), así que se ofrece abrirla. El pedido que espera en el campo no pregunta nunca.

**Formato: etiqueta 8.** El contenido cifrado de un elemento suma una etiqueta opcional 8 (`passkey`, 8192 bytes como máximo). No toca el esquema SQLite. **Las versiones anteriores rechazan los elementos que la traigan** (los dan por dañados, no los borran).

**Contador.** Las importadas y las que nacen con cero siempre dicen cero; las que el motor crea con contador usan la hora en segundos, que siempre crece, sin escribir en el disco tras cada uso.

**Exportar.** El CSV no lleva passkeys: no hay columna para ellas en el formato de Chrome y Brave.

**Riesgos aceptados.**

- Mientras el autenticador está puesto (un pedido aceptado, 30 s como máximo sin usar), un marco del mismo sitio dentro de esa pestaña podría usar esa passkey. El sitio ya la iba a recibir. Es una firma, salvo que dos marcos la pidan a la vez: el vaciado sale después del aviso del motor.
- La pregunta de crear muestra la cuenta que dice la página; la que se guarda es la que creó el motor, del mismo sitio.
- Las cadenas que se pasan al motor (COM y JSON del protocolo) no se pueden borrar de la memoria desde TECNO NAV. Las propias sí se borran.
- Dos passkeys del mismo sitio y cuenta conviven: se guardan las dos y se ofrece primero la más nueva.
- Una página que inunda el canal pierde sus propios pedidos a la bóveda; las demás pestañas no lo notan.
- El gancho se pone al terminar de cargar la primera página tras abrir TECNO NAV (hasta entonces no se sabe si hay bóveda): una passkey pedida antes de eso va a Windows.

### 5.3 PIN (Etapa G15, 1.11.0)

Pedido del dueño: no escribir la clave maestra en cada bloqueo. Con un PIN (6 a 64 caracteres, letras o cifras) la maestra se pide solo al abrir TECNO NAV, al cerrar la bóveda del todo, al cerrar la persona o tras 5 PIN equivocados; y **siempre** para exportar, cambiarla, la hoja de recuperación, poner el PIN y borrar la bóveda.

- En el disco queda una sola cosa (`settings`, `boveda.pin`): la clave del PIN sellada con la clave interna de la bóveda. Con una copia de la carpeta, el PIN no abre nada ni se puede probar.
- Al pausar (bloqueo por inactividad, por sesión de Windows o «Bloquear ahora») queda en memoria la clave interna envuelta con la clave del PIN (argon2id con los mismos parámetros de la maestra). Cinco fallos seguidos, cerrar la bóveda del todo o la persona, y quitar o cambiar el PIN la descartan. Al rotar la clave interna, el mismo PIN se sella con la nueva; si otra ventana cambió o quitó el PIN, lo de esta deja de valer.
- **Riesgo aceptado:** quien lea la memoria del proceso (o un archivo de hibernación) durante una pausa puede probar PIN a costo de argon2id. Un PIN corto de solo cifras cae; por eso el mínimo es 6 y la página aconseja letras y números y 8 o más. El atajo no vence mientras TECNO NAV siga abierto: es lo que pidió el dueño (la maestra, solo al abrir). Un vencimiento no borraría la memoria por sí solo, así que no protegería de esto; «Cerrar la bóveda del todo» sí la descarta (G14-07).

---

## 6. Plan por tareas

Reglas de todo el plan:

- **Modo de trabajo del proyecto:** lotes de hasta 3 agentes Sonnet, cada uno en su worktree, compilaciones en fila con `cargo-turno.ps1`, pruebas con ventana fuera de pantalla.
- **PUERTA Fase** para empezar (propuesta de Etapa 8, "Gestor de contraseñas", o continuación de la 7 si la sincronización se pospone); **PUERTA Dependencia** por cada crate nuevo (la versión exacta, licencia contra `deny.toml`, `cargo audit`, `cargo tree -d`); **PUERTA Esquema** antes de crear las tablas; **PUERTA Presupuesto** si algo mueve la línea base.
- Todo código del gestor pasa `scripts\check.ps1`; lo que toque motor, pestañas o interfaz pasa `scripts\presupuesto.ps1 -Rapido` (regla 13).
- Las funciones del puente y cada destino de red nuevo van a "Superficie expuesta" de `docs/seguridad.md` en el mismo cambio; cada temporizador nuevo, a "Despertadores".
- **Sin esta revisión no se usa con contraseñas reales:** la tarea G11 es obligatoria. Hasta que pase, el gestor se prueba solo con datos ficticios y está apagado en las versiones que se reparten.
- **Estado 2026-11-28:** G11 pasó. Primera pasada NO APTO (1 alta, 6 medias), corregida; segunda pasada independiente APTO (0 críticas, 0 altas) y sus seis medias corregidas salvo lo que depende del diálogo nativo de la clave maestra (G11-02). Informes en `docs/auditorias/2026-11-28-g11-boveda.md` y `docs/auditorias/2026-11-28-g11-segunda-pasada.md`. El gestor va encendido desde la 1.8.0; el gestor elegido de fábrica sigue siendo el del navegador (WebView2) hasta que la persona cree su bóveda y elija TECNO NAV en Ajustes.

| # | Tarea | Cómo se verifica | Días | Puertas |
|---|---|---|---|---|
| G0 | Aprobar este diseño; decidir hoja de recuperación (2.9), Windows Hello (2.8), largo mínimo de la maestra, cifrador (XChaCha o AES-GCM) | El dueño responde; se anota la decisión en `docs/decisiones.md` | 0,5 | **PUERTA Fase** |
| G1 | Crate `tn-vault` (`#![forbid(unsafe_code)]`): derivación argon2id, envoltura de VK, cifrado por elemento, tipos con `zeroize`, formato versionado, límites de parámetros al leer | Pruebas unitarias: ida y vuelta, bit alterado falla, AAD de otro id falla, parámetros fuera de rango rechazados, vectores de prueba del cifrador (los de la especificación del crate), nonce distinto cada vez, ningún `Debug` filtra secretos. `check.ps1` limpio | 3 | **PUERTA Dependencia** por: `chacha20poly1305` (y sus transitivos nuevos), `hkdf`, `hmac`+`sha2` (índice ciego), `zeroize` directo. `argon2` y `getrandom` ya aprobados |
| G2 | Tablas `vault_meta` y `vault_item` en `tn-store`, migración numerada, consultas con parámetros, ninguna columna en claro con datos personales | Pruebas de migración sobre una base existente y una vacía; ida y vuelta de un elemento; la base abierta con una herramienta SQLite no muestra nada legible | 1,5 | **PUERTA Esquema** |
| G3 | Servicio de bóveda en `tn-app`: crear, desbloquear (fuera del hilo de interfaz), bloquear, cambiar maestra, bloqueo por inactividad y por sesión de Windows | Pruebas con una bóveda ficticia en la carpeta de pruebas (`TECNONAV_DATOS`); medir tiempo de derivación en el equipo de 8 GB; el temporizador de un solo disparo en "Despertadores"; `presupuesto.ps1 -Rapido` sin regresión; reposo con la bóveda bloqueada igual que la línea base | 4 | — (nuevo temporizador anotado) |
| G4 | Página interna del gestor (listar, buscar, ver con la contraseña oculta, crear, editar, borrar, copiar con limpieza a los 30 s) y funciones del puente con `serde` estricto | Captura de la página en el escritorio aparte; pruebas del puente con mensajes de origen externo (rechazados); tabla "Superficie expuesta" actualizada | 3 | — |
| G5 | Generador de contraseñas (lógica pura en `tn-vault`) y medidor de fortaleza | Pruebas: sin sesgo de módulo (distribución en 100 000 muestras), respeta opciones, entropía calculada, ningún uso de azar que no sea el del sistema | 1 | — |
| G6 | TOTP (RFC 6238) sobre `hmac` y `sha1` o `sha2` | Vectores de prueba del RFC 6238 (SHA-1, SHA-256, SHA-512); analizador `otpauth://` con entradas hostiles | 1,5 | **PUERTA Dependencia** (`sha1`/`sha2` si no entran ya por `hmac`) |
| G7 | Importar y exportar CSV (Chrome, Brave, Edge): analizador tolerante a encabezados, topes de tamaño y filas, aviso de archivo en claro, borrado ofrecido, exportación con la maestra de nuevo | Archivos de prueba de cada navegador (sin contraseñas reales), CSV hostil (campos enormes, comillas rotas, fórmulas), sin duplicados al reimportar, fuzz corto del analizador | 2 | **PUERTA Dependencia** si se usa un crate de CSV (se recomienda analizador propio mínimo; Sin verificar si alguno cabe en `deny.toml`) |
| G8a | **Prototipo CDP** (mundo aislado y entrada de teclado por `CallDevToolsProtocolMethod`) contra una página local de prueba | Los cuatro puntos del cierre de la sección 3.5; informe con captura y salida; si falla, decisión del dueño sobre el plan B (copiar y pegar) antes de seguir | 3 | — (`unsafe` solo en `tn-webview`) |
| G8b | Rellenado: menú nativo, gesto, origen exacto, marco principal, solo `https`, campos visibles, TOTP por gesto, avisos de origen parecido | Páginas de prueba: origen exacto rellena; subdominio, otro puerto, `http`, iframe de otro origen, campo oculto y página que llama al puente: **no** rellenan ni responden; ningún guion permanente (comprobar que no queda registrado ninguno); presupuesto de rendimiento sin cambio | 3 | — |
| G8c | **Hecha (2026-11-28).** Gesto nativo: llave en la barra de dirección (solo con campo de contraseña, una consulta por carga), menú propio y atajo Alt+Shift+L, rellenar por origen exacto, código de dos pasos por gesto, "Guardar esta contraseña…" con aviso de reemplazo, textos de error en español. Todo tras la función `boveda` | Pruebas de la lógica del menú, del mapeo de errores, de crear o reemplazar y del servicio en memoria (`vault_gesture.rs`). Lo que solo se ve en pantalla (llave, menú, avisos) queda para probar con la función encendida | — | — |
| G9 | Guardar credencial nueva por botón nativo (v1); detección automática del envío (fase posterior, con su medición) | Guardado de una credencial en la página de prueba; el registro no contiene direcciones ni datos | 2 | **PUERTA Presupuesto** si el guion en página mueve la línea base |
| G10 | Convivencia con WebView2: ajuste de gestor, apagar el guardado del motor, migración guiada, `ClearBrowsingData` de contraseñas con confirmación; prueba de si la página de contraseñas del motor se abre | Con carpeta de pruebas: guardado del motor apagado al elegir `TECNO NAV`; el borrado vacía el almacén; volver a `Del navegador` lo reactiva | 1,5 | — |
| G11 | **Revisión de seguridad obligatoria**, en sesión nueva e independiente (modelo y contexto distintos del que escribió el código): criptografía, manejo de secretos y memoria, rellenado y puente, importador, registros, dependencias. Más `cargo audit`/`cargo deny` y fuzz del importador. Si es posible, revisión externa del núcleo criptográfico antes de la versión pública | Informe en `docs/auditorias/` con hallazgos y cierre de cada uno; ninguna alta o crítica abierta; `docs/seguridad.md` actualizado. **Sin este informe aprobado no se usa con contraseñas reales** | 5 (3 de revisión + 2 de correcciones) | — |
| G12 | Windows Hello / DPAPI opcional (apagado por omisión) con el texto de riesgos | Prueba en equipo con y sin Hello; el cambio de maestra borra la envoltura; no activo por omisión | 2 | — (`unsafe` en `tn-shell`, con `SAFETY`) |
| G13 | Cierre: manual y `docs/seguridad.md`, `docs/spec.md` y `CLAUDE.md` (sacar "Gestor de contraseñas propio" de No-objetivos), `presupuesto.ps1 -Completo`, `check.ps1` | Tablas actualizadas; mediciones completas pegadas | 1 | — |

**Total estimado: 30 días de trabajo** (G0 0,5 + G1 3 + G2 1,5 + G3 4 + G4 3 + G5 1 + G6 1,5 + G7 2 + G8a 3 + G8b 3 + G9 2 + G10 1,5 + G11 5 + G12 2 + G13 1 = 33,5; sin G12, que puede ir después, son 31,5). En lotes de 3 agentes: unas 4 a 6 semanas de calendario, porque G1 a G3 son secuenciales y la revisión G11 no se puede paralelizar. G8a conviene adelantarlo a la semana 1: si CDP no sirve, cambia el valor del producto y el dueño debe saberlo cuanto antes.

### Orden propuesto por lotes

1. Lote A: G0, luego G8a (prototipo) y G1 (núcleo) en paralelo, más G5 (generador, lógica pura). G2 espera la PUERTA Esquema.
2. Lote B: G2, G3 y G6.
3. Lote C: G4, G7 y G10.
4. Lote D: G8b y G9.
5. G11 (revisión) y correcciones. **Aquí se detiene el desarrollo hasta tener el informe.**
6. G12 y G13.

---

## 7. Decisiones que necesita del dueño

Respondidas el 2026-11-27 (ver `docs/decisiones.md` y la Etapa 8 de `docs/plan.md`): 1 sí, como Etapa 8; 2 sí, opcional; 3 segunda fase, apagado por omisión; 4 doce caracteres y 5 minutos; 7 XChaCha20-Poly1305. Siguen abiertas la 5 y la 6, que se deciden con el prototipo G8a.

1. ¿Se aprueba abrir el gestor propio (PUERTA Fase) y sacarlo de No-objetivos? ¿Como Etapa 8 o antes de la sincronización?
2. ¿Hoja de recuperación opcional, sí o no? (Sin ella: olvido de la maestra igual a pérdida total.)
3. ¿Windows Hello/DPAPI como desbloqueo cómodo? Recomendación: sí, pero en una segunda fase y apagado por omisión.
4. Largo mínimo de la clave maestra (propuesta: 12) y tiempo de bloqueo por omisión (propuesta: 5 minutos).
5. ¿Rellenado en iframes de mismo origen y `localhost`? Recomendación: no en la versión 1. (Siguen fuera. El `http` de la red local entró en la 1.10.0 por orden del dueño.)
6. ¿Guardado de contraseñas nuevas por botón (v1) o detección automática (fase posterior)? Recomendación: botón primero.
7. Cifrador: XChaCha20-Poly1305 (recomendado) o AES-256-GCM (paridad con Proton).

## 8. Qué quedó sin verificar (resumen)

- Que WebView2 acepte `Page.createIsolatedWorld`, `Runtime.evaluate` con `contextId`, `DOM.focus` e `Input.insertText` vía `CallDevToolsProtocolMethod` en el runtime Evergreen vigente (G8a lo comprueba).
- Que `chacha20poly1305 0.11.0` (y sus crates asociados) pase `cargo deny` y no duplique las versiones de `digest`/`crypto-common` del `Cargo.lock` (G1, PUERTA Dependencia).
- La combinación exacta de parámetros argon2id recomendada hoy por OWASP y el tiempo real en el equipo de 8 GB.
- Los detalles actuales de la derivación de claves de Proton (el blog es de 2023), su TOTP y sus passkeys; el mecanismo de rellenado de Proton Pass y de Bitwarden.
- Formato actual del CSV de exportación de Chrome, Brave y Edge, y si la página de contraseñas del motor se puede abrir en una pestaña de WebView2.
- Si apagar `IsPasswordAutosaveEnabled` también apaga el rellenado de lo ya guardado por el motor. La documentación de Microsoft dice que no (lo sigue sugiriendo); falta probarlo en el equipo.
- El efecto de `VirtualLock` y de los formatos de exclusión del portapapeles de Windows.
- Cómo se enlaza la VK a Windows Hello de forma que no sea saltable por un programa de la misma sesión.

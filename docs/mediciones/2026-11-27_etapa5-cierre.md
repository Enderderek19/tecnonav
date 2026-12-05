# Cierre de la Etapa 5 · Escudo fuerte · 2026-11-27

Mediciones y revisión de la tarea 5.5. Todas las pruebas corrieron con el navegador fuera de pantalla, sin quitar el foco, con el perfil de pruebas `D:\TECNONAV-BUILD\datos-prueba\escudo-fuerte` y build release.

## 1. Costo del filtro de red en la primera carga

5.3 dejó una falla abierta: con `TECNONAV_PERF=1`, la primera carga de eltiempo.com tenía un pico de 2541 µs por petición.

**Causa.** Las primeras peticiones que ve un motor recién cargado pagan de 1 a 2 ms cada una, mientras el motor arma las tablas que carga a pedido. Se midió con la prueba de laboratorio `medir_sitio_real` (en `tn-shield/src/engines/medicion.rs`), que pasa por el escudo las 541 peticiones reales de eltiempo.com en el mismo orden. Solo se usaron para medir y no quedan en el repositorio.

| Pasada | Total | Mediana | p99 | Pico |
|---|---:|---:|---:|---:|
| En frío | 12,8 ms | 5,5 µs | 330 µs | 1730 µs (la primera petición) |
| En frío con calentamiento | 5,4 ms | 4,7 µs | 69 µs | 265 µs |
| En caliente | 3,5 ms | 3,9 µs | 29 µs | 65 µs |

**Cambio.** `Engines::warm_up` pasa 16 peticiones típicas por el motor en el hilo de listas, antes de entregarlo al hilo de interfaz. Cuesta 7 ms en ese hilo. No agrega temporizador ni hilo.

**En el navegador** (`TECNONAV_PERF=1`, eltiempo.com):

| | Total por navegación | Pico por petición |
|---|---:|---:|
| Antes, primera carga | 13,7 ms | 2541 µs |
| Ahora, primera carga | 6,6 ms | 366 µs |
| Ahora, segunda carga | 4,7 ms | 210 µs |
| Etapa 2 (2.22, listas sin uBlock Origin) | 10,3 ms | — |

El criterio del plan pedía «nada por encima de 50 µs» y no se cumple en el pico. Lo que queda por encima son:

- Unas pocas reglas con expresión regular del motor `adblock`, que compila cada expresión la primera vez que la usa.
- El costo fijo de leer cada petición por COM, de 20 a 50 µs.

La mediana y el p99 en caliente sí quedan por debajo de 50 µs.

## 2. Bloqueos contra Brave

Se usaron los 15 sitios de `comparar-brave.ps1`, una pestaña y 20 s por sitio, contando bloqueos por el protocolo de depuración. En TECNO NAV un bloqueo es una respuesta 403 `Blocked`. En Brave es `net::ERR_BLOCKED_BY_CLIENT`.

- TECNO NAV: 176 bloqueos.
- Brave, con un perfil de prueba copiado de una medición anterior: 35 bloqueos. Esa corrida **no vale**:
  - Bloqueó 0 en eltiempo, Google, YouTube y Mercado Libre, señal de que sus listas no estaban cargadas en ese perfil.
  - Bajó 6,3 MB en eltiempo contra 2,1 MB de TECNO NAV.

**Sin verificar:** la comparación con Brave. Se puede hacer a mano con el Brave del dueño, cuyas listas ya están al día. Basta abrir eltiempo.com, elespectador.com y youtube.com en los dos navegadores y anotar el contador de Brave y el del escudo de TECNO NAV.

## 3. Revisión de seguridad

El revisor de seguridad del kit leyó los commits de la etapa (`f35f16b..HEAD`) en solo lectura. **No encontró hallazgos altos.**

| Severidad | Hallazgo | Estado |
|---|---|---|
| Media | El preprocesador `!#if` recurría sin límite: una lista con miles de `!` o `(` desbordaba la pila del hilo de listas y abortaba el navegador | Corregido: `MAX_EXPR` = 256 bytes; una expresión más larga vale falso. Prueba con 100 000 `!` y 100 000 `(` |
| Baja | El permiso de confianza dependía solo de `requiresTrust` en el texto de uBlock Origin | Corregido: todo `trusted-*` lo exige también por su nombre, al convertir y al leer la caché. Prueba `trusted_names_always_need_trust` |
| Baja | La caché de recursos y el motor guardado se pueden manipular localmente. La huella solo detecta daño | Deuda aceptada en `docs/seguridad.md`: el mismo actor podría reemplazar el ejecutable |
| Baja | La fila `inicio-pedir` de «Superficie expuesta» no listaba los campos nuevos | Corregido |

Quedó sin revisar por el corte de turnos del revisor:

- Las huellas del manifiesto.
- El escáner de `resources.rs`.
- `ubo-recursos.ps1` y `empaquetar.ps1`.
- Si las redirecciones de `raw.githubusercontent.com` se mantienen en HTTPS.

Tras las correcciones: YouTube, 10 videos, 0 con anuncio y 0 con `adPlacements`; `check.ps1` VERDE.

## 4. Pendiente del dueño

- `presupuesto.ps1 -Completo`, con Brave cerrado.
- `comparar-brave.ps1`.
- La comparación de bloqueos a mano descrita en la sección 2.

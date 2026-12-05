# Franja de la interfaz dibujada por procesador (2026-12-01)

Retoma R4 (`2026-11-24_r4.md`). R4 midió el destino por software sobre todo el cliente y lo descartó por la CPU del giro de carga: cada cuadro copiaba la superficie entera. Esta vez el destino es un `ID2D1DCRenderTarget` por procesador que se liga (`BindDC`) solo al rectángulo que se repinta: la franja entera en un cuadro completo, y cada zona por separado en los cuadros parciales (el giro de carga y la barra de carga). Debajo de la franja, el fondo que se ve mientras se crea la vista web lo pinta GDI.

Ejecutables release del mismo árbol, runtime WebView2 158.0.4370.45:

- **Hardware:** `a428d89`, con el destino por omisión.
- **Procesador:** el cambio de este informe.

## Memoria de `tecnonav.exe`

Escritorio aparte, página local, 15 s después de abrir. Tres corridas intercaladas.

| | Hardware | Procesador |
|---|---|---|
| Privada, MB | 66,0 · 66,8 · 66,8 | 33,6 · 33,4 · 31,7 |
| Conjunto de trabajo, MB | 95,8 · 95,5 · 96,6 | 67,4 · 67,2 · 66,5 |
| Hilos | 17 a 19 | 26 a 27 |

Los hilos de más son los del rasterizador de Windows (WARP). Esperan sin despertar: `tecnonav.exe` gasta 0 ms en reposo (presupuesto, escenario `reposo`).

## Giro de carga

La página apunta a un puerto local que acepta y nunca responde. Ventana fuera de pantalla de 1280x800. Se mide la CPU de `tecnonav.exe` de los 5 a los 25 s.

| ms en 20 s | Hardware | Procesador, ligado a la franja entera | Procesador, ligado por zonas |
|---|---|---|---|
| Corridas | 218, 219, 171, 281, 141, 248, 203, 265, 202 | 500, 563, 594 | 500, 296, 280, 280, 375, 390 |
| Mediana | 218 | 563 | 335 |
| Costo por cuadro (`TECNONAV_PERF`), µs | unos 430 | unos 2 100 | unos 1 600 |

Con la franja entera el giro superaba el tope de 400 ms (`docs/rendimiento.md`). Ligado por zonas queda debajo del tope.

Cada cuadro del giro repinta dos zonas: el arco de la pestaña y la barra de carga. Cada zona paga un costo fijo del rasterizador de unos 0,6 ms.

## Seis pestañas reales

Se usaron las mismas 6 pestañas del presupuesto, con 45 s de espera y 20 s de muestreo. Dos corridas intercaladas.

| | Hardware | Procesador |
|---|---|---|
| CPU del árbol en 20 s, ms | 1609 · 1641 | 1297 · 1406 |
| Privada del árbol, MB | 942,2 · 1013,3 | 952,9 · 981,9 |

Sin Direct3D en `tecnonav.exe`, el árbol no gasta más CPU. La memoria del árbol varía con lo que sirven los sitios.

## Presupuesto `-Rapido` con el cambio

VERDE. Resultados:

- **Arranque:** 189,6 MB privados. Antes eran 216,2 MB (`d7e0f42`).
- **6 pestañas:** 961,5 MB y CPU 0,56. Es la mediana de 3 corridas: la primera se pasó en CPU.
- **Reposo:** 885,7 MB y CPU 0,355. Antes eran 933,5 MB y 0,475.
- **`tecnonav.exe` en reposo:** 0 ms.

## Lo que se ve

Se tomaron capturas en la pantalla real, en claro y en oscuro, de la franja, el menú, el escudo, las descargas, las sugerencias y el clic derecho. Se ven iguales que con la tarjeta gráfica.

La cortina del cambio de tema sigue por la tarjeta gráfica. Corre completa (46 cuadros en 771 ms) y deja 5,7 MB en `tecnonav.exe`.

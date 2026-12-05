# Ahorro por bloqueo del escudo · 2026-11-27

Para la tarea 5.4: de aquí salen `BYTES_PER_BLOCK` y `MS_PER_BLOCK` (`crates/tn-app/src/shield.rs`), con los que la nueva pestaña estima los datos y el tiempo ahorrados.

## Método

- Build release de la rama `feat-ventana-por-perfil`, con las listas de uBlock Origin (5.1) y los scriptlets (5.3).
- Perfil de pruebas `D:\TECNONAV-BUILD\datos-prueba\escudo-fuerte`. Ventana fuera de pantalla, sin quitar el foco, con el audio del motor apagado.
- Los mismos 15 sitios en la misma pestaña, uno tras otro. Cada sitio tiene una ventana fija de 25 s y pasa por `about:blank` antes del siguiente. La caché de red está apagada.
- El protocolo de depuración se adjunta a la página y a todos sus marcos, también a los de otro sitio, y suma `encodedDataLength` de cada petición que termina dentro de la ventana.
- Un bloqueo es una respuesta 403 `Blocked`, la que pone el escudo.
- El fin de carga es `Page.loadEventFired` del marco principal. En pausa se toma con tope de 15 s.
- Primera corrida: escudo activo. Segunda corrida: los 15 sitios en pausa (`sitios_en_pausa`).
- Guiones (fuera del repositorio): `ahorro.mjs` y `ahorro.ps1` en el directorio temporal de la sesión.

## Resultado

| Sitio | Bloqueos (activo) | Bytes de más en pausa | Carga de más en pausa |
|---|---:|---:|---:|
| www.eltiempo.com | 23 | 3 991 KB | 2 215 ms |
| www.elespectador.com | 24 | −365 KB | 2 373 ms |
| www.semana.com | 9 | 7 008 KB | −1 496 ms |
| www.infobae.com | 18 | 7 443 KB | 4 136 ms |
| www.marca.com | 9 | 1 580 KB | 556 ms |
| as.com | 3 | −15 KB | −64 ms |
| cnnespanol.cnn.com | 7 | 1 250 KB | 32 ms |
| www.bbc.com | 13 | 535 KB | 300 ms |
| www.xataka.com | 25 | 2 305 KB | 8 172 ms |
| www.elcolombiano.com | 12 | 6 380 KB | 983 ms |
| www.pulzo.com | 41 | 534 KB | 2 329 ms |
| www.eluniversal.com.co | 11 | 4 317 KB | 13 423 ms |
| es.wikipedia.org | 0 | −215 KB | 287 ms |
| www.youtube.com | 16 | −1 075 KB | −179 ms |
| www.mercadolibre.com.co | 19 | 803 KB | −836 ms |
| **Total** | **230** | **34,5 MB** | **32,2 s** |

- Peticiones: 1 962 con el escudo activo y 5 213 en pausa. Cada guion de anuncios que se bloquea evita también lo que ese guion habría cargado, por eso el promedio por bloqueo es alto.
- **Bytes por bloqueo: 153 515** (unos 150 KB).
- **Tiempo por bloqueo: 140 ms.**

## Lectura

- La cifra es un promedio de una sola corrida por modo. Los anuncios cambian de una carga a otra, y por eso hay sitios con diferencia negativa (elespectador, YouTube, as.com). La pantalla la muestra como «estimado».
- La mediana por sitio da unos 132 KB por bloqueo, cerca del total. Se usa el total de los 15 sitios, como decía el plan.
- Volver a medir si cambian mucho las listas o si la cifra se aleja de lo que se ve en el uso interno.

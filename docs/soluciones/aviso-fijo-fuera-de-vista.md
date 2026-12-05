# Los avisos de las páginas internas quedan fuera de la vista en páginas largas

## Síntoma

En Ajustes › Desarrollo, al agregar un sitio que no es de la red («http://example.com»), el campo recuperaba lo escrito pero no aparecía ningún aviso de error. El aviso existía: `#mensaje` tenía el texto, la clase `is-error`, `display: block` y `position: fixed`, pero `getBoundingClientRect()` lo ponía en y = 1414 con una ventana de 662 px de alto. Hallado el 2026-12-02 en la 1.12.2.

## Causa

`main.work` lleva la clase `rise`, una animación de entrada con `transform: translateY(...)` y `animation-fill-mode: both`. Con `both`, al terminar la animación el elemento conserva el último fotograma, `transform: translateY(0)`. Un `transform` distinto de `none`, aunque no mueva nada, convierte al elemento en el bloque contenedor de sus descendientes con `position: fixed`. El aviso (`.toast`, `bottom: 24px`) quedaba fijo al final de `main`, no de la ventana: en páginas cortas se veía; en páginas largas, como Ajustes con la pestaña Desarrollo, quedaba abajo, fuera de la vista.

## Solución

`crates/tn-pages/assets/estilo.css`:

```css
.work.rise { animation-duration: .24s; animation-fill-mode: backwards; }
```

`backwards` aplica el primer fotograma mientras espera la animación y no deja nada al terminar, así que `main` vuelve a `transform: none` y el aviso se ancla a la ventana.

## Cómo detectarlo antes

- Un elemento `position: fixed` dentro de algo animado con `transform` y `fill-mode: both` o `forwards` no es fijo a la ventana. Antes de poner un aviso fijo dentro de un contenedor animado, revisar el `animation-fill-mode` del contenedor.
- En una prueba con pantalla, provocar un error en la página más larga (Ajustes con todas las secciones) y comprobar que el aviso se ve sin desplazarse.

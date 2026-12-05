# Captura de un menú emergente fuera de pantalla sale negra

## Síntoma

Al revisar el menú propio (`tn-shell/src/menu.rs`) abriéndolo fuera de la pantalla y copiándolo con `PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)`, todas las imágenes salen negras, aunque el pintado corre sin error (`EndDraw` devuelve `Ok`).

## Causa

Las ventanas del menú son `WS_POPUP` con `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST` dibujadas con un `ID2D1HwndRenderTarget`. Fuera de todo monitor, `PrintWindow` no recibe su contenido (la ventana principal sí se captura así con `scripts\capturar-ventana.ps1`). Además, el menú se ubica dentro de la zona de trabajo del monitor más cercano, así que no se puede dejar fuera de pantalla sin trucos.

## Solución

Revisar el dibujo sin ventanas: `LevelRenderer::with_target` acepta cualquier `ID2D1RenderTarget`, y la prueba a mano `menu::tests::captura_del_dibujo` dibuja cada menú de muestra sobre un mapa de bits WIC (`CreateWicBitmapRenderTarget`) y lo guarda como BMP:

```powershell
$env:TECNONAV_CAPTURAS = 'D:\TECNONAV-BUILD\datos-prueba\menu'
cargo test -p tn-shell menu::tests::captura -- --ignored
```

No abre ventanas ni quita el foco. El comportamiento (ratón, teclado, submenús) se prueba a mano.

## Cómo detectarlo antes

Si una captura de una ventana emergente sale negra y el dibujo no da error, no es el dibujo: dibujar sobre un mapa de bits con el mismo código.

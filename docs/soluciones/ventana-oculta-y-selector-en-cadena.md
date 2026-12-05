# Ventana con pestañas oculta y selector de perfil en cadena

## Síntoma

El dueño: «se me cerraron todas las páginas anteriores y no puedo regresar». TECNO NAV seguía corriendo (proceso del perfil principal vivo, sesión de 6 KB), pero su ventana no se veía: `IsWindowVisible` falso, sin minimizar ni en otro escritorio virtual (`DWMWA_CLOAKED` 0), con 5 vistas web adentro. Su registro mostraba varias veces `otra instancia sin direcciones: se pregunta el perfil` y, en la ventana del perfil 2, otra vez la misma pregunta justo después de elegir ese perfil en la principal.

## Causa

1. **Selector en cadena (confirmado).** Elegir un perfil en la página de perfiles lanza `tecnonav.exe --contexto=N` sin direcciones. Si la ventana de ese perfil ya está abierta, la nueva instancia le entregaba una lista vacía, que esa ventana entiende como «se abrió TECNO NAV otra vez» y vuelve a preguntar el perfil. Elegir el otro perfil ahí repetía la vuelta.
2. **Ventana oculta (sin aislar).** No se reproduce en el escritorio aparte (sin barra de tareas) con la misma secuencia del registro del dueño. TECNO NAV no oculta su ventana principal en ningún camino del código.

## Solución (1.15.4)

- `tn-shell/src/handoff.rs`: mensaje `WM_COPYDATA` «solo al frente» (marca `TNIF`, cuerpo vacío) y `ShellEvent::FrontRequested`. `main.rs` lo usa cuando la ventana del perfil pedido ya existe y no hay direcciones.
- `tn-shell/src/window.rs` (`reveal_if_hidden`) y `App::reveal_hidden_windows`: al recibir otra instancia, toda ventana del perfil oculta sin cerrarse se muestra y se anota `la ventana estaba oculta sin cerrarse: se muestra de nuevo`.
- `ventanas_flow.rs`: las ventanas cerradas habiendo otras se recuerdan (10) y Ctrl+Shift+T las reabre en orden común con las pestañas (`tn_tabs::next_close_seq`).

## Cómo detectarlo antes

- Prueba en el escritorio aparte: dos perfiles, abrir sin direcciones, elegir el perfil 2 dos veces; con la corrección no aparece «Perfiles - Trabajo».
- Si el registro del dueño muestra `la ventana estaba oculta sin cerrarse`, mirar qué pasó justo antes: ahí está la causa del ocultamiento.
- Para recuperar a mano una ventana oculta: `ShowWindow(hwnd, SW_SHOW)` sobre la `TecnoNavVentana` invisible del proceso.

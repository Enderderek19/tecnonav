# DrawTextW con un texto vacío tumba el navegador

## Síntoma

El navegador se cierra sin aviso al abrir la barra de búsqueda propia (Ctrl+F o menú ···) o cuando una página llama `alert('')`. El registro termina sin `cierre normal` y el visor de eventos de Windows muestra:

```
Nombre del módulo con errores: user32.dll
Código de excepción: 0xc0000005
```

El desplazamiento cae justo después de `DrawTextW` en las exportaciones de `user32.dll`.

## Causa

`gdi::text` (y su copia `dialog::text`, y `dialog::paragraph`) arma un `Vec<u16>` con el texto y llama `DrawTextW(hdc, &mut wide, ...)`. El crate `windows` pasa el puntero y el largo del slice. Con un texto vacío el `Vec` no reserva memoria y su puntero es colgante (por ejemplo `0x2`). Con `DT_END_ELLIPSIS`, Windows lee ese puntero aunque el largo sea 0, y la lectura falla.

Dos casos lo disparaban:

- El contador de la barra de búsqueda arranca vacío, así que el primer `WM_PAINT` de la barra se caía. En pruebas lentas a veces se caía después, al escribir la primera letra.
- Un aviso de página con mensaje vacío (`alert('')`) llega a `dialog::paragraph`. Cualquier página podía cerrar el navegador.

## Solución

Las tres funciones devuelven sin dibujar si el texto está vacío (`crates/tn-shell/src/gdi.rs`, `crates/tn-shell/src/dialog.rs`):

```rust
if s.is_empty() {
    return;
}
```

## Cómo detectarlo antes

- Nunca pasar un slice vacío a una API de Win32 que recibe puntero y largo; salir antes.
- Toda superficie nueva que pinta con GDI se prueba con sus textos vacíos: contador sin resultado, título sin nombre, aviso sin mensaje.
- Si el navegador se cierra solo, buscar primero en el visor de eventos (`Get-WinEvent -FilterHashtable @{LogName='Application'; StartTime=...}` filtrando `tecnonav`). Un registro que termina sin `cierre normal` indica una caída nativa, no un pánico de Rust.
- Prueba de humo en un escritorio aparte (`D:\TECNONAV-BUILD\auditoria-fable\escritorio.ps1`): una página con `alert('')` y la barra de búsqueda abierta con una letra escrita.

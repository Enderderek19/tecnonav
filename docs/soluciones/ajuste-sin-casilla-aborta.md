# Un ajuste nuevo sin casilla en `LAST_WRITTEN` cierra el navegador

## Síntoma

En la 1.8.0 y la 1.8.1, elegir un valor en «Gestor de contraseñas» (página de contraseñas, «Ajustes del gestor») cerraba TECNO NAV sin aviso, y la elección no quedaba guardada en `ajustes.json`. Hallado leyendo el código el 2026-11-30, al quitar ese ajuste; no se reprodujo en pantalla.

## Causa

`settings::save_in_background` guarda cada cambio en un hilo de un disparo y recuerda el último número escrito de cada clase de cambio en `LAST_WRITTEN`, un arreglo de largo fijo indexado con `Change::kind()`:

```rust
static LAST_WRITTEN: Mutex<[u64; 5]> = Mutex::new([0; 5]);
// ...
if seq < last[kind] {
```

La 1.8.0 sumó `Change::PasswordManager` con `kind() == 5`, pero el arreglo seguía con 5 casillas (0 a 4). `last[5]` se sale del arreglo y entra en pánico. El perfil de entrega tiene `panic = "abort"` (`Cargo.toml`), así que el pánico de ese hilo cierra todo el proceso. Las pruebas no lo vieron porque llamaban a `Change::write` directo, sin pasar por `save_in_background`.

## Solución

El largo del arreglo es una constante con nombre, `CHANGE_KINDS`, y una prueba recorre todas las clases de cambio (`crates/tn-app/src/settings.rs`):

```rust
const CHANGE_KINDS: usize = 5;
static LAST_WRITTEN: Mutex<[u64; CHANGE_KINDS]> = Mutex::new([0; CHANGE_KINDS]);

#[test]
fn each_change_kind_has_its_slot() {
    // ... cada `kind()` es menor que CHANGE_KINDS, sin repetirse, y están todas
}
```

En la 1.8.2 el ajuste «Gestor de contraseñas» se quitó (el único gestor es la bóveda), así que la clase 5 ya no existe.

## Cómo detectarlo antes

- Al sumar una variante a `Change`, agregarla también a la lista de `each_change_kind_has_its_slot` y subir `CHANGE_KINDS`. La prueba falla si la lista y la constante no cuadran.
- Probar todo guardado de ajustes nuevo por `save_in_background`, no solo por `Change::write`.
- Un índice con un valor que viene de otra parte del código sobre un arreglo de largo fijo, en un hilo, con `panic = "abort"`: preferir `get_mut` o una constante compartida.

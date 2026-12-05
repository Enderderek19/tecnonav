//! Guardado de `personas.json` sin esperar al disco en el hilo de interfaz.
//!
//! El hilo de interfaz cambia su copia del registro y entrega una foto a un hilo de un disparo
//! que la escribe. Si dos guardados se cruzan, el más viejo no pisa al más nuevo.

use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use tn_profiles::Registry;

/// Número de orden de cada guardado pedido.
static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
/// Serializa las escrituras y recuerda el último número escrito.
static GATE: Mutex<u64> = Mutex::new(0);

/// Escribe `snapshot` en el hilo que llama, con el mismo orden que [`save_in_background`]. Para
/// quien va a lanzar otra ventana que leerá el archivo. Devuelve si quedó escrito.
pub fn save_ordered(snapshot: &Registry) -> bool {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut last = GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if seq < *last {
        return true;
    }
    match snapshot.save() {
        Ok(()) => {
            *last = seq;
            true
        }
        Err(err) => {
            log::warn!("no se pudo guardar el archivo de personas: {err}");
            false
        }
    }
}

/// Escribe `snapshot` en un hilo de un disparo. Un fallo queda en el registro (sin nombres).
pub fn save_in_background(snapshot: Registry) {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let spawned = std::thread::Builder::new()
        .name("guardar-personas".into())
        .spawn(move || {
            let mut last = GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if seq < *last {
                return;
            }
            match snapshot.save() {
                Ok(()) => *last = seq,
                Err(err) => log::warn!("no se pudo guardar el archivo de personas: {err}"),
            }
        });
    if let Err(err) = spawned {
        log::warn!("no se pudo crear el hilo de guardado de personas: {err}");
    }
}

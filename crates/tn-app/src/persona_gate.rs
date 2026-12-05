//! Selector de persona al arrancar (spec §8, pantalla 2; §9, flujo 6).
//!
//! Sale solo si hay más de una persona o alguna tiene clave. Corre antes de crear el entorno
//! de WebView2: cada persona tiene su propia carpeta de datos, así que no se abre ninguna hasta
//! saber cuál. La clave se verifica con argon2id en un hilo de un disparo (decenas de
//! milisegundos): el hilo de interfaz no espera.

use std::{
    sync::mpsc::{self, Receiver},
    time::Duration,
};

use tn_profiles::{PersonaId, Registry, Unlock};
use tn_shell::{PersonaCard, Secret, ShellEvent, Waker, Window};

use crate::{app::parse_color, registry_file, store_worker::now_ms};

/// Color de la tarjeta si el de la persona no se entiende: teal de la marca.
const FALLBACK_COLOR: u32 = 0x59C7CF;

/// ¿Hace falta preguntar quién navega?
pub fn needed(registry: &Registry) -> bool {
    let personas = registry.personas();
    personas.len() > 1 || personas.iter().any(|p| p.has_password())
}

/// Resultado de un intento de abrir una persona con clave.
struct Attempt {
    id: PersonaId,
    /// Copia del registro con el intento anotado (fallos y espera).
    registry: Registry,
    outcome: Result<Unlock, String>,
}

/// Lo que el selector le pide a quien lo usa.
pub enum GateStep {
    /// Nada que hacer todavía.
    Wait,
    /// La persona quedó elegida (y abierta, si tenía clave): se arranca con ella. `handoff`
    /// son las direcciones que entregó otra instancia mientras el selector estaba abierto.
    Open {
        registry: Registry,
        id: PersonaId,
        handoff: Vec<String>,
    },
}

pub struct Gate {
    registry: Registry,
    /// Personas en el orden de las tarjetas.
    order: Vec<PersonaId>,
    pending: Option<Receiver<Attempt>>,
    waker: Waker,
    handoff: Vec<String>,
}

impl Gate {
    /// Muestra el selector en `window`.
    pub fn show(window: &Window, registry: Registry) -> Self {
        let cards = registry
            .personas()
            .iter()
            .map(|p| PersonaCard {
                name: p.name.clone(),
                color: parse_color(&p.color).unwrap_or(FALLBACK_COLOR),
                avatar: tn_shell::avatar_seed(p.id.as_str()),
                locked: p.has_password(),
            })
            .collect();
        let order = registry.personas().iter().map(|p| p.id.clone()).collect();
        log::info!(
            "selector de persona: {} personas",
            registry.personas().len()
        );
        window.show_persona_gate(cards);
        Self {
            registry,
            order,
            pending: None,
            waker: window.waker(),
            handoff: Vec::new(),
        }
    }

    /// Atiende un evento de la ventana mientras el selector está a la vista.
    pub fn on_event(&mut self, window: &Window, event: ShellEvent) -> GateStep {
        match event {
            ShellEvent::PersonaChosen { index, password } => self.choose(window, index, password),
            ShellEvent::Wake => self.poll(window),
            // Otra instancia pidió abrir direcciones: se abren cuando haya persona.
            ShellEvent::OpenRequested(texts) => {
                self.handoff.extend(texts.into_iter().take(MAX_HANDOFF));
                self.handoff.truncate(MAX_HANDOFF);
                GateStep::Wait
            }
            _ => GateStep::Wait,
        }
    }

    fn choose(&mut self, window: &Window, index: usize, password: Option<Secret>) -> GateStep {
        if self.pending.is_some() {
            return GateStep::Wait;
        }
        let Some(id) = self.order.get(index).cloned() else {
            return GateStep::Wait;
        };
        let Some(persona) = self.registry.persona(&id) else {
            return GateStep::Wait;
        };
        if !persona.has_password() {
            return self.open(id);
        }
        let Some(password) = password else {
            return GateStep::Wait;
        };
        let wait = self.registry.unlock_wait(&id, now_ms());
        if !wait.is_zero() {
            window.set_persona_gate_message(Some(&too_soon(wait)));
            return GateStep::Wait;
        }
        window.set_persona_gate_busy(true);
        let (tx, rx) = mpsc::channel();
        let mut registry = self.registry.clone();
        let waker = self.waker;
        let spawned = std::thread::Builder::new()
            .name("abrir-persona".into())
            .spawn(move || {
                let outcome = registry
                    .try_unlock(&id, password.expose(), now_ms())
                    .map_err(|err| err.to_string());
                drop(password);
                let _ = tx.send(Attempt {
                    id,
                    registry,
                    outcome,
                });
                waker.wake();
            });
        match spawned {
            Ok(_) => self.pending = Some(rx),
            Err(err) => {
                log::warn!("no se pudo crear el hilo para verificar la clave: {err}");
                window.set_persona_gate_busy(false);
                window.set_persona_gate_message(Some(
                    "No se pudo verificar la clave. Intente de nuevo.",
                ));
            }
        }
        GateStep::Wait
    }

    fn poll(&mut self, window: &Window) -> GateStep {
        let Some(rx) = &self.pending else {
            return GateStep::Wait;
        };
        let Ok(attempt) = rx.try_recv() else {
            return GateStep::Wait;
        };
        self.pending = None;
        window.set_persona_gate_busy(false);
        // Fallos y esperas quedan anotados aunque se cierre el navegador.
        self.registry = attempt.registry;
        match attempt.outcome {
            Ok(Unlock::Granted) => {
                log::info!("persona abierta con su clave");
                registry_file::save_in_background(self.registry.clone());
                self.open(attempt.id)
            }
            Ok(Unlock::Denied { wait }) => {
                log::info!("clave incorrecta al abrir una persona");
                registry_file::save_in_background(self.registry.clone());
                let message = if wait.is_zero() {
                    "Clave incorrecta. Intente de nuevo.".to_owned()
                } else {
                    format!(
                        "Clave incorrecta. Podrá intentar de nuevo en {}.",
                        seconds_text(wait)
                    )
                };
                window.set_persona_gate_message(Some(&message));
                GateStep::Wait
            }
            Ok(Unlock::TooSoon { wait }) => {
                window.set_persona_gate_message(Some(&too_soon(wait)));
                GateStep::Wait
            }
            Err(err) => {
                log::warn!("no se pudo verificar la clave: {err}");
                window.set_persona_gate_message(Some(
                    "No se pudo verificar la clave. Intente de nuevo.",
                ));
                GateStep::Wait
            }
        }
    }

    fn open(&mut self, id: PersonaId) -> GateStep {
        GateStep::Open {
            registry: self.registry.clone(),
            id,
            handoff: std::mem::take(&mut self.handoff),
        }
    }
}

/// Direcciones de otra instancia que se guardan mientras el selector está abierto.
const MAX_HANDOFF: usize = 20;

fn too_soon(wait: Duration) -> String {
    format!(
        "Demasiados intentos. Espere {} antes de intentar de nuevo.",
        seconds_text(wait)
    )
}

/// `1 segundo`, `30 segundos`, `2 minutos`: redondeado hacia arriba.
fn seconds_text(wait: Duration) -> String {
    let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    if secs >= 120 {
        format!("{} minutos", secs.div_ceil(60))
    } else if secs == 1 {
        "1 segundo".to_owned()
    } else {
        format!("{secs} segundos")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_read_well() {
        assert_eq!(seconds_text(Duration::from_millis(400)), "1 segundo");
        assert_eq!(seconds_text(Duration::from_secs(1)), "1 segundo");
        assert_eq!(seconds_text(Duration::from_millis(2_100)), "3 segundos");
        assert_eq!(seconds_text(Duration::from_secs(119)), "119 segundos");
        assert_eq!(seconds_text(Duration::from_secs(121)), "3 minutos");
    }

    #[test]
    fn gate_only_when_needed() {
        let dir = std::env::temp_dir().join(format!("tn-app-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = tn_profiles::DataRoot::at(&dir);
        let mut registry = Registry::load(&root, 0);
        assert!(!needed(&registry), "una persona sin clave entra directo");
        let id = registry.personas()[0].id.clone();
        let hash = tn_profiles::hash_password("clave-de-prueba").unwrap();
        registry.set_password_hash(&id, Some(hash)).unwrap();
        assert!(needed(&registry), "con clave se pregunta");
        registry.set_password_hash(&id, None).unwrap();
        registry.add_persona("Otra", 1).unwrap();
        assert!(needed(&registry), "con dos personas se pregunta");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

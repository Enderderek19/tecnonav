//! Seguimiento del estado de carga del marco principal por `NavigationId`.
//!
//! `NavigationStarting` y `NavigationCompleted` comparten el identificador de la navegación.
//! Un booleano suelto se desincroniza cuando una navegación nunca termina (descarga, esquema
//! externo, respuesta sin contenido) o cuando termina una vieja después de empezar otra nueva.
//! Aquí solo cuenta la última navegación empezada. Sin temporizadores: todo avanza con los
//! eventos del motor.
//!
//! Red de seguridad: si el motor nunca avisa el fin (visto con Gmail el 2026-11-27, causa sin
//! aislar), la vista pregunta `document.readyState` cuando ya pasó un rato y llega otro evento
//! de la página (título, historial, dirección) o la persona activa la pestaña. Ver
//! [`LoadTracker::stale`].

use std::time::{Duration, Instant};

/// Con documento confirmado, a partir de cuándo se pregunta si de verdad sigue cargando.
const STALE_COMMITTED: Duration = Duration::from_secs(5);
/// Sin documento todavía (el servidor no ha respondido): se espera más, porque mientras tanto
/// `readyState` habla del documento anterior y un servidor lento no es una carga perdida.
const STALE_UNCOMMITTED: Duration = Duration::from_secs(30);

/// Última navegación empezada que aún no terminó.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Open {
    id: u64,
    /// Ya llegó `ContentLoading`: el motor confirmó un documento para esta navegación.
    committed: bool,
    /// Cuándo empezó (o se redirigió por última vez).
    since: Instant,
    /// Hay una pregunta de `readyState` en camino para esta navegación.
    asking: bool,
    /// Ya se anotó en el registro que sigue sin terminar (una vez por navegación).
    reported: bool,
    /// Ya se revisó si un service worker trabado retiene la carga (una vez por navegación).
    worker_checked: bool,
}

/// Navegación que se dio por terminada sin `NavigationCompleted` (para el registro).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Settled {
    pub(crate) committed: bool,
    pub(crate) secs: u64,
}

#[derive(Debug, Default)]
pub(crate) struct LoadTracker {
    latest: Option<Open>,
}

impl LoadTracker {
    /// La pestaña está cargando mientras la última navegación empezada no haya terminado.
    #[cfg(test)]
    pub(crate) fn is_loading(&self) -> bool {
        self.latest.is_some()
    }

    /// `NavigationStarting`. Una redirección repite el mismo id y reinicia el estado.
    /// Devuelve `Some(nuevo)` solo si el booleano de carga cambió.
    pub(crate) fn start(&mut self, id: u64) -> Option<bool> {
        self.start_at(id, Instant::now())
    }

    fn start_at(&mut self, id: u64, now: Instant) -> Option<bool> {
        let was = self.latest.is_some();
        self.latest = Some(Open {
            id,
            committed: false,
            since: now,
            asking: false,
            reported: false,
            worker_checked: false,
        });
        (!was).then_some(true)
    }

    /// ¿Conviene preguntar a la página si sigue cargando? Devuelve el id de la navegación
    /// abierta si lleva más del umbral y no hay ya una pregunta en camino, y la marca como
    /// preguntada. La respuesta se entrega con [`LoadTracker::answer`].
    pub(crate) fn stale(&mut self, now: Instant) -> Option<u64> {
        let open = self.latest.as_mut()?;
        let limit = if open.committed {
            STALE_COMMITTED
        } else {
            STALE_UNCOMMITTED
        };
        if open.asking || now.saturating_duration_since(open.since) < limit {
            return None;
        }
        open.asking = true;
        Some(open.id)
    }

    /// Respuesta a [`LoadTracker::stale`]: `complete` dice si el documento ya terminó. Solo
    /// apaga la carga si la navegación preguntada sigue siendo la última.
    pub(crate) fn answer(&mut self, id: u64, complete: bool, now: Instant) -> Option<Settled> {
        let open = self.latest.as_mut().filter(|open| open.id == id)?;
        open.asking = false;
        if !complete {
            return None;
        }
        let settled = Settled {
            committed: open.committed,
            secs: now.saturating_duration_since(open.since).as_secs(),
        };
        self.latest = None;
        Some(settled)
    }

    /// `ContentLoading`: la navegación `id` ya tiene documento (no la afecta una descarga).
    pub(crate) fn commit(&mut self, id: u64) {
        if let Some(open) = self.latest.as_mut().filter(|open| open.id == id) {
            open.committed = true;
        }
    }

    /// La página respondió que sigue cargando. Devuelve los datos para el registro la primera
    /// vez que pasa en esta navegación con más de 30 s; después, nada (para no llenar el
    /// registro con cada evento de título).
    pub(crate) fn still_loading(&mut self, id: u64, now: Instant) -> Option<Settled> {
        let open = self.latest.as_mut().filter(|open| open.id == id)?;
        let secs = now.saturating_duration_since(open.since).as_secs();
        if open.reported || secs < STALE_UNCOMMITTED.as_secs() {
            return None;
        }
        open.reported = true;
        Some(Settled {
            committed: open.committed,
            secs,
        })
    }

    /// La página respondió que sigue cargando: ¿toca revisar si la retiene un service worker
    /// trabado? Sí, una vez por navegación, con documento confirmado y pasado el umbral. Ver
    /// [`crate::worker`].
    pub(crate) fn worker_check(&mut self, id: u64, now: Instant) -> bool {
        let Some(open) = self.latest.as_mut().filter(|open| open.id == id) else {
            return false;
        };
        if open.worker_checked
            || !open.committed
            || now.saturating_duration_since(open.since) < STALE_COMMITTED
        {
            return false;
        }
        open.worker_checked = true;
        true
    }

    /// `NavigationCompleted`. Solo la última navegación apaga la carga; una vieja se ignora.
    pub(crate) fn finish(&mut self, id: u64) -> Option<bool> {
        match self.latest {
            Some(open) if open.id == id => {
                self.latest = None;
                Some(false)
            }
            _ => None,
        }
    }

    /// Descarga o esquema externo: la navegación pendiente que aún no tenía documento no va a
    /// terminar con `NavigationCompleted`. Una página ya confirmada que sigue cargando sí.
    pub(crate) fn abandon_uncommitted(&mut self) -> Option<bool> {
        match self.latest {
            Some(open) if !open.committed => {
                self.latest = None;
                Some(false)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_check_once_per_committed_navigation() {
        let mut t = LoadTracker::default();
        let t0 = Instant::now();
        t.start_at(1, t0);
        let late = t0 + Duration::from_secs(10);
        assert!(
            !t.worker_check(1, late),
            "sin documento confirmado no se revisa"
        );
        t.commit(1);
        assert!(
            !t.worker_check(1, t0 + Duration::from_secs(2)),
            "antes del umbral no"
        );
        assert!(!t.worker_check(2, late), "otra navegación no cuenta");
        assert!(t.worker_check(1, late));
        assert!(!t.worker_check(1, late), "una sola vez");
        t.start_at(2, late);
        t.commit(2);
        assert!(
            t.worker_check(2, late + Duration::from_secs(6)),
            "la nueva navegación sí"
        );
    }

    #[test]
    fn normal_sequence_emits_once_each_way() {
        let mut t = LoadTracker::default();
        assert!(!t.is_loading());
        assert_eq!(t.start(1), Some(true));
        t.commit(1);
        assert_eq!(t.finish(1), Some(false));
        assert!(!t.is_loading());
    }

    #[test]
    fn redirect_keeps_same_id_without_new_event() {
        let mut t = LoadTracker::default();
        assert_eq!(t.start(7), Some(true));
        assert_eq!(t.start(7), None);
        assert_eq!(t.finish(7), Some(false));
    }

    #[test]
    fn replaced_navigation_stays_loading_until_the_last_finishes() {
        let mut t = LoadTracker::default();
        assert_eq!(t.start(1), Some(true));
        assert_eq!(t.start(2), None);
        assert_eq!(t.finish(1), None, "la vieja no apaga la carga de la nueva");
        assert!(t.is_loading());
        assert_eq!(t.finish(2), Some(false));
        assert!(!t.is_loading());
    }

    #[test]
    fn late_completed_of_old_navigation_is_ignored() {
        let mut t = LoadTracker::default();
        t.start(1);
        t.start(2);
        assert_eq!(t.finish(2), Some(false));
        assert_eq!(t.finish(1), None);
        assert!(!t.is_loading());
        // Una nueva sigue funcionando y la vieja tardía no la apaga.
        assert_eq!(t.start(3), Some(true));
        assert_eq!(t.finish(1), None);
        assert!(t.is_loading());
    }

    #[test]
    fn last_completed_turns_off_even_if_older_never_complete() {
        let mut t = LoadTracker::default();
        t.start(1);
        t.start(2);
        assert_eq!(t.finish(2), Some(false));
        assert!(!t.is_loading());
    }

    #[test]
    fn download_or_external_scheme_ends_uncommitted_navigation() {
        let mut t = LoadTracker::default();
        assert_eq!(t.start(5), Some(true));
        assert_eq!(t.abandon_uncommitted(), Some(false));
        assert!(!t.is_loading());
        // El Completed que quizá llegue después no emite nada.
        assert_eq!(t.finish(5), None);
        assert_eq!(t.abandon_uncommitted(), None);
    }

    #[test]
    fn download_does_not_stop_a_committed_page_still_loading() {
        let mut t = LoadTracker::default();
        t.start(1);
        t.commit(1);
        assert_eq!(t.abandon_uncommitted(), None);
        assert!(t.is_loading());
        assert_eq!(t.finish(1), Some(false));
    }

    #[test]
    fn stale_waits_for_the_threshold_and_asks_once() {
        let t0 = Instant::now();
        let mut t = LoadTracker::default();
        t.start_at(1, t0);
        t.commit(1);
        assert_eq!(
            t.stale(t0 + Duration::from_secs(1)),
            None,
            "aún dentro del plazo"
        );
        assert_eq!(t.stale(t0 + STALE_COMMITTED), Some(1));
        assert_eq!(
            t.stale(t0 + STALE_COMMITTED * 2),
            None,
            "ya hay pregunta en camino"
        );
    }

    #[test]
    fn complete_answer_turns_off_a_lost_load() {
        let t0 = Instant::now();
        let mut t = LoadTracker::default();
        t.start_at(4, t0);
        t.commit(4);
        let id = t.stale(t0 + Duration::from_secs(9));
        assert_eq!(id, Some(4));
        let settled = t.answer(4, true, t0 + Duration::from_secs(9));
        assert_eq!(
            settled,
            Some(Settled {
                committed: true,
                secs: 9
            })
        );
        assert!(!t.is_loading());
        // El Completed tardío ya no emite nada.
        assert_eq!(t.finish(4), None);
    }

    #[test]
    fn loading_answer_keeps_the_spinner_and_allows_asking_again() {
        let t0 = Instant::now();
        let mut t = LoadTracker::default();
        t.start_at(2, t0);
        t.commit(2);
        assert_eq!(t.stale(t0 + STALE_COMMITTED), Some(2));
        assert_eq!(t.answer(2, false, t0 + STALE_COMMITTED), None);
        assert!(t.is_loading());
        assert_eq!(t.stale(t0 + STALE_COMMITTED), Some(2));
    }

    #[test]
    fn still_loading_is_reported_once_after_thirty_seconds() {
        let t0 = Instant::now();
        let mut t = LoadTracker::default();
        t.start_at(9, t0);
        t.commit(9);
        assert_eq!(t.still_loading(9, t0 + Duration::from_secs(10)), None);
        let first = t.still_loading(9, t0 + Duration::from_secs(31));
        assert_eq!(
            first,
            Some(Settled {
                committed: true,
                secs: 31
            })
        );
        assert_eq!(t.still_loading(9, t0 + Duration::from_secs(90)), None);
        assert_eq!(
            t.still_loading(1, t0 + Duration::from_secs(90)),
            None,
            "otro id"
        );
    }

    #[test]
    fn uncommitted_navigation_waits_longer() {
        let t0 = Instant::now();
        let mut t = LoadTracker::default();
        t.start_at(3, t0);
        assert_eq!(
            t.stale(t0 + Duration::from_secs(10)),
            None,
            "servidor lento, no perdida"
        );
        assert_eq!(t.stale(t0 + STALE_UNCOMMITTED), Some(3));
        let settled = t.answer(3, true, t0 + STALE_UNCOMMITTED);
        assert_eq!(settled.map(|s| s.committed), Some(false));
    }

    #[test]
    fn answer_for_a_replaced_navigation_is_ignored() {
        let t0 = Instant::now();
        let mut t = LoadTracker::default();
        t.start_at(5, t0);
        t.commit(5);
        assert_eq!(t.stale(t0 + STALE_COMMITTED), Some(5));
        t.start_at(6, t0 + STALE_COMMITTED);
        assert_eq!(t.answer(5, true, t0 + STALE_COMMITTED), None);
        assert!(t.is_loading(), "la nueva sigue cargando");
    }

    #[test]
    fn redirect_restarts_the_clock() {
        let t0 = Instant::now();
        let mut t = LoadTracker::default();
        t.start_at(8, t0);
        t.start_at(8, t0 + Duration::from_secs(40));
        assert_eq!(t.stale(t0 + Duration::from_secs(45)), None);
    }

    #[test]
    fn commit_of_old_navigation_does_not_protect_the_new_one() {
        let mut t = LoadTracker::default();
        t.start(1);
        t.start(2);
        t.commit(1);
        assert_eq!(t.abandon_uncommitted(), Some(false));
    }
}

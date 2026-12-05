//! Gestor de contraseñas dentro de la aplicación: lo que cada mensaje de la página de
//! contraseñas hace aquí y cómo se bloquea la bóveda.
//!
//! El hilo de interfaz solo reparte: el controlador (`vault_flow.rs`) corre cada pedido en un
//! hilo de un disparo con su propia conexión a la base, y aquí se recogen las respuestas, se
//! copia al portapapeles (que es de la ventana) y se bloquea con la sesión de Windows, al
//! cerrar la ventana o por inactividad. Todo se decide con [`vault_enabled`]: apagado, nada de
//! esto es alcanzable. Las respuestas siguen la regla de `deliver_page_replies`.

use std::{cell::Cell, collections::HashSet, rc::Rc, time::Duration, time::Instant};

use tn_pages::{InternalPage, PageMessage, PageReply, VaultErrorCode};
use tn_tabs::{Tab, TabId};

use super::{App, AppEvent, Slot};
use crate::{
    store_worker::PageTicket,
    vault_flow::{self, CLIPBOARD_CLEAR_SECS, Routed, clipboard_still_ours, unavailable_reply},
    vault_service::MotivoBloqueo,
};

/// Margen que se suma a un plazo antes de armar el temporizador, para que al dispararse el
/// plazo ya haya vencido de verdad.
const TIMER_MARGIN: Duration = Duration::from_millis(100);

/// Aviso cuando el portapapeles no se pudo vaciar (G11B-16).
const CLIPBOARD_GAVE_UP_TEXT: &str = "No se pudo vaciar el portapapeles: la contraseña copiada sigue en él. Copie otro texto para reemplazarla.";

/// Reparte las respuestas de la bóveda a las pestañas que las pidieron, con `find` que resuelve
/// el número de pestaña en cualquier ventana. Lo que no tiene pestaña ya no tiene a quién
/// llegar y se descarta.
fn route_to_tabs(
    find: impl Fn(u64) -> Option<TabId>,
    replies: Vec<(PageTicket, PageReply)>,
) -> Vec<(TabId, InternalPage, PageReply)> {
    replies
        .into_iter()
        .filter_map(|(ticket, reply)| find(ticket.tab).map(|id| (id, ticket.page, reply)))
        .collect()
}

/// Cuenta de los perfiles del motor que faltan por vaciar. Cuando llega a cero, la página
/// recibe una sola respuesta.
struct ClearState {
    remaining: Cell<usize>,
    failed: Cell<bool>,
}

impl ClearState {
    /// Un perfil terminó; con el último se avisa a la aplicación.
    fn finish_one(&self, on_done: impl FnOnce(bool)) {
        let left = self.remaining.get().saturating_sub(1);
        self.remaining.set(left);
        if left == 0 {
            on_done(!self.failed.get());
        }
    }
}

impl App {
    /// Mensaje de la página de contraseñas (ya validado por `tn_pages::parse`, que lo ata a
    /// esa página).
    pub(super) fn on_passwords_message(&mut self, id: TabId, message: PageMessage) {
        let ticket = PageTicket {
            tab: id.get(),
            page: InternalPage::Passwords,
        };
        match vault_flow::route(message, self.vault_on()) {
            Routed::Unavailable => self.reply_passwords(id, unavailable_reply()),
            Routed::Vault(message) => {
                let handled = self.vault.handle(ticket, message);
                if let Some(reply) = handled.reply {
                    self.reply_passwords(id, reply);
                }
                if handled.locked {
                    self.after_vault_locked();
                }
                // El plazo de inactividad depende de la última actividad.
                self.memory_dirty = true;
            }
            Routed::ClearEngine => self.clear_engine_passwords(id),
            // `app.rs` solo manda aquí los mensajes de la página de contraseñas.
            Routed::Other => {}
        }
    }

    pub(super) fn reply_passwords(&mut self, id: TabId, reply: PageReply) {
        self.page_replies.push((id, InternalPage::Passwords, reply));
    }

    /// Recoge lo que terminaron los hilos de la bóveda: respuestas para la página, copias al
    /// portapapeles y bloqueos que esperaban.
    pub(super) fn poll_vault(&mut self) {
        let mut polled = self.vault.poll();
        let gestures = std::mem::take(&mut polled.gestures);
        let activity = !polled.replies.is_empty()
            || !polled.copies.is_empty()
            || !gestures.is_empty()
            || polled.locked;
        if polled.locked {
            self.after_vault_locked();
        }
        // En cualquier ventana: la pestaña que pidió puede estar en una que no es la de turno
        // (G11B-03).
        let routed = route_to_tabs(
            |raw| self.find_tab_anywhere(raw).map(|(_, id)| id),
            polled.replies,
        );
        self.page_replies.extend(routed);
        for (ticket, field, text) in polled.copies {
            let reply = match self.window.copy_secret_text(&text) {
                Some(sequence) => {
                    self.clipboard.arm(
                        sequence,
                        Instant::now() + Duration::from_secs(u64::from(CLIPBOARD_CLEAR_SECS)),
                    );
                    PageReply::VaultCopied {
                        campo: field,
                        limpia_en_s: CLIPBOARD_CLEAR_SECS,
                    }
                }
                None => PageReply::vault_error(VaultErrorCode::CopyFailed, None),
            };
            if let Some((_, id)) = self.find_tab_anywhere(ticket.tab) {
                self.page_replies.push((id, ticket.page, reply));
            }
        }
        self.forward_gestures(gestures);
        self.stop_watch_if_off();
        self.sync_passkeys();
        if activity {
            // Cambió el plazo de inactividad o hay algo que vaciar: se rearma el temporizador.
            self.memory_dirty = true;
        }
    }

    /// Vencimientos de la bóveda dentro de la revisión de la política de memoria: bloqueo por
    /// inactividad y vaciado del portapapeles. Devuelve cuánto falta para el próximo (el mismo
    /// temporizador de un disparo de la política lo cubre; no hay otro).
    pub(super) fn vault_timers(&mut self) -> Option<Duration> {
        let now = Instant::now();
        if self.vault.on_tick() {
            self.after_vault_locked();
        }
        if let Some(sequence) = self.clipboard.take_if_due(now) {
            // Si otro programa tenía el portapapeles abierto, se vuelve a intentar enseguida
            // en la siguiente revisión (G11-15): no se suelta la anotación sin haber vaciado.
            if !self.clear_clipboard(sequence) {
                self.clipboard.retry(sequence, now);
                self.warn_if_clipboard_gave_up();
            }
        }
        // Lo que `after_vault_locked` dejó para la página sale ahora: esta revisión corre
        // después de la entrega de respuestas del repaso.
        if !self.page_replies.is_empty() {
            self.deliver_page_replies();
        }
        let wait = match (self.vault.wait(now), self.clipboard.remaining(now)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let wait = match (wait, self.access_timers(now)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let wait = match (wait, self.passkey_timers(now)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        wait.map(|w| w + TIMER_MARGIN)
    }

    /// Windows bloqueó la sesión de la persona: la bóveda se cierra.
    pub(super) fn on_windows_session_locked(&mut self) {
        if self.vault.lock(MotivoBloqueo::SesionDeWindows) {
            self.after_vault_locked();
        } else {
            // Aunque ya estuviera bloqueada, lo copiado no debe quedar a la mano.
            self.clear_clipboard_now();
        }
        self.memory_dirty = true;
    }

    /// La ventana de la persona se cierra: la bóveda se cierra con ella.
    pub(super) fn on_persona_closed(&mut self) {
        self.vault.lock(MotivoBloqueo::PersonaCerrada);
        self.drop_captured_logins();
        self.passkeys_locked();
        self.clear_clipboard_now();
    }

    /// La bóveda acaba de bloquearse: se vacía el portapapeles si lo copiado sigue ahí y las
    /// páginas del gestor que estén abiertas vuelven a pedir su estado.
    fn after_vault_locked(&mut self) {
        // Lo leído de una página para guardar no sobrevive al bloqueo (G11B-11).
        self.drop_pending_save();
        self.drop_captured_logins();
        self.passkeys_locked();
        self.clear_clipboard_now();
        self.push_vault_status();
    }

    fn clear_clipboard_now(&mut self) {
        if let Some(sequence) = self.clipboard.take()
            && !self.clear_clipboard(sequence)
        {
            self.clipboard.retry(sequence, Instant::now());
            self.warn_if_clipboard_gave_up();
        }
    }

    /// Se acabaron los reintentos de vaciar el portapapeles: la persona había leído que se
    /// borraría, así que se le dice que no pasó (G11B-16). Sin temporizadores nuevos.
    fn warn_if_clipboard_gave_up(&self) {
        if !self.clipboard.gave_up() {
            return;
        }
        log::warn!("el gestor de contraseñas no pudo vaciar el portapapeles");
        tn_shell::show_notice("TECNO NAV", CLIPBOARD_GAVE_UP_TEXT);
    }

    /// Vacía el portapapeles solo si sigue teniendo lo que copió el gestor. Devuelve `false`
    /// si hay que reintentar (sigue siendo lo copiado pero no se pudo vaciar); `true` si ya
    /// no hay nada que hacer (se vació, o la persona copió otra cosa después).
    fn clear_clipboard(&self, sequence: u32) -> bool {
        if !clipboard_still_ours(sequence, tn_shell::clipboard_sequence()) {
            return true;
        }
        if self.window.clear_clipboard_if_unchanged(sequence) {
            log::info!("portapapeles vaciado por el gestor de contraseñas");
            true
        } else {
            false
        }
    }

    /// Manda el estado actual a cada pestaña que muestra la página de contraseñas, sin que lo
    /// pida: así pasa a la pantalla de bloqueo en cuanto la bóveda se cierra.
    pub(super) fn push_vault_status(&mut self) {
        let tabs: Vec<TabId> = self.all_tabs().map(Tab::id).collect();
        for id in tabs {
            let Some(Slot::Ready(view)) = self.slots.get(&id) else {
                continue;
            };
            let page = view.url().ok().as_deref().and_then(tn_pages::page_of);
            if page != Some(InternalPage::Passwords) {
                continue;
            }
            if let Some(reply) = self.vault.status_reply() {
                self.page_replies.push((id, InternalPage::Passwords, reply));
            }
        }
    }

    /// Borra las contraseñas que guardó el motor, en una vista viva de cada perfil abierto (el
    /// almacén de WebView2 es por perfil). La página ya pidió confirmación y el puente exige
    /// `confirmado`. Responde cuando todos terminaron.
    fn clear_engine_passwords(&mut self, id: TabId) {
        log::info!("la persona pidió borrar las contraseñas guardadas por el motor");
        let state = Rc::new(ClearState {
            // Uno de guarda mientras se reparte el trabajo: no termina antes de tiempo.
            remaining: Cell::new(1),
            failed: Cell::new(false),
        });
        let mut contexts = HashSet::new();
        let mut asked = 0usize;
        for tab in self.all_tabs() {
            if !contexts.insert(tab.context()) {
                continue;
            }
            let Some(Slot::Ready(view)) = self.slots.get(&tab.id()) else {
                // Esa pestaña no tiene vista viva: se prueba con otra del mismo perfil.
                contexts.remove(&tab.context());
                continue;
            };
            state.remaining.set(state.remaining.get() + 1);
            let done_state = Rc::clone(&state);
            let mailbox = self.mailbox.clone();
            let started = view.clear_saved_passwords(move |result| {
                if result.is_err() {
                    done_state.failed.set(true);
                }
                done_state.finish_one(|ok| mailbox.post(AppEvent::PasswordsCleared(id, ok)));
            });
            match started {
                Ok(()) => asked += 1,
                Err(err) => {
                    log::warn!("no se pudo borrar las contraseñas del motor en un perfil: {err}");
                    state.failed.set(true);
                    state.remaining.set(state.remaining.get().saturating_sub(1));
                }
            }
        }
        let mailbox = self.mailbox.clone();
        if asked == 0 {
            // Ningún perfil pudo empezar: se avisa ya.
            state.remaining.set(0);
            mailbox.post(AppEvent::PasswordsCleared(id, false));
        } else {
            state.finish_one(|ok| mailbox.post(AppEvent::PasswordsCleared(id, ok)));
        }
    }

    /// Terminó el borrado de las contraseñas del motor.
    pub(super) fn on_passwords_cleared(&mut self, id: TabId, ok: bool) {
        let reply = if ok {
            PageReply::Done
        } else {
            PageReply::Failed {
                mensaje: "No se pudieron borrar todas las contraseñas guardadas por el motor. \
                          Intente de nuevo."
                    .to_owned(),
            }
        };
        self.reply_passwords(id, reply);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_reaches_a_tab_of_a_window_that_is_not_the_current_one() {
        use tn_tabs::{OpenPosition, TabStrip};
        // Dos ventanas del mismo perfil: cada franja con su base de identificadores.
        let mut current = TabStrip::with_id_base(TabStrip::id_base_for_window(0));
        let mut parked = TabStrip::with_id_base(TabStrip::id_base_for_window(1));
        let own = current.open("https://a.example/", OpenPosition::End, true);
        let aside = parked.open(tn_pages::PASSWORDS_URL, OpenPosition::End, true);
        // Como `find_tab_anywhere`: la franja de turno y después las aparcadas.
        let find = |raw: u64| {
            [&current, &parked]
                .into_iter()
                .flat_map(|strip| strip.tabs().iter().map(Tab::id))
                .find(|id| id.get() == raw)
        };
        let ticket = |tab: TabId| PageTicket {
            tab: tab.get(),
            page: InternalPage::Passwords,
        };
        let routed = route_to_tabs(
            find,
            vec![
                (ticket(aside), PageReply::Done),
                (ticket(own), PageReply::Done),
            ],
        );
        let ids: Vec<TabId> = routed.iter().map(|(id, _, _)| *id).collect();
        assert_eq!(ids, vec![aside, own]);
        // Una pestaña que ya no existe se descarta sin afectar a las demás.
        let gone = route_to_tabs(|_| None, vec![(ticket(aside), PageReply::Done)]);
        assert!(gone.is_empty());
    }

    #[test]
    fn the_page_gets_one_answer_after_the_last_profile_finishes() {
        let state = ClearState {
            remaining: Cell::new(3),
            failed: Cell::new(false),
        };
        let answers = Cell::new(0);
        let last = Cell::new(None);
        for _ in 0..3 {
            state.finish_one(|ok| {
                answers.set(answers.get() + 1);
                last.set(Some(ok));
            });
        }
        assert_eq!(answers.get(), 1);
        assert_eq!(last.get(), Some(true));
    }

    #[test]
    fn one_failed_profile_makes_the_answer_a_failure() {
        let state = ClearState {
            remaining: Cell::new(2),
            failed: Cell::new(false),
        };
        let last = Cell::new(None);
        state.failed.set(true);
        state.finish_one(|ok| last.set(Some(ok)));
        assert_eq!(last.get(), None);
        state.finish_one(|ok| last.set(Some(ok)));
        assert_eq!(last.get(), Some(false));
    }
}

//! Sugerencias de ortografía en el menú de clic derecho de la página.
//!
//! El motor subraya la palabra y anuncia sus sugerencias, pero no da su texto: se piden al
//! corrector de Windows (local, el mismo del motor) en un hilo de un disparo y el menú sale cuando
//! llegan (unos 200 ms). La corrección se escribe sobre la palabra que el motor dejó seleccionada.
//! La palabra y las sugerencias no van a registros.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use tn_tabs::TabId;
use tn_webview::ContextMenuRequest;

use super::{App, AppEvent, Slot};

/// Un clic derecho que espera sus sugerencias.
pub(super) struct SpellJob {
    tab: TabId,
    request: ContextMenuRequest,
    found: Receiver<Vec<String>>,
}

impl App {
    /// Pide las sugerencias de `word` y deja el menú en espera. Devuelve la petición si no se pudo
    /// (el menú sale sin sugerencias).
    pub(super) fn ask_spelling(
        &mut self,
        tab: TabId,
        request: ContextMenuRequest,
        word: String,
    ) -> Option<ContextMenuRequest> {
        // Otro clic derecho reemplaza al anterior.
        if let Some(old) = self.spelling.take() {
            old.request.dismiss();
        }
        let (tx, rx) = channel();
        let waker = self.waker;
        let spawned = std::thread::Builder::new()
            .name("ortografia".into())
            .spawn(move || {
                // Si la aplicación ya se fue, nadie lo recoge: no importa.
                let _ = tx.send(tn_webview::spelling_suggestions(&word));
                waker.wake();
            });
        if let Err(err) = spawned {
            log::warn!("no se pudo crear el hilo de ortografía: {err}");
            return Some(request);
        }
        self.spelling = Some(SpellJob {
            tab,
            request,
            found: rx,
        });
        None
    }

    /// Si llegaron las sugerencias, el menú pasa a la cola de eventos (se atiende en la ventana de
    /// su pestaña).
    pub(super) fn poll_spelling(&mut self) {
        let Some(job) = self.spelling.as_ref() else {
            return;
        };
        let found = match job.found.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        if let Some(job) = self.spelling.take() {
            self.mailbox
                .post(AppEvent::PageMenu(job.tab, Box::new(job.request), found));
        }
    }

    /// Escribe la corrección elegida sobre la palabra seleccionada de la pestaña del menú, si
    /// sigue siendo la activa.
    pub(super) fn correct_word(&self, tab: TabId, text: &str) {
        if self.strip.active_id() != Some(tab) {
            return;
        }
        if let Some(Slot::Ready(view)) = self.slots.get(&tab)
            && view.insert_text(text).is_err()
        {
            log::warn!("ortografía: no se pudo escribir la corrección");
        }
    }
}

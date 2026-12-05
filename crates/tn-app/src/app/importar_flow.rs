//! Importación de marcadores e historial dentro de la aplicación.
//!
//! El hilo de interfaz solo reparte: pide al `Importer` que lea (en su propio hilo de un
//! disparo, ver `importer.rs`), recoge lo que terminó, entrega lo leído a la base (que lo
//! guarda en su hilo) y deja las respuestas para la página. La respuesta sigue la regla de
//! `deliver_page_replies`.

use tn_pages::{InternalPage, PageMessage};
use tn_tabs::TabId;

use super::App;
use crate::{
    importer::Outcome,
    store_worker::{PageJob, PageTicket},
};

impl App {
    /// Mensaje de la página de importación (ya validado por `tn_pages::parse`).
    pub(super) fn on_import_message(
        &mut self,
        id: TabId,
        page: InternalPage,
        message: PageMessage,
    ) {
        let ticket = PageTicket {
            tab: id.get(),
            page,
        };
        match message {
            PageMessage::ImportSources => self.importer.sources(ticket),
            PageMessage::Import {
                fuente,
                marcadores,
                historial,
            } => {
                log::info!("importación pedida desde la página interna");
                self.importer
                    .import(ticket, usize::from(fuente), marcadores, historial);
            }
            // `app.rs` solo manda aquí los dos mensajes de importación.
            _ => {}
        }
    }

    /// Recoge lo que terminaron los hilos de importación: las respuestas quedan para la página
    /// y lo leído pasa a la base.
    pub(super) fn poll_importer(&mut self) {
        for outcome in self.importer.poll() {
            match outcome {
                Outcome::Reply(ticket, reply) => {
                    if let Some(id) = self.find_tab(ticket.tab) {
                        self.page_replies.push((id, ticket.page, reply));
                    }
                }
                Outcome::Save(ticket, data) => {
                    self.store.page_job(ticket, PageJob::Import(data));
                }
            }
        }
    }
}

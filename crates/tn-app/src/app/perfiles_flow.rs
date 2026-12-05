//! Página «¿Qué perfil quiere abrir?» (`perfiles.html`), como la de Chrome y Brave.
//!
//! Sale cuando TECNO NAV se abre otra vez sin direcciones (Shift + clic en el ícono de la barra
//! de tareas, el menú Inicio) y la persona tiene más de un perfil: una ventana nueva de paso con
//! una tarjeta por perfil. Elegir el de esta ventana la deja como una ventana más del perfil, con
//! la nueva pestaña; elegir otro abre (o trae al frente) la ventana de ese perfil y la de paso se
//! cierra. Con un solo perfil no hay nada que elegir: sale la ventana nueva.
//!
//! No toca la base ni el disco salvo para releer el archivo de perfiles, que es pequeño.

use tn_pages::{InternalPage, PageMessage, PageReply};
use tn_profiles::Registry;
use tn_tabs::TabId;

use super::{App, Slot, ventanas_flow::Placement};
use crate::store_worker;

impl App {
    /// Otra instancia sin direcciones: con varios perfiles, la página para elegir uno en una
    /// ventana nueva; con uno solo, la ventana nueva.
    pub(super) fn open_profile_picker(&mut self) {
        self.reload_registry();
        if self.contexts().len() <= 1 {
            log::info!("otra instancia sin direcciones: ventana nueva");
            self.open_new_window();
            return;
        }
        let Some(window) = self.create_window(None, Placement::Cascade) else {
            return;
        };
        self.activate_window(window);
        let context = self.context;
        self.open_tab(tn_pages::PROFILES_URL, None, context);
        log::info!("otra instancia sin direcciones: se pregunta el perfil");
    }

    /// Atiende un mensaje de la página de perfiles y deja la respuesta en la cola de entrega.
    /// Los mensajes de otras páginas no llegan aquí.
    pub(super) fn on_profiles_message(&mut self, id: TabId, message: PageMessage) {
        let reply = match message {
            PageMessage::ProfilesQuery => {
                self.reload_registry();
                PageReply::Profiles {
                    contextos: self.context_rows(),
                }
            }
            PageMessage::ProfileOpen { id: context } => {
                self.reload_registry();
                if !self.contexts().iter().any(|c| c.id == context) {
                    PageReply::Failed {
                        mensaje: "Ese perfil ya no existe. Elija otro.".to_owned(),
                    }
                } else {
                    self.open_chosen_profile(id, context);
                    return;
                }
            }
            // Los demás mensajes no son de esta página.
            _ => return,
        };
        self.page_replies.push((id, InternalPage::Profiles, reply));
    }

    /// La persona eligió `context` en la página que está en la pestaña `tab`.
    fn open_chosen_profile(&mut self, tab: TabId, context: u32) {
        if context == self.context {
            // El de esta ventana: la ventana de paso se queda como una más del perfil.
            if let Some(Slot::Ready(view)) = self.slots.get(&tab)
                && let Err(err) = view.navigate(tn_pages::NEW_TAB_URL)
            {
                log::warn!("no se pudo abrir la nueva pestaña: {err}");
            }
            log::info!("perfil elegido: el de esta ventana");
            return;
        }
        self.open_context_window(context, None);
        log::info!("perfil elegido: {context}");
        // La página ya cumplió. Sola en su ventana, se va con la ventana; si alguien la abrió
        // escribiendo `tecnonav://perfiles` entre otras pestañas, se va solo la pestaña.
        if self.strip.tabs().len() <= 1 {
            self.window.close();
        } else {
            self.close_tab(tab);
        }
    }

    /// Otra ventana pudo crear o borrar perfiles: se relee el archivo de personas.
    fn reload_registry(&mut self) {
        if !self.registry.is_read_only() {
            self.registry = Registry::load(&self.root, store_worker::now_ms());
        }
    }
}

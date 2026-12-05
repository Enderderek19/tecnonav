//! Página de ajustes dentro de la aplicación: lo que cada mensaje del puente cambia en vivo y
//! cómo se guarda.
//!
//! Cada cambio se aplica al momento (tema a la ventana, SmartScreen a las vistas, plazos a la
//! política de memoria, lista de sitios al escudo) y se escribe a disco en un hilo de un disparo
//! (`settings::save_in_background`, `registry_file::save_in_background`): el hilo de interfaz
//! nunca espera al disco. La respuesta a la página sigue la regla de `deliver_page_replies`.
//!
//! La clave de una persona no pasa por aquí ni por ninguna página: se cambia en el selector
//! de persona (decisión de la etapa 3.7).

use std::{
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::Duration,
};

use tn_pages::{
    ContextRow, DevState, InternalPage, PageMessage, PageReply, PersonaRow, SettingsState,
    ThemeChoice,
};
use tn_profiles::{MAIN_CONTEXT_ID, RegistryError};
use tn_shell::Theme;
use tn_tabs::{MemorySettings, TabId};

use super::{App, Slot};
use crate::{
    context_window, dev_flags, instance, paused_sites, registry_file, settings, store_worker,
};

/// Versión del programa, la del paquete `tn-app`.
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Si los enlaces de Windows abren aquí. Preguntarlo puede tardar la primera vez: lo hace un hilo
/// de un disparo cuando se abre la página de ajustes, y aquí queda lo último que contestó.
#[derive(Default)]
pub(super) struct DefaultBrowser {
    /// Ya se preguntó una vez.
    ready: bool,
    state: Option<bool>,
    job: Option<Receiver<Option<bool>>>,
    /// Pestañas de Ajustes que esperan la primera respuesta.
    waiting: Vec<TabId>,
}

/// Respuesta de error para la página, sin nombres ni direcciones.
fn failed(text: &str) -> PageReply {
    PageReply::Failed {
        mensaje: text.to_owned(),
    }
}

/// Texto para la persona de un error del registro de personas.
fn registry_error_text(err: &RegistryError) -> &'static str {
    match err {
        RegistryError::Io(_) => "No se pudo guardar el cambio. Intente de nuevo.",
        RegistryError::ReadOnly => {
            "El archivo de perfiles es de una versión más nueva y no se puede cambiar."
        }
        RegistryError::NotFound => "Ese elemento ya no existe.",
        RegistryError::EmptyName => "Escriba un nombre.",
        RegistryError::Limit => "Se llegó al máximo permitido.",
        RegistryError::MainContext => "El perfil principal no se puede borrar.",
    }
}

/// Del tema elegido en la página al que guarda `ajustes.json` (`None`: seguir a Windows).
fn theme_of_choice(choice: ThemeChoice) -> Option<Theme> {
    match choice {
        ThemeChoice::System => None,
        ThemeChoice::Light => Some(Theme::Light),
        ThemeChoice::Dark => Some(Theme::Dark),
    }
}

/// Del tema guardado al que muestra la página.
fn choice_of_theme(theme: Option<Theme>) -> ThemeChoice {
    match theme {
        None => ThemeChoice::System,
        Some(Theme::Light) => ThemeChoice::Light,
        Some(Theme::Dark) => ThemeChoice::Dark,
    }
}

impl App {
    /// Atiende un mensaje de la página de ajustes y deja la respuesta en la cola de entrega.
    /// Los mensajes de otras páginas no llegan aquí.
    pub(super) fn on_settings_message(&mut self, id: TabId, message: PageMessage) {
        let reply = match message {
            PageMessage::SettingsQuery => {
                self.ask_default_browser();
                if !self.default_browser.ready {
                    // La respuesta sale cuando se sepa (ver `poll_default_browser`).
                    self.default_browser.waiting.push(id);
                    return;
                }
                self.settings_reply()
            }
            PageMessage::SettingTheme { tema } => {
                self.apply_theme_choice(tema);
                PageReply::Done
            }
            PageMessage::SettingNight { activo } => {
                self.set_night_pages(activo);
                PageReply::Done
            }
            PageMessage::SettingBookmarksBar { activo } => {
                self.show_bookmarks_bar(activo);
                PageReply::Done
            }
            PageMessage::SettingDownloadsAsk { activo } => {
                self.set_downloads_ask(activo);
                PageReply::Done
            }
            // La carpeta se elige en el diálogo de Windows: la página recibe el estado de nuevo.
            PageMessage::DownloadsFolderPick => {
                self.pick_downloads_folder();
                self.settings_reply()
            }
            PageMessage::DownloadsFolderReset => {
                self.reset_downloads_folder();
                self.settings_reply()
            }
            PageMessage::SiteNight { host } => {
                if !paused_sites::is_valid_host(&host) {
                    failed("Ese sitio no es válido.")
                } else {
                    if self.day_hosts.remove(&host) {
                        self.save_day_hosts();
                    }
                    PageReply::Done
                }
            }
            PageMessage::SettingPrivacy {
                smartscreen,
                actualizaciones,
            } => {
                self.apply_privacy(smartscreen, actualizaciones);
                PageReply::Done
            }
            // La lista llega después, cuando el motor contesta (ver `sitio_flow.rs`).
            PageMessage::PermissionsQuery => {
                self.list_site_permissions(id);
                return;
            }
            PageMessage::PermissionSet {
                origen,
                permisos,
                estado,
            } => {
                self.set_site_permissions(id, &origen, &permisos, estado);
                return;
            }
            PageMessage::SettingDev {
                localhost,
                experimentales,
                camara_prueba,
            } => {
                self.dev.localhost_certificates = localhost;
                self.dev.experimental_web = experimentales;
                self.dev.fake_media = camara_prueba;
                self.save_dev();
                self.settings_reply()
            }
            PageMessage::DevSiteAdd { sitio } => match self.dev.add_site(&sitio) {
                Ok(()) => {
                    self.save_dev();
                    self.settings_reply()
                }
                Err(mensaje) => PageReply::Failed {
                    mensaje: mensaje.into(),
                },
            },
            PageMessage::DevSiteRemove { sitio } => {
                if self.dev.remove_site(&sitio) {
                    self.save_dev();
                }
                self.settings_reply()
            }
            PageMessage::DevRelaunch => {
                if self.context != MAIN_CONTEXT_ID {
                    PageReply::Failed {
                        mensaje: "Reinicie desde la ventana principal de TECNO NAV.".into(),
                    }
                } else {
                    self.start_relaunch();
                    return;
                }
            }
            PageMessage::DefaultBrowserOpen => {
                self.open_default_apps();
                self.settings_reply()
            }
            PageMessage::SettingMemory {
                pestanas,
                suspender,
                descartar,
            } => {
                self.apply_memory(pestanas, suspender, descartar);
                PageReply::Done
            }
            PageMessage::SiteResume { host } => self.resume_site(&host),
            // La ventana privada no tiene perfiles: se administran desde una ventana normal.
            PageMessage::ContextCreate { .. }
            | PageMessage::ContextRename { .. }
            | PageMessage::ContextDelete { .. }
            | PageMessage::PersonaRename { .. }
                if self.private.is_some() =>
            {
                failed(
                    "En la ventana privada no se administran perfiles. Hágalo desde una ventana normal.",
                )
            }
            PageMessage::ContextCreate { nombre } => self.create_context(&nombre),
            PageMessage::ContextRename {
                id: context,
                nombre,
            } => self.rename_context(context, &nombre),
            PageMessage::ContextDelete { id: context } => self.delete_context(context),
            PageMessage::PersonaRename { nombre } => self.rename_persona(&nombre),
            // Los demás mensajes no son de los ajustes.
            _ => return,
        };
        self.page_replies.push((id, InternalPage::Settings, reply));
    }

    /// Pregunta a Windows, en un hilo de un disparo, si TECNO NAV es el navegador predeterminado.
    fn ask_default_browser(&mut self) {
        if self.default_browser.job.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let waker = self.waker;
        let spawned = std::thread::Builder::new()
            .name("navegador-predeterminado".into())
            .spawn(move || {
                // Si la aplicación ya se fue, nadie lo recoge: no importa.
                let _ = tx.send(tn_shell::default_browser());
                waker.wake();
            });
        match spawned {
            Ok(_) => self.default_browser.job = Some(rx),
            Err(err) => {
                log::warn!("no se pudo crear el hilo del navegador predeterminado: {err}");
                self.default_browser.ready = true;
            }
        }
    }

    /// Recoge la respuesta de [`App::ask_default_browser`], si ya llegó.
    pub(super) fn poll_default_browser(&mut self) {
        let Some(job) = &self.default_browser.job else {
            return;
        };
        let found = match job.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
            Ok(state) => state,
        };
        let known = std::mem::replace(&mut self.default_browser.ready, true);
        let changed = std::mem::replace(&mut self.default_browser.state, found) != found;
        self.default_browser.job = None;
        let waiting = std::mem::take(&mut self.default_browser.waiting);
        if known && changed {
            self.refresh_settings_pages();
        }
        for id in waiting {
            let reply = self.settings_reply();
            self.page_replies.push((id, InternalPage::Settings, reply));
        }
    }

    /// Guarda las opciones de desarrollo y avisa a las demás pestañas de ajustes.
    fn save_dev(&mut self) {
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::Dev(self.dev.clone()),
        );
    }

    /// Opciones de desarrollo para la página, con los sitios `http` de la red que están
    /// abiertos en alguna pestaña (para agregarlos sin escribir).
    fn dev_state(&self) -> DevState {
        let urls: Vec<&str> = self.all_tabs().map(tn_tabs::Tab::url).collect();
        DevState {
            sitios: self.dev.secure_sites.clone(),
            sugeridos: dev_flags::suggestions(urls, &self.dev.secure_sites),
            localhost: self.dev.localhost_certificates,
            experimentales: self.dev.experimental_web,
            camara_prueba: self.dev.fake_media,
            reiniciar: self.dev.engine_arguments() != self.dev_active.engine_arguments(),
            puede_reiniciar: self.context == MAIN_CONTEXT_ID,
        }
    }

    /// «Reiniciar ahora»: anota los procesos del motor (el programa nuevo espera a que
    /// terminen, porque el motor no arranca con otras banderas sobre la misma carpeta mientras
    /// el viejo siga vivo) y cierra todo como «Salir». La sesión queda guardada y se reabre.
    fn start_relaunch(&mut self) {
        let mut engines: Vec<u32> = self
            .slots
            .values()
            .filter_map(|slot| match slot {
                Slot::Ready(view) => Some(view.browser_process_id()),
                _ => None,
            })
            .filter(|pid| *pid != 0)
            .collect();
        engines.sort_unstable();
        engines.dedup();
        log::info!(
            "reinicio pedido desde ajustes; procesos del motor a esperar: {}",
            engines.len()
        );
        self.relaunch = Some(engines);
        self.quit_all();
    }

    /// Algo que los ajustes muestran cambió fuera de su página (la luna de la barra, un atajo, un
    /// menú): las pestañas de Ajustes abiertas se ponen al día.
    pub(super) fn refresh_settings_pages(&mut self) {
        for id in self.tabs_showing(InternalPage::Settings) {
            let reply = self.settings_reply();
            self.page_replies.push((id, InternalPage::Settings, reply));
        }
    }

    /// Pestañas, de cualquier ventana, que muestran esa página interna.
    pub(super) fn tabs_showing(&self, wanted: InternalPage) -> Vec<TabId> {
        self.all_tabs()
            .map(tn_tabs::Tab::id)
            .filter(|id| {
                let Some(Slot::Ready(view)) = self.slots.get(id) else {
                    return false;
                };
                let page = view.url().ok().as_deref().and_then(tn_pages::page_of);
                page == Some(wanted)
            })
            .collect()
    }

    /// Estado completo para la página de ajustes.
    fn settings_reply(&self) -> PageReply {
        let mut sites: Vec<String> = self.paused_hosts.borrow().iter().cloned().collect();
        sites.sort();
        let mut day_sites: Vec<String> = self.day_hosts.iter().cloned().collect();
        day_sites.sort();
        let consent = self.consent.as_ref();
        // Respondida con el texto vigente. Sin respuesta (o con la de una versión anterior), la
        // actualización se muestra como viene de fábrica: encendida. Así tocar SmartScreen no la
        // guarda apagada sin que nadie lo decida.
        let answered = consent.filter(|c| c.version >= tn_pages::CONSENT_VERSION);
        let personas = self
            .registry
            .personas()
            .iter()
            .map(|persona| PersonaRow {
                nombre: persona.name.clone(),
                color: persona.color.clone(),
                activa: persona.id == self.persona,
                clave: persona.has_password(),
            })
            .collect();
        let contextos = self.context_rows();
        PageReply::Settings(Box::new(SettingsState {
            tema: choice_of_theme(self.theme_pref),
            smartscreen: consent.is_some_and(|c| c.smartscreen),
            actualizaciones: answered.is_none_or(|c| c.updates),
            actualizaciones_posibles: crate::update::installed_copy(),
            predeterminado: self.default_browser.state,
            descargas_carpeta: self.downloads_folder_text(),
            descargas_preguntar: self.downloads_ask(),
            desarrollo: self.dev_state(),
            barra_marcadores: self.bookmarks_bar_visible,
            consentimiento: answered.is_some(),
            sitios_en_pausa: sites,
            noche: self.night_pages,
            sitios_claros: day_sites,
            pestanas: u32::try_from(self.memory.max_live_tabs).unwrap_or(u32::MAX),
            suspender: self.memory.suspend_after.as_secs(),
            descartar: self.memory.discard_after.as_secs(),
            personas,
            contextos,
            solo_lectura: self.registry.is_read_only(),
            version: APP_VERSION.to_owned(),
            motor: self
                .environment
                .as_ref()
                .and_then(|environment| environment.browser_version().ok()),
        }))
    }

    /// Cambia el tema en vivo (ventana nativa y vistas, por el camino de siempre: la ventana
    /// avisa con `ThemeApplied` y entonces se fija el esquema de color) y lo guarda.
    fn apply_theme_choice(&mut self, choice: ThemeChoice) {
        let preference = theme_of_choice(choice);
        self.theme_pref = preference;
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::Theme(preference),
        );
        let target = preference.unwrap_or_else(tn_shell::system_theme);
        if self.window.theme() != target {
            self.set_theme_all(target, true);
        }
    }

    /// Cambia lo que sale del equipo: SmartScreen en vivo en todas las vistas y la elección
    /// guardada con la versión del texto y la fecha de ahora. Los reportes y las estadísticas no
    /// existen: quedan en «no».
    fn apply_privacy(&mut self, smartscreen: bool, updates: bool) {
        log::info!(
            "privacidad cambiada desde los ajustes: SmartScreen {}, actualizaciones {}",
            if smartscreen { "sí" } else { "no" },
            if updates { "sí" } else { "no" }
        );
        let turned_on = updates && !self.consent.as_ref().is_some_and(|c| c.updates);
        let consent = settings::Consent {
            version: tn_pages::CONSENT_VERSION,
            date: settings::iso_utc(store_worker::now_ms()),
            smartscreen,
            updates,
        };
        if turned_on {
            self.start_update_check();
        }
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::Consent(consent.clone()),
        );
        self.consent = Some(consent);
        // La ventana privada no usa SmartScreen (ver `App::finish_view`).
        let smartscreen = smartscreen && self.private.is_none();
        for slot in self.slots.values() {
            if let Slot::Ready(view) = slot
                && let Err(err) = view.set_reputation_checking(smartscreen)
            {
                log::warn!("no se pudo cambiar SmartScreen en una vista: {err}");
            }
        }
    }

    /// Cambia la política de memoria: rige desde la próxima revisión y se guarda.
    fn apply_memory(&mut self, tabs: u32, suspend: u32, discard: u32) {
        let memory = MemorySettings {
            max_live_tabs: usize::try_from(tabs).unwrap_or(self.memory.max_live_tabs),
            suspend_after: Duration::from_secs(u64::from(suspend)),
            discard_after: Duration::from_secs(u64::from(discard)),
        };
        self.memory = memory;
        // Revisar ya con los plazos nuevos y reprogramar el temporizador de la política.
        self.memory_dirty = true;
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::Memory(memory),
        );
    }

    /// Vuelve a bloquear anuncios en un sitio que estaba en pausa.
    fn resume_site(&mut self, host: &str) -> PageReply {
        if !paused_sites::is_valid_host(host) {
            return failed("Ese sitio no es válido.");
        }
        let snapshot = {
            let mut paused = self.paused_hosts.borrow_mut();
            paused.remove(host).then(|| paused.clone())
        };
        if let Some(hosts) = snapshot {
            settings::save_in_background(
                self.paths.persona_settings.clone(),
                settings::Change::PausedSites(hosts),
            );
        }
        PageReply::Done
    }

    /// Cierra un cambio al registro de personas: lo guarda fuera del hilo de interfaz o
    /// explica por qué no se pudo.
    fn finish_registry_change<T>(&self, result: Result<T, RegistryError>) -> PageReply {
        match result {
            Ok(_) => {
                registry_file::save_in_background(self.registry.clone());
                PageReply::Done
            }
            Err(err) => {
                log::warn!("ajustes: no se pudo cambiar personas o contextos: {err}");
                failed(registry_error_text(&err))
            }
        }
    }

    /// Un archivo de personas de una versión más nueva se lee pero no se cambia.
    fn registry_locked(&self) -> Option<PageReply> {
        self.registry
            .is_read_only()
            .then(|| failed(registry_error_text(&RegistryError::ReadOnly)))
    }

    /// Perfiles de la persona activa, como los ven los ajustes y la página de perfiles.
    pub(super) fn context_rows(&self) -> Vec<ContextRow> {
        self.contexts()
            .iter()
            .map(|context| ContextRow {
                id: context.id,
                nombre: context.name.clone(),
                color: context.color.clone(),
                principal: context.id == MAIN_CONTEXT_ID,
            })
            .collect()
    }

    fn create_context(&mut self, name: &str) -> PageReply {
        if let Some(reply) = self.registry_locked() {
            return reply;
        }
        let result = self.registry.add_context(&self.persona, name);
        if let Ok(context) = &result {
            log::info!("contexto nuevo desde los ajustes: {context}");
        }
        self.finish_registry_change(result)
    }

    fn rename_context(&mut self, context: u32, name: &str) -> PageReply {
        if let Some(reply) = self.registry_locked() {
            return reply;
        }
        let result = self.registry.rename_context(&self.persona, context, name);
        self.finish_registry_change(result)
    }

    /// Borra un perfil: sale de la lista, su ventana se cierra (también si es esta) y sus datos
    /// (cookies y cuentas, historial, marcadores, sesión) se van del disco cuando no quede
    /// ninguna ventana de la persona abierta (`context_window::purge_deleted`).
    fn delete_context(&mut self, context: u32) -> PageReply {
        if let Some(reply) = self.registry_locked() {
            return reply;
        }
        let result = self.registry.remove_context(&self.persona, context);
        if result.is_ok() {
            context_window::mark_deleted(&self.persona_dir, context);
            log::info!("perfil borrado desde los ajustes: {context}");
            if context == self.context {
                // El perfil abierto se borró: se cierran todas sus ventanas.
                self.quit_all();
            } else {
                instance::request_close_named(
                    &self.persona_dir,
                    &context_window::lock_name(context),
                );
            }
        }
        self.finish_registry_change(result)
    }

    /// Renombra a la persona que tiene abierto el navegador.
    fn rename_persona(&mut self, name: &str) -> PageReply {
        if let Some(reply) = self.registry_locked() {
            return reply;
        }
        let result = self.registry.rename_persona(&self.persona, name);
        self.finish_registry_change(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_choices_round_trip() {
        for choice in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
            assert_eq!(choice_of_theme(theme_of_choice(choice)), choice);
        }
        assert_eq!(theme_of_choice(ThemeChoice::System), None);
        assert_eq!(theme_of_choice(ThemeChoice::Dark), Some(Theme::Dark));
    }

    #[test]
    fn name_limit_matches_the_registry() {
        assert_eq!(
            tn_pages::MAX_PROFILE_NAME_CHARS,
            tn_profiles::MAX_NAME_CHARS
        );
    }

    #[test]
    fn host_limit_matches_the_paused_sites_rules() {
        let longest = "a".repeat(tn_pages::MAX_HOST_CHARS);
        assert!(paused_sites::is_valid_host(&longest));
        assert!(!paused_sites::is_valid_host(&format!("{longest}a")));
    }

    #[test]
    fn registry_errors_have_plain_text() {
        for err in [
            RegistryError::ReadOnly,
            RegistryError::NotFound,
            RegistryError::EmptyName,
            RegistryError::Limit,
            RegistryError::MainContext,
        ] {
            assert!(!registry_error_text(&err).is_empty());
        }
        assert!(
            registry_error_text(&RegistryError::Io(std::io::Error::other("x"))).contains("guardar")
        );
    }

    #[test]
    fn failed_reply_carries_only_the_text() {
        assert_eq!(failed("No").to_json(), r#"{"tipo":"error","mensaje":"No"}"#);
    }
}

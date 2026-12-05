//! Gesto nativo del gestor de contraseñas dentro de la aplicación (G8c): la llave de la barra de
//! dirección y su menú, el rellenado y el guardado por gesto.
//!
//! Reglas (`docs/contrasenas.md`, amenazas 6 y 7):
//!
//! - Todo ocurre FUERA de la página, en la interfaz nativa y por un gesto de la persona (clic en
//!   la llave o Alt+Shift+L). Nunca se rellena al cargar.
//! - La llave solo aparece si la página activa tiene un campo de contraseña visible; eso se
//!   averigua una vez por carga, al terminar la navegación, sin sondeo y sin guion permanente.
//! - Lo que toca disco o descifra corre en el hilo de un disparo de `VaultFlow`; aquí solo se
//!   reparten sus resultados. El menú lleva usuario y título, nunca contraseñas.
//! - Con `vault_enabled()` apagado nada de esto es alcanzable: la llave no se muestra y el atajo
//!   no existe.
//! - Los registros solo llevan el hecho y el motivo.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use tn_tabs::TabId;
use tn_vault::{Proveedor, origen_normalizado};
use tn_webview::{CapturedLogin, FillError, LoginForm, LoginWatchEvent, PasskeyEvent};
use zeroize::Zeroizing;

use super::{App, AppEvent, Slot};
use crate::{
    shield, store_worker,
    vault_flow::CLIPBOARD_CLEAR_SECS,
    vault_gesture::{
        self, EMPTY_PASSWORD_TEXT, GestureDone, GestureFail, GestureWork, INSECURE_TEXT,
        MenuAction, SaveMode,
    },
};

/// Lo que recuerda la aplicación entre un paso y otro del gesto.
#[derive(Default)]
pub(super) struct GestureState {
    /// Pestañas cuya página tiene un campo de contraseña visible.
    login_tabs: HashSet<TabId>,
    /// Una cuenta por pestaña que sube con cada navegación: un resultado de otra carga se
    /// descarta.
    epoch: HashMap<TabId, u32>,
    /// Lo leído de la página mientras se decide si se reemplaza. Se borra al soltarlo.
    pending_save: Option<CapturedLogin>,
}

/// Pasos del gesto que llegan por la cola de eventos de la aplicación.
pub enum GestureEvent {
    /// Terminó la búsqueda de campos de contraseña de una carga.
    Scanned {
        tab: TabId,
        epoch: u32,
        /// `None` si el motor no pudo buscar.
        form: Option<LoginForm>,
    },
    /// El vigilante de acceso vio algo en la página de esa carga.
    Watch {
        tab: TabId,
        epoch: u32,
        event: LoginWatchEvent,
    },
    /// La página pide o crea una passkey.
    Passkey { tab: TabId, event: PasskeyEvent },
    /// La pestaña va a la página de autorización de un proveedor.
    Auth {
        tab: TabId,
        provider: Proveedor,
        redirect: Option<String>,
    },
    /// Terminó la lectura de la página para guardar.
    Captured {
        tab: TabId,
        result: Result<CapturedLogin, FillError>,
    },
    /// Terminó el rellenado. `user_only` lleva origen y usuario para intentar solo el usuario si
    /// la página no tenía contraseña a la vista (primer paso de un acceso en dos pasos).
    Filled {
        tab: TabId,
        result: Result<(), FillError>,
        user_only: Option<(String, Zeroizing<String>)>,
    },
    /// Terminó un pedido al hilo de la bóveda (pestaña que lo pidió y resultado).
    Done(u64, GestureDone),
}

impl GestureEvent {
    /// La pestaña a la que se refiere, para atenderlo en su ventana. Un `Done` trae el número
    /// crudo y se resuelve aparte.
    pub(super) fn tab(&self) -> Option<TabId> {
        match self {
            Self::Scanned { tab, .. }
            | Self::Watch { tab, .. }
            | Self::Passkey { tab, .. }
            | Self::Auth { tab, .. }
            | Self::Captured { tab, .. }
            | Self::Filled { tab, .. } => Some(*tab),
            Self::Done(..) => None,
        }
    }
}

/// Aviso corto a la persona (el aviso modal de Windows, el único que existe fuera de la página).
pub(super) fn notify(text: &str) {
    tn_shell::show_notice("TECNO NAV", text);
}

impl App {
    /// Una pestaña empezó o terminó de cargar. Al terminar, y solo si el gestor está encendido y
    /// la página es una dirección apta, se busca una vez si tiene campo de contraseña.
    pub(super) fn gesture_loading_changed(&mut self, id: TabId, loading: bool) {
        if !self.vault_on() {
            return;
        }
        let epoch = {
            let entry = self.gesture.epoch.entry(id).or_insert(0);
            *entry = entry.wrapping_add(1);
            *entry
        };
        if loading {
            // Una navegación nueva: lo que se sabía de la página anterior ya no vale.
            self.gesture.login_tabs.remove(&id);
            self.access_loading_started(id);
            return;
        }
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return;
        };
        let Ok(url) = view.url() else {
            return;
        };
        if !store_worker::is_recordable(&url)
            || shield::is_internal(&url)
            || origen_normalizado(&url).is_none()
        {
            self.gesture.login_tabs.remove(&id);
            self.access_not_apt(id);
            return;
        }
        self.access_loaded(id, epoch);
        self.ask_passkeys_state(id);
    }

    /// Una pestaña se cerró: se olvida lo suyo.
    pub(super) fn gesture_tab_closed(&mut self, id: TabId) {
        self.gesture.login_tabs.remove(&id);
        self.gesture.epoch.remove(&id);
        self.access_tab_closed(id);
        self.passkey_tab_closed(id);
    }

    /// Pone la llave a la vista solo si la pestaña activa tiene un campo de contraseña. Solo
    /// repinta si cambió.
    pub(super) fn refresh_key_button(&mut self) {
        if !self.vault_on() {
            return;
        }
        let show = self
            .strip
            .active_id()
            .is_some_and(|id| self.gesture.login_tabs.contains(&id));
        self.window.set_key_button(show);
    }

    /// Clic en la llave o Alt+Shift+L: pide al hilo de la bóveda las credenciales del origen de
    /// la página activa; el menú se arma cuando llegan.
    pub(super) fn on_key_requested(&mut self) {
        if !self.vault_on() {
            return;
        }
        let Some(id) = self.strip.active_id() else {
            return;
        };
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return;
        };
        let Ok(url) = view.url() else {
            return;
        };
        if shield::is_internal(&url) || !store_worker::is_recordable(&url) {
            return;
        }
        let Some(origin) = origen_normalizado(&url) else {
            notify(INSECURE_TEXT);
            return;
        };
        self.request_gesture(id, GestureWork::Lookup { origin });
    }

    pub(super) fn request_gesture(&mut self, tab: TabId, work: GestureWork) {
        if !self.vault.gesture(tab.get(), work) {
            notify(vault_gesture::fail_text(GestureFail::Internal));
        }
    }

    /// Reparte lo que terminaron los hilos de la bóveda: no se atiende aquí sino como un evento
    /// más, porque mostrar el menú o un diálogo es un bucle modal.
    pub(super) fn forward_gestures(&mut self, done: Vec<(u64, GestureDone)>) {
        for (tab, done) in done {
            self.mailbox
                .post(AppEvent::Gesture(GestureEvent::Done(tab, done)));
        }
    }

    pub(super) fn on_gesture_event(&mut self, event: GestureEvent) {
        match event {
            GestureEvent::Scanned { tab, epoch, form } => {
                if self.gesture.epoch.get(&tab) == Some(&epoch) {
                    if form
                        .as_ref()
                        .is_some_and(|form| form.has_password_field && form.secure)
                    {
                        self.gesture.login_tabs.insert(tab);
                    } else {
                        self.gesture.login_tabs.remove(&tab);
                    }
                    self.access_scanned(tab, epoch, form.as_ref());
                }
            }
            GestureEvent::Watch { tab, epoch, event } => {
                if self.window_of_tab(tab).is_some() {
                    self.on_login_watch(tab, epoch, event);
                }
            }
            GestureEvent::Passkey { tab, event } => {
                if self.window_of_tab(tab).is_some() {
                    self.on_passkey_event(tab, event);
                }
            }
            GestureEvent::Auth {
                tab,
                provider,
                redirect,
            } => self.on_auth_started(tab, provider, redirect),
            GestureEvent::Captured { tab, result } => self.on_captured(tab, result),
            GestureEvent::Filled {
                tab,
                result,
                user_only,
            } => match (result, user_only) {
                (Ok(()), _) => log::info!("boveda: rellenado por gesto"),
                // Sin contraseña a la vista: primer paso de un acceso en dos pasos.
                (Err(FillError::NoFields), Some((origin, user))) if !user.is_empty() => {
                    self.fill_user_only(tab, &origin, &user);
                }
                (Err(error), _) => {
                    log::info!("boveda: rellenado sin efecto ({})", error.reason());
                    notify(vault_gesture::fill_error_text(&error));
                }
            },
            GestureEvent::Done(raw, done) => {
                match (self.find_tab(raw), done) {
                    (Some(tab), done) => self.on_gesture_done(tab, done),
                    // La pestaña que pidió desbloquear se cerró: la bóveda igual quedó abierta
                    // (o no), y lo que iba a seguir no se queda esperando (G12-04).
                    (None, GestureDone::Unlocked) => self.on_unlocked(),
                    (None, GestureDone::UnlockRefused(_)) => self.access_failed(),
                    (None, _) => {}
                }
                // La actividad cambió el plazo de inactividad.
                self.memory_dirty = true;
            }
        }
    }

    /// Suelta (y borra) lo leído de la página para guardar, si había algo.
    pub(super) fn drop_pending_save(&mut self) {
        self.gesture.pending_save = None;
    }

    fn on_gesture_done(&mut self, tab: TabId, done: GestureDone) {
        match done {
            GestureDone::Choices {
                origin,
                open,
                choices,
            } => self.show_key_menu(tab, origin, open, &choices),
            GestureDone::Fill {
                origin,
                user,
                password,
            } => {
                // La bóveda pudo bloquearse mientras el resultado esperaba (por ejemplo, con un
                // aviso modal abierto): no se rellena y el secreto se borra al soltarlo (G11B-11).
                if !self.vault.is_open() {
                    log::info!("boveda: rellenado descartado, la bóveda ya no está abierta");
                    return;
                }
                let Some(Slot::Ready(view)) = self.slots.get(&tab) else {
                    return;
                };
                let mailbox = self.mailbox.clone();
                let user_only = Some((origin.clone(), user.clone()));
                // El origen esperado es el mismo del que salió la lista: si la página cambió
                // mientras tanto, el rellenado no escribe nada.
                view.fill_login(&origin, &user, &password, move |result| {
                    mailbox.post(AppEvent::Gesture(GestureEvent::Filled {
                        tab,
                        result,
                        user_only,
                    }));
                });
            }
            GestureDone::Totp(code) => {
                if !self.copy_secret(&code) {
                    notify(vault_gesture::fail_text(GestureFail::Internal));
                }
            }
            GestureDone::SaveConflict(existing) => self.on_save_conflict(tab, existing),
            GestureDone::Saved { replaced } => {
                self.gesture.pending_save = None;
                self.window_for_tab(tab)
                    .flash(vault_gesture::saved_text(replaced));
            }
            GestureDone::Suggestions {
                origin,
                door,
                choices,
                passkeys,
            } => self.on_suggestions(tab, &origin, door, &choices, &passkeys),
            GestureDone::Passkey { ticket, step } => self.on_passkey_step(ticket, step),
            GestureDone::Code { origin, code } => self.fill_code(tab, &origin, &code),
            GestureDone::Unlocked => self.on_unlocked(),
            GestureDone::UnlockRefused(refusal) => self.on_unlock_refused(tab, refusal),
            GestureDone::Assessed { ticket, verdict } => self.on_assessed(tab, ticket, verdict),
            GestureDone::ProviderAssessed {
                ticket,
                origin,
                provider,
                verdict,
            } => self.on_provider_assessed(tab, ticket, origin, provider, verdict),
            GestureDone::PromptSaved => {
                log::info!("boveda: guardado desde el aviso");
                self.window_for_tab(tab)
                    .flash(vault_gesture::saved_text(false));
            }
            GestureDone::NeverSaved => log::info!("boveda: sitio anotado en «nunca»"),
            GestureDone::Known => self.on_vault_known(tab),
            GestureDone::Failed(fail) => {
                self.gesture.pending_save = None;
                self.access_failed();
                notify(vault_gesture::fail_text(fail));
            }
        }
    }

    /// Escribe solo el usuario (primer paso de un acceso en dos pasos).
    fn fill_user_only(&mut self, tab: TabId, origin: &str, user: &str) {
        let Some(Slot::Ready(view)) = self.slots.get(&tab) else {
            return;
        };
        let mailbox = self.mailbox.clone();
        view.fill_username(origin, user, move |result| {
            mailbox.post(AppEvent::Gesture(GestureEvent::Filled {
                tab,
                result,
                user_only: None,
            }));
        });
    }

    /// Muestra el menú de la llave y atiende lo elegido.
    fn show_key_menu(
        &mut self,
        tab: TabId,
        origin: String,
        open: bool,
        choices: &[vault_gesture::LoginChoice],
    ) {
        let lines = vault_gesture::build_menu(open, choices);
        let entries = vault_gesture::to_shell(&lines);
        let Some(action) = self
            .window
            .pick_key_menu(&entries)
            .and_then(|command| vault_gesture::action_at(&lines, command))
        else {
            return;
        };
        match action {
            MenuAction::OpenManager => self.open_internal(tn_pages::PASSWORDS_URL),
            MenuAction::Unlock => self.unlock_for_menu(tab, origin),
            MenuAction::Save if !open => self.unlock_for_capture(tab),
            MenuAction::Save => self.start_save(tab),
            MenuAction::Fill(id) => self.request_gesture(tab, GestureWork::Fill { id, origin }),
            MenuAction::CopyTotp(id) => {
                self.request_gesture(tab, GestureWork::Totp { id, origin });
            }
        }
    }

    /// "Guardar esta contraseña…": lee los campos de la página activa, solo por este gesto.
    pub(super) fn start_save(&mut self, tab: TabId) {
        let Some(Slot::Ready(view)) = self.slots.get(&tab) else {
            return;
        };
        let mailbox = self.mailbox.clone();
        view.read_login_for_save(move |result| {
            mailbox.post(AppEvent::Gesture(GestureEvent::Captured { tab, result }));
        });
    }

    fn on_captured(&mut self, tab: TabId, result: Result<CapturedLogin, FillError>) {
        let captured = match result {
            Ok(captured) => captured,
            Err(error) => {
                log::info!(
                    "boveda: lectura para guardar sin efecto ({})",
                    error.reason()
                );
                notify(vault_gesture::fill_error_text(&error));
                return;
            }
        };
        if captured.password().is_empty() {
            notify(EMPTY_PASSWORD_TEXT);
            return;
        }
        let work = save_work(&captured, SaveMode::Check);
        self.gesture.pending_save = Some(captured);
        self.request_gesture(tab, work);
    }

    /// Ya hay una credencial del mismo sitio y usuario: se pregunta antes de reemplazarla.
    fn on_save_conflict(&mut self, tab: TabId, existing: u64) {
        let Some(captured) = self.gesture.pending_save.take() else {
            return;
        };
        if !self.window.confirm_replace_password() {
            return;
        }
        let work = save_work(&captured, SaveMode::Replace(existing));
        self.request_gesture(tab, work);
    }

    /// Copia un secreto al portapapeles marcado como privado y arma su vaciado a los 30 s.
    fn copy_secret(&mut self, text: &str) -> bool {
        match self.window.copy_secret_text(text) {
            Some(sequence) => {
                self.clipboard.arm(
                    sequence,
                    Instant::now() + Duration::from_secs(u64::from(CLIPBOARD_CLEAR_SECS)),
                );
                true
            }
            None => false,
        }
    }
}

/// El pedido de guardado con lo leído de la página.
fn save_work(captured: &CapturedLogin, mode: SaveMode) -> GestureWork {
    GestureWork::Save {
        origin: captured.origin().to_owned(),
        user: captured.username().to_owned(),
        password: Zeroizing::new(captured.password().to_owned()),
        mode,
    }
}

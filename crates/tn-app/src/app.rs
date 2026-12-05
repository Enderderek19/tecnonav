//! Controlador del navegador: une el modelo de pestañas, las vistas web y la interfaz.
//!
//! Regla de diseño: ningún callback toca el estado. Los manejadores de la interfaz y de las
//! vistas web solo dejan un [`AppEvent`] en el [`Mailbox`] y piden despertar la ventana. El
//! estado cambia en [`App::drain`], que corre desde el bucle de mensajes con la pila limpia.
//! Así un evento que llega en medio de otra operación nunca encuentra el estado a medias.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

use tn_pages::{InternalPage, PageMessage, PageReply};
use tn_profiles::{Context, DataRoot, MAX_CONTEXTS, Persona, PersonaId, Registry};
use tn_shell::{
    ConnectionMark, ContextChoice, ContextMenuItem, Rect, ShellEvent, ShieldPanel, ShieldState,
    Suggestion, SuggestionKind, TabAudio, TabItem, Theme, Waker, Window,
};
use tn_shield::{Decision, Loaded, Shield};
use tn_tabs::{
    DEFAULT_CONTEXT, MemoryAction, MemoryPressure, MemorySettings, OpenPosition, SessionSet, Tab,
    TabId, TabMemoryInfo, TabStrip, ViewState, effective_settings, next_check_in, plan_memory,
};
use tn_webview::{
    ContextMenuRequest, Environment, NewWindowRequest, ProcessFailure, RequestDecision, UiEvent,
    WebView, WebViewEvent,
};

mod acceso_flow;
mod ajustes_flow;
mod descargas_flow;
mod gesto_flow;
mod grupos_flow;
mod iconos_archivo_flow;
mod importar_flow;
mod imprimir_flow;
mod interfaz_flow;
mod menu_flow;
mod noche_flow;
mod ortografia_flow;
mod passkey_flow;
mod passwords_flow;
mod perfiles_flow;
mod permisos_flow;
mod pip_flow;
mod push_flow;
mod sitio_flow;
mod ventanas_flow;

use self::gesto_flow::{GestureEvent, GestureState};
use self::pip_flow::{FrameSweep, PipStep};
use self::ventanas_flow::WindowState;
pub use self::ventanas_flow::{WinId, WindowFactory};
use crate::{
    address, context_window, crash_page, error_page,
    favicon_cache::{self, FaviconCache},
    importer::Importer,
    instance::InstanceLock,
    page_icons,
    private_window::{self, PrivateKind},
    session_file, settings,
    shield::{self, Exceptions},
    shortcuts::{self, Command},
    store_worker::{self, BarEdit, PageJob, PageTicket, ProfileLabel, StoreEvent, StoreWorker},
    tor::TorStatus,
    vault_flow::{self, ClipboardGuard, VaultFlow},
};

thread_local! {
    /// Presión de memoria del equipo en la última revisión de la política. Solo la toca el
    /// hilo de la interfaz.
    static MEMORY_PRESSURE: Cell<MemoryPressure> = const { Cell::new(MemoryPressure::Normal) };
    /// Aún no hubo un primer repaso de `drain`: el botón del escudo se pinta aunque no haya
    /// eventos.
    static FIRST_DRAIN: Cell<bool> = const { Cell::new(true) };
}

const APP_NAME: &str = "TECNO NAV";
/// Color del selector cuando el del contexto no se entiende: teal de la marca.
const BRAND_TEAL: u32 = 0x59C7CF;

/// `#RRGGBB` a `0xRRGGBB`. El archivo de personas se puede editar a mano: otra forma es `None`.
pub(crate) fn parse_color(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}
/// La revisión de memoria nunca se programa más seguido que esto.
const MIN_MEMORY_CHECK: Duration = Duration::from_secs(1);
/// Sin cambios de sesión durante este tiempo, se escribe a disco.
const SESSION_QUIET: Duration = Duration::from_secs(3);
/// Aunque la sesión no pare de cambiar, se escribe al menos con esta frecuencia.
const SESSION_MAX_WAIT: Duration = Duration::from_secs(30);

/// Un evento o un repaso completo que tarda más que esto se registra como lento.
const SLOW_EVENT: Duration = Duration::from_millis(250);

/// Algo que pasó y que el controlador debe atender.
pub enum AppEvent {
    Shell(ShellEvent),
    Web(TabId, WebViewEvent),
    /// Terminó la creación asíncrona del entorno de WebView2.
    EnvironmentCreated(tn_webview::Result<Environment>),
    ViewCreated(TabId, tn_webview::Result<WebView>),
    /// Terminó el intento de suspender la vista de una pestaña.
    Suspended(TabId, tn_webview::Result<bool>),
    /// Un paso del video flotante (ver `pip_flow`).
    Pip(PipStep),
    Command(Command),
    /// Terminó el borrado de las contraseñas del motor pedido desde la página de contraseñas:
    /// pestaña que lo pidió y si salió bien.
    PasswordsCleared(TabId, bool),
    /// Un paso del gesto nativo del gestor de contraseñas (ver `gesto_flow`).
    Gesture(GestureEvent),
    /// Algo de la interfaz propia de la página: menú, aviso, búsqueda, estado, zoom (ver
    /// `interfaz_flow`).
    Ui(TabId, UiEvent),
    /// El menú de la página, con las sugerencias de ortografía que se le pidieron a Windows (ver
    /// `ortografia_flow`).
    PageMenu(TabId, Box<ContextMenuRequest>, Vec<String>),
    /// Windows no pudo abrir o mostrar una descarga: qué decirle a la persona (ver
    /// `descargas_flow`).
    DownloadNotice(&'static str),
    /// Terminó un trabajo de impresión (ver `imprimir_flow`).
    PrintDone(imprimir_flow::PrintResult),
    /// Algo que pasó en la ventana `WinId`: antes de atenderlo, esa ventana pasa a ser la
    /// actual (ver `ventanas_flow`). Lo dejan los manejadores de cada ventana.
    In(WinId, Box<AppEvent>),
    /// Permisos de un sitio o borrado de datos de navegación (ver `sitio_flow`).
    Site(sitio_flow::SiteEvent),
    /// Atajo de teclado con el foco dentro de la página de la pestaña: la orden se atiende en
    /// la ventana de esa pestaña.
    TabCommand(TabId, Command),
    /// Un paso de los avisos push de las páginas (ver `push_flow`).
    Push(push_flow::PushStep),
}

impl AppEvent {
    /// La pestaña a la que se refiere el evento, si es de una (para atenderlo en su ventana).
    /// Un `Done` del gesto trae el número crudo de la pestaña y se resuelve aparte.
    fn tab(&self) -> Option<TabId> {
        match self {
            Self::Web(id, _)
            | Self::ViewCreated(id, _)
            | Self::Suspended(id, _)
            | Self::PasswordsCleared(id, _)
            | Self::Ui(id, _)
            | Self::PageMenu(id, _, _)
            | Self::TabCommand(id, _) => Some(*id),
            Self::Pip(step) => Some(step.tab()),
            Self::Site(event) => Some(event.tab()),
            Self::Gesture(event) => event.tab(),
            Self::Push(step) => Some(step.tab()),
            _ => None,
        }
    }
}

/// Nombre corto del tipo de evento, solo para el registro: nunca incluye datos de la página.
fn event_kind(event: &AppEvent) -> &'static str {
    match event {
        AppEvent::Shell(_) => "interfaz",
        AppEvent::Web(..) => "vista",
        AppEvent::EnvironmentCreated(_) => "entorno",
        AppEvent::ViewCreated(..) => "vista-creada",
        AppEvent::Suspended(..) => "suspendida",
        AppEvent::Pip(_) => "video-flotante",
        AppEvent::Command(_) => "orden",
        AppEvent::PasswordsCleared(..) => "contrasenas-borradas",
        AppEvent::Gesture(_) => "gesto-contrasenas",
        AppEvent::Ui(..) => "interfaz-de-pagina",
        AppEvent::PageMenu(..) => "menu-de-pagina",
        AppEvent::DownloadNotice(_) => "aviso-de-descarga",
        AppEvent::PrintDone(_) => "impresion",
        AppEvent::Site(_) => "datos-del-sitio",
        AppEvent::In(..) => "ventana",
        AppEvent::TabCommand(..) => "orden-de-pestana",
        AppEvent::Push(_) => "push",
    }
}

/// Nombre de la variante de un evento de la interfaz, sin sus datos (que pueden traer
/// direcciones o títulos). Para registrar qué evento fue lento.
fn shell_event_name(event: &ShellEvent) -> &'static str {
    match event {
        ShellEvent::Activated => "Activated",
        ShellEvent::AddressEditCancelled => "AddressEditCancelled",
        ShellEvent::AddressEdited(..) => "AddressEdited",
        ShellEvent::AddressSubmitted(..) => "AddressSubmitted",
        ShellEvent::BackRequested => "BackRequested",
        ShellEvent::BookmarkActivated(..) => "BookmarkActivated",
        ShellEvent::BookmarkAddCurrentRequested { .. } => "BookmarkAddCurrentRequested",
        ShellEvent::BookmarkEdited { .. } => "BookmarkEdited",
        ShellEvent::BookmarkFolderCreated { .. } => "BookmarkFolderCreated",
        ShellEvent::BookmarkFolderRequested(..) => "BookmarkFolderRequested",
        ShellEvent::BookmarkManagerRequested => "BookmarkManagerRequested",
        ShellEvent::BookmarkMoved { .. } => "BookmarkMoved",
        ShellEvent::BookmarkOpenAll(..) => "BookmarkOpenAll",
        ShellEvent::BookmarkOpenInBackground(..) => "BookmarkOpenInBackground",
        ShellEvent::BookmarkOpenNewTab(..) => "BookmarkOpenNewTab",
        ShellEvent::BookmarkOverflowRequested => "BookmarkOverflowRequested",
        ShellEvent::BookmarkRemoveRequested(..) => "BookmarkRemoveRequested",
        ShellEvent::BookmarkRenamed { .. } => "BookmarkRenamed",
        ShellEvent::BookmarkSaveTabsRequested { .. } => "BookmarkSaveTabsRequested",
        ShellEvent::BookmarkSortRequested(..) => "BookmarkSortRequested",
        ShellEvent::BookmarksBarToggleRequested => "BookmarksBarToggleRequested",
        ShellEvent::ContentRectChanged(..) => "ContentRectChanged",
        ShellEvent::ContextMenuRequested => "ContextMenuRequested",
        ShellEvent::Find(..) => "Find",
        ShellEvent::MainMenuRequested => "MainMenuRequested",
        ShellEvent::ForwardRequested => "ForwardRequested",
        ShellEvent::Moved => "Moved",
        ShellEvent::NewTabRequested => "NewTabRequested",
        ShellEvent::OpenRequested(..) => "OpenRequested",
        ShellEvent::FrontRequested => "FrontRequested",
        ShellEvent::PersonaChosen { .. } => "PersonaChosen",
        ShellEvent::PermissionAnswered(..) => "PermissionAnswered",
        ShellEvent::SaveAnswered(..) => "SaveAnswered",
        ShellEvent::FieldPicked(..) => "FieldPicked",
        ShellEvent::KeyRequested => "KeyRequested",
        ShellEvent::PictureInPictureRequested => "PictureInPictureRequested",
        ShellEvent::DownloadAction { .. } => "DownloadAction",
        ShellEvent::ReloadRequested => "ReloadRequested",
        ShellEvent::SaveDue => "SaveDue",
        ShellEvent::SessionEnding => "SessionEnding",
        ShellEvent::SessionLocked => "SessionLocked",
        ShellEvent::ShieldPanelRequested => "ShieldPanelRequested",
        ShellEvent::ShieldToggleRequested => "ShieldToggleRequested",
        ShellEvent::SitePermissionToggled(_) => "SitePermissionToggled",
        ShellEvent::StopRequested => "StopRequested",
        ShellEvent::TabCloseOthersRequested(..) => "TabCloseOthersRequested",
        ShellEvent::TabCloseRequested(..) => "TabCloseRequested",
        ShellEvent::TabCloseRightRequested(..) => "TabCloseRightRequested",
        ShellEvent::TabDuplicateRequested(..) => "TabDuplicateRequested",
        ShellEvent::TabNewRightRequested(..) => "TabNewRightRequested",
        ShellEvent::TabReloadRequested(..) => "TabReloadRequested",
        ShellEvent::ReopenClosedTabRequested => "ReopenClosedTabRequested",
        ShellEvent::TabMoved { .. } => "TabMoved",
        ShellEvent::TabMoveToNewWindowRequested(..) => "TabMoveToNewWindowRequested",
        ShellEvent::TabDraggedOut { .. } => "TabDraggedOut",
        ShellEvent::Destroyed => "Destroyed",
        ShellEvent::CloseAllRequested => "CloseAllRequested",
        ShellEvent::TabNewGroupRequested(..) => "TabNewGroupRequested",
        ShellEvent::TabAddToGroupRequested { .. } => "TabAddToGroupRequested",
        ShellEvent::TabRemoveFromGroupRequested(..) => "TabRemoveFromGroupRequested",
        ShellEvent::GroupToggleRequested(..) => "GroupToggleRequested",
        ShellEvent::GroupMoved { .. } => "GroupMoved",
        ShellEvent::GroupRenameRequested { .. } => "GroupRenameRequested",
        ShellEvent::GroupColorRequested { .. } => "GroupColorRequested",
        ShellEvent::GroupNewTabRequested(..) => "GroupNewTabRequested",
        ShellEvent::GroupUngroupRequested(..) => "GroupUngroupRequested",
        ShellEvent::GroupCloseRequested(..) => "GroupCloseRequested",
        ShellEvent::TabMuteToggled(..) => "TabMuteToggled",
        ShellEvent::TabPinRequested { .. } => "TabPinRequested",
        ShellEvent::TabSelected(..) => "TabSelected",
        ShellEvent::ThemeApplied(..) => "ThemeApplied",
        ShellEvent::ThemeToggleRequested => "ThemeToggleRequested",
        ShellEvent::Tick => "Tick",
        ShellEvent::Wake => "Wake",
        ShellEvent::WindowMinimized(..) => "WindowMinimized",
        ShellEvent::ZoomResetRequested => "ZoomResetRequested",
    }
}

/// Cola de eventos pendientes. Se clona para cada callback.
#[derive(Clone)]
pub struct Mailbox {
    queue: Rc<RefCell<VecDeque<AppEvent>>>,
    /// Desde cuándo hay un `WM_WAKE` en camino que aún no drenó la cola (`None`: ninguno).
    /// Mientras esté encendida, `post` no pide otro: N eventos seguidos dan un solo despertar.
    /// Si lleva más de [`WAKE_STALE`] encendida, el despertar se da por perdido y se repite.
    wake_pending: Rc<Cell<Option<Instant>>>,
    /// Llegó un `WM_WAKE` con la aplicación ocupada (bombeo anidado dentro de un repaso o del
    /// arranque) y no se atendió. Se resuelve al soltar la aplicación, en [`Mailbox::settle`].
    missed: Rc<Cell<bool>>,
}

/// Tiempo de cada llamada al motor dentro de `sync_active`. Solo mide y registra: si el total
/// pasa de [`SLOW_EVENT`], deja un aviso con los milisegundos de cada una (sin direcciones ni
/// títulos).
#[derive(Default)]
struct EngineTimes(Vec<(&'static str, Duration)>);

impl EngineTimes {
    fn time<T>(&mut self, name: &'static str, call: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = call();
        self.0.push((name, start.elapsed()));
        result
    }

    fn detail(&self) -> String {
        let parts: Vec<String> = self
            .0
            .iter()
            .map(|(name, took)| format!("{name}={}", took.as_millis()))
            .collect();
        parts.join(" ")
    }

    fn report(&self) {
        let total: Duration = self.0.iter().map(|(_, took)| *took).sum();
        if total > SLOW_EVENT {
            log::warn!(
                "llamadas lentas al motor al cambiar de pestaña: total_ms={} {}",
                total.as_millis(),
                self.detail()
            );
        }
    }
}

/// Una pestaña oculta que lleva más de esto cargando deja de estar protegida de la política de
/// memoria: una carga que nunca termina no puede retener su memoria para siempre.
const LOADING_PROTECTION_MAX: Duration = Duration::from_secs(60);

/// Una pestaña que lleva esto cargando se revisa una vez ([`tn_webview::WebView::check_loading`]):
/// se apaga el giro si el motor no avisó el fin y se cura un service worker trabado. Sin ella,
/// la revisión solo llega con un evento de la página o al activar la pestaña.
const LOAD_CHECK_AFTER: Duration = Duration::from_secs(10);

/// Da el foco de teclado a la página, salvo que la ventana no tenga el primer plano: tomar el
/// foco la activaría y se lo quitaría a lo que la persona esté usando (una ventana abierta en
/// segundo plano, por ejemplo). En ese caso queda pendiente hasta [`ShellEvent::Activated`].
fn focus_page(window: &Window, pending: &Cell<bool>, view: &WebView) -> tn_webview::Result<()> {
    if window.is_foreground() {
        pending.set(false);
        view.focus()
    } else {
        pending.set(true);
        Ok(())
    }
}

/// Tope de pestañas que otras instancias pueden abrir por [`HANDOFF_WINDOW`]. Una persona no
/// abre tantas con clics; un proceso que inunda el canal no agota la memoria.
const HANDOFF_TABS_PER_WINDOW: usize = 100;
const HANDOFF_WINDOW: Duration = Duration::from_secs(60);

/// Cuántas de `wanted` pestañas se pueden abrir con el cupo `(desde, usadas)` en `now`, y el
/// cupo que queda.
fn handoff_allowance(
    budget: (Instant, usize),
    now: Instant,
    wanted: usize,
) -> (usize, (Instant, usize)) {
    let (since, used) = if now.duration_since(budget.0) >= HANDOFF_WINDOW {
        (now, 0)
    } else {
        budget
    };
    let allowed = wanted.min(HANDOFF_TABS_PER_WINDOW.saturating_sub(used));
    (allowed, (since, used + allowed))
}

/// Fondo de la vista bajo las páginas (`0xRRGGBB`): el blanco que esperan las páginas web.
const PAGE_BACKGROUND: u32 = 0xFF_FF_FF;

/// Si una pestaña que carga se protege de la política de memoria. Solo la activa o la que lleva
/// poco cargando; una oculta con más de [`LOADING_PROTECTION_MAX`] cargando ya no.
fn loading_protects(loading: bool, loading_for: Duration, hidden: bool) -> bool {
    loading && !(hidden && loading_for > LOADING_PROTECTION_MAX)
}

/// Un despertar pendiente por más tiempo que esto se da por perdido y se vuelve a pedir.
const WAKE_STALE: Duration = Duration::from_secs(2);

/// Qué debe hacer `post` respecto del despertar.
#[derive(Debug, PartialEq, Eq)]
enum WakeDecision {
    /// Ya hay un despertar reciente en camino.
    Wait,
    /// No hay despertar pendiente: pedir uno.
    Request,
    /// La bandera lleva demasiado encendida (milisegundos): pedir otro.
    Resend(u128),
}

/// Lógica pura de `Mailbox::post`: decide según desde cuándo está encendida la bandera.
fn wake_decision(pending_since: Option<Instant>, now: Instant) -> WakeDecision {
    match pending_since {
        None => WakeDecision::Request,
        Some(since) => {
            let age = now.saturating_duration_since(since);
            if age > WAKE_STALE {
                WakeDecision::Resend(age.as_millis())
            } else {
                WakeDecision::Wait
            }
        }
    }
}

thread_local! {
    /// Ya se registró un despertar reenviado por aplicación ocupada en esta sesión.
    static BUSY_REWAKE_LOGGED: Cell<bool> = const { Cell::new(false) };
}

impl Mailbox {
    /// Buzón de toda la aplicación: lo atiende el controlador, que despierta por cualquier
    /// ventana viva (ver [`tn_shell::wake_any`]).
    pub fn new() -> Self {
        Self {
            queue: Rc::new(RefCell::new(VecDeque::new())),
            wake_pending: Rc::new(Cell::new(None)),
            missed: Rc::new(Cell::new(false)),
        }
    }

    /// Deja un evento en la cola y, si no hay ya un despertar pendiente, lo pide a la ventana.
    pub fn post(&self, event: AppEvent) {
        self.queue.borrow_mut().push_back(event);
        let now = Instant::now();
        match wake_decision(self.wake_pending.get(), now) {
            WakeDecision::Wait => return,
            WakeDecision::Request => {}
            WakeDecision::Resend(ms) => log::warn!("despertador reenviado tras {ms} ms"),
        }
        self.wake_pending.set(Some(now));
        tn_shell::wake_any();
    }

    /// Pide otro despertar sin importar la bandera: el anterior llegó pero no se pudo atender, o
    /// iba dirigido a una ventana que se destruyó antes de recibirlo (un `WM_WAKE` pendiente en
    /// la cola de una ventana destruida se pierde).
    pub fn rewake(&self) {
        self.wake_pending.set(Some(Instant::now()));
        tn_shell::wake_any();
    }

    /// El despertar llegó con la aplicación ocupada. No se reenvía aquí: dentro de un bombeo
    /// anidado el nuevo `WM_WAKE` volvería a llegar ocupado y giraría en vacío. Se anota y lo
    /// resuelve [`Mailbox::settle`] al soltar la aplicación. Se registra una vez por sesión.
    pub fn rewake_busy(&self) {
        if !BUSY_REWAKE_LOGGED.with(|logged| logged.replace(true)) {
            log::warn!("despertar reenviado: aplicación ocupada");
        }
        self.missed.set(true);
    }

    /// Se llama al soltar la aplicación (fin de un repaso o del arranque). Si quedan eventos,
    /// pide otro despertar. Si no quedan, baja la bandera (se haya perdido un `WM_WAKE` o no):
    /// si no, el siguiente `post` esperaría [`WAKE_STALE`] creyendo que hay uno en camino.
    pub fn settle(&self) {
        self.missed.set(false);
        if self.has_pending() {
            self.rewake();
        } else {
            // Cola vacía: no queda despertar útil en camino, haya habido `missed` o no.
            self.wake_pending.set(None);
        }
    }

    /// Quedan eventos sin atender en la cola.
    fn has_pending(&self) -> bool {
        !self.queue.borrow().is_empty()
    }

    /// Baja la bandera de despertar pendiente. Se llama ANTES de vaciar la cola: un evento
    /// que llegue mientras se drena enciende la bandera y pide otro despertar, así ninguno
    /// se pierde.
    fn begin_drain(&self) {
        self.wake_pending.set(None);
    }

    fn take(&self) -> Option<AppEvent> {
        self.queue.borrow_mut().pop_front()
    }
}

/// Cómo volver a revisar las listas del escudo con el navegador abierto (R5). Sin esto, una
/// sesión de días se quedaba con las listas del arranque.
pub struct ShieldRefresh {
    /// Cada cuánto se revisan.
    pub every: Duration,
    /// Lanza la revisión en un hilo de un disparo; entrega motores solo si algo cambió.
    pub start: Box<dyn Fn() -> Receiver<Loaded>>,
}

/// Carpetas y archivos que usa el controlador.
pub struct AppPaths {
    pub session: PathBuf,
    /// `ajustes.json` del equipo (tema y pestañas).
    pub settings: PathBuf,
    /// `ajustes.json` de la persona (sitios con el bloqueo de anuncios en pausa).
    pub persona_settings: PathBuf,
    /// Carpeta de datos de WebView2 de la persona.
    pub webview_data: PathBuf,
    /// Carpeta con los archivos de las páginas internas.
    pub internal_pages: PathBuf,
    /// Base de la persona (historial, marcadores).
    pub store: PathBuf,
}

/// La persona que abre la ventana: sus archivos y el registro de personas con sus contextos.
pub struct AppPersona {
    pub paths: AppPaths,
    pub registry: Registry,
    /// Persona abierta; debe estar en `registry`.
    pub id: PersonaId,
    /// Carpeta de datos, para releer `personas.json`.
    pub root: DataRoot,
    /// Carpeta de la persona.
    pub dir: PathBuf,
    /// Contexto de esta ventana: todas sus pestañas son de él. Cada contexto tiene su ventana.
    pub context: u32,
    /// Candado de la ventana de este contexto; se suelta al cerrar el controlador.
    pub lock: Option<InstanceLock>,
    /// Ventana privada: nada de lo navegado se guarda (ver `private_window`).
    pub private: Option<PrivateKind>,
}

/// Avance de la conexión de la ventana con Tor: lo manda el hilo que lee a Tor.
struct TorLink {
    events: Receiver<TorStatus>,
    status: TorStatus,
}

/// Vista web de una pestaña. Una pestaña sin entrada no tiene vista: nunca se cargó o se
/// descargó para ahorrar memoria, y se crea al activarla.
enum Slot {
    /// WebView2 la está creando. `url` es adónde navegar cuando esté lista; `request` es la
    /// ventana emergente que esta vista debe recibir.
    Creating {
        url: String,
        request: Option<NewWindowRequest>,
    },
    Ready(WebView),
}

/// Espera del guardado de la sesión: junta los cambios seguidos en una sola escritura.
///
/// Lógica pura (no lee el reloj): quien la usa entrega el instante de cada cambio, arma un
/// temporizador de un disparo con el plazo que devuelve [`SaveDebounce::change`] y, al vencer,
/// pregunta con [`SaveDebounce::take_due`] si hay algo que escribir.
#[derive(Debug, Default)]
struct SaveDebounce {
    /// Instante del primer cambio aún sin escribir.
    first_change: Option<Instant>,
}

impl SaveDebounce {
    /// Anota un cambio en `now` y devuelve en cuánto debe vencer el temporizador: la espera
    /// de calma, acortada para no pasar de [`SESSION_MAX_WAIT`] desde el primer cambio.
    fn change(&mut self, now: Instant) -> Duration {
        let first = *self.first_change.get_or_insert(now);
        let waited = now.saturating_duration_since(first);
        SESSION_QUIET.min(SESSION_MAX_WAIT.saturating_sub(waited))
    }

    /// Hay cambios sin escribir. Al devolver `true` los da por escritos.
    fn take_due(&mut self) -> bool {
        self.first_change.take().is_some()
    }
}

/// Cuánto falta para suspender la pestaña activa con la ventana minimizada. `Some(ZERO)` es
/// "ya"; `None`, que no hay nada que suspender (sin vista viva, protegida o ya rechazada).
fn minimized_suspend_wait(
    suspend_after: Duration,
    state: ViewState,
    protected: bool,
    refused: bool,
    minimized_for: Duration,
) -> Option<Duration> {
    if state != ViewState::Live || protected || refused {
        return None;
    }
    Some(suspend_after.saturating_sub(minimized_for))
}

pub struct App {
    // Ventana actual. Las demás esperan en `parked` y `activate_window` las intercambia (ver
    // `ventanas_flow`): estos campos son los de la ventana por la que va el evento en curso.
    window: Rc<Window>,
    /// Entorno de WebView2. `None` mientras se crea (la ventana ya se ve) o se recrea.
    environment: Option<Environment>,
    /// Argumentos del motor con que se crea el entorno (también al recrearlo).
    engine_args: String,
    /// Pestañas cuya vista espera a que llegue el entorno.
    awaiting_environment: Vec<TabId>,
    /// El entorno que se está creando reemplaza a uno caído (no es el primero del arranque).
    recovering: bool,
    /// Falló el primer entorno: el arranque no puede seguir. `main` lo convierte en error.
    startup_error: Option<String>,
    mailbox: Mailbox,
    paths: AppPaths,
    /// Personas y contextos (`personas.json`). Cada contexto de la persona abierta es un perfil
    /// de WebView2 dentro de su entorno.
    registry: Registry,
    persona: PersonaId,
    root: DataRoot,
    persona_dir: PathBuf,
    /// Contexto de esta ventana.
    context: u32,
    window_lock: Option<InstanceLock>,
    /// Candado de la carpeta de datos (la ventana principal del equipo), si esta ventana lo
    /// tiene. Se anota en él la ventana al frente.
    main_lock: Rc<RefCell<Option<InstanceLock>>>,
    /// Número de la ventana actual.
    win_id: WinId,
    /// Las demás ventanas del perfil.
    parked: Vec<WindowState>,
    next_win_id: WinId,
    /// Ventanas cerradas que Ctrl+Shift+T puede reabrir (ver `ventanas_flow.rs`).
    closed_windows: Vec<ventanas_flow::ClosedWindow>,
    /// Cómo se crea una ventana nueva (lo entrega `main`).
    window_factory: Option<WindowFactory>,
    /// Última ventana que se usó (la que otra instancia trae al frente) y si ya está anotada.
    front_win: WinId,
    front_published: bool,
    /// Posición de la última ventana abierta, para abrir las siguientes en cascada.
    last_bounds: Option<tn_shell::WindowBounds>,
    /// La sesión se guardó entera al salir: cerrar las ventanas una a una ya no la cambia.
    session_frozen: bool,
    /// Ventana que pidió las últimas sugerencias de la barra de direcciones.
    suggest_win: WinId,
    strip: TabStrip,
    slots: HashMap<TabId, Slot>,
    icons: HashMap<TabId, Rc<[u8]>>,
    /// Íconos por servidor para las sugerencias de la barra de dirección.
    favicon_cache: FaviconCache,
    /// Servidores cuyo ícono guardado ya se pidió a la base en esta sesión (con o sin
    /// respuesta): no se vuelven a pedir.
    favicons_asked: HashSet<String>,
    content: Rect,
    /// La página activa pidió pantalla completa (video).
    page_fullscreen: bool,
    /// El usuario pidió pantalla completa con F11.
    user_fullscreen: bool,
    /// Hubo un cambio de sesión desde el último repaso de `drain`.
    session_dirty: bool,
    /// Huella del último texto de sesión mandado a escribir: uno idéntico (volver a la misma
    /// pestaña, la misma dirección) no se vuelve a escribir en disco.
    session_written: Option<u64>,
    /// Espera del guardado de la sesión.
    save_debounce: SaveDebounce,
    /// Desde cuándo la ventana está minimizada. La pestaña activa cuenta como oculta desde
    /// entonces: la política puede suspenderla (ver `run_memory_policy`).
    minimized_since: Option<Instant>,
    /// El próximo cambio de tema lo pidió el usuario: hay que guardarlo como su preferencia.
    theme_chosen_by_user: bool,
    /// Tema que la persona eligió (`None`: seguir al de Windows). Lo muestra la página de
    /// ajustes.
    theme_pref: Option<Theme>,

    // Memoria.
    memory: MemorySettings,
    /// Hay que revisar qué pestañas suspender o descargar.
    memory_dirty: bool,
    /// Avisos push de las páginas; `None` en ventanas privadas (ver `push_flow`).
    push: Option<push_flow::PushFlow>,
    /// Desde cuándo cada pestaña no es la activa.
    hidden_since: HashMap<TabId, Instant>,
    /// Llamadas al motor del último cambio de pestaña, para explicar un evento lento.
    last_times: EngineTimes,
    suspended: HashSet<TabId>,
    /// WebView2 no quiso suspenderlas. No se vuelve a pedir hasta que se activen o naveguen.
    suspend_refused: HashSet<TabId>,
    audible: HashSet<TabId>,
    /// Pestañas que la persona silenció con su bocina. Sobrevive a que la vista se suelte y se
    /// recree (pestaña suspendida o descartada).
    muted: HashSet<TabId>,
    /// Pestañas con un video flotante abierto, según la última pregunta a su página, y hasta
    /// cuándo vale esa respuesta (ver `pip_flow::PIP_RECHECK`).
    pip_until: HashMap<TabId, Instant>,
    /// Pestañas cuya página aún no responde si tiene un video flotante, y desde cuándo.
    pip_checking: HashMap<TabId, Instant>,
    /// Pestañas donde el botón abrió el video flotante en un marco de otro origen: la
    /// pregunta de la política revisa también sus marcos.
    pip_in_frame: HashSet<TabId>,
    /// Revisión en curso de los marcos de otro origen de una pestaña.
    pip_sweep: Option<FrameSweep>,
    /// Desde cuándo carga cada pestaña que está cargando (límite de la protección, ver
    /// [`loading_protects`]).
    loading_since: HashMap<TabId, Instant>,
    /// Pestañas cuya carga en curso ya se revisó a los [`LOAD_CHECK_AFTER`].
    load_checked: HashSet<TabId>,
    /// Pestañas abiertas por otra instancia en la ventana de tiempo actual (ver
    /// [`HANDOFF_TABS_PER_WINDOW`]).
    handoff_budget: (Instant, usize),
    /// Se quiso dar el foco a la página sin tener la ventana el primer plano; se da al
    /// activarse (ver [`focus_page`]).
    page_focus_pending: Cell<bool>,
    /// Pestañas cuya página ya se avisó como sin respuesta. Se limpia al navegar.
    unresponsive: HashSet<TabId>,

    // Escudo. Lo comparten los filtros y guardianes de todas las vistas; ellos solo lo leen y
    // con `try_borrow`: si alguna vez lo encuentran ocupado, dejan pasar en vez de fallar.
    shield: Rc<RefCell<Shield>>,
    /// Motores que llegan del hilo de listas (primero la caché, luego lo recién bajado).
    shield_updates: Option<Receiver<Loaded>>,
    /// Ventana privada con Tor: cómo va la conexión (ver `tor`).
    tor: Option<TorLink>,
    shield_refresh: ShieldRefresh,
    /// Cuándo toca la próxima revisión de listas. Va en el temporizador de la política de
    /// memoria: no hay uno propio.
    next_list_check: Instant,
    /// Dirección que el escudo detuvo en cada pestaña que muestra la página de aviso.
    blocked: HashMap<TabId, String>,
    /// Sitios que la persona decidió abrir pese al aviso. Valen hasta cerrar el navegador.
    allowed_hosts: Rc<RefCell<HashSet<String>>>,
    /// Sitios con el bloqueo de anuncios en pausa.
    paused_hosts: Rc<RefCell<HashSet<String>>>,
    /// Sube al instalar reglas nuevas o pausar un sitio: cambia la clave del guion de
    /// documento de cada vista, que así se vuelve a armar en la siguiente navegación.
    script_generation: Rc<Cell<u64>>,
    /// Peticiones detenidas en la página actual de cada pestaña.
    blocked_counts: Rc<RefCell<HashMap<TabId, u32>>>,
    /// Total de peticiones detenidas (las que cuentan) desde que se abrió el navegador, sumando
    /// todas las pestañas. No se reinicia al navegar; vive solo en memoria. Lo muestra la nueva
    /// pestaña.
    blocked_total: Rc<Cell<u64>>,
    /// Algún contador cambió desde el último repaso. Los filtros despiertan la ventana solo al
    /// encenderlo: una página con cien anuncios no deja cien avisos en la cola.
    shield_dirty: Rc<Cell<bool>>,
    /// Parte de `blocked_total` ya entregada a la base para el total de la persona.
    blocked_saved: u64,
    /// Pestaña para la que está abierto el panel del escudo; al cambiar de pestaña se cierra.
    shield_panel_tab: Option<TabId>,
    /// Permisos ya contestados en el sitio de esa pestaña, para el panel del escudo (ver
    /// `sitio_flow.rs`).
    site_permissions: Option<(TabId, Vec<tn_webview::SitePermission>)>,
    /// Permisos que una página pidió y esperan la respuesta del aviso (ver `permisos_flow.rs`).
    permission: Option<permisos_flow::PendingPermission>,
    /// Sitios que pueden abrir ventanas emergentes sin un clic (se guardan en los ajustes de la
    /// persona) y sitios a los que se les dijo «Bloquear» (hasta cerrar el navegador).
    popup_hosts: HashSet<String>,
    popup_blocked: HashSet<String>,
    /// Búsqueda en la página, avisos de página y demás de la interfaz propia (ver
    /// `interfaz_flow.rs`).
    interfaz: interfaz_flow::Interfaz,
    /// Descargas de la sesión de esta ventana, solo en memoria (ver `descargas_flow.rs`).
    downloads: descargas_flow::Downloads,
    /// Carpeta de descargas y si se pregunta dónde guardar (de todas las ventanas).
    download_prefs: descargas_flow::DownloadPrefs,
    /// Si TECNO NAV es el navegador de Windows (ver `ajustes_flow`).
    default_browser: ajustes_flow::DefaultBrowser,
    /// Iconos de Windows de los tipos de archivo que se descargan.
    file_icons: iconos_archivo_flow::FileIcons,
    waker: Waker,
    /// Versión nueva que dejó lista la consulta de actualización (ver `update`).
    update_ready: Option<std::sync::mpsc::Receiver<crate::update::UpdateEvent>>,

    // Historial y sugerencias.
    store: StoreWorker,
    /// Gestor de contraseñas: su propio controlador y su propia conexión a la base (ver
    /// `vault_flow.rs`). Apagado de fábrica (función de cargo `boveda`).
    vault: VaultFlow,
    /// Gesto nativo del gestor: qué pestañas piden contraseña y lo que espera una decisión.
    gesture: GestureState,
    /// Acceso en las páginas: vigilante, panel junto al campo y aviso de guardar.
    access: acceso_flow::AccessState,
    /// Passkeys de la bóveda que las páginas piden o crean.
    passkeys: passkey_flow::PasskeyState,
    /// Lo que el gestor copió al portapapeles y cuándo se vacía.
    clipboard: ClipboardGuard,
    /// Importación desde Brave y Chrome: su hilo de un disparo lee los archivos (ver
    /// `app/importar_flow.rs`).
    importer: Importer,
    /// Clic derecho que espera sus sugerencias de ortografía.
    spelling: Option<ortografia_flow::SpellJob>,
    /// Pestañas cuya próxima navegación salió de la barra de direcciones.
    typed_nav: HashSet<TabId>,
    /// Última dirección anotada en el historial por cada pestaña, para ponerle el título.
    history_url: HashMap<TabId, String>,
    /// Dirección del historial a la que ya se le guardó el título actual de la pestaña: un título
    /// repetido (páginas que lo reescriben igual) no vuelve a escribir en la base.
    titled: HashMap<TabId, String>,
    /// Pestañas que muestran una página interna sin estado (nueva pestaña, ayuda, descargas):
    /// ocultas, sueltan su proceso del motor antes que las demás.
    stateless_page: HashSet<TabId>,
    /// Pestañas que anotaron una visita en la navegación en curso: si la página no carga, esa
    /// visita se quita.
    fresh_visit: HashSet<TabId>,

    // Páginas internas.
    /// Respuestas de la base para páginas internas que aún no se entregan: la pestaña está
    /// cargando y la respuesta espera a que termine (ver `deliver_page_replies`).
    page_replies: Vec<(TabId, InternalPage, PageReply)>,
    /// Lo que la persona aceptó en la pantalla de consentimiento; `None` si aún no respondió.
    consent: Option<settings::Consent>,
    /// La barra de marcadores se muestra (preferencia guardada en `ajustes.json`).
    bookmarks_bar_visible: bool,
    /// Las páginas web se ven en modo nocturno (ver `noche_flow`).
    night_pages: bool,
    /// Sitios que se ven como son aunque `night_pages` esté encendido.
    day_hosts: HashSet<String>,
    /// Opciones de desarrollo guardadas (Ajustes › Desarrollo).
    dev: crate::dev_flags::DevSettings,
    /// Las que usa el motor desde que arrancó: las guardadas se aplican al reiniciar.
    dev_active: crate::dev_flags::DevSettings,
    /// La persona pidió reiniciar: procesos del motor a esperar antes de abrir el nuevo.
    relaunch: Option<Vec<u32>>,
    /// Ventana privada: sin sesión, sin gestor de contraseñas, sin SmartScreen, base en memoria
    /// y vistas InPrivate.
    private: Option<PrivateKind>,
    /// Procesos del navegador del motor que se vieron (pocos: uno, más uno por recuperación). La
    /// ventana privada espera a que terminen antes de borrar su carpeta.
    engine_pids: Vec<u32>,
    /// Los marcadores cambiaron: hay que releerlos para la barra en el próximo repaso.
    bookmarks_dirty: bool,
}

impl App {
    pub fn new(
        window: Rc<Window>,
        engine_args: String,
        mailbox: Mailbox,
        persona: AppPersona,
        settings: settings::Settings,
        shield_updates: Receiver<Loaded>,
        shield_refresh: ShieldRefresh,
    ) -> Self {
        let AppPersona {
            paths,
            registry,
            id: persona,
            root,
            dir: persona_dir,
            context,
            lock,
            private,
        } = persona;
        let content = window.content_rect();
        let waker = window.waker();
        let settings::PersonaSettings {
            paused_sites: paused_hosts,
            day_sites: day_hosts,
            popup_sites: popup_hosts,
        } = settings::load_persona(&paths.persona_settings);
        let store = StoreWorker::new(paths.store.clone(), move || waker.wake());
        // Una bóveda por perfil, en la base del perfil (1.12.4): la del principal es la de siempre
        // y la de un perfil secundario empieza vacía, con su propia clave maestra. Al borrar el
        // perfil se va con su base.
        // La ventana privada no usa la bóveda (`vault_on`); por si algo la abriera, su ruta queda
        // dentro de la carpeta temporal que se borra al cerrar.
        let vault_path = if private.is_some() {
            paths.persona_settings.with_file_name("tecnonav.db")
        } else {
            paths.store.clone()
        };
        let vault = VaultFlow::new(vault_path, move || waker.wake());
        // Avisos push: solo fuera de las ventanas privadas. Sin suscripciones no hay hilo ni red.
        let push = private.is_none().then(|| {
            push_flow::PushFlow::new(crate::push_service::PushService::start(
                crate::push_service::path_for(&persona_dir, context, tn_profiles::MAIN_CONTEXT_ID),
                waker,
            ))
        });
        Self {
            window,
            environment: None,
            engine_args,
            awaiting_environment: Vec::new(),
            recovering: false,
            startup_error: None,
            mailbox,
            paths,
            strip: TabStrip::new(),
            slots: HashMap::new(),
            icons: HashMap::new(),
            favicon_cache: FaviconCache::new(),
            favicons_asked: HashSet::new(),
            content,
            page_fullscreen: false,
            user_fullscreen: false,
            session_dirty: false,
            session_written: None,
            save_debounce: SaveDebounce::default(),
            minimized_since: None,
            theme_chosen_by_user: false,
            theme_pref: settings.theme,
            memory: settings.memory,
            memory_dirty: false,
            push,
            hidden_since: HashMap::new(),
            last_times: EngineTimes::default(),
            suspended: HashSet::new(),
            suspend_refused: HashSet::new(),
            audible: HashSet::new(),
            muted: HashSet::new(),
            pip_until: HashMap::new(),
            pip_checking: HashMap::new(),
            pip_in_frame: HashSet::new(),
            pip_sweep: None,
            loading_since: HashMap::new(),
            load_checked: HashSet::new(),
            handoff_budget: (Instant::now(), 0),
            page_focus_pending: Cell::new(false),
            unresponsive: HashSet::new(),
            shield: Rc::new(RefCell::new(Shield::empty())),
            shield_updates: Some(shield_updates),
            tor: None,
            next_list_check: Instant::now() + shield_refresh.every,
            shield_refresh,
            blocked: HashMap::new(),
            allowed_hosts: Rc::new(RefCell::new(HashSet::new())),
            paused_hosts: Rc::new(RefCell::new(paused_hosts)),
            script_generation: Rc::new(Cell::new(0)),
            blocked_counts: Rc::new(RefCell::new(HashMap::new())),
            blocked_total: Rc::new(Cell::new(0)),
            shield_dirty: Rc::new(Cell::new(false)),
            blocked_saved: 0,
            shield_panel_tab: None,
            site_permissions: None,
            permission: None,
            popup_hosts,
            popup_blocked: HashSet::new(),
            interfaz: interfaz_flow::Interfaz::default(),
            downloads: descargas_flow::Downloads::default(),
            default_browser: ajustes_flow::DefaultBrowser::default(),
            file_icons: iconos_archivo_flow::FileIcons::default(),
            download_prefs: descargas_flow::DownloadPrefs {
                folder: settings.downloads_folder,
                ask: settings.downloads_ask,
            },
            importer: Importer::new(waker),
            spelling: None,
            waker,
            update_ready: None,
            store,
            vault,
            gesture: GestureState::default(),
            access: acceso_flow::AccessState::default(),
            passkeys: passkey_flow::PasskeyState::default(),
            clipboard: ClipboardGuard::default(),
            typed_nav: HashSet::new(),
            history_url: HashMap::new(),
            titled: HashMap::new(),
            stateless_page: HashSet::new(),
            fresh_visit: HashSet::new(),
            page_replies: Vec::new(),
            consent: settings.consent,
            bookmarks_bar_visible: settings.bookmarks_bar,
            night_pages: settings.night_pages,
            day_hosts,
            dev_active: settings.dev.clone(),
            dev: settings.dev,
            relaunch: None,
            private,
            engine_pids: Vec::new(),
            bookmarks_dirty: false,
            registry,
            persona,
            root,
            persona_dir,
            context,
            window_lock: lock,
            main_lock: Rc::new(RefCell::new(None)),
            win_id: 0,
            parked: Vec::new(),
            next_win_id: 1,
            closed_windows: Vec::new(),
            window_factory: None,
            front_win: 0,
            front_published: false,
            last_bounds: None,
            session_frozen: false,
            suggest_win: 0,
        }
    }

    /// Cómo abrir una ventana nueva del mismo perfil. Sin esto, `Ctrl+N` y "Nueva ventana" no
    /// hacen nada.
    pub fn set_window_factory(&mut self, factory: WindowFactory) {
        self.window_factory = Some(factory);
    }

    /// Ventana privada con Tor: de aquí llegan los avisos del avance de la conexión.
    pub fn set_tor_events(&mut self, events: Receiver<TorStatus>) {
        self.tor = Some(TorLink {
            events,
            status: TorStatus::Connecting(0),
        });
    }

    /// Lee los avisos de Tor y, si cambió el estado, lo pone en el botón de cada ventana. Si
    /// Tor se detuvo, cierra las ventanas: sin Tor no se navega en ellas (al cerrar se avisa,
    /// ver `run_private`).
    fn poll_tor(&mut self) {
        let Some(tor) = self.tor.as_mut() else {
            return;
        };
        let before = tor.status;
        while let Ok(status) = tor.events.try_recv() {
            tor.status = status;
        }
        let now = tor.status;
        if now == before {
            return;
        }
        if now == TorStatus::Failed {
            log::warn!("tor: se detuvo; se cierran las ventanas con Tor");
            self.quit_all();
            return;
        }
        self.each_window(|app| app.refresh_active());
    }

    /// El candado de la carpeta de datos, para anotar en él la ventana al frente.
    pub fn set_main_lock(&mut self, lock: Rc<RefCell<Option<InstanceLock>>>) {
        self.main_lock = lock;
    }

    /// Restaura la sesión guardada y abre las direcciones pedidas al arrancar.
    ///
    /// De la sesión, solo la pestaña activa de cada ventana recibe vista web; las demás la
    /// reciben al activarse. Las direcciones pedidas de forma explícita sí se cargan todas, en
    /// la primera ventana.
    pub fn start(&mut self, session: Option<SessionSet>, urls: Vec<String>) {
        // Barra de marcadores: la preferencia guardada decide si se ve; se piden sus marcadores.
        self.window
            .set_bookmarks_bar_visible(self.bookmarks_bar_visible);
        self.store.request_bookmarks_bar();
        self.store.request_has_downloads();
        // El entorno se crea sin bloquear: las vistas se piden cuando llegue.
        self.request_environment();
        let mut others = Vec::new();
        if let Some(set) = session {
            let mut windows = set.windows.into_iter();
            let first = windows.next().unwrap_or_default();
            others = windows.collect();
            let session = first;
            self.strip = TabStrip::from_session_with_base(
                &session,
                TabStrip::id_base_for_window(self.win_id),
            );
            let now = Instant::now();
            let active = self.strip.active_id();
            for tab in self.strip.tabs() {
                if Some(tab.id()) != active {
                    self.hidden_since.insert(tab.id(), now);
                }
            }
        }
        if urls.is_empty() {
            if self.strip.is_empty() {
                self.open_tab("", None, self.context);
            } else {
                self.sync_active(None);
            }
        } else {
            for url in &urls {
                self.open_tab(url, None, self.context);
            }
        }
        // Primera ejecución (o texto de consentimiento nuevo): la pantalla de consentimiento
        // queda al frente. Mientras no responda, nada opcional sale del equipo.
        // Solo la ventana principal: el consentimiento vale para todas.
        if self.context == DEFAULT_CONTEXT
            && self
                .consent
                .as_ref()
                .is_none_or(|c| c.version < tn_pages::CONSENT_VERSION)
        {
            log::info!("se muestra el consentimiento");
            // Marcas para la página: quien ya había respondido una versión anterior ve la
            // novedad (no la bienvenida) con su SmartScreen como lo tenía; la copia portátil
            // dice que no se actualiza sola.
            let mut marks = Vec::new();
            if let Some(previous) = self.consent.as_ref() {
                marks.push("novedad");
                if previous.smartscreen {
                    marks.push("smartscreen");
                }
            }
            if !crate::update::installed_copy() {
                marks.push("portatil");
            }
            let url = if marks.is_empty() {
                tn_pages::CONSENT_URL.to_owned()
            } else {
                format!("{}#{}", tn_pages::CONSENT_URL, marks.join(","))
            };
            self.open_tab(&url, None, self.context);
        } else if self.consent.as_ref().is_some_and(|c| c.updates) {
            self.start_update_check();
        }
        // Las demás ventanas de la sesión (la regla es la misma: solo la activa recibe vista).
        for session in &others {
            let _ = self.restore_window(session);
        }
        self.drain();
    }

    /// Atiende todos los eventos pendientes.
    pub fn drain(&mut self) {
        // Antes de vaciar la cola: lo que llegue durante el repaso pide un despertar nuevo.
        self.mailbox.begin_drain();
        // Un guardado en segundo plano falló: la sesión sigue sucia y se reintenta.
        if session_file::take_failure() {
            self.session_dirty = true;
            self.session_written = None;
        }
        let installed = self.poll_shield();
        if installed {
            // El armado o la lectura de los motores dejó RAM que ya no se usa: se devuelve una
            // vez a Windows en vez de esperar a que el equipo ande justo.
            tn_shell::trim_own_memory();
        }
        self.poll_tor();
        self.poll_push();
        self.poll_importer();
        self.poll_vault();
        self.poll_spelling();
        self.poll_shell_jobs();
        self.poll_default_browser();
        self.poll_update();
        self.poll_file_icons();
        let polled = self.store.poll();
        if let Some(found) = polled.suggestions {
            let mut items = with_typed_row(&found.query, found.items);
            self.favicon_cache.fill(&mut items);
            // La lista es de la ventana donde se escribió, no de la que está de turno.
            let home = self.win_id;
            if self.activate_window(self.suggest_win) {
                self.window.set_suggestions(&found.query, items);
            }
            self.activate_window(home);
        }
        if let Some(items) = polled.bar {
            // Los marcadores son del perfil: todas las ventanas muestran la misma barra.
            self.each_window(|app| app.window.set_bookmarks_bar(items.clone()));
        }
        if !polled.favicons.is_empty() {
            let found = polled.favicons;
            self.each_window(|app| app.apply_saved_favicons(found.clone()));
        }
        self.each_window(|app| app.ask_saved_favicons());
        for event in polled.events {
            self.on_store_event(event);
        }
        for (ticket, reply) in polled.replies {
            // Un cambio en la página de marcadores o una importación tocan la barra.
            if matches!(ticket.page, InternalPage::Bookmarks | InternalPage::Import)
                && matches!(reply, PageReply::Done | PageReply::Imported { .. })
            {
                self.bookmarks_dirty = true;
            }
            if let Some((_, id)) = self.find_tab_anywhere(ticket.tab) {
                let icons = self.file_icons_for(&reply);
                self.page_replies.push((id, ticket.page, reply));
                if let Some(icons) = icons {
                    self.page_replies.push((id, ticket.page, icons));
                }
            }
        }
        if self.bookmarks_dirty {
            self.bookmarks_dirty = false;
            self.store.request_bookmarks_bar();
        }
        let first = FIRST_DRAIN.with(|first| first.replace(false));
        let mut processed = false;
        let drain_start = Instant::now();
        let mut count = 0u32;
        while let Some(event) = self.mailbox.take() {
            processed = true;
            count += 1;
            // El evento se atiende con su ventana como actual (ver `ventanas_flow`). Un `Done`
            // del gesto trae el número crudo de la pestaña.
            let gesture_tab = match &event {
                AppEvent::Gesture(GestureEvent::Done(raw, _)) => self.find_tab_anywhere(*raw),
                _ => None,
            };
            let target = match gesture_tab {
                Some((win, _)) => Some(win),
                None => ventanas_flow::target_window(
                    &event,
                    self.win_id,
                    |win| win == self.win_id || self.parked.iter().any(|w| w.id == win),
                    |tab| {
                        self.window_of_tab(tab)
                            .or_else(|| self.window_keeping_downloads_of(tab))
                    },
                ),
            };
            let Some(target) = target else {
                // Ventana ya cerrada: lo que quedaba pendiente de ella no tiene a quién llegar.
                continue;
            };
            self.activate_window(target);
            let event = match event {
                AppEvent::In(_, inner) => *inner,
                other => other,
            };
            let kind = event_kind(&event);
            let shell_name = match &event {
                AppEvent::Shell(shell) => shell_event_name(shell),
                _ => "",
            };
            self.last_times.0.clear();
            let event_start = Instant::now();
            match event {
                AppEvent::Shell(event) => self.on_shell(event),
                AppEvent::Web(id, event) => self.on_web(id, event),
                AppEvent::EnvironmentCreated(result) => self.on_environment_created(result),
                AppEvent::ViewCreated(id, result) => self.on_view_created(id, result),
                AppEvent::Suspended(id, result) => self.on_suspended(id, result),
                AppEvent::Pip(step) => self.on_pip_step(step),
                AppEvent::Command(command) => self.on_command(command),
                AppEvent::PasswordsCleared(id, ok) => self.on_passwords_cleared(id, ok),
                AppEvent::Gesture(event) => self.on_gesture_event(event),
                AppEvent::Ui(id, event) => self.on_ui(id, event),
                AppEvent::PageMenu(id, request, found) => {
                    self.on_spelled_menu(id, *request, &found);
                }
                AppEvent::DownloadNotice(text) => tn_shell::show_notice("TECNO NAV", text),
                AppEvent::PrintDone(result) => self.on_print_done(result),
                AppEvent::Site(event) => self.on_site_event(event),
                AppEvent::TabCommand(_, command) => self.on_command(command),
                AppEvent::Push(step) => self.on_push_step(step),
                // Ya se desenvolvió arriba; uno dentro de otro no se genera.
                AppEvent::In(..) => {}
            }
            let took = event_start.elapsed();
            if took > SLOW_EVENT {
                if self.last_times.0.is_empty() {
                    log::warn!(
                        "evento lento: tipo={kind} evento={shell_name} ms={}",
                        took.as_millis()
                    );
                } else {
                    log::warn!(
                        "evento lento: tipo={kind} evento={shell_name} ms={} cambio_de_pestaña: {}",
                        took.as_millis(),
                        self.last_times.detail()
                    );
                }
            }
        }
        // Después de los eventos: si una pestaña empezó a navegar, ya se sabe (ver
        // `deliver_page_replies`).
        if !self.page_replies.is_empty() {
            self.deliver_page_replies();
        }
        if self.memory_dirty {
            self.run_memory_policy();
        }
        if self.session_dirty {
            // La escritura espera a que la sesión se calme; cada cambio reinicia el plazo.
            self.session_dirty = false;
            let wait = self.save_debounce.change(Instant::now());
            self.window.schedule_save(wait);
        }
        // Con la cola vacía y sin cambios del escudo no hay nada que recalcular: el botón solo
        // depende de la pestaña activa (que cambia por eventos) y de los contadores.
        let counters_changed = self.shield_dirty.replace(false);
        if counters_changed {
            self.hand_blocked_to_store();
        }
        if first || installed || processed || counters_changed {
            self.each_window(|app| {
                app.refresh_shield();
                app.refresh_key_button();
                app.sync_permission();
                app.sync_access();
            });
            // Cambiar de pestaña puede dejar una búsqueda programada.
            if self.memory_dirty {
                self.run_memory_policy();
            }
        }
        let total = drain_start.elapsed();
        if total > SLOW_EVENT {
            log::warn!("repaso lento: ms={} eventos={count}", total.as_millis());
        }
        // Lo que llegó durante el repaso no queda esperando a que otro evento lo despierte.
        self.mailbox.settle();
    }

    /// Guarda la sesión y cierra todas las vistas. Se llama al terminar el bucle de mensajes.
    pub fn shutdown(&mut self) {
        self.window.cancel_save();
        self.save_session(true);
        // La ventana de un contexto que se cierra no se reabre sola al arrancar.
        if self.context != DEFAULT_CONTEXT {
            context_window::mark_open(&self.persona_dir, self.context, false);
        }
        self.on_persona_closed();
        self.hand_blocked_to_store();
        self.store.shutdown();
        self.slots.clear();
    }

    /// Entrega a la base los bloqueos nuevos de la sesión; los suma al total de la persona en
    /// su próximo lote.
    fn hand_blocked_to_store(&mut self) {
        let total = self.blocked_total.get();
        let fresh = total.saturating_sub(self.blocked_saved);
        if fresh > 0 {
            self.blocked_saved = total;
            self.store.add_blocked(fresh);
        }
    }

    // ---- Órdenes -------------------------------------------------------------------------

    fn on_command(&mut self, command: Command) {
        match command {
            // La pestaña nueva queda en el contexto de la ventana.
            Command::NewTab => {
                let context = self.context;
                self.open_tab("", None, context);
            }
            // Desde una ventana privada, «Nueva ventana» abre TECNO NAV normal (como Chrome).
            Command::NewWindow if self.private.is_some() => private_window::launch_normal(),
            Command::NewWindow => self.open_new_window(),
            // Dentro de una ventana privada de la misma clase, otra ventana de la misma sesión
            // privada; desde cualquier otra, un proceso privado nuevo.
            Command::NewPrivateWindow if self.private == Some(PrivateKind::Plain) => {
                self.open_new_window();
            }
            Command::NewPrivateWindow => private_window::launch(PrivateKind::Plain),
            Command::NewTorWindow if self.private == Some(PrivateKind::Tor) => {
                self.open_new_window();
            }
            Command::NewTorWindow => private_window::launch(PrivateKind::Tor),
            Command::CloseTab => {
                if let Some(id) = self.strip.active_id() {
                    self.close_tab(id);
                }
            }
            Command::FocusAddress => {
                if self.user_fullscreen {
                    self.user_fullscreen = false;
                    self.apply_fullscreen();
                }
                self.window.focus_address();
            }
            Command::NextTab => self.switch_tab(|strip| strip.activate_next()),
            Command::PreviousTab => self.switch_tab(|strip| strip.activate_previous()),
            Command::SelectTab(index) => self.switch_tab(|strip| strip.activate_index(index)),
            Command::LastTab => self.switch_tab(|strip| strip.activate_last()),
            Command::Reload => self.reload_active(),
            Command::Back => self.with_active_view(|view| view.go_back()),
            Command::Forward => self.with_active_view(|view| view.go_forward()),
            Command::ToggleFullscreen => {
                self.user_fullscreen = !self.user_fullscreen;
                self.apply_fullscreen();
            }
            Command::OpenHistory => self.open_internal(tn_pages::HISTORY_URL),
            Command::OpenBookmarks => self.open_internal(tn_pages::BOOKMARKS_URL),
            Command::OpenSettings => self.open_internal(tn_pages::SETTINGS_URL),
            Command::OpenHelp => self.open_internal(tn_pages::HELP_URL),
            Command::ClearData => {
                self.open_internal(&format!("{}#borrar", tn_pages::HISTORY_URL));
            }
            // Ctrl+Shift+L. Sin el interruptor, la tecla ni siquiera llega a ser una orden.
            Command::OpenPasswords => {
                if self.vault_on() {
                    self.open_internal(tn_pages::PASSWORDS_URL);
                }
            }
            // Alt+Shift+L. Sin el interruptor, la tecla ni siquiera llega a ser una orden.
            Command::OpenLoginMenu => self.on_key_requested(),
            Command::BookmarkPage => self.window.open_star(),
            Command::SaveAllTabs => self.window.open_save_tabs(),
            Command::ToggleBookmarksBar => self.toggle_bookmarks_bar(),
            Command::ToggleNightPages => self.set_night_pages(!self.night_pages),
            Command::ToggleNightSite => self.toggle_night_site(),
            Command::ReopenClosedTab => self.reopen_closed_tab(),
            Command::Find | Command::FindNext | Command::FindPrevious => {
                self.on_find_command(command);
            }
            Command::ZoomIn => self.zoom_step(true),
            Command::ZoomOut => self.zoom_step(false),
            Command::ZoomReset => self.zoom_reset(),
            Command::ToggleDownloads => self.window.toggle_downloads_panel(),
            Command::Print => self.print_active(),
        }
    }

    /// Ctrl+Shift+B: muestra u oculta la barra de marcadores y guarda la preferencia.
    fn toggle_bookmarks_bar(&mut self) {
        self.show_bookmarks_bar(!self.bookmarks_bar_visible);
    }

    /// Muestra u oculta la barra de marcadores y guarda la preferencia.
    fn show_bookmarks_bar(&mut self, visible: bool) {
        self.bookmarks_bar_visible = visible;
        // Es una preferencia del perfil: todas las ventanas la siguen.
        self.each_window(|app| app.window.set_bookmarks_bar_visible(visible));
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::BookmarksBar(self.bookmarks_bar_visible),
        );
        self.refresh_settings_pages();
    }

    /// Manda a la base un cambio de marcador hecho desde la barra (renombrar o quitar). La
    /// respuesta `Done` hace que la barra se relea (ver `drain`).
    fn bookmark_mutation(&mut self, message: PageMessage) {
        let tab = self.strip.active_id().map_or(0, TabId::get);
        self.store.page_job(
            PageTicket {
                tab,
                page: InternalPage::Bookmarks,
            },
            PageJob::Page(message),
        );
    }

    /// Manda a la base un cambio hecho desde la barra (mover, editar, crear, ordenar). La barra
    /// se relee en el mismo viaje.
    fn bar_edit(&mut self, edit: BarEdit) {
        let tab = self.strip.active_id().map_or(0, TabId::get);
        self.store.page_job(
            PageTicket {
                tab,
                page: InternalPage::Bookmarks,
            },
            PageJob::Bar(edit),
        );
    }

    /// Pestaña nueva al final, sin dejar la actual. Su vista se crea al activarla, como las
    /// pestañas de una sesión restaurada: abrir de fondo no gasta memoria hasta que se mira.
    fn open_background(&mut self, url: &str) {
        let context = self.context;
        let id = self.strip.open_in(url, context, OpenPosition::End, false);
        // La vista se crea al activarla: mientras tanto la pestaña lleva el nombre del sitio.
        let name = address::site_host(url).unwrap_or_else(|| url.to_owned());
        self.strip.set_title(id, &name);
        self.hidden_since.insert(id, Instant::now());
        self.session_dirty = true;
        self.refresh_tabs();
    }

    /// Muestra una página interna en esta ventana: va a la pestaña que ya la tenga, usa la
    /// activa si es una nueva pestaña sin estrenar o abre otra.
    fn open_internal(&mut self, url: &str) {
        // Con la bóveda apagada su dirección no se muestra; `open_tab` se encarga.
        if vault_flow::is_hidden_page(url, self.vault_on()) {
            let context = self.context;
            self.open_tab(url, None, context);
            return;
        }
        let page = tn_pages::page_of(url);
        let found = self
            .strip
            .tabs()
            .iter()
            .find(|tab| page.is_some() && tn_pages::page_of(tab.url()) == page)
            .map(Tab::id);
        if let Some(id) = found {
            // Un apartado concreto (`#borrar`): se lleva la página ahí. Sin vista lista, la
            // pestaña lo toma al despertar.
            if url.contains('#') {
                match self.slots.get(&id) {
                    Some(Slot::Ready(view)) => {
                        if let Err(err) = view.navigate(url) {
                            log::warn!("no se pudo ir al apartado de la página: {err}");
                        }
                    }
                    _ => {
                        self.strip.set_url(id, url);
                    }
                }
            }
            self.switch_tab(|strip| strip.activate(id).then_some(id));
            self.refresh_tabs();
            self.refresh_active();
            return;
        }
        let unused = self.strip.active().is_some_and(|tab| {
            tab.url().is_empty() && !tab.can_go_back() && !tab.is_pinned() && !tab.is_loading()
        });
        if unused {
            self.navigate_active(url.to_owned());
        } else {
            let context = self.context;
            self.open_tab(url, None, context);
        }
    }

    /// Nota tras cerrar varias pestañas de una vez. Con una sola no hace falta.
    fn say_closed(&self, count: usize) {
        if count > tn_tabs::CLOSED_MEMORY {
            self.window.flash(&format!(
                "Se cerraron {count} pestañas. Ctrl+Shift+T vuelve a abrir las últimas {}.",
                tn_tabs::CLOSED_MEMORY
            ));
        } else if count > 1 {
            self.window.flash(&format!(
                "Se cerraron {count} pestañas. Ctrl+Shift+T las vuelve a abrir."
            ));
        }
    }

    /// La página activa para guardarla como marcador: dirección, título e ícono. `None` si no
    /// es una página web.
    fn active_page_for_bookmark(&self) -> Option<(TabId, String, String, Option<Vec<u8>>)> {
        let id = self.strip.active_id()?;
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return None;
        };
        let url = view.url().ok()?;
        if !store_worker::is_recordable(&url) || shield::is_internal(&url) {
            return None;
        }
        let title = self
            .strip
            .get(id)
            .map(|tab| tab.display_title().to_owned())
            .unwrap_or_default();
        let title = if title.trim().is_empty() {
            address::display(&url).to_owned()
        } else {
            title
        };
        let favicon = self.icons.get(&id).map(|rc| rc.to_vec());
        Some((id, url, title, favicon))
    }

    /// "Agregar esta página aquí" desde el menú de la barra, o la estrella con el nombre que
    /// se eligió en su diálogo.
    fn bookmark_active_at(&mut self, parent: Option<i64>, index: usize, name: Option<String>) {
        let Some((_, url, title, favicon)) = self.active_page_for_bookmark() else {
            return;
        };
        let title = name.filter(|n| !n.trim().is_empty()).unwrap_or(title);
        log::info!("página guardada en marcadores desde la barra");
        if let Some(folder) = self.window.bookmark_folder_name(parent) {
            self.window.flash(&format!("Guardado en {folder}"));
        }
        self.bar_edit(BarEdit::AddLink {
            parent,
            index,
            title,
            url,
            favicon,
        });
    }

    /// "Guardar todas las pestañas": una carpeta con las páginas web abiertas en esta ventana.
    fn save_all_tabs(&mut self, parent: Option<i64>, title: String) {
        // La pestaña guarda la dirección como se muestra; la real sale de su vista, o de la
        // última visita anotada, o (pestaña de fondo sin vista) se vuelve a resolver.
        let links: Vec<(String, String)> = self
            .strip
            .tabs()
            .iter()
            .filter_map(|tab| {
                let url = match self.slots.get(&tab.id()) {
                    Some(Slot::Ready(view)) => view.url().ok(),
                    _ => None,
                }
                .or_else(|| self.history_url.get(&tab.id()).cloned())
                .or_else(|| address::resolve(tab.url()))?;
                if !store_worker::is_recordable(&url) || shield::is_internal(&url) {
                    return None;
                }
                let name = tab.display_title().trim();
                let name = if name.is_empty() {
                    address::display(&url).to_owned()
                } else {
                    name.to_owned()
                };
                Some((name, url))
            })
            .collect();
        if links.is_empty() {
            return;
        }
        log::info!(
            "{} pestañas guardadas en una carpeta de marcadores",
            links.len()
        );
        self.bar_edit(BarEdit::SaveTabs {
            parent,
            title,
            links,
        });
    }

    // ---- Eventos de la interfaz ----------------------------------------------------------

    fn on_shell(&mut self, event: ShellEvent) {
        match event {
            ShellEvent::TabSelected(raw) => {
                if let Some(id) = self.find_tab(raw) {
                    self.switch_tab(|strip| strip.activate(id).then_some(id));
                }
            }
            ShellEvent::TabCloseRequested(raw) => {
                if let Some(id) = self.find_tab(raw) {
                    self.close_tab(id);
                }
            }
            ShellEvent::TabMoved { id, to_index } => {
                if let Some(id) = self.find_tab(id)
                    && self.strip.move_tab(id, to_index)
                {
                    self.session_dirty = true;
                    self.refresh_tabs();
                }
            }
            ShellEvent::TabNewGroupRequested(raw) => self.tab_new_group(raw),
            ShellEvent::TabAddToGroupRequested { id, group } => self.tab_add_to_group(id, group),
            ShellEvent::TabRemoveFromGroupRequested(raw) => self.tab_remove_from_group(raw),
            ShellEvent::GroupToggleRequested(raw) => self.group_toggle(raw),
            ShellEvent::GroupMoved { group, to_index } => self.group_moved(group, to_index),
            ShellEvent::GroupRenameRequested { group, name } => self.group_rename(group, &name),
            ShellEvent::GroupColorRequested { group, color } => self.group_color(group, color),
            ShellEvent::GroupNewTabRequested(raw) => self.group_new_tab(raw),
            ShellEvent::GroupUngroupRequested(raw) => self.group_ungroup(raw),
            ShellEvent::GroupCloseRequested(raw) => self.group_close(raw),
            ShellEvent::TabMuteToggled(raw) => {
                if let Some(id) = self.find_tab(raw) {
                    self.toggle_mute(id);
                }
            }
            ShellEvent::TabPinRequested { id, pinned } => {
                if let Some(id) = self.find_tab(id)
                    && self.strip.set_pinned(id, pinned)
                {
                    // Cambia el orden y lo que se guarda en la sesión.
                    self.session_dirty = true;
                    self.refresh_tabs();
                }
            }
            ShellEvent::TabNewRightRequested(raw) => {
                if let Some(id) = self.find_tab(raw) {
                    // Página de nueva pestaña (dirección vacía) justo a la derecha de `id`.
                    let context = self.context;
                    self.open_tab_at("", OpenPosition::AfterTab(id), context);
                }
            }
            ShellEvent::TabReloadRequested(raw) => {
                if let Some(id) = self.find_tab(raw) {
                    self.reload_tab(id);
                }
            }
            ShellEvent::TabDuplicateRequested(raw) => {
                if let Some(id) = self.find_tab(raw) {
                    self.duplicate_tab(id);
                }
            }
            ShellEvent::TabCloseOthersRequested(raw) => {
                if let Some(id) = self.find_tab(raw) {
                    let doomed = self.strip.others_of(id);
                    self.close_many(id, doomed);
                }
            }
            ShellEvent::TabCloseRightRequested(raw) => {
                if let Some(id) = self.find_tab(raw) {
                    let doomed = self.strip.right_of(id);
                    self.close_many(id, doomed);
                }
            }
            ShellEvent::ReopenClosedTabRequested => self.on_command(Command::ReopenClosedTab),
            ShellEvent::NewTabRequested => self.on_command(Command::NewTab),
            ShellEvent::BackRequested => self.on_command(Command::Back),
            ShellEvent::ForwardRequested => self.on_command(Command::Forward),
            ShellEvent::ReloadRequested => self.on_command(Command::Reload),
            ShellEvent::StopRequested => self.with_active_view(|view| view.stop()),
            ShellEvent::PictureInPictureRequested => self.on_pip_requested(),
            ShellEvent::KeyRequested => self.on_key_requested(),
            ShellEvent::ContextMenuRequested => self.on_context_menu(),
            ShellEvent::MainMenuRequested => self.on_main_menu(),
            ShellEvent::BookmarkActivated(url) => self.navigate_active(url),
            // El menú atiende lo elegido con otros eventos (que llegan durante su bucle).
            ShellEvent::BookmarkFolderRequested(index) => self.window.open_bookmark_folder(index),
            ShellEvent::BookmarkOverflowRequested => self.window.open_bookmark_overflow(),
            ShellEvent::BookmarkOpenInBackground(url) => self.open_background(&url),
            ShellEvent::BookmarkOpenAll(urls) => {
                for url in &urls {
                    self.open_background(url);
                }
            }
            ShellEvent::BookmarkMoved { id, parent, index } => {
                self.bar_edit(BarEdit::Move { id, parent, index });
            }
            ShellEvent::BookmarkEdited { id, title, url } => {
                // La dirección escrita pasa por las mismas reglas que la barra de direcciones.
                let url = match url {
                    Some(text) => match address::resolve(&text) {
                        Some(url) if store_worker::is_recordable(&url) => Some(url),
                        _ => {
                            log::warn!("dirección de marcador no válida; no se cambió");
                            return;
                        }
                    },
                    None => None,
                };
                self.bar_edit(BarEdit::Edit { id, title, url });
            }
            ShellEvent::BookmarkFolderCreated {
                parent,
                index,
                title,
            } => self.bar_edit(BarEdit::CreateFolder {
                parent,
                index,
                title,
            }),
            ShellEvent::BookmarkAddCurrentRequested {
                parent,
                index,
                title,
            } => {
                self.bookmark_active_at(parent, index, title);
            }
            ShellEvent::BookmarkSaveTabsRequested { parent, title } => {
                self.save_all_tabs(parent, title);
            }
            ShellEvent::BookmarkSortRequested(parent) => self.bar_edit(BarEdit::Sort { parent }),
            ShellEvent::BookmarkManagerRequested => self.open_internal(tn_pages::BOOKMARKS_URL),
            ShellEvent::BookmarksBarToggleRequested => self.toggle_bookmarks_bar(),
            ShellEvent::BookmarkOpenNewTab(url) => {
                let context = self.context;
                self.open_tab(&url, None, context);
            }
            ShellEvent::BookmarkRenamed { id, title } => {
                self.bookmark_mutation(PageMessage::BookmarkRename { id, titulo: title });
            }
            ShellEvent::BookmarkRemoveRequested(id) => self.bar_edit(BarEdit::Remove { id }),
            ShellEvent::AddressSubmitted(text) => {
                if let Some(url) = address::resolve(&text) {
                    if let Some(id) = self.strip.active_id() {
                        self.typed_nav.insert(id);
                    }
                    self.navigate_active(url);
                }
            }
            ShellEvent::AddressEdited(text) => {
                if text.is_empty() {
                    self.window.set_suggestions("", Vec::new());
                } else {
                    self.suggest_win = self.win_id;
                    self.store.suggest(text);
                }
            }
            ShellEvent::AddressEditCancelled => {
                self.refresh_active();
                self.with_active_view(|view| view.focus());
            }
            ShellEvent::ContentRectChanged(rect) => {
                self.content = rect;
                self.layout();
            }
            ShellEvent::Moved => self.with_active_view(|view| view.notify_parent_moved()),
            ShellEvent::ThemeToggleRequested => {
                let next = match self.window.theme() {
                    Theme::Light => Theme::Dark,
                    Theme::Dark => Theme::Light,
                };
                // La luna (o el sol) de la barra cambia el tema: la ventana, las páginas internas
                // y los sitios que traen su propio modo oscuro. Oscurecer los demás es otra
                // opción («Oscurecer todas las páginas»), y el tema no la toca.
                self.theme_chosen_by_user = true;
                self.set_theme_all(next, true);
            }
            ShellEvent::PermissionAnswered(choice) => self.on_permission_answered(choice),
            ShellEvent::SaveAnswered(choice) => self.on_save_answered(choice),
            ShellEvent::FieldPicked(command) => self.on_field_picked(command),
            ShellEvent::DownloadAction { id, action } => self.on_download_action(id, action),
            ShellEvent::ShieldPanelRequested => self.open_shield_panel(),
            ShellEvent::ShieldToggleRequested => self.toggle_shield_pause(),
            ShellEvent::SitePermissionToggled(index) => self.toggle_site_permission(index),
            ShellEvent::ThemeApplied(theme) => self.on_theme_applied(theme),
            // Venció el plazo de alguna pestaña inactiva.
            ShellEvent::Tick => self.memory_dirty = true,
            // Pasó el tiempo de calma de la sesión.
            ShellEvent::SaveDue => {
                if self.save_debounce.take_due() {
                    self.save_session(false);
                }
            }
            ShellEvent::WindowMinimized(minimized) => self.on_minimized(minimized),
            // La persona activó la ventana: el foco que quedó pendiente va a la página, salvo
            // que esté escribiendo en la dirección.
            ShellEvent::Activated => {
                // Otra instancia que pida abrir direcciones debe traer esta ventana al frente.
                self.mark_front();
                if self.page_focus_pending.replace(false) && !self.window.address_focused() {
                    self.with_active_view(|view| view.focus());
                }
                // Otra ventana pudo cambiar los marcadores: la barra se relee en el almacén.
                self.store.request_bookmarks_bar();
            }
            // La sesión de Windows se bloqueó: el gestor de contraseñas se cierra.
            ShellEvent::SessionLocked => self.on_windows_session_locked(),
            // Windows se apaga: no hay `shutdown()` después, se guarda ahora.
            ShellEvent::SessionEnding => {
                self.window.cancel_save();
                self.save_session(true);
                self.session_frozen = true;
            }
            // Se abrió TECNO NAV otra vez sin direcciones (Shift + clic en la barra de tareas, el
            // menú Inicio): una ventana nueva de paso pregunta qué perfil abrir, como en Chrome
            // (ver `app/perfiles_flow.rs`). Cuenta para el mismo cupo.
            // Otra ventana pidió este perfil y ya estaba abierto: solo viene al frente (lo hizo
            // la ventana de Windows).
            ShellEvent::FrontRequested => self.reveal_hidden_windows(),
            ShellEvent::OpenRequested(texts) if texts.is_empty() => {
                self.reveal_hidden_windows();
                let (allowed, budget) = handoff_allowance(self.handoff_budget, Instant::now(), 1);
                self.handoff_budget = budget;
                if allowed > 0 {
                    self.open_profile_picker();
                }
            }
            // Otra instancia pidió abrir direcciones: llegan sin validar y pasan por las mismas
            // reglas que la barra.
            ShellEvent::OpenRequested(texts) => {
                self.reveal_hidden_windows();
                let urls: Vec<String> = texts.iter().filter_map(|t| address::resolve(t)).collect();
                let (allowed, budget) =
                    handoff_allowance(self.handoff_budget, Instant::now(), urls.len());
                self.handoff_budget = budget;
                log::info!(
                    "otra instancia entregó {} direcciones; se abren {allowed}",
                    urls.len()
                );
                for url in urls.iter().take(allowed) {
                    self.open_tab(url, None, self.context);
                }
            }
            // El despertar lo atiende quien conecta la ventana con el controlador. La elección
            // de persona la atiende el selector, antes de que exista el controlador.
            ShellEvent::TabMoveToNewWindowRequested(raw) => self.move_tab_to_new_window(raw, None),
            ShellEvent::TabDraggedOut { id, x, y } => {
                if ventanas_flow::drag_out_allowed(self.strip.len()) {
                    self.move_tab_to_new_window(id, Some((x, y)));
                }
            }
            ShellEvent::Destroyed => self.on_window_destroyed(),
            ShellEvent::CloseAllRequested => self.quit_all(),
            ShellEvent::Find(event) => self.on_find_event(event),
            ShellEvent::ZoomResetRequested => self.zoom_reset(),
            ShellEvent::Wake | ShellEvent::PersonaChosen { .. } => {}
        }
    }

    /// Cambia el tema de todas las ventanas: la actual con la cortina animada si se pide; las
    /// demás de golpe (no se ven al mismo tiempo).
    pub(super) fn set_theme_all(&mut self, theme: Theme, animated: bool) {
        self.window.set_theme(theme, animated);
        for parked in &self.parked {
            if parked.window.theme() != theme {
                parked.window.set_theme(theme, false);
            }
        }
    }

    /// La interfaz ya está en el tema nuevo (con la cortina cerrada, si la hubo): ahora cambia
    /// el contenido. Las páginas internas y los sitios que lo soportan siguen el esquema de
    /// color del perfil, así que basta con fijarlo.
    fn on_theme_applied(&mut self, theme: Theme) {
        if self.theme_chosen_by_user {
            self.theme_chosen_by_user = false;
            self.theme_pref = Some(theme);
            settings::save_in_background(
                self.paths.settings.clone(),
                settings::Change::Theme(Some(theme)),
            );
            self.refresh_settings_pages();
        }
        // El esquema es del perfil de WebView2, y cada contexto tiene su perfil: fijarlo en
        // una sola vista dejaba las pestañas de los otros contextos en el tema anterior hasta
        // reiniciar. Se fija en todas las vistas listas (es una propiedad, no recarga nada);
        // las que se están creando lo toman al quedar listas.
        let dark = theme == Theme::Dark;
        for slot in self.slots.values() {
            if let Slot::Ready(view) = slot
                && let Err(err) = view.set_color_scheme(dark)
            {
                log::warn!("no se pudo fijar el esquema de color: {err}");
            }
        }
    }

    // ---- Eventos de las vistas web -------------------------------------------------------

    fn on_web(&mut self, id: TabId, event: WebViewEvent) {
        let Some(tab) = self.strip.get(id) else {
            // La pestaña ya se cerró. Una ventana emergente pendiente queda bloqueada al soltarse.
            self.unresponsive.remove(&id);
            return;
        };
        let is_active = self.strip.active_id() == Some(id);
        let was_crashed = tab.is_crashed();

        match event {
            WebViewEvent::TitleChanged(title) => {
                // El título de la página de fallo no reemplaza al del sitio: la pestaña debe
                // seguir reconocible y ese título no debe quedar guardado en la sesión.
                if was_crashed {
                    return;
                }
                // Muchas páginas reescriben el mismo título (contadores, reproductores): sin
                // cambio no se toca la base, la franja ni la ventana.
                let unchanged = tab.title() == title;
                if let Some(url) = self.history_url.get(&id)
                    && !(unchanged && self.titled.get(&id) == Some(url))
                {
                    self.store.set_title(url.clone(), title.clone());
                    self.titled.insert(id, url.clone());
                }
                if unchanged {
                    return;
                }
                self.strip.set_title(id, &title);
                self.access_title_changed(id);
                self.refresh_tabs();
                if is_active {
                    self.refresh_active();
                }
            }
            WebViewEvent::UrlChanged(url) => {
                // Con el gestor apagado su página no se muestra: la pestaña cae a nueva pestaña.
                if vault_flow::is_hidden_page(&url, self.vault_on()) {
                    if let Some(Slot::Ready(view)) = self.slots.get(&id)
                        && let Err(err) = view.navigate(tn_pages::NEW_TAB_URL)
                    {
                        log::warn!("no se pudo apartar la página del gestor apagado: {err}");
                    }
                    return;
                }
                // Navegó: si volviera a no responder, se avisa de nuevo.
                self.unresponsive.remove(&id);
                if is_stateless_page(&url) {
                    self.stateless_page.insert(id);
                } else {
                    self.stateless_page.remove(&id);
                }
                self.apply_night(id, &url);
                self.apply_page_icon(id, &url);
                self.interfaz_page_changed(id);
                self.cancel_permission_if_left(id, &url);
                self.access_url_changed(id, &url);
                self.record_history(id, &url);
                // La página de aviso muestra la dirección que detuvo; al salir de ella, el aviso
                // deja de valer.
                let warned = if tn_pages::is_warning(&url) {
                    self.blocked.get(&id).cloned()
                } else {
                    self.blocked.remove(&id);
                    None
                };
                // La página de nueva pestaña y `about:blank` se muestran como dirección vacía.
                let shown = if let Some(blocked) = warned.as_deref() {
                    blocked
                } else if tn_pages::is_new_tab(&url) {
                    ""
                } else {
                    address::display(&url)
                };
                // La página de fallo se muestra sobre `about:blank`: no debe borrar la dirección
                // de la pestaña, que hace falta para recargarla.
                if was_crashed && url.eq_ignore_ascii_case("about:blank") {
                    return;
                }
                if was_crashed {
                    self.strip.set_crashed(id, false);
                }
                self.strip.set_url(id, shown);
                self.suspend_refused.remove(&id);
                self.session_dirty = true;
                self.refresh_tabs();
                if is_active {
                    self.refresh_active();
                }
            }
            WebViewEvent::LoadingChanged(loading) => {
                if loading {
                    self.cancel_permission_for(id);
                    self.fresh_visit.remove(&id);
                }
                self.set_loading(id, loading);
                self.gesture_loading_changed(id, loading);
                self.memory_dirty = true;
                self.refresh_tabs();
                if is_active {
                    self.refresh_active();
                }
            }
            WebViewEvent::HistoryChanged {
                can_go_back,
                can_go_forward,
            } => {
                self.strip.set_history(id, can_go_back, can_go_forward);
                if is_active {
                    self.refresh_active();
                }
            }
            WebViewEvent::FaviconChanged(bytes) => {
                // Las páginas internas llevan el suyo, desde archivo.
                if self.icons.get(&id).is_some_and(page_icons::is_own) {
                    return;
                }
                if bytes.is_empty() {
                    self.icons.remove(&id);
                } else {
                    // Un marcador de esta página sin ícono lo toma ahora, y las sugerencias de
                    // la barra lo recuerdan por servidor.
                    // Con el mismo ícono ya conocido para el servidor no se escribe de nuevo.
                    if let Some(Slot::Ready(view)) = self.slots.get(&id)
                        && let Ok(url) = view.url()
                        && store_worker::is_recordable(&url)
                        && !shield::is_internal(&url)
                        && self
                            .favicon_cache
                            .get(&url)
                            .is_none_or(|known| known[..] != bytes[..])
                    {
                        self.favicon_cache.insert(&url, Arc::from(bytes.as_slice()));
                        self.store.fill_bookmark_favicon(url, bytes.clone());
                    }
                    self.icons.insert(id, Rc::from(bytes));
                }
                self.refresh_tabs();
            }
            WebViewEvent::AudioChanged(playing) => {
                if playing {
                    self.audible.insert(id);
                } else {
                    self.audible.remove(&id);
                }
                self.memory_dirty = true;
                // La bocina de la pestaña aparece o se va.
                self.refresh_tabs();
            }
            WebViewEvent::NewWindowRequested(request) => {
                if request.is_user_initiated() {
                    log::info!("ventana emergente con clic de la persona: se abre");
                    // La ventana emergente va en el contexto de quien la abrió: WebView2 la
                    // entrega en el mismo perfil.
                    let context = self.strip.get(id).map_or(DEFAULT_CONTEXT, Tab::context);
                    self.open_tab("", Some(request), context);
                } else {
                    // Sin clic de la persona: se abre si el sitio ya tiene permiso, se pregunta
                    // si no (ver `permisos_flow.rs`). Al soltarse sin atender, queda bloqueada.
                    self.on_popup_requested(id, is_active, request);
                }
            }
            WebViewEvent::FullscreenChanged(on) => {
                if is_active {
                    self.page_fullscreen = on;
                    self.apply_fullscreen();
                }
            }
            WebViewEvent::NavigationBlocked { url, by_person }
                if url == error_page::CONTINUE_URL =>
            {
                if by_person {
                    self.ask_unsafe_certificate(id);
                }
            }
            WebViewEvent::NavigationBlocked { url, .. } => self.show_warning(id, url),
            WebViewEvent::NavigationFailed(failure) => self.on_navigation_failed(id, failure),
            // El texto del mensaje puede llevar la clave maestra: se borra al soltarlo (G11-02).
            WebViewEvent::InternalMessage(json) => {
                self.on_internal_message(id, &zeroize::Zeroizing::new(json));
            }
            WebViewEvent::DomReady => self.on_dom_ready(id),
            WebViewEvent::ProcessFailed(failure) => self.on_process_failed(id, failure),
            WebViewEvent::CloseRequested => {
                self.access_page_closed(id);
                self.close_tab(id);
            }
            WebViewEvent::PermissionRequested(request) => {
                self.on_permission_requested(id, is_active, request);
            }
        }
    }

    // ---- Historial -----------------------------------------------------------------------

    /// Anota en el historial la página a la que llegó la pestaña `id`. Solo páginas web: ni
    /// páginas internas, ni el aviso del escudo, ni archivos locales.
    fn record_history(&mut self, id: TabId, url: &str) {
        let typed = self.typed_nav.remove(&id);
        if store_worker::is_recordable(url) && !shield::is_internal(url) {
            self.history_url.insert(id, url.to_owned());
            self.fresh_visit.insert(id);
            let context = self.strip.get(id).map_or(DEFAULT_CONTEXT, Tab::context);
            self.store.record_visit(url.to_owned(), context, typed);
        } else {
            self.history_url.remove(&id);
        }
    }

    /// La página que se acaba de anotar no cargó: la visita se quita del historial.
    fn forget_failed_visit(&mut self, id: TabId, url: &str) {
        if self.fresh_visit.remove(&id)
            && self.history_url.get(&id).is_some_and(|noted| noted == url)
        {
            self.history_url.remove(&id);
            let context = self.strip.get(id).map_or(DEFAULT_CONTEXT, Tab::context);
            self.store.undo_visit(url.to_owned(), context);
        }
    }

    /// Ícono de la pestaña según la página: las internas llevan el suyo; al salir de una, la
    /// pestaña espera el del sitio.
    fn apply_page_icon(&mut self, id: TabId, url: &str) {
        match tn_pages::page_of(url).and_then(page_icons::icon) {
            Some(icon) => {
                self.icons.insert(id, icon);
            }
            None => {
                if self.icons.get(&id).is_some_and(page_icons::is_own) {
                    self.icons.remove(&id);
                }
            }
        }
    }

    // ---- Escudo --------------------------------------------------------------------------

    /// Instala los motores que haya dejado el hilo de listas. Devuelve si instaló alguno.
    fn poll_shield(&mut self) -> bool {
        let Some(updates) = &self.shield_updates else {
            return false;
        };
        let mut installed = false;
        let mut finished = false;
        loop {
            match updates.try_recv() {
                Ok(loaded) => {
                    log::info!(
                        "escudo listo ({:?}): {} listas de contenido y {} de amenazas",
                        loaded.source,
                        loaded.engines.content_lists(),
                        loaded.engines.threat_lists()
                    );
                    let (rules, skipped) = loaded.engines.threat_rules();
                    log::info!("amenazas: {rules} reglas en uso, {skipped} con forma no admitida");
                    log::info!(
                        "recursos de uBlock Origin: {} guiones, {} redirecciones",
                        loaded.engines.scriptlet_count(),
                        loaded.engines.redirect_count()
                    );
                    if !loaded.failed.is_empty() {
                        log::warn!("listas sin actualizar: {}", loaded.failed.join(", "));
                    }
                    self.shield.borrow_mut().install(loaded.engines);
                    self.script_generation
                        .set(self.script_generation.get().wrapping_add(1));
                    installed = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    finished = true;
                    break;
                }
            }
        }
        if finished {
            if !self.shield.borrow().is_ready() {
                log::warn!("el escudo arrancó sin listas: no bloquea nada hasta tener red");
            }
            self.shield_updates = None;
        }
        installed
    }

    /// Pone el filtro de peticiones y el guardián de navegación del escudo en una vista.
    fn attach_shield(&self, id: TabId, view: &WebView) {
        // Dirección de la navegación principal en curso de esta vista.
        let top = Rc::new(RefCell::new(String::new()));

        let engine = Rc::clone(&self.shield);
        let allowed = Rc::clone(&self.allowed_hosts);
        let counts = Rc::clone(&self.blocked_counts);
        let current = Rc::clone(&top);
        let mailbox = self.mailbox.clone();
        let vault_on = self.vault_on();
        view.set_navigation_guard(move |url| {
            // No es una dirección: es el enlace de la página de error (ver `error_page`).
            if url == error_page::CONTINUE_URL {
                return false;
            }
            let allow = match (engine.try_borrow(), allowed.try_borrow()) {
                (Ok(engine), Ok(allowed)) => shield::allows_navigation(&engine, &allowed, url),
                _ => true,
            };
            if allow {
                // Inicio de sesión con un proveedor: al volver al sitio se ofrece recordarlo.
                if vault_on && let Some((provider, redirect)) = acceso_flow::auth_start(url) {
                    mailbox.post(AppEvent::Gesture(GestureEvent::Auth {
                        tab: id,
                        provider,
                        redirect,
                    }));
                }
                if let Ok(mut current) = current.try_borrow_mut() {
                    url.clone_into(&mut current);
                }
                // Página nueva: el contador empieza de cero.
                if let Ok(mut counts) = counts.try_borrow_mut() {
                    counts.remove(&id);
                }
            }
            allow
        });

        // Scriptlets: el guion del sitio de destino se registra antes de que se cree el
        // documento (ver `WebView::navigate`).
        let engine = Rc::clone(&self.shield);
        let paused = Rc::clone(&self.paused_hosts);
        let generation = Rc::clone(&self.script_generation);
        view.set_script_provider(
            move |url| match (engine.try_borrow(), paused.try_borrow()) {
                (Ok(engine), Ok(paused)) => {
                    shield::document_script(&engine, &paused, generation.get(), url)
                }
                // Reentrada: se deja el guion como está con una clave que no coincide con
                // ninguna, sin guion. Pasa solo si el escudo se está instalando en ese momento.
                _ => tn_webview::DocumentScript {
                    key: String::from("ocupado"),
                    js: None,
                },
            },
        );

        let engine = Rc::clone(&self.shield);
        let allowed = Rc::clone(&self.allowed_hosts);
        let paused = Rc::clone(&self.paused_hosts);
        let counts = Rc::clone(&self.blocked_counts);
        let total = Rc::clone(&self.blocked_total);
        let dirty = Rc::clone(&self.shield_dirty);
        let waker = self.waker;
        view.set_request_filter(move |request| {
            let decision = match (
                engine.try_borrow(),
                allowed.try_borrow(),
                paused.try_borrow(),
                top.try_borrow(),
            ) {
                (Ok(engine), Ok(allowed), Ok(paused), Ok(top)) => {
                    let exceptions = Exceptions {
                        allowed: &allowed,
                        paused: &paused,
                    };
                    shield::decide(&engine, &exceptions, request, &top)
                }
                _ => Decision::Allow,
            };
            if !decision.blocks() {
                return RequestDecision::Allow;
            }
            // La medición propia del sitio se bloquea en silencio: no infla el contador.
            if decision.counts() {
                if let Ok(mut counts) = counts.try_borrow_mut() {
                    *counts.entry(id).or_default() += 1;
                }
                // Mismo bloqueo, sumado al total de la sesión (no se reinicia al navegar).
                total.set(total.get().saturating_add(1));
                if !dirty.replace(true) {
                    waker.wake();
                }
            }
            RequestDecision::Block
        });
    }

    /// Host de la pestaña activa si admite pausa del escudo: página web, no interna.
    fn active_shield_host(&self) -> Option<String> {
        let url = self.strip.active()?.url();
        if shield::is_internal(url) {
            return None;
        }
        address::site_host(url)
    }

    /// Botón del escudo según la pestaña activa. La ventana solo repinta si algo cambió. Con
    /// el panel abierto, lo pone al día (cifra y pausa) o lo cierra si la pestaña o el sitio
    /// ya no son los de antes.
    fn refresh_shield(&mut self) {
        let state = match self.active_shield_host() {
            Some(host) => ShieldState {
                available: true,
                paused: self.paused_hosts.borrow().contains(&host),
                blocked: self.active_blocked(),
            },
            None => ShieldState::default(),
        };
        self.window.set_shield(state);
        if self.window.shield_panel_open() {
            if self.strip.active_id() == self.shield_panel_tab {
                self.window.sync_shield_panel(self.shield_panel_info());
            } else {
                self.window.hide_shield_panel();
            }
        }
    }

    /// Peticiones detenidas en la página actual de la pestaña activa.
    fn active_blocked(&self) -> u32 {
        self.strip
            .active_id()
            .and_then(|id| self.blocked_counts.borrow().get(&id).copied())
            .unwrap_or(0)
    }

    /// Contenido del panel del escudo para la pestaña activa: solo el host, nunca la dirección.
    /// `None` en páginas internas, donde el escudo no actúa.
    fn shield_panel_info(&self) -> Option<ShieldPanel> {
        let host = self.active_shield_host();
        let paused = host
            .as_ref()
            .is_some_and(|host| self.paused_hosts.borrow().contains(host));
        panel_content(
            host,
            paused,
            self.active_blocked(),
            self.panel_permissions(),
        )
    }

    /// Clic en el escudo: abre el panel con los bloqueos del sitio y la pausa. En páginas
    /// internas no hay sitio y el botón ya está deshabilitado, así que no abre nada.
    fn open_shield_panel(&mut self) {
        self.site_permissions = None;
        let Some(info) = self.shield_panel_info() else {
            return;
        };
        self.shield_panel_tab = self.strip.active_id();
        self.window.show_shield_panel(info);
        self.ask_panel_permissions();
    }

    /// Pausa o reanuda el bloqueo de anuncios en el sitio activo y recarga la página para que
    /// el cambio se vea. Las amenazas se siguen deteniendo aunque el sitio esté en pausa.
    fn toggle_shield_pause(&mut self) {
        let Some(host) = self.active_shield_host() else {
            return;
        };
        let now_paused = {
            let mut paused = self.paused_hosts.borrow_mut();
            let now_paused = !paused.remove(&host);
            if now_paused {
                paused.insert(host);
            }
            settings::save_in_background(
                self.paths.persona_settings.clone(),
                settings::Change::PausedSites(paused.clone()),
            );
            now_paused
        };
        // El guion del sitio se quita o vuelve antes de recargar.
        self.script_generation
            .set(self.script_generation.get().wrapping_add(1));
        self.reload_active();
        if now_paused {
            self.window.flash(
                "Escudo en pausa aquí. Si el sitio ya funciona, déjelo así; si no, el problema es \
                 otro.",
            );
        }
    }

    /// El guardián detuvo una navegación a un sitio peligroso: la pestaña muestra el aviso.
    fn show_warning(&mut self, id: TabId, url: String) {
        // Sin la dirección en el registro (CLAUDE.md, regla 6).
        log::info!("sitio peligroso detenido por el escudo");
        let page = tn_pages::warning_url(&url);
        self.blocked.insert(id, url);
        if let Some(Slot::Ready(view)) = self.slots.get(&id)
            && let Err(err) = view.navigate(&page)
        {
            log::warn!("no se pudo mostrar el aviso del escudo: {err}");
        }
    }

    /// Mensaje del puente. Solo llega desde el origen interno (lo comprueba `tn-webview` con el
    /// origen del evento). Aquí se mira qué página interna lo mandó y se valida con los tipos
    /// estrictos de `tn-pages`: cada página solo puede pedir lo suyo.
    fn on_internal_message(&mut self, id: TabId, json: &str) {
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return;
        };
        let page = view.url().ok().as_deref().and_then(tn_pages::page_of);
        let Some(message) = page.and_then(|page| tn_pages::parse(json, page).map(|m| (page, m)))
        else {
            log::warn!("mensaje del puente no reconocido: descartado");
            // La página de contraseñas queda esperando una respuesta que no vendría (G11B-03).
            if page == Some(InternalPage::Passwords) && self.vault_on() {
                self.reply_passwords(
                    id,
                    PageReply::Failed {
                        mensaje: "No se pudo completar la acción. Intente de nuevo.".to_owned(),
                    },
                );
            }
            return;
        };
        match message {
            (_, PageMessage::WarningGoBack) => self.on_warning_choice(id, false),
            (_, PageMessage::WarningProceed) => self.on_warning_choice(id, true),
            (
                _,
                PageMessage::Consent {
                    version,
                    smartscreen,
                    actualizaciones,
                },
            ) => self.on_consent(
                id,
                settings::Consent {
                    version,
                    date: settings::iso_utc(store_worker::now_ms()),
                    smartscreen,
                    updates: actualizaciones,
                },
            ),
            // Nueva pestaña: las cifras salen de aquí (sin disco) y los sitios, de la base.
            (page, PageMessage::HomeQuery) => {
                self.hand_blocked_to_store();
                let idle = self
                    .suspended
                    .iter()
                    .filter(|tab| matches!(self.slots.get(*tab), Some(Slot::Ready(_))))
                    .count();
                self.store.page_job(
                    PageTicket {
                        tab: id.get(),
                        page,
                    },
                    PageJob::Home {
                        blocked: self.blocked_total.get(),
                        idle: u32::try_from(idle).unwrap_or(u32::MAX),
                        profile: ProfileLabel {
                            name: self.context_name(self.context),
                            main: self.context_name(tn_profiles::MAIN_CONTEXT_ID),
                            is_main: self.context == tn_profiles::MAIN_CONTEXT_ID,
                            private: self.private.is_some(),
                            tor: self.private == Some(PrivateKind::Tor),
                        },
                    },
                );
            }
            // Importar: un hilo propio lee los archivos (ver `app/importar_flow.rs`).
            (page, message @ (PageMessage::ImportSources | PageMessage::Import { .. })) => {
                self.on_import_message(id, page, message);
            }
            // Borrar datos: lo del motor primero y luego el historial (ver `app/sitio_flow.rs`).
            (page, request @ PageMessage::DataClear { .. }) => {
                self.clear_browsing_data(id, page, request);
            }
            // Ajustes: no tocan la base; se atienden aquí (ver `app/ajustes_flow.rs`).
            (InternalPage::Settings, other) => self.on_settings_message(id, other),
            // «¿Qué perfil quiere abrir?»: no toca la base (ver `app/perfiles_flow.rs`).
            (InternalPage::Profiles, other) => self.on_profiles_message(id, other),
            // Contraseñas: su propio controlador y su propia conexión a la base (ver
            // `app/passwords_flow.rs`).
            (InternalPage::Passwords, other) => self.on_passwords_message(id, other),
            // Editar un enlace desde el administrador: la dirección escrita pasa por las mismas
            // reglas que la barra de direcciones antes de llegar a la base.
            (
                InternalPage::Bookmarks,
                PageMessage::BookmarkEdit {
                    id: mark,
                    titulo,
                    url,
                },
            ) => match address::resolve(&url).filter(|u| store_worker::is_recordable(u)) {
                Some(url) => self.store.page_job(
                    PageTicket {
                        tab: id.get(),
                        page: InternalPage::Bookmarks,
                    },
                    PageJob::Page(PageMessage::BookmarkEdit {
                        id: mark,
                        titulo: titulo.trim().to_owned(),
                        url,
                    }),
                ),
                None => self.page_replies.push((
                    id,
                    InternalPage::Bookmarks,
                    PageReply::Failed {
                        mensaje: "La dirección no es válida. Use una dirección web, por \
                                      ejemplo https://ejemplo.com."
                            .into(),
                    },
                )),
            },
            (page, PageMessage::DownloadsFolder) => {
                self.open_downloads_folder();
                self.page_replies.push((id, page, PageReply::Done));
            }
            (page, other) => {
                if matches!(other, PageMessage::DownloadsClear) {
                    self.forget_finished_downloads(i64::MIN);
                }
                self.store.page_job(
                    PageTicket {
                        tab: id.get(),
                        page,
                    },
                    PageJob::Page(other),
                );
            }
        }
    }

    /// Lo que la base devolvió para atender aquí y no en la página.
    fn on_store_event(&mut self, event: StoreEvent) {
        match event {
            StoreEvent::DownloadPath {
                ticket, path, show, ..
            } => {
                // La orden y su aviso son de la ventana donde se pidió.
                let home = self.win_id;
                if let Some((win, _)) = self.find_tab_anywhere(ticket.tab) {
                    self.activate_window(win);
                }
                self.open_saved_download(path, show);
                self.activate_window(home);
            }
            StoreEvent::HasDownloads(any) => {
                self.each_window(|app| app.window.set_saved_downloads(any));
            }
            StoreEvent::Bookmark { ticket, url } => {
                let Some((_, id)) = self.find_tab_anywhere(ticket.tab) else {
                    return;
                };
                // Las mismas reglas que la barra de direcciones: solo direcciones web.
                let url = url.as_deref().and_then(address::resolve);
                let Some(url) = url.filter(|url| store_worker::is_recordable(url)) else {
                    self.page_replies.push((
                        id,
                        ticket.page,
                        PageReply::Failed {
                            mensaje: "Ese marcador ya no existe.".into(),
                        },
                    ));
                    return;
                };
                let home = self.win_id;
                if let Some(win) = self.window_of_tab(id) {
                    self.activate_window(win);
                }
                self.open_background(&url);
                self.activate_window(home);
            }
        }
    }

    /// Decisión en la página de aviso. Solo vale si esa pestaña de verdad tiene un sitio
    /// detenido.
    fn on_warning_choice(&mut self, id: TabId, proceed: bool) {
        let Some(url) = self.blocked.remove(&id) else {
            return;
        };
        let can_go_back = self.strip.get(id).is_some_and(Tab::can_go_back);
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return;
        };
        let result = if proceed {
            if let Some(host) = address::site_host(&url) {
                self.allowed_hosts.borrow_mut().insert(host);
            }
            log::info!("la persona abrió un sitio detenido por el escudo");
            view.navigate(&url)
        } else if can_go_back {
            view.go_back()
        } else {
            view.navigate(tn_pages::NEW_TAB_URL)
        };
        if let Err(err) = result {
            log::warn!("no se pudo atender la decisión del aviso: {err}");
        }
    }

    /// Busca una versión nueva (como mucho una vez al día, ver `update`). Solo la ventana
    /// principal del perfil principal, nunca la privada.
    pub(crate) fn start_update_check(&mut self) {
        if self.private.is_some() || self.context != DEFAULT_CONTEXT || self.update_ready.is_some()
        {
            return;
        }
        let Some(root) = self.paths.settings.parent() else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.waker;
        crate::update::start_check(
            crate::update::dir_in(root),
            u64::try_from(store_worker::now_ms()).unwrap_or(0),
            move |event| {
                // Si la aplicación ya se fue, nadie lo recoge: se instala igual al cerrar.
                let _ = tx.send(event);
                waker.wake();
            },
        );
        self.update_ready = Some(rx);
    }

    /// Recoge la versión que dejó lista [`App::start_update_check`], si ya llegó.
    fn poll_update(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(job) = &self.update_ready else {
            return;
        };
        loop {
            match job.try_recv() {
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                Ok(event) => Self::on_update_event(&event),
            }
        }
    }

    /// Aviso de Windows propio (un solo botón, se va solo): la versión nueva se instala sola
    /// al cerrar, o ya se instaló.
    fn on_update_event(event: &crate::update::UpdateEvent) {
        use crate::update::UpdateEvent;
        let (title, body) = match event {
            UpdateEvent::Ready(version) => (
                "Hay una versión nueva de TECNO NAV".to_owned(),
                format!(
                    "No tiene que hacer nada. La versión {version} se instala sola al cerrar TECNO NAV o la próxima vez que lo abra. Sus datos no se tocan."
                ),
            ),
            UpdateEvent::Installed(version) => (
                "TECNO NAV se actualizó".to_owned(),
                format!(
                    "Ya tiene la versión {version}. Sus marcadores, su historial y sus contraseñas siguen igual."
                ),
            ),
        };
        if let Err(err) = tn_shell::show_own_toast(&title, &body, "Actualización automática") {
            log::warn!("actualización: Windows no mostró el aviso: {err}");
        }
    }

    /// La persona respondió el consentimiento: se guarda (fuera del hilo de interfaz), se
    /// aplica SmartScreen a las vistas abiertas y la pestaña sigue a la nueva pestaña.
    fn on_consent(&mut self, id: TabId, consent: settings::Consent) {
        log::info!(
            "consentimiento versión {}: SmartScreen {}, actualizaciones {}",
            consent.version,
            if consent.smartscreen { "sí" } else { "no" },
            if consent.updates { "sí" } else { "no" }
        );
        if consent.updates {
            self.start_update_check();
        }
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::Consent(consent.clone()),
        );
        let smartscreen = consent.smartscreen && self.private.is_none();
        // Quien ya había respondido antes no vuelve a ver «Para empezar».
        let returning = self.consent.is_some();
        self.consent = Some(consent);
        for slot in self.slots.values() {
            if let Slot::Ready(view) = slot
                && let Err(err) = view.set_reputation_checking(smartscreen)
            {
                log::warn!("no se pudo cambiar SmartScreen en una vista: {err}");
            }
        }
        if let Some(Slot::Ready(view)) = self.slots.get(&id)
            && let Err(err) = view.navigate(&if returning {
                tn_pages::NEW_TAB_URL.to_owned()
            } else {
                format!("{}#empezar", tn_pages::NEW_TAB_URL)
            })
        {
            log::warn!("no se pudo ir a la nueva pestaña tras el consentimiento: {err}");
        }
    }

    /// Entrega las respuestas de la base a sus páginas internas.
    ///
    /// `post_json` llega al documento actual sea cual sea su origen. Por eso solo se entrega si
    /// la pestaña no está navegando (el aviso de navegación de WebView2 llega a la cola antes
    /// de que cambie el documento, y esto corre después de atender la cola) y si sigue en la
    /// misma página interna que pidió. Mientras carga, la respuesta espera; si la pestaña se
    /// fue a otra página, se descarta.
    fn deliver_page_replies(&mut self) {
        let pending = std::mem::take(&mut self.page_replies);
        for (id, page, reply) in pending {
            let Some(tab) = self.tab_anywhere(id) else {
                continue;
            };
            let Some(Slot::Ready(view)) = self.slots.get(&id) else {
                continue;
            };
            if tab.is_loading() {
                self.page_replies.push((id, page, reply));
                continue;
            }
            let current = view.url().ok().as_deref().and_then(tn_pages::page_of);
            if current != Some(page) {
                continue;
            }
            // La respuesta puede llevar una contraseña revelada o el CSV exportado: se borra.
            if let Err(err) = view.post_json(&zeroize::Zeroizing::new(reply.to_json())) {
                log::warn!("no se pudo responder a la página interna: {err}");
            }
        }
    }

    /// El documento principal terminó de armarse: se ocultan los huecos de anuncios.
    fn on_dom_ready(&mut self, id: TabId) {
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return;
        };
        let Ok(url) = view.url() else {
            return;
        };
        let Some(host) = address::site_host(&url) else {
            return;
        };
        if shield::is_internal(&url) || self.paused_hosts.borrow().contains(&host) {
            return;
        }
        // Las listas apagan el ocultamiento genérico en direcciones locales (`$generichide`):
        // ahí solo aplican reglas propias del sitio.
        let Some(css) = self.shield.borrow().cosmetic_css(&url) else {
            return;
        };
        if let Err(err) = view.execute_script(&shield::cosmetic_script(&css)) {
            log::warn!("no se pudo aplicar el filtro cosmético: {err}");
        }
    }

    fn on_process_failed(&mut self, id: TabId, failure: ProcessFailure) {
        match failure {
            ProcessFailure::RenderUnresponsive => {
                // WebView2 repite este aviso cada pocos segundos mientras la página no responde:
                // no es una caída. Se deja la página y se avisa una vez por pestaña.
                if self.unresponsive.insert(id) {
                    log::warn!("una página no responde; se deja como está");
                }
            }
            ProcessFailure::RenderExited => {
                log::warn!("falló el proceso de una página: {failure:?}");
                self.unresponsive.remove(&id);
                self.audible.remove(&id);
                let url = self
                    .strip
                    .get(id)
                    .map(|tab| tab.url().to_owned())
                    .unwrap_or_default();
                self.strip.set_crashed(id, true);
                self.set_loading(id, false);
                if let Some(Slot::Ready(view)) = self.slots.get(&id)
                    && let Err(err) = view.show_html(&crash_page::html(&url))
                {
                    log::warn!("no se pudo mostrar la página de fallo: {err}");
                }
                self.refresh_tabs();
                if self.strip.active_id() == Some(id) {
                    self.refresh_active();
                }
            }
            ProcessFailure::BrowserExited => self.recover_browser(),
            ProcessFailure::Other => log::warn!("falló un proceso auxiliar de WebView2"),
        }
    }

    /// Se cerró el proceso principal de WebView2: todas las vistas murieron. Se sueltan, se
    /// crea un entorno nuevo y la pestaña activa se vuelve a cargar; las demás, al activarse.
    fn recover_browser(&mut self) {
        // Cada vista avisa del mismo fallo: con la primera basta. Con el entorno en camino
        // tampoco hay nada que recrear.
        if self.slots.is_empty() || self.environment.is_none() {
            return;
        }
        log::error!("se cerró el proceso principal de WebView2; se recrea el entorno");
        // Las vistas que seguían por sus descargas murieron con el motor, y sus descargas con
        // ellas.
        self.each_window(App::release_kept_downloads);
        self.slots.clear();
        self.suspended.clear();
        self.audible.clear();
        // Sin vistas no hay nada cargando: como en `discard_tab`, se apaga en todas las pestañas
        // de todas las ventanas.
        self.each_window(|app| {
            let ids: Vec<TabId> = app.strip.tabs().iter().map(|tab| tab.id()).collect();
            for id in ids {
                app.set_loading(id, false);
            }
        });
        self.awaiting_environment.clear();
        self.environment = None;
        self.recovering = true;
        // Las vistas de la pestaña activa de cada ventana se piden ya y esperan al entorno
        // nuevo.
        self.request_environment();
        self.each_window(|app| app.sync_active(None));
    }

    /// Pide el entorno de WebView2 sin bloquear (mismos argumentos del motor siempre). Si no
    /// se puede ni pedir, se trata igual que un fallo de creación.
    fn request_environment(&mut self) {
        let mailbox = self.mailbox.clone();
        let started =
            Environment::create_async(&self.paths.webview_data, &self.engine_args, move |result| {
                mailbox.post(AppEvent::EnvironmentCreated(result))
            });
        if let Err(err) = started {
            self.on_environment_created(Err(err));
        }
    }

    /// Llegó (o falló) el entorno. Con él se crean las vistas que esperaban.
    fn on_environment_created(&mut self, result: tn_webview::Result<Environment>) {
        let environment = match result {
            Ok(environment) => environment,
            Err(err) => {
                let recovering = std::mem::take(&mut self.recovering);
                if recovering {
                    // Igual que antes: se registra y el navegador sigue sin vistas vivas.
                    log::error!("no se pudo recrear el entorno de WebView2: {err}");
                    for id in std::mem::take(&mut self.awaiting_environment) {
                        self.slots.remove(&id);
                    }
                } else {
                    // El arranque no puede seguir: se cierra y `main` devuelve el error.
                    log::error!("no se pudo crear el entorno de WebView2: {err}");
                    self.startup_error = Some(err.to_string());
                    self.window.close();
                }
                return;
            }
        };
        self.recovering = false;
        let mut environment = environment;
        environment.set_in_private(self.private.is_some());
        match environment.browser_version() {
            Ok(version) => log::info!("motor WebView2 {version}"),
            Err(err) => log::warn!("no se pudo leer la versión del motor WebView2: {err}"),
        }
        self.environment = Some(environment);
        for id in std::mem::take(&mut self.awaiting_environment) {
            // Una pestaña cerrada mientras tanto ya no tiene entrada en espera.
            if matches!(self.slots.get(&id), Some(Slot::Creating { .. })) && !self.request_view(id)
            {
                self.slots.remove(&id);
            }
        }
    }

    /// Error de arranque que debe terminar el programa, si lo hubo.
    pub fn take_startup_error(&mut self) -> Option<String> {
        self.startup_error.take()
    }

    /// `Some` si la persona pidió reiniciar TECNO NAV (Ajustes › Desarrollo): los procesos del
    /// motor que hay que dejar terminar antes de abrir el programa otra vez.
    pub fn take_relaunch(&mut self) -> Option<Vec<u32>> {
        self.relaunch.take()
    }

    /// Procesos del navegador del motor que usó esta ventana.
    pub fn engine_process_ids(&self) -> Vec<u32> {
        self.engine_pids.clone()
    }

    /// ¿El gestor de contraseñas está a la mano? Nunca en una ventana privada: no ofrece guardar,
    /// no rellena y su página no se abre.
    fn vault_on(&self) -> bool {
        vault_flow::vault_enabled() && self.private.is_none()
    }

    fn on_view_created(&mut self, id: TabId, result: tn_webview::Result<WebView>) {
        // Sin entrada en espera, la pestaña se cerró mientras se creaba: la vista se suelta.
        let Some(Slot::Creating { url, request }) = self.slots.remove(&id) else {
            return;
        };
        if self.strip.get(id).is_none() {
            return;
        }
        let view = match result {
            Ok(view) => view,
            Err(err) => {
                log::error!("no se pudo crear la vista web: {err}");
                self.strip.set_title(id, "No se pudo abrir la pestaña");
                self.refresh_tabs();
                return;
            }
        };

        let engine = view.browser_process_id();
        if engine != 0 && !self.engine_pids.contains(&engine) {
            self.engine_pids.push(engine);
        }
        let mailbox = self.mailbox.clone();
        view.set_event_handler(move |event| mailbox.post(AppEvent::Web(id, event)));
        self.configure_interfaz(id, &view);
        let mailbox = self.mailbox.clone();
        view.set_key_handler(move |key| {
            // Con el foco en la página, Esc también cierra el panel abierto.
            if key.virtual_key == shortcuts::VK_ESCAPE
                && !(key.ctrl || key.shift || key.alt)
                && tn_shell::escape_open_panel()
            {
                return true;
            }
            match shortcuts::command_for(key.virtual_key, key.ctrl, key.shift, key.alt) {
                Some(command) => {
                    mailbox.post(AppEvent::TabCommand(id, command));
                    true
                }
                None => false,
            }
        });

        // Interfaz propia de la vista: descargas e imprimir (ver `descargas_flow`).

        let is_active = self.strip.active_id() == Some(id);
        let minimized = self.minimized_since.is_some();
        self.place(&view, is_active && !minimized);
        // Lo que se ve mientras la página no se dibuja: blanco, nunca negro. Es también el fondo
        // de las páginas que no pintan el suyo, así que no sigue el tema: una página sin modo
        // nocturno sobre fondo oscuro dejaría su texto negro sobre negro.
        if let Err(err) = view.set_background(PAGE_BACKGROUND) {
            log::warn!("no se pudo fijar el fondo de la vista: {err}");
        }
        // Antes de navegar: las páginas internas necesitan su origen y la primera página debe
        // salir ya en el tema de la interfaz.
        if let Err(err) =
            view.map_internal_host(tn_pages::INTERNAL_HOST, &self.paths.internal_pages)
        {
            log::warn!("no se pudo preparar el origen de las páginas internas: {err}");
        }
        if let Err(err) = view.set_color_scheme(self.window.theme() == Theme::Dark) {
            log::warn!("no se pudo fijar el esquema de color: {err}");
        }
        // Las páginas de error de red son las propias (`error_page`), no las del motor.
        if let Err(err) = view.set_builtin_error_page(false) {
            log::warn!("no se pudo apagar la página de error del motor: {err}");
        }
        // Solo las páginas internas pueden hablar con el navegador.
        view.set_internal_origin(tn_pages::INTERNAL_ORIGIN);
        // Las herramientas de desarrollo (F12) son una ventana del motor: llevan nuestro ícono.
        tn_shell::brand_engine_windows(view.browser_process_id());
        // SmartScreen solo si la persona lo aceptó; la vista nace con él apagado. La ventana
        // privada no lo usa: le mandaría a Microsoft las direcciones que se visitan.
        if self.private.is_none()
            && self.consent.as_ref().is_some_and(|c| c.smartscreen)
            && let Err(err) = view.set_reputation_checking(true)
        {
            log::warn!("no se pudo activar SmartScreen: {err}");
        }
        self.attach_shield(id, &view);
        self.night_for_view(&view, &url);
        self.passkeys_for_view(id, &view);
        self.push_for_view(id, &view);

        let is_popup = request.is_some();
        let started = match request {
            Some(request) => request.fulfill(&view),
            None if url.is_empty() => view.navigate(tn_pages::NEW_TAB_URL),
            None => view.navigate(&url),
        };
        if let Err(err) = started {
            log::warn!("no se pudo iniciar la navegación: {err}");
        }

        if is_active && minimized {
            // Minimizada: no se toma el foco.
        } else if is_active {
            if url.is_empty() && !is_popup {
                // Pestaña nueva: el usuario va a escribir una dirección.
                self.window.focus_address();
            } else if let Err(err) = focus_page(&self.window, &self.page_focus_pending, &view) {
                log::warn!("no se pudo dar el foco a la página: {err}");
            }
        } else if let Err(err) = view.set_low_memory(true) {
            log::warn!("no se pudo bajar el uso de memoria de una vista oculta: {err}");
        }
        if is_active
            && minimized
            && let Err(err) = view.set_low_memory(true)
        {
            log::warn!("no se pudo bajar el uso de memoria de la vista minimizada: {err}");
        }
        if self.muted.contains(&id)
            && let Err(err) = view.set_muted(true)
        {
            log::warn!("no se pudo silenciar la página: {err}");
        }
        self.slots.insert(id, Slot::Ready(view));
        self.memory_dirty = true;
    }

    /// Clic en la bocina de una pestaña: la silencia o le devuelve el sonido.
    fn toggle_mute(&mut self, id: TabId) {
        let muted = !self.muted.contains(&id);
        if let Some(Slot::Ready(view)) = self.slots.get(&id)
            && let Err(err) = view.set_muted(muted)
        {
            log::warn!("no se pudo cambiar el sonido de la página: {err}");
            return;
        }
        if muted {
            self.muted.insert(id);
            log::info!("pestaña silenciada");
        } else {
            self.muted.remove(&id);
            log::info!("pestaña con sonido de nuevo");
        }
        self.refresh_tabs();
    }

    // ---- Pestañas ------------------------------------------------------------------------

    /// Abre una pestaña activa en el contexto `context`. Con `request`, la pestaña recibe esa
    /// ventana emergente.
    fn open_tab(&mut self, url: &str, request: Option<NewWindowRequest>, context: u32) -> TabId {
        let position = if request.is_some() {
            OpenPosition::AfterActive
        } else {
            OpenPosition::End
        };
        self.open_tab_in(url, request, context, position)
    }

    /// Abre una pestaña activa, sin ventana emergente, en la posición `position`.
    fn open_tab_at(&mut self, url: &str, position: OpenPosition, context: u32) -> TabId {
        self.open_tab_in(url, None, context, position)
    }

    fn open_tab_in(
        &mut self,
        url: &str,
        request: Option<NewWindowRequest>,
        context: u32,
        position: OpenPosition,
    ) -> TabId {
        // Con el gestor apagado, su dirección abre una nueva pestaña (ver `vault_flow`).
        let url = if vault_flow::is_hidden_page(url, self.vault_on()) {
            tn_pages::NEW_TAB_URL
        } else {
            url
        };
        let before = self.strip.active_id();
        let id = self.strip.open_in(url, context, position, true);
        self.begin_create(id, url.to_owned(), request);
        self.sync_active(before);
        self.session_dirty = true;
        id
    }

    /// Una dirección no cargó: la pestaña muestra la página de error propia. Vale también para
    /// una pestaña de fondo (su vista ya existe y recibe el HTML en el acto). Solo `http` y
    /// `https`: lo demás (archivos, páginas internas) se queda como el motor lo dejó.
    fn on_navigation_failed(&mut self, id: TabId, failure: tn_webview::NavigationFailure) {
        if !crash_page::is_web_url(&failure.url) {
            return;
        }
        // El motor puede reintentar solo una página que falló y avisar un corte (`Interrupted`)
        // de la misma dirección: no se reemplaza la explicación ya mostrada, más precisa.
        if failure.kind == tn_webview::NavFailureKind::Interrupted
            && self
                .strip
                .get(id)
                .is_some_and(|tab| tab.is_crashed() && tab.url() == failure.url)
        {
            return;
        }
        self.forget_failed_visit(id, &failure.url);
        // Registro sin dirección: solo el tipo de fallo.
        log::info!("una página no cargó: {:?}", failure.kind);
        // Mismo trato que la página de fallo: la pestaña conserva la dirección que falló (la
        // barra la sigue mostrando y recargar vuelve a ella) y su título no se reemplaza.
        self.strip.set_crashed(id, true);
        self.strip.set_url(id, &failure.url);
        if let Some(Slot::Ready(view)) = self.slots.get(&id)
            && let Err(err) = view.show_html(&error_page::html(failure.kind, &failure.url))
        {
            log::warn!("no se pudo mostrar la página de error: {err}");
        }
        self.session_dirty = true;
        self.refresh_tabs();
        if self.strip.active_id() == Some(id) {
            self.refresh_active();
        }
    }

    /// La persona pidió seguir a un servidor suyo (de su red o abierto por su dirección IP) con un
    /// certificado no válido. Se pregunta
    /// en la interfaz propia, y solo si la pestaña a la vista muestra la página de error de esa
    /// dirección y la persona tocó el enlace: en cualquier otra página, o desde un guion, no hace
    /// nada.
    fn ask_unsafe_certificate(&mut self, id: TabId) {
        let url = match self.strip.get(id) {
            Some(tab) if tab.is_crashed() && self.strip.active_id() == Some(id) => {
                tab.url().to_owned()
            }
            _ => return,
        };
        if !tn_webview::can_accept_certificate(&url) {
            return;
        }
        let Some(host) = address::site_host(&url) else {
            return;
        };
        let answer = self.window.show_page_dialog(&tn_shell::PageDialog {
            title: "Conexión no segura".to_owned(),
            message: format!(
                "TECNO NAV no puede confirmar que {host} sea el servidor que usted espera. \
                 Alguien en el camino podría ver o cambiar lo que escriba ahí.\n\nSi continúa, lo \
                 hace bajo su propio riesgo. Vale hasta cerrar TECNO NAV, y la bóveda no llenará \
                 contraseñas ahí."
            ),
            fields: Vec::new(),
            confirm: "Continuar",
            cancel: Some("No continuar"),
            extra: None,
            own: true,
            timeout: None,
        });
        if !matches!(answer, tn_shell::PageAnswer::Accepted(_)) {
            self.with_active_view(|view| view.focus());
            return;
        }
        // Mientras se preguntaba, la pestaña pudo cambiar.
        let same = self.strip.active_id() == Some(id)
            && (self.strip.get(id)).is_some_and(|tab| tab.is_crashed() && tab.url() == url);
        let accepted = match self.slots.get(&id) {
            Some(Slot::Ready(view)) if same => view.accept_certificate(&url),
            _ => false,
        };
        if accepted {
            log::info!("certificado no válido aceptado por la persona");
            self.navigate_active(url);
        }
    }

    /// "Recargar" del menú de una pestaña, aunque no sea la activa. Con vista viva se recarga;
    /// sin vista (aún no creada, en creación o suspendida) no se hace nada: la pestaña carga su
    /// dirección al activarse, que equivale a recargarla. Una pestaña caída tampoco se toca
    /// desde aquí: se recupera al activarla (Ctrl+R).
    fn reload_tab(&mut self, id: TabId) {
        if self.suspended.contains(&id) || self.strip.get(id).is_none_or(Tab::is_crashed) {
            return;
        }
        if let Some(Slot::Ready(view)) = self.slots.get(&id)
            && let Err(err) = view.reload()
        {
            log::warn!("no se pudo recargar: {err}");
        }
    }

    /// "Duplicar" del menú: abre la misma dirección en una pestaña nueva a la derecha, en el
    /// mismo contexto, y la activa (como Chrome). Las páginas internas se duplican igual. El
    /// historial de atrás/adelante no se copia (WebView2 no permite clonar una vista con su
    /// historial) y la copia nunca queda fijada, aunque el original lo esté.
    fn duplicate_tab(&mut self, id: TabId) {
        let Some((url, context)) = self
            .strip
            .get(id)
            .map(|tab| (tab.url().to_owned(), tab.context()))
        else {
            return;
        };
        self.open_tab_at(&url, OpenPosition::AfterTab(id), context);
    }

    /// Cierra `doomed` conservando `keep`: "Cerrar otras pestañas" y "Cerrar las pestañas de la
    /// derecha". La pestaña clicada queda activa (como en Chrome) y cada cierre pasa por
    /// [`App::close_tab`], el mismo camino de siempre (sesión, memoria, vistas). Las fijadas no
    /// vienen en `doomed`: la franja las excluye.
    fn close_many(&mut self, keep: TabId, doomed: Vec<TabId>) {
        if doomed.is_empty() {
            return;
        }
        self.switch_tab(|strip| strip.activate(keep).then_some(keep));
        let count = doomed.len();
        for id in doomed {
            self.close_tab(id);
        }
        self.say_closed(count);
    }

    /// Ctrl+Shift+T o "Reabrir pestaña cerrada": vuelve la última cerrada en su posición y la
    /// activa. Sin historial de atrás/adelante (solo vuelve su dirección).
    fn reopen_closed_tab(&mut self) {
        // Lo último que se cerró pudo ser una ventana entera: vuelve ella (como en Chrome).
        if ventanas_flow::window_goes_first(
            self.strip.last_closed_seq(),
            self.closed_windows.last().map(|w| w.seq),
        ) {
            self.reopen_closed_window();
            return;
        }
        let before = self.strip.active_id();
        let Some(id) = self.strip.reopen_closed() else {
            return;
        };
        let url = self
            .strip
            .get(id)
            .map(|tab| tab.url().to_owned())
            .unwrap_or_default();
        self.begin_create(id, url, None);
        self.sync_active(before);
        self.session_dirty = true;
        self.refresh_tabs();
    }

    fn close_tab(&mut self, id: TabId) {
        let before = self.strip.active_id();
        let context = self.strip.get(id).map_or(DEFAULT_CONTEXT, Tab::context);
        // Las páginas caídas y la de consentimiento no se pueden reabrir: no entran a la pila.
        let remember = self
            .strip
            .get(id)
            .is_some_and(|tab| !tab.is_crashed() && !tab.url().starts_with(tn_pages::CONSENT_URL));
        let closed = if remember {
            self.strip.close_remembering(id)
        } else {
            self.strip.close(id)
        };
        let Some(closed) = closed else {
            return;
        };
        self.keep_downloading(id);
        self.forget_tab(id);
        self.session_dirty = true;
        self.memory_dirty = true;
        self.refresh_can_reopen();
        if closed.was_last {
            // Siempre queda una pestaña: cerrar la última abre una nueva, en su contexto.
            self.open_tab("", None, context);
        } else {
            self.sync_active(before);
        }
    }

    /// Suelta todo lo que la aplicación guarda de la pestaña `id` (que ya salió de su franja):
    /// su vista (soltarla la cierra; soltar una ventana emergente pendiente la bloquea) y los
    /// mapas por pestaña. Los identificadores no se reutilizan, así que nada queda colgando.
    fn forget_tab(&mut self, id: TabId) {
        self.slots.remove(&id);
        self.icons.remove(&id);
        self.hidden_since.remove(&id);
        self.suspended.remove(&id);
        self.suspend_refused.remove(&id);
        self.audible.remove(&id);
        self.muted.remove(&id);
        self.forget_pip(id);
        self.forget_downloads_of(id);
        self.loading_since.remove(&id);
        self.load_checked.remove(&id);
        self.blocked.remove(&id);
        self.blocked_counts.borrow_mut().remove(&id);
        self.typed_nav.remove(&id);
        self.history_url.remove(&id);
        self.titled.remove(&id);
        self.stateless_page.remove(&id);
        self.fresh_visit.remove(&id);
        self.awaiting_environment.retain(|waiting| *waiting != id);
        self.interfaz_tab_closed(id);
    }

    fn switch_tab(&mut self, activate: impl FnOnce(&mut TabStrip) -> Option<TabId>) {
        let before = self.strip.active_id();
        if activate(&mut self.strip).is_some() {
            self.sync_active(before);
            // Si quedó «cargando» sin aviso de fin del motor, la vista lo comprueba ahora.
            if let Some(id) = self.strip.active_id()
                && let Some(Slot::Ready(view)) = self.slots.get(&id)
            {
                view.check_loading();
            }
        }
    }

    /// La ventana se minimizó o se restauró. Minimizada, la vista activa no se ve: se oculta
    /// al motor, baja su memoria y, pasado el plazo, la política puede suspenderla.
    fn on_minimized(&mut self, minimized: bool) {
        if minimized == self.minimized_since.is_some() {
            return;
        }
        self.memory_dirty = true;
        if minimized {
            self.minimized_since = Some(Instant::now());
            if let Some(id) = self.strip.active_id() {
                self.passkey_hidden(id);
            }
            self.with_active_view(|view| view.set_visible(false));
            self.with_active_view(|view| view.set_low_memory(true));
            // Minimizada no se dibuja nada: la RAM física propia vuelve a Windows.
            tn_shell::trim_own_memory();
            return;
        }
        self.minimized_since = None;
        let Some(id) = self.strip.active_id() else {
            return;
        };
        self.suspend_refused.remove(&id);
        // El área vigente puede haber cambiado mientras estuvo minimizada (pantalla completa).
        self.content = self.window.content_rect();
        let address_focused = self.window.address_focused();
        if let Some(Slot::Ready(view)) = self.slots.get(&id) {
            // Siempre se fija el nivel normal, también tras un `resume()` exitoso: no está
            // verificado que `resume()` lo restaure (mismo patrón que `sync_active`).
            if self.suspended.remove(&id)
                && let Err(err) = view.resume()
            {
                log::warn!("no se pudo reanudar la vista: {err}");
            }
            if let Err(err) = view.set_low_memory(false) {
                log::warn!("no se pudo restaurar el uso de memoria de la vista: {err}");
            }
            self.place(view, true);
            // Ocultar la vista le quitó el foco; si la persona escribía en la dirección, ahí
            // se queda.
            if !address_focused
                && let Err(err) = focus_page(&self.window, &self.page_focus_pending, view)
            {
                log::warn!("no se pudo dar el foco a la página: {err}");
            }
        }
    }

    /// Pone la interfaz y las vistas de acuerdo con la pestaña activa.
    /// `before` es la pestaña que estaba activa antes del cambio.
    fn sync_active(&mut self, before: Option<TabId>) {
        let mut times = EngineTimes::default();
        let now = self.strip.active_id();
        // La anterior se oculta al final, con la nueva ya mostrada: así nunca queda un hueco sin
        // vista (el fondo de la ventana se vería como un pantallazo).
        let mut to_hide = None;
        if before != now {
            if let Some(previous) = before
                && self.strip.get(previous).is_some()
            {
                self.hidden_since.insert(previous, Instant::now());
                to_hide = Some(previous);
            }
            self.page_fullscreen = false;
            self.interfaz_tab_changed();
            self.session_dirty = true;
            self.memory_dirty = true;
            if self.minimized_since.is_some() {
                // La nueva activa empieza a contar como oculta desde ahora.
                self.minimized_since = Some(Instant::now());
            }
        }

        if let Some(id) = now {
            self.hidden_since.remove(&id);
            self.suspend_refused.remove(&id);
            match self.slots.get(&id) {
                Some(Slot::Ready(view)) => {
                    // No está verificado que `resume()` restaure el nivel normal si la vista
                    // estaba en LOW antes de suspenderse: siempre se fija el nivel, también
                    // tras un `resume()` exitoso. Con la ventana minimizada se baja.
                    if self.suspended.remove(&id)
                        && let Err(err) = times.time("reanudar", || view.resume())
                    {
                        log::warn!("no se pudo reanudar la vista: {err}");
                    }
                    let minimized = self.minimized_since.is_some();
                    if let Err(err) = times.time("memoria", || view.set_low_memory(minimized)) {
                        log::warn!("no se pudo ajustar el uso de memoria de la vista: {err}");
                    }
                    times.time("ubicar", || self.place(view, !minimized));
                    if !minimized
                        && let Err(err) = times.time("foco", || {
                            focus_page(&self.window, &self.page_focus_pending, view)
                        })
                    {
                        log::warn!("no se pudo dar el foco a la página: {err}");
                    }
                }
                Some(Slot::Creating { .. }) => {}
                None => {
                    let url = self
                        .strip
                        .get(id)
                        .map(|tab| tab.url().to_owned())
                        .unwrap_or_default();
                    self.begin_create(id, url, None);
                }
            }
        }

        if let Some(previous) = to_hide
            && let Some(Slot::Ready(view)) = self.slots.get(&previous)
        {
            if let Err(err) = times.time("ocultar", || view.set_visible(false)) {
                log::warn!("no se pudo ocultar la vista anterior: {err}");
            }
            if let Err(err) = times.time("memoria_oculta", || view.set_low_memory(true)) {
                log::warn!("no se pudo bajar el uso de memoria de la vista oculta: {err}");
            }
            self.passkey_hidden(previous);
        }

        times.report();
        self.last_times = times;
        self.refresh_tabs();
        self.refresh_active();
        self.apply_fullscreen();
    }

    fn begin_create(&mut self, id: TabId, url: String, request: Option<NewWindowRequest>) {
        if self.environment.is_none() {
            // El entorno aún no llega: la orden no se pierde, queda en espera.
            self.slots.insert(id, Slot::Creating { url, request });
            if !self.awaiting_environment.contains(&id) {
                self.awaiting_environment.push(id);
            }
            return;
        }
        if self.request_view(id) {
            self.slots.insert(id, Slot::Creating { url, request });
        }
    }

    /// Pide a WebView2 la vista de la pestaña `id`. `false` si no se pudo pedir.
    fn request_view(&self, id: TabId) -> bool {
        let Some(environment) = &self.environment else {
            return false;
        };
        let profile = self.webview_profile(id);
        let mailbox = self.mailbox.clone();
        match environment.create_webview(
            self.window_for_tab(id).handle(),
            profile.as_deref(),
            move |result| {
                mailbox.post(AppEvent::ViewCreated(id, result));
            },
        ) {
            Ok(()) => true,
            Err(err) => {
                log::error!("no se pudo pedir la vista web: {err}");
                false
            }
        }
    }

    /// Contextos de la persona abierta, en orden de presentación.
    fn contexts(&self) -> &[Context] {
        self.registry
            .persona(&self.persona)
            .map_or(&[], |p| p.contexts.as_slice())
    }

    /// Perfil de WebView2 de la pestaña `id`: el de su contexto (`None`, el perfil por omisión).
    fn webview_profile(&self, id: TabId) -> Option<String> {
        let context = self.tab_anywhere(id).map_or(DEFAULT_CONTEXT, Tab::context);
        self.contexts()
            .iter()
            .find(|c| c.id == context)
            .and_then(Context::webview_profile)
    }

    /// Color `0xRRGGBB` del contexto `id`; teal de la marca si no se entiende.
    fn context_color(&self, id: u32) -> u32 {
        self.contexts()
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| parse_color(&c.color))
            .unwrap_or(BRAND_TEAL)
    }

    /// Nombre del contexto `id`; vacío si ya no está en la lista.
    fn context_name(&self, id: u32) -> String {
        self.contexts()
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
            .unwrap_or_default()
    }

    /// Semilla del avatar del contexto `id`: fija por persona y contexto, así el dibujo no cambia
    /// al renombrarlo y dos contextos no se confunden.
    fn context_avatar(&self, id: u32) -> u64 {
        tn_shell::avatar_seed(&format!("{}/{id}", self.persona.as_str()))
    }

    /// Menú del selector de contexto. Cada contexto se abre en su propia ventana (o se trae al
    /// frente la que ya está abierta); el de esta ventana abre una pestaña. También crea uno.
    fn on_context_menu(&mut self) {
        // La ventana privada no tiene perfiles: su botón solo dice qué es.
        if self.private.is_some() {
            return;
        }
        // Otra ventana pudo crear contextos: se relee el archivo de personas, que es pequeño.
        if !self.registry.is_read_only() {
            self.registry = Registry::load(&self.root, store_worker::now_ms());
        }
        let current = self.context;
        let items: Vec<ContextMenuItem> = self
            .contexts()
            .iter()
            .map(|c| ContextMenuItem {
                name: c.name.clone(),
                color: self.context_color(c.id),
                avatar: self.context_avatar(c.id),
                current: c.id == current,
            })
            .collect();
        let can_create = items.len() < MAX_CONTEXTS && !self.registry.is_read_only();
        match self.window.pick_context(&items, can_create) {
            Some(ContextChoice::Open(index)) => {
                if let Some(id) = self.contexts().get(index).map(|c| c.id) {
                    if id == self.context {
                        self.open_tab("", None, id);
                    } else {
                        self.open_context_window(id, None);
                    }
                }
            }
            Some(ContextChoice::Create) => {
                let Some(name) = self.window.prompt_profile_name() else {
                    return;
                };
                // Sin nombre escrito, el perfil toma un número.
                let name = if name.is_empty() {
                    format!("Perfil {}", items.len() + 1)
                } else {
                    name
                };
                match self.registry.add_context(&self.persona, &name) {
                    Ok(id) => {
                        log::info!("contexto nuevo: {id}");
                        // Se guarda antes de lanzar: la ventana nueva lo busca en el archivo.
                        self.open_context_window(id, Some(self.registry.clone()));
                    }
                    Err(err) => log::warn!("no se pudo crear el contexto: {err}"),
                }
            }
            Some(ContextChoice::Manage) => {
                self.open_internal(&format!("{}#personas", tn_pages::SETTINGS_URL));
            }
            None => {}
        }
    }

    /// Abre (o trae al frente) la ventana del contexto `context` de esta persona.
    fn open_context_window(&self, context: u32, save_first: Option<Registry>) {
        let password = self
            .registry
            .persona(&self.persona)
            .is_some_and(Persona::has_password);
        context_window::open_window(
            self.persona_dir.clone(),
            self.persona.clone(),
            context,
            password,
            false,
            save_first,
        );
    }

    /// Título de la ventana: la página, el nombre del contexto (salvo el principal) y la marca.
    fn window_title(&self, page: Option<&str>) -> String {
        let context = (self.context != DEFAULT_CONTEXT && self.private.is_none())
            .then(|| {
                self.contexts()
                    .iter()
                    .find(|c| c.id == self.context)
                    .map(|c| c.name.as_str())
            })
            .flatten();
        let private = self.private.map(PrivateKind::title);
        let mut parts: Vec<&str> = page.into_iter().chain(context).chain(private).collect();
        parts.push(APP_NAME);
        parts.join(" - ")
    }

    fn navigate_active(&mut self, url: String) {
        let Some(id) = self.strip.active_id() else {
            self.open_tab(&url, None, self.context);
            return;
        };
        match self.slots.get_mut(&id) {
            Some(Slot::Ready(view)) => {
                if let Err(err) = view.navigate(&url) {
                    log::warn!("no se pudo navegar: {err}");
                }
                if let Err(err) = focus_page(&self.window, &self.page_focus_pending, view) {
                    log::warn!("no se pudo dar el foco a la página: {err}");
                }
            }
            Some(Slot::Creating { url: pending, .. }) => *pending = url,
            None => self.begin_create(id, url, None),
        }
    }

    fn reload_active(&mut self) {
        let Some(tab) = self.strip.active() else {
            return;
        };
        if tab.is_crashed() {
            // La vista muestra la página de fallo: se vuelve a la dirección de la pestaña.
            let url = tab.url().to_owned();
            if !url.is_empty() {
                self.navigate_active(url);
            }
        } else {
            let id = tab.id();
            let url = tab.url().to_owned();
            match self.slots.get(&id) {
                Some(Slot::Ready(view)) => {
                    if let Err(err) = view.reload() {
                        log::warn!("no se pudo recargar: {err}");
                    }
                }
                // Ya se está creando: la vista cargará la dirección al estar lista.
                Some(Slot::Creating { .. }) => {}
                // Sin vista (nunca llegó o se perdió): se pide de nuevo.
                None => self.begin_create(id, url, None),
            }
        }
    }

    fn find_tab(&self, raw: u64) -> Option<TabId> {
        self.strip
            .tabs()
            .iter()
            .map(Tab::id)
            .find(|id| id.get() == raw)
    }

    // ---- Memoria -------------------------------------------------------------------------

    /// Suspende o descarga las pestañas inactivas que ya cumplieron su plazo o que sobran del
    /// límite, y programa la próxima revisión.
    fn run_memory_policy(&mut self) {
        self.memory_dirty = false;
        self.refresh_lists_if_due();
        // Plazos efectivos: los normales, acortados si el equipo anda justo de memoria.
        let pressure = Self::update_memory_pressure();
        let memory = effective_settings(&self.memory, pressure);
        // Un solo plan para todas las ventanas: el tope de pestañas con vista es del perfil, no
        // de cada ventana (con tres ventanas no se tienen tres veces las vistas).
        let infos = self.memory_infos_all();
        let home = self.win_id;
        for action in plan_memory(&memory, &infos) {
            let (MemoryAction::Suspend(id) | MemoryAction::Discard(id)) = action;
            if let Some(win) = self.window_of_tab(id)
                && self.activate_window(win)
            {
                self.act_on_memory(action);
            }
        }
        self.activate_window(home);

        // Con la ventana minimizada, la pestaña activa también se puede suspender.
        let mut minimized_wait: Option<Duration> = None;
        self.each_window(|app| {
            let wait = app.suspend_minimized_active(memory.suspend_after);
            minimized_wait = match (minimized_wait, wait) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        });

        // La próxima revisión se calcula con el estado posterior a las órdenes: una pestaña
        // recién mandada a suspender ya cuenta como suspendida y no pide revisión inmediata.
        // Si WebView2 se niega, `on_suspended` vuelve a marcar la revisión.
        let wait = match (
            next_check_in(&memory, &self.memory_infos_all()),
            minimized_wait,
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // Una pestaña oculta que aún carga pide revisión cuando venza su protección (R8). Usa
        // el mismo temporizador de la política; no hay uno nuevo.
        let wait = match (wait, self.next_loading_release()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // Igual con la revisión de una carga larga.
        self.check_long_loads();
        let wait = match (wait, self.next_load_check()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // Lo mismo cuando vence la protección de una pestaña con video flotante.
        let wait = match (wait, self.next_pip_release()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // La revisión de listas comparte el temporizador: siempre hay una pendiente.
        let lists_in = self
            .next_list_check
            .saturating_duration_since(Instant::now());
        let wait = wait.map_or(lists_in, |w| w.min(lists_in));
        // El plazo de la bóveda y el vaciado del portapapeles usan este mismo temporizador.
        let wait = match self.vault_timers() {
            Some(vault) => wait.min(vault),
            None => wait,
        };
        // El plazo de una entrega de push en curso, también.
        let wait = match self.next_push_deadline() {
            Some(push) => wait.min(push),
            None => wait,
        };
        // Un solo temporizador de un disparo para todo el perfil: en la ventana actual; las
        // demás no guardan uno viejo.
        for parked in &self.parked {
            parked.window.cancel_tick();
        }
        self.window.schedule_tick(wait.max(MIN_MEMORY_CHECK));
    }

    /// Estado de cada pestaña de todas las ventanas para la política de memoria.
    fn memory_infos_all(&mut self) -> Vec<TabMemoryInfo> {
        let mut all = Vec::new();
        self.each_window(|app| all.extend(app.memory_infos()));
        all
    }

    /// Si ya toca, lanza la revisión periódica de listas en un hilo de un disparo. Su resultado
    /// llega por el mismo canal que la carga del arranque.
    fn refresh_lists_if_due(&mut self) {
        let now = Instant::now();
        if now < self.next_list_check {
            return;
        }
        self.next_list_check = now + self.shield_refresh.every;
        // La carga anterior sigue en curso: se espera a la próxima vuelta.
        if self.shield_updates.is_some() {
            return;
        }
        log::info!("revisión periódica de las listas del escudo");
        self.shield_updates = Some((self.shield_refresh.start)());
    }

    /// Revisa una vez cada pestaña que ya lleva [`LOAD_CHECK_AFTER`] cargando.
    fn check_long_loads(&mut self) {
        let now = Instant::now();
        let due: Vec<TabId> = self
            .loading_since
            .iter()
            .filter(|(id, since)| {
                !self.load_checked.contains(id) && now.duration_since(**since) >= LOAD_CHECK_AFTER
            })
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            self.load_checked.insert(id);
            if let Some(Slot::Ready(view)) = self.slots.get(&id) {
                view.check_loading();
            }
        }
    }

    /// Lo que falta para la próxima revisión de una carga larga ([`LOAD_CHECK_AFTER`]).
    fn next_load_check(&self) -> Option<Duration> {
        let now = Instant::now();
        self.loading_since
            .iter()
            .filter(|(id, _)| !self.load_checked.contains(id))
            .filter_map(|(_, since)| LOAD_CHECK_AFTER.checked_sub(now.duration_since(*since)))
            .min()
            .map(|left| left + Duration::from_millis(100))
    }

    /// Lo que falta para que venza la protección por carga de la pestaña oculta más cercana.
    fn next_loading_release(&self) -> Option<Duration> {
        let now = Instant::now();
        let active: Vec<TabId> = std::iter::once(&self.strip)
            .chain(self.parked.iter().map(|w| &w.strip))
            .filter_map(TabStrip::active_id)
            .collect();
        self.loading_since
            .iter()
            .filter(|(id, _)| !active.contains(id))
            .filter_map(|(_, since)| {
                let left = LOADING_PROTECTION_MAX.checked_sub(now.duration_since(*since))?;
                // Un instante más allá del plazo: `loading_protects` pide estrictamente mayor.
                Some(left + Duration::from_millis(100))
            })
            .min()
    }

    /// Consulta la carga de memoria del equipo (solo en las revisiones de la política) y
    /// devuelve la presión. Registra, sin datos personales, cada vez que cambia de nivel.
    fn update_memory_pressure() -> MemoryPressure {
        let load = tn_shell::system_memory_load();
        let pressure = MemoryPressure::from_load(load);
        let previous = MEMORY_PRESSURE.with(|cell| cell.replace(pressure));
        if previous != pressure {
            match (previous.is_pressured(), pressure.is_pressured()) {
                (false, true) => log::info!(
                    "memoria del equipo al {} %: la política acorta los plazos ({pressure:?})",
                    load.unwrap_or(0)
                ),
                (true, false) => log::info!(
                    "memoria del equipo al {} %: la política vuelve a los plazos normales",
                    load.unwrap_or(0)
                ),
                _ => log::info!("presión de memoria: de {previous:?} a {pressure:?}"),
            }
        }
        pressure
    }

    /// Con la ventana minimizada, suspende la pestaña activa si ya pasó el plazo. Devuelve lo
    /// que falta para que venza, si queda pendiente. La política de `tn-tabs` nunca toca la
    /// activa; aquí cuenta como oculta, pero nunca se descarga.
    fn suspend_minimized_active(&mut self, suspend_after: Duration) -> Option<Duration> {
        let since = self.minimized_since?;
        let id = self.strip.active_id()?;
        let info = self.memory_infos().into_iter().find(|info| info.id == id)?;
        let wait = minimized_suspend_wait(
            suspend_after,
            info.state,
            info.protected,
            info.suspend_refused,
            Instant::now().saturating_duration_since(since),
        )?;
        if wait.is_zero() {
            self.act_on_memory(MemoryAction::Suspend(id));
            return None;
        }
        Some(wait)
    }

    /// Estado de cada pestaña para la política de memoria.
    fn memory_infos(&self) -> Vec<TabMemoryInfo> {
        let now = Instant::now();
        let active = self.strip.active_id();
        self.strip
            .tabs()
            .iter()
            .map(|tab| {
                let id = tab.id();
                let (state, creating) = match self.slots.get(&id) {
                    Some(Slot::Ready(_)) if self.suspended.contains(&id) => {
                        (ViewState::Suspended, false)
                    }
                    Some(Slot::Ready(_)) => (ViewState::Live, false),
                    Some(Slot::Creating { .. }) => (ViewState::Live, true),
                    None => (ViewState::None, false),
                };
                let is_active = active == Some(id);
                let hidden_for = if is_active {
                    Duration::ZERO
                } else {
                    self.hidden_since
                        .get(&id)
                        .map_or(Duration::ZERO, |since| now.duration_since(*since))
                };
                TabMemoryInfo {
                    id,
                    state,
                    is_active,
                    hidden_for,
                    // No se interrumpe lo que suena, lo que aún carga ni lo que se está creando.
                    protected: creating
                        || loading_protects(
                            tab.is_loading(),
                            self.loading_since
                                .get(&id)
                                .map_or(Duration::ZERO, |since| now.duration_since(*since)),
                            !is_active,
                        )
                        || self.audible.contains(&id)
                        // Ni el video flotante, ni mientras se le pregunta a la página por él.
                        || self.pip_protects(id, now)
                        // Ni la que baja un archivo: descargarla soltaría la vista y la
                        // descarga quedaría sin avisos en el panel (ver
                        // `docs/soluciones/descarga-de-emergente-cerrada.md`).
                        || self.downloads.has_live(id.get()),
                    suspend_refused: self.suspend_refused.contains(&id),
                    stateless: self.stateless_page.contains(&id),
                }
            })
            .collect()
    }

    /// Marca la pestaña como cargando o no, y anota desde cuándo carga (R8).
    fn set_loading(&mut self, id: TabId, loading: bool) {
        self.strip.set_loading(id, loading);
        self.load_checked.remove(&id);
        if loading {
            self.loading_since.entry(id).or_insert_with(Instant::now);
        } else {
            self.loading_since.remove(&id);
        }
    }

    fn suspend_tab(&mut self, id: TabId) {
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return;
        };
        let mailbox = self.mailbox.clone();
        if let Err(err) = view.try_suspend(move |result| {
            mailbox.post(AppEvent::Suspended(id, result));
        }) {
            log::warn!("no se pudo pedir la suspensión de una pestaña: {err}");
        }
        // Se da por suspendida desde ya para no repetir la orden mientras llega la respuesta.
        self.suspended.insert(id);
        self.refresh_sleeping();
    }

    fn on_suspended(&mut self, id: TabId, result: tn_webview::Result<bool>) {
        match result {
            Ok(true) => log::info!("pestaña inactiva suspendida"),
            Ok(false) => {
                // WebView2 no la suspendió (por ejemplo, tiene una videollamada abierta). No se
                // reintenta cada segundo: queda así hasta que se active o navegue.
                log::info!("WebView2 no suspendió una pestaña inactiva; no se reintenta");
                self.refuse_suspension(id);
            }
            Err(err) => {
                log::warn!("falló la suspensión de una pestaña: {err}");
                self.refuse_suspension(id);
            }
        }
    }

    fn refuse_suspension(&mut self, id: TabId) {
        self.suspended.remove(&id);
        self.refresh_sleeping();
        // Una pestaña que ya se activó o se cerró no cuenta; la activa solo si sigue minimizada.
        let hidden = self.strip.active_id() != Some(id) || self.minimized_since.is_some();
        if hidden && self.strip.get(id).is_some() {
            self.suspend_refused.insert(id);
        }
        self.memory_dirty = true;
    }

    /// Cierra la vista de una pestaña inactiva. La pestaña queda en la barra con su dirección,
    /// título e ícono; al activarla se vuelve a cargar.
    fn discard_tab(&mut self, id: TabId) {
        if self.strip.active_id() == Some(id) {
            return;
        }
        if self.slots.remove(&id).is_some() {
            log::info!("pestaña inactiva descargada de memoria");
        }
        self.suspended.remove(&id);
        self.suspend_refused.remove(&id);
        self.audible.remove(&id);
        self.forget_pip(id);
        self.set_loading(id, false);
        self.refresh_tabs();
    }

    // ---- Vistas y disposición ------------------------------------------------------------

    fn with_active_view(&self, action: impl FnOnce(&WebView) -> tn_webview::Result<()>) {
        let Some(id) = self.strip.active_id() else {
            return;
        };
        if let Some(Slot::Ready(view)) = self.slots.get(&id)
            && let Err(err) = action(view)
        {
            log::warn!("la vista web rechazó una orden: {err}");
        }
    }

    fn place(&self, view: &WebView, visible: bool) {
        let Rect {
            x,
            y,
            width,
            height,
        } = self.content;
        if let Err(err) = view.set_bounds(x, y, width, height) {
            log::warn!("no se pudo ubicar la vista: {err}");
        }
        if let Err(err) = view.set_visible(visible) {
            log::warn!("no se pudo mostrar u ocultar la vista: {err}");
        }
    }

    /// Ajusta solo la vista activa. Las ocultas (y las suspendidas) no se tocan: cambiarles el
    /// tamaño hace trabajar a su página y podría reanudarlas. `place` les da el tamaño vigente
    /// al activarlas.
    fn layout(&self) {
        let Rect {
            x,
            y,
            width,
            height,
        } = self.content;
        if let Some(id) = self.strip.active_id()
            && let Some(Slot::Ready(view)) = self.slots.get(&id)
            && let Err(err) = view.set_bounds(x, y, width, height)
        {
            log::warn!("no se pudo ajustar la vista: {err}");
        }
    }

    fn apply_fullscreen(&mut self) {
        let wanted = self.page_fullscreen || self.user_fullscreen;
        if self.window.is_fullscreen() != wanted {
            self.window.set_fullscreen(wanted);
        }
        // El aviso de cambio de área puede llegar mientras se atiende este evento y perderse:
        // se lee el valor vigente.
        self.content = self.window.content_rect();
        self.layout();
    }

    // ---- Interfaz ------------------------------------------------------------------------

    /// Pide a la base el ícono guardado de las pestañas que no tienen (las restauradas que aún
    /// no cargaron), una vez por servidor y sesión.
    fn ask_saved_favicons(&mut self) {
        let mut hosts: Vec<String> = Vec::new();
        for tab in self.strip.tabs() {
            if self.icons.contains_key(&tab.id()) {
                continue;
            }
            if let Some(icon) = tn_pages::page_of(tab.url()).and_then(page_icons::icon) {
                self.icons.insert(tab.id(), icon);
                continue;
            }
            let Some(host) = favicon_cache::host_of(tab.url()) else {
                continue;
            };
            if let Some(bytes) = self.favicon_cache.get(tab.url()) {
                // Ya se conoce en esta sesión: no hace falta la base.
                let bytes: Rc<[u8]> = Rc::from(&bytes[..]);
                self.icons.insert(tab.id(), bytes);
                continue;
            }
            if self.favicons_asked.insert(host.clone()) {
                hosts.push(host);
            }
        }
        if !hosts.is_empty() {
            self.store.load_favicons(hosts);
        }
    }

    /// Llegaron íconos guardados: van al caché de las sugerencias y a las pestañas de ese
    /// servidor que siguen sin ícono.
    fn apply_saved_favicons(&mut self, found: Vec<(String, Arc<[u8]>)>) {
        let mut changed = false;
        for (host, bytes) in found {
            for tab in self.strip.tabs() {
                if self.icons.contains_key(&tab.id())
                    || favicon_cache::host_of(tab.url()).as_deref() != Some(host.as_str())
                {
                    continue;
                }
                let icon: Rc<[u8]> = Rc::from(&bytes[..]);
                self.icons.insert(tab.id(), icon);
                changed = true;
            }
            self.favicon_cache.insert_host(host, bytes);
        }
        if changed {
            self.refresh_tabs();
        }
    }

    fn refresh_tabs(&self) {
        let items: Vec<TabItem> = self
            .strip
            .tabs()
            .iter()
            .map(|tab| TabItem {
                id: tab.id().get(),
                title: tab.display_title().to_owned(),
                loading: tab.is_loading(),
                icon: self.icons.get(&tab.id()).cloned(),
                audio: if self.muted.contains(&tab.id()) {
                    TabAudio::Muted
                } else if self.audible.contains(&tab.id()) {
                    TabAudio::Playing
                } else {
                    TabAudio::Silent
                },
                pinned: tab.is_pinned(),
                group: tab.group().map(tn_tabs::GroupId::get),
            })
            .collect();
        // Los grupos van antes que las pestañas: la disposición de estas los necesita.
        if !self.strip.groups().is_empty() {
            self.window.set_group_palette(grupos_flow::palette());
        }
        self.window.set_tab_groups(&grupos_flow::items(&self.strip));
        self.window
            .set_tabs(&items, self.strip.active_id().map(TabId::get));
        self.refresh_can_reopen();
        self.refresh_sleeping();
    }

    /// Le dice a la ventana qué pestañas duermen (para su aviso). No repinta.
    fn refresh_sleeping(&self) {
        let active = self.strip.active_id();
        self.window
            .set_sleeping(self.strip.tabs().iter().map(Tab::id).filter_map(|id| {
                let asleep = active != Some(id)
                    && (self.suspended.contains(&id) || !self.slots.contains_key(&id));
                asleep.then_some(id.get())
            }));
    }

    fn refresh_active(&self) {
        let context = self.context;
        match self.private {
            Some(kind) => {
                self.window
                    .set_context(BRAND_TEAL, tn_shell::avatar_seed(kind.label()));
                // La de Tor dice cómo va la conexión.
                match &self.tor {
                    Some(tor) => self.window.set_profile(&tor.status.label(), true),
                    None => self.window.set_profile(kind.label(), true),
                }
            }
            None => {
                self.window
                    .set_context(self.context_color(context), self.context_avatar(context));
                self.window
                    .set_profile(&self.context_name(context), context != DEFAULT_CONTEXT);
            }
        }
        self.window
            .set_connection(self.strip.active().map_or(ConnectionMark::None, |tab| {
                if tab.is_crashed() {
                    ConnectionMark::None
                } else {
                    connection_mark(tab.url())
                }
            }));
        match self.strip.active() {
            Some(tab) => {
                self.window.set_address(&address::shown(tab.url()));
                let page = self
                    .active_page_for_bookmark()
                    .map(|(_, url, title, _)| (url, title));
                self.window.set_bookmark_page(page);
                self.window.set_navigation_state(
                    tab.can_go_back(),
                    tab.can_go_forward(),
                    tab.is_loading(),
                );
                self.window
                    .set_title(&self.window_title(Some(tab.display_title())));
            }
            None => {
                self.window.set_address("");
                self.window.set_bookmark_page(None);
                self.window.set_navigation_state(false, false, false);
                self.window.set_title(&self.window_title(None));
            }
        }
    }

    /// Guarda la sesión. El texto se arma aquí; la escritura normal va a un hilo de un disparo
    /// para no esperar al disco en el hilo de interfaz (el filtro de red de todas las pestañas
    /// corre aquí). `durable` (cierre y fin de sesión de Windows) escribe y espera.
    fn save_session(&mut self, durable: bool) {
        if self.session_frozen || self.private.is_some() {
            // Se guardó entera al salir: lo que cambie al cerrar las ventanas no la toca.
            self.save_debounce.take_due();
            return;
        }
        let text = self.session_set().to_text();
        let print = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut hasher);
            hasher.finish()
        };
        if durable {
            match session_file::save_blocking(&self.paths.session, &text) {
                Ok(()) => {
                    self.session_dirty = false;
                    self.session_written = Some(print);
                }
                Err(err) => log::warn!("no se pudo guardar la sesión: {err}"),
            }
        } else if self.session_written == Some(print) {
            // Igual a lo último escrito: nada que hacer.
        } else {
            self.session_written = Some(print);
            // Si falla, el hilo lo anota y `drain` deja la sesión sucia otra vez.
            session_file::save_in_background(self.paths.session.clone(), text);
        }
        // Lo pendiente ya quedó escrito: un vencimiento tardío no repite la escritura.
        self.save_debounce.take_due();
    }
}

/// Página interna que se arma igual cada vez y no guarda nada a medias: nueva pestaña, ayuda y
/// descargas. Historial y marcadores quedan fuera (pueden tener una búsqueda o una edición
/// escrita), y ajustes, contraseñas e importar también.
fn is_stateless_page(url: &str) -> bool {
    matches!(
        tn_pages::page_of(url),
        Some(InternalPage::NewTab | InternalPage::Help | InternalPage::Downloads)
    )
}

/// Pone arriba de las sugerencias la fila de lo escrito, como los navegadores comunes: buscarlo
/// en Google o ir a esa dirección. Es lo que abre Enter, así queda a la vista.
fn with_typed_row(query: &str, found: Vec<Suggestion>) -> Vec<Suggestion> {
    let Some(target) = address::resolve(query) else {
        return found;
    };
    let typed = if address::is_search(&target) {
        Suggestion {
            url: query.trim().to_owned(),
            title: String::new(),
            kind: SuggestionKind::Search,
            favicon: None,
        }
    } else {
        Suggestion {
            url: address::shown(&target).into_owned(),
            title: String::new(),
            kind: SuggestionKind::Address,
            favicon: None,
        }
    };
    let mut items = Vec::with_capacity(found.len() + 1);
    items.push(typed);
    // `https://a.test` y `https://a.test/` son la misma página: no se repite.
    let first = items[0].url.trim_end_matches('/').to_owned();
    items.extend(
        found
            .into_iter()
            .filter(|s| s.url.trim_end_matches('/') != first),
    );
    items
}

/// Señal de conexión de una dirección: solo `http` lleva una. El propio equipo (`localhost`,
/// 127.x) no sale a ninguna red.
fn connection_mark(url: &str) -> ConnectionMark {
    if !url
        .get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("http://"))
    {
        return ConnectionMark::None;
    }
    let Some(host) = address::site_host(url) else {
        return ConnectionMark::None;
    };
    let own = host == "localhost"
        || host == "[::1]"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback());
    if own {
        ConnectionMark::None
    } else if tn_webview::is_local_network_host(&host) {
        ConnectionMark::LocalNetwork
    } else {
        ConnectionMark::NotSecure
    }
}

/// Contenido del panel del escudo. Sin host (página interna o local) no hay panel: el escudo no
/// actúa ahí. Solo lleva el host, nunca la dirección completa.
fn panel_content(
    host: Option<String>,
    paused: bool,
    blocked: u32,
    permissions: Vec<tn_shell::PermissionLine>,
) -> Option<ShieldPanel> {
    host.map(|host| ShieldPanel {
        host,
        blocked,
        paused,
        permissions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_event_name_has_no_data() {
        let name = shell_event_name(&ShellEvent::AddressSubmitted(
            "http://secreto.example/".into(),
        ));
        assert_eq!(name, "AddressSubmitted");
        assert_eq!(shell_event_name(&ShellEvent::TabSelected(7)), "TabSelected");
        assert_eq!(shell_event_name(&ShellEvent::Tick), "Tick");
    }

    #[test]
    fn only_plain_http_gets_a_connection_mark() {
        use ConnectionMark::{LocalNetwork, None, NotSecure};
        for (url, mark) in [
            ("https://sitio.test/", None),
            ("http://sitio.test/", NotSecure),
            ("HTTP://Sitio.test", NotSecure),
            ("http://192.168.0.5/admin", LocalNetwork),
            ("http://10.1.2.3:8080/", LocalNetwork),
            ("http://impresora/", LocalNetwork),
            ("http://localhost:3000/", None),
            ("http://127.0.0.1/", None),
            ("http://127.8.9.1/", None),
            ("http://127.0.0.1.evil.test/", NotSecure),
            ("http://127.evil.test/", NotSecure),
            ("http://8.8.8.8/", NotSecure),
            ("http://192.168.0.5.evil.test/", NotSecure),
            ("file:///C:/a.html", None),
            ("about:blank", None),
            ("", None),
        ] {
            assert_eq!(connection_mark(url), mark, "{url}");
        }
    }

    #[test]
    fn engine_times_detail_lists_each_call() {
        let mut times = EngineTimes::default();
        assert_eq!(times.detail(), "");
        times.0.push(("reanudar", Duration::from_millis(12)));
        times.0.push(("ocultar", Duration::from_millis(3)));
        assert_eq!(times.detail(), "reanudar=12 ocultar=3");
    }

    #[test]
    fn typed_row_goes_first_and_says_search_or_address() {
        let hist = |url: &str| Suggestion {
            url: url.into(),
            title: "T".into(),
            kind: SuggestionKind::History,
            favicon: None,
        };
        let rows = with_typed_row("192", vec![hist("http://192.168.0.6/")]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].kind, SuggestionKind::Search);
        assert_eq!(rows[0].url, "192");
        let rows = with_typed_row(
            "a.test",
            vec![hist("https://a.test/"), hist("https://b.test")],
        );
        assert_eq!(rows[0].kind, SuggestionKind::Address);
        assert_eq!(rows[0].url, "https://a.test");
        assert_eq!(rows.len(), 2, "la misma dirección no se repite");
        assert!(with_typed_row("   ", Vec::new()).is_empty());
    }

    const SUSPEND: Duration = Duration::from_secs(600);

    #[test]
    fn el_panel_del_escudo_lleva_solo_el_host_y_no_existe_en_paginas_internas() {
        assert_eq!(panel_content(None, false, 5, Vec::new()), None);
        assert_eq!(panel_content(None, true, 0, Vec::new()), None);
        assert_eq!(
            panel_content(Some("ejemplo.com".to_owned()), true, 7, Vec::new()),
            Some(ShieldPanel {
                host: "ejemplo.com".to_owned(),
                blocked: 7,
                paused: true,
                permissions: Vec::new(),
            })
        );
    }

    #[test]
    fn el_host_del_panel_sale_de_la_direccion_sin_ruta_ni_consulta() {
        let host = address::site_host("https://ejemplo.com/ruta/privada?q=secreto#x");
        let panel = panel_content(host, false, 1, Vec::new()).expect("hay panel");
        assert_eq!(panel.host, "ejemplo.com");
        assert!(!format!("{panel:?}").contains("secreto"));
        assert_eq!(address::site_host("tecnonav://nueva-pestana/"), None);
    }

    #[test]
    fn colores_de_contexto() {
        assert_eq!(parse_color("#16365F"), Some(0x16365F));
        assert_eq!(parse_color("#59c7cf"), Some(0x59C7CF));
        for malo in ["", "16365F", "#16365", "#16365FF", "#GG365F", "#+16365"] {
            assert_eq!(parse_color(malo), None, "{malo}");
        }
    }

    #[test]
    fn sin_bandera_se_pide_despertar() {
        assert_eq!(wake_decision(None, Instant::now()), WakeDecision::Request);
    }

    #[test]
    fn bandera_reciente_espera() {
        let t0 = Instant::now();
        assert_eq!(
            wake_decision(Some(t0), t0 + Duration::from_millis(1500)),
            WakeDecision::Wait
        );
        // Justo en el límite todavía espera.
        assert_eq!(wake_decision(Some(t0), t0 + WAKE_STALE), WakeDecision::Wait);
    }

    #[test]
    fn bandera_vieja_de_mas_de_dos_segundos_reenvia() {
        let t0 = Instant::now();
        assert_eq!(
            wake_decision(Some(t0), t0 + Duration::from_millis(2500)),
            WakeDecision::Resend(2500)
        );
    }

    /// Buzón sin ventana: `wake()` no hace nada, pero la bandera y la cola se ven.
    fn buzon_de_prueba() -> Mailbox {
        Mailbox {
            queue: Rc::new(RefCell::new(VecDeque::new())),
            wake_pending: Rc::new(Cell::new(None)),
            missed: Rc::new(Cell::new(false)),
        }
    }

    #[test]
    fn evento_durante_drain_pide_otro_despertar() {
        let mailbox = buzon_de_prueba();
        mailbox.begin_drain();
        mailbox.post(AppEvent::Command(Command::NewTab));
        assert!(mailbox.wake_pending.get().is_some());
        // El evento sigue en la cola al soltar la aplicación: se pide otro despertar.
        mailbox.wake_pending.set(None);
        mailbox.settle();
        assert!(mailbox.wake_pending.get().is_some());
    }

    #[test]
    fn despertar_perdido_con_cola_vacia_baja_la_bandera() {
        let mailbox = buzon_de_prueba();
        mailbox.begin_drain();
        // Llega un evento, su WM_WAKE se despacha anidado y encuentra la aplicación ocupada.
        mailbox.post(AppEvent::Command(Command::NewTab));
        mailbox.rewake_busy();
        // El repaso en curso atiende el evento...
        assert!(mailbox.take().is_some());
        // ...y al terminar, la bandera baja: el siguiente evento pide despertar sin esperar.
        mailbox.settle();
        assert_eq!(mailbox.wake_pending.get(), None);
        assert_eq!(
            wake_decision(mailbox.wake_pending.get(), Instant::now()),
            WakeDecision::Request
        );
    }

    #[test]
    fn sin_despertar_perdido_settle_con_cola_vacia_tambien_baja_la_bandera() {
        let mailbox = buzon_de_prueba();
        mailbox.wake_pending.set(Some(Instant::now()));
        mailbox.settle();
        assert_eq!(mailbox.wake_pending.get(), None);
    }

    #[test]
    fn el_canal_entre_instancias_tiene_cupo_por_minuto() {
        let t0 = Instant::now();
        let (a, budget) = handoff_allowance((t0, 0), t0, 60);
        assert_eq!(a, 60);
        let (b, budget) = handoff_allowance(budget, t0 + Duration::from_secs(1), 60);
        assert_eq!(b, HANDOFF_TABS_PER_WINDOW - 60);
        let (c, budget) = handoff_allowance(budget, t0 + Duration::from_secs(2), 5);
        assert_eq!(c, 0);
        // Pasado el minuto, el cupo vuelve.
        let (d, _) = handoff_allowance(budget, t0 + HANDOFF_WINDOW, 5);
        assert_eq!(d, 5);
    }

    #[test]
    fn carga_eterna_oculta_deja_de_protegerse() {
        let largo = LOADING_PROTECTION_MAX + Duration::from_secs(1);
        let corto = Duration::from_secs(5);
        // Oculta y pasada del plazo: no se protege.
        assert!(!loading_protects(true, largo, true));
        // Oculta pero reciente, o activa por larga que sea: se protege.
        assert!(loading_protects(true, corto, true));
        assert!(loading_protects(true, largo, false));
        // Sin carga no hay protección por carga.
        assert!(!loading_protects(false, corto, true));
    }

    #[test]
    fn varios_cambios_seguidos_dan_una_sola_escritura() {
        let mut debounce = SaveDebounce::default();
        let t0 = Instant::now();
        // Diez cambios en un segundo: cada uno reinicia el plazo de calma.
        for i in 0..10 {
            let wait = debounce.change(t0 + Duration::from_millis(100 * i));
            assert_eq!(wait, SESSION_QUIET);
        }
        // Vence el temporizador: se escribe una vez...
        assert!(debounce.take_due());
        // ...y un segundo vencimiento sin cambios nuevos no escribe nada.
        assert!(!debounce.take_due());
    }

    #[test]
    fn sin_cambios_no_hay_escritura() {
        let mut debounce = SaveDebounce::default();
        assert!(!debounce.take_due());
    }

    #[test]
    fn una_sesion_que_no_se_calma_se_escribe_igual() {
        let mut debounce = SaveDebounce::default();
        let t0 = Instant::now();
        assert_eq!(debounce.change(t0), SESSION_QUIET);
        // Cerca del tope, el plazo se acorta para no pasar de SESSION_MAX_WAIT.
        let late = t0 + SESSION_MAX_WAIT - Duration::from_secs(1);
        assert_eq!(debounce.change(late), Duration::from_secs(1));
        assert_eq!(
            debounce.change(t0 + SESSION_MAX_WAIT + Duration::from_secs(5)),
            Duration::ZERO
        );
    }

    #[test]
    fn tras_escribir_el_tope_vuelve_a_contar() {
        let mut debounce = SaveDebounce::default();
        let t0 = Instant::now();
        debounce.change(t0);
        assert!(debounce.take_due());
        let later = t0 + Duration::from_secs(100);
        assert_eq!(debounce.change(later), SESSION_QUIET);
    }

    #[test]
    fn minimizada_la_activa_espera_su_plazo() {
        let wait = minimized_suspend_wait(
            SUSPEND,
            ViewState::Live,
            false,
            false,
            Duration::from_secs(100),
        );
        assert_eq!(wait, Some(Duration::from_secs(500)));
    }

    #[test]
    fn minimizada_la_activa_se_suspende_al_vencer() {
        let wait = minimized_suspend_wait(SUSPEND, ViewState::Live, false, false, SUSPEND);
        assert_eq!(wait, Some(Duration::ZERO));
        let later = SUSPEND + Duration::from_secs(5);
        let wait = minimized_suspend_wait(SUSPEND, ViewState::Live, false, false, later);
        assert_eq!(wait, Some(Duration::ZERO));
    }

    #[test]
    fn minimizada_no_se_suspende_con_audio_rechazo_o_sin_vista_viva() {
        let long = SUSPEND * 2;
        // Con audio o cargando (protegida).
        assert_eq!(
            minimized_suspend_wait(SUSPEND, ViewState::Live, true, false, long),
            None
        );
        // WebView2 ya se negó.
        assert_eq!(
            minimized_suspend_wait(SUSPEND, ViewState::Live, false, true, long),
            None
        );
        // Ya suspendida o sin vista.
        assert_eq!(
            minimized_suspend_wait(SUSPEND, ViewState::Suspended, false, false, long),
            None
        );
        assert_eq!(
            minimized_suspend_wait(SUSPEND, ViewState::None, false, false, long),
            None
        );
    }
}

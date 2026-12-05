//! Envoltura segura de WebView2: entorno, perfil, pestaña y eventos.
//!
//! Uno de los dos crates donde se permite `unsafe` (llamadas a Win32 y COM).
//! Cada bloque lleva su comentario `// SAFETY:`; clippy lo exige.
//!
//! Todo lo de este crate se usa desde el hilo de interfaz: WebView2 exige un hilo
//! con apartamento COM de un solo hilo y bucle de mensajes. Los tipos no son `Send`.

#![deny(clippy::undocumented_unsafe_blocks)]

mod cert;
mod context_menu;
mod dialogs;
mod downloads;
mod fill;
mod find;
mod load;
mod nav_error;
mod night;
mod passkeys;
mod permission;
mod print;
mod push;
mod spelling;
mod ui;
mod watch;
mod worker;

pub use cert::can_accept_certificate;
pub use context_menu::{
    CommandKey, ContextMenuRequest, ContextTarget, MenuItem, MenuItemKind, SELECTION_LIMIT,
};
pub use dialogs::{
    AuthRequest, Credentials, DIALOG_MESSAGE_LIMIT, REALM_LIMIT, ScriptDialogKind,
    ScriptDialogRequest,
};
pub use downloads::{
    DownloadInfo, DownloadProgress, DownloadRequest, DownloadState, InterruptReason,
    SaveCheckRequest,
};
pub use fill::{CapturedLogin, FillError, LoginForm, is_local_network_host};
pub use find::FIND_TERM_LIMIT;
pub use nav_error::{NavFailureKind, NavigationFailure};
pub use passkeys::{PasskeyEvent, PasskeyKey};
pub use permission::{
    Answer as PermissionAnswer, PermissionKind, PermissionRequest, PermissionResponder,
    SitePermission, clear_data_mask, host_of, site_permissions_from_raw,
};
pub use print::{
    MARGIN_MAX_INCHES, MAX_COPIES, PrintColor, PrintMargins, PrintOutcome, PrintSettings,
    SCALE_MAX, SCALE_MIN,
};
pub use push::{PushAsk, PushNotice, PushRequest};
pub use spelling::suggestions as spelling_suggestions;
pub use ui::{Shortcut, UiEvent, UiOptions, ZOOM_MAX, ZOOM_MIN, clamp_zoom};
pub use watch::{LoginFieldKind, LoginWatchEvent};

use std::{
    cell::{Cell, RefCell},
    fmt,
    marker::PhantomData,
    path::Path,
    rc::Rc,
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};

use webview2_com::{
    AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, ClearBrowsingDataCompletedHandler, CoTaskMemPWSTR,
    ContainsFullScreenElementChangedEventHandler, ContentLoadingEventHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DOMContentLoadedEventHandler,
    DevToolsProtocolEventReceivedEventHandler, DocumentTitleChangedEventHandler,
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler, FaviconChangedEventHandler,
    GetFaviconCompletedHandler, GetNonDefaultPermissionSettingsCompletedHandler,
    HistoryChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler,
    LaunchingExternalUriSchemeEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_BROWSING_DATA_KINDS, COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE,
        COREWEBVIEW2_COLOR, COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
        COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC,
        COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_STATE,
        COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
        COREWEBVIEW2_PERMISSION_STATE_DENY, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
        COREWEBVIEW2_RELEASE_CHANNELS_STABLE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        CreateCoreWebView2EnvironmentWithOptions, GetAvailableCoreWebView2BrowserVersionString,
        ICoreWebView2, ICoreWebView2_2, ICoreWebView2_3, ICoreWebView2_4, ICoreWebView2_8,
        ICoreWebView2_9, ICoreWebView2_11, ICoreWebView2_12, ICoreWebView2_13, ICoreWebView2_14,
        ICoreWebView2_15, ICoreWebView2_18, ICoreWebView2_19, ICoreWebView2_22, ICoreWebView2_26,
        ICoreWebView2Controller, ICoreWebView2Controller2, ICoreWebView2Deferral,
        ICoreWebView2DevToolsProtocolEventReceivedEventArgs2,
        ICoreWebView2DevToolsProtocolEventReceiver, ICoreWebView2Environment,
        ICoreWebView2Environment10, ICoreWebView2EnvironmentOptions,
        ICoreWebView2NavigationCompletedEventArgs, ICoreWebView2NavigationCompletedEventArgs2,
        ICoreWebView2NavigationStartingEventArgs, ICoreWebView2NewWindowRequestedEventArgs,
        ICoreWebView2PermissionRequestedEventArgs3, ICoreWebView2PermissionSettingCollectionView,
        ICoreWebView2Profile2, ICoreWebView2Profile4, ICoreWebView2Settings4,
        ICoreWebView2Settings8, ICoreWebView2WebResourceRequestedEventArgs,
    },
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    SaveFileSecurityCheckStartingEventHandler, ServerCertificateErrorDetectedEventHandler,
    SetPermissionStateCompletedHandler, SourceChangedEventHandler,
    StatusBarTextChangedEventHandler, TrySuspendCompletedHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler,
    ZoomFactorChangedEventHandler,
};
use windows::{
    Win32::{
        Foundation::{E_POINTER, HWND, RECT},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, IStream},
        UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT},
    },
    core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w},
};

#[derive(Debug)]
pub enum Error {
    /// Falló una llamada a Windows o a WebView2.
    Windows(windows::core::Error),
    /// Falló la espera de una operación asíncrona de WebView2.
    WebView2(webview2_com::Error),
    /// La operación terminó sin entregar resultado.
    NoResult,
    /// Un argumento del motor está en la lista prohibida (nombre sin guiones, sin valor).
    ForbiddenArgument(&'static str),
    /// Nombre de perfil de WebView2 no válido (vacío, largo o con caracteres no permitidos).
    InvalidProfile,
    /// Un argumento de la API no pasó la validación (el texto dice cuál).
    InvalidArgument(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Windows(err) => write!(f, "error de Windows: {err}"),
            Self::WebView2(err) => write!(f, "error de WebView2: {err}"),
            Self::NoResult => f.write_str("WebView2 no entregó resultado"),
            Self::ForbiddenArgument(name) => {
                write!(f, "argumento del motor prohibido: {name}")
            }
            Self::InvalidProfile => f.write_str("nombre de perfil de WebView2 no válido"),
            Self::InvalidArgument(why) => write!(f, "argumento no válido: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<windows::core::Error> for Error {
    fn from(err: windows::core::Error) -> Self {
        Self::Windows(err)
    }
}

impl From<webview2_com::Error> for Error {
    fn from(err: webview2_com::Error) -> Self {
        Self::WebView2(err)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Marca un tipo como exclusivo del hilo que lo creó.
type NotSend = PhantomData<*const ()>;

/// Inicia COM en el hilo actual como apartamento de un solo hilo.
/// Se llama una vez, en el hilo de interfaz, antes de crear un [`Environment`].
pub fn init_com() -> Result<()> {
    // SAFETY: sin puntero reservado; iniciar COM más de una vez en el mismo hilo es válido.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    Ok(())
}

/// Evento de una vista, entregado al manejador de [`WebView::set_event_handler`].
#[derive(Debug)]
pub enum WebViewEvent {
    TitleChanged(String),
    /// La dirección cambió (`SourceChanged`, valor de `Source`).
    UrlChanged(String),
    /// `true` al empezar una navegación, `false` al terminarla.
    LoadingChanged(bool),
    HistoryChanged {
        can_go_back: bool,
        can_go_forward: bool,
    },
    NewWindowRequested(NewWindowRequest),
    FullscreenChanged(bool),
    ProcessFailed(ProcessFailure),
    /// La página llamó `window.close()`.
    CloseRequested,
    /// Bytes PNG del ícono del sitio; vector vacío si la página no tiene o no se pudo leer.
    FaviconChanged(Vec<u8>),
    /// La página empezó o dejó de reproducir audio.
    AudioChanged(bool),
    /// El guardián de navegación canceló esta dirección.
    NavigationBlocked {
        url: String,
        /// La pidió un gesto de la persona en la página, no un guion.
        by_person: bool,
    },
    /// `DOMContentLoaded` del documento principal.
    DomReady,
    /// Mensaje JSON enviado por una página INTERNA con `window.chrome.webview.postMessage(...)`.
    /// Solo llega si el documento emisor pertenece al origen de [`WebView::set_internal_origin`].
    InternalMessage(String),
    /// Una página pidió un permiso (notificaciones, micrófono...). Sin respuesta explícita se
    /// niega al soltar la petición.
    PermissionRequested(PermissionRequest),
    /// El documento principal no cargó (red, DNS, certificado...), con o sin la página de error
    /// del motor. No incluye navegaciones canceladas (la persona, el guardián o una descarga).
    NavigationFailed(NavigationFailure),
}

/// Tipo de recurso de una petición, según el contexto que informa WebView2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Document,
    Stylesheet,
    Image,
    Media,
    Font,
    Script,
    XmlHttpRequest,
    Fetch,
    WebSocket,
    Ping,
    Other,
}

impl ResourceKind {
    /// Todos los tipos, en el orden de [`ResourceKind::index`].
    pub const ALL: [ResourceKind; 11] = [
        Self::Document,
        Self::Stylesheet,
        Self::Image,
        Self::Media,
        Self::Font,
        Self::Script,
        Self::XmlHttpRequest,
        Self::Fetch,
        Self::WebSocket,
        Self::Ping,
        Self::Other,
    ];

    /// Posición del tipo en [`ResourceKind::ALL`].
    pub fn index(self) -> usize {
        match self {
            Self::Document => 0,
            Self::Stylesheet => 1,
            Self::Image => 2,
            Self::Media => 3,
            Self::Font => 4,
            Self::Script => 5,
            Self::XmlHttpRequest => 6,
            Self::Fetch => 7,
            Self::WebSocket => 8,
            Self::Ping => 9,
            Self::Other => 10,
        }
    }

    /// Nombre corto para el registro de rendimiento.
    fn label(self) -> &'static str {
        match self {
            Self::Document => "documento",
            Self::Stylesheet => "estilo",
            Self::Image => "imagen",
            Self::Media => "medio",
            Self::Font => "fuente",
            Self::Script => "guion",
            Self::XmlHttpRequest => "xhr",
            Self::Fetch => "fetch",
            Self::WebSocket => "websocket",
            Self::Ping => "ping",
            Self::Other => "otro",
        }
    }
}

/// Petición de recurso que el filtro de [`WebView::set_request_filter`] debe decidir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceRequest {
    pub url: String,
    pub kind: ResourceKind,
    /// Dirección del documento principal de la vista en el momento de la petición (`Source`).
    pub document_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestDecision {
    Allow,
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessFailure {
    RenderExited,
    RenderUnresponsive,
    BrowserExited,
    Other,
}

/// Tecla pulsada con el estado de los modificadores en ese instante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    pub virtual_key: u16,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Parte COM de una petición de ventana nueva que aún no se resolvió.
struct PendingWindow {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

impl PendingWindow {
    /// Marca la petición como atendida y libera el aplazamiento. Los errores se
    /// ignoran: no hay nada más que hacer con ellos.
    fn finish(self) {
        // SAFETY: interfaces COM válidas, usadas en el hilo de interfaz que las recibió.
        unsafe {
            let _ = self.args.SetHandled(true);
            let _ = self.deferral.Complete();
        }
    }
}

/// Una página pidió abrir ventana nueva (`window.open`, `target=_blank`).
///
/// Si se suelta sin llamar a [`NewWindowRequest::fulfill`], la ventana emergente
/// queda bloqueada: nunca se abre la ventana propia de WebView2.
pub struct NewWindowRequest {
    url: String,
    user_initiated: bool,
    pending: Option<PendingWindow>,
}

impl fmt::Debug for NewWindowRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewWindowRequest")
            .field("url", &self.url)
            .field("user_initiated", &self.user_initiated)
            .finish()
    }
}

impl NewWindowRequest {
    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn is_user_initiated(&self) -> bool {
        self.user_initiated
    }

    /// Entrega `target` (una vista recién creada que aún no ha navegado) como la
    /// ventana nueva. Conserva `window.opener`. Pase lo que pase, la petición queda
    /// atendida y el aplazamiento liberado.
    pub fn fulfill(mut self, target: &WebView) -> Result<()> {
        let Some(pending) = self.pending.take() else {
            return Ok(());
        };
        // SAFETY: interfaces COM válidas en su hilo; `target.core` vive durante la llamada.
        let result = unsafe { pending.args.SetNewWindow(&target.core) };
        pending.finish();
        result.map_err(Error::from)
    }
}

impl Drop for NewWindowRequest {
    fn drop(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.finish();
        }
    }
}

/// Cierre guardado que se puede reemplazar o soltar aunque esté ejecutándose.
struct Slot<T> {
    current: RefCell<Option<T>>,
    /// Reemplazo pedido mientras `current` estaba en uso; se aplica al terminar.
    pending: RefCell<Option<Option<T>>>,
}

impl<T> Slot<T> {
    fn new() -> Self {
        Self {
            current: RefCell::new(None),
            pending: RefCell::new(None),
        }
    }

    fn set(&self, value: Option<T>) {
        match self.current.try_borrow_mut() {
            Ok(mut current) => *current = value,
            Err(_) => *self.pending.borrow_mut() = Some(value),
        }
    }

    /// ¿Hay un cierre guardado? (Aunque esté ejecutándose.)
    fn is_set(&self) -> bool {
        self.current
            .try_borrow()
            .map_or(true, |current| current.is_some())
    }

    /// Ejecuta `f` con el cierre guardado. Devuelve `None` sin ejecutar `f` si no hay
    /// cierre o si ya se está ejecutando (reentrada): en ese caso `f` se descarta, así
    /// que el evento se pierde (decisión: descartar, no encolar).
    fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut current = self.current.try_borrow_mut().ok()?;
        let result = current.as_mut().map(f);
        if let Some(replacement) = self.pending.borrow_mut().take() {
            *current = replacement;
        }
        result
    }
}

type EventFn = Box<dyn FnMut(WebViewEvent)>;
type KeyFn = Box<dyn FnMut(KeyPress) -> bool>;
type FilterFn = Box<dyn FnMut(&ResourceRequest) -> RequestDecision>;
type GuardFn = Box<dyn FnMut(&str) -> bool>;
type ScriptFn = Box<dyn FnMut(&str) -> DocumentScript>;
type UiFn = Box<dyn FnMut(UiEvent)>;

/// Guion que la vista corre al crear cada documento, elegido por la dirección de destino (los
/// scriptlets del escudo). `key` dice para qué es (sitio y versión de las reglas): si no cambia,
/// el guion registrado se queda. `js = None` retira el que hubiera.
pub struct DocumentScript {
    pub key: String,
    pub js: Option<Rc<str>>,
}

/// Guion registrado en la vista y navegación que espera a que quede registrado.
#[derive(Default)]
struct DocScript {
    key: Option<String>,
    /// Identificador que dio `AddScriptToExecuteOnDocumentCreated`.
    id: Option<String>,
    /// Sube con cada guion pedido: un registro que termina tarde se retira.
    generation: u64,
    /// Sube con cada navegación pedida: una navegación en espera que quedó vieja no sale.
    nav_seq: u64,
}

/// Estado compartido entre la vista y los manejadores COM.
struct Shared {
    events: Slot<EventFn>,
    keys: Slot<KeyFn>,
    filter: Slot<FilterFn>,
    guard: Slot<GuardFn>,
    /// Elige el guion de documento por dirección; sin él no se registra ninguno.
    scripts: Slot<ScriptFn>,
    doc_script: RefCell<DocScript>,
    /// Origen de las páginas internas; sin él se descartan todos los mensajes web.
    internal_origin: RefCell<Option<String>>,
    /// Ya se avisó (una sola vez) de un mensaje web descartado.
    warned_discard: Cell<bool>,
    /// Dirección del documento principal, guardada al recibir `SourceChanged` para no leer
    /// `Source` en cada petición del filtro.
    document: DocumentSource,
    /// Últimos bytes de ícono entregados por esta vista.
    last_favicon: RefCell<Option<Vec<u8>>>,
    /// Medición de coste del filtro; solo con `TECNONAV_PERF=1` (leída una vez).
    perf_on: bool,
    perf: RefCell<PerfStats>,
    /// Alarma de filtro lento; siempre activa, sin temporizador.
    slow: RefCell<SlowWindow>,
    /// Navegaciones del marco principal por `NavigationId` (estado de carga).
    load: RefCell<load::LoadTracker>,
    /// Revisión en curso de un service worker trabado (ver [`probe_stuck_worker`]).
    worker_probe: RefCell<Option<DevToolsSubscription>>,
    /// Curas de service worker hechas en esta vista; tope [`MAX_WORKER_CURES`].
    worker_cures: Cell<u32>,
    /// Sesión hija de depuración de la revisión en curso.
    worker_session: RefCell<Option<String>>,
    /// Hay un rellenado o una lectura de campos de acceso en curso (ver `fill.rs`).
    fill_busy: Cell<bool>,
    /// Vigilante de acceso de esta vista (ver `watch.rs`).
    watch: watch::Watch,
    /// Modo nocturno de las páginas en esta vista (ver `night.rs`).
    night: night::Night,
    /// Passkeys de la bóveda en esta vista (ver `passkeys.rs`).
    passkeys: passkeys::Passkeys,
    push: push::PushHook,
    /// Hosts (en minúsculas) para los que esta vista recibió un error de certificado. Mientras
    /// viva la vista, `fill.rs` no rellena ni lee esos sitios, aunque la persona haya aceptado
    /// continuar en el aviso del motor (G11-04). Tope [`MAX_CERT_HOSTS`].
    cert_error_hosts: RefCell<Vec<String>>,
    /// Certificados no válidos de la red local que esta vista recibió y nadie ha aceptado.
    cert_pending: RefCell<Vec<cert::Certificate>>,
    /// Manejador de la interfaz propia (menú, búsqueda, descargas, avisos...).
    ui: Slot<UiFn>,
    /// Qué partes de la interfaz del motor se reemplazan en esta vista.
    ui_options: Cell<UiOptions>,
    /// Descargas propias en seguimiento.
    downloads: downloads::Downloads,
    /// Búsqueda en la página (se arma la primera vez que se busca).
    find: find::FindState,
    /// Token de `StatusBarTextChanged` si ya se registró.
    status_token: Cell<Option<i64>>,
    /// Último factor de zoom avisado a la aplicación (evita avisos repetidos).
    last_zoom: Cell<f64>,
    /// Navegación en curso del marco principal: id y dirección de `NavigationStarting`, para
    /// ponerle dirección al fallo (`NavigationCompleted` no la trae).
    nav_target: RefCell<Option<(u64, String)>>,
    /// Última navegación con documento (`ContentLoading`): una descarga no lo tiene.
    committed: Cell<Option<u64>>,
}

/// Dirección guardada del documento principal de una vista.
#[derive(Default)]
struct DocumentSource(RefCell<Option<String>>);

impl DocumentSource {
    /// Guarda la dirección nueva (llega con `SourceChanged`).
    fn set(&self, url: &str) {
        let mut slot = self.0.borrow_mut();
        match slot.as_mut() {
            Some(current) => {
                current.clear();
                current.push_str(url);
            }
            None => *slot = Some(url.to_owned()),
        }
    }

    /// Dirección guardada; si todavía no hay ninguna, la lee con `read` y la guarda. Si la
    /// lectura falla devuelve vacío y no guarda nada.
    fn get_or_read(&self, read: impl FnOnce() -> Option<String>) -> String {
        if let Some(url) = self.0.borrow().as_ref() {
            return url.clone();
        }
        match read() {
            Some(url) => {
                *self.0.borrow_mut() = Some(url.clone());
                url
            }
            None => String::new(),
        }
    }
}

/// `true` si `bytes` difiere de lo último entregado; en ese caso lo recuerda.
fn favicon_changed(last: &RefCell<Option<Vec<u8>>>, bytes: &[u8]) -> bool {
    let mut last = last.borrow_mut();
    if last.as_deref() == Some(bytes) {
        return false;
    }
    *last = Some(bytes.to_vec());
    true
}

/// ¿Está activa la medición de rendimiento? Se lee una sola vez por proceso.
fn perf_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("TECNONAV_PERF").is_some_and(|v| v == "1"))
}

/// Coste del filtro de recursos durante una navegación del marco principal.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct PerfStats {
    seen: u64,
    blocked: u64,
    total_us: u64,
    max_us: u64,
    by_kind: [KindStats; 11],
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct KindStats {
    count: u64,
    us: u64,
}

impl PerfStats {
    fn record(&mut self, kind: ResourceKind, blocked: bool, micros: u64) {
        self.seen += 1;
        self.blocked += u64::from(blocked);
        self.total_us = self.total_us.saturating_add(micros);
        self.max_us = self.max_us.max(micros);
        if let Some(slot) = self.by_kind.get_mut(kind.index()) {
            slot.count += 1;
            slot.us = slot.us.saturating_add(micros);
        }
    }

    /// Línea de registro: solo cifras, nunca direcciones.
    fn summary(&self) -> String {
        let mut kinds = String::new();
        for (kind, stats) in ResourceKind::ALL.iter().zip(&self.by_kind) {
            if stats.count == 0 {
                continue;
            }
            if !kinds.is_empty() {
                kinds.push(' ');
            }
            kinds.push_str(&format!("{}={}/{}us", kind.label(), stats.count, stats.us));
        }
        format!(
            "filtro por navegación: peticiones={} bloqueadas={} us_total={} us_max={} por_tipo=[{kinds}]",
            self.seen, self.blocked, self.total_us, self.max_us
        )
    }
}

/// Duración de la ventana de acumulación de la alarma de filtro lento.
const SLOW_WINDOW: Duration = Duration::from_secs(1);
/// Total de una ventana que dispara la alarma, en microsegundos (250 ms).
const SLOW_TOTAL_US: u64 = 250_000;
/// Coste de una sola petición que dispara la alarma, en microsegundos (50 ms).
const SLOW_SINGLE_US: u64 = 50_000;
/// Separación mínima entre dos avisos.
const SLOW_WARN_EVERY: Duration = Duration::from_secs(10);

/// Resumen de una ventana lenta: peticiones, ms totales y ms máximos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SlowReport {
    requests: u64,
    total_ms: u64,
    max_ms: u64,
}

/// Acumula el coste del filtro por ventanas de 1 s, sin temporizador: la ventana se evalúa
/// cuando llega la primera petición pasado el plazo.
#[derive(Debug, Default)]
struct SlowWindow {
    start: Option<Instant>,
    requests: u64,
    total_us: u64,
    max_us: u64,
    last_warn: Option<Instant>,
}

impl SlowWindow {
    /// Anota una petición terminada en `now`. Devuelve un informe si la ventana que cierra
    /// fue lenta y ya pasaron 10 s desde el último aviso.
    fn observe(&mut self, now: Instant, micros: u64) -> Option<SlowReport> {
        let mut report = None;
        if let Some(start) = self.start
            && now.saturating_duration_since(start) > SLOW_WINDOW
        {
            {
                let slow = self.total_us > SLOW_TOTAL_US || self.max_us > SLOW_SINGLE_US;
                let quiet = self
                    .last_warn
                    .is_none_or(|last| now.saturating_duration_since(last) >= SLOW_WARN_EVERY);
                if slow && quiet {
                    self.last_warn = Some(now);
                    report = Some(SlowReport {
                        requests: self.requests,
                        total_ms: self.total_us / 1000,
                        max_ms: self.max_us / 1000,
                    });
                }
                self.start = None;
                self.requests = 0;
                self.total_us = 0;
                self.max_us = 0;
            }
        }
        if self.start.is_none() {
            self.start = Some(now);
        }
        self.requests += 1;
        self.total_us = self.total_us.saturating_add(micros);
        self.max_us = self.max_us.max(micros);
        report
    }
}

impl Shared {
    /// Avisa un cambio de zoom a la aplicación si el factor es distinto del último avisado.
    fn emit_zoom(&self, factor: f64) {
        if (self.last_zoom.get() - factor).abs() > 1e-9 {
            self.last_zoom.set(factor);
            let _ = self.ui.with(|h| h(UiEvent::ZoomChanged(factor)));
        }
    }

    fn emit(&self, event: WebViewEvent) {
        // Sin manejador, o con reentrada, el evento se descarta.
        let _ = self.events.with(|handler| handler(event));
    }
}

/// ¿Hay un runtime de WebView2 instalado en este equipo? Solo pregunta al cargador de
/// WebView2 (registro y carpetas del runtime): no crea procesos. Se usa para explicar a la
/// persona un arranque fallido.
pub fn runtime_installed() -> bool {
    // SAFETY: carpeta nula (runtime instalado, no uno fijo); `read_string` recibe un puntero
    // válido y libera la cadena que reserva el cargador.
    read_string(|out| unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), out) })
        .is_ok_and(|version| !version.is_empty())
}

/// Máximo de hosts con error de certificado que recuerda una vista.
const MAX_CERT_HOSTS: usize = 64;

/// Anota que `host` tuvo un error de certificado en esta vista (sin repetidos, con tope: lo
/// más viejo se descarta primero).
fn note_cert_error_host(shared: &Shared, host: String) {
    let mut hosts = shared.cert_error_hosts.borrow_mut();
    if hosts.contains(&host) {
        return;
    }
    if hosts.len() >= MAX_CERT_HOSTS {
        hosts.remove(0);
    }
    hosts.push(host);
}

/// Segundos desde 1970 (UTC) ahora; 0 si el reloj está antes de esa fecha.
fn unix_now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// Lee las decisiones de permisos guardadas que entrega el motor.
fn read_permission_rows(
    view: &ICoreWebView2PermissionSettingCollectionView,
) -> Result<Vec<SitePermission>> {
    let mut count = 0u32;
    // SAFETY: colección COM válida usada en su hilo.
    unsafe { view.Count(&mut count) }?;
    let mut rows = Vec::new();
    for index in 0..count {
        // SAFETY: índice dentro de `Count`; interfaces COM válidas usadas en su hilo.
        let setting = unsafe { view.GetValueAtIndex(index) }?;
        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
        let mut state = COREWEBVIEW2_PERMISSION_STATE::default();
        // SAFETY: punteros de salida válidos durante la llamada.
        unsafe {
            setting.PermissionKind(&mut kind)?;
            setting.PermissionState(&mut state)?;
        }
        // SAFETY: WebView2 reserva la cadena con CoTaskMemAlloc; `read_string` la libera.
        let origin = read_string(|out| unsafe { setting.PermissionOrigin(out) })?;
        rows.push((origin, kind.0, state.0));
    }
    Ok(site_permissions_from_raw(&rows))
}

/// Lee una cadena que WebView2 reserva con `CoTaskMemAlloc` y la libera.
fn read_string(
    read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>,
) -> windows::core::Result<String> {
    let mut raw = PWSTR::null();
    read(&mut raw)?;
    if raw.is_null() {
        return Ok(String::new());
    }
    Ok(CoTaskMemPWSTR::from(raw).to_string())
}

fn modifier_down(key: i32) -> bool {
    // SAFETY: `GetKeyState` no tiene precondiciones; solo lee el estado del hilo.
    unsafe { GetKeyState(key) < 0 }
}

/// Aplica los ajustes de producto. Si el runtime es viejo y falta una interfaz,
/// no es fatal: se registra y se sigue.
fn apply_settings(core: &ICoreWebView2) -> Result<()> {
    // SAFETY: interfaz COM válida usada en su hilo.
    let settings = unsafe { core.Settings() }?;
    match settings.cast::<ICoreWebView2Settings8>() {
        Ok(s) => {
            // SAFETY: interfaz COM válida usada en su hilo.
            if let Err(err) = unsafe { s.SetIsReputationCheckingRequired(false) } {
                log::warn!("no se pudo apagar SmartScreen: {err}");
            }
        }
        Err(err) => log::warn!("el runtime no ofrece Settings8 (SmartScreen): {err}"),
    }
    // El guardado de contraseñas del motor queda apagado siempre: el único gestor es la bóveda
    // de TECNO NAV (`docs/contrasenas.md`, sección 5). Lo ya guardado por el motor en versiones
    // anteriores se sigue ofreciendo al rellenar hasta que la persona lo borre.
    match settings.cast::<ICoreWebView2Settings4>() {
        Ok(s) => {
            // SAFETY: interfaz COM válida usada en su hilo.
            if let Err(err) = unsafe { s.SetIsPasswordAutosaveEnabled(false) } {
                log::warn!("no se pudo apagar el guardado de contraseñas: {err}");
            }
        }
        Err(err) => log::warn!("el runtime no ofrece Settings4 (contraseñas): {err}"),
    }
    Ok(())
}

fn failure_kind(kind: i32) -> ProcessFailure {
    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED.0 {
        ProcessFailure::RenderExited
    } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE.0 {
        ProcessFailure::RenderUnresponsive
    } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED.0 {
        ProcessFailure::BrowserExited
    } else {
        ProcessFailure::Other
    }
}

/// Convierte el contexto de recurso de WebView2 en [`ResourceKind`]; lo no listado es `Other`.
fn resource_kind(context: i32) -> ResourceKind {
    if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT.0 {
        ResourceKind::Document
    } else if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET.0 {
        ResourceKind::Stylesheet
    } else if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE.0 {
        ResourceKind::Image
    } else if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA.0 {
        ResourceKind::Media
    } else if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT.0 {
        ResourceKind::Font
    } else if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT.0 {
        ResourceKind::Script
    } else if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST.0 {
        ResourceKind::XmlHttpRequest
    } else if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH.0 {
        ResourceKind::Fetch
    } else if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET.0 {
        ResourceKind::WebSocket
    } else if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING.0 {
        ResourceKind::Ping
    } else {
        ResourceKind::Other
    }
}

/// Tamaño máximo de un mensaje web de página interna: 64 KiB.
const MESSAGE_LIMIT: usize = 64 * 1024;

/// `true` si `source` (dirección del documento emisor) pertenece exactamente a `origin`:
/// es igual al origen o empieza por el origen seguido de `/`. El origen se normaliza
/// quitándole una `/` final; la comparación no distingue mayúsculas. Un origen vacío no
/// acepta nada.
fn origin_matches(source: &str, origin: &str) -> bool {
    let origin = origin.strip_suffix('/').unwrap_or(origin);
    if origin.is_empty() {
        return false;
    }
    let Some(head) = source.get(..origin.len()) else {
        return false;
    };
    if !head.eq_ignore_ascii_case(origin) {
        return false;
    }
    match source.get(origin.len()..) {
        Some("") => true,
        Some(rest) => rest.starts_with('/'),
        None => false,
    }
}

/// Decide si un mensaje web se entrega: origen declarado, emisor exacto y tamaño dentro del límite.
fn accept_message(source: &str, origin: Option<&str>, json_len: usize) -> bool {
    origin.is_some_and(|origin| origin_matches(source, origin)) && json_len <= MESSAGE_LIMIT
}

/// Tamaño máximo de un ícono del sitio: 1 MiB.
const FAVICON_LIMIT: usize = 1024 * 1024;

/// Lee un flujo completo con `read` (devuelve los bytes leídos, `0` al final, `None` si falla).
/// Devuelve `None` si falla o si supera `limit` bytes.
fn read_limited(mut read: impl FnMut(&mut [u8]) -> Option<usize>, limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let count = read(&mut buffer)?;
        if count == 0 {
            return Some(out);
        }
        if out.len().checked_add(count)? > limit {
            return None;
        }
        out.extend_from_slice(buffer.get(..count)?);
    }
}

/// Lee un `IStream` completo con el límite de [`FAVICON_LIMIT`].
fn read_stream(stream: &IStream) -> Option<Vec<u8>> {
    read_limited(
        |buffer| {
            let mut read = 0u32;
            let len = u32::try_from(buffer.len()).ok()?;
            // SAFETY: `buffer` y `read` son locales vivos y `len` es el tamaño real del búfer.
            let result = unsafe { stream.Read(buffer.as_mut_ptr().cast(), len, Some(&mut read)) };
            if result.is_err() {
                return None;
            }
            usize::try_from(read).ok()
        },
        FAVICON_LIMIT,
    )
}

/// Responde la petición con un 403 vacío para que no llegue a la red.
fn block_request(
    environment: &ICoreWebView2Environment,
    args: &ICoreWebView2WebResourceRequestedEventArgs,
) {
    // SAFETY: interfaces COM válidas en su hilo; sin cuerpo, las cadenas son literales estáticos.
    let response = unsafe {
        environment.CreateWebResourceResponse(None::<&IStream>, 403, w!("Blocked"), w!(""))
    };
    match response {
        Ok(response) => {
            // SAFETY: `args` y `response` válidos en su hilo.
            let _ = unsafe { args.SetResponse(&response) };
        }
        Err(err) => log::warn!("no se pudo crear la respuesta de bloqueo: {err}"),
    }
}

/// Registra el filtro de recursos: cubre todas las direcciones y contextos, y si el
/// runtime lo ofrece también marcos hijos y trabajadores.
fn register_resource_filter(core: &ICoreWebView2) -> Result<()> {
    let wide = match core.cast::<ICoreWebView2_22>() {
        // SAFETY: interfaz COM válida usada en su hilo; el patrón es un literal estático.
        Ok(core22) => unsafe {
            core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )
        }
        .is_ok(),
        Err(_) => false,
    };
    if !wide {
        log::warn!("el runtime no ofrece el filtro con orígenes: se usa el filtro básico");
        // SAFETY: interfaz COM válida usada en su hilo; el patrón es un literal estático.
        unsafe {
            core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
        }?;
    }
    Ok(())
}

/// Qué hacer cuando el guion nuevo quedó registrado.
enum Then {
    Navigate(String),
    Reload,
}

impl Then {
    fn run(&self, core: &ICoreWebView2) -> windows::core::Result<()> {
        match self {
            // SAFETY: interfaz COM válida en su hilo; la cadena vive durante la llamada.
            Self::Navigate(url) => unsafe { core.Navigate(&HSTRING::from(url.as_str())) },
            // SAFETY: interfaz COM válida en su hilo.
            Self::Reload => unsafe { core.Reload() },
        }
    }
}

/// Pone el guion de documento que corresponde a `url`. Con `then` (número de la navegación
/// pedida y acción), la acción sale cuando el guion nuevo quedó registrado y se devuelve
/// `true`; `false` si no hay nada que esperar y quien llama debe actuar ya. Los errores de COM
/// solo se registran: un guion que no se pudo poner no impide navegar.
fn apply_document_script(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    url: &str,
    then: Option<(u64, Then)>,
) -> bool {
    let Some(choice) = shared.scripts.with(|provider| provider(url)) else {
        return false;
    };
    let generation = {
        let mut state = shared.doc_script.borrow_mut();
        if state.key.as_deref() == Some(choice.key.as_str()) {
            return false;
        }
        if let Some(old) = state.id.take() {
            // SAFETY: interfaz COM válida en su hilo; la cadena vive durante la llamada.
            let _ = unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old)) };
        }
        state.key = Some(choice.key);
        state.generation = state.generation.wrapping_add(1);
        state.generation
    };
    let Some(js) = choice.js else {
        return false;
    };
    let waits = then.is_some();
    let s = Rc::clone(shared);
    let c = core.clone();
    let handler =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id| {
            let (current, seq_now) = {
                let mut state = s.doc_script.borrow_mut();
                let current = result.is_ok() && state.generation == generation;
                if current {
                    state.id = Some(id.clone());
                }
                (current, state.nav_seq)
            };
            if result.is_err() {
                log::warn!("no se pudo registrar el guion del escudo");
            } else if !current {
                // Llegó tarde: ya se pidió otro guion.
                // SAFETY: interfaz COM válida en su hilo; la cadena vive durante la llamada.
                let _ = unsafe { c.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id)) };
            }
            if let Some((seq, action)) = &then
                && *seq == seq_now
                && action.run(&c).is_err()
            {
                log::warn!("no se pudo navegar tras registrar el guion del escudo");
            }
            Ok(())
        }));
    // SAFETY: interfaz COM y manejador válidos en su hilo; la cadena vive durante la llamada.
    let added = unsafe { core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(&*js), &handler) };
    if added.is_err() {
        log::warn!("no se pudo registrar el guion del escudo");
        return false;
    }
    waits
}

/// `NavigationId` de los argumentos de inicio o fin de navegación.
fn read_navigation_id<A: NavigationIdArgs>(args: &A) -> Option<u64> {
    args.navigation_id()
}

trait NavigationIdArgs {
    fn navigation_id(&self) -> Option<u64>;
}

impl NavigationIdArgs for ICoreWebView2NavigationStartingEventArgs {
    fn navigation_id(&self) -> Option<u64> {
        let mut id = 0u64;
        // SAFETY: `self` válido en su hilo; el puntero apunta a un local vivo.
        unsafe { self.NavigationId(&mut id) }.is_ok().then_some(id)
    }
}

impl NavigationIdArgs for ICoreWebView2NavigationCompletedEventArgs {
    fn navigation_id(&self) -> Option<u64> {
        let mut id = 0u64;
        // SAFETY: igual que arriba.
        unsafe { self.NavigationId(&mut id) }.is_ok().then_some(id)
    }
}

/// Fallo de una navegación terminada sin éxito. `None` si cargó, si se canceló o si no se sabe
/// qué dirección era (la última de `NavigationStarting` debe tener el mismo id).
fn read_failure(
    args: &ICoreWebView2NavigationCompletedEventArgs,
    id: Option<u64>,
    shared: &Shared,
) -> Option<NavigationFailure> {
    let mut success = BOOL(1);
    // SAFETY: `args` válido en su hilo; el puntero apunta a un local vivo.
    unsafe { args.IsSuccess(&mut success) }.ok()?;
    if success.as_bool() {
        return None;
    }
    let mut status = Default::default();
    // SAFETY: igual que arriba.
    unsafe { args.WebErrorStatus(&mut status) }.ok()?;
    let committed = id.is_some() && shared.committed.get() == id;
    let http_status = args
        .cast::<ICoreWebView2NavigationCompletedEventArgs2>()
        .ok()
        .and_then(|args2| {
            let mut code = 0i32;
            // SAFETY: `args2` válido en su hilo; el puntero apunta a un local vivo.
            unsafe { args2.HttpStatusCode(&mut code) }
                .ok()
                .map(|()| code)
        })
        .unwrap_or(0);
    log::debug!(
        "navegación sin éxito: estado {}, documento {committed}, HTTP {http_status}",
        status.0
    );
    let kind = nav_error::classify(status.0, committed, http_status)?;
    let (target_id, url) = shared.nav_target.borrow_mut().take()?;
    (id == Some(target_id)).then_some(NavigationFailure {
        kind,
        status: status.0,
        url,
    })
}

/// Descarga o esquema externo: la navegación pendiente sin documento no va a terminar.
fn abandon_pending_load(shared: &Shared) {
    let change = shared.load.borrow_mut().abandon_uncommitted();
    if let Some(loading) = change {
        shared.emit(WebViewEvent::LoadingChanged(loading));
    }
}

/// Red de seguridad de la carga (`load.rs`): si la última navegación lleva un rato sin
/// `NavigationCompleted`, pregunta a la página si ya terminó y, si es así, apaga la carga. Solo
/// se llama desde eventos que ya ocurren (título, historial, dirección) o al activar la
/// pestaña: no hay temporizador. Lee `document.readyState`, nada más.
fn check_stale_load(core: &ICoreWebView2, shared: &Rc<Shared>) {
    let Some(id) = shared.load.borrow_mut().stale(Instant::now()) else {
        return;
    };
    let s = shared.clone();
    let c = core.clone();
    let done = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
        let complete = result.is_ok() && json == "\"complete\"";
        let now = Instant::now();
        if !complete && result.is_ok() && s.load.borrow_mut().worker_check(id, now) {
            probe_stuck_worker(&c, &s);
        }
        if !complete {
            // Para aislar la causa: `interactive` dice que algo de la página no termina de
            // bajar (el motor tiene razón); `complete` nunca llega aquí. Una vez por navegación.
            let still = s.load.borrow_mut().still_loading(id, now);
            if let Some(still) = still {
                let state: String = json
                    .chars()
                    .filter(char::is_ascii_alphabetic)
                    .take(16)
                    .collect();
                log::info!(
                    "carga larga: readyState={state} (documento confirmado: {}, {} s)",
                    still.committed,
                    still.secs
                );
            }
        }
        let settled = s.load.borrow_mut().answer(id, complete, now);
        if let Some(settled) = settled {
            log::info!(
                "carga sin aviso de fin del motor: se apagó por readyState (documento confirmado: {}, {} s)",
                settled.committed,
                settled.secs
            );
            s.emit(WebViewEvent::LoadingChanged(false));
        }
        Ok(())
    }));
    // SAFETY: interfaz COM y manejador válidos en su hilo; la cadena vive durante la llamada.
    let asked = unsafe { core.ExecuteScript(&HSTRING::from("document.readyState"), &done) };
    if asked.is_err() {
        // Sin pregunta en camino: se podrá volver a preguntar con el próximo evento.
        let _ = shared.load.borrow_mut().answer(id, false, Instant::now());
    }
}

/// Una vista no se recarga sola más de esto por workers trabados: si la cura no sirve, no se
/// entra en un ciclo de recargas.
const MAX_WORKER_CURES: u32 = 2;

/// La página sigue cargando pasado el umbral: pregunta al motor el estado de los service
/// workers y, si el del origen de la página sigue en `starting`, lo detiene y recarga la
/// página. Ver [`worker`].
///
/// La sesión de depuración propia de la vista recibe los avisos de registro de los workers pero
/// no los de versión (Edge 158). Por eso se abre una sesión hija sobre la misma página
/// (`Target.attachToTarget` en modo plano), como un cliente de depuración externo, y en ella se
/// activa `ServiceWorker`. La revisión se cierra al curar o con la próxima navegación
/// ([`end_worker_probe`]); mientras tanto solo llegan avisos de cambio de estado.
fn probe_stuck_worker(core: &ICoreWebView2, shared: &Rc<Shared>) {
    if shared.worker_cures.get() >= MAX_WORKER_CURES || shared.worker_probe.borrow().is_some() {
        return;
    }
    let url = shared.document.get_or_read(|| None);
    let Some(page_origin) = worker::origin(&url).map(str::to_owned) else {
        return;
    };
    // Débil: la suscripción vive dentro de `Shared` y no debe sostenerlo.
    let weak = Rc::downgrade(shared);
    let c = core.clone();
    let mut fired = false;
    let subscription =
        devtools_subscribe(core, "ServiceWorker.workerVersionUpdated", move |json| {
            if fired {
                return;
            }
            let (Some(s), Some(version)) =
                (weak.upgrade(), worker::stuck_version(&json, &page_origin))
            else {
                return;
            };
            let Some(session) = s.worker_session.borrow().clone() else {
                return;
            };
            fired = true;
            s.worker_cures.set(s.worker_cures.get() + 1);
            log::warn!("service worker trabado al arrancar: se detiene y se recarga la página");
            let params = format!(r#"{{"versionId":"{version}"}}"#);
            let weak = Rc::downgrade(&s);
            let reload_core = c.clone();
            let sent = devtools_call_for_session(
                &c,
                &session,
                "ServiceWorker.stopWorker",
                &params,
                move |result| {
                    if let Err(err) = &result {
                        log::warn!("no se pudo detener el service worker trabado: {err}");
                    }
                    if let Some(s) = weak.upgrade() {
                        end_worker_probe(&reload_core, &s);
                    }
                    if result.is_ok() {
                        // SAFETY: interfaz COM válida usada en su hilo.
                        let _ = unsafe { reload_core.Reload() };
                    }
                },
            );
            if sent.is_err() {
                log::warn!("no se pudo pedir que se detenga el service worker trabado");
            }
        });
    let Ok(subscription) = subscription else {
        return;
    };
    *shared.worker_probe.borrow_mut() = Some(subscription);

    // Sesión hija sobre la propia página: primero su identificador, luego el enganche.
    let weak = Rc::downgrade(shared);
    let c = core.clone();
    let asked = devtools_call(core, "Target.getTargetInfo", "{}", move |info| {
        let Some(s) = weak.upgrade() else {
            return;
        };
        let target = info
            .ok()
            .and_then(|json| worker::token_field(&json, "targetId"));
        let Some(target) = target else {
            end_worker_probe(&c, &s);
            return;
        };
        let params = format!(r#"{{"targetId":"{target}","flatten":true}}"#);
        let weak = Rc::downgrade(&s);
        let attach_core = c.clone();
        let sent = devtools_call(&c, "Target.attachToTarget", &params, move |attached| {
            let Some(s) = weak.upgrade() else {
                return;
            };
            let session = attached
                .ok()
                .and_then(|json| worker::token_field(&json, "sessionId"));
            let Some(session) = session else {
                end_worker_probe(&attach_core, &s);
                return;
            };
            // La revisión pudo cerrarse mientras tanto (navegación nueva): se suelta la sesión.
            if s.worker_probe.borrow().is_none() {
                detach_session(&attach_core, &session);
                return;
            }
            *s.worker_session.borrow_mut() = Some(session.clone());
            let enabled = devtools_call_for_session(
                &attach_core,
                &session,
                "ServiceWorker.enable",
                "{}",
                |_| {},
            );
            if enabled.is_err() {
                end_worker_probe(&attach_core, &s);
            }
        });
        if sent.is_err() {
            end_worker_probe(&c, &s);
        }
    });
    if asked.is_err() {
        end_worker_probe(core, shared);
    }
}

/// Cierra la revisión de [`probe_stuck_worker`], si hay una: baja la suscripción y suelta la
/// sesión hija (con ella se apaga su dominio `ServiceWorker`).
fn end_worker_probe(core: &ICoreWebView2, shared: &Shared) {
    let probe = shared.worker_probe.borrow_mut().take();
    let session = shared.worker_session.borrow_mut().take();
    drop(probe);
    if let Some(session) = session {
        detach_session(core, &session);
    }
}

/// Suelta una sesión hija del protocolo de depuración.
fn detach_session(core: &ICoreWebView2, session: &str) {
    let params = format!(r#"{{"sessionId":"{session}"}}"#);
    let _ = devtools_call(core, "Target.detachFromTarget", &params, |_| {});
}

/// Llama al método `method` del protocolo de depuración en la sesión hija `session` de `core`.
fn devtools_call_for_session(
    core: &ICoreWebView2,
    session: &str,
    method: &str,
    params: &str,
    done: impl FnOnce(std::result::Result<String, String>) + 'static,
) -> Result<()> {
    let core = core.cast::<ICoreWebView2_11>()?;
    let handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
            done(result.map(|()| json).map_err(|err| err.to_string()));
            Ok(())
        }));
    // SAFETY: interfaz COM y manejador válidos en su hilo; las cadenas viven durante la llamada.
    unsafe {
        core.CallDevToolsProtocolMethodForSession(
            &HSTRING::from(session),
            &HSTRING::from(method),
            &HSTRING::from(params),
            &handler,
        )
    }?;
    Ok(())
}

/// Llama al método `method` del protocolo de depuración de la vista `core`.
fn devtools_call(
    core: &ICoreWebView2,
    method: &str,
    params: &str,
    done: impl FnOnce(std::result::Result<String, String>) + 'static,
) -> Result<()> {
    let handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
            done(result.map(|()| json).map_err(|err| err.to_string()));
            Ok(())
        }));
    // SAFETY: interfaz COM y manejador válidos en su hilo; las cadenas viven durante la llamada.
    unsafe {
        core.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler)
    }?;
    Ok(())
}

/// Recibe el aviso `event` del protocolo de depuración de la vista `core` mientras viva la
/// suscripción devuelta.
fn devtools_subscribe(
    core: &ICoreWebView2,
    event: &str,
    mut handler: impl FnMut(String) + 'static,
) -> Result<DevToolsSubscription> {
    devtools_subscribe_in(core, event, move |_, json| handler(json))
}

/// Como [`devtools_subscribe`], con la sesión de la que salió el aviso (vacía: la de la vista).
fn devtools_subscribe_in(
    core: &ICoreWebView2,
    event: &str,
    mut handler: impl FnMut(String, String) + 'static,
) -> Result<DevToolsSubscription> {
    // SAFETY: interfaz COM válida en su hilo; la cadena vive durante la llamada.
    let receiver = unsafe { core.GetDevToolsProtocolEventReceiver(&HSTRING::from(event)) }?;
    let callback = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args
            // SAFETY: interfaz válida durante el aviso; `read_string` libera la cadena.
            && let Ok(json) = read_string(|raw| unsafe { args.ParameterObjectAsJson(raw) })
        {
            let session = args
                .cast::<ICoreWebView2DevToolsProtocolEventReceivedEventArgs2>()
                .ok()
                // SAFETY: como arriba.
                .and_then(|args| read_string(|raw| unsafe { args.SessionId(raw) }).ok())
                .unwrap_or_default();
            handler(session, json);
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: interfaz y manejador válidos en su hilo; `token` es un local vivo.
    unsafe { receiver.add_DevToolsProtocolEventReceived(&callback, &mut token) }?;
    Ok(DevToolsSubscription {
        receiver,
        token,
        _thread: PhantomData,
    })
}

/// Registra todos los eventos COM una sola vez.
fn register_events(
    controller: &ICoreWebView2Controller,
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    environment: &ICoreWebView2Environment,
) -> Result<()> {
    let mut token = 0i64;

    let s = shared.clone();
    let c = core.clone();
    let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        // La dirección solo se lee si hay guardián o proveedor de guion.
        let url = args.as_ref().and_then(|args| {
            (s.guard.is_set() || s.scripts.is_set())
                // SAFETY: `args` válido en su hilo.
                .then(|| read_string(|out| unsafe { args.Uri(out) }).unwrap_or_default())
        });
        // Guardián: sin guardián o con reentrada, se permite.
        let verdict = url
            .as_deref()
            .and_then(|url| s.guard.with(|guard| guard(url)));
        if let (Some(args), Some(false), Some(url)) = (args.as_ref(), verdict, url.as_ref()) {
            // SAFETY: `args` válido en su hilo.
            let _ = unsafe { args.SetCancel(true) };
            let mut user = windows::core::BOOL(0);
            // SAFETY: `args` válido en su hilo; `user` es un local vivo.
            let by_person = unsafe { args.IsUserInitiated(&mut user) }.is_ok() && user.as_bool();
            s.emit(WebViewEvent::NavigationBlocked {
                url: url.clone(),
                by_person,
            });
            return Ok(());
        }
        // Navegación que no pidió el navegador (enlace, redirección, atrás): el guion del
        // sitio nuevo se registra ya, sin esperar. Llega a tiempo cuando cambia el sitio (otro
        // proceso de página); en el mismo host ya está registrado (spike S2).
        if let Some(url) = &url {
            let _ = apply_document_script(&c, &s, url, None);
        }
        if s.perf_on {
            // Navegación nueva del marco principal: la cuenta empieza de cero.
            *s.perf.borrow_mut() = PerfStats::default();
        }
        // Navegación nueva (también la recarga de la cura): se cierra la revisión de workers.
        end_worker_probe(&c, &s);
        let id = args.as_ref().and_then(read_navigation_id);
        // Dirección de esta navegación, para ponérsela al fallo si no carga.
        let target = url.clone().or_else(|| {
            // SAFETY: `args` válido en su hilo.
            args.as_ref()
                .and_then(|args| read_string(|out| unsafe { args.Uri(out) }).ok())
        });
        if let Some(target) = &target {
            push::navigation_starting(&c, &s, target);
        }
        *s.nav_target.borrow_mut() = id.zip(target);
        let change = id.and_then(|id| s.load.borrow_mut().start(id));
        // Sin id legible se cae al comportamiento anterior (booleano simple).
        if let Some(loading) = change.or(id.is_none().then_some(true)) {
            s.emit(WebViewEvent::LoadingChanged(loading));
        }
        Ok(())
    }));
    // SAFETY: interfaz COM y manejador válidos; el token no se usa porque los manejadores
    // viven tanto como la vista.
    unsafe { core.add_NavigationStarting(&handler, &mut token) }?;

    let s = shared.clone();
    let c = core.clone();
    let handler = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
        end_worker_probe(&c, &s);
        night::page_ready(&c, &s);
        if s.perf_on {
            let stats = std::mem::take(&mut *s.perf.borrow_mut());
            if stats.seen > 0 {
                log::info!("{}", stats.summary());
            }
        }
        let id = args.as_ref().and_then(read_navigation_id);
        let change = id.and_then(|id| s.load.borrow_mut().finish(id));
        if let Some(loading) = change.or(id.is_none().then_some(false)) {
            s.emit(WebViewEvent::LoadingChanged(loading));
        }
        if let Some(args) = args.as_ref()
            && let Some(failure) = read_failure(args, id, &s)
        {
            s.emit(WebViewEvent::NavigationFailed(failure));
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_NavigationCompleted(&handler, &mut token) }?;

    // Certificados no válidos (G11-04): se anota el host y ese sitio ya no se rellena en esta
    // vista. La acción queda por omisión (no carga), salvo que la persona haya aceptado ese
    // certificado de la red local (ver `cert.rs`).
    if let Ok(core14) = core.cast::<ICoreWebView2_14>() {
        let s = shared.clone();
        let handler =
            ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args.as_ref() {
                    cert::on_error(&s, args);
                }
                Ok(())
            }));
        // SAFETY: igual que arriba.
        unsafe { core14.add_ServerCertificateErrorDetected(&handler, &mut token) }?;
    }

    // El documento ya fue confirmado: esa navegación no se abandona por una descarga ajena.
    let s = shared.clone();
    let c = core.clone();
    let handler = ContentLoadingEventHandler::create(Box::new(move |_, args| {
        passkeys::new_document(&c, &s);
        push::content_loading(&c, &s);
        let mut id = 0u64;
        // SAFETY: `args` válido en su hilo; el puntero apunta a un local vivo.
        let read = args.map(|args| unsafe { args.NavigationId(&mut id) }.is_ok());
        if read == Some(true) {
            s.load.borrow_mut().commit(id);
            s.committed.set(Some(id));
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_ContentLoading(&handler, &mut token) }?;

    // Una navegación que se vuelve descarga o abre otra aplicación (`mailto:`, `whatsapp:`)
    // puede no recibir `NavigationCompleted`: estos eventos la dan por terminada. Los
    // manejadores no cancelan ni marcan nada como manejado: el resultado no cambia.
    if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
        let s = shared.clone();
        let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
            abandon_pending_load(&s);
            // Descargas propias: la aplicación decide el destino y el motor no muestra su globo.
            if let Some(args) = args {
                let _ = downloads::on_starting(&s, &args);
            }
            Ok(())
        }));
        // SAFETY: igual que arriba.
        let _ = unsafe { core4.add_DownloadStarting(&handler, &mut token) };
    }
    // Con las descargas propias el globo del motor no sale, y con él su «Conservar» para los
    // tipos peligrosos: la revisión de tipo pasa por la aplicación, que pregunta con lo suyo.
    if let Ok(core26) = core.cast::<ICoreWebView2_26>() {
        let s = shared.clone();
        let handler =
            SaveFileSecurityCheckStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    downloads::on_save_check(&s, &args);
                }
                Ok(())
            }));
        // SAFETY: igual que arriba.
        let _ = unsafe { core26.add_SaveFileSecurityCheckStarting(&handler, &mut token) };
    }
    if let Ok(core18) = core.cast::<ICoreWebView2_18>() {
        let s = shared.clone();
        let handler = LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, _| {
            abandon_pending_load(&s);
            Ok(())
        }));
        // SAFETY: igual que arriba.
        let _ = unsafe { core18.add_LaunchingExternalUriScheme(&handler, &mut token) };
    }

    let s = shared.clone();
    let handler = SourceChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(sender) = sender {
            // SAFETY: `sender` es la interfaz COM que dispara el evento, en su hilo.
            if let Ok(url) = read_string(|out| unsafe { sender.Source(out) }) {
                s.document.set(&url);
                s.emit(WebViewEvent::UrlChanged(url));
            }
            check_stale_load(&sender, &s);
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_SourceChanged(&handler, &mut token) }?;

    let s = shared.clone();
    let handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(sender) = sender {
            // SAFETY: igual que en `SourceChanged`.
            if let Ok(title) = read_string(|out| unsafe { sender.DocumentTitle(out) }) {
                s.emit(WebViewEvent::TitleChanged(title));
            }
            check_stale_load(&sender, &s);
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_DocumentTitleChanged(&handler, &mut token) }?;

    let s = shared.clone();
    let handler = HistoryChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(sender) = sender {
            let mut back = BOOL::default();
            let mut forward = BOOL::default();
            // SAFETY: `sender` válido en su hilo; los punteros apuntan a locales vivos.
            let read = unsafe {
                sender
                    .CanGoBack(&mut back)
                    .and_then(|()| sender.CanGoForward(&mut forward))
            };
            if read.is_ok() {
                s.emit(WebViewEvent::HistoryChanged {
                    can_go_back: back.as_bool(),
                    can_go_forward: forward.as_bool(),
                });
            }
            check_stale_load(&sender, &s);
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_HistoryChanged(&handler, &mut token) }?;

    let s = shared.clone();
    let handler =
        ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(sender) = sender {
                let mut value = BOOL::default();
                // SAFETY: `sender` válido en su hilo; el puntero apunta a un local vivo.
                if unsafe { sender.ContainsFullScreenElement(&mut value) }.is_ok() {
                    s.emit(WebViewEvent::FullscreenChanged(value.as_bool()));
                }
            }
            Ok(())
        }));
    // SAFETY: igual que arriba.
    unsafe { core.add_ContainsFullScreenElementChanged(&handler, &mut token) }?;

    let s = shared.clone();
    let handler = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
        s.emit(WebViewEvent::CloseRequested);
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_WindowCloseRequested(&handler, &mut token) }?;

    let s = shared.clone();
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let kind = args.and_then(|args| {
            let mut kind = Default::default();
            // SAFETY: `args` válido en su hilo; el puntero apunta a un local vivo.
            unsafe { args.ProcessFailedKind(&mut kind) }
                .ok()
                .map(|()| kind)
        });
        s.emit(WebViewEvent::ProcessFailed(
            kind.map_or(ProcessFailure::Other, |k| failure_kind(k.0)),
        ));
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_ProcessFailed(&handler, &mut token) }?;

    let s = shared.clone();
    let handler = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: `args` válido en su hilo; el aplazamiento mantiene viva la petición
        // hasta que `fulfill` o el `Drop` de `NewWindowRequest` la resuelvan.
        let deferral = match unsafe { args.GetDeferral() } {
            Ok(deferral) => deferral,
            Err(_) => {
                // Sin aplazamiento no se puede entregar después: se bloquea ya.
                // SAFETY: igual que arriba.
                let _ = unsafe { args.SetHandled(true) };
                return Ok(());
            }
        };
        let pending = PendingWindow {
            args: args.clone(),
            deferral,
        };
        // SAFETY: `args` válido en su hilo.
        let url = read_string(|out| unsafe { args.Uri(out) }).unwrap_or_default();
        let mut user_initiated = BOOL::default();
        // SAFETY: igual que arriba; el puntero apunta a un local vivo.
        let _ = unsafe { args.IsUserInitiated(&mut user_initiated) };
        let request = NewWindowRequest {
            url,
            user_initiated: user_initiated.as_bool(),
            pending: Some(pending),
        };
        // Si no hay manejador (o hay reentrada) la petición se suelta aquí y su `Drop`
        // la bloquea.
        let _ = s
            .events
            .with(move |handler| handler(WebViewEvent::NewWindowRequested(request)));
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_NewWindowRequested(&handler, &mut token) }?;

    // Permisos: el aviso lo muestra TECNO NAV, nunca el motor. Con el aplazamiento la página
    // espera la respuesta de la persona; sin respuesta (o sin manejador) se niega.
    let s = shared.clone();
    let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: `args` válido en su hilo; el aplazamiento mantiene viva la petición hasta
        // que el `PermissionResponder` responda o se suelte.
        let deferral = match unsafe { args.GetDeferral() } {
            Ok(deferral) => deferral,
            Err(_) => {
                // SAFETY: igual que arriba.
                let _ = unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) };
                return Ok(());
            }
        };
        let mut raw_kind = Default::default();
        // SAFETY: `args` válido en su hilo; el puntero apunta a un local vivo.
        let _ = unsafe { args.PermissionKind(&mut raw_kind) };
        let mut user_initiated = BOOL::default();
        // SAFETY: igual que arriba.
        let _ = unsafe { args.IsUserInitiated(&mut user_initiated) };
        // SAFETY: `args` válido en su hilo.
        let uri = read_string(|out| unsafe { args.Uri(out) }).unwrap_or_default();
        let reply_args = args.clone();
        let responder = PermissionResponder::new(move |answer| {
            // SAFETY: interfaces COM válidas, usadas en el hilo de interfaz que las recibió.
            unsafe {
                if let Ok(extended) =
                    reply_args.cast::<ICoreWebView2PermissionRequestedEventArgs3>()
                {
                    let _ = extended.SetSavesInProfile(answer.remember);
                }
                let _ = reply_args.SetState(if answer.allow {
                    COREWEBVIEW2_PERMISSION_STATE_ALLOW
                } else {
                    COREWEBVIEW2_PERMISSION_STATE_DENY
                });
                let _ = deferral.Complete();
            }
        });
        // Solo el número del tipo: sin dirección ni host (regla 6).
        log::info!("permiso pedido: tipo {}", raw_kind.0);
        let request = PermissionRequest {
            kind: PermissionKind::from_raw(raw_kind.0),
            host: host_of(&uri),
            user_initiated: user_initiated.as_bool(),
            responder,
        };
        // Sin manejador o con reentrada la petición se suelta aquí y su `Drop` la niega.
        let _ = s
            .events
            .with(move |handler| handler(WebViewEvent::PermissionRequested(request)));
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_PermissionRequested(&handler, &mut token) }?;

    let s = shared.clone();
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut kind = Default::default();
        let mut key = 0u32;
        // SAFETY: `args` válido en su hilo; los punteros apuntan a locales vivos.
        let read = unsafe {
            args.KeyEventKind(&mut kind)
                .and_then(|()| args.VirtualKey(&mut key))
        };
        let is_down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
            || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
        let (true, true, Ok(virtual_key)) = (read.is_ok(), is_down, u16::try_from(key)) else {
            return Ok(());
        };
        let press = KeyPress {
            virtual_key,
            ctrl: modifier_down(i32::from(VK_CONTROL.0)),
            shift: modifier_down(i32::from(VK_SHIFT.0)),
            alt: modifier_down(i32::from(VK_MENU.0)),
        };
        // Atajos que la aplicación atiende con su propia pantalla (buscar, imprimir): se avisan
        // y el motor no los procesa. Los demás atajos del motor (copiar, pegar, recargar...)
        // no se tocan. Sin manejador de interfaz el atajo se deja pasar.
        let options = s.ui_options.get();
        if let Some(shortcut) = Shortcut::from_key(
            options,
            press.virtual_key,
            press.ctrl,
            press.shift,
            press.alt,
        ) && s
            .ui
            .with(|handler| handler(UiEvent::Shortcut(shortcut)))
            .is_some()
        {
            // SAFETY: `args` válido en su hilo.
            let _ = unsafe { args.SetHandled(true) };
            return Ok(());
        }
        let handled = s.keys.with(|handler| handler(press)).unwrap_or(false);
        if handled {
            // SAFETY: `args` válido en su hilo.
            let _ = unsafe { args.SetHandled(true) };
        }
        Ok(())
    }));
    // SAFETY: interfaz COM y manejador válidos; el token no se usa.
    unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) }?;

    // Interfaz propia (Etapa 10): cada manejador mira `ui_options` en cada evento y, apagado,
    // no hace nada (el motor muestra lo suyo).
    context_menu::register(controller, core, shared)?;
    dialogs::register(core, shared)?;
    let s = shared.clone();
    let c = controller.clone();
    let handler = ZoomFactorChangedEventHandler::create(Box::new(move |_, _| {
        let mut factor = 1.0f64;
        // SAFETY: controlador COM válido, usado en su hilo.
        if unsafe { c.ZoomFactor(&mut factor) }.is_ok() {
            s.emit_zoom(factor);
        }
        Ok(())
    }));
    // SAFETY: interfaz COM y manejador válidos; el token no se usa.
    unsafe { controller.add_ZoomFactorChanged(&handler, &mut token) }?;

    let s = shared.clone();
    let environment = environment.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // Camino caliente: corre por cada petición. Sin filtro no se lee nada.
        let started = Instant::now();
        let decided = s
            .filter
            .with(|filter| {
                // SAFETY: `args` válido en su hilo.
                let request = unsafe { args.Request() }.ok()?;
                // SAFETY: `request` válido en su hilo; `read_string` libera el resultado.
                let url = read_string(|out| unsafe { request.Uri(out) }).ok()?;
                // `Source` solo cambia al navegar: se guarda con `SourceChanged` y solo se
                // lee aquí si todavía no hay valor guardado.
                let document_url = s.document.get_or_read(|| {
                    sender
                        .as_ref()
                        // SAFETY: `core` es la vista que dispara el evento, en su hilo.
                        .and_then(|core| read_string(|out| unsafe { core.Source(out) }).ok())
                });
                let mut context = Default::default();
                // SAFETY: `args` válido en su hilo; el puntero apunta a un local vivo.
                let kind = match unsafe { args.ResourceContext(&mut context) } {
                    Ok(()) => resource_kind(context.0),
                    Err(_) => ResourceKind::Other,
                };
                let decision = filter(&ResourceRequest {
                    url,
                    kind,
                    document_url,
                });
                Some((decision, kind))
            })
            .flatten();
        let blocked = matches!(decided, Some((RequestDecision::Block, _)));
        if blocked {
            block_request(&environment, &args);
        }
        let now = Instant::now();
        let micros =
            u64::try_from(now.saturating_duration_since(started).as_micros()).unwrap_or(u64::MAX);
        if s.perf_on
            && let Some((_, kind)) = decided
        {
            s.perf.borrow_mut().record(kind, blocked, micros);
        }
        // Alarma siempre activa: solo cifras, nunca direcciones.
        let report = s
            .slow
            .try_borrow_mut()
            .ok()
            .and_then(|mut w| w.observe(now, micros));
        if let Some(r) = report {
            log::warn!(
                "filtro lento: peticiones={} ms_total={} ms_max={}",
                r.requests,
                r.total_ms,
                r.max_ms
            );
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_WebResourceRequested(&handler, &mut token) }?;
    register_resource_filter(core)?;

    match core.cast::<ICoreWebView2_2>() {
        Ok(core2) => {
            let s = shared.clone();
            let c = core.clone();
            let handler = DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
                night::refresh(&c, &s);
                night::page_ready(&c, &s);
                s.emit(WebViewEvent::DomReady);
                Ok(())
            }));
            // SAFETY: igual que arriba.
            unsafe { core2.add_DOMContentLoaded(&handler, &mut token) }?;
        }
        Err(err) => log::warn!("el runtime no ofrece DOMContentLoaded (WebView2_2): {err}"),
    }

    let s = shared.clone();
    let c = core.clone();
    let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // El origen sale de `Source` del evento, nunca del contenido del mensaje.
        // SAFETY: `args` válido en su hilo; `read_string` libera el resultado.
        let source = read_string(|out| unsafe { args.Source(out) }).unwrap_or_default();
        let accepted = accept_message(&source, s.internal_origin.borrow().as_deref(), 0);
        // Lo de las páginas web nunca llega al puente interno: solo se mira si es del gancho de
        // passkeys, que tiene su propio formato y sus propios topes.
        let for_passkeys = !accepted && passkeys::wants(&s, &source);
        let for_push = !accepted && push::wants(&s, &source);
        let from_web = for_passkeys || for_push;
        let json = if accepted || from_web {
            // SAFETY: `args` válido en su hilo; `read_string` libera el resultado.
            read_string(|out| unsafe { args.WebMessageAsJson(out) }).ok()
        } else {
            None
        };
        match json {
            Some(json) if accepted && json.len() <= MESSAGE_LIMIT => {
                s.emit(WebViewEvent::InternalMessage(json));
            }
            Some(json)
                if from_web
                    && ((for_passkeys && passkeys::on_message(&c, &s, &source, &json))
                        || (for_push && push::on_message(&c, &s, &source, &json))) => {}
            _ => {
                if !s.warned_discard.replace(true) {
                    log::warn!("se descartó un mensaje web que no cumple las reglas del puente");
                }
            }
        }
        Ok(())
    }));
    // SAFETY: igual que arriba.
    unsafe { core.add_WebMessageReceived(&handler, &mut token) }?;

    match core.cast::<ICoreWebView2_15>() {
        Ok(core15) => {
            let s = shared.clone();
            let handler = FaviconChangedEventHandler::create(Box::new(move |sender, _| {
                let Some(core15) = sender.and_then(|core| core.cast::<ICoreWebView2_15>().ok())
                else {
                    return Ok(());
                };
                let done = s.clone();
                let completed =
                    GetFaviconCompletedHandler::create(Box::new(move |code, stream| {
                        let bytes = match (code, stream) {
                            (Ok(()), Some(stream)) => read_stream(&stream).unwrap_or_default(),
                            _ => Vec::new(),
                        };
                        // Un ícono idéntico al último entregado no se reenvía.
                        if favicon_changed(&done.last_favicon, &bytes) {
                            done.emit(WebViewEvent::FaviconChanged(bytes));
                        }
                        Ok(())
                    }));
                // SAFETY: interfaz y manejador válidos en su hilo.
                if unsafe { core15.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &completed) }
                    .is_err()
                    && favicon_changed(&s.last_favicon, &[])
                {
                    s.emit(WebViewEvent::FaviconChanged(Vec::new()));
                }
                Ok(())
            }));
            // SAFETY: igual que arriba.
            unsafe { core15.add_FaviconChanged(&handler, &mut token) }?;
        }
        Err(err) => log::warn!("el runtime no ofrece íconos del sitio (WebView2_15): {err}"),
    }

    match core.cast::<ICoreWebView2_8>() {
        Ok(core8) => {
            let s = shared.clone();
            let handler =
                IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _| {
                    let Some(core8) = sender.and_then(|core| core.cast::<ICoreWebView2_8>().ok())
                    else {
                        return Ok(());
                    };
                    let mut playing = BOOL::default();
                    // SAFETY: interfaz válida en su hilo; el puntero apunta a un local vivo.
                    if unsafe { core8.IsDocumentPlayingAudio(&mut playing) }.is_ok() {
                        s.emit(WebViewEvent::AudioChanged(playing.as_bool()));
                    }
                    Ok(())
                }));
            // SAFETY: igual que arriba.
            unsafe { core8.add_IsDocumentPlayingAudioChanged(&handler, &mut token) }?;
        }
        Err(err) => log::warn!("el runtime no ofrece aviso de audio (WebView2_8): {err}"),
    }

    Ok(())
}

/// Opciones del entorno con argumentos adicionales; `None` si no hay argumentos. Conserva los
/// valores por defecto del motor (solo canal estable, sin cambiar nada más).
fn build_options(arguments: &str) -> Option<ICoreWebView2EnvironmentOptions> {
    if arguments.is_empty() {
        return None;
    }
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: el objeto es nuestro y aún no se compartió con COM; los métodos solo escriben
    // sus campos internos.
    unsafe {
        options.set_additional_browser_arguments(arguments.to_owned());
        options.set_release_channels(COREWEBVIEW2_RELEASE_CHANNELS_STABLE);
    }
    Some(options.into())
}

/// Argumentos del motor que nunca se aceptan (regla 4 del proyecto: no se debilita el
/// aislamiento ni la seguridad de Chromium, ni se frena el motor). Van sin guiones iniciales y
/// en minúsculas. La búsqueda es por subcadena sin importar los guiones de prefijo (Chromium
/// acepta `--`, `-` y `/`), así que también rechaza variantes como `--disable-gpu-compositing`.
const FORBIDDEN_ENGINE_ARGUMENTS: [&str; 9] = [
    "disable-web-security",
    "disable-site-isolation-trials",
    "no-sandbox",
    "single-process",
    "renderer-process-limit",
    "process-per-site",
    "disable-gpu",
    "disable-background-timer-throttling",
    "disable-component-update",
];

/// Rechaza los argumentos del motor de la lista prohibida.
fn validate_browser_arguments(arguments: &str) -> Result<()> {
    let lower = arguments.to_ascii_lowercase();
    match FORBIDDEN_ENGINE_ARGUMENTS
        .iter()
        .find(|name| lower.contains(**name))
    {
        Some(name) => Err(Error::ForbiddenArgument(name)),
        None => Ok(()),
    }
}

/// Entorno de WebView2: un juego de procesos del navegador atado a una carpeta de datos.
pub struct Environment {
    inner: ICoreWebView2Environment,
    arguments: String,
    /// Las vistas nacen en modo InPrivate: cookies, caché e historial del motor solo en memoria.
    in_private: bool,
    _thread: NotSend,
}

impl Environment {
    /// Crea el entorno con `user_data_dir` como `UserDataFolder` y sin argumentos del motor.
    /// Bloquea atendiendo mensajes hasta que WebView2 responde.
    pub fn create(user_data_dir: &Path) -> Result<Self> {
        Self::create_with_arguments(user_data_dir, "")
    }

    /// Igual que [`Environment::create`] pero con `additional_browser_arguments` como
    /// argumentos adicionales del motor (solo para pruebas de banderas). Vacío (o solo
    /// espacios) equivale a `create`: no se pasan opciones. Rechaza los argumentos de la lista
    /// prohibida con [`Error::ForbiddenArgument`].
    ///
    /// Un segundo entorno sobre la misma carpeta (recuperación del navegador) debe usar los
    /// mismos argumentos: [`Environment::browser_arguments`].
    pub fn create_with_arguments(
        user_data_dir: &Path,
        additional_browser_arguments: &str,
    ) -> Result<Self> {
        let arguments = additional_browser_arguments.trim().to_owned();
        validate_browser_arguments(&arguments)?;
        let folder = HSTRING::from(user_data_dir.as_os_str());
        let (tx, rx) = mpsc::channel();
        let for_options = arguments.clone();

        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| {
                // Sin argumentos no se pasan opciones: mismo comportamiento de siempre.
                let options = build_options(&for_options);
                // SAFETY: `folder` y `options` viven durante la llamada; el ejecutable nulo
                // pide el runtime instalado y las opciones son opcionales.
                unsafe {
                    CreateCoreWebView2EnvironmentWithOptions(
                        PCWSTR::null(),
                        &folder,
                        options.as_ref(),
                        &handler,
                    )
                }
                .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |error_code, environment| {
                error_code?;
                let _ = tx.send(environment.ok_or_else(|| windows::core::Error::from(E_POINTER)));
                Ok(())
            }),
        )?;

        let inner = rx.try_recv().map_err(|_| Error::NoResult)??;
        Ok(Self {
            inner,
            arguments,
            in_private: false,
            _thread: PhantomData,
        })
    }

    /// Igual que [`Environment::create_with_arguments`] pero sin bloquear: devuelve de inmediato
    /// y `on_created` corre después, en el hilo de interfaz, desde el bucle de mensajes, con
    /// el entorno listo o con el error. Los argumentos prohibidos se rechazan aquí mismo, antes
    /// de pedir nada a WebView2 (y `on_created` no se llama).
    pub fn create_async(
        user_data_dir: &Path,
        additional_browser_arguments: &str,
        on_created: impl FnOnce(Result<Self>) + 'static,
    ) -> Result<()> {
        let arguments = additional_browser_arguments.trim().to_owned();
        validate_browser_arguments(&arguments)?;
        let folder = HSTRING::from(user_data_dir.as_os_str());
        let for_options = arguments.clone();

        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |error_code, environment| {
                let result = error_code
                    .map_err(Error::from)
                    .and_then(|()| {
                        environment
                            .ok_or_else(|| Error::from(windows::core::Error::from(E_POINTER)))
                    })
                    .map(|inner| Self {
                        inner,
                        arguments,
                        in_private: false,
                        _thread: PhantomData,
                    });
                on_created(result);
                Ok(())
            },
        ));
        // Sin argumentos no se pasan opciones: mismo comportamiento de siempre.
        let options = build_options(&for_options);
        // SAFETY: `folder` y `options` viven durante la llamada; el ejecutable nulo pide el
        // runtime instalado y las opciones son opcionales. El manejador vive hasta que
        // WebView2 lo invoque.
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &folder,
                options.as_ref(),
                &handler,
            )
        }
        .map_err(webview2_com::Error::WindowsError)?;
        Ok(())
    }

    /// Argumentos del motor con que se creó el entorno (vacío si ninguno).
    pub fn browser_arguments(&self) -> &str {
        &self.arguments
    }

    /// Desde ahora, las vistas nuevas nacen en modo InPrivate (ventana privada): el motor guarda
    /// cookies, caché, almacenamiento de los sitios e historial solo en memoria y los suelta al
    /// cerrar. No cambia las vistas que ya existen.
    pub fn set_in_private(&mut self, on: bool) {
        self.in_private = on;
    }

    /// Versión del runtime de WebView2 en uso (`BrowserVersionString`), por ejemplo `130.0.2849.56`.
    pub fn browser_version(&self) -> Result<String> {
        // SAFETY: interfaz COM válida usada en su hilo; `read_string` libera el resultado.
        Ok(read_string(|out| unsafe {
            self.inner.BrowserVersionString(out)
        })?)
    }

    /// Crea una vista web hija de `parent` de forma asíncrona. Nace oculta y sin tamaño.
    ///
    /// `profile` es el perfil de WebView2 dentro de este entorno: cookies, almacenamiento y
    /// caché propios, con los mismos procesos de navegador y GPU. `None` usa el perfil por
    /// omisión. El nombre se valida con [`is_valid_profile_name`].
    ///
    /// Devuelve de inmediato; no atiende mensajes. `on_created` corre después, en el hilo
    /// de interfaz, desde el bucle de mensajes, con la vista ya configurada y con todos
    /// los eventos registrados.
    pub fn create_webview(
        &self,
        parent: HWND,
        profile: Option<&str>,
        on_created: impl FnOnce(Result<WebView>) + 'static,
    ) -> Result<()> {
        if profile.is_some_and(|name| !is_valid_profile_name(name)) {
            return Err(Error::InvalidProfile);
        }
        let environment = self.inner.clone();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |error_code, controller| {
                let result = error_code
                    .map_err(Error::from)
                    .and_then(|()| {
                        controller.ok_or_else(|| Error::from(windows::core::Error::from(E_POINTER)))
                    })
                    .and_then(|controller| WebView::from_controller(controller, environment));
                on_created(result);
                Ok(())
            },
        ));
        if profile.is_none() && !self.in_private {
            // SAFETY: un `parent` que no sea una ventana válida produce un error, no
            // comportamiento indefinido. El manejador vive hasta que WebView2 lo invoque.
            unsafe { self.inner.CreateCoreWebView2Controller(parent, &handler) }?;
            return Ok(());
        }
        let environment10: ICoreWebView2Environment10 = self.inner.cast()?;
        // SAFETY: interfaz COM válida usada en su hilo; crea un objeto de opciones nuevo.
        let options = unsafe { environment10.CreateCoreWebView2ControllerOptions() }?;
        if let Some(profile) = profile {
            let name = HSTRING::from(profile);
            // SAFETY: `name` vive durante la llamada; WebView2 copia el texto.
            unsafe { options.SetProfileName(&name) }?;
        }
        if self.in_private {
            // SAFETY: interfaz COM válida usada en su hilo; solo fija un valor.
            unsafe { options.SetIsInPrivateModeEnabled(true) }?;
        }
        // SAFETY: como en `CreateCoreWebView2Controller`; `options` y el manejador viven hasta
        // que WebView2 los suelte.
        unsafe {
            environment10.CreateCoreWebView2ControllerWithOptions(parent, &options, &handler)
        }?;
        Ok(())
    }
}

/// Nombre de perfil aceptado: de 1 a 64 caracteres ASCII, letras, cifras, `-` o `_`. WebView2
/// admite algo más, pero estos bastan y no dependen de mayúsculas ni de espacios al final.
pub fn is_valid_profile_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Suscripción a un aviso del protocolo de depuración ([`WebView::subscribe_devtools_event`]).
/// Al soltarla se da de baja.
pub struct DevToolsSubscription {
    receiver: ICoreWebView2DevToolsProtocolEventReceiver,
    token: i64,
    _thread: NotSend,
}

impl Drop for DevToolsSubscription {
    fn drop(&mut self) {
        // SAFETY: interfaz válida en su hilo; el token es el que dio el alta. Si la vista ya se
        // cerró, la baja falla sin efecto.
        let _ = unsafe {
            self.receiver
                .remove_DevToolsProtocolEventReceived(self.token)
        };
    }
}

/// Una vista web: el contenido de una pestaña.
pub struct WebView {
    controller: ICoreWebView2Controller,
    core: ICoreWebView2,
    shared: Rc<Shared>,
    environment: ICoreWebView2Environment,
    _thread: NotSend,
}

impl WebView {
    /// Configura la vista y registra los eventos antes de entregarla.
    fn from_controller(
        controller: ICoreWebView2Controller,
        environment: ICoreWebView2Environment,
    ) -> Result<Self> {
        // SAFETY: `controller` es una interfaz COM válida recién creada en este hilo.
        let core = unsafe { controller.CoreWebView2() }?;
        apply_settings(&core)?;
        let shared = Rc::new(Shared {
            events: Slot::new(),
            keys: Slot::new(),
            filter: Slot::new(),
            guard: Slot::new(),
            scripts: Slot::new(),
            doc_script: RefCell::default(),
            internal_origin: RefCell::new(None),
            warned_discard: Cell::new(false),
            document: DocumentSource::default(),
            load: RefCell::default(),
            worker_probe: RefCell::new(None),
            worker_cures: Cell::new(0),
            worker_session: RefCell::new(None),
            fill_busy: Cell::new(false),
            watch: watch::Watch::default(),
            night: night::Night::default(),
            passkeys: passkeys::Passkeys::default(),
            push: push::PushHook::default(),
            cert_error_hosts: RefCell::new(Vec::new()),
            cert_pending: RefCell::new(Vec::new()),
            ui: Slot::new(),
            ui_options: Cell::new(UiOptions::default()),
            downloads: downloads::Downloads::default(),
            find: find::FindState::default(),
            status_token: Cell::new(None),
            last_zoom: Cell::new(1.0),
            nav_target: RefCell::new(None),
            committed: Cell::new(None),
            last_favicon: RefCell::new(None),
            perf_on: perf_enabled(),
            perf: RefCell::new(PerfStats::default()),
            slow: RefCell::new(SlowWindow::default()),
        });
        register_events(&controller, &core, &shared, &environment)?;
        Ok(Self {
            controller,
            core,
            shared,
            environment,
            _thread: PhantomData,
        })
    }

    /// Reemplaza el manejador de eventos. Sin manejador, los eventos se descartan.
    /// Un evento que llega mientras el manejador ya corre también se descarta.
    pub fn set_event_handler(&self, handler: impl FnMut(WebViewEvent) + 'static) {
        self.shared.events.set(Some(Box::new(handler)));
    }

    /// Reemplaza el manejador de teclas; debe devolver `true` si atendió la tecla.
    /// Sin manejador, las teclas quedan "no atendidas".
    pub fn set_key_handler(&self, handler: impl FnMut(KeyPress) -> bool + 'static) {
        self.shared.keys.set(Some(Box::new(handler)));
    }

    /// Filtro de peticiones de recursos de esta vista. Se consulta de forma síncrona por cada
    /// petición; `Block` responde vacío (403) sin ir a la red. Reemplaza al filtro anterior.
    /// Sin filtro, todo se permite; una petición que llega con el filtro ya corriendo se permite.
    pub fn set_request_filter(
        &self,
        filter: impl FnMut(&ResourceRequest) -> RequestDecision + 'static,
    ) {
        self.shared.filter.set(Some(Box::new(filter)));
    }

    /// Guardián de navegación del marco principal: recibe la dirección de destino y devuelve
    /// `true` para permitir. Si devuelve `false`, la navegación se cancela y se emite
    /// [`WebViewEvent::NavigationBlocked`]. Reemplaza al anterior.
    pub fn set_navigation_guard(&self, guard: impl FnMut(&str) -> bool + 'static) {
        self.shared.guard.set(Some(Box::new(guard)));
    }

    /// Proveedor del guion de documento (scriptlets): recibe la dirección de destino de cada
    /// navegación del marco principal. Reemplaza al anterior.
    pub fn set_script_provider(&self, provider: impl FnMut(&str) -> DocumentScript + 'static) {
        self.shared.scripts.set(Some(Box::new(provider)));
    }

    /// Si la pestaña lleva un rato «cargando» sin aviso de fin del motor, pregunta a la página
    /// si ya terminó (ver `check_stale_load`). Para llamar al activar la pestaña.
    pub fn check_loading(&self) {
        check_stale_load(&self.core, &self.shared);
    }

    /// Ejecuta JavaScript en el documento actual. No espera ni entrega el resultado ni
    /// bombea mensajes.
    pub fn execute_script(&self, js: &str) -> Result<()> {
        let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        // SAFETY: interfaz COM y manejador válidos en su hilo; la cadena vive durante la llamada.
        unsafe { self.core.ExecuteScript(&HSTRING::from(js), &done) }?;
        Ok(())
    }

    /// Escribe `text` en el campo con el foco, sobre lo que esté seleccionado, como si se
    /// escribiera (con `beforeinput` e `input`, y se puede deshacer). Lo usa la corrección de una
    /// palabra: el motor la dejó seleccionada al abrir el menú. Escribe en lo que tenga el foco,
    /// que la página puede mover: nunca con usuarios, contraseñas ni códigos (para eso están los
    /// rellenos, que comprueban el origen y el campo).
    pub fn insert_text(&self, text: &str) -> Result<()> {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return Ok(());
        }
        let mut params = String::from("{\"text\":");
        fill::push_json_string(&mut params, &clean);
        params.push('}');
        self.call_devtools_method("Input.insertText", &params, |result| {
            if result.is_err() {
                log::info!("ortografía: el motor no aceptó la corrección");
            }
        })
    }

    /// Llama un método del protocolo de depuración de Chromium en esta vista, sin abrir puerto
    /// ni herramientas de desarrollo: es la vía del propio anfitrión. `params` es el objeto JSON
    /// de parámetros. `done` recibe el JSON de la respuesta o el error. No bloquea.
    pub fn call_devtools_method(
        &self,
        method: &str,
        params: &str,
        done: impl FnOnce(std::result::Result<String, String>) + 'static,
    ) -> Result<()> {
        devtools_call(&self.core, method, params, done)
    }

    /// Como [`WebView::call_devtools_method`], pero en una sesión hija: un marco de otro origen
    /// al que se adjuntó con `Target.setAutoAttach` en modo plano (`flatten`). `session_id` es
    /// el que trae el aviso `Target.attachedToTarget`.
    pub fn call_devtools_method_for_session(
        &self,
        session_id: &str,
        method: &str,
        params: &str,
        done: impl FnOnce(std::result::Result<String, String>) + 'static,
    ) -> Result<()> {
        devtools_call_for_session(&self.core, session_id, method, params, done)
    }

    /// Busca los campos de acceso visibles del marco principal (en un gesto de la persona).
    /// Devuelve solo metadatos, sin valores. El origen sale del árbol de marcos del navegador.
    /// Con campos ausentes devuelve `Ok` con `has_password_field` en falso. Si el origen real del
    /// documento no es el del árbol de marcos (por ejemplo un documento con `sandbox`, de origen
    /// opaco) devuelve `Err(OriginMismatch)`: sin llave (G11B-01).
    pub fn find_login_fields(
        &self,
        done: impl FnOnce(std::result::Result<LoginForm, FillError>) + 'static,
    ) {
        fill::find_login_fields(&self.core, &self.shared, done);
    }

    /// Rellena usuario y contraseña en el marco principal si su origen es EXACTAMENTE
    /// `expected_origin` y es seguro (y la vista no registró un error de certificado para ese
    /// sitio); si no, no escribe nada. Escribe sobre el campo exacto, por su `objectId`, desde el
    /// mundo aislado (setter nativo y eventos `input` y `change`): nada depende del foco, así que
    /// un iframe no puede recibir los valores. Los iframes no reciben nada.
    pub fn fill_login(
        &self,
        expected_origin: &str,
        username: &str,
        password: &str,
        done: impl FnOnce(std::result::Result<(), FillError>) + 'static,
    ) {
        fill::fill_login(
            &self.core,
            &self.shared,
            expected_origin,
            username,
            password,
            done,
        );
    }

    /// Lee usuario y contraseña de los campos de acceso para guardarlos ("Guardar esta
    /// contraseña"). Solo origen seguro. Es el único caso en que un valor pasa por el mundo
    /// aislado; el resultado se borra al soltarlo.
    pub fn read_login_for_save(
        &self,
        done: impl FnOnce(std::result::Result<CapturedLogin, FillError>) + 'static,
    ) {
        fill::read_login_for_save(&self.core, &self.shared, done);
    }

    /// Rellena el campo de código de un solo uso (segundo paso) del marco principal si su origen
    /// es EXACTAMENTE `origin` y es seguro, con las mismas garantías que [`WebView::fill_login`]:
    /// campo exacto por `objectId` desde el mundo aislado, documento y origen vueltos a comprobar,
    /// sin foco, iframes sin acceso. `code` son de 1 a 16 letras o cifras ASCII; otra cosa da
    /// `Engine("codigo")`. Sin campo de código visible da `NoFields`.
    pub fn fill_one_time_code(
        &self,
        origin: &str,
        code: &str,
        done: impl FnOnce(std::result::Result<(), FillError>) + 'static,
    ) {
        fill::fill_one_time_code(&self.core, &self.shared, origin, code, done);
    }

    /// Rellena el campo de usuario o correo del marco principal (primer paso de un acceso en dos
    /// pasos), con las mismas garantías que [`WebView::fill_login`]. Sin campo da `NoFields`.
    pub fn fill_username(
        &self,
        origin: &str,
        username: &str,
        done: impl FnOnce(std::result::Result<(), FillError>) + 'static,
    ) {
        fill::fill_username(&self.core, &self.shared, origin, username, done);
    }

    /// Pone el vigilante de acceso en el documento actual del marco principal (G12): avisa de
    /// envíos de formularios de acceso, del primer paso de un acceso en dos pasos y de clics en
    /// campos de acceso (ver [`LoginWatchEvent`]). Corre en un mundo aislado propio;
    /// la página no ve ni el guion ni el enlace. Solo eventos de confianza, campos visibles, marco
    /// principal y origen seguro; el origen del evento sale del navegador. Idempotente por
    /// documento. Se cae solo al navegar: la aplicación lo vuelve a pedir tras el escaneo de la
    /// página nueva. `on_event` reemplaza al anterior y corre en el hilo de interfaz; no debe
    /// llamar a [`WebView::stop_watching_logins`] desde dentro. Sin sondeos ni temporizadores.
    pub fn watch_logins(&self, on_event: impl FnMut(LoginWatchEvent) + 'static) -> Result<()> {
        let handler: watch::Handler = Rc::new(RefCell::new(on_event));
        watch::start(&self.core, &self.shared, handler)
    }

    /// Quita el vigilante y su suscripción (pestaña cerrada o bóveda apagada).
    pub fn stop_watching_logins(&self) {
        watch::stop(&self.core, &self.shared);
    }

    /// Recibe el aviso `event` del protocolo de depuración (por ejemplo
    /// `Target.attachedToTarget`). `handler` recibe el JSON de sus parámetros. La suscripción
    /// dura lo que viva el valor devuelto: al soltarlo se da de baja.
    pub fn subscribe_devtools_event(
        &self,
        event: &str,
        handler: impl FnMut(String) + 'static,
    ) -> Result<DevToolsSubscription> {
        devtools_subscribe(&self.core, event, handler)
    }

    /// Identificador del proceso principal del motor, o cero si no se pudo leer.
    pub fn browser_process_id(&self) -> u32 {
        let mut pid = 0;
        // SAFETY: vista válida; `pid` es un destino válido durante la llamada.
        match unsafe { self.core.BrowserProcessId(&mut pid) } {
            Ok(()) => pid,
            Err(_) => 0,
        }
    }

    /// Declara el origen de las páginas internas, por ejemplo `https://interno.tecnonav.example`.
    /// Solo los mensajes web cuyo documento emisor pertenezca exactamente a ese origen se
    /// entregan como [`WebViewEvent::InternalMessage`]. Sin origen declarado, todos se descartan.
    pub fn set_internal_origin(&self, origin: &str) {
        let origin = origin.strip_suffix('/').unwrap_or(origin);
        *self.shared.internal_origin.borrow_mut() = Some(origin.to_owned());
    }

    /// Suspende la vista (`TrySuspend`). WebView2 exige que esté oculta. Asíncrono: `on_done`
    /// recibe `Ok(true)` si quedó suspendida. No bombea mensajes.
    pub fn try_suspend(&self, on_done: impl FnOnce(Result<bool>) + 'static) -> Result<()> {
        let core = self.core.cast::<ICoreWebView2_3>()?;
        let handler = TrySuspendCompletedHandler::create(Box::new(move |code, suspended| {
            on_done(code.map(|()| suspended).map_err(Error::from));
            Ok(())
        }));
        // SAFETY: interfaz y manejador válidos; el manejador vive hasta que WebView2 lo invoque.
        unsafe { core.TrySuspend(&handler) }?;
        Ok(())
    }

    /// Sirve la carpeta `folder` como `https://{host}/` dentro de esta vista, sin salir a la
    /// red. Es el origen de las páginas internas. Otros sitios no pueden leer sus archivos:
    /// el acceso entre orígenes queda denegado.
    pub fn map_internal_host(&self, host: &str, folder: &Path) -> Result<()> {
        let core = self.core.cast::<ICoreWebView2_3>()?;
        // SAFETY: interfaz COM válida usada en su hilo; las cadenas viven durante la llamada.
        unsafe {
            core.SetVirtualHostNameToFolderMapping(
                &HSTRING::from(host),
                &HSTRING::from(folder.as_os_str()),
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
            )
        }?;
        Ok(())
    }

    /// Reanuda una vista suspendida.
    pub fn resume(&self) -> Result<()> {
        let core = self.core.cast::<ICoreWebView2_3>()?;
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { core.Resume() }?;
        Ok(())
    }

    pub fn is_suspended(&self) -> Result<bool> {
        let core = self.core.cast::<ICoreWebView2_3>()?;
        let mut value = BOOL::default();
        // SAFETY: interfaz válida en su hilo; el puntero apunta a un local vivo.
        unsafe { core.IsSuspended(&mut value) }?;
        Ok(value.as_bool())
    }

    /// Pide al motor gastar menos memoria en esta vista, o volver a lo normal.
    pub fn set_low_memory(&self, low: bool) -> Result<()> {
        let level = if low {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        let core = self.core.cast::<ICoreWebView2_19>()?;
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { core.SetMemoryUsageTargetLevel(level) }?;
        Ok(())
    }

    pub fn is_playing_audio(&self) -> Result<bool> {
        let core = self.core.cast::<ICoreWebView2_8>()?;
        let mut value = BOOL::default();
        // SAFETY: interfaz válida en su hilo; el puntero apunta a un local vivo.
        unsafe { core.IsDocumentPlayingAudio(&mut value) }?;
        Ok(value.as_bool())
    }

    /// Silencia la página (`true`) o le devuelve el sonido. La página sigue reproduciendo; solo
    /// no se oye.
    pub fn set_muted(&self, muted: bool) -> Result<()> {
        let core = self.core.cast::<ICoreWebView2_8>()?;
        // SAFETY: interfaz COM válida usada en su hilo; sin punteros.
        unsafe { core.SetIsMuted(muted) }?;
        Ok(())
    }

    /// Navega a una dirección absoluta.
    /// Navega a `url`. Si el sitio de destino necesita otro guion de documento, la navegación
    /// sale cuando ese guion ya quedó registrado (medio milisegundo): registrado antes de
    /// navegar corre en el primer documento siempre, también en el mismo sitio (spike S2).
    pub fn navigate(&self, url: &str) -> Result<()> {
        let seq = self.next_navigation();
        let then = Some((seq, Then::Navigate(url.to_owned())));
        if apply_document_script(&self.core, &self.shared, url, then) {
            return Ok(());
        }
        // SAFETY: interfaz COM válida usada en su hilo; la cadena vive durante la llamada.
        unsafe { self.core.Navigate(&HSTRING::from(url)) }?;
        Ok(())
    }

    /// Anula una navegación que esperaba su guion: la pedida ahora manda.
    fn next_navigation(&self) -> u64 {
        let mut state = self.shared.doc_script.borrow_mut();
        state.nav_seq = state.nav_seq.wrapping_add(1);
        state.nav_seq
    }

    /// Envía un mensaje JSON al documento principal actual (`PostWebMessageAsJson`); la página
    /// lo recibe en `window.chrome.webview` como evento `message`. El mensaje llega al documento
    /// que esté cargado sea cual sea su origen: quien llama debe comprobar antes que la vista
    /// muestra una página interna y que no hay una navegación en curso, o el contenido (por
    /// ejemplo un historial) iría a una página externa.
    pub fn post_json(&self, json: &str) -> Result<()> {
        // SAFETY: interfaz COM válida usada en su hilo; la cadena vive durante la llamada.
        unsafe { self.core.PostWebMessageAsJson(&HSTRING::from(json)) }?;
        Ok(())
    }

    /// Enciende o apaga la comprobación de reputación (SmartScreen) de esta vista. Al crear la
    /// vista queda apagada; este método la cambia después. Falla si el runtime no ofrece
    /// `ICoreWebView2Settings8`.
    pub fn set_reputation_checking(&self, on: bool) -> Result<()> {
        // SAFETY: interfaz COM válida usada en su hilo.
        let settings = unsafe { self.core.Settings() }?;
        let settings = settings.cast::<ICoreWebView2Settings8>()?;
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { settings.SetIsReputationCheckingRequired(on) }?;
        Ok(())
    }

    /// Enciende o apaga la página de error de red del motor (sin conexión, DNS, certificado...).
    /// Nace encendida. Apagada, la vista queda en blanco al fallar y la aplicación muestra la
    /// suya al recibir [`WebViewEvent::NavigationFailed`]. Un certificado inválido sigue sin
    /// cargar, salvo lo que la persona acepte con [`WebView::accept_certificate`].
    pub fn set_builtin_error_page(&self, on: bool) -> Result<()> {
        // SAFETY: interfaz COM válida usada en su hilo.
        let settings = unsafe { self.core.Settings() }?;
        // SAFETY: interfaz COM válida usada en su hilo; solo un booleano.
        unsafe { settings.SetIsBuiltInErrorPageEnabled(on) }?;
        Ok(())
    }

    /// La persona aceptó, en la interfaz propia, seguir a `url` con el certificado no válido que
    /// esta vista acaba de recibir. Solo en la red local y hasta cerrar TECNO NAV. `false` si no
    /// hay qué aceptar.
    pub fn accept_certificate(&self, url: &str) -> bool {
        cert::accept(&self.shared, url)
    }

    /// Muestra HTML propio (`NavigateToString`).
    pub fn show_html(&self, html: &str) -> Result<()> {
        self.next_navigation();
        // SAFETY: interfaz COM válida usada en su hilo; la cadena vive durante la llamada.
        unsafe { self.core.NavigateToString(&HSTRING::from(html)) }?;
        Ok(())
    }

    /// Recarga. Si el guion de documento del sitio cambió (reglas nuevas, pausa del escudo),
    /// la recarga sale cuando el nuevo quedó registrado: en el mismo sitio, registrar sin
    /// esperar llega tarde (spike S2).
    pub fn reload(&self) -> Result<()> {
        let seq = self.next_navigation();
        let url = self.url().unwrap_or_default();
        if apply_document_script(&self.core, &self.shared, &url, Some((seq, Then::Reload))) {
            return Ok(());
        }
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { self.core.Reload() }?;
        Ok(())
    }

    pub fn stop(&self) -> Result<()> {
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { self.core.Stop() }?;
        Ok(())
    }

    pub fn go_back(&self) -> Result<()> {
        self.next_navigation();
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { self.core.GoBack() }?;
        Ok(())
    }

    pub fn go_forward(&self) -> Result<()> {
        self.next_navigation();
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { self.core.GoForward() }?;
        Ok(())
    }

    /// Dirección actual (`Source`).
    pub fn url(&self) -> Result<String> {
        // SAFETY: interfaz COM válida usada en su hilo; `read_string` libera el resultado.
        Ok(read_string(|out| unsafe { self.core.Source(out) })?)
    }

    /// Título actual (`DocumentTitle`).
    pub fn title(&self) -> Result<String> {
        // SAFETY: interfaz COM válida usada en su hilo; `read_string` libera el resultado.
        Ok(read_string(|out| unsafe { self.core.DocumentTitle(out) })?)
    }

    /// Ubica la vista en píxeles, en coordenadas cliente de la ventana madre.
    pub fn set_bounds(&self, x: i32, y: i32, width: i32, height: i32) -> Result<()> {
        let bounds = RECT {
            left: x,
            top: y,
            right: x.saturating_add(width),
            bottom: y.saturating_add(height),
        };
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { self.controller.SetBounds(bounds) }?;
        Ok(())
    }

    /// Fija el color que se ve en la vista donde la página no pinta, o mientras aún no se dibuja
    /// (al volver a una pestaña suspendida, por ejemplo). `rgb` es `0xRRGGBB`, opaco.
    pub fn set_background(&self, rgb: u32) -> Result<()> {
        let controller = self.controller.cast::<ICoreWebView2Controller2>()?;
        let color = background_color(rgb);
        // SAFETY: interfaz COM válida usada en su hilo; `color` se pasa por valor.
        unsafe { controller.SetDefaultBackgroundColor(color) }?;
        Ok(())
    }

    pub fn set_visible(&self, visible: bool) -> Result<()> {
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { self.controller.SetIsVisible(visible) }?;
        Ok(())
    }

    /// Da el foco del teclado a la vista (`MoveFocus` programático).
    pub fn focus(&self) -> Result<()> {
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe {
            self.controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
        }?;
        Ok(())
    }

    /// Avisa que la ventana madre se movió, para reubicar elementos emergentes.
    pub fn notify_parent_moved(&self) -> Result<()> {
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { self.controller.NotifyParentWindowPositionChanged() }?;
        Ok(())
    }

    /// Borra las contraseñas que el motor guardó en el perfil de esta vista (irreversible).
    /// Nunca se llama sola: la interfaz lo pide con confirmación. Asíncrono: `done` corre en el
    /// hilo de interfaz cuando WebView2 termina. No bombea mensajes. Solo toca las
    /// contraseñas del perfil de esta vista, no el resto de sus datos.
    pub fn clear_saved_passwords(&self, done: impl FnOnce(Result<()>) + 'static) -> Result<()> {
        let core = self.core.cast::<ICoreWebView2_13>()?;
        // SAFETY: interfaces COM válidas usadas en su hilo.
        let profile = unsafe { core.Profile() }?;
        let profile = profile.cast::<ICoreWebView2Profile2>()?;
        let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |code| {
            done(code.map_err(Error::from));
            Ok(())
        }));
        // SAFETY: perfil y manejador válidos; el manejador vive hasta que WebView2 lo invoque.
        unsafe {
            profile.ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE, &handler)
        }?;
        Ok(())
    }

    /// Borra datos de navegación del perfil de esta vista (irreversible; la interfaz lo pide con
    /// confirmación). `cache` y `cookies` eligen qué ([`clear_data_mask`]); nunca toca
    /// contraseñas, historial de descargas, autorrelleno ni ajustes. `since` son segundos desde
    /// 1970: borra desde ese instante hasta ahora; `None` borra todo el tiempo. Con ambos en
    /// `false` no hace nada y `done` corre de inmediato. Asíncrono: `done` corre en el hilo de
    /// interfaz. Si el runtime no trae la interfaz del perfil, devuelve error ordenado.
    pub fn clear_browsing_data(
        &self,
        cache: bool,
        cookies: bool,
        since: Option<f64>,
        done: impl FnOnce(Result<()>) + 'static,
    ) -> Result<()> {
        let mask = clear_data_mask(cache, cookies);
        if mask == 0 {
            done(Ok(()));
            return Ok(());
        }
        let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(mask);
        let core = self.core.cast::<ICoreWebView2_13>()?;
        // SAFETY: interfaces COM válidas usadas en su hilo.
        let profile = unsafe { core.Profile() }?;
        let profile = profile.cast::<ICoreWebView2Profile2>()?;
        let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |code| {
            done(code.map_err(Error::from));
            Ok(())
        }));
        match since {
            Some(start) => {
                // Un segundo de margen hacia el futuro para cubrir el reloj del motor.
                let end = start.max(unix_now_secs()) + 1.0;
                // SAFETY: perfil y manejador válidos; el manejador vive hasta que WebView2 lo
                // invoque.
                unsafe { profile.ClearBrowsingDataInTimeRange(kinds, start, end, &handler) }?;
            }
            // SAFETY: igual que arriba.
            None => unsafe { profile.ClearBrowsingData(kinds, &handler) }?,
        }
        Ok(())
    }

    /// Lista las decisiones de permisos que la persona dejó guardadas por sitio (permitir o
    /// bloquear). Asíncrono: `done` corre en el hilo de interfaz. Si el runtime no trae
    /// `ICoreWebView2Profile4`, devuelve error ordenado (la interfaz oculta la sección).
    pub fn site_permissions(
        &self,
        done: impl FnOnce(Result<Vec<SitePermission>>) + 'static,
    ) -> Result<()> {
        let core = self.core.cast::<ICoreWebView2_13>()?;
        // SAFETY: interfaces COM válidas usadas en su hilo.
        let profile = unsafe { core.Profile() }?;
        let profile = profile.cast::<ICoreWebView2Profile4>()?;
        let handler =
            GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(move |code, view| {
                done(code.map_err(Error::from).and_then(|()| {
                    let Some(view) = view else {
                        return Ok(Vec::new());
                    };
                    read_permission_rows(&view)
                }));
                Ok(())
            }));
        // SAFETY: perfil y manejador válidos; el manejador vive hasta que WebView2 lo invoque.
        unsafe { profile.GetNonDefaultPermissionSettings(&handler) }?;
        Ok(())
    }

    /// Fija la decisión guardada de un permiso para un origen: `Some(true)` permitir,
    /// `Some(false)` bloquear, `None` volver a preguntar. Asíncrono: `done` corre en el hilo de
    /// interfaz.
    pub fn set_site_permission(
        &self,
        origin: &str,
        kind: PermissionKind,
        allowed: Option<bool>,
        done: impl FnOnce(Result<()>) + 'static,
    ) -> Result<()> {
        if origin.is_empty() || kind.code().is_none() {
            return Err(Error::InvalidArgument("permiso de sitio"));
        }
        let state = match allowed {
            Some(true) => COREWEBVIEW2_PERMISSION_STATE_ALLOW,
            Some(false) => COREWEBVIEW2_PERMISSION_STATE_DENY,
            None => COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
        };
        let core = self.core.cast::<ICoreWebView2_13>()?;
        // SAFETY: interfaces COM válidas usadas en su hilo.
        let profile = unsafe { core.Profile() }?;
        let profile = profile.cast::<ICoreWebView2Profile4>()?;
        let handler = SetPermissionStateCompletedHandler::create(Box::new(move |code| {
            done(code.map_err(Error::from));
            Ok(())
        }));
        let origin = HSTRING::from(origin);
        // SAFETY: perfil, origen y manejador válidos; el manejador vive hasta que WebView2 lo
        // invoque y `origin` se copia dentro de la llamada.
        unsafe {
            profile.SetPermissionState(
                COREWEBVIEW2_PERMISSION_KIND(kind.raw()),
                PCWSTR(origin.as_ptr()),
                state,
                &handler,
            )
        }?;
        Ok(())
    }

    /// Fija el esquema de color que ven las páginas (`prefers-color-scheme`). El ajuste es del
    /// perfil de WebView2: vale para todas las vistas del mismo perfil, no solo para esta.
    pub fn set_color_scheme(&self, dark: bool) -> Result<()> {
        let scheme = if dark {
            COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK
        } else {
            COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT
        };
        let core = self.core.cast::<ICoreWebView2_13>()?;
        // SAFETY: interfaces COM válidas usadas en su hilo.
        unsafe { core.Profile()?.SetPreferredColorScheme(scheme) }?;
        Ok(())
    }

    /// Pone o quita el modo nocturno de las páginas en esta vista: oscurece las que no lo traen
    /// y pide el suyo a las que sí. Sin recargar. Devuelve `false` si ya estaba así.
    pub fn set_night(&self, on: bool) -> Result<bool> {
        night::set(&self.core, &self.shared, on)
    }

    /// Enciende las passkeys de la bóveda en esta vista: `on_event` recibe lo que piden las
    /// páginas. Cada pedido se contesta con uno de los métodos de abajo. Repetirlo solo cambia
    /// el manejador.
    pub fn enable_passkeys(&self, on_event: impl FnMut(PasskeyEvent) + 'static) -> Result<()> {
        passkeys::enable(&self.core, &self.shared, on_event)
    }

    /// Enciende el gancho de avisos push en esta vista: `on_request` recibe lo que piden las
    /// páginas (`subscribe`, `getSubscription`, `unsubscribe`); cada pedido se contesta con
    /// [`WebView::push_reply`]. Repetirlo solo cambia el manejador.
    pub fn enable_push(
        &self,
        on_request: impl FnMut(PushRequest) + 'static,
        early: impl Fn(&str) -> bool + 'static,
    ) -> Result<()> {
        push::enable(&self.core, &self.shared, on_request, early)
    }

    /// Apaga el gancho de avisos push en los documentos nuevos.
    pub fn disable_push(&self) {
        push::disable(&self.core, &self.shared);
    }

    /// Responde un pedido de push: `subscription` es el JSON que verá la página (o `None`);
    /// `error`, el nombre del `DOMException` y su mensaje.
    pub fn push_reply(&self, id: u32, subscription: Option<&str>, error: Option<(&str, &str)>) {
        push::reply(&self.core, id, subscription, error);
    }

    /// Entrega un push (ya descifrado) al trabajador de servicio del alcance `scope`. `done`
    /// recibe los avisos que pidió la página, o el motivo si no se pudo. Una entrega a la vez.
    pub fn deliver_push(
        &self,
        scope: &str,
        data: &str,
        done: impl FnOnce(std::result::Result<Vec<PushNotice>, String>) + 'static,
    ) {
        push::deliver(&self.core, &self.shared, scope, data, done);
    }

    /// Corta la entrega de push en curso, si hay (se pasó el plazo).
    pub fn cancel_push(&self) {
        push::cancel(&self.shared);
    }

    /// Apaga las passkeys. Las páginas siguen con lo que tenga Windows.
    pub fn disable_passkeys(&self) {
        passkeys::disable(&self.core, &self.shared);
    }

    /// El pedido sigue sin la bóveda (Windows u otra llave).
    pub fn passkey_pass(&self, id: u32) {
        passkeys::answer(&self.core, &self.shared, id, true);
    }

    /// La persona no quiso.
    pub fn passkey_deny(&self, id: u32) {
        passkeys::answer(&self.core, &self.shared, id, false);
    }

    /// Entra con `key`, que la persona eligió en la interfaz nativa.
    pub fn passkey_use(&self, id: u32, key: PasskeyKey) {
        passkeys::arm_use(&self.core, &self.shared, id, key);
    }

    /// Crea una passkey de `rp_id`. `known`: identificadores (base64) de las que ya hay de ese
    /// sitio, para que el motor reconozca las que la página excluye.
    pub fn passkey_create(&self, id: u32, rp_id: &str, known: Vec<String>) {
        passkeys::arm_create(&self.core, &self.shared, id, rp_id, known);
    }

    /// La passkey creada quedó guardada (o no): solo entonces la recibe el sitio.
    pub fn passkey_saved(&self, id: u32, ok: bool) {
        passkeys::saved(&self.core, &self.shared, id, ok);
    }

    /// Quita lo que esté armado (la bóveda se bloqueó).
    pub fn passkey_disarm(&self) {
        passkeys::disarm(&self.core, &self.shared);
    }

    /// Quita lo que esté armado si la página todavía no lo usó (se tardó, o dejó de verse).
    pub fn passkey_disarm_unused(&self) {
        passkeys::disarm_unused(&self.core, &self.shared);
    }

    // ---- Interfaz propia (Etapa 10) ------------------------------------------------------

    /// Reemplaza el manejador de la interfaz propia (menú, búsqueda, descargas, avisos, estado
    /// y zoom). Mismo trato que [`WebView::set_event_handler`]: sin manejador los eventos se
    /// descartan (y las peticiones con responder toman su respuesta por omisión: menú del
    /// motor, descarga en la ruta propuesta, diálogos cancelados).
    pub fn set_ui_handler(&self, handler: impl FnMut(UiEvent) + 'static) {
        self.shared.ui.set(Some(Box::new(handler)));
    }

    /// Opciones vigentes de la interfaz propia.
    pub fn ui_options(&self) -> UiOptions {
        self.shared.ui_options.get()
    }

    /// Elige qué partes de la interfaz del motor se reemplazan en esta vista (ver
    /// [`UiOptions`]; por omisión ninguna). Se puede llamar más de una vez. Aplica los ajustes
    /// del motor: diálogos de página, barra de estado y control de zoom.
    pub fn set_ui_options(&self, options: UiOptions) -> Result<()> {
        // SAFETY: interfaz COM válida usada en su hilo.
        let settings = unsafe { self.core.Settings() }?;
        // SAFETY: interfaz COM válida usada en su hilo; solo booleanos.
        unsafe {
            settings.SetAreDefaultScriptDialogsEnabled(!options.dialogs)?;
            settings.SetIsStatusBarEnabled(!options.status_bar)?;
            settings.SetIsZoomControlEnabled(!options.zoom_control)?;
        }
        self.shared.ui_options.set(options);
        // El texto de la barra de estado solo se escucha mientras la barra es propia.
        if options.status_bar && self.shared.status_token.get().is_none() {
            let core12 = self.core.cast::<ICoreWebView2_12>()?;
            let s = self.shared.clone();
            let handler = StatusBarTextChangedEventHandler::create(Box::new(move |sender, _| {
                if s.ui_options.get().status_bar
                    && let Some(core) = sender
                {
                    // SAFETY: `sender` es la interfaz que dispara el evento, en su hilo.
                    let text = core.cast::<ICoreWebView2_12>().and_then(|core| {
                        // SAFETY: igual que arriba.
                        read_string(|out| unsafe { core.StatusBarText(out) })
                    });
                    if let Ok(text) = text {
                        let _ = s.ui.with(|h| h(UiEvent::StatusText(text)));
                    }
                }
                Ok(())
            }));
            let mut token = 0i64;
            // SAFETY: interfaz COM y manejador válidos; el token se guarda para quitarlo.
            unsafe { core12.add_StatusBarTextChanged(&handler, &mut token) }?;
            self.shared.status_token.set(Some(token));
        }
        Ok(())
    }

    /// Cierra el globo de descargas del motor si está abierto (respaldo: con
    /// [`UiOptions::downloads`] no debería abrirse nunca).
    pub fn close_engine_download_dialog(&self) -> Result<()> {
        let core9 = self.core.cast::<ICoreWebView2_9>()?;
        // SAFETY: interfaz COM válida usada en su hilo.
        unsafe { core9.CloseDefaultDownloadDialog() }?;
        Ok(())
    }

    /// ¿Está abierto el globo de descargas del motor?
    pub fn engine_download_dialog_open(&self) -> Result<bool> {
        let core9 = self.core.cast::<ICoreWebView2_9>()?;
        let mut open = BOOL::default();
        // SAFETY: interfaz COM válida usada en su hilo; puntero a un local vivo.
        unsafe { core9.IsDefaultDownloadDialogOpen(&mut open) }?;
        Ok(open.as_bool())
    }

    // Menú contextual: se responde con el `ContextMenuRequest` del evento (no hay método aquí).

    // ---- Buscar en la página ----

    /// Empieza (o reemplaza) la búsqueda en la página. Texto vacío termina la búsqueda. La
    /// ventana de búsqueda del motor nunca se muestra; la cantidad de coincidencias y la activa
    /// llegan como [`UiEvent::FindMatchCount`] y [`UiEvent::FindActiveIndex`]. Resalta todas las
    /// coincidencias y salta a la primera.
    pub fn find_start(&self, text: &str, match_case: bool, whole_word: bool) -> Result<()> {
        find::start(
            &self.core,
            &self.environment,
            &self.shared,
            text,
            match_case,
            whole_word,
        )
    }

    /// Salta a la siguiente coincidencia.
    pub fn find_next(&self) -> Result<()> {
        find::next(&self.core, &self.shared)
    }

    /// Salta a la coincidencia anterior.
    pub fn find_previous(&self) -> Result<()> {
        find::previous(&self.core, &self.shared)
    }

    /// Termina la búsqueda y quita el resaltado.
    pub fn find_stop(&self) -> Result<()> {
        find::stop(&self.shared)
    }

    // ---- Imprimir ----

    /// Manda la página a la impresora que dicen los ajustes (la predeterminada si no hay
    /// nombre). Asíncrono: `done` corre en el hilo de interfaz con el resultado. Los ajustes
    /// se validan antes ([`PrintSettings::validate`]).
    pub fn print_to_printer(
        &self,
        settings: &PrintSettings,
        done: impl FnOnce(Result<PrintOutcome>) + 'static,
    ) -> Result<()> {
        print::print_to_printer(&self.core, &self.environment, settings, done)
    }

    /// Guarda la página como PDF en `path` (absoluta, sin `..`, termina en `.pdf`). Asíncrono:
    /// `done` corre en el hilo de interfaz. La impresora y las copias de los ajustes no se usan.
    pub fn print_to_pdf(
        &self,
        path: &Path,
        settings: &PrintSettings,
        done: impl FnOnce(Result<()>) + 'static,
    ) -> Result<()> {
        print::print_to_pdf(&self.core, &self.environment, path, settings, done)
    }

    /// Muestra el diálogo de impresión de Windows (no el de Edge). Respaldo de la pantalla
    /// propia.
    pub fn show_system_print_dialog(&self) -> Result<()> {
        print::show_system_dialog(&self.core)
    }

    // ---- Descargas propias ----

    /// Cancela una descarga en curso (el `id` de [`DownloadInfo::id`]).
    pub fn download_cancel(&self, id: u64) -> Result<()> {
        downloads::act(&self.shared, id, downloads::Action::Cancel)
    }

    /// Pausa una descarga en curso; llega un avance con `Interrupted(Paused)`.
    pub fn download_pause(&self, id: u64) -> Result<()> {
        downloads::act(&self.shared, id, downloads::Action::Pause)
    }

    /// Reanuda una descarga pausada o interrumpida que el motor pueda reanudar.
    pub fn download_resume(&self, id: u64) -> Result<()> {
        downloads::act(&self.shared, id, downloads::Action::Resume)
    }

    // ---- Zoom ----

    /// Factor de zoom actual (1.0 = 100 %).
    pub fn zoom(&self) -> Result<f64> {
        let mut factor = 1.0f64;
        // SAFETY: interfaz COM válida usada en su hilo; puntero a un local vivo.
        unsafe { self.controller.ZoomFactor(&mut factor) }?;
        Ok(factor)
    }

    /// Fija el zoom, llevado al rango [`ZOOM_MIN`]..=[`ZOOM_MAX`] (un valor que no es número
    /// vuelve a 1.0). Devuelve el factor aplicado y avisa [`UiEvent::ZoomChanged`] si cambió.
    /// Medido en el laboratorio: el motor NO avisa los cambios hechos con `SetZoomFactor`, solo
    /// los de la persona (Ctrl+rueda, Ctrl+más), por eso este método avisa el suyo. Si se llama
    /// dentro del propio manejador de la interfaz, el aviso se descarta (la aplicación ya conoce
    /// el valor que devuelve).
    pub fn set_zoom(&self, factor: f64) -> Result<f64> {
        let factor = clamp_zoom(factor);
        // SAFETY: interfaz COM válida usada en su hilo; valor simple.
        unsafe { self.controller.SetZoomFactor(factor) }?;
        self.shared.emit_zoom(factor);
        Ok(factor)
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        // SAFETY: interfaz COM válida usada en su hilo. Cerrar una vista ya cerrada
        // devuelve error, que aquí no se puede atender.
        let _ = unsafe { self.controller.Close() };
        // Rompe el ciclo vista -> cierres -> vista. Si el Drop ocurre dentro de un
        // manejador, el reemplazo queda pendiente y se aplica al terminar, sin pánico.
        self.shared.events.set(None);
        self.shared.ui.set(None);
        self.shared.downloads.clear();
        self.shared.find.clear();
        self.shared.keys.set(None);
        self.shared.filter.set(None);
        self.shared.guard.set(None);
        self.shared.watch.clear();
        self.shared.passkeys.clear();
        self.shared.push.clear();
    }
}

/// Convierte `0xRRGGBB` en el color opaco que espera WebView2.
fn background_color(rgb: u32) -> COREWEBVIEW2_COLOR {
    COREWEBVIEW2_COLOR {
        A: 0xFF,
        R: ((rgb >> 16) & 0xFF) as u8,
        G: ((rgb >> 8) & 0xFF) as u8,
        B: (rgb & 0xFF) as u8,
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::*;

    #[test]
    fn background_color_splits_channels_and_is_opaque() {
        let c = background_color(0x16365F);
        assert_eq!((c.A, c.R, c.G, c.B), (0xFF, 0x16, 0x36, 0x5F));
        let c = background_color(0xF3F8FC);
        assert_eq!((c.R, c.G, c.B), (0xF3, 0xF8, 0xFC));
        // Los bits altos sobrantes no alteran el color.
        assert_eq!(background_color(0xAB232528).R, 0x23);
    }

    #[test]
    fn slow_window_warns_once_per_ten_seconds() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut w = SlowWindow::default();
        // Ventana 1: 3 peticiones de 100 ms (300 ms > 250 ms); aún no se evalúa.
        assert_eq!(w.observe(t0, 100_000), None);
        assert_eq!(w.observe(t0 + ms(100), 100_000), None);
        assert_eq!(w.observe(t0 + ms(200), 100_000), None);
        // Pasado 1 s se evalúa y se avisa.
        let r = w.observe(t0 + ms(1100), 10).expect("aviso");
        assert_eq!(
            r,
            SlowReport {
                requests: 3,
                total_ms: 300,
                max_ms: 100
            }
        );
        // Ventana 2 también lenta pero dentro de los 10 s: sin aviso.
        assert_eq!(w.observe(t0 + ms(1200), 60_000), None);
        assert_eq!(w.observe(t0 + ms(2300), 10), None);
        // Pasados 10 s del primer aviso vuelve a avisar (una petición de 60 ms).
        assert_eq!(w.observe(t0 + ms(12_000), 60_000), None);
        let r = w.observe(t0 + ms(13_100), 10).expect("segundo aviso");
        assert_eq!(r.max_ms, 60);
    }

    #[test]
    fn slow_window_quiet_when_fast() {
        let t0 = Instant::now();
        let mut w = SlowWindow::default();
        for i in 0..50u32 {
            assert_eq!(
                w.observe(t0 + Duration::from_millis(u64::from(i) * 10), 1_000),
                None
            );
        }
        assert_eq!(w.observe(t0 + Duration::from_millis(2000), 1_000), None);
    }

    #[test]
    fn slot_without_handler_returns_none() {
        let slot: Slot<Box<dyn FnMut() -> u8>> = Slot::new();
        assert!(slot.with(|f| f()).is_none());
    }

    #[test]
    fn slot_runs_handler() {
        let slot: Slot<Box<dyn FnMut() -> u8>> = Slot::new();
        slot.set(Some(Box::new(|| 7)));
        assert_eq!(slot.with(|f| f()), Some(7));
    }

    #[test]
    fn slot_reentrant_call_is_discarded() {
        let slot: Rc<Slot<Box<dyn FnMut() -> u8>>> = Rc::new(Slot::new());
        let inner_result = Rc::new(Cell::new(Some(0u8)));
        let (s, out) = (slot.clone(), inner_result.clone());
        slot.set(Some(Box::new(move || {
            out.set(s.with(|f| f()));
            1
        })));
        assert_eq!(slot.with(|f| f()), Some(1));
        assert_eq!(inner_result.get(), None);
    }

    #[test]
    fn slot_replace_and_clear_inside_handler_apply_after() {
        let slot: Rc<Slot<Box<dyn FnMut() -> u8>>> = Rc::new(Slot::new());
        let s = slot.clone();
        slot.set(Some(Box::new(move || {
            s.set(Some(Box::new(|| 2)));
            1
        })));
        assert_eq!(slot.with(|f| f()), Some(1));
        assert_eq!(slot.with(|f| f()), Some(2));

        let s = slot.clone();
        slot.set(Some(Box::new(move || {
            s.set(None);
            3
        })));
        assert_eq!(slot.with(|f| f()), Some(3));
        assert_eq!(slot.with(|f| f()), None);
    }

    #[test]
    fn resource_kind_maps_contexts() {
        let cases = [
            (
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
                ResourceKind::Document,
            ),
            (
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
                ResourceKind::Stylesheet,
            ),
            (COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, ResourceKind::Image),
            (COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA, ResourceKind::Media),
            (COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT, ResourceKind::Font),
            (
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
                ResourceKind::Script,
            ),
            (
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
                ResourceKind::XmlHttpRequest,
            ),
            (COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH, ResourceKind::Fetch),
            (
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET,
                ResourceKind::WebSocket,
            ),
            (COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING, ResourceKind::Ping),
        ];
        for (context, expected) in cases {
            assert_eq!(resource_kind(context.0), expected);
        }
        assert_eq!(
            resource_kind(COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL.0),
            ResourceKind::Other
        );
        assert_eq!(resource_kind(-12345), ResourceKind::Other);
    }

    /// Lector falso que entrega `data` en trozos de `chunk` bytes.
    fn chunked(data: Vec<u8>, chunk: usize) -> impl FnMut(&mut [u8]) -> Option<usize> {
        let mut pos = 0;
        move |buffer: &mut [u8]| {
            let n = chunk.min(buffer.len()).min(data.len() - pos);
            buffer[..n].copy_from_slice(&data[pos..pos + n]);
            pos += n;
            Some(n)
        }
    }

    #[test]
    fn read_limited_reads_everything_under_limit() {
        let data: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        assert_eq!(
            read_limited(chunked(data.clone(), 5000), 1 << 20),
            Some(data)
        );
        assert_eq!(read_limited(chunked(Vec::new(), 10), 100), Some(Vec::new()));
    }

    #[test]
    fn read_limited_rejects_over_limit_and_errors() {
        assert_eq!(read_limited(chunked(vec![1; 101], 50), 100), None);
        assert_eq!(
            read_limited(chunked(vec![1; 100], 50), 100),
            Some(vec![1; 100])
        );
        assert_eq!(read_limited(|_| None, 100), None);
    }

    const ORIGIN: &str = "https://interno.tecnonav.example";

    #[test]
    fn origin_accepts_exact_and_paths() {
        for ok in [
            "https://interno.tecnonav.example",
            "https://interno.tecnonav.example/",
            "https://interno.tecnonav.example/prueba.html",
            "HTTPS://Interno.TecnoNav.Example/a?b=1",
        ] {
            assert!(origin_matches(ok, ORIGIN), "{ok}");
            assert!(
                origin_matches(ok, "https://interno.tecnonav.example/"),
                "{ok}"
            );
        }
    }

    #[test]
    fn origin_rejects_lookalikes() {
        for bad in [
            "http://interno.tecnonav.example/",
            "https://interno.tecnonav.example:8443/",
            "https://interno.tecnonav.example.evil.com/",
            "https://interno.tecnonav.example@evil.com/",
            "https://xinterno.tecnonav.example/",
            "https://interno.tecnonav.example?x=1",
            "about:blank",
            "data:text/html,hola",
            "",
            "https://interno.tecnonav.exampl",
            "https://interno.tecnonav.exampleé",
        ] {
            assert!(!origin_matches(bad, ORIGIN), "{bad}");
        }
        assert!(!origin_matches(ORIGIN, ""));
        assert!(!origin_matches("", ""));
        assert!(!origin_matches("https://interno.tecnonav.example/", "/"));
    }

    #[test]
    fn message_needs_origin_and_size() {
        let src = "https://interno.tecnonav.example/x.html";
        assert!(accept_message(src, Some(ORIGIN), MESSAGE_LIMIT));
        assert!(!accept_message(src, Some(ORIGIN), MESSAGE_LIMIT + 1));
        assert!(!accept_message(src, None, 1));
        assert!(!accept_message("data:,x", Some(ORIGIN), 1));
    }

    #[test]
    fn bridge_rejects_external_origins() {
        let o = Some(ORIGIN);
        assert!(accept_message("https://interno.tecnonav.example/", o, 1));
        for bad in [
            "https://otro.example/",
            "http://interno.tecnonav.example/",
            "https://interno.tecnonav.example.evil.com/",
            "data:text/html,hola",
            "about:blank",
        ] {
            assert!(!accept_message(bad, o, 1), "{bad}");
        }
        // Sin origen configurado nada pasa, ni siquiera el interno.
        assert!(!accept_message(
            "https://interno.tecnonav.example/",
            None,
            1
        ));
    }

    #[test]
    fn failure_kind_maps_known_kinds() {
        assert_eq!(
            failure_kind(COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED.0),
            ProcessFailure::RenderExited
        );
        assert_eq!(
            failure_kind(COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE.0),
            ProcessFailure::RenderUnresponsive
        );
        assert_eq!(
            failure_kind(COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED.0),
            ProcessFailure::BrowserExited
        );
        assert_eq!(failure_kind(-1), ProcessFailure::Other);
    }

    #[test]
    fn forbidden_engine_arguments_are_rejected() {
        for bad in [
            "--disable-web-security",
            "--disable-site-isolation-trials",
            "--no-sandbox",
            "--single-process",
            "--renderer-process-limit=2",
            "--process-per-site",
            "--disable-gpu",
            "--disable-background-timer-throttling",
            "--disable-component-update",
            "--disable-features=X --No-Sandbox",
            "-disable-gpu",
            "/single-process",
            "--enable-features=A  --disable-web-security=1",
        ] {
            assert!(
                matches!(
                    validate_browser_arguments(bad),
                    Err(Error::ForbiddenArgument(_))
                ),
                "{bad}"
            );
        }
        for ok in [
            "",
            "--disable-features=SpareRendererForSitePerProcess",
            "--enable-features=msWebView2TreatAppSuspendAsDeviceSuspend",
        ] {
            assert!(validate_browser_arguments(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn profile_names() {
        for ok in ["contexto-2", "contexto-20", "a", "A_b-9", &"x".repeat(64)] {
            assert!(is_valid_profile_name(ok), "{ok}");
        }
        for bad in [
            "",
            "con espacio",
            "punto.",
            "ñ",
            "a/b",
            "..",
            &"x".repeat(65),
        ] {
            assert!(!is_valid_profile_name(bad), "{bad}");
        }
    }

    #[test]
    fn empty_arguments_pass_no_options() {
        assert!(build_options("").is_none());
    }

    #[test]
    fn document_source_reads_once_and_follows_changes() {
        let doc = DocumentSource::default();
        let reads = Cell::new(0);
        let read = |value: &str| {
            reads.set(reads.get() + 1);
            Some(value.to_owned())
        };
        assert_eq!(
            doc.get_or_read(|| read("https://a.example/")),
            "https://a.example/"
        );
        assert_eq!(doc.get_or_read(|| read("otra")), "https://a.example/");
        assert_eq!(reads.get(), 1);
        doc.set("https://b.example/");
        assert_eq!(doc.get_or_read(|| read("otra")), "https://b.example/");
        assert_eq!(reads.get(), 1);
    }

    #[test]
    fn document_source_failed_read_is_empty_and_retried() {
        let doc = DocumentSource::default();
        assert_eq!(doc.get_or_read(|| None), "");
        assert_eq!(doc.get_or_read(|| Some("x".to_owned())), "x");
    }

    #[test]
    fn favicon_is_forwarded_only_when_it_changes() {
        let last = RefCell::new(None);
        assert!(favicon_changed(&last, &[1, 2, 3]));
        assert!(!favicon_changed(&last, &[1, 2, 3]));
        assert!(favicon_changed(&last, &[1, 2, 4]));
        assert!(favicon_changed(&last, &[]));
        assert!(!favicon_changed(&last, &[]));
        assert!(favicon_changed(&last, &[1, 2, 4]));
        // La primera vez, incluso vacío, se entrega.
        assert!(favicon_changed(&RefCell::new(None), &[]));
    }

    #[test]
    fn perf_stats_count_and_summarize_without_addresses() {
        let mut stats = PerfStats::default();
        stats.record(ResourceKind::Script, true, 40);
        stats.record(ResourceKind::Script, false, 10);
        stats.record(ResourceKind::Image, false, 5);
        assert_eq!(stats.seen, 3);
        assert_eq!(stats.blocked, 1);
        assert_eq!(stats.total_us, 55);
        assert_eq!(stats.max_us, 40);
        let line = stats.summary();
        assert!(
            line.contains("peticiones=3 bloqueadas=1 us_total=55 us_max=40"),
            "{line}"
        );
        assert!(line.contains("guion=2/50us"), "{line}");
        assert!(line.contains("imagen=1/5us"), "{line}");
        assert!(!line.contains("fuente"), "{line}");
        let taken = std::mem::take(&mut stats);
        assert_eq!(taken.seen, 3);
        assert_eq!(stats, PerfStats::default());
    }

    #[test]
    fn resource_kind_index_matches_all() {
        for (i, kind) in ResourceKind::ALL.iter().enumerate() {
            assert_eq!(kind.index(), i);
        }
    }
}

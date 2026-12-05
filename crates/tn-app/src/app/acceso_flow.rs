//! Acceso en las páginas (Etapa G12): ofrecer guardar al iniciar sesión, sugerir cuentas al hacer
//! clic en un campo, recordar con qué proveedor se entra y desbloquear la bóveda en un diálogo
//! nativo.
//!
//! Reglas (`docs/contrasenas.md`, sección 3.5 y Etapa G12):
//!
//! - El vigilante se pone solo en la página de la pestaña activa y solo si la búsqueda encontró un
//!   campo de acceso; al salir de la vista se quita. La búsqueda corre al terminar de cargar, como
//!   mucho dos veces más por tiempo (páginas que arman su formulario después) y en cambios de
//!   dirección o de título sin carga, con tope; un cambio de dirección es otra pantalla de la
//!   misma aplicación y vuelve a tener sus dos búsquedas por tiempo. Nada de sondeos.
//! - Lo capturado vive aquí y solo aquí, en `Zeroizing`, hasta que la persona responde; se borra a
//!   los dos minutos, con «Ahora no», al cerrar la pestaña o al bloquearse la bóveda.
//! - Nada se guarda ni se rellena sin un clic en la interfaz nativa. El origen sale del motor.
//! - Los sitios en «nunca» con la bóveda bloqueada se recuerdan solo en memoria.
//! - Los registros solo llevan el hecho.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use tn_shell::{PageAnswer, PageDialog, PageField, Rect, SaveChoice, SavePrompt};
use tn_tabs::TabId;
use tn_vault::{
    Proveedor, detectar_autorizacion, es_sitio_del_proveedor, origen_normalizado,
    origen_sin_cifrar, proveedor_de_autorizacion,
};
use tn_webview::{CapturedLogin, LoginFieldKind, LoginForm, LoginWatchEvent};
use zeroize::Zeroizing;

use super::gesto_flow::{GestureEvent, notify};
use super::interfaz_flow::plain_text;
use super::ventanas_flow::WinId;
use super::{App, AppEvent, Slot};
use crate::{
    shield, store_worker,
    vault_gesture::{
        self, Door, FieldAction, GestureWork, LoginChoice, PasskeyChoice, UnlockKey, UnlockRefusal,
        Verdict, title_of_origin,
    },
};

/// Cuánto vive lo capturado sin respuesta de la persona.
const PENDING_TTL: Duration = Duration::from_secs(120);
/// Cuánto se recuerda el usuario del primer paso de un acceso en dos pasos.
const IDENTIFIER_TTL: Duration = Duration::from_secs(300);
/// Cuánto puede tardar un inicio de sesión con proveedor.
const AUTH_TTL: Duration = Duration::from_secs(600);
/// Búsquedas extra por tiempo, si al terminar de cargar no había campo de acceso.
const RESCAN_AFTER: [Duration; 2] = [Duration::from_millis(1500), Duration::from_secs(5)];
/// Búsquedas extra por cambio de título sin carga, por página.
const MAX_EXTRA_SCANS: u8 = 4;
/// Cambios de dirección sin carga que se atienden, por página.
const MAX_ADDRESS_SCANS: u8 = 60;
/// Dos cambios de dirección más seguidos que esto no buscan dos veces: el segundo espera al plazo.
const ADDRESS_SCAN_GAP: Duration = Duration::from_secs(1);
/// Inicios con proveedor recordados a la vez.
const MAX_AUTH: usize = 8;
/// Caracteres del usuario que muestra el aviso.
const USER_CHARS: usize = 48;
const TOO_LATE_TEXT: &str = "Pasó demasiado tiempo. Inicie sesión de nuevo para guardar la cuenta.";

/// Búsqueda de campos de una página cargada.
struct ScanPlan {
    epoch: u32,
    /// Ya se encontró un campo de acceso.
    found: bool,
    /// Búsquedas por tiempo ya programadas.
    timed: usize,
    /// Búsquedas por cambio de título ya hechas.
    extra: u8,
    /// Cambios de dirección ya atendidos.
    moves: u8,
    /// Último cambio de dirección atendido.
    moved: Option<Instant>,
    /// Cuándo toca la próxima por tiempo.
    due: Option<Instant>,
}

/// Qué hacer ante un cambio de dirección sin carga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddressScan {
    Nothing,
    Now,
    /// Quedó programada.
    Later,
}

impl ScanPlan {
    fn new(epoch: u32) -> Self {
        Self {
            epoch,
            found: false,
            timed: 0,
            extra: 0,
            moves: 0,
            moved: None,
            due: None,
        }
    }

    /// Otra pantalla de la misma aplicación: si no hay campo de acceso todavía, se busca ahora y
    /// sus búsquedas por tiempo empiezan otra vez.
    fn address_changed(&mut self, now: Instant) -> AddressScan {
        if self.found || self.moves >= MAX_ADDRESS_SCANS {
            return AddressScan::Nothing;
        }
        self.moves += 1;
        let close = self
            .moved
            .is_some_and(|at| now.saturating_duration_since(at) < ADDRESS_SCAN_GAP);
        self.moved = Some(now);
        if close {
            self.timed = 1;
            self.due = Some(now + RESCAN_AFTER[0]);
            AddressScan::Later
        } else {
            self.timed = 0;
            self.due = None;
            AddressScan::Now
        }
    }
}

/// Campo de la página donde la persona hizo clic y lo que ofrece su panel.
struct FieldAsk {
    tab: TabId,
    win: WinId,
    origin: String,
    kind: LoginFieldKind,
    rect: Rect,
    actions: Vec<Option<FieldAction>>,
    /// La persona acaba de desbloquear desde este campo: si no hay cuentas, sale el menú de la
    /// llave (que lo dice) en vez de nada.
    unlocked: bool,
}

/// Usuario del primer paso de un acceso en dos pasos.
struct Identifier {
    origin: String,
    user: Zeroizing<String>,
    at: Instant,
}

/// Qué se ofrece guardar.
enum Offer {
    Password {
        user: Zeroizing<String>,
        password: Zeroizing<String>,
        /// La credencial que cambia de contraseña.
        update: Option<u64>,
    },
    Provider(Proveedor),
}

/// Lo capturado mientras la persona decide.
struct PendingLogin {
    tab: TabId,
    /// Carga de la página donde se envió el formulario.
    epoch: u32,
    /// Número de esta captura: un veredicto de otra se descarta.
    ticket: u32,
    origin: String,
    offer: Offer,
    at: Instant,
    /// El aviso, cuando ya hay veredicto.
    prompt: Option<SavePrompt>,
    /// Ventana donde está a la vista.
    shown_in: Option<WinId>,
    /// La persona ya aceptó (y se está desbloqueando la bóveda).
    accepted: bool,
}

/// Qué sigue después de desbloquear.
enum UnlockThen {
    /// Mostrar el menú de la llave del sitio.
    KeyMenu { tab: TabId, origin: String },
    /// Mostrar las cuentas junto al campo donde se pidió, si sigue en la misma carga.
    Field { ask: Box<FieldAsk>, epoch: u32 },
    /// Guardar lo capturado.
    Save(Box<PendingLogin>),
    /// Leer los campos de la página y guardarlos («Guardar esta contraseña…»).
    Capture { tab: TabId },
    /// Seguir con el pedido de passkey de la página.
    Passkey { tab: TabId, ticket: u32 },
}

impl UnlockThen {
    fn tab(&self) -> TabId {
        match self {
            Self::KeyMenu { tab, .. } | Self::Capture { tab } | Self::Passkey { tab, .. } => *tab,
            Self::Field { ask, .. } => ask.tab,
            Self::Save(pending) => pending.tab,
        }
    }

    /// Cuánto puede quedarse abierto el diálogo: lo que le quede a lo capturado.
    fn time_left(&self, now: Instant) -> Duration {
        match self {
            Self::Save(pending) => left(PENDING_TTL, pending.at, now),
            _ => PENDING_TTL,
        }
    }
}

/// Un inicio con proveedor en curso.
struct RecentAuth {
    tab: TabId,
    /// La pestaña del sitio, si la autorización va en otra (ventana emergente).
    opener: Option<TabId>,
    provider: Proveedor,
    /// Orígenes a los que tiene sentido volver.
    origins: Vec<String>,
    at: Instant,
    /// Ya se ofreció en la ventana emergente (puede quedar otra vez al cerrarse ella sola).
    offered: bool,
}

/// Estado del acceso en las páginas (uno para todas las ventanas del perfil).
#[derive(Default)]
pub(super) struct AccessState {
    watching: HashSet<TabId>,
    scans: HashMap<TabId, ScanPlan>,
    loading: HashSet<TabId>,
    /// Pestaña a la vista de cada ventana, y la anterior.
    shown_active: HashMap<WinId, TabId>,
    prev_active: HashMap<WinId, TabId>,
    field: Option<FieldAsk>,
    identifiers: HashMap<TabId, Identifier>,
    pending: Option<PendingLogin>,
    next_ticket: u32,
    /// Sitios en «nunca» marcados con la bóveda bloqueada. Solo en memoria.
    never_session: HashSet<String>,
    unlock: Option<UnlockThen>,
    auth: Vec<RecentAuth>,
    /// Último origen visto en cada pestaña.
    committed: HashMap<TabId, String>,
}

// ---- Lógica pura ----------------------------------------------------------------------------

/// ¿El formulario amerita el vigilante? Solo con un campo de acceso y en un sitio seguro.
fn worth_watching(form: &LoginForm) -> bool {
    form.secure
        && (form.has_password_field || form.has_identifier_field || form.has_one_time_code_field)
}

/// ¿La página que cargó después del envío dice que el inicio de sesión falló? Sí, si es el mismo
/// sitio y vuelve a pedir una sola contraseña. Con dos o más es un cambio de contraseña o un
/// registro: no se concluye nada.
fn login_failed(
    pending_origin: &str,
    pending_epoch: u32,
    page_origin: &str,
    epoch: u32,
    password_fields: u32,
) -> bool {
    epoch > pending_epoch && password_fields == 1 && page_origin == pending_origin
}

/// Usuario que le corresponde al envío: el de la página o, si viene vacío, el del primer paso del
/// mismo sitio y reciente.
fn login_user(
    typed: Zeroizing<String>,
    first_step: Option<(&str, &str, Duration)>,
    origin: &str,
) -> Zeroizing<String> {
    match first_step {
        Some((step_origin, user, age))
            if typed.is_empty() && step_origin == origin && age <= IDENTIFIER_TTL =>
        {
            Zeroizing::new(user.to_owned())
        }
        _ => typed,
    }
}

/// Texto del aviso. Nunca lleva la contraseña.
fn prompt_for(origin: &str, offer: &Offer, locked: bool) -> SavePrompt {
    let mut lines = Vec::new();
    let (title, primary) = match offer {
        Offer::Password { user, update, .. } => {
            // Lo escribió la página: texto plano y recortado (G12-06).
            let user = plain_text(user, USER_CHARS);
            lines.push(if user.is_empty() {
                "Sin usuario".to_owned()
            } else {
                user
            });
            if update.is_some() {
                ("¿Actualizar la contraseña guardada?", "Actualizar")
            } else {
                ("¿Guardar la contraseña en la bóveda?", "Guardar")
            }
        }
        Offer::Provider(provider) => {
            lines.push(format!("Usted entra con {}", provider.nombre()));
            ("¿Recordar cómo entra en este sitio?", "Recordar")
        }
    };
    if locked {
        lines.push("Se pedirá su clave maestra".to_owned());
    }
    if origen_sin_cifrar(origin) {
        lines.push("Red local: este sitio viaja sin cifrar".to_owned());
    }
    SavePrompt {
        title: title.to_owned(),
        host: title_of_origin(origin),
        lines,
        primary: primary.to_owned(),
    }
}

/// Por qué se vuelve a pedir la clave o el PIN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    First,
    WrongKey,
    /// El PIN no era ese: intentos que quedan.
    WrongPin(u32),
    /// Se acabaron los intentos del PIN.
    PinGone,
}

/// El diálogo nativo de desbloqueo: con el PIN si se puede usar ahora, o con la clave maestra.
/// `time`: a ese plazo se cancela solo.
fn unlock_dialog(pin: bool, ask: Ask, time: Duration) -> PageDialog {
    let message = match ask {
        Ask::WrongKey => "La clave maestra no es correcta. Intente de nuevo.".to_owned(),
        Ask::WrongPin(1) => "El PIN no es correcto. Queda 1 intento.".to_owned(),
        Ask::WrongPin(left) => format!("El PIN no es correcto. Quedan {left} intentos."),
        Ask::PinGone => "El PIN ya no sirve por ahora. Escriba su clave maestra.".to_owned(),
        Ask::First if pin => "Escriba su PIN.".to_owned(),
        Ask::First => "Escriba su clave maestra. Solo se usa en este equipo. Si la olvidó, use su hoja de recuperación.".to_owned(),
    };
    PageDialog {
        title: "Abrir la bóveda".to_owned(),
        message,
        fields: vec![PageField {
            label: if pin { "PIN" } else { "Clave maestra" },
            value: String::new(),
            secret: true,
        }],
        confirm: "Abrir",
        cancel: Some("Cancelar"),
        extra: Some(if pin { "Usar la clave" } else { "Usar la hoja" }),
        own: true,
        timeout: Some(time),
    }
}

/// Lo que falta de un plazo que empezó en `at`.
fn left(ttl: Duration, at: Instant, now: Instant) -> Duration {
    ttl.saturating_sub(now.saturating_duration_since(at))
}

/// Sitio al que pertenece un origen: sus dos últimas etiquetas, o tres si la penúltima es corta
/// (`com.co`, `co.uk`). Sin lista de sufijos: se queda corto antes que juntar de más. Una
/// dirección numérica es su propio sitio.
fn site_of(origin: &str) -> &str {
    let host = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    let host = host.split(['/', ':']).next().unwrap_or(host);
    let numeric = host.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if numeric || host.starts_with('[') {
        return host;
    }
    let dots: Vec<usize> = host.rmatch_indices('.').map(|(i, _)| i).collect();
    let keep = match dots.as_slice() {
        [last, second, ..] if last - second - 1 <= 3 => 2,
        _ => 1,
    };
    dots.get(keep).map_or(host, |i| &host[i + 1..])
}

/// Orígenes a los que tiene sentido volver tras la autorización: el sitio desde el que se salió y
/// el de `redirect_uri`, sin los del propio proveedor. La página elige el `redirect_uri`: uno de
/// otro sitio no cuenta, ni cuenta nada si no se sabe de dónde se salió (G12-03).
fn auth_origins(
    provider: Proveedor,
    start: Option<String>,
    redirect: Option<String>,
) -> Vec<String> {
    let Some(start) = start else {
        return Vec::new();
    };
    let redirect = redirect.filter(|to| site_of(to) == site_of(&start));
    let mut origins: Vec<String> = Vec::new();
    for origin in [Some(start), redirect].into_iter().flatten() {
        if !es_sitio_del_proveedor(provider, &origin) && !origins.contains(&origin) {
            origins.push(origin);
        }
    }
    origins
}

/// Proveedor y sitio de `redirect_uri` si `url` es una página de autorización. Se llama en cada
/// navegación: descarta barato lo que no lo es.
pub(super) fn auth_start(url: &str) -> Option<(Proveedor, Option<String>)> {
    let provider = proveedor_de_autorizacion(url)?;
    let redirect = detectar_autorizacion(url).map(|found| found.origen_cliente);
    Some((provider, redirect))
}

fn min_wait(a: Option<Duration>, b: Option<Duration>) -> Option<Duration> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

// ---- Controlador ----------------------------------------------------------------------------

impl App {
    /// ¿Está `id` a la vista en alguna ventana sin minimizar?
    fn tab_in_view(&self, id: TabId) -> bool {
        (self.strip.active_id() == Some(id) && !self.window.is_minimized())
            || self
                .parked
                .iter()
                .any(|w| w.strip.active_id() == Some(id) && !w.window.is_minimized())
    }

    // ---- Búsqueda y vigilante ----------------------------------------------------------------

    /// La pestaña empezó a cargar otra página: lo que se sabía de la anterior ya no vale.
    pub(super) fn access_loading_started(&mut self, id: TabId) {
        self.access.loading.insert(id);
        self.access.scans.remove(&id);
        self.drop_field_of(id);
    }

    /// La pestaña terminó de cargar y la página es apta: se busca una vez.
    pub(super) fn access_loaded(&mut self, id: TabId, epoch: u32) {
        self.access.loading.remove(&id);
        self.access.scans.insert(id, ScanPlan::new(epoch));
        self.start_scan(id);
    }

    /// La pestaña terminó de cargar una página que no se vigila (interna, `http`, archivo).
    pub(super) fn access_not_apt(&mut self, id: TabId) {
        self.access.loading.remove(&id);
        self.access.scans.remove(&id);
        self.stop_watch(id);
    }

    /// Busca los campos de acceso de la página. El resultado llega como `Scanned`.
    fn start_scan(&mut self, id: TabId) {
        let Some(plan) = self.access.scans.get(&id) else {
            return;
        };
        let epoch = plan.epoch;
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return;
        };
        let mailbox = self.mailbox.clone();
        view.find_login_fields(move |result| {
            mailbox.post(AppEvent::Gesture(GestureEvent::Scanned {
                tab: id,
                epoch,
                form: result.ok(),
            }));
        });
    }

    /// Terminó una búsqueda de la carga vigente.
    pub(super) fn access_scanned(&mut self, id: TabId, epoch: u32, form: Option<&LoginForm>) {
        if let Some(form) = form {
            let failed = self.access.pending.as_ref().is_some_and(|p| {
                p.tab == id
                    && matches!(p.offer, Offer::Password { .. })
                    && login_failed(
                        &p.origin,
                        p.epoch,
                        &form.origin,
                        epoch,
                        form.password_field_count,
                    )
            });
            if failed {
                log::info!("boveda: el sitio volvió a pedir la contraseña, captura descartada");
                self.drop_pending_login();
            }
        }
        let found = form.is_some_and(worth_watching);
        let in_view = self.tab_in_view(id);
        let Some(plan) = self.access.scans.get_mut(&id) else {
            return;
        };
        if plan.epoch != epoch {
            return;
        }
        plan.found |= found;
        if found {
            plan.due = None;
            if in_view {
                self.start_watch(id);
            }
        } else if !plan.found {
            if plan.due.is_none()
                && in_view
                && let Some(after) = RESCAN_AFTER.get(plan.timed)
            {
                plan.timed += 1;
                plan.due = Some(Instant::now() + *after);
                self.memory_dirty = true;
            }
            self.stop_watch(id);
        }
    }

    /// Cambió el título sin una carga (aplicación de una sola página): si todavía no se encontró
    /// un campo de acceso, se busca otra vez, con tope.
    pub(super) fn access_title_changed(&mut self, id: TabId) {
        if !self.vault_on() || self.access.loading.contains(&id) || !self.tab_in_view(id) {
            return;
        }
        let Some(plan) = self.access.scans.get_mut(&id) else {
            return;
        };
        if plan.found || plan.extra >= MAX_EXTRA_SCANS {
            return;
        }
        plan.extra += 1;
        self.start_scan(id);
    }

    /// Cambió la dirección sin una carga: la aplicación pasó a otra de sus pantallas.
    fn access_address_changed(&mut self, id: TabId) {
        if self.access.loading.contains(&id) || !self.tab_in_view(id) {
            return;
        }
        let Some(plan) = self.access.scans.get_mut(&id) else {
            return;
        };
        match plan.address_changed(Instant::now()) {
            AddressScan::Nothing => {}
            AddressScan::Now => self.start_scan(id),
            AddressScan::Later => self.memory_dirty = true,
        }
    }

    fn start_watch(&mut self, id: TabId) {
        match self.vault.wants_watch() {
            Some(true) => {}
            Some(false) => {
                self.stop_watch(id);
                return;
            }
            None => {
                // Sin saber si hay bóveda no se pone nada en la página. La respuesta vuelve a
                // pasar por aquí (`on_vault_known`).
                let _ = self.vault.gesture(id.get(), GestureWork::State);
                return;
            }
        }
        let Some(epoch) = self.access.scans.get(&id).map(|plan| plan.epoch) else {
            return;
        };
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return;
        };
        let mailbox = self.mailbox.clone();
        let started = view.watch_logins(move |event| {
            mailbox.post(AppEvent::Gesture(GestureEvent::Watch {
                tab: id,
                epoch,
                event,
            }));
        });
        match started {
            Ok(()) => {
                self.access.watching.insert(id);
            }
            Err(_) => log::warn!("boveda: no se pudo poner el vigilante de acceso"),
        }
    }

    /// Ya se sabe si hay bóveda: la pestaña que preguntó, si sigue a la vista con su campo de
    /// acceso, se vigila.
    pub(super) fn on_vault_known(&mut self, id: TabId) {
        if self.vault.wants_watch() == Some(true)
            && self.tab_in_view(id)
            && !self.access.loading.contains(&id)
            && self.access.scans.get(&id).is_some_and(|plan| plan.found)
        {
            self.start_watch(id);
        }
    }

    fn stop_watch(&mut self, id: TabId) {
        if self.access.watching.remove(&id)
            && let Some(Slot::Ready(view)) = self.slots.get(&id)
        {
            view.stop_watching_logins();
        }
    }

    /// La bóveda ya no está, o se apagaron los dos avisos (quizá desde otra ventana): ninguna
    /// página queda vigilada (G12-05).
    pub(super) fn stop_watch_if_off(&mut self) {
        if self.access.watching.is_empty() || self.vault.wants_watch() != Some(false) {
            return;
        }
        let watched: Vec<TabId> = self.access.watching.iter().copied().collect();
        for id in watched {
            self.stop_watch(id);
        }
        self.drop_captured_logins();
    }

    /// Se llama para cada ventana después de los eventos: si cambió la pestaña a la vista, la que
    /// se fue deja de vigilarse y la que llega se vigila o se busca; y el aviso de guardar se
    /// muestra u oculta según la pestaña a la vista.
    pub(super) fn sync_access(&mut self) {
        if !self.vault_on() {
            return;
        }
        // Minimizada, la pestaña activa tampoco está a la vista.
        let active = self
            .strip
            .active_id()
            .filter(|_| !self.window.is_minimized());
        let before = self.access.shown_active.get(&self.win_id).copied();
        if active != before {
            match active {
                Some(id) => self.access.shown_active.insert(self.win_id, id),
                None => self.access.shown_active.remove(&self.win_id),
            };
            if let Some(old) = before {
                self.access.prev_active.insert(self.win_id, old);
                if !self.tab_in_view(old) {
                    self.stop_watch(old);
                }
                self.drop_field_of(old);
            }
            if let Some(id) = active
                && !self.access.loading.contains(&id)
            {
                let mut rescan = false;
                let found = self.access.scans.get_mut(&id).map(|plan| {
                    if !plan.found
                        && plan.due.is_none()
                        && let Some(after) = RESCAN_AFTER.get(plan.timed)
                    {
                        plan.timed += 1;
                        plan.due = Some(Instant::now() + *after);
                        rescan = true;
                    }
                    plan.found
                });
                self.memory_dirty |= rescan;
                if found == Some(true) {
                    self.start_watch(id);
                }
            }
        }
        self.sync_save_prompt();
    }

    /// Vencimientos: captura sin respuesta y búsquedas pendientes. Devuelve cuánto falta para el
    /// próximo (lo cubre el mismo temporizador de un disparo de la política de memoria).
    pub(super) fn access_timers(&mut self, now: Instant) -> Option<Duration> {
        let mut wait = None;
        if let Some(pending) = &self.access.pending {
            let left = left(PENDING_TTL, pending.at, now);
            if left.is_zero() {
                log::info!("boveda: captura sin respuesta, descartada");
                self.drop_pending_login();
            } else {
                wait = Some(left);
            }
        }
        // Lo capturado que espera el desbloqueo vence igual (G12-04).
        if let Some(UnlockThen::Save(pending)) = &self.access.unlock {
            let left = left(PENDING_TTL, pending.at, now);
            if left.is_zero() {
                log::info!("boveda: captura sin desbloqueo, descartada");
                self.access.unlock = None;
            } else {
                wait = min_wait(wait, Some(left));
            }
        }
        // Y el usuario del primer paso, aunque nunca llegue el segundo.
        self.access
            .identifiers
            .retain(|_, step| !left(IDENTIFIER_TTL, step.at, now).is_zero());
        for step in self.access.identifiers.values() {
            wait = min_wait(wait, Some(left(IDENTIFIER_TTL, step.at, now)));
        }
        let due: Vec<TabId> = self
            .access
            .scans
            .iter()
            .filter(|(_, plan)| plan.due.is_some_and(|due| due <= now))
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            if let Some(plan) = self.access.scans.get_mut(&id) {
                plan.due = None;
            }
            if self.tab_in_view(id) {
                self.start_scan(id);
            }
        }
        let next = self
            .access
            .scans
            .values()
            .filter_map(|plan| plan.due)
            .map(|due| due.saturating_duration_since(now))
            .min();
        min_wait(wait, next)
    }

    /// Una pestaña se cerró: se olvida (y se borra) lo suyo.
    pub(super) fn access_tab_closed(&mut self, id: TabId) {
        self.access.auth.retain(|a| a.tab != id);
        self.access.watching.remove(&id);
        self.access.scans.remove(&id);
        self.access.loading.remove(&id);
        self.access.identifiers.remove(&id);
        self.access.committed.remove(&id);
        self.access.prev_active.retain(|_, tab| *tab != id);
        self.drop_field_of(id);
        if self.access.pending.as_ref().is_some_and(|p| p.tab == id) {
            self.drop_pending_login();
        }
        if self.access.unlock.as_ref().is_some_and(|u| u.tab() == id) {
            self.access.unlock = None;
        }
    }

    /// La página pidió cerrar su propia pestaña: si era la ventana emergente de un proveedor, es
    /// el final de un inicio de sesión (si la cierra la persona, no).
    pub(super) fn access_page_closed(&mut self, id: TabId) {
        // La emergente tuvo que mostrar algo: abrirla y cerrarla no es iniciar sesión.
        if !self.access.committed.contains_key(&id) {
            return;
        }
        let now = Instant::now();
        let Some(index) = self.access.auth.iter().position(|a| {
            a.tab == id
                && a.opener
                    .and_then(|opener| self.access.committed.get(&opener))
                    .is_some_and(|origin| a.origins.contains(origin))
                && now.saturating_duration_since(a.at) < AUTH_TTL
        }) else {
            return;
        };
        let auth = self.access.auth.remove(index);
        if let Some(opener) = auth.opener
            && let Some(origin) = self.access.committed.get(&opener).cloned()
        {
            self.assess_provider(opener, origin, auth.provider);
        }
    }

    /// Falló algo de la bóveda: no queda un desbloqueo a medias con lo capturado dentro.
    pub(super) fn access_failed(&mut self) {
        self.access.unlock = None;
        self.settle_passkeys();
    }

    /// Pedido de passkey que espera el desbloqueo en curso.
    pub(super) fn unlocking_passkey(&self) -> Option<u32> {
        match &self.access.unlock {
            Some(UnlockThen::Passkey { ticket, .. }) => Some(*ticket),
            _ => None,
        }
    }

    /// La bóveda se bloqueó, o la persona se fue: nada capturado sobrevive.
    pub(super) fn drop_captured_logins(&mut self) {
        self.drop_pending_login();
        self.access.identifiers.clear();
        self.access.unlock = None;
        self.settle_passkeys();
        let field = self.access.field.take();
        if let Some(ask) = field {
            self.hide_field_panel_in(ask.win);
        }
    }

    // ---- Avisos del vigilante ------------------------------------------------------------------

    pub(super) fn on_login_watch(&mut self, id: TabId, epoch: u32, event: LoginWatchEvent) {
        match event {
            LoginWatchEvent::Submitted(captured) => self.on_login_submitted(id, epoch, &captured),
            LoginWatchEvent::Identifier { origin, username } => {
                self.drop_field_of(id);
                self.access.identifiers.insert(
                    id,
                    Identifier {
                        origin,
                        user: username,
                        at: Instant::now(),
                    },
                );
                // Se rearma el temporizador: también vence.
                self.memory_dirty = true;
            }
            LoginWatchEvent::Focused { origin, kind, rect } => {
                // De otra carga o de una pestaña que ya no está a la vista: no va.
                let current = self.access.scans.get(&id).map(|plan| plan.epoch);
                if current != Some(epoch) || self.strip.active_id() != Some(id) {
                    return;
                }
                let (x, y, width, height) = rect;
                self.access.field = Some(FieldAsk {
                    tab: id,
                    win: self.win_id,
                    origin: origin.clone(),
                    kind,
                    rect: Rect {
                        x,
                        y,
                        width,
                        height,
                    },
                    actions: Vec::new(),
                    unlocked: false,
                });
                self.request_suggestions(id, origin);
            }
            LoginWatchEvent::Left => self.drop_field_of(id),
        }
    }

    fn on_login_submitted(&mut self, id: TabId, epoch: u32, captured: &CapturedLogin) {
        self.drop_field_of(id);
        let origin = captured.origin().to_owned();
        let step = self.access.identifiers.remove(&id);
        let first_step = step
            .as_ref()
            .map(|s| (s.origin.as_str(), s.user.as_str(), s.at.elapsed()));
        let user = login_user(
            Zeroizing::new(captured.username().to_owned()),
            first_step,
            &origin,
        );
        if self.never_in_session(id, &origin) {
            return;
        }
        let password = Zeroizing::new(captured.password().to_owned());
        if password.is_empty() {
            return;
        }
        self.drop_pending_login();
        let ticket = self.next_ticket();
        let work = GestureWork::Assess {
            ticket,
            origin: origin.clone(),
            user: user.clone(),
            password: password.clone(),
        };
        self.access.pending = Some(PendingLogin {
            tab: id,
            epoch,
            ticket,
            origin,
            offer: Offer::Password {
                user,
                password,
                update: None,
            },
            at: Instant::now(),
            prompt: None,
            shown_in: None,
            accepted: false,
        });
        // Se rearma el temporizador: la captura vence.
        self.memory_dirty = true;
        if !self.vault.gesture(id.get(), work) {
            self.drop_pending_login();
        }
    }

    fn next_ticket(&mut self) -> u32 {
        self.access.next_ticket = self.access.next_ticket.wrapping_add(1);
        self.access.next_ticket
    }

    /// ¿El sitio quedó en «nunca» con la bóveda bloqueada? Si ya está abierta, se guarda de una
    /// vez.
    fn never_in_session(&mut self, id: TabId, origin: &str) -> bool {
        if !self.access.never_session.contains(origin) {
            return false;
        }
        if self.vault.is_open() {
            self.access.never_session.remove(origin);
            self.vault.gesture(
                id.get(),
                GestureWork::Never {
                    origin: origin.to_owned(),
                },
            );
        }
        true
    }

    // ---- Panel junto al campo ----------------------------------------------------------------

    /// Pide las cuentas del sitio para el campo de turno.
    fn request_suggestions(&mut self, id: TabId, origin: String) {
        let passkey = self.waiting_passkey(id, &origin);
        let work = GestureWork::Suggest { origin, passkey };
        if !self.vault.gesture(id.get(), work) {
            self.access.field = None;
        }
    }

    fn drop_field_of(&mut self, id: TabId) {
        if self.access.field.as_ref().is_some_and(|ask| ask.tab == id)
            && let Some(ask) = self.access.field.take()
        {
            self.hide_field_panel_in(ask.win);
        }
    }

    fn window_handle(&self, win: WinId) -> Option<&tn_shell::Window> {
        if win == self.win_id {
            return Some(&self.window);
        }
        self.parked.iter().find(|w| w.id == win).map(|w| &*w.window)
    }

    fn hide_field_panel_in(&self, win: WinId) {
        if let Some(window) = self.window_handle(win) {
            window.hide_field_panel();
        }
    }

    /// Llegaron las cuentas del sitio: se muestra el panel si la persona sigue en el campo.
    pub(super) fn on_suggestions(
        &mut self,
        tab: TabId,
        origin: &str,
        door: Door,
        choices: &[LoginChoice],
        passkeys: &[PasskeyChoice],
    ) {
        // Bloqueada se dice en cada clic en el campo: sin eso parece que el gestor no anda. La
        // carga tiene que seguir siendo la misma para volver al campo después de abrirla.
        if door == Door::Locked && !self.access.scans.contains_key(&tab) {
            self.drop_field_of(tab);
            return;
        }
        let active = self.strip.active_id() == Some(tab);
        let Some(ask) = self
            .access
            .field
            .as_mut()
            .filter(|ask| ask.tab == tab && ask.origin == origin && ask.win == self.win_id)
        else {
            return;
        };
        let Some((panel, actions)) = active
            .then(|| {
                let plain = origen_sin_cifrar(origin);
                vault_gesture::build_field_panel(door, ask.kind, choices, passkeys, plain)
            })
            .flatten()
        else {
            let ask = self.access.field.take();
            if active && ask.is_some_and(|ask| ask.unlocked) {
                let origin = origin.to_owned();
                self.request_gesture(tab, GestureWork::Lookup { origin });
            }
            return;
        };
        ask.actions = actions;
        let rect = ask.rect;
        if !self.window.show_field_panel(panel, rect) {
            self.access.field = None;
        }
    }

    /// La persona eligió una fila del panel.
    pub(super) fn on_field_picked(&mut self, command: usize) {
        let Some(ask) = self.access.field.take() else {
            return;
        };
        if self.strip.active_id() != Some(ask.tab) {
            return;
        }
        let action = command
            .checked_sub(1)
            .and_then(|index| ask.actions.get(index).copied().flatten());
        let tab = ask.tab;
        match action {
            Some(FieldAction::Fill(id)) => {
                let origin = ask.origin;
                self.request_gesture(tab, GestureWork::Fill { id, origin });
            }
            Some(FieldAction::Passkey(item)) => self.use_waiting_passkey(tab, item),
            Some(FieldAction::Code(id)) => {
                let origin = ask.origin;
                self.request_gesture(tab, GestureWork::Code { id, origin });
            }
            Some(FieldAction::Unlock) => {
                let Some(epoch) = self.access.scans.get(&tab).map(|plan| plan.epoch) else {
                    return;
                };
                let ask = Box::new(ask);
                self.ask_unlock(tab, UnlockThen::Field { ask, epoch }, Ask::First);
            }
            Some(FieldAction::More) => {
                let origin = ask.origin;
                self.request_gesture(tab, GestureWork::Lookup { origin });
            }
            None => {}
        }
    }

    /// Escribe el código de dos pasos en el campo de la página.
    pub(super) fn fill_code(&mut self, tab: TabId, origin: &str, code: &str) {
        if !self.vault.is_open() {
            log::info!("boveda: código descartado, la bóveda ya no está abierta");
            return;
        }
        let Some(Slot::Ready(view)) = self.slots.get(&tab) else {
            return;
        };
        let mailbox = self.mailbox.clone();
        view.fill_one_time_code(origin, code, move |result| {
            mailbox.post(AppEvent::Gesture(GestureEvent::Filled {
                tab,
                result,
                user_only: None,
            }));
        });
    }

    // ---- Aviso de guardar ----------------------------------------------------------------------

    /// Suelta (y borra) lo capturado y cierra su aviso.
    pub(super) fn drop_pending_login(&mut self) {
        if let Some(pending) = self.access.pending.take() {
            self.hide_prompt_of(&pending);
        }
    }

    fn hide_prompt_of(&self, pending: &PendingLogin) {
        if let Some(window) = pending.shown_in.and_then(|win| self.window_handle(win)) {
            window.hide_save_prompt();
        }
    }

    /// Muestra el aviso pendiente en esta ventana si su pestaña está a la vista, o lo oculta si
    /// dejó de estarlo (vuelve con la pestaña, mientras no venza).
    fn sync_save_prompt(&mut self) {
        let active = self.strip.active_id();
        let Some(pending) = self.access.pending.as_mut() else {
            return;
        };
        let Some(prompt) = &pending.prompt else {
            return;
        };
        let here = active == Some(pending.tab);
        if here && pending.shown_in.is_none() {
            if !self.window.permission_open()
                && !self.window.is_fullscreen()
                && self.window.show_save_prompt(prompt.clone())
            {
                pending.shown_in = Some(self.win_id);
            }
        } else if !here && pending.shown_in == Some(self.win_id) {
            self.window.hide_save_prompt();
            pending.shown_in = None;
        }
    }

    /// Veredicto sobre lo capturado.
    pub(super) fn on_assessed(&mut self, tab: TabId, ticket: u32, verdict: Verdict) {
        let Some(pending) = self
            .access
            .pending
            .as_mut()
            .filter(|p| p.tab == tab && p.ticket == ticket)
        else {
            return;
        };
        let accepted = std::mem::take(&mut pending.accepted);
        match verdict {
            Verdict::Nothing => {
                self.drop_pending_login();
                if accepted {
                    notify("Esa cuenta ya estaba guardada en la bóveda.");
                }
            }
            Verdict::New if accepted => self.save_pending(),
            Verdict::New | Verdict::Locked | Verdict::Update(_) => {
                if let (Offer::Password { update, .. }, Verdict::Update(id)) =
                    (&mut pending.offer, verdict)
                {
                    *update = Some(id);
                }
                let locked = verdict == Verdict::Locked;
                pending.prompt = Some(prompt_for(&pending.origin, &pending.offer, locked));
                pending.shown_in = None;
            }
        }
    }

    /// Guarda lo capturado, ya con el sí de la persona y la bóveda abierta.
    fn save_pending(&mut self) {
        let Some(pending) = self.access.pending.take() else {
            return;
        };
        self.hide_prompt_of(&pending);
        let PendingLogin {
            tab, origin, offer, ..
        } = pending;
        let work = match offer {
            Offer::Password {
                user,
                password,
                update,
            } => GestureWork::SavePrompted {
                origin,
                user,
                password,
                update,
            },
            Offer::Provider(provider) => GestureWork::SaveProvider { origin, provider },
        };
        self.request_gesture(tab, work);
    }

    /// La persona respondió el aviso (que ya se cerró).
    pub(super) fn on_save_answered(&mut self, choice: SaveChoice) {
        let here = self.win_id;
        let Some(pending) = self
            .access
            .pending
            .as_mut()
            .filter(|p| p.shown_in == Some(here))
        else {
            return;
        };
        pending.shown_in = None;
        match choice {
            // Cedió su lugar al aviso de permisos: vuelve cuando ese se cierre.
            SaveChoice::Displaced => {}
            SaveChoice::NotNow | SaveChoice::Dismiss => self.drop_pending_login(),
            SaveChoice::Never => {
                let tab = pending.tab;
                let origin = pending.origin.clone();
                self.drop_pending_login();
                if self.vault.is_open() {
                    self.request_gesture(tab, GestureWork::Never { origin });
                } else {
                    self.access.never_session.insert(origin);
                }
            }
            SaveChoice::Save if self.vault.is_open() => self.save_pending(),
            SaveChoice::Save => {
                if let Some(pending) = self.access.pending.take() {
                    let tab = pending.tab;
                    self.ask_unlock(tab, UnlockThen::Save(Box::new(pending)), Ask::First);
                }
            }
        }
    }

    // ---- Desbloqueo nativo -------------------------------------------------------------------

    /// Pide el PIN o la clave maestra para seguir con un pedido de passkey.
    pub(super) fn unlock_for_passkey(&mut self, tab: TabId, ticket: u32) {
        self.ask_unlock(tab, UnlockThen::Passkey { tab, ticket }, Ask::First);
    }

    /// Pide el PIN o la clave maestra en un diálogo nativo y lo manda al hilo de la bóveda.
    fn ask_unlock(&mut self, tab: TabId, then: UnlockThen, ask: Ask) {
        let pin = self.vault.pin_ready() && !matches!(ask, Ask::WrongKey | Ask::PinGone);
        self.ask_unlock_with(tab, then, pin, ask);
        // Si no quedó esperando a la bóveda (se canceló, se abrió la página), la página que pidió
        // la passkey no se queda sin respuesta.
        self.settle_passkeys();
    }

    fn ask_unlock_with(&mut self, tab: TabId, then: UnlockThen, pin: bool, ask: Ask) {
        let time = then.time_left(Instant::now());
        if time.is_zero() {
            notify(TOO_LATE_TEXT);
            return;
        }
        let dialog = unlock_dialog(pin, ask, time);
        let answer = self.window.show_page_dialog(&dialog);
        self.with_active_view(|view| view.focus());
        // El diálogo se cerró por el plazo, o se aceptó justo después: no se guarda.
        if then.time_left(Instant::now()).is_zero() {
            notify(TOO_LATE_TEXT);
            return;
        }
        match answer {
            PageAnswer::Accepted(values) => {
                let Some(secret) = values
                    .first()
                    .map(|secret| Zeroizing::new(secret.expose().to_owned()))
                    .filter(|secret| !secret.is_empty())
                else {
                    return;
                };
                self.access.unlock = Some(then);
                self.memory_dirty = true;
                let key = if pin {
                    UnlockKey::Pin(secret)
                } else {
                    UnlockKey::Master(secret)
                };
                self.request_gesture(tab, GestureWork::Unlock { key });
            }
            PageAnswer::Extra if pin => self.ask_unlock_with(tab, then, false, Ask::First),
            PageAnswer::Extra => self.open_internal(tn_pages::PASSWORDS_URL),
            PageAnswer::Cancelled => {}
        }
    }

    /// «Desbloquear» del menú de la llave. Sin bóveda creada, abre la página para crearla.
    pub(super) fn unlock_for_menu(&mut self, tab: TabId, origin: String) {
        if self.vault.has_vault() {
            self.ask_unlock(tab, UnlockThen::KeyMenu { tab, origin }, Ask::First);
        } else {
            self.open_internal(tn_pages::PASSWORDS_URL);
        }
    }

    /// «Guardar esta contraseña…» con la bóveda bloqueada.
    pub(super) fn unlock_for_capture(&mut self, tab: TabId) {
        if self.vault.has_vault() {
            self.ask_unlock(tab, UnlockThen::Capture { tab }, Ask::First);
        } else {
            self.open_internal(tn_pages::PASSWORDS_URL);
        }
    }

    pub(super) fn on_unlocked(&mut self) {
        self.push_vault_status();
        self.memory_dirty = true;
        let Some(then) = self.access.unlock.take() else {
            return;
        };
        match then {
            UnlockThen::KeyMenu { tab, origin } => {
                self.request_gesture(tab, GestureWork::Lookup { origin });
            }
            UnlockThen::Field { ask, epoch } => self.resume_field(*ask, epoch),
            UnlockThen::Capture { tab } => self.start_save(tab),
            UnlockThen::Save(pending) => self.resume_pending(*pending),
            UnlockThen::Passkey { ticket, .. } => self.resume_passkey(ticket),
        }
    }

    /// Con la bóveda recién abierta, las cuentas salen junto al campo donde se pidió desbloquear.
    /// Si la página cambió o la pestaña ya no está a la vista, no sale nada.
    fn resume_field(&mut self, mut ask: FieldAsk, epoch: u32) {
        let current = self.access.scans.get(&ask.tab).map(|plan| plan.epoch);
        if current != Some(epoch) || ask.win != self.win_id {
            return;
        }
        ask.actions = Vec::new();
        ask.unlocked = true;
        let (tab, origin) = (ask.tab, ask.origin.clone());
        self.drop_field_of(tab);
        self.access.field = Some(ask);
        self.request_suggestions(tab, origin);
    }

    /// Con la bóveda recién abierta se decide otra vez: la cuenta puede existir ya.
    fn resume_pending(&mut self, mut pending: PendingLogin) {
        let ticket = self.next_ticket();
        pending.ticket = ticket;
        pending.accepted = true;
        pending.prompt = None;
        let tab = pending.tab;
        let work = match &pending.offer {
            Offer::Password { user, password, .. } => GestureWork::Assess {
                ticket,
                origin: pending.origin.clone(),
                user: user.clone(),
                password: password.clone(),
            },
            Offer::Provider(provider) => GestureWork::AssessProvider {
                ticket,
                origin: pending.origin.clone(),
                provider: *provider,
            },
        };
        self.drop_pending_login();
        self.access.pending = Some(pending);
        self.memory_dirty = true;
        self.request_gesture(tab, work);
    }

    pub(super) fn on_unlock_refused(&mut self, tab: TabId, refusal: UnlockRefusal) {
        let Some(then) = self.access.unlock.take() else {
            return;
        };
        match refusal {
            UnlockRefusal::WrongKey => self.ask_unlock(tab, then, Ask::WrongKey),
            UnlockRefusal::WrongPin(left) => self.ask_unlock(tab, then, Ask::WrongPin(left)),
            UnlockRefusal::PinGone => self.ask_unlock(tab, then, Ask::PinGone),
            UnlockRefusal::Wait(secs) => {
                notify(&format!(
                    "Demasiados intentos. Espere {secs} s e intente de nuevo."
                ));
                // Lo capturado no se pierde por esperar: el aviso vuelve mientras no venza.
                if let UnlockThen::Save(pending) = then {
                    self.restore_pending(*pending);
                }
                self.settle_passkeys();
            }
        }
    }

    fn restore_pending(&mut self, mut pending: PendingLogin) {
        pending.accepted = false;
        pending.shown_in = None;
        pending.prompt = Some(prompt_for(&pending.origin, &pending.offer, true));
        self.drop_pending_login();
        self.access.pending = Some(pending);
        self.memory_dirty = true;
    }

    // ---- Inicio con un proveedor ---------------------------------------------------------------

    /// Una pestaña va a la página de autorización de un proveedor.
    pub(super) fn on_auth_started(
        &mut self,
        id: TabId,
        provider: Proveedor,
        redirect: Option<String>,
    ) {
        let own = self.access.committed.get(&id).cloned();
        // Una ventana emergente nueva no tiene página anterior: el sitio es la pestaña de la que
        // salió.
        let opener = if own.is_some() {
            None
        } else {
            let shown = self.access.shown_active.get(&self.win_id).copied();
            if shown == Some(id) {
                self.access.prev_active.get(&self.win_id).copied()
            } else {
                shown
            }
        };
        let start = own.or_else(|| {
            opener
                .and_then(|tab| self.access.committed.get(&tab))
                .cloned()
        });
        let origins = auth_origins(provider, start, redirect);
        if origins.is_empty() {
            return;
        }
        let now = Instant::now();
        let auth = &mut self.access.auth;
        auth.retain(|a| a.tab != id && now.saturating_duration_since(a.at) < AUTH_TTL);
        if auth.len() >= MAX_AUTH {
            auth.remove(0);
        }
        auth.push(RecentAuth {
            tab: id,
            opener,
            provider,
            origins,
            at: now,
            offered: false,
        });
    }

    /// La pestaña mostró otra dirección.
    pub(super) fn access_url_changed(&mut self, id: TabId, url: &str) {
        if !self.vault_on() {
            return;
        }
        let origin = (store_worker::is_recordable(url) && !shield::is_internal(url))
            .then(|| origen_normalizado(url))
            .flatten();
        match origin {
            Some(origin) => self.access.committed.insert(id, origin),
            None => self.access.committed.remove(&id),
        };
        // «Cancelar» en el proveedor vuelve al sitio con un error: no hay nada que recordar.
        if url.contains("error=access_denied") {
            self.access.auth.retain(|a| a.tab != id);
        }
        self.access_landed(id);
        self.access_address_changed(id);
    }

    /// Si la pestaña volvió de un inicio con proveedor a su sitio, se pregunta si recordarlo. En
    /// una ventana emergente se pregunta una vez y queda anotada: si ella se cierra sola, la
    /// pregunta pasa a la pestaña del sitio (`access_page_closed`). Que la pestaña del sitio
    /// cambie de dirección no dice nada (G12-03).
    fn access_landed(&mut self, id: TabId) {
        if self.access.auth.is_empty() {
            return;
        }
        let Some(origin) = self.access.committed.get(&id).cloned() else {
            return;
        };
        let now = Instant::now();
        let Some(index) = self.access.auth.iter().position(|a| {
            a.tab == id
                && !a.offered
                && a.origins.contains(&origin)
                && now.saturating_duration_since(a.at) < AUTH_TTL
        }) else {
            return;
        };
        let auth = &mut self.access.auth[index];
        auth.offered = true;
        let provider = auth.provider;
        if auth.opener.is_none() {
            self.access.auth.remove(index);
        }
        self.assess_provider(id, origin, provider);
    }

    fn assess_provider(&mut self, id: TabId, origin: String, provider: Proveedor) {
        if self.never_in_session(id, &origin) {
            return;
        }
        let ticket = self.next_ticket();
        self.vault.gesture(
            id.get(),
            GestureWork::AssessProvider {
                ticket,
                origin,
                provider,
            },
        );
    }

    pub(super) fn on_provider_assessed(
        &mut self,
        tab: TabId,
        ticket: u32,
        origin: String,
        provider: Proveedor,
        verdict: Verdict,
    ) {
        // La segunda vuelta, con la bóveda recién abierta.
        if self
            .access
            .pending
            .as_ref()
            .is_some_and(|p| p.tab == tab && p.ticket == ticket)
        {
            self.on_assessed(tab, ticket, verdict);
            return;
        }
        // Una contraseña a la espera de respuesta manda.
        if verdict == Verdict::Nothing || self.access.pending.is_some() {
            return;
        }
        let offer = Offer::Provider(provider);
        let prompt = prompt_for(&origin, &offer, verdict == Verdict::Locked);
        self.access.pending = Some(PendingLogin {
            tab,
            epoch: 0,
            ticket,
            origin,
            offer,
            at: Instant::now(),
            prompt: Some(prompt),
            shown_in: None,
            accepted: false,
        });
        self.memory_dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "https://acceso.ejemplo.com";

    /// La regla de red local está escrita en el motor y en la bóveda: dicen lo mismo.
    #[test]
    fn engine_and_vault_agree_on_the_local_network() {
        for host in [
            "192.168.0.6",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "172.32.0.1",
            "172.15.0.1",
            "192.169.0.1",
            "8.8.8.8",
            "127.0.0.1",
            "localhost",
            "servidor",
            "servidor-1",
            "1servidor",
            "3232235526",
            "192.168.0.06",
            "192.168.0",
            "nas.local",
            "impresora.lan",
            "app.internal",
            "pc.home.arpa",
            "local",
            "servidor.local.ejemplo.com",
            "ejemplo.com",
            "",
            ".local",
        ] {
            assert_eq!(
                tn_webview::is_local_network_host(host),
                tn_vault::es_red_local(host),
                "{host}"
            );
        }
    }

    #[test]
    fn another_screen_of_the_same_app_is_searched_again() {
        let start = Instant::now();
        let mut plan = ScanPlan::new(1);
        // La primera carga ya gastó sus dos búsquedas por tiempo.
        plan.timed = RESCAN_AFTER.len();
        assert_eq!(plan.address_changed(start), AddressScan::Now);
        assert_eq!((plan.timed, plan.due), (0, None));
        // Otro cambio enseguida no busca dos veces.
        let soon = start + Duration::from_millis(200);
        assert_eq!(plan.address_changed(soon), AddressScan::Later);
        assert_eq!(plan.due, Some(soon + RESCAN_AFTER[0]));
        let after = soon + ADDRESS_SCAN_GAP;
        assert_eq!(plan.address_changed(after), AddressScan::Now);
        // Con el campo ya encontrado, o pasado el tope, nada.
        plan.found = true;
        assert_eq!(plan.address_changed(after), AddressScan::Nothing);
        let mut plan = ScanPlan::new(1);
        for i in 0..u32::from(MAX_ADDRESS_SCANS) {
            let at = start + ADDRESS_SCAN_GAP * i;
            assert_eq!(plan.address_changed(at), AddressScan::Now);
        }
        assert_eq!(
            plan.address_changed(start + Duration::from_secs(600)),
            AddressScan::Nothing
        );
    }

    fn z(text: &str) -> Zeroizing<String> {
        Zeroizing::new(text.to_owned())
    }

    fn form(secure: bool, pw: bool, id: bool, code: bool) -> LoginForm {
        LoginForm {
            origin: SITE.to_owned(),
            secure,
            has_password_field: pw,
            has_username_field: false,
            password_field_count: u32::from(pw),
            has_identifier_field: id,
            has_one_time_code_field: code,
        }
    }

    #[test]
    fn only_secure_pages_with_a_login_field_are_watched() {
        assert!(worth_watching(&form(true, true, false, false)));
        assert!(worth_watching(&form(true, false, true, false)));
        assert!(worth_watching(&form(true, false, false, true)));
        assert!(!worth_watching(&form(true, false, false, false)));
        assert!(!worth_watching(&form(false, true, true, true)));
    }

    #[test]
    fn a_page_that_asks_again_for_one_password_means_the_login_failed() {
        assert!(login_failed(SITE, 3, SITE, 5, 1));
        // La misma carga (el propio formulario que se envió) no dice nada.
        assert!(!login_failed(SITE, 3, SITE, 3, 1));
        // Entró: ya no hay campo de contraseña.
        assert!(!login_failed(SITE, 3, SITE, 5, 0));
        // Cambio de contraseña: dos o más campos.
        assert!(!login_failed(SITE, 3, SITE, 5, 3));
        // Otro sitio.
        assert!(!login_failed(SITE, 3, "https://otro.test", 5, 1));
    }

    #[test]
    fn the_first_step_user_is_used_only_for_the_same_site_and_while_fresh() {
        let fresh = Duration::from_secs(10);
        let step = Some((SITE, "ana", fresh));
        assert_eq!(login_user(z(""), step, SITE).as_str(), "ana");
        assert_eq!(login_user(z("luis"), step, SITE).as_str(), "luis");
        assert_eq!(login_user(z(""), step, "https://otro.test").as_str(), "");
        let old = Some((SITE, "ana", IDENTIFIER_TTL + Duration::from_secs(1)));
        assert_eq!(login_user(z(""), old, SITE).as_str(), "");
        assert_eq!(login_user(z(""), None, SITE).as_str(), "");
    }

    #[test]
    fn the_prompt_names_the_host_and_never_the_password() {
        let mut offer = Offer::Password {
            user: z("ana"),
            password: z("clave-secreta"),
            update: None,
        };
        let prompt = prompt_for(SITE, &offer, false);
        assert_eq!(prompt.host, "acceso.ejemplo.com");
        assert_eq!(prompt.lines, ["ana"]);
        assert_eq!(prompt.primary, "Guardar");
        assert!(!format!("{prompt:?}").contains("clave-secreta"));
        if let Offer::Password { update, .. } = &mut offer {
            *update = Some(4);
        }
        let prompt = prompt_for(SITE, &offer, true);
        assert_eq!(prompt.primary, "Actualizar");
        assert_eq!(prompt.lines, ["ana", "Se pedirá su clave maestra"]);
        let provider = prompt_for(SITE, &Offer::Provider(Proveedor::Google), false);
        assert_eq!(provider.lines, ["Usted entra con Google"]);
        assert_eq!(provider.primary, "Recordar");
        let anonymous = Offer::Password {
            user: z("  "),
            password: z("x"),
            update: None,
        };
        assert_eq!(prompt_for(SITE, &anonymous, false).lines, ["Sin usuario"]);
        // Lo que escribe la página va limpio y recortado.
        let odd = Offer::Password {
            user: z(&format!("\u{202E}ana{}", "x".repeat(200))),
            password: z("x"),
            update: None,
        };
        let shown = &prompt_for(SITE, &odd, false).lines[0];
        assert!(shown.starts_with("anax") && shown.ends_with('…'));
        assert_eq!(shown.chars().count(), USER_CHARS + 1);
        assert!(!format!("{:?}", prompt_for(SITE, &odd, false)).contains("ana"));
    }

    #[test]
    fn a_captured_login_does_not_live_longer_because_of_the_dialog() {
        let now = Instant::now();
        let Some(at) = now.checked_sub(Duration::from_secs(100)) else {
            return;
        };
        let tab = tn_tabs::TabStrip::new().open("about:blank", tn_tabs::OpenPosition::End, true);
        let save = UnlockThen::Save(Box::new(PendingLogin {
            tab,
            epoch: 1,
            ticket: 1,
            origin: SITE.to_owned(),
            offer: Offer::Provider(Proveedor::Google),
            at,
            prompt: None,
            shown_in: None,
            accepted: false,
        }));
        assert_eq!(save.time_left(now), Duration::from_secs(20));
        assert_eq!(
            save.time_left(now + Duration::from_secs(30)),
            Duration::ZERO
        );
        assert_eq!(save.tab(), tab);
        let menu = UnlockThen::Capture { tab };
        assert_eq!(menu.time_left(now), PENDING_TTL);
    }

    #[test]
    fn sites_are_compared_without_joining_too_much() {
        for (origin, site) in [
            ("https://ejemplo.com", "ejemplo.com"),
            ("https://www.ejemplo.com:8443/x", "ejemplo.com"),
            ("https://cuentas.banco.com.co", "banco.com.co"),
            ("https://a.b.tienda.co.uk", "tienda.co.uk"),
            ("https://localhost", "localhost"),
            ("https://192.168.0.10:8443", "192.168.0.10"),
        ] {
            assert_eq!(site_of(origin), site, "{origin}");
        }
        assert_ne!(
            site_of("https://malo.com.co"),
            site_of("https://banco.com.co")
        );
    }

    #[test]
    fn the_unlock_dialog_asks_for_one_secret_field() {
        let dialog = unlock_dialog(false, Ask::First, PENDING_TTL);
        assert_eq!(dialog.fields.len(), 1);
        assert!(dialog.fields[0].secret && dialog.fields[0].value.is_empty());
        let wrong = unlock_dialog(false, Ask::WrongKey, PENDING_TTL);
        assert_ne!(dialog.message, wrong.message);
        // Con el PIN listo se pide el PIN, y queda el camino a la clave maestra.
        let pin = unlock_dialog(true, Ask::First, PENDING_TTL);
        assert_eq!((pin.fields.len(), pin.fields[0].label), (1, "PIN"));
        assert!(pin.fields[0].secret);
        assert_eq!(pin.extra, Some("Usar la clave"));
        assert!(
            unlock_dialog(true, Ask::WrongPin(1), PENDING_TTL)
                .message
                .contains("1 intento")
        );
        // Lo distingue de lo que pide una página, y no se queda abierto para siempre.
        assert!(dialog.own);
        assert_eq!(dialog.timeout, Some(PENDING_TTL));
    }

    #[test]
    fn provider_origins_are_the_site_and_the_redirect_but_never_the_provider() {
        let got = auth_origins(
            Proveedor::Google,
            Some(SITE.to_owned()),
            Some("https://auth.ejemplo.com".to_owned()),
        );
        assert_eq!(got, [SITE, "https://auth.ejemplo.com"]);
        assert_eq!(
            auth_origins(
                Proveedor::Google,
                Some(SITE.to_owned()),
                Some(SITE.to_owned())
            ),
            [SITE]
        );
        assert!(
            auth_origins(
                Proveedor::Google,
                Some("https://mail.google.com".to_owned()),
                None
            )
            .is_empty()
        );
        assert!(auth_origins(Proveedor::GitHub, None, None).is_empty());
        // La página elige el `redirect_uri`: uno ajeno no cuenta, ni solo.
        let foreign = || Some("https://banco.test".to_owned());
        assert_eq!(
            auth_origins(Proveedor::GitHub, Some(SITE.to_owned()), foreign()),
            [SITE]
        );
        assert!(auth_origins(Proveedor::GitHub, None, foreign()).is_empty());
    }

    #[test]
    fn authorization_pages_are_recognized_with_and_without_a_redirect() {
        assert_eq!(
            auth_start("https://github.com/login/oauth/authorize?client_id=1"),
            Some((Proveedor::GitHub, None))
        );
        assert_eq!(
            auth_start(
                "https://github.com/login/oauth/authorize?redirect_uri=https%3A%2F%2Facceso.ejemplo.com%2Fcb"
            ),
            Some((Proveedor::GitHub, Some(SITE.to_owned())))
        );
        assert_eq!(auth_start("https://acceso.ejemplo.com/"), None);
    }

    #[test]
    fn the_shortest_wait_wins() {
        let (a, b) = (Duration::from_secs(3), Duration::from_secs(9));
        assert_eq!(min_wait(Some(a), Some(b)), Some(a));
        assert_eq!(min_wait(None, Some(b)), Some(b));
        assert_eq!(min_wait(Some(a), None), Some(a));
        assert_eq!(min_wait(None, None), None);
    }
}

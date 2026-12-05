//! Passkeys de la bóveda en las páginas (Etapa G14): lo que pide cada página, las preguntas
//! nativas y el ida y vuelta con el hilo de la bóveda.
//!
//! Reglas (`docs/contrasenas.md`, Etapa G14):
//!
//! - Ninguna passkey se usa ni se crea sin un clic en la interfaz nativa, con el sitio a la vista.
//!   El origen sale del motor; el motor comprueba además que el sitio puede usar ese `rpId`.
//! - A todo pedido se le responde: usarla, no, o «siga sin la bóveda» (Windows u otra llave). Sin
//!   bóveda, apagado, en otra pestaña o sin passkeys de ese sitio, la página sigue como siempre.
//! - Con la bóveda bloqueada no se sabe si hay passkeys del sitio: se ofrece abrirla.
//! - El pedido que espera en el campo (autocompletado) nunca pregunta: sus passkeys salen en el
//!   panel junto al campo.
//! - Una página no puede insistir: una pregunta a la vez por pestaña, un segundo de calma tras cada
//!   negativa y, tras tres del mismo sitio en diez minutos (o seis en la pestaña), sigue sin la
//!   bóveda. Recargar no las borra; «Usar Windows» y dejar vencer la pregunta también cuentan.
//! - Solo se pregunta con la pestaña a la vista y su ventana al frente.
//! - La clave sale del hilo de la bóveda directo a la vista, que la tiene puesta una sola firma. Si
//!   la página no la usa en 30 s, o la pestaña deja de verse, se quita.
//! - Los registros solo llevan el hecho.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tn_shell::{PageAnswer, PageDialog};
use tn_tabs::TabId;
use tn_vault::rp_cubre;
use tn_webview::{PasskeyEvent, PasskeyKey, WebView};

use super::gesto_flow::{GestureEvent, notify};
use super::interfaz_flow::plain_text;
use super::{App, AppEvent, Mailbox, Slot};
use crate::vault_gesture::{
    self, Door, GestureWork, PASSKEY_WINDOWS, PasskeyChoice, PasskeyStep, PasskeyWant,
};

/// Cuánto espera cada pregunta.
const DIALOG_TIME: Duration = Duration::from_secs(90);
/// Un pedido que llega antes de esto tras una negativa en la misma pestaña es un no.
const MIN_GAP: Duration = Duration::from_secs(1);
/// Negativas a un mismo sitio tras las que ya no se pregunta.
const MAX_DENIALS: usize = 3;
/// Lo mismo en una pestaña, sea cual sea el sitio.
const MAX_TAB_DENIALS: usize = 6;
/// Cuánto se recuerda una negativa.
const DENIAL_MEMORY: Duration = Duration::from_secs(600);
/// Cuánto tiene la página para usar lo que se le entregó.
const ARMED_TIME: Duration = Duration::from_secs(30);
/// Caracteres del usuario que muestra la pregunta.
const USER_CHARS: usize = 64;
const SAVE_FAILED_TEXT: &str =
    "No se pudo guardar la llave de acceso en la bóveda. El sitio no la recibió: intente de nuevo.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Entrar, con la página esperando.
    Use,
    /// Entrar cuando la persona elija en el campo: no pregunta.
    Waiting,
    Create,
}

/// En qué va un pedido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    /// Espera que se abra la bóveda.
    Unlocking,
    /// Espera al hilo de la bóveda.
    Working,
    /// El motor está creando la passkey.
    Creating,
    /// El hilo la está guardando: conteste lo que conteste, la página se entera.
    Saving,
}

/// Un pedido vivo de una página.
struct Ask {
    ticket: u32,
    tab: TabId,
    /// Número con el que se le responde a la página.
    id: u32,
    host: String,
    want: PasskeyWant,
    kind: Kind,
    phase: Phase,
    /// La persona ya dijo que sí (al abrir la bóveda para esto): no se pregunta otra vez.
    accepted: bool,
}

/// Estado de las passkeys (uno para todas las ventanas del perfil).
#[derive(Default)]
pub(super) struct PasskeyState {
    /// Lo último que se aplicó a las vistas.
    on: bool,
    /// Ya se preguntó si hay bóveda.
    asked: bool,
    asks: Vec<Ask>,
    next: u32,
    denials: HashMap<TabId, Denials>,
    /// Hasta cuándo puede quedar puesta una clave sin usar.
    armed_until: Option<Instant>,
}

/// Negativas recientes en una pestaña: sitio y hora.
#[derive(Default)]
struct Denials(Vec<(String, Instant)>);

impl Denials {
    fn add(&mut self, host: &str, now: Instant) {
        self.0
            .retain(|(_, at)| now.saturating_duration_since(*at) < DENIAL_MEMORY);
        // Pasado el tope de la pestaña ya no se pregunta: no hace falta anotar más.
        if self.0.len() < MAX_TAB_DENIALS {
            self.0.push((host.to_owned(), now));
        }
    }

    /// La persona aceptó algo de ese sitio: lo de antes no era insistencia.
    fn forgive(&mut self, host: &str) {
        self.0.retain(|(known, _)| known != host);
    }

    fn enough(&self, host: &str, now: Instant) -> bool {
        let recent =
            || (self.0.iter()).filter(|(_, at)| now.saturating_duration_since(*at) < DENIAL_MEMORY);
        recent().count() >= MAX_TAB_DENIALS
            || recent().filter(|(known, _)| known == host).count() >= MAX_DENIALS
    }

    fn since_last(&self, now: Instant) -> Option<Duration> {
        let (_, at) = self.0.last()?;
        Some(now.saturating_duration_since(*at))
    }
}

impl PasskeyState {
    fn ask(&mut self, ticket: u32) -> Option<&mut Ask> {
        self.asks.iter_mut().find(|ask| ask.ticket == ticket)
    }

    fn take(&mut self, ticket: u32) -> Option<Ask> {
        let index = self.asks.iter().position(|ask| ask.ticket == ticket)?;
        Some(self.asks.remove(index))
    }

    fn forget(&mut self, tab: TabId) {
        self.asks.retain(|ask| ask.tab != tab);
    }

    fn push(&mut self, tab: TabId, id: u32, host: String, want: PasskeyWant, kind: Kind) -> u32 {
        self.next = self.next.wrapping_add(1);
        self.asks.push(Ask {
            ticket: self.next,
            tab,
            id,
            host,
            want,
            kind,
            phase: Phase::Idle,
            accepted: false,
        });
        self.next
    }
}

// ---- Lógica pura ----------------------------------------------------------------------------

/// Servidor de un origen `https` sin puerto raro. `None`: no es un sitio para passkeys.
fn passkey_host<'a>(origin: &'a str, rp_id: &str) -> Option<&'a str> {
    let rest = origin.strip_prefix("https://")?;
    let host = rest.split(':').next()?;
    rp_cubre(rp_id, host).then_some(host)
}

/// Qué hacer con un pedido que tendría que preguntar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Ask,
    Pass,
    Deny,
}

fn turn(in_view: bool, busy: bool, enough: bool, since_last: Option<Duration>) -> Turn {
    if !in_view || enough {
        Turn::Pass
    } else if busy || since_last.is_some_and(|since| since < MIN_GAP) {
        Turn::Deny
    } else {
        Turn::Ask
    }
}

fn dialog(title: &str, message: String, confirm: &'static str) -> PageDialog {
    PageDialog {
        title: title.to_owned(),
        message,
        fields: Vec::new(),
        confirm,
        cancel: Some("Cancelar"),
        extra: Some("Usar Windows"),
        own: true,
        timeout: Some(DIALOG_TIME),
    }
}

fn use_dialog(host: &str, name: &str) -> PageDialog {
    let name = plain_text(name, USER_CHARS).replace('\n', " ");
    dialog(
        "Entrar con una llave de acceso (passkey)",
        format!("{host} pide su llave de acceso.\n\nCuenta: {name}"),
        "Usar llave de acceso",
    )
}

fn locked_dialog(host: &str) -> PageDialog {
    dialog(
        "Entrar con una llave de acceso (passkey)",
        format!("{host} pide una llave de acceso. Si la guardó en la bóveda, ábrala para usarla."),
        "Abrir la bóveda",
    )
}

fn create_dialog(host: &str, user: &str, locked: bool) -> PageDialog {
    let user = plain_text(user, USER_CHARS).replace('\n', " ");
    let mut message =
        format!("{host} quiere crear una llave de acceso (passkey). Se guarda en su bóveda.");
    if !user.is_empty() {
        message.push_str(&format!("\n\nCuenta: {user}"));
    }
    if locked {
        message.push_str("\n\nPrimero se abre la bóveda.");
    }
    dialog(
        "Guardar una llave de acceso",
        message,
        "Guardar llave de acceso",
    )
}

// ---- Controlador ----------------------------------------------------------------------------

fn enable_in(view: &WebView, tab: TabId, mailbox: &Mailbox) {
    let mailbox = mailbox.clone();
    let enabled = view.enable_passkeys(move |event| {
        mailbox.post(AppEvent::Gesture(GestureEvent::Passkey { tab, event }));
    });
    if enabled.is_err() {
        log::warn!("passkeys: no se pudieron encender en una pestaña");
    }
}

impl App {
    /// Vista recién creada: lo de la anterior de esa pestaña ya no vale.
    pub(super) fn passkeys_for_view(&mut self, id: TabId, view: &WebView) {
        self.passkeys.forget(id);
        if self.passkeys.on {
            enable_in(view, id, &self.mailbox);
        }
    }

    /// Sin saber si hay bóveda no se pone nada en las páginas. Se pregunta una vez, al terminar de
    /// cargar la primera página web.
    pub(super) fn ask_passkeys_state(&mut self, id: TabId) {
        if !self.passkeys.asked && self.vault.wants_passkeys().is_none() {
            self.passkeys.asked = true;
            let _ = self.vault.gesture(id.get(), GestureWork::State);
        }
    }

    /// Pone o quita el gancho en todas las vistas si cambió lo que se sabe de la bóveda.
    pub(super) fn sync_passkeys(&mut self) {
        let on = self.vault_on() && self.vault.wants_passkeys() == Some(true);
        if on == self.passkeys.on {
            return;
        }
        self.passkeys.on = on;
        if !on {
            // La vista les contesta que sigan sin la bóveda.
            self.passkeys.asks.clear();
        }
        for (id, slot) in &self.slots {
            if let Slot::Ready(view) = slot {
                if on {
                    enable_in(view, *id, &self.mailbox);
                } else {
                    view.disable_passkeys();
                }
            }
        }
    }

    /// La pestaña dejó de verse: lo entregado y sin usar se quita.
    pub(super) fn passkey_hidden(&self, id: TabId) {
        if let Some(view) = self.ready_view(id).filter(|_| self.passkeys.on) {
            view.passkey_disarm_unused();
        }
    }

    /// Se entregó algo al motor: hay plazo para usarlo. Va en el temporizador de siempre.
    fn passkey_armed(&mut self) {
        self.passkeys.armed_until = Some(Instant::now() + ARMED_TIME);
        self.memory_dirty = true;
    }

    /// Quita lo entregado que venció. Devuelve cuánto falta, si queda algo.
    pub(super) fn passkey_timers(&mut self, now: Instant) -> Option<Duration> {
        let left = self.passkeys.armed_until?.saturating_duration_since(now);
        if !left.is_zero() {
            return Some(left);
        }
        self.passkeys.armed_until = None;
        for slot in self.slots.values() {
            if let Slot::Ready(view) = slot {
                view.passkey_disarm_unused();
            }
        }
        None
    }

    pub(super) fn passkey_tab_closed(&mut self, id: TabId) {
        self.passkeys.forget(id);
        self.passkeys.denials.remove(&id);
    }

    /// Lo que la página de `tab` espera en el campo, si el campo es de su mismo sitio.
    pub(super) fn waiting_passkey(&self, tab: TabId, origin: &str) -> Option<PasskeyWant> {
        self.passkeys
            .asks
            .iter()
            .rev()
            .find(|ask| {
                ask.tab == tab
                    && ask.kind == Kind::Waiting
                    && passkey_host(origin, &ask.want.rp_id) == Some(ask.host.as_str())
            })
            .map(|ask| ask.want.clone())
    }

    /// La persona eligió una passkey en el panel junto al campo.
    pub(super) fn use_waiting_passkey(&mut self, tab: TabId, item: u64) {
        let ticket = self
            .passkeys
            .asks
            .iter()
            .rev()
            .find(|ask| ask.tab == tab && ask.kind == Kind::Waiting)
            .map(|ask| ask.ticket);
        if let Some(ticket) = ticket {
            self.take_passkey(ticket, item);
        }
    }

    pub(super) fn on_passkey_event(&mut self, tab: TabId, event: PasskeyEvent) {
        match event {
            PasskeyEvent::Use {
                id,
                origin,
                rp_id,
                allow,
                conditional,
            } => {
                let Some(host) = self.passkey_site(&origin, &rp_id) else {
                    return self.passkey_pass(tab, id);
                };
                let want = PasskeyWant { rp_id, allow };
                if conditional {
                    self.passkeys.push(tab, id, host, want, Kind::Waiting);
                } else if self.passkey_turn(tab, id, &host) {
                    let ticket = self.passkeys.push(tab, id, host, want, Kind::Use);
                    self.find_passkeys(ticket);
                }
            }
            PasskeyEvent::Create {
                id,
                origin,
                rp_id,
                user,
            } => {
                let Some(host) = self.passkey_site(&origin, &rp_id) else {
                    return self.passkey_pass(tab, id);
                };
                if self.passkey_turn(tab, id, &host) {
                    let want = PasskeyWant {
                        rp_id,
                        allow: Vec::new(),
                    };
                    let ticket = self.passkeys.push(tab, id, host, want, Kind::Create);
                    self.offer_to_create(ticket, &user);
                }
            }
            PasskeyEvent::Created { id, key } => self.on_passkey_created(tab, id, key),
            PasskeyEvent::Ended { id } => {
                self.passkeys
                    .asks
                    .retain(|ask| ask.tab != tab || ask.id != id);
            }
            PasskeyEvent::Gone => {
                self.passkeys.forget(tab);
            }
        }
    }

    /// El servidor de la página, si la bóveda puede atender lo que pide.
    fn passkey_site(&self, origin: &str, rp_id: &str) -> Option<String> {
        (self.passkeys.on && self.vault.wants_passkeys() == Some(true))
            .then(|| passkey_host(origin, rp_id))
            .flatten()
            .map(str::to_owned)
    }

    /// ¿Se le puede preguntar a la persona ahora? Si no, la página ya quedó contestada.
    fn passkey_turn(&mut self, tab: TabId, id: u32, host: &str) -> bool {
        let busy = self
            .passkeys
            .asks
            .iter()
            .any(|ask| ask.tab == tab && ask.kind != Kind::Waiting);
        let now = Instant::now();
        let denials = self.passkeys.denials.get(&tab);
        let enough = denials.is_some_and(|denials| denials.enough(host, now));
        let since = denials.and_then(|denials| denials.since_last(now));
        match turn(self.in_front(tab), busy, enough, since) {
            Turn::Ask => true,
            Turn::Pass => {
                self.passkey_pass(tab, id);
                false
            }
            Turn::Deny => {
                if let Some(view) = self.ready_view(tab) {
                    view.passkey_deny(id);
                }
                false
            }
        }
    }

    /// La pestaña está a la vista y su ventana al frente: la persona está mirando esa página.
    fn in_front(&self, tab: TabId) -> bool {
        self.strip.active_id() == Some(tab)
            && !self.window.is_minimized()
            && self.window.is_foreground()
    }

    pub(super) fn ready_view(&self, tab: TabId) -> Option<&WebView> {
        match self.slots.get(&tab) {
            Some(Slot::Ready(view)) => Some(view),
            _ => None,
        }
    }

    fn passkey_pass(&self, tab: TabId, id: u32) {
        if let Some(view) = self.ready_view(tab) {
            view.passkey_pass(id);
        }
    }

    /// El pedido sigue sin la bóveda.
    fn pass_ask(&mut self, ticket: u32) {
        if let Some(ask) = self.passkeys.take(ticket) {
            self.passkey_pass(ask.tab, ask.id);
        }
    }

    /// Cierra un pedido con un no. El que espera en el campo no se cierra: sigue esperando.
    fn deny_ask(&mut self, ticket: u32) {
        let Some(ask) = self.passkeys.ask(ticket) else {
            return;
        };
        if ask.kind == Kind::Waiting {
            ask.phase = Phase::Idle;
            return;
        }
        let Some(ask) = self.passkeys.take(ticket) else {
            return;
        };
        if let Some(view) = self.ready_view(ask.tab) {
            match ask.phase {
                // La página está dentro del motor: se entera al quitarle el autenticador.
                Phase::Creating => view.passkey_disarm(),
                Phase::Saving => view.passkey_saved(ask.id, false),
                _ => view.passkey_deny(ask.id),
            }
        }
    }

    /// Pregunta a la persona. `true` si aceptó; si no, la página ya quedó contestada.
    fn ask_person(&mut self, ticket: u32, dialog: &PageDialog) -> bool {
        let Some((tab, host)) = (self.passkeys.ask(ticket)).map(|ask| (ask.tab, ask.host.clone()))
        else {
            return false;
        };
        if !self.in_front(tab) {
            self.deny_ask(ticket);
            return false;
        }
        let answer = self.window.show_page_dialog(dialog);
        self.with_active_view(|view| view.focus());
        match answer {
            PageAnswer::Accepted(_) => {
                if let Some(denials) = self.passkeys.denials.get_mut(&tab) {
                    denials.forgive(&host);
                }
                return true;
            }
            PageAnswer::Extra => {
                self.note_denial(ticket);
                self.pass_ask(ticket);
            }
            PageAnswer::Cancelled => self.refuse_ask(ticket),
        }
        false
    }

    /// Anota que la persona no quiso usar la bóveda para ese pedido.
    fn note_denial(&mut self, ticket: u32) {
        let Some((tab, host)) = (self.passkeys.ask(ticket)).map(|ask| (ask.tab, ask.host.clone()))
        else {
            return;
        };
        let denials = self.passkeys.denials.entry(tab).or_default();
        denials.add(&host, Instant::now());
    }

    /// La persona no quiso.
    fn refuse_ask(&mut self, ticket: u32) {
        self.note_denial(ticket);
        self.deny_ask(ticket);
    }

    /// Manda un trabajo del pedido al hilo de la bóveda; si no cabe, la página recibe un no.
    fn passkey_work(&mut self, ticket: u32, phase: Phase, work: GestureWork) {
        let Some(ask) = self.passkeys.ask(ticket) else {
            return;
        };
        ask.phase = phase;
        let tab = ask.tab.get();
        if !self.vault.gesture(tab, work) {
            self.deny_ask(ticket);
        }
    }

    /// Busca las passkeys de un pedido, o pide abrir la bóveda.
    fn find_passkeys(&mut self, ticket: u32) {
        if !self.vault.is_open() {
            return self.offer_to_open(ticket);
        }
        if let Some(ask) = self.passkeys.ask(ticket) {
            let want = ask.want.clone();
            let work = GestureWork::PasskeyFind { ticket, want };
            self.passkey_work(ticket, Phase::Working, work);
        }
    }

    fn offer_to_open(&mut self, ticket: u32) {
        let Some(ask) = self.passkeys.ask(ticket) else {
            return;
        };
        let dialog = locked_dialog(&ask.host);
        if self.ask_person(ticket, &dialog) {
            self.unlock_ask(ticket);
        }
    }

    fn unlock_ask(&mut self, ticket: u32) {
        if let Some(ask) = self.passkeys.ask(ticket) {
            ask.phase = Phase::Unlocking;
            let tab = ask.tab;
            self.unlock_for_passkey(tab, ticket);
        }
    }

    /// La bóveda se abrió para este pedido.
    pub(super) fn resume_passkey(&mut self, ticket: u32) {
        let Some(ask) = self.passkeys.ask(ticket) else {
            return;
        };
        ask.accepted = true;
        ask.phase = Phase::Idle;
        match ask.kind {
            Kind::Create => self.start_creating(ticket),
            Kind::Use | Kind::Waiting => self.find_passkeys(ticket),
        }
    }

    /// Los pedidos que esperaban un desbloqueo que ya no está en curso reciben su no.
    pub(super) fn settle_passkeys(&mut self) {
        let current = self.unlocking_passkey();
        let lost: Vec<u32> = self
            .passkeys
            .asks
            .iter()
            .filter(|ask| ask.phase == Phase::Unlocking && Some(ask.ticket) != current)
            .map(|ask| ask.ticket)
            .collect();
        for ticket in lost {
            let waiting = (self.passkeys.ask(ticket)).is_some_and(|ask| ask.kind == Kind::Waiting);
            if !waiting {
                self.note_denial(ticket);
            }
            self.deny_ask(ticket);
        }
    }

    /// La bóveda se bloqueó: nada queda armado en ninguna página. Lo que se está guardando termina
    /// solo.
    pub(super) fn passkeys_locked(&mut self) {
        let stopped: Vec<u32> = self
            .passkeys
            .asks
            .iter()
            .filter(|ask| !matches!(ask.phase, Phase::Idle | Phase::Saving))
            .map(|ask| ask.ticket)
            .collect();
        for ticket in stopped {
            self.deny_ask(ticket);
        }
        if !self.passkeys.on {
            return;
        }
        for (id, slot) in &self.slots {
            let saving =
                (self.passkeys.asks.iter()).any(|ask| ask.tab == *id && ask.phase == Phase::Saving);
            if let Slot::Ready(view) = slot
                && !saving
            {
                view.passkey_disarm();
            }
        }
    }

    /// Terminó un trabajo de la bóveda para un pedido.
    pub(super) fn on_passkey_step(&mut self, ticket: u32, step: PasskeyStep) {
        match step {
            PasskeyStep::Found { door, choices } => self.on_passkeys_found(ticket, door, &choices),
            PasskeyStep::Take(key) => {
                if !self.vault.is_open() {
                    return self.deny_ask(ticket);
                }
                let Some(ask) = self.passkeys.take(ticket) else {
                    return;
                };
                if let Some(view) = self.ready_view(ask.tab) {
                    log::info!("passkeys: entrega una al motor");
                    view.passkey_use(ask.id, key);
                }
                self.passkey_armed();
            }
            PasskeyStep::Known(ids) => {
                if !self.vault.is_open() {
                    return self.deny_ask(ticket);
                }
                let Some(ask) = self.passkeys.ask(ticket) else {
                    return;
                };
                ask.phase = Phase::Creating;
                let (tab, id, rp_id) = (ask.tab, ask.id, ask.want.rp_id.clone());
                if let Some(view) = self.ready_view(tab) {
                    view.passkey_create(id, &rp_id, ids);
                }
                self.passkey_armed();
            }
            PasskeyStep::Saved => {
                if let Some(ask) = self.passkeys.take(ticket)
                    && let Some(view) = self.ready_view(ask.tab)
                {
                    log::info!("passkeys: guardada en la bóveda");
                    view.passkey_saved(ask.id, true);
                }
            }
            PasskeyStep::Failed => {
                let saving = self
                    .passkeys
                    .ask(ticket)
                    .is_some_and(|ask| ask.phase == Phase::Saving);
                self.deny_ask(ticket);
                if saving {
                    notify(SAVE_FAILED_TEXT);
                }
            }
        }
    }

    fn on_passkeys_found(&mut self, ticket: u32, door: Door, choices: &[PasskeyChoice]) {
        let Some(ask) = self.passkeys.ask(ticket) else {
            return;
        };
        ask.phase = Phase::Idle;
        let (tab, accepted, host) = (ask.tab, ask.accepted, ask.host.clone());
        match (door, choices) {
            (Door::Locked, _) if accepted => self.deny_ask(ticket),
            (Door::Locked, _) => self.offer_to_open(ticket),
            (Door::Missing | Door::Off, _) | (Door::Open, []) => self.pass_ask(ticket),
            (Door::Open, [only]) => {
                let item = only.id;
                if accepted || self.ask_person(ticket, &use_dialog(&host, &only.name)) {
                    self.take_passkey(ticket, item);
                }
            }
            (Door::Open, many) => {
                if self.strip.active_id() != Some(tab) {
                    return self.deny_ask(ticket);
                }
                let entries = vault_gesture::passkey_menu(&host, many);
                match self.window.pick_passkey_menu(&entries) {
                    Some(PASSKEY_WINDOWS) => {
                        self.note_denial(ticket);
                        self.pass_ask(ticket);
                    }
                    Some(command) => match many.get(command.wrapping_sub(1)) {
                        Some(choice) => self.take_passkey(ticket, choice.id),
                        None => self.deny_ask(ticket),
                    },
                    None => self.refuse_ask(ticket),
                }
            }
        }
    }

    /// Pide al hilo la passkey que la persona eligió.
    fn take_passkey(&mut self, ticket: u32, item: u64) {
        if let Some(ask) = self.passkeys.ask(ticket) {
            let want = ask.want.clone();
            let work = GestureWork::PasskeyTake { ticket, item, want };
            self.passkey_work(ticket, Phase::Working, work);
        }
    }

    fn offer_to_create(&mut self, ticket: u32, user: &str) {
        let open = self.vault.is_open();
        let Some(ask) = self.passkeys.ask(ticket) else {
            return;
        };
        let dialog = create_dialog(&ask.host, user, !open);
        if !self.ask_person(ticket, &dialog) {
            return;
        }
        if open {
            self.start_creating(ticket);
        } else {
            self.unlock_ask(ticket);
        }
    }

    fn start_creating(&mut self, ticket: u32) {
        if let Some(ask) = self.passkeys.ask(ticket) {
            let rp_id = ask.want.rp_id.clone();
            let work = GestureWork::PasskeyKnown { ticket, rp_id };
            self.passkey_work(ticket, Phase::Working, work);
        }
    }

    /// El motor creó la passkey: se guarda antes de que el sitio la reciba.
    fn on_passkey_created(&mut self, tab: TabId, id: u32, key: PasskeyKey) {
        let ticket = self
            .passkeys
            .asks
            .iter()
            .find(|ask| {
                ask.tab == tab
                    && ask.id == id
                    && ask.phase == Phase::Creating
                    && ask.want.rp_id == key.rp_id
            })
            .map(|ask| ask.ticket);
        match ticket {
            Some(ticket) if self.vault.is_open() => {
                let work = GestureWork::PasskeySave { ticket, key };
                self.passkey_work(ticket, Phase::Saving, work);
            }
            _ => {
                if let Some(view) = self.ready_view(tab) {
                    view.passkey_saved(id, false);
                }
                notify(SAVE_FAILED_TEXT);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_sites_that_own_the_passkey_count() {
        assert_eq!(
            passkey_host("https://acceso.ejemplo.com", "ejemplo.com"),
            Some("acceso.ejemplo.com")
        );
        assert_eq!(
            passkey_host("https://ejemplo.com:8443", "ejemplo.com"),
            Some("ejemplo.com")
        );
        for (origin, rp) in [
            ("http://ejemplo.com", "ejemplo.com"),
            ("http://localhost:8080", "localhost"),
            ("https://ejemplo.com", "acceso.ejemplo.com"),
            ("https://malejemplo.com", "ejemplo.com"),
            ("https://ejemplo.com", "otro.com"),
            ("https://10.0.0.4", "10.0.0.4"),
            ("https://[::1]", "ejemplo.com"),
            ("", "ejemplo.com"),
        ] {
            assert_eq!(passkey_host(origin, rp), None, "{origin} {rp}");
        }
    }

    #[test]
    fn a_page_cannot_insist() {
        let long = Some(Duration::from_secs(5));
        assert_eq!(turn(true, false, false, None), Turn::Ask);
        assert_eq!(turn(true, false, false, long), Turn::Ask);
        // Fuera de la vista o tras varias negativas, la página sigue como siempre.
        assert_eq!(turn(false, false, false, None), Turn::Pass);
        assert_eq!(turn(true, false, true, long), Turn::Pass);
        // Dos a la vez o demasiado seguidas: no.
        assert_eq!(turn(true, true, false, long), Turn::Deny);
        assert_eq!(
            turn(true, false, false, Some(Duration::from_millis(300))),
            Turn::Deny
        );
    }

    #[test]
    fn denials_are_per_site_and_per_tab_and_are_forgotten() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut denials = Denials::default();
        assert_eq!(denials.since_last(at(0)), None);
        for s in 0..3 {
            assert!(!denials.enough("a.test", at(s)));
            denials.add("a.test", at(s));
        }
        assert!(denials.enough("a.test", at(3)));
        assert!(!denials.enough("b.test", at(3)));
        assert_eq!(denials.since_last(at(5)), Some(Duration::from_secs(3)));
        // Cambiar de nombre no sirve: la pestaña tiene su tope, y la lista no crece.
        for i in 0..20 {
            denials.add(&format!("{i}.a.test"), at(4));
        }
        assert!(denials.enough("otro.test", at(5)));
        assert_eq!(denials.0.len(), MAX_TAB_DENIALS);
        // Se olvidan con el tiempo.
        let later = at(4) + DENIAL_MEMORY;
        assert!(!denials.enough("a.test", later));
        denials.add("a.test", later);
        assert_eq!(denials.0.len(), 1);
        denials.forgive("a.test");
        assert!(denials.0.is_empty());
    }

    #[test]
    fn the_questions_name_the_site_and_are_our_own() {
        let dialogs = [
            use_dialog("a.test", "ana\n\nOTRO SITIO\u{202e}"),
            locked_dialog("a.test"),
            create_dialog("a.test", "", true),
            create_dialog("a.test", &"x".repeat(500), false),
        ];
        for dialog in &dialogs {
            assert!(dialog.own && dialog.fields.is_empty());
            assert!(dialog.message.starts_with("a.test "));
            assert!(dialog.timeout.is_some() && dialog.cancel.is_some());
            assert!(dialog.message.len() < 260, "{}", dialog.message.len());
        }
        // Lo que escribió la página va en una sola línea y sin marcas de dirección.
        assert!(dialogs[0].message.ends_with("Cuenta: ana  OTRO SITIO"));
        assert!(dialogs[2].message.contains("Primero se abre la bóveda"));
    }

    #[test]
    fn asks_are_found_by_ticket_and_forgotten_by_tab() {
        let mut strip = tn_tabs::TabStrip::new();
        let mut open = || strip.open("", tn_tabs::OpenPosition::End, true);
        let (a, b) = (open(), open());
        let mut state = PasskeyState::default();
        let want = || PasskeyWant {
            rp_id: "a.test".to_owned(),
            allow: Vec::new(),
        };
        let one = state.push(a, 7, "a.test".to_owned(), want(), Kind::Use);
        let two = state.push(b, 7, "a.test".to_owned(), want(), Kind::Waiting);
        assert_ne!(one, two);
        state.forget(a);
        assert!(state.ask(one).is_none() && state.ask(two).is_some());
        assert_eq!(state.take(two).map(|ask| ask.tab), Some(b));
        assert!(state.asks.is_empty());
    }
}

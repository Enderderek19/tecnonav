//! Avisos push de las páginas (1.15.0): une el gancho de cada vista (`tn_webview::push`) con el
//! servicio de la persona (`push_service`).
//!
//! - `subscribe()`: solo si el sitio tiene el permiso de notificaciones guardado en el perfil
//!   (el gancho de la página lo pide antes, con el panel de permisos de siempre).
//! - Un push que llega se entrega al trabajador de servicio del sitio por la vista de la pestaña
//!   activa (todas las vistas comparten el perfil del motor), uno a la vez y con plazo. Lo que
//!   el trabajador pida con `showNotification` sale como aviso de Windows; el clic abre la
//!   dirección del aviso (o el sitio) en una pestaña.
//! - Ventanas privadas y con Tor: sin push.

use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};

use tn_tabs::TabId;
use tn_webview::{PermissionKind, PushAsk, PushNotice, PushRequest, SitePermission, WebView};

use super::{App, AppEvent, Mailbox, Slot};
use crate::push_service::{PageError, PushJob, PushNews, PushService};

/// Plazo de una entrega (arranque del trabajador, su código y el aviso).
const DELIVERY_LIMIT: Duration = Duration::from_secs(25);
/// Pushes en espera de entrega; los que pasen se descartan.
const MAX_QUEUE: usize = 50;

pub(super) struct PushFlow {
    service: PushService,
    queue: VecDeque<Incoming>,
    busy: Option<Busy>,
}

impl PushFlow {
    pub(super) fn new(service: PushService) -> Self {
        Self {
            service,
            queue: VecDeque::new(),
            busy: None,
        }
    }
}

pub struct Incoming {
    origin: String,
    scope: String,
    data: String,
}

struct Busy {
    tab: TabId,
    since: Instant,
}

/// Un paso del flujo push.
pub enum PushStep {
    /// Pedido de una página.
    Request(TabId, PushRequest),
    /// Se leyó el permiso del sitio para un `subscribe()`.
    Allowed {
        tab: TabId,
        request: PushRequest,
        allowed: bool,
    },
    /// Respuesta del servicio a un pedido.
    Reply {
        tab: TabId,
        id: u32,
        result: Result<Option<String>, PageError>,
    },
    /// Se leyó el permiso del sitio antes de entregarle un push.
    Checked {
        tab: TabId,
        incoming: Incoming,
        allowed: bool,
    },
    /// Terminó una entrega.
    Delivered {
        tab: TabId,
        origin: String,
        scope: String,
        result: Result<Vec<PushNotice>, String>,
    },
}

impl PushStep {
    pub(super) fn tab(&self) -> TabId {
        match self {
            Self::Request(tab, _)
            | Self::Allowed { tab, .. }
            | Self::Reply { tab, .. }
            | Self::Checked { tab, .. }
            | Self::Delivered { tab, .. } => *tab,
        }
    }
}

/// ¿El perfil tiene guardado «Permitir» en notificaciones para `origin`?
fn notifications_allowed(list: &[SitePermission], origin: &str) -> bool {
    list.iter().any(|p| {
        p.kind == PermissionKind::Notifications
            && p.allowed
            && p.origin
                .trim_end_matches('/')
                .trim_end_matches(":443")
                .eq_ignore_ascii_case(origin)
    })
}

/// Dirección que abre el clic en un aviso: la del aviso si es web, resuelta contra el sitio; si
/// no trae, el alcance del trabajador.
fn click_target(url: &str, origin: &str, scope: &str) -> String {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        url.to_owned()
    } else if url.starts_with("//") || url.is_empty() || lower.contains(':') {
        // Sin dirección, o con otro esquema (`javascript:`, `data:`...): el sitio.
        scope.to_owned()
    } else if url.starts_with('/') {
        format!("{origin}{url}")
    } else {
        format!("{scope}{url}")
    }
}

/// Nombre del sitio para el aviso (`intranet.ejemplo.com`).
fn site_name(origin: &str) -> &str {
    origin.split_once("://").map_or(origin, |(_, host)| host)
}

/// Lee los permisos guardados del perfil y deja en la cola el evento que arme `done` con ellos
/// (lista vacía si no se pudieron leer).
fn check_permission(
    view: &WebView,
    mailbox: &Mailbox,
    done: impl FnOnce(&[SitePermission]) -> AppEvent + 'static,
) {
    let slot = Rc::new(RefCell::new(Some(done)));
    let pending = Rc::clone(&slot);
    let posted = mailbox.clone();
    let asked = view.site_permissions(move |result| {
        if let Some(done) = pending.borrow_mut().take() {
            posted.post(done(&result.unwrap_or_default()));
        }
    });
    if asked.is_err()
        && let Some(done) = slot.borrow_mut().take()
    {
        mailbox.post(done(&[]));
    }
}

impl App {
    /// Vista recién creada: el gancho de push en las páginas (no en ventanas privadas).
    pub(super) fn push_for_view(&self, id: TabId, view: &WebView) {
        let Some(push) = &self.push else {
            return;
        };
        let mailbox = self.mailbox.clone();
        let early = push.service.early_origins();
        let enabled = view.enable_push(
            move |request| {
                mailbox.post(AppEvent::Push(PushStep::Request(id, request)));
            },
            early,
        );
        if enabled.is_err() {
            log::warn!("push: no se pudo poner el gancho en una pestaña");
        }
    }

    pub(super) fn on_push_step(&mut self, step: PushStep) {
        match step {
            PushStep::Request(tab, request) => self.on_push_request(tab, request),
            PushStep::Allowed {
                tab,
                request,
                allowed,
            } => {
                let PushAsk::Subscribe { server_key } = request.ask.clone() else {
                    return;
                };
                if !allowed {
                    if let Some(view) = self.ready_view(tab) {
                        view.push_reply(
                            request.id,
                            None,
                            Some(("NotAllowedError", "Registration failed - permission denied")),
                        );
                    }
                    return;
                }
                if let Some(flow) = &self.push {
                    flow.service.request(
                        tab,
                        request.id,
                        request.origin,
                        request.scope,
                        PushJob::Subscribe { server_key },
                    );
                }
            }
            PushStep::Reply { tab, id, result } => {
                if let Some(view) = self.ready_view(tab) {
                    match &result {
                        Ok(json) => view.push_reply(id, json.as_deref(), None),
                        Err((name, message)) => view.push_reply(id, None, Some((name, message))),
                    }
                }
            }
            PushStep::Checked {
                tab,
                incoming,
                allowed,
            } => self.on_push_checked(tab, incoming, allowed),
            PushStep::Delivered {
                tab: _,
                origin,
                scope,
                result,
            } => {
                if let Some(flow) = self.push.as_mut() {
                    flow.busy = None;
                }
                match result {
                    Ok(notices) => self.show_push_notices(&origin, &scope, &notices),
                    Err(reason) => log::warn!("push: no se pudo entregar: {reason}"),
                }
                self.pump_push();
            }
        }
    }

    fn on_push_request(&mut self, tab: TabId, request: PushRequest) {
        let Some(flow) = &self.push else {
            return;
        };
        let job = match &request.ask {
            PushAsk::Get => PushJob::Get,
            PushAsk::Unsubscribe => PushJob::Unsubscribe,
            PushAsk::Subscribe { .. } => {
                // Antes de crear nada: el sitio tiene que tener el permiso guardado.
                let Some(view) = self.ready_view(tab) else {
                    return;
                };
                let origin = request.origin.clone();
                check_permission(view, &self.mailbox, move |list| {
                    let allowed = notifications_allowed(list, &origin);
                    AppEvent::Push(PushStep::Allowed {
                        tab,
                        request,
                        allowed,
                    })
                });
                return;
            }
        };
        flow.service
            .request(tab, request.id, request.origin, request.scope, job);
    }

    /// Lee lo que llegó del servicio push. Va en cada repaso.
    pub(super) fn poll_push(&mut self) {
        let Some(flow) = self.push.as_mut() else {
            return;
        };
        let mut clicked = Vec::new();
        for news in flow.service.poll() {
            match news {
                PushNews::Reply { tab, id, result } => {
                    self.mailbox
                        .post(AppEvent::Push(PushStep::Reply { tab, id, result }));
                }
                PushNews::Message {
                    origin,
                    scope,
                    data,
                } => {
                    if flow.queue.len() < MAX_QUEUE {
                        flow.queue.push_back(Incoming {
                            origin,
                            scope,
                            data,
                        });
                    } else {
                        log::warn!("push: cola llena; se descarta un mensaje");
                    }
                }
                PushNews::Clicked(url) => clicked.push(url),
            }
        }
        for url in clicked {
            self.open_tab(&url, None, self.context);
            self.window.bring_to_front();
        }
        self.pump_push();
    }

    /// Vista para entregar: la de la pestaña activa de esta ventana, o cualquiera lista.
    fn push_view_tab(&self) -> Option<TabId> {
        let active = self.strip.active_id();
        if let Some(id) = active
            && matches!(self.slots.get(&id), Some(Slot::Ready(_)))
        {
            return Some(id);
        }
        self.slots
            .iter()
            .find(|(_, slot)| matches!(slot, Slot::Ready(_)))
            .map(|(id, _)| *id)
    }

    /// Entrega el siguiente push si no hay otro en curso; corta el que se pasó del plazo.
    fn pump_push(&mut self) {
        let Some(flow) = self.push.as_mut() else {
            return;
        };
        if let Some(busy) = &flow.busy {
            if busy.since.elapsed() < DELIVERY_LIMIT {
                return;
            }
            let tab = busy.tab;
            flow.busy = None;
            log::warn!("push: la entrega se pasó del plazo");
            if let Some(view) = self.ready_view(tab) {
                // Cierra la entrega; su `Delivered` llega con error y vuelve aquí.
                view.cancel_push();
            }
            return;
        }
        let Some(tab) = self.push_view_tab() else {
            return;
        };
        let Some(flow) = self.push.as_mut() else {
            return;
        };
        let Some(incoming) = flow.queue.pop_front() else {
            return;
        };
        flow.busy = Some(Busy {
            tab,
            since: Instant::now(),
        });
        // El plazo va en el temporizador de siempre (ver `next_push_deadline`).
        self.memory_dirty = true;
        let Some(view) = self.ready_view(tab) else {
            return;
        };
        check_permission(view, &self.mailbox, move |list| {
            let allowed = notifications_allowed(list, &incoming.origin);
            AppEvent::Push(PushStep::Checked {
                tab,
                incoming,
                allowed,
            })
        });
    }

    fn on_push_checked(&mut self, tab: TabId, incoming: Incoming, allowed: bool) {
        if !allowed {
            // Sin permiso (lo quitó la persona): no se entrega.
            if let Some(flow) = self.push.as_mut() {
                flow.busy = None;
            }
            self.pump_push();
            return;
        }
        let Some(view) = self.ready_view(tab) else {
            if let Some(flow) = self.push.as_mut() {
                flow.busy = None;
                flow.queue.push_front(incoming);
            }
            return;
        };
        // Una pestaña suspendida no corre nada: se despierta para entregar.
        if view.resume().is_err() {
            log::warn!("push: no se pudo despertar la pestaña");
        }
        let mailbox = self.mailbox.clone();
        let Incoming {
            origin,
            scope,
            data,
        } = incoming;
        let scope_back = scope.clone();
        view.deliver_push(&scope, &data, move |result| {
            mailbox.post(AppEvent::Push(PushStep::Delivered {
                tab,
                origin,
                scope: scope_back,
                result,
            }));
        });
    }

    fn show_push_notices(&self, origin: &str, scope: &str, notices: &[PushNotice]) {
        let Some(flow) = &self.push else {
            return;
        };
        for notice in notices {
            let target = click_target(&notice.url, origin, scope);
            let click = flow.service.click_sender();
            let shown =
                tn_shell::show_toast(&notice.title, &notice.body, site_name(origin), move || {
                    click(target.clone());
                });
            if let Err(err) = shown {
                log::warn!("push: Windows no mostró el aviso: {err}");
            }
        }
    }

    /// Lo que falta para que venza el plazo de la entrega en curso.
    pub(super) fn next_push_deadline(&mut self) -> Option<Duration> {
        let since = self.push.as_ref()?.busy.as_ref()?.since;
        let left = DELIVERY_LIMIT.saturating_sub(since.elapsed());
        if left.is_zero() {
            self.pump_push();
            return None;
        }
        Some(left + Duration::from_millis(100))
    }

    /// Se borraron los datos de un sitio o su permiso: sus suscripciones también.
    pub(super) fn forget_push_origin(&self, origin: &str) {
        if let Some(flow) = &self.push {
            flow.service.forget_origin(origin.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_targets_stay_on_the_web() {
        let o = "https://intra.ejemplo";
        let s = "https://intra.ejemplo/app/";
        assert_eq!(
            click_target("https://otro.ejemplo/x", o, s),
            "https://otro.ejemplo/x"
        );
        assert_eq!(
            click_target("/bandeja?id=3", o, s),
            "https://intra.ejemplo/bandeja?id=3"
        );
        assert_eq!(
            click_target("tareas", o, s),
            "https://intra.ejemplo/app/tareas"
        );
        assert_eq!(click_target("", o, s), s);
        assert_eq!(click_target("javascript:alert(1)", o, s), s);
        assert_eq!(click_target("//malo.ejemplo", o, s), s);
    }

    #[test]
    fn permission_must_be_saved_as_allowed() {
        let list = vec![
            SitePermission {
                origin: "https://intra.ejemplo/".to_owned(),
                kind: PermissionKind::Notifications,
                allowed: true,
            },
            SitePermission {
                origin: "https://otro.ejemplo".to_owned(),
                kind: PermissionKind::Notifications,
                allowed: false,
            },
        ];
        assert!(notifications_allowed(&list, "https://intra.ejemplo"));
        assert!(!notifications_allowed(&list, "https://otro.ejemplo"));
        assert!(!notifications_allowed(&list, "https://nuevo.ejemplo"));
        assert_eq!(site_name("https://intra.ejemplo"), "intra.ejemplo");
    }
}

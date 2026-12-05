//! Permisos que la persona ya contestó en un sitio y borrado de datos de navegación.
//!
//! El motor guarda las respuestas («permitir», «bloquear») en cada perfil; aquí solo se leen y se
//! cambian, siempre por una acción de la persona: el panel del escudo (el sitio a la vista) o la
//! página de ajustes (todos los del perfil). El borrado de caché y cookies también lo hace el
//! motor, en el perfil de la pestaña que lo pide; el historial lo borra la base (`store_worker`).
//!
//! Todo es asíncrono: el motor contesta en el hilo de interfaz y el cierre solo deja un evento en
//! el buzón. Los registros no llevan sitios ni permisos (regla 6).

use std::{cell::Cell, rc::Rc};

use tn_pages::{
    ClearRange, InternalPage, PageMessage, PageReply, PermissionChoice, PermissionKindRow,
    PermissionRow,
};
use tn_shell::PermissionLine;
use tn_tabs::TabId;
use tn_webview::{PermissionKind, SitePermission};

use super::{App, AppEvent, Slot};
use crate::{
    address, store_worker,
    store_worker::{PageJob, PageTicket},
};

/// Filas que se muestran en Ajustes, como máximo.
const MAX_ROWS: usize = 500;

/// Lo que contestó el motor.
pub enum SiteEvent {
    /// Respuestas guardadas, para el panel del escudo de la pestaña.
    Panel(TabId, Vec<SitePermission>),
    /// Respuestas guardadas, para la página de ajustes de la pestaña.
    Listed(TabId, Vec<SitePermission>),
    /// Terminó de cambiar una respuesta desde el panel del escudo.
    Changed {
        tab: TabId,
        kind: PermissionKind,
        allowed: bool,
        done: bool,
    },
    /// Terminó de fijar respuestas desde la página de ajustes (`true`: todas quedaron).
    Saved(TabId, bool),
    /// El motor terminó de borrar lo suyo: queda el historial, si lo pidieron.
    Cleared {
        tab: TabId,
        page: InternalPage,
        request: PageMessage,
        done: bool,
    },
}

impl SiteEvent {
    /// Pestaña del evento.
    pub(super) fn tab(&self) -> TabId {
        match self {
            Self::Panel(tab, _) | Self::Listed(tab, _) | Self::Saved(tab, _) => *tab,
            Self::Changed { tab, .. } | Self::Cleared { tab, .. } => *tab,
        }
    }
}

/// Origen de una dirección web, sin puerto si es el de siempre: `https://sitio.com`.
fn origin(url: &str) -> Option<String> {
    let host = address::site_host(url)?;
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or(rest);
    let after_host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
        .get(host.len()..)
        .unwrap_or_default();
    let port = after_host.strip_prefix(':').unwrap_or_default();
    let usual = if scheme == "http" { "80" } else { "443" };
    Some(if port.is_empty() || port == usual {
        format!("{scheme}://{host}")
    } else {
        format!("{scheme}://{host}:{port}")
    })
}

/// Respuestas guardadas que son del sitio de `url`.
fn of_site(url: &str, all: Vec<SitePermission>) -> Vec<SitePermission> {
    let Some(site) = origin(url) else {
        return Vec::new();
    };
    all.into_iter()
        .filter(|row| row.kind.asks_person() && origin(&row.origin).as_deref() == Some(&site))
        .collect()
}

/// Todos los permisos que se pueden fijar por sitio, para el desglose de los ajustes.
fn kinds() -> Vec<PermissionKindRow> {
    PermissionKind::SETTABLE
        .iter()
        .filter_map(|kind| {
            Some(PermissionKindRow {
                permiso: kind.code()?.to_owned(),
                nombre: kind.name().to_owned(),
                detalle: kind.sentence().to_owned(),
            })
        })
        .collect()
}

/// Filas para la página de ajustes, por sitio y luego por permiso.
fn rows(mut all: Vec<SitePermission>) -> Vec<PermissionRow> {
    all.retain(|row| row.kind.asks_person());
    all.sort_by(|a, b| (a.origin.as_str(), a.kind.name()).cmp(&(b.origin.as_str(), b.kind.name())));
    all.truncate(MAX_ROWS);
    all.into_iter()
        .filter_map(|row| {
            Some(PermissionRow {
                permiso: row.kind.code()?.to_owned(),
                nombre: row.kind.name().to_owned(),
                permitido: row.allowed,
                origen: row.origin,
            })
        })
        .collect()
}

/// Desde cuándo se borra, en segundos desde 1970. `None`: todo.
fn since(range: ClearRange, now_ms: i64) -> Option<f64> {
    let back_ms: i64 = match range {
        ClearRange::Hour => 3_600_000,
        ClearRange::Day => 24 * 3_600_000,
        ClearRange::Week => 7 * 24 * 3_600_000,
        ClearRange::All => return None,
    };
    Some((now_ms - back_ms).max(0) as f64 / 1000.0)
}

/// Aviso tras cambiar una respuesta desde el panel del escudo.
fn changed_text(kind: PermissionKind, allowed: bool) -> String {
    let name = kind.name();
    if allowed {
        format!("{name}: permitido en este sitio. Recargue la página para usarlo.")
    } else {
        format!("{name}: bloqueado en este sitio.")
    }
}

impl App {
    /// Un paso de los permisos o del borrado de datos.
    pub(super) fn on_site_event(&mut self, event: SiteEvent) {
        match event {
            SiteEvent::Panel(tab, all) => {
                let Some(url) = self.strip.get(tab).map(|tab| tab.url().to_owned()) else {
                    return;
                };
                self.site_permissions = Some((tab, of_site(&url, all)));
                self.refresh_shield();
            }
            SiteEvent::Listed(tab, all) => self.page_replies.push((
                tab,
                InternalPage::Settings,
                PageReply::Permissions {
                    entradas: rows(all),
                    clases: kinds(),
                },
            )),
            SiteEvent::Changed {
                tab,
                kind,
                allowed,
                done,
            } => {
                if !done {
                    self.window
                        .flash("No se pudo cambiar el permiso. Intente de nuevo.");
                } else if self.strip.active_id() == Some(tab) {
                    self.window.flash(&changed_text(kind, allowed));
                }
            }
            SiteEvent::Saved(tab, true) => self.list_site_permissions(tab),
            // La lista vuelve a pedirse para que cada selector muestre lo que de verdad quedó.
            SiteEvent::Saved(tab, false) => {
                self.page_replies.push((
                    tab,
                    InternalPage::Settings,
                    PageReply::Failed {
                        mensaje: "No se pudo cambiar el permiso. Intente de nuevo.".into(),
                    },
                ));
                self.list_site_permissions(tab);
            }
            SiteEvent::Cleared {
                tab,
                page,
                request,
                done,
            } => self.finish_clear(tab, page, request, done),
        }
    }

    /// Permisos contestados en el sitio de la pestaña activa, para el panel del escudo.
    pub(super) fn panel_permissions(&self) -> Vec<PermissionLine> {
        let Some((tab, list)) = &self.site_permissions else {
            return Vec::new();
        };
        if self.strip.active_id() != Some(*tab) {
            return Vec::new();
        }
        // Si la pestaña ya navegó a otro sitio, esas filas no son de lo que se ve.
        let shown = self.strip.get(*tab).and_then(|tab| origin(tab.url()));
        if list.first().is_some_and(|row| origin(&row.origin) != shown) {
            return Vec::new();
        }
        list.iter()
            .map(|row| PermissionLine {
                name: row.kind.name(),
                allowed: row.allowed,
            })
            .collect()
    }

    /// Pide los permisos contestados para el panel del escudo, que ya está abierto: se completa
    /// cuando el motor contesta.
    pub(super) fn ask_panel_permissions(&mut self) {
        self.site_permissions = None;
        let Some(tab) = self.strip.active_id() else {
            return;
        };
        let Some(Slot::Ready(view)) = self.slots.get(&tab) else {
            return;
        };
        let mailbox = self.mailbox.clone();
        // Si el motor no sabe listarlos, el panel queda sin ese bloque.
        let _ = view.site_permissions(move |result| {
            if let Ok(list) = result {
                mailbox.post(AppEvent::Site(SiteEvent::Panel(tab, list)));
            }
        });
    }

    /// Botón de una fila de permiso en el panel del escudo: pasa de bloqueado a permitido o al
    /// revés.
    pub(super) fn toggle_site_permission(&mut self, index: usize) {
        let Some((tab, list)) = self.site_permissions.take() else {
            return;
        };
        let (Some(row), Some(Slot::Ready(view))) = (list.get(index), self.slots.get(&tab)) else {
            return;
        };
        if self.strip.active_id() != Some(tab) {
            return;
        }
        // Solo el sitio que la pestaña muestra ahora: pudo navegar con el panel abierto.
        let shown = self.strip.get(tab).and_then(|tab| origin(tab.url()));
        if shown.is_none() || shown != origin(&row.origin) {
            self.window
                .flash("El sitio cambió. Abra el panel otra vez.");
            return;
        }
        let (kind, allowed) = (row.kind, !row.allowed);
        // Sin permiso de notificaciones el sitio pierde sus suscripciones push (como en Chrome).
        if kind == PermissionKind::Notifications
            && !allowed
            && let Some(site) = origin(&row.origin)
        {
            self.forget_push_origin(&site);
        }
        let mailbox = self.mailbox.clone();
        let started = view.set_site_permission(&row.origin, kind, Some(allowed), move |result| {
            mailbox.post(AppEvent::Site(SiteEvent::Changed {
                tab,
                kind,
                allowed,
                done: result.is_ok(),
            }));
        });
        if started.is_err() {
            self.window
                .flash("No se pudo cambiar el permiso. Intente de nuevo.");
        }
    }

    /// La página de ajustes pide la lista de permisos contestados.
    pub(super) fn list_site_permissions(&mut self, tab: TabId) {
        let mailbox = self.mailbox.clone();
        let asked = match self.slots.get(&tab) {
            Some(Slot::Ready(view)) => view
                .site_permissions(move |result| {
                    mailbox.post(AppEvent::Site(SiteEvent::Listed(
                        tab,
                        result.unwrap_or_default(),
                    )));
                })
                .is_ok(),
            _ => false,
        };
        if !asked {
            self.page_replies.push((
                tab,
                InternalPage::Settings,
                PageReply::Permissions {
                    entradas: Vec::new(),
                    clases: kinds(),
                },
            ));
        }
    }

    /// La página de ajustes fija la respuesta de uno o varios permisos de un sitio. Cuando el
    /// motor termina con todos, la página recibe la lista nueva.
    pub(super) fn set_site_permissions(
        &mut self,
        tab: TabId,
        site: &str,
        codes: &[String],
        choice: PermissionChoice,
    ) {
        // La página manda un origen: solo vale uno de los que el motor puede haber guardado, y
        // solo permisos que se administran desde Ajustes.
        let known = origin(site).is_some() || site.starts_with("file://");
        let kinds: Vec<PermissionKind> = codes
            .iter()
            .filter_map(|code| PermissionKind::from_code(code))
            .filter(|kind| known && PermissionKind::SETTABLE.contains(kind))
            .collect();
        let allowed = match choice {
            PermissionChoice::Ask => None,
            PermissionChoice::Allow => Some(true),
            PermissionChoice::Block => Some(false),
        };
        if allowed != Some(true)
            && kinds.contains(&PermissionKind::Notifications)
            && let Some(site) = origin(site)
        {
            self.forget_push_origin(&site);
        }
        let Some(Slot::Ready(view)) = self.slots.get(&tab) else {
            self.mailbox
                .post(AppEvent::Site(SiteEvent::Saved(tab, false)));
            return;
        };
        if kinds.is_empty() || kinds.len() != codes.len() {
            self.mailbox
                .post(AppEvent::Site(SiteEvent::Saved(tab, false)));
            return;
        }
        // Una sola respuesta a la página cuando el motor contestó todas.
        let pending = Rc::new(Cell::new(kinds.len()));
        let all_ok = Rc::new(Cell::new(true));
        for kind in kinds {
            let (mailbox, pending, all_ok) =
                (self.mailbox.clone(), pending.clone(), all_ok.clone());
            let finish = move |ok: bool| {
                all_ok.set(all_ok.get() && ok);
                pending.set(pending.get().saturating_sub(1));
                if pending.get() == 0 {
                    mailbox.post(AppEvent::Site(SiteEvent::Saved(tab, all_ok.get())));
                }
            };
            // Si el pedido no sale, el motor nunca llama al manejador: se cuenta aquí.
            let on_done = finish.clone();
            let started = view
                .set_site_permission(site, kind, allowed, move |result| on_done(result.is_ok()));
            if started.is_err() {
                finish(false);
            }
        }
    }

    /// «Borrar datos de navegación»: primero lo del motor (caché y cookies del perfil de la
    /// pestaña) y después el historial. Así el «listo» a la página llega cuando todo terminó.
    pub(super) fn clear_browsing_data(
        &mut self,
        tab: TabId,
        page: InternalPage,
        request: PageMessage,
    ) {
        let PageMessage::DataClear {
            rango,
            cache,
            cookies,
            ..
        } = request
        else {
            return;
        };
        if !cache && !cookies {
            self.finish_clear(tab, page, request, true);
            return;
        }
        let mailbox = self.mailbox.clone();
        let from = since(rango, store_worker::now_ms());
        let pending = request.clone();
        let started = match self.slots.get(&tab) {
            Some(Slot::Ready(view)) => view
                .clear_browsing_data(cache, cookies, from, move |result| {
                    mailbox.post(AppEvent::Site(SiteEvent::Cleared {
                        tab,
                        page,
                        request: pending,
                        done: result.is_ok(),
                    }));
                })
                .is_ok(),
            _ => false,
        };
        if !started {
            self.finish_clear(tab, page, request, false);
        }
    }

    /// El motor terminó: falta el historial, si se pidió, y contestar a la página.
    fn finish_clear(&mut self, tab: TabId, page: InternalPage, request: PageMessage, done: bool) {
        if !done {
            log::warn!("no se pudieron borrar los datos de navegación del motor");
            self.page_replies.push((
                tab,
                page,
                PageReply::Failed {
                    mensaje: "No se pudieron borrar los datos. Intente de nuevo.".into(),
                },
            ));
            return;
        }
        let history = match &request {
            PageMessage::DataClear {
                historial: true,
                rango,
                ..
            } => Some(*rango),
            _ => None,
        };
        if let Some(range) = history {
            let from = since(range, store_worker::now_ms());
            self.forget_finished_downloads(from.map_or(i64::MIN, |secs| (secs * 1000.0) as i64));
            self.store.page_job(
                PageTicket {
                    tab: tab.get(),
                    page,
                },
                PageJob::Page(request),
            );
        } else {
            self.page_replies.push((tab, page, PageReply::Done));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(origin: &str, kind: PermissionKind, allowed: bool) -> SitePermission {
        SitePermission {
            origin: origin.into(),
            kind,
            allowed,
        }
    }

    #[test]
    fn an_origin_is_scheme_host_and_unusual_port() {
        for (url, expected) in [
            ("https://sitio.test/a?b#c", "https://sitio.test"),
            ("https://sitio.test:443/", "https://sitio.test"),
            ("http://sitio.test:80", "http://sitio.test"),
            ("http://sitio.test:8080/x", "http://sitio.test:8080"),
            ("HTTPS://Sitio.Test/", "https://sitio.test"),
            ("https://ana@sitio.test/", "https://sitio.test"),
            ("http://[::1]:3000/x", "http://[::1]:3000"),
        ] {
            assert_eq!(origin(url).as_deref(), Some(expected), "{url}");
        }
        assert_eq!(origin("tecnonav://ajustes"), None);
        assert_eq!(origin("about:blank"), None);
    }

    #[test]
    fn the_panel_shows_only_this_site_and_only_what_asks() {
        let all = vec![
            row("https://sitio.test", PermissionKind::Camera, false),
            row("https://sitio.test:443", PermissionKind::Geolocation, true),
            row("http://sitio.test", PermissionKind::Microphone, true),
            row("https://sitio.test.malo.test", PermissionKind::Camera, true),
            row(
                "https://sitio.test",
                PermissionKind::PersistentStorage,
                true,
            ),
        ];
        let found = of_site("https://sitio.test/sala/1", all);
        let kinds: Vec<PermissionKind> = found.iter().map(|row| row.kind).collect();
        assert_eq!(kinds, [PermissionKind::Camera, PermissionKind::Geolocation]);
    }

    #[test]
    fn the_breakdown_lists_every_settable_permission_once() {
        let list = kinds();
        assert_eq!(list.len(), PermissionKind::SETTABLE.len());
        assert_eq!(list[0].permiso, "ubicacion");
        assert!(
            list.iter()
                .all(|k| !k.nombre.is_empty() && !k.detalle.is_empty())
        );
        assert!(!list.iter().any(|k| k.permiso == "almacenamiento"));
        let mut codes: Vec<&str> = list.iter().map(|k| k.permiso.as_str()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), list.len());
    }

    #[test]
    fn settings_rows_are_ordered_by_site_and_permission() {
        let list = rows(vec![
            row("https://b.test", PermissionKind::Camera, true),
            row("https://a.test", PermissionKind::Geolocation, false),
            row("https://a.test", PermissionKind::Camera, true),
        ]);
        let seen: Vec<(&str, &str)> = list
            .iter()
            .map(|row| (row.origen.as_str(), row.permiso.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("https://a.test", "camara"),
                ("https://a.test", "ubicacion"),
                ("https://b.test", "camara"),
            ]
        );
    }

    #[test]
    fn the_range_becomes_a_start_time() {
        let now = 1_000_000_000_000;
        assert_eq!(since(ClearRange::All, now), None);
        assert_eq!(since(ClearRange::Hour, now), Some(999_996_400.0));
        assert_eq!(since(ClearRange::Day, now), Some(999_913_600.0));
        assert_eq!(since(ClearRange::Week, now), Some(999_395_200.0));
        assert_eq!(since(ClearRange::Week, 5), Some(0.0));
    }
}

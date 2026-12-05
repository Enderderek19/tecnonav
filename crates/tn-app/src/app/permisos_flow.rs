//! Permisos que piden las páginas: el aviso propio anclado bajo la barra de direcciones.
//!
//! Reglas: nada se concede sin un clic en "Permitir". Solo la pestaña activa puede mostrar el
//! aviso; la petición de una pestaña en segundo plano se niega esta vez (sin recordarlo), y la
//! página puede volver a pedir cuando esté a la vista. Si la pestaña pide varios permisos a la
//! vez (micrófono y cámara) se juntan en un solo aviso, una línea cada uno; un permiso repetido
//! o uno más allá del máximo de líneas se niega esta vez. Cambiar de pestaña, cerrarla o
//! empezar a navegar cierra el aviso y niega lo pendiente esta vez. El guardado permanente no
//! pasa por el aviso: se concede esta vez sin preguntar (`PermissionKind::asks_person`).
//!
//! Ventanas emergentes (1.15.3): la que la página abre sin un clic de la persona (por ejemplo
//! después de una consulta, como ADRES) ya no se bloquea en silencio. Si el sitio tiene permiso,
//! se abre; si no, la petición del motor queda en espera y el mismo aviso pregunta. «Permitir» la
//! abre y guarda el sitio; «Bloquear» la suelta y no vuelve a preguntar en ese sitio hasta cerrar
//! el navegador (así un error se arregla reabriendo); cerrar el aviso la suelta solo esta vez.
//! Soltar la petición sin entregarla la bloquea (`NewWindowRequest`).

use tn_shell::{PermissionChoice, PermissionPrompt};
use tn_tabs::{DEFAULT_CONTEXT, Tab, TabId};
use tn_webview::{NewWindowRequest, PermissionKind, PermissionRequest, PermissionResponder};

use super::App;
use crate::settings;

/// Línea del aviso para una ventana emergente.
pub(super) const POPUP_LINE: &str = "Abrir ventanas emergentes";

/// Máximo de permisos juntos en un aviso (el aviso no muestra más líneas).
const MAX_PENDING: usize = 4;

/// Permisos de una pestaña a la espera de la respuesta de la persona.
pub(super) struct PendingPermission {
    tab: TabId,
    host: String,
    items: Vec<(PermissionKind, PermissionResponder)>,
    /// Ventana emergente que espera la respuesta (como mucho una: otra igual se bloquea).
    popup: Option<NewWindowRequest>,
}

impl PendingPermission {
    fn prompt(&self) -> PermissionPrompt {
        let mut prompt = prompt_for(
            &self.host,
            &self.items.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(),
        );
        if self.popup.is_some() {
            prompt.lines.insert(0, POPUP_LINE.to_owned());
        }
        prompt
    }
}

/// Contenido del aviso: el host y una línea por permiso, sin repetir.
pub(super) fn prompt_for(host: &str, kinds: &[PermissionKind]) -> PermissionPrompt {
    let mut lines: Vec<String> = Vec::new();
    for kind in kinds {
        let line = kind.sentence();
        if !lines.iter().any(|l| l == line) {
            lines.push(line.to_owned());
        }
    }
    PermissionPrompt {
        host: host.to_owned(),
        lines,
    }
}

/// ¿Cabe `kind` en un aviso que ya trae `current`? Un permiso repetido o uno que pasa del
/// máximo no cabe.
pub(super) fn fits(current: &[PermissionKind], kind: PermissionKind) -> bool {
    current.len() < MAX_PENDING && !current.contains(&kind)
}

impl App {
    /// Una página pidió un permiso (ver las reglas del módulo). Al salir sin guardar la
    /// petición, esta se suelta y se niega esta vez.
    pub(super) fn on_permission_requested(
        &mut self,
        id: TabId,
        is_active: bool,
        request: PermissionRequest,
    ) {
        let PermissionRequest {
            kind,
            host,
            responder,
            ..
        } = request;
        // Lo que no da acceso a nada nuevo se concede sin aviso, también en segundo plano.
        if !kind.asks_person() {
            responder.grant_once();
            return;
        }
        if !is_active {
            return;
        }
        match self.permission.as_mut() {
            Some(pending) if pending.tab == id && pending.host == host => {
                let current: Vec<PermissionKind> =
                    pending.items.iter().map(|(kind, _)| *kind).collect();
                if !fits(&current, kind) {
                    return;
                }
                pending.items.push((kind, responder));
            }
            // Otra pestaña u otro sitio con un aviso abierto: no se apilan.
            Some(_) => return,
            None => {
                self.permission = Some(PendingPermission {
                    tab: id,
                    host,
                    items: vec![(kind, responder)],
                    popup: None,
                });
            }
        }
        let Some(pending) = self.permission.as_ref() else {
            return;
        };
        if !self.window.show_permission(pending.prompt()) {
            // No se pudo mostrar (pantalla completa, selector): se niega esta vez.
            self.permission = None;
        }
    }

    /// La página de la pestaña `id` abre una ventana emergente sin un clic de la persona (ver
    /// las reglas del módulo). Al salir sin guardar la petición, esta se suelta y se bloquea.
    pub(super) fn on_popup_requested(
        &mut self,
        id: TabId,
        is_active: bool,
        request: NewWindowRequest,
    ) {
        let Some(tab) = self.strip.get(id) else {
            return;
        };
        let host = tn_webview::host_of(tab.url());
        let context = tab.context();
        if host.is_empty() || self.popup_blocked.contains(&host) {
            log::info!("ventana emergente sin acción del usuario: bloqueada");
            return;
        }
        if self.popup_hosts.contains(&host) {
            self.open_tab("", Some(request), context);
            return;
        }
        if !is_active {
            log::info!("ventana emergente de una pestaña en segundo plano: bloqueada");
            return;
        }
        match self.permission.as_mut() {
            Some(pending) if pending.tab == id && pending.host == host => {
                if pending.popup.is_some() {
                    return;
                }
                pending.popup = Some(request);
            }
            // Otra pestaña u otro sitio con un aviso abierto: no se apilan.
            Some(_) => return,
            None => {
                self.permission = Some(PendingPermission {
                    tab: id,
                    host,
                    items: Vec::new(),
                    popup: Some(request),
                });
            }
        }
        let Some(pending) = self.permission.as_ref() else {
            return;
        };
        if !self.window.show_permission(pending.prompt()) {
            self.permission = None;
        }
    }

    /// La persona respondió el aviso (que ya se cerró).
    pub(super) fn on_permission_answered(&mut self, choice: PermissionChoice) {
        let Some(pending) = self.permission.take() else {
            return;
        };
        if let Some(request) = pending.popup {
            match choice {
                PermissionChoice::Allow => {
                    self.popup_hosts.insert(pending.host.clone());
                    settings::save_in_background(
                        self.paths.persona_settings.clone(),
                        settings::Change::PopupSites(self.popup_hosts.clone()),
                    );
                    let context = self
                        .strip
                        .get(pending.tab)
                        .map_or(DEFAULT_CONTEXT, Tab::context);
                    log::info!("ventana emergente permitida por la persona");
                    self.open_tab("", Some(request), context);
                }
                PermissionChoice::Block => {
                    self.popup_blocked.insert(pending.host.clone());
                }
                PermissionChoice::Dismiss => {}
            }
        }
        for (_, responder) in pending.items {
            match choice {
                PermissionChoice::Allow => responder.allow(),
                PermissionChoice::Block => responder.block(),
                PermissionChoice::Dismiss => responder.dismiss(),
            }
        }
    }

    /// Cierra el aviso y niega esta vez lo pendiente, si lo hay.
    pub(super) fn cancel_permission(&mut self) {
        if self.permission.take().is_some() {
            self.window.hide_permission();
        }
    }

    /// El aviso solo vale para la pestaña activa: si cambió o se cerró, se cancela.
    pub(super) fn sync_permission(&mut self) {
        let stale = self
            .permission
            .as_ref()
            .is_some_and(|pending| self.strip.active_id() != Some(pending.tab));
        if stale {
            self.cancel_permission();
        }
    }

    /// La pestaña `id` llegó a `url`: si es otro sitio que el que pidió, el aviso pendiente
    /// ya no vale. Cubre la navegación que empieza con la carga ya en marcha (redirección o
    /// enlace antes de terminar de cargar), que no vuelve a avisar `LoadingChanged(true)`.
    pub(super) fn cancel_permission_if_left(&mut self, id: TabId, url: &str) {
        let left = self
            .permission
            .as_ref()
            .is_some_and(|pending| pending.tab == id && pending.host != tn_webview::host_of(url));
        if left {
            self.cancel_permission();
        }
    }

    /// La pestaña `id` empezó a navegar: sus permisos pendientes ya no valen.
    pub(super) fn cancel_permission_for(&mut self, id: TabId) {
        if self
            .permission
            .as_ref()
            .is_some_and(|pending| pending.tab == id)
        {
            self.cancel_permission();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_has_one_spanish_line_per_permission() {
        let prompt = prompt_for(
            "meet.google.com",
            &[PermissionKind::Microphone, PermissionKind::Camera],
        );
        assert_eq!(prompt.host, "meet.google.com");
        assert_eq!(prompt.lines, ["Usar su micrófono", "Usar su cámara"]);
    }

    #[test]
    fn prompt_texts_for_notifications_and_idle() {
        let prompt = prompt_for("mail.google.com", &[PermissionKind::Notifications]);
        assert_eq!(prompt.lines, ["Mostrarle notificaciones"]);
        let prompt = prompt_for("mail.google.com", &[PermissionKind::Sensors]);
        assert_eq!(prompt.lines, ["Saber cuándo está usando este equipo"]);
    }

    #[test]
    fn prompt_does_not_repeat_lines() {
        let prompt = prompt_for("a.com", &[PermissionKind::Camera, PermissionKind::Camera]);
        assert_eq!(prompt.lines.len(), 1);
    }

    #[test]
    fn repeated_or_excess_permissions_do_not_fit() {
        assert!(fits(&[], PermissionKind::Camera));
        assert!(fits(&[PermissionKind::Camera], PermissionKind::Microphone));
        assert!(!fits(&[PermissionKind::Camera], PermissionKind::Camera));
        let full = [
            PermissionKind::Camera,
            PermissionKind::Microphone,
            PermissionKind::Geolocation,
            PermissionKind::Notifications,
        ];
        assert!(!fits(&full, PermissionKind::Sensors));
    }
}

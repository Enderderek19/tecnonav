//! Modo nocturno de las páginas: qué direcciones lo llevan y cuándo se pone o se quita en cada
//! vista. El oscurecido es del motor (`tn_webview::WebView::set_night`); aquí solo se decide.
//! Las páginas internas traen el suyo: se les pide, sin tocarlas.

use tn_tabs::TabId;
use tn_webview::WebView;

use super::{App, PAGE_BACKGROUND, Slot};
use crate::{address, settings, shield};

/// Fondo de una vista en modo nocturno mientras la página no pinta: el mismo del motor.
const NIGHT_BACKGROUND: u32 = 0x12_12_12;

/// ¿Es una página web, interna o un archivo que se pueda ver en modo nocturno? Una pestaña sin
/// dirección es la de nueva pestaña.
fn can_darken(url: &str) -> bool {
    let scheme = url.split(':').next().unwrap_or_default();
    url.is_empty()
        || ["http", "https", "file"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known))
}

impl App {
    fn wants_night(&self, url: &str) -> bool {
        self.night_pages
            && can_darken(url)
            && (shield::is_internal(url)
                || !address::site_host(url).is_some_and(|host| self.day_hosts.contains(&host)))
    }

    /// Deja la vista como pide la dirección. No hace nada si ya estaba así.
    pub(super) fn night_for_view(&self, view: &WebView, url: &str) {
        let on = self.wants_night(url);
        match view.set_night(on) {
            Ok(true) => {
                let color = if on {
                    NIGHT_BACKGROUND
                } else {
                    PAGE_BACKGROUND
                };
                if let Err(err) = view.set_background(color) {
                    log::warn!("no se pudo fijar el fondo de la vista: {err}");
                }
            }
            Ok(false) => {}
            Err(err) => log::warn!("no se pudo cambiar el modo nocturno de la página: {err}"),
        }
    }

    /// La pestaña cambió de página.
    pub(super) fn apply_night(&self, id: TabId, url: &str) {
        if let Some(Slot::Ready(view)) = self.slots.get(&id) {
            self.night_for_view(view, url);
        }
    }

    /// Pone al día todas las vistas listas, de todas las ventanas.
    fn apply_night_everywhere(&self) {
        for (id, slot) in &self.slots {
            let tab = self
                .strip
                .get(*id)
                .or_else(|| self.parked.iter().find_map(|w| w.strip.get(*id)));
            if let (Slot::Ready(view), Some(tab)) = (slot, tab) {
                self.night_for_view(view, tab.url());
            }
        }
    }

    /// Enciende o apaga el modo nocturno de las páginas y guarda la preferencia.
    pub(super) fn set_night_pages(&mut self, on: bool) {
        if self.night_pages == on {
            return;
        }
        self.night_pages = on;
        self.apply_night_everywhere();
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::NightPages(on),
        );
        self.refresh_settings_pages();
    }

    /// Sitio de la pestaña activa: ¿se ve en modo nocturno? `None` si no es un sitio.
    pub(super) fn active_night_site(&self) -> Option<bool> {
        let host = self.active_shield_host()?;
        Some(!self.day_hosts.contains(&host))
    }

    /// Quita o devuelve el modo nocturno en el sitio de la pestaña activa. Con el modo apagado
    /// no hay nada que quitar.
    pub(super) fn toggle_night_site(&mut self) {
        if !self.night_pages {
            return;
        }
        let Some(host) = self.active_shield_host() else {
            return;
        };
        if !self.day_hosts.remove(&host) {
            self.day_hosts.insert(host);
        }
        self.save_day_hosts();
    }

    /// Aplica y guarda la lista de sitios que se ven como son.
    pub(super) fn save_day_hosts(&self) {
        self.apply_night_everywhere();
        settings::save_in_background(
            self.paths.persona_settings.clone(),
            settings::Change::DaySites(self.day_hosts.clone()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_and_files_are_darkened() {
        for url in [
            "https://ejemplo.com/",
            "HTTP://ejemplo.com",
            "file:///C:/a.html",
        ] {
            assert!(can_darken(url), "{url}");
        }
        for url in ["about:blank", "tecnonav://ajustes", "data:text/html,x"] {
            assert!(!can_darken(url), "{url}");
        }
        assert!(can_darken(tn_pages::SETTINGS_URL) && can_darken(""));
    }
}

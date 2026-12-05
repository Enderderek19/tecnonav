//! Menú principal (botón de tres puntos): traduce lo elegido ([`MainMenuChoice`]) a acciones de
//! la aplicación.
//!
//! Descargas, imprimir, buscar y zoom pasan por la misma orden que su atajo (`on_command`), así
//! el menú y el teclado hacen exactamente lo mismo. Nada de aquí escribe direcciones ni títulos
//! en el registro.

use tn_shell::MainMenuChoice;

use super::{App, Command, Slot};

/// Porcentaje entero de un factor de zoom (1.0 = 100 %).
pub(super) fn percent_of(factor: f64) -> u32 {
    (factor * 100.0).round().max(0.0) as u32
}

impl App {
    /// Zoom de la pestaña activa en porcentaje; `None` si no tiene vista lista.
    fn active_zoom_percent(&self) -> Option<u32> {
        let id = self.strip.active_id()?;
        match self.slots.get(&id) {
            Some(Slot::Ready(view)) => view.zoom().ok().map(percent_of),
            _ => None,
        }
    }

    /// Clic en el botón de tres puntos: muestra el menú y aplica lo elegido.
    pub(super) fn on_main_menu(&mut self) {
        let zoom = self.active_zoom_percent();
        let passwords = self.vault_on();
        let Some(choice) = self.window.pick_main_menu(
            self.can_open_window(),
            zoom,
            passwords,
            self.night_pages,
            self.active_night_site(),
        ) else {
            return;
        };
        match choice {
            MainMenuChoice::NewTab => self.on_command(Command::NewTab),
            MainMenuChoice::NewWindow => self.on_command(Command::NewWindow),
            MainMenuChoice::NewPrivateWindow => self.on_command(Command::NewPrivateWindow),
            MainMenuChoice::NewTorWindow => self.on_command(Command::NewTorWindow),
            MainMenuChoice::ReopenClosedTab => self.on_command(Command::ReopenClosedTab),
            MainMenuChoice::History => self.on_command(Command::OpenHistory),
            MainMenuChoice::Downloads => self.on_command(Command::ToggleDownloads),
            MainMenuChoice::Bookmarks => self.on_command(Command::OpenBookmarks),
            MainMenuChoice::Passwords => self.on_command(Command::OpenPasswords),
            MainMenuChoice::ZoomOut => self.on_command(Command::ZoomOut),
            MainMenuChoice::ZoomReset => self.on_command(Command::ZoomReset),
            MainMenuChoice::ZoomIn => self.on_command(Command::ZoomIn),
            MainMenuChoice::NightPages => self.on_command(Command::ToggleNightPages),
            MainMenuChoice::NightSite => self.on_command(Command::ToggleNightSite),
            MainMenuChoice::Print => self.on_command(Command::Print),
            MainMenuChoice::Find => self.on_command(Command::Find),
            MainMenuChoice::Settings => self.on_command(Command::OpenSettings),
            MainMenuChoice::Help => self.on_command(Command::OpenHelp),
            MainMenuChoice::About => tn_shell::show_notice(
                "Acerca de TECNO NAV",
                &format!(
                    "TECNO NAV {}\nNavegador de TECNOSOFTT para Windows.",
                    env!("CARGO_PKG_VERSION")
                ),
            ),
            MainMenuChoice::Quit => self.quit_all(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_rounds_the_factor() {
        assert_eq!(percent_of(1.0), 100);
        assert_eq!(percent_of(1.1), 110);
        assert_eq!(percent_of(0.6666666), 67);
        assert_eq!(percent_of(-1.0), 0);
    }
}

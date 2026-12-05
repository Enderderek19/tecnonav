//! Atajos de teclado: de una tecla con modificadores a una orden del navegador.
//!
//! Lógica pura. La usan por igual las teclas que llegan con el foco en la interfaz
//! (`tn-shell`) y las que llegan con el foco dentro de la página (`tn-webview`).

/// Orden del navegador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    NewTab,
    CloseTab,
    FocusAddress,
    NextTab,
    PreviousTab,
    /// Pestaña por posición, base 0.
    SelectTab(usize),
    LastTab,
    Reload,
    Back,
    Forward,
    ToggleFullscreen,
    /// Abre la página de historial (Ctrl+H).
    OpenHistory,
    /// Abre la página de marcadores (Ctrl+Shift+O).
    OpenBookmarks,
    /// Abre la página de ajustes (Ctrl+,).
    OpenSettings,
    /// Guarda la página de la pestaña activa en los marcadores (Ctrl+D).
    BookmarkPage,
    /// Ctrl+Shift+D: guarda todas las pestañas en una carpeta de marcadores.
    SaveAllTabs,
    /// Muestra u oculta la barra de marcadores (Ctrl+Shift+B).
    ToggleBookmarksBar,
    /// Ctrl+Shift+T: reabre la última pestaña cerrada.
    ReopenClosedTab,
    /// Abre la página del gestor de contraseñas (Ctrl+Shift+L). Solo existe con el gestor
    /// encendido (función de cargo `boveda`); apagado, la tecla sigue su camino normal.
    OpenPasswords,
    /// Abre el menú de la llave del gestor de contraseñas para la página activa (Alt+Shift+L).
    /// Solo existe con el gestor encendido.
    OpenLoginMenu,
    /// Alt+Shift+D: enciende o apaga el modo nocturno de las páginas.
    ToggleNightPages,
    /// Alt+Shift+A: lo quita o lo devuelve en el sitio de la pestaña activa.
    ToggleNightSite,
    /// Ctrl+F: abre la barra de búsqueda en la página (o le da el foco si ya está abierta).
    Find,
    /// F3 o Ctrl+G: siguiente coincidencia (abre la barra si estaba cerrada).
    FindNext,
    /// Shift+F3 o Ctrl+Shift+G: coincidencia anterior.
    FindPrevious,
    /// Ctrl+más: acerca la página al siguiente paso de zoom.
    ZoomIn,
    /// Ctrl+menos: aleja la página al paso anterior de zoom.
    ZoomOut,
    /// Ctrl+0: zoom normal (100 %).
    ZoomReset,
    /// Abre o cierra el panel de descargas (Ctrl+J).
    ToggleDownloads,
    /// Abre la pantalla de impresión de la pestaña activa (Ctrl+P).
    Print,
    /// Ctrl+N: otra ventana del mismo perfil, con una pestaña nueva.
    NewWindow,
    /// Ctrl+Shift+N: ventana privada (no guarda nada de lo navegado).
    NewPrivateWindow,
    /// Alt+Shift+N: ventana privada con Tor (el sitio no ve la IP), como en Brave.
    NewTorWindow,
    /// F1: abre la página de ayuda.
    OpenHelp,
    /// Ctrl+Shift+Supr: abre "Borrar datos de navegación" (en la página de historial).
    ClearData,
}

// Códigos de tecla virtual de Windows.
const VK_TAB: u16 = 0x09;
pub const VK_ESCAPE: u16 = 0x1B;
const VK_PRIOR: u16 = 0x21; // Re Pág
const VK_NEXT: u16 = 0x22; // Av Pág
const VK_LEFT: u16 = 0x25;
const VK_RIGHT: u16 = 0x27;
const VK_DELETE: u16 = 0x2E; // Supr
const VK_1: u16 = 0x31;
const VK_8: u16 = 0x38;
const VK_9: u16 = 0x39;
const VK_A: u16 = 0x41;
const VK_B: u16 = 0x42;
const VK_D: u16 = 0x44;
const VK_H: u16 = 0x48;
const VK_L: u16 = 0x4C;
const VK_N: u16 = 0x4E;
const VK_J: u16 = 0x4A;
const VK_O: u16 = 0x4F;
const VK_P: u16 = 0x50;
const VK_R: u16 = 0x52;
const VK_T: u16 = 0x54;
const VK_W: u16 = 0x57;
const VK_F4: u16 = 0x73;
const VK_F5: u16 = 0x74;
const VK_F6: u16 = 0x75;
const VK_F11: u16 = 0x7A;
/// La coma (`,`), en cualquier distribución de teclado.
const VK_OEM_COMMA: u16 = 0xBC;
const VK_0: u16 = 0x30;
const VK_F: u16 = 0x46;
const VK_G: u16 = 0x47;
const VK_NUMPAD0: u16 = 0x60;
/// Más y menos del teclado numérico.
const VK_ADD: u16 = 0x6B;
const VK_SUBTRACT: u16 = 0x6D;
const VK_F3: u16 = 0x72;
const VK_F1: u16 = 0x70;
/// El signo más y el menos de la fila de letras (la tecla del más lleva Shift en algunas
/// distribuciones, por eso el zoom acepta Ctrl+Shift+más).
const VK_OEM_PLUS: u16 = 0xBB;
const VK_OEM_MINUS: u16 = 0xBD;

/// Orden que corresponde a la tecla, o `None` si la tecla no es un atajo del navegador
/// y debe seguir su camino normal (escritura, copiar, pegar, atajos de la página).
///
/// Ctrl y Alt a la vez nunca son atajo: esa combinación es AltGr en teclados en español
/// y se usa para escribir caracteres como `@`.
pub fn command_for(virtual_key: u16, ctrl: bool, shift: bool, alt: bool) -> Option<Command> {
    match (ctrl, shift, alt, virtual_key) {
        (true, false, false, VK_T) => Some(Command::NewTab),
        (true, false, false, VK_N) => Some(Command::NewWindow),
        (true, true, false, VK_N) => Some(Command::NewPrivateWindow),
        (false, true, true, VK_N) => Some(Command::NewTorWindow),
        (true, true, false, VK_T) => Some(Command::ReopenClosedTab),
        (true, false, false, VK_W | VK_F4) => Some(Command::CloseTab),
        (true, false, false, VK_L) | (false, false, true, VK_D) | (false, false, false, VK_F6) => {
            Some(Command::FocusAddress)
        }
        (true, false, false, VK_TAB | VK_NEXT) => Some(Command::NextTab),
        (true, true, false, VK_TAB) | (true, false, false, VK_PRIOR) => Some(Command::PreviousTab),
        (true, false, false, key @ VK_1..=VK_8) => {
            Some(Command::SelectTab(usize::from(key - VK_1)))
        }
        (true, false, false, VK_9) => Some(Command::LastTab),
        (true, _, false, VK_R) | (_, _, false, VK_F5) => Some(Command::Reload),
        (false, false, true, VK_LEFT) => Some(Command::Back),
        (false, false, true, VK_RIGHT) => Some(Command::Forward),
        (false, false, false, VK_F1) => Some(Command::OpenHelp),
        (true, true, false, VK_DELETE) => Some(Command::ClearData),
        (false, false, false, VK_F11) => Some(Command::ToggleFullscreen),
        (true, false, false, VK_H) => Some(Command::OpenHistory),
        (true, true, false, VK_O) => Some(Command::OpenBookmarks),
        (true, true, false, VK_B) => Some(Command::ToggleBookmarksBar),
        (true, false, false, VK_OEM_COMMA) => Some(Command::OpenSettings),
        (true, true, false, VK_L) if crate::vault_flow::vault_enabled() => {
            Some(Command::OpenPasswords)
        }
        (false, true, true, VK_L) if crate::vault_flow::vault_enabled() => {
            Some(Command::OpenLoginMenu)
        }
        (false, true, true, VK_D) => Some(Command::ToggleNightPages),
        (false, true, true, VK_A) => Some(Command::ToggleNightSite),
        (true, false, false, VK_F) => Some(Command::Find),
        (false, false, false, VK_F3) | (true, false, false, VK_G) => Some(Command::FindNext),
        (false, true, false, VK_F3) | (true, true, false, VK_G) => Some(Command::FindPrevious),
        (true, _, false, VK_OEM_PLUS | VK_ADD) => Some(Command::ZoomIn),
        (true, false, false, VK_OEM_MINUS | VK_SUBTRACT) => Some(Command::ZoomOut),
        (true, false, false, VK_0 | VK_NUMPAD0) => Some(Command::ZoomReset),
        (true, false, false, VK_J) => Some(Command::ToggleDownloads),
        (true, false, false, VK_P) => Some(Command::Print),
        (true, false, false, VK_D) => Some(Command::BookmarkPage),
        (true, true, false, VK_D) => Some(Command::SaveAllTabs),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: (bool, bool, bool) = (false, false, false);
    const CTRL: (bool, bool, bool) = (true, false, false);
    const CTRL_SHIFT: (bool, bool, bool) = (true, true, false);
    const ALT: (bool, bool, bool) = (false, false, true);
    const ALT_GR: (bool, bool, bool) = (true, false, true);

    fn press(key: u16, (ctrl, shift, alt): (bool, bool, bool)) -> Option<Command> {
        command_for(key, ctrl, shift, alt)
    }

    #[test]
    fn maps_tab_shortcuts() {
        assert_eq!(press(VK_T, CTRL), Some(Command::NewTab));
        assert_eq!(press(VK_W, CTRL), Some(Command::CloseTab));
        assert_eq!(press(VK_F4, CTRL), Some(Command::CloseTab));
        assert_eq!(press(VK_TAB, CTRL), Some(Command::NextTab));
        assert_eq!(press(VK_TAB, CTRL_SHIFT), Some(Command::PreviousTab));
        assert_eq!(press(VK_NEXT, CTRL), Some(Command::NextTab));
        assert_eq!(press(VK_PRIOR, CTRL), Some(Command::PreviousTab));
    }

    #[test]
    fn maps_the_new_window_shortcut() {
        assert_eq!(press(VK_N, CTRL), Some(Command::NewWindow));
        // Sin Ctrl se escribe; con Shift o con AltGr no es el atajo.
        assert_eq!(press(VK_N, NONE), None);
        assert_eq!(press(VK_N, CTRL_SHIFT), Some(Command::NewPrivateWindow));
        assert_eq!(
            press(VK_N, (false, true, true)),
            Some(Command::NewTorWindow)
        );
        assert_eq!(press(VK_N, ALT), None);
        assert_eq!(press(VK_N, ALT_GR), None);
    }

    #[test]
    fn maps_tab_positions() {
        assert_eq!(press(VK_1, CTRL), Some(Command::SelectTab(0)));
        assert_eq!(press(VK_8, CTRL), Some(Command::SelectTab(7)));
        assert_eq!(press(VK_9, CTRL), Some(Command::LastTab));
    }

    #[test]
    fn maps_reopen_closed_tab() {
        assert_eq!(press(VK_T, CTRL_SHIFT), Some(Command::ReopenClosedTab));
        assert_eq!(press(VK_T, ALT_GR), None);
        assert_eq!(press(VK_T, NONE), None);
    }

    #[test]
    fn maps_help_and_clear_data() {
        assert_eq!(press(VK_F1, NONE), Some(Command::OpenHelp));
        assert_eq!(press(VK_F1, CTRL), None);
        assert_eq!(press(VK_F1, ALT), None);
        assert_eq!(press(VK_DELETE, CTRL_SHIFT), Some(Command::ClearData));
        // Supr solo sigue borrando texto; Ctrl+Supr también; AltGr nunca es atajo.
        assert_eq!(press(VK_DELETE, NONE), None);
        assert_eq!(press(VK_DELETE, CTRL), None);
        assert_eq!(press(VK_DELETE, (true, true, true)), None);
    }

    #[test]
    fn maps_downloads_and_print() {
        assert_eq!(press(VK_J, CTRL), Some(Command::ToggleDownloads));
        assert_eq!(press(VK_P, CTRL), Some(Command::Print));
        // Sin Ctrl, con Shift o con AltGr (que escribe caracteres) no son atajos.
        assert_eq!(press(VK_J, NONE), None);
        assert_eq!(press(VK_P, NONE), None);
        assert_eq!(press(VK_J, CTRL_SHIFT), None);
        assert_eq!(press(VK_P, CTRL_SHIFT), None);
        assert_eq!(press(VK_J, ALT_GR), None);
        assert_eq!(press(VK_P, ALT_GR), None);
    }

    #[test]
    fn maps_navigation_shortcuts() {
        assert_eq!(press(VK_L, CTRL), Some(Command::FocusAddress));
        assert_eq!(press(VK_D, ALT), Some(Command::FocusAddress));
        assert_eq!(press(VK_F6, NONE), Some(Command::FocusAddress));
        assert_eq!(press(VK_R, CTRL), Some(Command::Reload));
        assert_eq!(press(VK_R, CTRL_SHIFT), Some(Command::Reload));
        assert_eq!(press(VK_F5, NONE), Some(Command::Reload));
        assert_eq!(press(VK_F5, CTRL), Some(Command::Reload));
        assert_eq!(press(VK_LEFT, ALT), Some(Command::Back));
        assert_eq!(press(VK_RIGHT, ALT), Some(Command::Forward));
        assert_eq!(press(VK_F11, NONE), Some(Command::ToggleFullscreen));
    }

    #[test]
    fn maps_history_and_bookmark_shortcuts() {
        assert_eq!(press(VK_H, CTRL), Some(Command::OpenHistory));
        assert_eq!(press(VK_O, CTRL_SHIFT), Some(Command::OpenBookmarks));
        assert_eq!(press(VK_D, CTRL), Some(Command::BookmarkPage));
        assert_eq!(press(VK_D, CTRL_SHIFT), Some(Command::SaveAllTabs));
        assert_eq!(press(VK_B, CTRL_SHIFT), Some(Command::ToggleBookmarksBar));
        // Ctrl+O sin Shift es de la página (abrir archivo), no del navegador.
        assert_eq!(press(VK_O, CTRL), None);
        // Ctrl+B sin Shift es de la página (negrita), no del navegador.
        assert_eq!(press(VK_B, CTRL), None);
        assert_eq!(press(VK_H, NONE), None);
        assert_eq!(press(VK_H, ALT_GR), None);
    }

    #[test]
    fn maps_night_mode_shortcuts() {
        const ALT_SHIFT: (bool, bool, bool) = (false, true, true);
        assert_eq!(press(VK_D, ALT_SHIFT), Some(Command::ToggleNightPages));
        assert_eq!(press(VK_A, ALT_SHIFT), Some(Command::ToggleNightSite));
        // Alt+D sigue siendo la barra de direcciones; Alt+A y Ctrl+A son de la página.
        assert_eq!(press(VK_D, ALT), Some(Command::FocusAddress));
        assert_eq!(press(VK_A, ALT), None);
        assert_eq!(press(VK_A, CTRL), None);
    }

    #[test]
    fn the_passwords_shortcut_exists_only_with_the_vault_on() {
        let got = press(VK_L, CTRL_SHIFT);
        if crate::vault_flow::vault_enabled() {
            assert_eq!(got, Some(Command::OpenPasswords));
        } else {
            // Apagado, Ctrl+Shift+L sigue su camino normal (la página decide).
            assert_eq!(got, None);
        }
        // Ctrl+L sigue siendo la barra de direcciones; con AltGr nunca es atajo.
        assert_eq!(press(VK_L, CTRL), Some(Command::FocusAddress));
        assert_eq!(press(VK_L, ALT_GR), None);
    }

    #[test]
    fn the_login_menu_shortcut_exists_only_with_the_vault_on() {
        const ALT_SHIFT: (bool, bool, bool) = (false, true, true);
        let got = press(VK_L, ALT_SHIFT);
        if crate::vault_flow::vault_enabled() {
            assert_eq!(got, Some(Command::OpenLoginMenu));
        } else {
            assert_eq!(got, None);
        }
        // No pisa a los vecinos: Alt+L, Ctrl+Alt+Shift+L (AltGr) y Shift+L siguen su camino.
        assert_eq!(press(VK_L, ALT), None);
        assert_eq!(press(VK_L, (true, true, true)), None);
        assert_eq!(press(VK_L, (false, true, false)), None);
    }

    #[test]
    fn maps_the_find_shortcuts() {
        assert_eq!(press(VK_F, CTRL), Some(Command::Find));
        assert_eq!(press(VK_F3, NONE), Some(Command::FindNext));
        assert_eq!(press(VK_G, CTRL), Some(Command::FindNext));
        assert_eq!(
            press(VK_F3, (false, true, false)),
            Some(Command::FindPrevious)
        );
        assert_eq!(press(VK_G, CTRL_SHIFT), Some(Command::FindPrevious));
        // Ctrl+Shift+F, F sola y AltGr+F son de la página o texto.
        assert_eq!(press(VK_F, CTRL_SHIFT), None);
        assert_eq!(press(VK_F, NONE), None);
        assert_eq!(press(VK_F, ALT_GR), None);
        assert_eq!(press(VK_G, NONE), None);
    }

    #[test]
    fn maps_the_zoom_shortcuts() {
        assert_eq!(press(VK_OEM_PLUS, CTRL), Some(Command::ZoomIn));
        assert_eq!(press(VK_OEM_PLUS, CTRL_SHIFT), Some(Command::ZoomIn));
        assert_eq!(press(VK_ADD, CTRL), Some(Command::ZoomIn));
        assert_eq!(press(VK_OEM_MINUS, CTRL), Some(Command::ZoomOut));
        assert_eq!(press(VK_SUBTRACT, CTRL), Some(Command::ZoomOut));
        assert_eq!(press(VK_0, CTRL), Some(Command::ZoomReset));
        assert_eq!(press(VK_NUMPAD0, CTRL), Some(Command::ZoomReset));
        // Sin Ctrl son texto; con AltGr (el más y el menos escriben caracteres) no son atajo.
        assert_eq!(press(VK_OEM_PLUS, NONE), None);
        assert_eq!(press(VK_OEM_MINUS, NONE), None);
        assert_eq!(press(VK_0, NONE), None);
        assert_eq!(press(VK_OEM_PLUS, ALT_GR), None);
        assert_eq!(press(VK_0, ALT_GR), None);
        // Ctrl+1..9 siguen siendo pestañas.
        assert_eq!(press(VK_1, CTRL), Some(Command::SelectTab(0)));
    }

    #[test]
    fn maps_the_settings_shortcut() {
        assert_eq!(press(VK_OEM_COMMA, CTRL), Some(Command::OpenSettings));
        // La coma sola es texto; con Shift o AltGr no es el atajo.
        assert_eq!(press(VK_OEM_COMMA, NONE), None);
        assert_eq!(press(VK_OEM_COMMA, CTRL_SHIFT), None);
        assert_eq!(press(VK_OEM_COMMA, ALT_GR), None);
    }

    #[test]
    fn leaves_typing_and_clipboard_alone() {
        const VK_A: u16 = 0x41;
        const VK_C: u16 = 0x43;
        const VK_V: u16 = 0x56;
        for key in [VK_T, VK_W, VK_L, VK_R, VK_D, VK_1, VK_TAB, VK_LEFT] {
            assert_eq!(press(key, NONE), None, "tecla {key:#x} sin modificadores");
        }
        for key in [VK_A, VK_C, VK_V] {
            assert_eq!(press(key, CTRL), None, "Ctrl + {key:#x}");
        }
    }

    #[test]
    fn never_treats_alt_gr_as_a_shortcut() {
        for key in [
            VK_T, VK_W, VK_L, VK_N, VK_R, VK_D, VK_1, VK_9, VK_TAB, VK_LEFT, VK_F5,
        ] {
            assert_eq!(press(key, ALT_GR), None, "AltGr + {key:#x}");
        }
    }
}

//! Menú principal (botón de tres puntos al final de la barra de herramientas): qué filas lleva,
//! con qué atajo y cuáles quedan deshabilitadas según el estado. Lógica pura: el dibujo y el
//! seguimiento del puntero son de [`crate::menu`]; quien integra traduce [`MainMenuChoice`] a
//! acciones.

use crate::{
    icons::Icon,
    menu::{MenuEntry, MenuIcon},
};

/// Lo que se puede elegir en el menú principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainMenuChoice {
    NewTab,
    /// Solo aparece si [`MainMenuState::new_window`] es verdadero.
    NewWindow,
    /// Ventana privada: no guarda nada de lo navegado.
    NewPrivateWindow,
    /// Ventana privada con Tor: además, el sitio no ve la IP.
    NewTorWindow,
    ReopenClosedTab,
    History,
    Downloads,
    Bookmarks,
    /// Solo aparece si [`MainMenuState::passwords`] es verdadero.
    Passwords,
    ZoomOut,
    ZoomReset,
    ZoomIn,
    /// Oscurecer las páginas.
    NightPages,
    /// No oscurecer el sitio de la pestaña activa.
    NightSite,
    Print,
    Find,
    Settings,
    Help,
    About,
    Quit,
}

/// Estado del que depende el armado del menú.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainMenuState {
    /// Hay una pestaña cerrada que reabrir.
    pub can_reopen: bool,
    /// La ventana sabe abrir otra ventana del mismo perfil.
    pub new_window: bool,
    /// Zoom de la pestaña activa en porcentaje; `None` si no hay vista (página caída, sin
    /// pestañas): las tres filas de zoom quedan deshabilitadas.
    pub zoom_percent: Option<u32>,
    /// El gestor de contraseñas está encendido (función `boveda` de `tn-app`).
    pub passwords: bool,
    /// Las páginas se oscurecen.
    pub night_pages: bool,
    /// ¿El sitio de la pestaña activa se oscurece? `None` si no es un sitio.
    pub night_site: Option<bool>,
}

/// Código de orden de cada fila (mayor que cero), lejos de los de los otros menús.
const BASE: usize = 0xF200;

impl MainMenuChoice {
    const ALL: [MainMenuChoice; 20] = [
        MainMenuChoice::NewTab,
        MainMenuChoice::NewWindow,
        MainMenuChoice::NewPrivateWindow,
        MainMenuChoice::NewTorWindow,
        MainMenuChoice::ReopenClosedTab,
        MainMenuChoice::History,
        MainMenuChoice::Downloads,
        MainMenuChoice::Bookmarks,
        MainMenuChoice::Passwords,
        MainMenuChoice::ZoomOut,
        MainMenuChoice::ZoomReset,
        MainMenuChoice::ZoomIn,
        MainMenuChoice::NightPages,
        MainMenuChoice::NightSite,
        MainMenuChoice::Print,
        MainMenuChoice::Find,
        MainMenuChoice::Settings,
        MainMenuChoice::Help,
        MainMenuChoice::About,
        MainMenuChoice::Quit,
    ];

    fn command(self) -> usize {
        BASE + Self::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }

    /// La elección que corresponde a un código devuelto por el menú.
    pub fn from_command(command: usize) -> Option<MainMenuChoice> {
        command
            .checked_sub(BASE)
            .and_then(|n| Self::ALL.get(n))
            .copied()
    }

    /// Ícono de línea de la fila: solo las que más se usan. El zoom, «No oscurecer este sitio»,
    /// «Acerca de» y «Salir» van sin él; su texto queda alineado con el de las demás.
    fn symbol(self) -> Option<Icon> {
        use MainMenuChoice as C;
        match self {
            C::NewTab => Some(Icon::Plus),
            C::NewWindow => Some(Icon::Window),
            C::NewPrivateWindow => Some(Icon::Lock),
            C::NewTorWindow => Some(Icon::Globe),
            C::ReopenClosedTab => Some(Icon::RotateBack),
            C::History => Some(Icon::Clock),
            C::Downloads => Some(Icon::Download),
            C::Bookmarks => Some(Icon::Star),
            C::Passwords => Some(Icon::Key),
            C::Find => Some(Icon::Search),
            C::Print => Some(Icon::Printer),
            C::NightPages => Some(Icon::Moon),
            C::Settings => Some(Icon::Gear),
            C::Help => Some(Icon::Help),
            C::ZoomIn | C::ZoomReset | C::ZoomOut | C::NightSite | C::About | C::Quit => None,
        }
    }
}

fn row(choice: MainMenuChoice, label: &str, hint: &str) -> MenuEntry {
    let entry = MenuEntry::item(label, choice.command()).with_hint(hint);
    match choice.symbol() {
        Some(icon) => entry.with_icon(MenuIcon::Symbol(icon)),
        None => entry,
    }
}

/// Las filas del menú para `state`.
pub fn entries(state: &MainMenuState) -> Vec<MenuEntry> {
    use MainMenuChoice as C;
    let zoom_on = state.zoom_percent.is_some();
    let reset_label = match state.zoom_percent {
        Some(p) => format!("Tamaño normal ({p} %)"),
        None => "Tamaño normal".to_owned(),
    };
    let mut list = vec![row(C::NewTab, "Nueva pestaña", "Ctrl+T")];
    if state.new_window {
        list.push(row(C::NewWindow, "Nueva ventana", "Ctrl+N"));
    }
    list.push(row(
        C::NewPrivateWindow,
        "Nueva ventana privada",
        "Ctrl+Shift+N",
    ));
    list.push(row(
        C::NewTorWindow,
        "Nueva ventana privada con Tor",
        "Alt+Shift+N",
    ));
    list.push(
        row(
            C::ReopenClosedTab,
            "Reabrir pestaña cerrada",
            "Ctrl+Shift+T",
        )
        .with_enabled(state.can_reopen),
    );
    list.push(MenuEntry::Separator);
    list.push(row(C::History, "Historial", "Ctrl+H"));
    list.push(row(C::Downloads, "Descargas", "Ctrl+J"));
    list.push(row(C::Bookmarks, "Marcadores", "Ctrl+Shift+O"));
    if state.passwords {
        list.push(row(C::Passwords, "Contraseñas", "Ctrl+Shift+L"));
    }
    list.push(MenuEntry::Separator);
    list.push(row(C::ZoomIn, "Agrandar la página", "Ctrl + +").with_enabled(zoom_on));
    list.push(row(C::ZoomReset, &reset_label, "Ctrl+0").with_enabled(zoom_on));
    list.push(row(C::ZoomOut, "Achicar la página", "Ctrl + −").with_enabled(zoom_on));
    list.push(row(C::Find, "Buscar en la página…", "Ctrl+F"));
    list.push(row(C::Print, "Imprimir…", "Ctrl+P"));
    list.push(MenuEntry::Separator);
    list.push(
        row(C::NightPages, "Oscurecer las páginas", "Alt+Shift+D").with_checked(state.night_pages),
    );
    list.push(
        row(C::NightSite, "No oscurecer este sitio", "Alt+Shift+A")
            .with_checked(state.night_pages && state.night_site == Some(false))
            .with_enabled(state.night_pages && state.night_site.is_some()),
    );
    list.push(MenuEntry::Separator);
    list.push(row(C::Settings, "Ajustes", "Ctrl+,"));
    list.push(row(C::Help, "Ayuda y atajos", "F1"));
    list.push(row(C::About, "Acerca de TECNO NAV", ""));
    list.push(MenuEntry::Separator);
    list.push(row(C::Quit, "Salir", ""));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> MainMenuState {
        MainMenuState {
            can_reopen: false,
            new_window: false,
            zoom_percent: Some(100),
            passwords: false,
            night_pages: false,
            night_site: None,
        }
    }

    fn find(list: &[MenuEntry], label: &str) -> Option<MenuEntry> {
        list.iter()
            .find(|e| matches!(e, MenuEntry::Item { label: l, .. } if l.starts_with(label)))
            .cloned()
    }

    fn enabled(entry: &MenuEntry) -> bool {
        matches!(entry, MenuEntry::Item { enabled: true, .. })
    }

    #[test]
    fn commands_round_trip_and_are_unique() {
        for (i, c) in MainMenuChoice::ALL.iter().enumerate() {
            assert!(c.command() > 0);
            assert_eq!(MainMenuChoice::from_command(c.command()), Some(*c));
            for d in &MainMenuChoice::ALL[i + 1..] {
                assert_ne!(c.command(), d.command());
            }
        }
        assert_eq!(MainMenuChoice::from_command(0), None);
        assert_eq!(MainMenuChoice::from_command(BASE + 99), None);
    }

    #[test]
    fn reopen_follows_the_closed_stack() {
        let off = entries(&state());
        assert!(!enabled(&find(&off, "Reabrir").unwrap()));
        let on = entries(&MainMenuState {
            can_reopen: true,
            ..state()
        });
        assert!(enabled(&find(&on, "Reabrir").unwrap()));
    }

    #[test]
    fn new_window_only_when_available() {
        let has = |list: &[MenuEntry], choice: MainMenuChoice| {
            list.iter().any(
                |e| matches!(e, MenuEntry::Item { command, .. } if *command == choice.command()),
            )
        };
        let without = entries(&state());
        assert!(!has(&without, MainMenuChoice::NewWindow));
        // La ventana privada está siempre: abre otro proceso, no depende de la fábrica.
        assert!(has(&without, MainMenuChoice::NewPrivateWindow));
        assert!(has(&without, MainMenuChoice::NewTorWindow));
        let with = entries(&MainMenuState {
            new_window: true,
            ..state()
        });
        assert!(has(&with, MainMenuChoice::NewWindow));
        assert!(enabled(&find(&with, "Nueva ventana privada").unwrap()));
    }

    #[test]
    fn zoom_rows_show_percent_and_need_a_view() {
        let list = entries(&MainMenuState {
            zoom_percent: Some(125),
            ..state()
        });
        assert!(find(&list, "Tamaño normal (125 %)").is_some());
        assert!(enabled(&find(&list, "Agrandar").unwrap()));
        let none = entries(&MainMenuState {
            zoom_percent: None,
            ..state()
        });
        for label in ["Achicar", "Tamaño normal", "Agrandar"] {
            assert!(!enabled(&find(&none, label).unwrap()), "{label}");
        }
    }

    #[test]
    fn menu_has_no_double_or_edge_separators() {
        let list = entries(&state());
        assert!(!matches!(list.first(), Some(MenuEntry::Separator)));
        assert!(!matches!(list.last(), Some(MenuEntry::Separator)));
        for pair in list.windows(2) {
            assert!(!(pair[0] == MenuEntry::Separator && pair[1] == MenuEntry::Separator));
        }
    }

    #[test]
    fn the_site_row_needs_night_pages_and_a_site() {
        let row = |night_pages, night_site| {
            let list = entries(&MainMenuState {
                night_pages,
                night_site,
                ..state()
            });
            match find(&list, "No oscurecer este sitio") {
                Some(MenuEntry::Item {
                    enabled, checked, ..
                }) => (enabled, checked),
                other => panic!("sin fila: {other:?}"),
            }
        };
        assert_eq!(row(false, Some(true)), (false, false));
        assert_eq!(row(true, None), (false, false));
        assert_eq!(row(true, Some(true)), (true, false));
        assert_eq!(row(true, Some(false)), (true, true));
    }

    #[test]
    fn the_night_row_keeps_its_name_and_carries_the_mark() {
        for on in [false, true] {
            let list = entries(&MainMenuState {
                night_pages: on,
                ..state()
            });
            match find(&list, "Oscurecer las páginas") {
                Some(MenuEntry::Item {
                    enabled: true,
                    checked,
                    ..
                }) => assert_eq!(checked, on),
                other => panic!("sin fila: {other:?}"),
            }
        }
    }

    #[test]
    fn passwords_only_with_the_manager_on() {
        assert!(find(&entries(&state()), "Contraseñas").is_none());
        let on = entries(&MainMenuState {
            passwords: true,
            ..state()
        });
        match find(&on, "Contraseñas") {
            Some(MenuEntry::Item { hint, .. }) => assert_eq!(hint, "Ctrl+Shift+L"),
            other => panic!("sin fila de contraseñas: {other:?}"),
        }
    }

    #[test]
    fn every_choice_has_a_row_with_its_code() {
        let list = entries(&MainMenuState {
            new_window: true,
            passwords: true,
            ..state()
        });
        for c in MainMenuChoice::ALL {
            assert!(
                list.iter().any(
                    |e| matches!(e, MenuEntry::Item { command, .. } if *command == c.command())
                ),
                "{c:?}"
            );
        }
    }

    #[test]
    fn the_most_used_rows_carry_an_icon() {
        let list = entries(&MainMenuState {
            new_window: true,
            passwords: true,
            ..state()
        });
        let icon = |label: &str| match find(&list, label) {
            Some(MenuEntry::Item { icon, .. }) => icon,
            other => panic!("sin fila {label}: {other:?}"),
        };
        assert_eq!(icon("Nueva pestaña"), MenuIcon::Symbol(Icon::Plus));
        assert_eq!(icon("Descargas"), MenuIcon::Symbol(Icon::Download));
        assert_eq!(icon("Contraseñas"), MenuIcon::Symbol(Icon::Key));
        assert_eq!(icon("Ajustes"), MenuIcon::Symbol(Icon::Gear));
        for label in [
            "Agrandar",
            "Tamaño normal",
            "No oscurecer",
            "Acerca de",
            "Salir",
        ] {
            assert_eq!(icon(label), MenuIcon::None, "{label}");
        }
    }

    #[test]
    fn rows_carry_their_shortcut() {
        let list = entries(&state());
        let hint = |label: &str| match find(&list, label) {
            Some(MenuEntry::Item { hint, .. }) => hint,
            _ => String::new(),
        };
        assert_eq!(hint("Nueva pestaña"), "Ctrl+T");
        assert_eq!(hint("Historial"), "Ctrl+H");
        assert_eq!(hint("Agrandar"), "Ctrl + +");
        assert_eq!(hint("Ayuda"), "F1");
        assert_eq!(hint("Salir"), "");
    }
}

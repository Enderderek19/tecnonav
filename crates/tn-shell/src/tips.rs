//! Avisos al pasar el ratón: qué dice cada control de la barra y dónde va el aviso.
//!
//! Lógica pura. La espera la lleva Windows (`WM_MOUSEHOVER`, pedido con `TrackMouseEvent` al
//! entrar en un control): no hay temporizador propio. El dibujo es el de la burbuja de estado
//! ([`crate::status_bubble`]), que limpia y recorta el texto.

use windows::Win32::Foundation::RECT;

use crate::{ConnectionMark, ShieldState, TabAudio, Theme, layout::Target};

/// Espera con el puntero quieto antes de mostrar el aviso, en milisegundos.
pub(crate) const DELAY_MS: u32 = 500;
/// Separación entre el control y el aviso, en DIP.
pub(crate) const GAP: f32 = 4.0;

/// Una pestaña, para su aviso.
pub(crate) struct TabTip<'a> {
    pub title: &'a str,
    pub asleep: bool,
    pub audio: TabAudio,
}

/// Lo que hay que saber de la ventana para redactar el aviso de un control.
pub(crate) struct TipState<'a> {
    pub loading: bool,
    /// Estrella: `None` si no se ve; `Some(true)` si la página ya está guardada.
    pub star: Option<bool>,
    pub shield: ShieldState,
    /// Nombre del perfil de la ventana.
    pub profile: &'a str,
    pub theme: Theme,
    pub connection: ConnectionMark,
    /// La pestaña o el marcador señalado, si el control es uno.
    pub tab: Option<TabTip<'a>>,
    pub bookmark: Option<&'a str>,
}

/// Aviso del control `target`; `None` si no lleva.
pub(crate) fn text(target: Target, s: &TipState<'_>) -> Option<String> {
    let fixed = |text: &str| Some(text.to_owned());
    match target {
        Target::Back => fixed("Atrás (Alt+Flecha izquierda)"),
        Target::Forward => fixed("Adelante (Alt+Flecha derecha)"),
        Target::Reload if s.loading => fixed("Detener la carga (Esc)"),
        Target::Reload => fixed("Recargar (F5)"),
        Target::Key => fixed("Contraseñas de este sitio"),
        Target::Star => match s.star? {
            true => fixed("Editar este marcador (Ctrl+D)"),
            false => fixed("Guardar esta página en marcadores (Ctrl+D)"),
        },
        Target::Zoom => fixed("Volver al tamaño normal (Ctrl+0)"),
        Target::Downloads => fixed("Descargas (Ctrl+J)"),
        Target::PictureInPicture => fixed("Sacar el video a una ventana pequeña"),
        Target::Shield => Some(shield_text(&s.shield)),
        Target::Context if s.profile.is_empty() => fixed("Perfiles"),
        Target::Context => Some(format!("Perfil: {}", s.profile)),
        Target::Theme => match s.theme {
            Theme::Light => fixed("Cambiar a tema oscuro"),
            Theme::Dark => fixed("Cambiar a tema claro"),
        },
        Target::MainMenu => fixed("Menú de TECNO NAV"),
        Target::NewTab => fixed("Nueva pestaña (Ctrl+T)"),
        Target::TabClose(_) => fixed("Cerrar pestaña (Ctrl+W)"),
        Target::TabAudio(_) => match s.tab.as_ref()?.audio {
            TabAudio::Muted => fixed("Activar el sonido de la pestaña"),
            TabAudio::Playing => fixed("Silenciar la pestaña"),
            TabAudio::Silent => None,
        },
        Target::Tab(_) => {
            let tab = s.tab.as_ref()?;
            let title = tab.title.trim();
            match (title.is_empty(), tab.asleep) {
                (true, false) => None,
                (true, true) => fixed("Dormida"),
                (false, false) => fixed(title),
                (false, true) => Some(format!("{title} · dormida")),
            }
        }
        Target::Bookmark(_) => s
            .bookmark
            .filter(|t| !t.trim().is_empty())
            .map(str::to_owned),
        Target::BookmarkOverflow => fixed("Más marcadores"),
        Target::Connection => match s.connection {
            ConnectionMark::None => None,
            ConnectionMark::NotSecure => {
                fixed("Lo que escriba en esta página puede ser visto por otros")
            }
            ConnectionMark::LocalNetwork => {
                fixed("La conexión con este equipo de su red no va cifrada")
            }
        },
        Target::None
        | Target::Address
        | Target::GroupLabel(_)
        | Target::Minimize
        | Target::Maximize
        | Target::CloseWindow => None,
    }
}

fn shield_text(shield: &ShieldState) -> String {
    if !shield.available {
        "El escudo no actúa en las páginas de TECNO NAV".to_owned()
    } else if shield.paused {
        "Escudo en pausa en este sitio".to_owned()
    } else {
        match shield.blocked {
            0 => "Escudo: nada bloqueado en esta página".to_owned(),
            1 => "Escudo: 1 bloqueado en esta página".to_owned(),
            n => format!("Escudo: {n} bloqueados en esta página"),
        }
    }
}

/// Esquina del aviso de `width` por `height` píxeles: centrado bajo `anchor`, dentro de `work`
/// (área útil del monitor). Si no cabe debajo, va encima.
pub(crate) fn origin(anchor: &RECT, width: i32, height: i32, work: &RECT, gap: i32) -> (i32, i32) {
    let middle = (anchor.left + anchor.right) / 2;
    let x = (middle - width / 2)
        .min(work.right - gap - width)
        .max(work.left + gap);
    let below = anchor.bottom + gap;
    let y = if below + height > work.bottom {
        anchor.top - gap - height
    } else {
        below
    };
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> TipState<'static> {
        TipState {
            loading: false,
            star: Some(false),
            shield: ShieldState {
                available: true,
                paused: false,
                blocked: 12,
            },
            profile: "Principal",
            theme: Theme::Light,
            connection: ConnectionMark::None,
            tab: None,
            bookmark: None,
        }
    }

    fn says(target: Target, s: &TipState<'_>) -> String {
        text(target, s).unwrap_or_default()
    }

    #[test]
    fn every_toolbar_button_says_what_it_does() {
        for target in [
            Target::Back,
            Target::Forward,
            Target::Reload,
            Target::Key,
            Target::Star,
            Target::Zoom,
            Target::Downloads,
            Target::PictureInPicture,
            Target::Shield,
            Target::Context,
            Target::Theme,
            Target::MainMenu,
            Target::NewTab,
            Target::TabClose(0),
            Target::BookmarkOverflow,
        ] {
            assert!(!says(target, &state()).is_empty(), "{target:?}");
        }
        for target in [Target::None, Target::Address, Target::Minimize] {
            assert_eq!(text(target, &state()), None, "{target:?}");
        }
    }

    #[test]
    fn the_text_follows_the_state() {
        let s = state();
        assert_eq!(says(Target::Reload, &s), "Recargar (F5)");
        assert_eq!(
            says(Target::Shield, &s),
            "Escudo: 12 bloqueados en esta página"
        );
        assert_eq!(says(Target::Context, &s), "Perfil: Principal");
        assert_eq!(says(Target::Theme, &s), "Cambiar a tema oscuro");
        let s = TipState {
            loading: true,
            star: Some(true),
            shield: ShieldState {
                available: true,
                paused: true,
                blocked: 3,
            },
            theme: Theme::Dark,
            ..state()
        };
        assert_eq!(says(Target::Reload, &s), "Detener la carga (Esc)");
        assert_eq!(says(Target::Star, &s), "Editar este marcador (Ctrl+D)");
        assert_eq!(says(Target::Shield, &s), "Escudo en pausa en este sitio");
        assert_eq!(says(Target::Theme, &s), "Cambiar a tema claro");
        let s = TipState {
            star: None,
            shield: ShieldState::default(),
            ..state()
        };
        assert_eq!(text(Target::Star, &s), None);
        assert!(says(Target::Shield, &s).contains("no actúa"));
    }

    #[test]
    fn a_tab_says_its_whole_title_and_whether_it_sleeps() {
        let tab = |title, asleep| TipState {
            tab: Some(TabTip {
                title,
                asleep,
                audio: TabAudio::Silent,
            }),
            ..state()
        };
        assert_eq!(says(Target::Tab(0), &tab("Un título", false)), "Un título");
        assert_eq!(
            says(Target::Tab(0), &tab("Un título", true)),
            "Un título · dormida"
        );
        assert_eq!(text(Target::Tab(0), &tab("  ", false)), None);
        assert_eq!(text(Target::TabAudio(0), &tab("x", false)), None);
    }

    #[test]
    fn the_connection_pill_explains_itself() {
        let with = |connection| TipState {
            connection,
            ..state()
        };
        assert_eq!(text(Target::Connection, &with(ConnectionMark::None)), None);
        assert!(says(Target::Connection, &with(ConnectionMark::NotSecure)).contains("otros"));
        assert!(says(Target::Connection, &with(ConnectionMark::LocalNetwork)).contains("red"));
    }

    #[test]
    fn the_tip_stays_on_screen() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 600,
        };
        let at = |left, top| RECT {
            left,
            top,
            right: left + 30,
            bottom: top + 30,
        };
        // Centrado debajo.
        assert_eq!(origin(&at(500, 50), 100, 26, &work, 4), (465, 84));
        // Pegado a los bordes.
        assert_eq!(origin(&at(0, 50), 100, 26, &work, 4).0, 4);
        assert_eq!(origin(&at(980, 50), 100, 26, &work, 4).0, 896);
        // Sin lugar debajo, encima.
        assert_eq!(origin(&at(500, 565), 100, 26, &work, 4).1, 535);
    }
}

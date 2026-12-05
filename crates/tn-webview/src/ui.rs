//! Interfaz propia (Etapa 10): ajustes por vista y eventos que la aplicación recibe para dibujar
//! ella misma el menú de clic derecho, la búsqueda, la impresión, las descargas y los avisos de
//! página, en vez de los de Edge.
//!
//! Todo es opt-in por vista ([`UiOptions`], por omisión todo apagado: el motor se comporta como
//! siempre). Los eventos llegan por un manejador aparte ([`crate::WebView::set_ui_handler`]) y no
//! por [`crate::WebViewEvent`], para no mezclar la interfaz propia con los eventos de navegación.
//! Nada de este módulo escribe en los registros direcciones, títulos, textos ni credenciales
//! (regla 6): el `Debug` de [`UiEvent`] solo dice qué evento fue.

use std::fmt;

use crate::{
    AuthRequest, ContextMenuRequest, DownloadProgress, DownloadRequest, SaveCheckRequest,
    ScriptDialogRequest,
};

/// Qué partes de la interfaz del motor se reemplazan en una vista. `Default` = todo apagado.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UiOptions {
    /// Menú de clic derecho propio ([`UiEvent::ContextMenu`]). Apagado: el del motor.
    pub context_menu: bool,
    /// `alert`, `confirm`, `prompt`, `beforeunload` y autenticación básica propios
    /// ([`UiEvent::ScriptDialog`], [`UiEvent::Auth`]). Apagado: los del motor.
    pub dialogs: bool,
    /// Sin la barra de estado de Edge (el destino del enlace); el texto llega en
    /// [`UiEvent::StatusText`].
    pub status_bar: bool,
    /// Sin la burbuja de zoom de Edge ni zoom por teclado o rueda del motor; la aplicación usa
    /// [`crate::WebView::set_zoom`] y recibe [`UiEvent::ZoomChanged`].
    pub zoom_control: bool,
    /// Descargas propias: sin el globo de descargas del motor ([`UiEvent::Download`]).
    pub downloads: bool,
    /// Ctrl+F, F3, Ctrl+G (y con Shift) no abren la búsqueda del motor: llegan como
    /// [`UiEvent::Shortcut`].
    pub find_shortcuts: bool,
    /// Ctrl+P no abre el diálogo de impresión de Edge: llega como [`UiEvent::Shortcut`].
    pub print_shortcut: bool,
}

impl UiOptions {
    /// Todas las partes propias.
    pub fn all() -> Self {
        Self {
            context_menu: true,
            dialogs: true,
            status_bar: true,
            zoom_control: true,
            downloads: true,
            find_shortcuts: true,
            print_shortcut: true,
        }
    }
}

/// Atajo del motor que la aplicación atiende con su propia pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// Ctrl+F: abrir la barra de búsqueda.
    Find,
    /// F3 o Ctrl+G: siguiente coincidencia.
    FindNext,
    /// Shift+F3 o Ctrl+Shift+G: coincidencia anterior.
    FindPrevious,
    /// Ctrl+P: abrir la pantalla de impresión.
    Print,
}

impl Shortcut {
    /// El atajo que corresponde a una tecla, según las opciones. Lógica pura.
    pub fn from_key(
        options: UiOptions,
        vk: u16,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Option<Self> {
        const VK_F3: u16 = 0x72;
        const VK_F: u16 = 0x46;
        const VK_G: u16 = 0x47;
        const VK_P: u16 = 0x50;
        if alt {
            return None;
        }
        match (vk, ctrl, shift) {
            (VK_F, true, false) if options.find_shortcuts => Some(Self::Find),
            (VK_F3, false, false) | (VK_G, true, false) if options.find_shortcuts => {
                Some(Self::FindNext)
            }
            (VK_F3, false, true) | (VK_G, true, true) if options.find_shortcuts => {
                Some(Self::FindPrevious)
            }
            (VK_P, true, false) if options.print_shortcut => Some(Self::Print),
            _ => None,
        }
    }
}

/// Evento de la interfaz propia, entregado al manejador de [`crate::WebView::set_ui_handler`].
pub enum UiEvent {
    /// Clic derecho: la aplicación arma su menú y responde con el [`ContextMenuRequest`].
    ContextMenu(ContextMenuRequest),
    /// Cantidad de coincidencias de la búsqueda en curso.
    FindMatchCount(i32),
    /// Índice de la coincidencia activa de la búsqueda en curso.
    FindActiveIndex(i32),
    /// Un atajo que antes abría una pantalla del motor.
    Shortcut(Shortcut),
    /// Descarga nueva; la aplicación decide dónde guardarla (o cancela) con su responder.
    Download(DownloadRequest),
    /// Avance de una descarga ya aceptada.
    DownloadProgress(DownloadProgress),
    /// El motor revisa el tipo de un archivo que se guarda: la aplicación decide si pregunta.
    SaveCheck(SaveCheckRequest),
    /// `alert`, `confirm`, `prompt` o `beforeunload` de una página.
    ScriptDialog(ScriptDialogRequest),
    /// Una página pide usuario y contraseña (autenticación básica).
    Auth(AuthRequest),
    /// Texto de la barra de estado (vacío = ocultarla). Contiene direcciones: solo para mostrar.
    StatusText(String),
    /// El factor de zoom cambió.
    ZoomChanged(f64),
}

impl fmt::Debug for UiEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Solo el nombre del evento: ninguno de los datos va a registros.
        f.write_str(match self {
            Self::ContextMenu(_) => "UiEvent::ContextMenu",
            Self::FindMatchCount(_) => "UiEvent::FindMatchCount",
            Self::FindActiveIndex(_) => "UiEvent::FindActiveIndex",
            Self::Shortcut(_) => "UiEvent::Shortcut",
            Self::Download(_) => "UiEvent::Download",
            Self::DownloadProgress(_) => "UiEvent::DownloadProgress",
            Self::SaveCheck(_) => "UiEvent::SaveCheck",
            Self::ScriptDialog(_) => "UiEvent::ScriptDialog",
            Self::Auth(_) => "UiEvent::Auth",
            Self::StatusText(_) => "UiEvent::StatusText",
            Self::ZoomChanged(_) => "UiEvent::ZoomChanged",
        })
    }
}

/// Recorta `text` a `max` caracteres (no bytes). Lógica pura.
pub(crate) fn truncate_chars(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => text[..end].to_owned(),
        None => text.to_owned(),
    }
}

/// Origen (`esquema://host[:puerto]`) de una dirección; vacío si no tiene. Quita usuario, camino,
/// consulta y fragmento. Lógica pura.
pub(crate) fn origin_of(uri: &str) -> String {
    let Some((scheme, rest)) = uri.split_once("://") else {
        return String::new();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or_default();
    format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        authority.to_ascii_lowercase()
    )
}

/// Topes del factor de zoom del motor.
pub const ZOOM_MIN: f64 = 0.25;
pub const ZOOM_MAX: f64 = 5.0;

/// Lleva el factor al rango válido; un valor que no es número vuelve a 1.0. Lógica pura.
pub fn clamp_zoom(factor: f64) -> f64 {
    if factor.is_nan() {
        1.0
    } else {
        factor.clamp(ZOOM_MIN, ZOOM_MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_topes() {
        assert_eq!(clamp_zoom(0.0), ZOOM_MIN);
        assert_eq!(clamp_zoom(9.0), ZOOM_MAX);
        assert_eq!(clamp_zoom(1.25), 1.25);
        assert_eq!(clamp_zoom(f64::NAN), 1.0);
        assert_eq!(clamp_zoom(f64::INFINITY), ZOOM_MAX);
    }

    #[test]
    fn recorte_por_caracteres() {
        assert_eq!(truncate_chars("hola", 10), "hola");
        assert_eq!(truncate_chars("ñandú", 3), "ñan");
        assert_eq!(truncate_chars("abc", 3), "abc");
        assert_eq!(truncate_chars("", 0), "");
    }

    #[test]
    fn origen_sin_camino_ni_usuario() {
        assert_eq!(
            origin_of("HTTPS://User:p@Ejemplo.com:8443/a/b?x=1#f"),
            "https://ejemplo.com:8443"
        );
        assert_eq!(origin_of("about:blank"), "");
    }

    #[test]
    fn atajos_segun_opciones() {
        let all = UiOptions::all();
        assert_eq!(
            Shortcut::from_key(all, 0x46, true, false, false),
            Some(Shortcut::Find)
        );
        assert_eq!(
            Shortcut::from_key(all, 0x72, false, false, false),
            Some(Shortcut::FindNext)
        );
        assert_eq!(
            Shortcut::from_key(all, 0x72, false, true, false),
            Some(Shortcut::FindPrevious)
        );
        assert_eq!(
            Shortcut::from_key(all, 0x47, true, true, false),
            Some(Shortcut::FindPrevious)
        );
        assert_eq!(
            Shortcut::from_key(all, 0x50, true, false, false),
            Some(Shortcut::Print)
        );
        // Ctrl+C, Ctrl+V y Alt+F no se tocan.
        assert_eq!(Shortcut::from_key(all, 0x43, true, false, false), None);
        assert_eq!(Shortcut::from_key(all, 0x46, true, false, true), None);
        // Apagado: no intercepta nada.
        assert_eq!(
            Shortcut::from_key(UiOptions::default(), 0x46, true, false, false),
            None
        );
        let solo_imprimir = UiOptions {
            print_shortcut: true,
            ..UiOptions::default()
        };
        assert_eq!(
            Shortcut::from_key(solo_imprimir, 0x46, true, false, false),
            None
        );
        assert_eq!(
            Shortcut::from_key(solo_imprimir, 0x50, true, false, false),
            Some(Shortcut::Print)
        );
    }
}

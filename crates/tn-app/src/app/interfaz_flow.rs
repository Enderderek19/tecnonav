//! Interfaz propia de la página (Etapa 10): lo que el motor dibujaba a lo Edge (buscar en la
//! página, clic derecho, destino del enlace, zoom, `alert`/`confirm`/`prompt`, autenticación) lo
//! dibuja ahora `tn-shell` y lo decide este módulo.
//!
//! Regla de diseño de todo el controlador: ningún callback toca el estado. El manejador que se
//! pone a cada vista solo deja un [`AppEvent::Ui`] en el buzón; aquí se atiende en `drain`.
//!
//! Lo que la página escribe (mensaje de un `alert`, reino de una autenticación, dirección de un
//! enlace) es texto no confiable: se muestra como texto plano, sin caracteres de control ni de
//! dirección de escritura, recortado, y el origen siempre a la vista. Nada de eso va a los
//! registros (regla 6): solo conteos y tipos.
//!
//! Decisiones (ver también `docs/seguridad.md`, «Superficie expuesta»):
//! - La barra de búsqueda es de la pestaña activa: al cambiar de pestaña se cierra y detiene la
//!   búsqueda. Se recuerda el último texto y se vuelve a buscar al reabrirla.
//! - Los avisos de página son modales a la ventana (el diálogo propio deshabilita la ventana
//!   principal) y solo se muestran para la pestaña activa con la ventana a la vista; si no, se
//!   cancelan. A partir del tercero de una misma página se ofrece «No permitir más».
//! - «Abrir enlace en pestaña nueva» usa el camino normal de la aplicación (`open_tab_at`,
//!   después de la actual) y no el comando del motor: así la pestaña pasa por la política de
//!   memoria, la sesión y el escudo como cualquier otra.
//! - «Inspeccionar» se deja porque hoy las herramientas de desarrollo del motor están permitidas.
//! - Los submenús del motor («Más herramientas») y todo elemento sin nombre canónico se ocultan: no
//!   hay forma segura de traducirlos. Las sugerencias de ortografía del motor vienen sin texto: las
//!   pone `ortografia_flow` con el corrector de Windows.

use std::collections::{HashMap, HashSet};

use tn_shell::{FindEvent, FindView, MenuEntry, PageAnswer, PageDialog, PageField};
use tn_tabs::{OpenPosition, TabId};
use tn_webview::{
    AuthRequest, CommandKey, ContextMenuRequest, Credentials, MenuItem, MenuItemKind,
    ScriptDialogKind, ScriptDialogRequest, Shortcut, UiEvent, UiOptions, WebView,
};
use zeroize::Zeroizing;

use super::{App, AppEvent, Slot, focus_page};
use crate::{address, shield, shortcuts::Command};

/// Qué partes de la interfaz del motor se reemplazan en cada vista. Las descargas y la impresión
/// siguen siendo las del motor (otra tarea).
const OPTIONS: UiOptions = UiOptions {
    context_menu: true,
    dialogs: true,
    status_bar: true,
    // El zoom del motor se deja encendido: apagarlo (IsZoomControlEnabled en falso) quita
    // también Ctrl+rueda, que no se puede reemplazar desde fuera de la página, y la regla 13
    // no deja quitar funciones sin el dueño. Ctrl+más, Ctrl+menos y Ctrl+0 igual son nuestros
    // (el manejador de teclas de la vista los toma antes que el motor); Ctrl+rueda muestra la
    // burbuja de zoom del motor hasta que el dueño decida.
    zoom_control: false,
    downloads: false,
    find_shortcuts: true,
    print_shortcut: false,
};

/// Pasos de zoom de Chrome, de 25 % a 500 %.
pub(super) const ZOOM_STEPS: [f64; 17] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];

/// Máximo de caracteres del texto seleccionado en la etiqueta «Buscar «…» en la web».
const SEARCH_LABEL_CHARS: usize = 32;
/// Máximo de caracteres de una sugerencia de ortografía en el menú.
const SUGGESTION_CHARS: usize = 48;
/// Máximo de caracteres del mensaje de una página que se muestra.
const MESSAGE_CHARS: usize = 600;
/// Máximo de caracteres del reino de una autenticación que se muestra.
const REALM_CHARS: usize = 120;
/// Máximo de caracteres del valor por omisión de un `prompt` que se muestra.
const DEFAULT_CHARS: usize = 500;
/// Un origen más largo que esto no cabe en el título: va en el cuerpo.
const TITLE_ORIGIN_CHARS: usize = 36;
/// Desde este número de aviso en una misma página se ofrece «No permitir más».
const DIALOGS_BEFORE_MUTE: u32 = 3;
/// Tope del texto de la búsqueda.
const FIND_CHARS: usize = 256;

// ---- Estado ------------------------------------------------------------------------------

/// Búsqueda en curso de la barra abierta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FindSession {
    pub tab: TabId,
    pub text: String,
    pub match_case: bool,
    /// Total de coincidencias; `None` mientras el motor no responde.
    pub count: Option<i32>,
    /// Coincidencia activa, desde 1.
    pub active: Option<i32>,
}

/// Estado de la interfaz propia de la página.
#[derive(Default)]
pub(super) struct Interfaz {
    find: Option<FindSession>,
    /// Último texto buscado y su casilla: la barra los recuerda al volver a abrirse.
    last_text: String,
    last_case: bool,
    /// Avisos de página mostrados desde la última navegación de cada pestaña.
    dialogs: HashMap<TabId, u32>,
    /// Pestañas a las que la persona dijo «No permitir más» avisos (hasta que navegue).
    muted: HashSet<TabId>,
}

// ---- Lógica pura -------------------------------------------------------------------------

/// Texto plano de algo que escribió una página: sin caracteres de control (salvo el salto de
/// línea), sin marcas de dirección de escritura, sin espacios en los bordes, con a lo sumo una
/// línea en blanco seguida y recortado a `max` caracteres con «…».
pub(super) fn plain_text(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max * 4));
    let mut newlines = 0;
    for c in text.replace("\r\n", "\n").replace('\r', "\n").chars() {
        let is_bidi = matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
        if is_bidi || (c.is_control() && c != '\n') {
            continue;
        }
        if c == '\n' {
            newlines += 1;
            if newlines > 2 {
                continue;
            }
        } else {
            newlines = 0;
        }
        out.push(c);
    }
    let out = out.trim();
    match out.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", out[..end].trim_end()),
        None => out.to_owned(),
    }
}

/// ¿La dirección es una página web (`http` o `https`)? Solo esas se abren desde un enlace o una
/// imagen del menú de la página: `javascript:`, `data:`, `file:` y demás no.
pub(super) fn is_web_url(url: &str) -> bool {
    let url = url.trim();
    let scheme_end = url.find(':');
    scheme_end.is_some_and(|end| {
        let scheme = &url[..end];
        (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
            && url[end + 1..].starts_with("//")
    })
}

/// Etiqueta de «Buscar «…» en la web»: el texto seleccionado con los espacios juntos y recortado
/// a [`SEARCH_LABEL_CHARS`] caracteres. `None` si no hay nada que buscar.
pub(super) fn search_label(selection: &str) -> Option<String> {
    let flat = plain_text(selection, 4096)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if flat.is_empty() {
        return None;
    }
    let shown = match flat.char_indices().nth(SEARCH_LABEL_CHARS) {
        Some((end, _)) => format!("{}…", flat[..end].trim_end()),
        None => flat,
    };
    Some(format!("Buscar «{shown}» en la web"))
}

/// Etiqueta en español de un comando del motor, o `None` si se oculta: sin nombre canónico, de
/// Edge (compartir, traducir, leer en voz alta, captura web), o que ya cubre una entrada propia
/// o no hay ventana nueva.
pub(super) fn label_for(key: CommandKey) -> Option<&'static str> {
    Some(match key {
        CommandKey::Back => "Atrás",
        CommandKey::Forward => "Adelante",
        CommandKey::Reload => "Recargar",
        CommandKey::SaveAs => "Guardar página como…",
        CommandKey::Print => "Imprimir…",
        CommandKey::Cut => "Cortar",
        CommandKey::Copy => "Copiar",
        CommandKey::Paste => "Pegar",
        CommandKey::PasteAsPlainText => "Pegar como texto sin formato",
        CommandKey::SelectAll => "Seleccionar todo",
        CommandKey::Undo => "Deshacer",
        CommandKey::Redo => "Rehacer",
        CommandKey::Delete => "Borrar",
        CommandKey::Emoji => "Emoji",
        CommandKey::CopyLinkLocation => "Copiar dirección del enlace",
        CommandKey::SaveLinkAs => "Guardar enlace como…",
        CommandKey::SaveImageAs => "Guardar imagen como…",
        CommandKey::CopyImage => "Copiar imagen",
        CommandKey::CopyImageLocation => "Copiar dirección de la imagen",
        CommandKey::CopyVideoLocation => "Copiar dirección del video",
        CommandKey::SaveVideoAs => "Guardar video como…",
        CommandKey::CopyAudioLocation => "Copiar dirección del audio",
        CommandKey::SaveAudioAs => "Guardar audio como…",
        CommandKey::Loop => "Repetir",
        CommandKey::Controls | CommandKey::ShowControls => "Mostrar controles",
        CommandKey::InspectElement => "Inspeccionar (para desarrolladores)",
        // Sin ventana nueva en la aplicación: el enlace se abre en pestaña.
        CommandKey::OpenLinkInNewWindow
        | CommandKey::OpenLinkInIncognito
        // Las pestañas nuevas las abre la entrada propia, por el camino normal de la app.
        | CommandKey::OpenLinkInNewTab
        | CommandKey::OpenImageInNewTab
        | CommandKey::SearchSelection
        // Funciones de Edge sin equivalente propio.
        | CommandKey::SearchImage
        | CommandKey::Share
        | CommandKey::MoreTools
        | CommandKey::PictureInPicture
        | CommandKey::Spellcheck
        | CommandKey::LanguageSettings
        | CommandKey::ViewSource
        | CommandKey::WebCapture
        | CommandKey::Translate
        | CommandKey::ReadAloud
        | CommandKey::Other => return None,
    })
}

/// Qué hace una fila del menú de la página al elegirla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Action {
    /// El motor ejecuta el comando con este id.
    Engine(i32),
    /// Buscar este texto en la web, en una pestaña nueva.
    SearchWeb(String),
    /// Escribir esta corrección sobre la palabra seleccionada.
    Correct(String),
    /// Abrir esta dirección en una pestaña nueva, después de la actual.
    OpenInTab(String),
    /// "Imprimir…": la pantalla de impresión propia (`imprimir_flow`), no la del motor.
    Print,
    /// «Atrás» y «Adelante»: lo mismo que las flechas de la barra.
    Run(Command),
}

/// Una fila del menú de la página, antes de pasarla a la interfaz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Row {
    Item {
        label: String,
        action: Action,
        enabled: bool,
        checked: bool,
    },
    Separator,
}

/// Lo que el motor dijo del clic derecho.
#[derive(Default)]
pub(super) struct MenuInput<'a> {
    pub selection: &'a str,
    pub link: Option<&'a str>,
    pub image: Option<&'a str>,
    pub items: &'a [MenuItem],
    /// Sugerencias para la palabra mal escrita; `None` si no hay una bajo el clic.
    pub spelling: Option<&'a [String]>,
    /// La pestaña muestra una página interna (`tecnonav://`): el menú se reduce a lo que sirve
    /// ahí.
    pub internal: bool,
    /// Estado de las flechas de la barra: «Atrás» y «Adelante» no las contradicen.
    pub can_back: bool,
    pub can_forward: bool,
}

/// ¿El clic fue en un campo editable? Lo delatan las órdenes de edición que manda el motor.
fn is_editable(items: &[MenuItem]) -> bool {
    items.iter().any(|item| {
        matches!(
            item.key,
            CommandKey::Cut
                | CommandKey::Paste
                | CommandKey::PasteAsPlainText
                | CommandKey::Undo
                | CommandKey::Redo
        )
    })
}

/// Arma las filas del menú de la página: primero lo propio según el objetivo (enlace, imagen,
/// texto seleccionado), luego los comandos del motor traducidos y sin los que se ocultan. Sin
/// separadores al borde ni repetidos.
pub(super) fn plan_page_menu(input: &MenuInput<'_>) -> Vec<Row> {
    // En una página interna fuera de un campo editable solo quedan las órdenes de lectura.
    let narrow = input.internal && !is_editable(input.items);
    let mut own = Vec::new();
    if let Some(found) = input.spelling.filter(|_| !narrow) {
        own.extend(found.iter().map(|text| Row::Item {
            label: plain_text(text, SUGGESTION_CHARS),
            action: Action::Correct(text.clone()),
            enabled: true,
            checked: false,
        }));
        if found.is_empty() {
            own.push(Row::Item {
                label: "Sin sugerencias de ortografía".into(),
                action: Action::Correct(String::new()),
                enabled: false,
                checked: false,
            });
        }
        own.push(Row::Separator);
    }
    if let Some(link) = input.link.filter(|l| !narrow && is_web_url(l)) {
        own.push(Row::Item {
            label: "Abrir enlace en pestaña nueva".into(),
            action: Action::OpenInTab(link.trim().to_owned()),
            enabled: true,
            checked: false,
        });
    }
    if let Some(image) = input.image.filter(|i| !narrow && is_web_url(i)) {
        own.push(Row::Item {
            label: "Abrir imagen en pestaña nueva".into(),
            action: Action::OpenInTab(image.trim().to_owned()),
            enabled: true,
            checked: false,
        });
    }
    if let Some(label) = search_label(input.selection).filter(|_| !narrow) {
        own.push(Row::Item {
            label,
            action: Action::SearchWeb(input.selection.to_owned()),
            enabled: true,
            checked: false,
        });
    }

    let mut rows = own;
    if !rows.is_empty() {
        rows.push(Row::Separator);
    }
    // «Inspeccionar» va siempre al final, aparte.
    let mut inspect = None;
    for item in input.items {
        match item.kind {
            MenuItemKind::Separator => rows.push(Row::Separator),
            // Los submenús del motor se ocultan enteros.
            MenuItemKind::Submenu => {}
            MenuItemKind::Command | MenuItemKind::CheckBox | MenuItemKind::Radio => {
                let keep = !narrow
                    || match item.key {
                        CommandKey::Back
                        | CommandKey::Forward
                        | CommandKey::Reload
                        | CommandKey::Print
                        | CommandKey::InspectElement => true,
                        CommandKey::Copy => !input.selection.trim().is_empty(),
                        _ => false,
                    };
                let Some(label) = label_for(item.key).filter(|_| keep) else {
                    continue;
                };
                let action = match item.key {
                    CommandKey::Print => Action::Print,
                    CommandKey::Back => Action::Run(Command::Back),
                    CommandKey::Forward => Action::Run(Command::Forward),
                    _ => Action::Engine(item.id),
                };
                let enabled = match item.key {
                    // Las mismas flechas de la barra.
                    CommandKey::Back => input.can_back,
                    CommandKey::Forward => input.can_forward,
                    _ => item.enabled,
                };
                let row = Row::Item {
                    label: label.to_owned(),
                    action,
                    enabled,
                    checked: item.checked,
                };
                if item.key == CommandKey::InspectElement {
                    inspect = Some(row);
                } else {
                    rows.push(row);
                }
            }
        }
    }
    if let Some(row) = inspect {
        rows.push(Row::Separator);
        rows.push(row);
    }
    tidy_separators(rows)
}

/// Quita los separadores del inicio, del final y los seguidos.
fn tidy_separators(rows: Vec<Row>) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::with_capacity(rows.len());
    for row in rows {
        if row == Row::Separator && matches!(out.last(), None | Some(Row::Separator)) {
            continue;
        }
        out.push(row);
    }
    while out.last() == Some(&Row::Separator) {
        out.pop();
    }
    out
}

/// Las filas como entradas del menú propio (la orden de cada una es su posición más uno) y la
/// tabla de lo que hace cada orden.
pub(super) fn to_entries(rows: &[Row]) -> (Vec<MenuEntry>, Vec<Action>) {
    let mut entries = Vec::with_capacity(rows.len());
    let mut actions = Vec::new();
    for row in rows {
        match row {
            Row::Separator => entries.push(MenuEntry::Separator),
            Row::Item {
                label,
                action,
                enabled,
                checked,
            } => {
                actions.push(action.clone());
                entries.push(
                    MenuEntry::item(label.clone(), actions.len())
                        .with_enabled(*enabled)
                        .with_checked(*checked),
                );
            }
        }
    }
    (entries, actions)
}

/// Siguiente paso de zoom desde `current` (factor, 1.0 = 100 %): hacia arriba el primero mayor,
/// hacia abajo el último menor; en los extremos se queda. Lógica pura.
pub(super) fn zoom_next(current: f64, up: bool) -> f64 {
    const EPS: f64 = 0.001;
    if up {
        ZOOM_STEPS
            .iter()
            .copied()
            .find(|s| *s > current + EPS)
            .unwrap_or(ZOOM_STEPS[ZOOM_STEPS.len() - 1])
    } else {
        ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|s| *s < current - EPS)
            .unwrap_or(ZOOM_STEPS[0])
    }
}

/// Zoom en por ciento para el indicador; `None` con el zoom normal. Lógica pura.
pub(super) fn zoom_label(factor: f64) -> Option<u32> {
    let percent = (factor * 100.0).round();
    if !percent.is_finite() || percent <= 0.0 || percent == 100.0 {
        return None;
    }
    Some(percent as u32)
}

/// Origen para mostrar. Un archivo del equipo (`file://`) lo dice así; sin origen (página en
/// blanco o de datos) se dice que no tiene dirección: nunca queda un título que parezca del
/// navegador.
fn origin_shown(origin: &str) -> String {
    let origin = plain_text(origin, 200);
    if origin.eq_ignore_ascii_case("file://") || origin.starts_with("file:") {
        "un archivo de este equipo".to_owned()
    } else if origin.is_empty() || origin.ends_with("://") || origin == "null" {
        "una página sin dirección".to_owned()
    } else {
        origin
    }
}

/// Va primero en todo aviso de página con un campo: el texto de la página no lo puede empujar
/// fuera de la vista (G12-02).
const NOT_OURS: &str = "Esto lo pide el sitio, no TECNO NAV. No escriba aquí su clave maestra.";

/// El aviso de página (`alert`, `confirm`, `prompt`, `beforeunload`) como diálogo propio. El
/// origen siempre queda a la vista: en el título si cabe, y si no, en la primera línea del
/// cuerpo. `offer_mute` agrega «No permitir más». Lógica pura.
pub(super) fn script_dialog(
    kind: ScriptDialogKind,
    origin: &str,
    message: &str,
    default_text: &str,
    offer_mute: bool,
) -> PageDialog {
    let origin = origin_shown(origin);
    let mut text = plain_text(message, MESSAGE_CHARS);
    if kind == ScriptDialogKind::Prompt {
        text = format!("{NOT_OURS}\n\n{text}");
    }
    let (title, body) = match kind {
        ScriptDialogKind::BeforeUnload => (
            "¿Salir de esta página?".to_owned(),
            format!("Es posible que no se guarden los cambios.\n\nPágina: {origin}"),
        ),
        _ => {
            if origin.chars().count() <= TITLE_ORIGIN_CHARS {
                (format!("Mensaje de {origin}"), text)
            } else {
                (
                    "Mensaje de una página".to_owned(),
                    format!("{origin}\n\n{text}"),
                )
            }
        }
    };
    let (confirm, cancel, fields) = match kind {
        ScriptDialogKind::Alert => ("Aceptar", None, Vec::new()),
        ScriptDialogKind::Confirm => ("Aceptar", Some("Cancelar"), Vec::new()),
        ScriptDialogKind::Prompt => (
            "Aceptar",
            Some("Cancelar"),
            vec![PageField {
                label: "Respuesta",
                value: plain_text(default_text, DEFAULT_CHARS),
                secret: false,
            }],
        ),
        ScriptDialogKind::BeforeUnload => ("Salir", Some("Quedarse"), Vec::new()),
    };
    PageDialog {
        title,
        message: body,
        fields,
        confirm,
        cancel,
        extra: offer_mute.then_some("No permitir más"),
        own: false,
        timeout: None,
    }
}

/// El aviso de autenticación básica como diálogo propio: el origen que pide, el reino que
/// declara el servidor (texto suyo, recortado) y, si la conexión no es `https`, la advertencia.
/// Lógica pura.
pub(super) fn auth_dialog(origin: &str, realm: &str) -> PageDialog {
    let shown = origin_shown(origin);
    let mut message = format!("{shown} pide usuario y contraseña.\n{NOT_OURS}");
    let realm = plain_text(realm, REALM_CHARS);
    if !realm.is_empty() {
        message.push_str(&format!("\n\nMensaje del sitio: {realm}"));
    }
    if origin.trim().to_ascii_lowercase().starts_with("http://") {
        message.push_str("\n\nLa conexión no es segura: lo que escriba se envía sin cifrar.");
    }
    PageDialog {
        title: "Iniciar sesión".to_owned(),
        message,
        fields: vec![
            PageField {
                label: "Usuario",
                value: String::new(),
                secret: false,
            },
            PageField {
                label: "Contraseña",
                value: String::new(),
                secret: true,
            },
        ],
        confirm: "Iniciar sesión",
        cancel: Some("Cancelar"),
        extra: None,
        own: false,
        timeout: None,
    }
}

/// Qué se le responde a la página tras el diálogo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Reply {
    /// Aceptar; en un `prompt`, con el texto que escribió la persona.
    Accept(Option<String>),
    Cancel,
}

/// La respuesta a la página según el tipo de aviso y lo que hizo la persona. Un `alert` se
/// acepta siempre (no tiene otra salida). Lógica pura.
pub(super) fn reply_for(kind: ScriptDialogKind, accepted: bool, typed: Option<String>) -> Reply {
    match kind {
        ScriptDialogKind::Alert => Reply::Accept(None),
        ScriptDialogKind::Prompt if accepted => Reply::Accept(Some(typed.unwrap_or_default())),
        ScriptDialogKind::Confirm | ScriptDialogKind::BeforeUnload if accepted => {
            Reply::Accept(None)
        }
        _ => Reply::Cancel,
    }
}

impl FindSession {
    fn new(tab: TabId, text: String, match_case: bool) -> Self {
        Self {
            tab,
            text,
            match_case,
            count: None,
            active: None,
        }
    }
}

// ---- Cableado con el controlador ---------------------------------------------------------

impl App {
    /// Configura la interfaz propia de una vista nueva: qué partes del motor se reemplazan y el
    /// manejador que deja sus eventos en el buzón.
    pub(super) fn configure_interfaz(&self, id: TabId, view: &WebView) {
        // Las descargas y Ctrl+P propios los suma `descargas_flow` sobre las de aquí.
        let options = super::descargas_flow::ui_options_descargas_imprimir(OPTIONS);
        if let Err(err) = view.set_ui_options(options) {
            log::warn!("no se pudo activar la interfaz propia de la vista: {err}");
        }
        let mailbox = self.mailbox.clone();
        view.set_ui_handler(move |event| mailbox.post(AppEvent::Ui(id, event)));
    }

    /// Un evento de la interfaz propia de la vista de la pestaña `id`.
    pub(super) fn on_ui(&mut self, id: TabId, event: UiEvent) {
        // Primero las descargas y el atajo de imprimir (`descargas_flow`), también de una
        // pestaña ya cerrada: lo que no es suyo vuelve y se atiende aquí.
        let Some(event) = self.on_ui_event_descargas_imprimir(id, event) else {
            return;
        };
        if self.strip.get(id).is_none() {
            // Pestaña cerrada: lo que traiga un responder se suelta (menú del motor, aviso
            // cancelado) al salir de aquí.
            return;
        }
        let is_active = self.strip.active_id() == Some(id);
        match event {
            UiEvent::ContextMenu(request) => self.on_page_menu(id, is_active, request),
            UiEvent::FindMatchCount(count) => self.on_find_count(id, Some(count), None),
            UiEvent::FindActiveIndex(index) => self.on_find_count(id, None, Some(index)),
            UiEvent::Shortcut(shortcut) => {
                if is_active {
                    match shortcut {
                        Shortcut::Find => self.on_command(Command::Find),
                        Shortcut::FindNext => self.on_command(Command::FindNext),
                        Shortcut::FindPrevious => self.on_command(Command::FindPrevious),
                        // La impresión sigue siendo la del motor (no se pide este atajo).
                        Shortcut::Print => {}
                    }
                }
            }
            UiEvent::ScriptDialog(request) => self.on_script_dialog(id, is_active, request),
            UiEvent::Auth(request) => self.on_auth(id, is_active, request),
            UiEvent::StatusText(text) => {
                if is_active {
                    self.window.set_status_text(&address::shown(&text));
                }
            }
            UiEvent::ZoomChanged(factor) => {
                if is_active {
                    self.window.set_zoom_label(zoom_label(factor));
                }
            }
            // Las descargas y su avance no se piden: si llegara alguno, se suelta y el motor
            // usa su respuesta por omisión.
            UiEvent::Download(_) | UiEvent::DownloadProgress(_) | UiEvent::SaveCheck(_) => {}
        }
    }

    // ---- Menú de la página ----

    fn on_page_menu(&mut self, id: TabId, is_active: bool, request: ContextMenuRequest) {
        if !is_active || self.window.is_minimized() {
            request.use_engine_menu();
            return;
        }
        let word = request.misspelled().map(str::to_owned);
        match word {
            Some(word) => {
                if let Some(request) = self.ask_spelling(id, request, word) {
                    self.show_page_menu(id, request, None);
                }
            }
            None => self.show_page_menu(id, request, None),
        }
    }

    /// Llegaron las sugerencias de ortografía de un clic derecho en la pestaña `id`.
    pub(super) fn on_spelled_menu(
        &mut self,
        id: TabId,
        request: ContextMenuRequest,
        found: &[String],
    ) {
        // Mientras se buscaban, la persona pudo cambiar de pestaña o minimizar.
        if self.strip.active_id() != Some(id) || self.window.is_minimized() {
            request.dismiss();
            return;
        }
        self.show_page_menu(id, request, Some(found));
    }

    fn show_page_menu(
        &mut self,
        tab: TabId,
        request: ContextMenuRequest,
        spelling: Option<&[String]>,
    ) {
        let (internal, can_back, can_forward) = self
            .strip
            .get(tab)
            .map(|t| {
                (
                    shield::is_internal(t.url()),
                    t.can_go_back(),
                    t.can_go_forward(),
                )
            })
            .unwrap_or_default();
        let rows = plan_page_menu(&MenuInput {
            selection: &request.selection,
            link: request.link.as_deref(),
            image: request.image.as_deref(),
            items: &request.items,
            spelling,
            internal,
            can_back,
            can_forward,
        });
        let (entries, actions) = to_entries(&rows);
        if actions.is_empty() {
            // Nada que ofrecer con seguridad: sale el menú del motor.
            request.use_engine_menu();
            return;
        }
        log::info!("menú de la página: {} entradas", actions.len());
        let chosen = self
            .window
            .pick_page_menu(entries, request.x, request.y)
            .and_then(|command| command.checked_sub(1))
            .and_then(|index| actions.get(index).cloned());
        match chosen {
            Some(Action::Engine(command)) => request.choose(command),
            Some(Action::Correct(text)) => {
                request.dismiss();
                self.correct_word(tab, &text);
            }
            Some(Action::SearchWeb(text)) => {
                request.dismiss();
                if let Some(url) = address::search_url(&text) {
                    self.open_tab_at(&url, OpenPosition::AfterActive, self.context);
                }
            }
            Some(Action::OpenInTab(url)) => {
                request.dismiss();
                self.open_tab_at(&url, OpenPosition::AfterActive, self.context);
            }
            Some(Action::Print) => {
                request.dismiss();
                self.print_active();
            }
            Some(Action::Run(command)) => {
                request.dismiss();
                self.on_command(command);
            }
            None => request.dismiss(),
        }
    }

    // ---- Buscar en la página ----

    /// Ctrl+F, F3, Shift+F3, Ctrl+G y Ctrl+Shift+G.
    pub(super) fn on_find_command(&mut self, command: Command) {
        match command {
            Command::Find => self.open_find(),
            Command::FindNext | Command::FindPrevious => {
                if self.window.find_open() && self.interfaz.find.is_some() {
                    self.find_step(command == Command::FindNext);
                } else {
                    // F3 con la barra cerrada la abre con la última búsqueda.
                    self.open_find();
                }
            }
            _ => {}
        }
    }

    fn active_ready_view(&self) -> Option<(TabId, &WebView)> {
        let id = self.strip.active_id()?;
        match self.slots.get(&id) {
            Some(Slot::Ready(view)) => Some((id, view)),
            _ => None,
        }
    }

    fn open_find(&mut self) {
        if self.window.find_open() {
            self.window.focus_find();
            return;
        }
        let Some((id, _)) = self.active_ready_view() else {
            return;
        };
        let view = FindView {
            text: self.interfaz.last_text.clone(),
            match_case: self.interfaz.last_case,
        };
        if !self.window.show_find(&view) {
            return;
        }
        self.interfaz.find = Some(FindSession::new(id, view.text.clone(), view.match_case));
        if !view.text.is_empty() {
            self.find_run();
        }
    }

    /// Empieza la búsqueda con el texto y la casilla vigentes.
    fn find_run(&mut self) {
        let Some(session) = self.interfaz.find.as_mut() else {
            return;
        };
        session.count = None;
        session.active = None;
        let (tab, text, match_case) = (session.tab, session.text.clone(), session.match_case);
        self.window.set_find_result(None, None);
        if let Some(Slot::Ready(view)) = self.slots.get(&tab) {
            let result = if text.is_empty() {
                view.find_stop()
            } else {
                view.find_start(&text, match_case, false)
            };
            if let Err(err) = result {
                log::warn!("no se pudo buscar en la página: {err}");
            }
        }
    }

    fn find_step(&mut self, forward: bool) {
        let Some(session) = &self.interfaz.find else {
            return;
        };
        if session.text.is_empty() {
            return;
        }
        if let Some(Slot::Ready(view)) = self.slots.get(&session.tab) {
            let result = if forward {
                view.find_next()
            } else {
                view.find_previous()
            };
            if let Err(err) = result {
                log::warn!("no se pudo pasar a otra coincidencia: {err}");
            }
        }
    }

    /// Lo que pidió la barra de búsqueda.
    pub(super) fn on_find_event(&mut self, event: FindEvent) {
        match event {
            FindEvent::Text(text) => {
                let text: String = text.chars().take(FIND_CHARS).collect();
                let Some(session) = self.interfaz.find.as_mut() else {
                    return;
                };
                session.text.clone_from(&text);
                self.interfaz.last_text = text;
                self.find_run();
            }
            FindEvent::Next => self.find_step(true),
            FindEvent::Previous => self.find_step(false),
            FindEvent::MatchCase(on) => {
                let Some(session) = self.interfaz.find.as_mut() else {
                    return;
                };
                session.match_case = on;
                self.interfaz.last_case = on;
                if !session.text.is_empty() {
                    self.find_run();
                }
            }
            FindEvent::Close => self.close_find(true),
        }
    }

    /// Cierra la barra y detiene la búsqueda. Con `refocus`, la página vuelve a tener el foco.
    pub(super) fn close_find(&mut self, refocus: bool) {
        let Some(session) = self.interfaz.find.take() else {
            self.window.hide_find();
            return;
        };
        if let Some(Slot::Ready(view)) = self.slots.get(&session.tab)
            && let Err(err) = view.find_stop()
        {
            log::warn!("no se pudo detener la búsqueda: {err}");
        }
        self.window.hide_find();
        if refocus
            && let Some((_, view)) = self.active_ready_view()
            && let Err(err) = focus_page(&self.window, &self.page_focus_pending, view)
        {
            log::warn!("no se pudo devolver el foco a la página: {err}");
        }
    }

    fn on_find_count(&mut self, id: TabId, count: Option<i32>, active: Option<i32>) {
        let Some(session) = self.interfaz.find.as_mut() else {
            return;
        };
        if session.tab != id {
            return;
        }
        if count.is_some() {
            session.count = count;
        }
        if active.is_some() {
            session.active = active;
        }
        self.window.set_find_result(session.count, session.active);
    }

    // ---- Zoom ----

    /// Ctrl+más y Ctrl+menos: al paso siguiente o anterior.
    pub(super) fn zoom_step(&mut self, up: bool) {
        let Some((_, view)) = self.active_ready_view() else {
            return;
        };
        let current = view.zoom().unwrap_or(1.0);
        self.apply_zoom(zoom_next(current, up));
    }

    /// Ctrl+0 o clic en el indicador: zoom normal.
    pub(super) fn zoom_reset(&mut self) {
        self.apply_zoom(1.0);
    }

    fn apply_zoom(&mut self, factor: f64) {
        let Some((_, view)) = self.active_ready_view() else {
            return;
        };
        match view.set_zoom(factor) {
            Ok(applied) => self.window.set_zoom_label(zoom_label(applied)),
            Err(err) => log::warn!("no se pudo cambiar el zoom: {err}"),
        }
    }

    // ---- Avisos de página ----

    /// ¿Se puede mostrar un aviso de la pestaña `id` ahora? Solo la activa, con la ventana a la
    /// vista y sin silenciar. Si no, el aviso se cancela.
    fn dialog_allowed(&self, id: TabId, is_active: bool) -> bool {
        is_active
            && !self.window.is_minimized()
            && !self.interfaz.muted.contains(&id)
            && self.minimized_since.is_none()
    }

    fn on_script_dialog(&mut self, id: TabId, is_active: bool, request: ScriptDialogRequest) {
        if !self.dialog_allowed(id, is_active) {
            request.cancel();
            return;
        }
        let kind = request.kind;
        let shown = self.interfaz.dialogs.entry(id).or_insert(0);
        let offer_mute = *shown >= DIALOGS_BEFORE_MUTE - 1;
        *shown += 1;
        log::info!("aviso de página: {kind:?}");
        let spec = script_dialog(
            kind,
            &request.origin,
            &request.message,
            &request.default_text,
            offer_mute,
        );
        let (accepted, typed) = match self.window.show_page_dialog(&spec) {
            PageAnswer::Accepted(values) => (
                true,
                values.first().map(|secret| secret.expose().to_owned()),
            ),
            PageAnswer::Extra => {
                self.interfaz.muted.insert(id);
                (false, None)
            }
            PageAnswer::Cancelled => (false, None),
        };
        match reply_for(kind, accepted, typed) {
            Reply::Accept(text) => request.accept(text.as_deref()),
            Reply::Cancel => request.cancel(),
        }
    }

    fn on_auth(&mut self, id: TabId, is_active: bool, request: AuthRequest) {
        if !self.dialog_allowed(id, is_active) {
            request.cancel();
            return;
        }
        log::info!("autenticación pedida");
        let spec = auth_dialog(&request.origin, &request.realm);
        match self.window.show_page_dialog(&spec) {
            PageAnswer::Accepted(values) if values.len() >= 2 => {
                // Las copias van en `Zeroizing`; los `Secret` de la interfaz se borran al soltarse.
                request.submit(Credentials {
                    username: Zeroizing::new(values[0].expose().to_owned()),
                    password: Zeroizing::new(values[1].expose().to_owned()),
                });
            }
            _ => request.cancel(),
        }
    }

    // ---- Cambios de pestaña y de página ----

    /// Cambió la pestaña activa: la barra de búsqueda se cierra (es de la pestaña anterior), la
    /// burbuja de estado se esconde y el indicador de zoom sigue a la pestaña nueva.
    pub(super) fn interfaz_tab_changed(&mut self) {
        self.close_find(false);
        self.window.set_status_text("");
        let label = self
            .active_ready_view()
            .and_then(|(_, view)| view.zoom().ok())
            .and_then(zoom_label);
        self.window.set_zoom_label(label);
    }

    /// La pestaña `id` navegó: su búsqueda ya no vale (el contador se vacía) y sus avisos de
    /// página empiezan de cero.
    pub(super) fn interfaz_page_changed(&mut self, id: TabId) {
        self.interfaz.dialogs.remove(&id);
        self.interfaz.muted.remove(&id);
        if let Some(session) = self.interfaz.find.as_mut()
            && session.tab == id
            && (session.count.is_some() || session.active.is_some())
        {
            session.count = None;
            session.active = None;
            self.window.set_find_result(None, None);
        }
    }

    /// Una pestaña se cerró: se olvida lo suyo.
    pub(super) fn interfaz_tab_closed(&mut self, id: TabId) {
        self.interfaz.dialogs.remove(&id);
        self.interfaz.muted.remove(&id);
        // Un CSV de contraseñas a medio enviar desde esta pestaña no se queda en memoria.
        self.vault.tab_closed(id.get());
        self.gesture_tab_closed(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i32, name: &str, label: &str, kind: MenuItemKind) -> MenuItem {
        MenuItem {
            id,
            name: name.to_owned(),
            key: CommandKey::from_name(name),
            label: label.to_owned(),
            enabled: true,
            checked: false,
            kind,
            children: Vec::new(),
        }
    }

    fn cmd(id: i32, name: &str, label: &str) -> MenuItem {
        item(id, name, label, MenuItemKind::Command)
    }

    fn sep() -> MenuItem {
        item(-1, "other", "", MenuItemKind::Separator)
    }

    fn more_tools() -> MenuItem {
        let mut m = item(
            52890,
            "moreTools",
            "Más herramientas",
            MenuItemKind::Submenu,
        );
        m.children.push(cmd(50460, "share", "Share"));
        m
    }

    fn labels(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Item { label, .. } => label.clone(),
                Row::Separator => "---".to_owned(),
            })
            .collect()
    }

    // Menús tal como los mandó el motor en el laboratorio (158.0.4370.45).
    fn engine_page() -> Vec<MenuItem> {
        let mut back = cmd(33000, "back", "Atrás");
        back.enabled = false;
        vec![
            back,
            cmd(33001, "forward", "Avanzar"),
            cmd(33002, "reload", "Actualizar"),
            sep(),
            cmd(35004, "saveAs", "Guardar como"),
            cmd(35003, "print", "Imprimir"),
            sep(),
            more_tools(),
            sep(),
            cmd(50162, "inspectElement", "Inspeccionar"),
        ]
    }

    fn engine_link() -> Vec<MenuItem> {
        vec![
            cmd(
                50101,
                "openLinkInNewWindow",
                "Abrir vínculo en una nueva ventana",
            ),
            sep(),
            cmd(50103, "saveLinkAs", "Guardar vínculo como"),
            cmd(50104, "copyLinkLocation", "Copiar vínculo"),
            sep(),
            more_tools(),
            sep(),
            cmd(50162, "inspectElement", "Inspeccionar"),
        ]
    }

    fn engine_image() -> Vec<MenuItem> {
        vec![
            cmd(50120, "saveImageAs", "Guardar imagen como"),
            cmd(50122, "copyImage", "Copiar imagen"),
            cmd(50121, "copyImageLocation", "Copiar vínculo de imagen"),
            sep(),
            more_tools(),
            sep(),
            cmd(50162, "inspectElement", "Inspeccionar"),
        ]
    }

    fn engine_editable() -> Vec<MenuItem> {
        let mut undo = cmd(50154, "undo", "Deshacer");
        undo.enabled = false;
        vec![
            cmd(50220, "emoji", "Emoji"),
            sep(),
            cmd(52999, "other", "Importar contraseñas"),
            sep(),
            undo,
            cmd(50155, "redo", "Rehacer"),
            sep(),
            cmd(50151, "cut", "Cortar"),
            cmd(50150, "copy", "Copiar"),
            cmd(50152, "paste", "Pegar"),
            cmd(50157, "pasteAndMatchStyle", "Pegar como texto sin formato"),
            cmd(50156, "selectAll", "Seleccionar todo"),
            sep(),
            item(
                57328,
                "other",
                "Dirección de escrituras",
                MenuItemKind::Submenu,
            ),
            sep(),
            more_tools(),
            sep(),
            cmd(50162, "inspectElement", "Inspeccionar"),
        ]
    }

    fn engine_selection() -> Vec<MenuItem> {
        vec![
            cmd(50150, "copy", "Copiar"),
            cmd(50158, "copyLinkToHighlight", "Copiar vínculo para resaltar"),
            cmd(35003, "print", "Imprimir"),
            sep(),
            more_tools(),
            sep(),
            cmd(50162, "inspectElement", "Inspeccionar"),
        ]
    }

    #[test]
    fn menu_de_pagina_en_espanol_sin_lo_de_edge() {
        let items = engine_page();
        let rows = plan_page_menu(&MenuInput {
            selection: "",
            link: None,
            image: None,
            items: &items,
            spelling: None,
            ..MenuInput::default()
        });
        assert_eq!(
            labels(&rows),
            [
                "Atrás",
                "Adelante",
                "Recargar",
                "---",
                "Guardar página como…",
                "Imprimir…",
                "---",
                "Inspeccionar (para desarrolladores)"
            ]
        );
        // Sin página anterior, «Atrás» sale apagado como su flecha.
        assert!(matches!(&rows[0], Row::Item { enabled: false, .. }));
    }

    #[test]
    fn menu_de_pagina_interna_deja_solo_lo_de_lectura_y_usa_la_franja() {
        let items = engine_page();
        let rows = plan_page_menu(&MenuInput {
            items: &items,
            internal: true,
            can_back: true,
            can_forward: false,
            ..MenuInput::default()
        });
        assert_eq!(
            labels(&rows),
            [
                "Atrás",
                "Adelante",
                "Recargar",
                "---",
                "Imprimir…",
                "---",
                "Inspeccionar (para desarrolladores)"
            ]
        );
        // El estado lo da la franja, no el motor (que mandó «Atrás» desactivado).
        assert!(matches!(&rows[0], Row::Item { enabled: true, .. }));
        assert!(matches!(&rows[1], Row::Item { enabled: false, .. }));
        // En un sitio web también: el menú no contradice a las flechas.
        let normal = plan_page_menu(&MenuInput {
            items: &items,
            can_back: true,
            ..MenuInput::default()
        });
        assert!(matches!(
            &normal[0],
            Row::Item {
                enabled: true,
                action: Action::Run(Command::Back),
                ..
            }
        ));
    }

    #[test]
    fn menu_de_pagina_interna_copia_solo_con_seleccion_y_sin_busqueda() {
        let items = engine_selection();
        let with = plan_page_menu(&MenuInput {
            selection: "texto",
            items: &items,
            internal: true,
            ..MenuInput::default()
        });
        assert_eq!(
            labels(&with),
            [
                "Copiar",
                "Imprimir…",
                "---",
                "Inspeccionar (para desarrolladores)"
            ]
        );
        let without = plan_page_menu(&MenuInput {
            items: &items,
            internal: true,
            ..MenuInput::default()
        });
        assert!(!labels(&without).contains(&"Copiar".to_owned()));
    }

    #[test]
    fn menu_de_pagina_interna_en_campo_editable_conserva_la_edicion() {
        let items = engine_editable();
        let rows = plan_page_menu(&MenuInput {
            items: &items,
            internal: true,
            ..MenuInput::default()
        });
        let shown = labels(&rows);
        for expected in ["Cortar", "Copiar", "Pegar", "Deshacer"] {
            assert!(shown.contains(&expected.to_owned()), "{expected}");
        }
        assert_eq!(
            shown.last().map(String::as_str),
            Some("Inspeccionar (para desarrolladores)")
        );
        assert_eq!(label_for(CommandKey::Delete), Some("Borrar"));
    }

    #[test]
    fn las_sugerencias_de_ortografia_van_primero() {
        let items = [
            cmd(41000, "spellcheck", ""),
            sep(),
            cmd(50151, "cut", "Cortar"),
        ];
        let input = |spelling| MenuInput {
            selection: "naciemiento",
            link: None,
            image: None,
            items: &items,
            spelling,
            ..MenuInput::default()
        };
        let found = ["nacimiento".to_owned(), "nacimientos".to_owned()];
        let rows = plan_page_menu(&input(Some(&found)));
        assert_eq!(
            labels(&rows),
            [
                "nacimiento",
                "nacimientos",
                "---",
                "Buscar «naciemiento» en la web",
                "---",
                "Cortar"
            ]
        );
        let (_, actions) = to_entries(&rows);
        assert_eq!(actions[0], Action::Correct("nacimiento".into()));
        // Sin sugerencias se dice, en una fila apagada.
        let rows = plan_page_menu(&input(Some(&[])));
        assert_eq!(labels(&rows)[0], "Sin sugerencias de ortografía");
        assert!(matches!(&rows[0], Row::Item { enabled: false, .. }));
        // Sin palabra marcada no hay nada de ortografía.
        assert_eq!(
            labels(&plan_page_menu(&input(None)))[0],
            "Buscar «naciemiento» en la web"
        );
    }

    #[test]
    fn menu_de_enlace_abre_en_pestana_propia_y_sin_ventana_nueva() {
        let items = engine_link();
        let rows = plan_page_menu(&MenuInput {
            selection: "",
            link: Some("https://ejemplo.com/a"),
            image: None,
            items: &items,
            spelling: None,
            ..MenuInput::default()
        });
        assert_eq!(
            labels(&rows),
            [
                "Abrir enlace en pestaña nueva",
                "---",
                "Guardar enlace como…",
                "Copiar dirección del enlace",
                "---",
                "Inspeccionar (para desarrolladores)"
            ]
        );
        assert_eq!(
            rows[0],
            Row::Item {
                label: "Abrir enlace en pestaña nueva".into(),
                action: Action::OpenInTab("https://ejemplo.com/a".into()),
                enabled: true,
                checked: false,
            }
        );
        // «Abrir en ventana nueva» del motor no está.
        assert!(!labels(&rows).iter().any(|l| l.contains("ventana")));
    }

    #[test]
    fn enlace_que_no_es_web_no_se_abre_desde_el_menu() {
        let items = engine_link();
        for link in [
            "javascript:alert(1)",
            "data:text/html,x",
            "file:///c:/a",
            "mailto:a@b.c",
        ] {
            let rows = plan_page_menu(&MenuInput {
                selection: "",
                link: Some(link),
                image: None,
                items: &items,
                spelling: None,
                ..MenuInput::default()
            });
            assert!(
                !labels(&rows).contains(&"Abrir enlace en pestaña nueva".to_owned()),
                "{link}"
            );
        }
        assert!(is_web_url("HTTPS://ejemplo.com"));
        assert!(is_web_url(" http://127.0.0.1:8080/x "));
        assert!(!is_web_url("http:ejemplo.com"));
        assert!(!is_web_url("ftp://ejemplo.com"));
        assert!(!is_web_url(""));
    }

    #[test]
    fn menu_de_imagen() {
        let items = engine_image();
        let rows = plan_page_menu(&MenuInput {
            selection: "",
            link: None,
            image: Some("https://ejemplo.com/f.png"),
            items: &items,
            spelling: None,
            ..MenuInput::default()
        });
        assert_eq!(
            labels(&rows),
            [
                "Abrir imagen en pestaña nueva",
                "---",
                "Guardar imagen como…",
                "Copiar imagen",
                "Copiar dirección de la imagen",
                "---",
                "Inspeccionar (para desarrolladores)"
            ]
        );
    }

    #[test]
    fn menu_de_campo_editable_oculta_lo_sin_traduccion() {
        let items = engine_editable();
        let rows = plan_page_menu(&MenuInput {
            selection: "",
            link: None,
            image: None,
            items: &items,
            spelling: None,
            ..MenuInput::default()
        });
        assert_eq!(
            labels(&rows),
            [
                "Emoji",
                "---",
                "Deshacer",
                "Rehacer",
                "---",
                "Cortar",
                "Copiar",
                "Pegar",
                "Pegar como texto sin formato",
                "Seleccionar todo",
                "---",
                "Inspeccionar (para desarrolladores)"
            ]
        );
        // «Importar contraseñas» y «Dirección de escritura» (sin nombre canónico) no salen.
        assert!(!labels(&rows).iter().any(|l| l.contains("contraseñas")));
        assert!(!labels(&rows).iter().any(|l| l.contains("escritura")));
    }

    #[test]
    fn menu_de_texto_seleccionado_busca_en_la_web() {
        let items = engine_selection();
        let rows = plan_page_menu(&MenuInput {
            selection: "  navegador   liviano ",
            link: None,
            image: None,
            items: &items,
            spelling: None,
            ..MenuInput::default()
        });
        assert_eq!(
            labels(&rows),
            [
                "Buscar «navegador liviano» en la web",
                "---",
                "Copiar",
                "Imprimir…",
                "---",
                "Inspeccionar (para desarrolladores)"
            ]
        );
        assert_eq!(
            rows[0],
            Row::Item {
                label: "Buscar «navegador liviano» en la web".into(),
                action: Action::SearchWeb("  navegador   liviano ".into()),
                enabled: true,
                checked: false,
            }
        );
    }

    #[test]
    fn la_etiqueta_de_busqueda_se_recorta_a_32_caracteres() {
        let largo = "palabra ".repeat(20);
        let label = search_label(&largo).unwrap();
        // «Buscar «» en la web» más 32 caracteres y «…».
        assert_eq!(
            label,
            format!("Buscar «{}…» en la web", "palabra palabra palabra palabra")
        );
        assert_eq!(
            search_label("hola").as_deref(),
            Some("Buscar «hola» en la web")
        );
        assert_eq!(search_label("   \n\t "), None);
        assert_eq!(search_label(""), None);
        // Justo 32: no se recorta.
        let justo = "a".repeat(32);
        assert_eq!(
            search_label(&justo),
            Some(format!("Buscar «{justo}» en la web"))
        );
        // Los saltos de línea de la selección no parten la etiqueta.
        assert_eq!(
            search_label("uno\ndos").as_deref(),
            Some("Buscar «uno dos» en la web")
        );
    }

    #[test]
    fn sin_nada_que_ofrecer_no_queda_menu() {
        // Solo cosas ocultas: ninguna fila, sale el menú del motor.
        let items = vec![
            more_tools(),
            sep(),
            cmd(1, "other", "Algo de Edge"),
            cmd(2, "share", "Compartir"),
        ];
        let rows = plan_page_menu(&MenuInput {
            selection: "",
            link: None,
            image: None,
            items: &items,
            spelling: None,
            ..MenuInput::default()
        });
        assert!(to_entries(&rows).1.is_empty());
    }

    #[test]
    fn los_separadores_no_quedan_al_borde_ni_repetidos() {
        let rows = tidy_separators(vec![
            Row::Separator,
            Row::Separator,
            Row::Item {
                label: "a".into(),
                action: Action::Engine(1),
                enabled: true,
                checked: false,
            },
            Row::Separator,
            Row::Separator,
            Row::Item {
                label: "b".into(),
                action: Action::Engine(2),
                enabled: true,
                checked: false,
            },
            Row::Separator,
        ]);
        assert_eq!(labels(&rows), ["a", "---", "b"]);
    }

    #[test]
    fn imprimir_abre_la_pantalla_propia() {
        let items = vec![cmd(7, "print", "Imprimir"), cmd(8, "reload", "Recargar")];
        let rows = plan_page_menu(&MenuInput {
            selection: "",
            link: None,
            image: None,
            items: &items,
            spelling: None,
            ..MenuInput::default()
        });
        let (_, actions) = to_entries(&rows);
        assert!(actions.contains(&Action::Print));
        assert!(!actions.contains(&Action::Engine(7)));
        assert!(actions.contains(&Action::Engine(8)));
    }

    #[test]
    fn las_ordenes_del_menu_apuntan_a_su_accion() {
        let items = engine_link();
        let rows = plan_page_menu(&MenuInput {
            selection: "",
            link: Some("https://ejemplo.com/a"),
            image: None,
            items: &items,
            spelling: None,
            ..MenuInput::default()
        });
        let (entries, actions) = to_entries(&rows);
        assert_eq!(entries.len(), rows.len());
        assert_eq!(
            actions[0],
            Action::OpenInTab("https://ejemplo.com/a".into())
        );
        assert_eq!(actions[1], Action::Engine(50103));
        assert_eq!(actions[2], Action::Engine(50104));
        match &entries[0] {
            MenuEntry::Item { command, .. } => assert_eq!(*command, 1),
            other => panic!("se esperaba una orden: {other:?}"),
        }
    }

    #[test]
    fn toda_clave_traducible_tiene_texto_en_espanol() {
        for (key, text) in [
            (CommandKey::Back, "Atrás"),
            (CommandKey::Forward, "Adelante"),
            (CommandKey::Reload, "Recargar"),
            (CommandKey::SaveAs, "Guardar página como…"),
            (CommandKey::Print, "Imprimir…"),
            (CommandKey::Copy, "Copiar"),
            (CommandKey::Cut, "Cortar"),
            (CommandKey::Paste, "Pegar"),
            (CommandKey::PasteAsPlainText, "Pegar como texto sin formato"),
            (CommandKey::SelectAll, "Seleccionar todo"),
            (CommandKey::CopyLinkLocation, "Copiar dirección del enlace"),
            (CommandKey::SaveLinkAs, "Guardar enlace como…"),
            (CommandKey::SaveImageAs, "Guardar imagen como…"),
            (CommandKey::CopyImage, "Copiar imagen"),
            (
                CommandKey::CopyImageLocation,
                "Copiar dirección de la imagen",
            ),
            (
                CommandKey::InspectElement,
                "Inspeccionar (para desarrolladores)",
            ),
            (CommandKey::Emoji, "Emoji"),
        ] {
            assert_eq!(label_for(key), Some(text));
        }
        for key in [
            CommandKey::Other,
            CommandKey::Share,
            CommandKey::MoreTools,
            CommandKey::OpenLinkInNewWindow,
            CommandKey::Translate,
            CommandKey::ReadAloud,
            CommandKey::WebCapture,
            CommandKey::SearchImage,
            CommandKey::Spellcheck,
        ] {
            assert_eq!(label_for(key), None, "{key:?} debía ocultarse");
        }
    }

    #[test]
    fn pasos_de_zoom_de_chrome() {
        let pasos = [
            25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500,
        ];
        let en_por_ciento: Vec<u32> = ZOOM_STEPS
            .iter()
            .map(|s| (s * 100.0).round() as u32)
            .collect();
        assert_eq!(en_por_ciento, pasos);
        // Hacia arriba desde 100 %.
        assert_eq!(zoom_next(1.0, true), 1.1);
        assert_eq!(zoom_next(1.1, true), 1.25);
        assert_eq!(zoom_next(1.0, false), 0.9);
        assert_eq!(zoom_next(0.9, false), 0.8);
        // Entre dos pasos salta al más cercano en esa dirección.
        assert_eq!(zoom_next(1.05, true), 1.1);
        assert_eq!(zoom_next(1.05, false), 1.0);
        // En los extremos se queda.
        assert_eq!(zoom_next(5.0, true), 5.0);
        assert_eq!(zoom_next(0.25, false), 0.25);
        assert_eq!(zoom_next(9.0, true), 5.0);
        assert_eq!(zoom_next(0.0, false), 0.25);
        // Recorrer todos los pasos hacia arriba y hacia abajo.
        let mut z = 0.25;
        for expected in &ZOOM_STEPS[1..] {
            z = zoom_next(z, true);
            assert_eq!(z, *expected);
        }
        for expected in ZOOM_STEPS[..ZOOM_STEPS.len() - 1].iter().rev() {
            z = zoom_next(z, false);
            assert_eq!(z, *expected);
        }
    }

    #[test]
    fn indicador_de_zoom_solo_si_no_es_100() {
        assert_eq!(zoom_label(1.0), None);
        assert_eq!(zoom_label(1.001), None);
        assert_eq!(zoom_label(1.1), Some(110));
        assert_eq!(zoom_label(0.67), Some(67));
        assert_eq!(zoom_label(5.0), Some(500));
        assert_eq!(zoom_label(0.25), Some(25));
        assert_eq!(zoom_label(f64::NAN), None);
        assert_eq!(zoom_label(0.0), None);
    }

    #[test]
    fn alert_con_el_origen_en_el_titulo() {
        let d = script_dialog(
            ScriptDialogKind::Alert,
            "https://ejemplo.com",
            "Hola\r\nmundo",
            "",
            false,
        );
        assert_eq!(d.title, "Mensaje de https://ejemplo.com");
        assert_eq!(d.message, "Hola\nmundo");
        assert_eq!(d.confirm, "Aceptar");
        assert_eq!(d.cancel, None);
        assert!(d.fields.is_empty() && d.extra.is_none());
    }

    #[test]
    fn un_origen_largo_va_en_el_cuerpo_sin_recortar() {
        let origin = "https://cuentas.google.com.pagina-falsa.example:8443";
        let d = script_dialog(ScriptDialogKind::Confirm, origin, "¿Seguro?", "", false);
        assert_eq!(d.title, "Mensaje de una página");
        assert!(d.message.starts_with(origin));
        assert!(d.message.ends_with("¿Seguro?"));
        assert_eq!(d.cancel, Some("Cancelar"));
    }

    #[test]
    fn una_pagina_sin_origen_no_se_hace_pasar_por_el_navegador() {
        let d = script_dialog(ScriptDialogKind::Alert, "", "Texto", "", false);
        assert_eq!(d.title, "Mensaje de una página sin dirección");
        assert_eq!(d.message, "Texto");
        let d = script_dialog(ScriptDialogKind::Alert, "null", "Texto", "", false);
        assert!(d.title.contains("sin dirección"));
        let d = script_dialog(ScriptDialogKind::Alert, "file://", "Texto", "", false);
        assert_eq!(d.title, "Mensaje de un archivo de este equipo");
    }

    #[test]
    fn prompt_trae_su_texto_por_omision() {
        let d = script_dialog(
            ScriptDialogKind::Prompt,
            "https://a.com",
            "¿Nombre?",
            "Ana",
            false,
        );
        assert_eq!(d.fields.len(), 1);
        assert_eq!(d.fields[0].value, "Ana");
        assert!(d.message.starts_with(NOT_OURS) && d.message.ends_with("¿Nombre?"));
        assert!(!d.own && d.timeout.is_none());
        assert!(!d.fields[0].secret);
        assert_eq!(d.cancel, Some("Cancelar"));
    }

    #[test]
    fn beforeunload_usa_el_texto_del_navegador_y_no_el_de_la_pagina() {
        let d = script_dialog(
            ScriptDialogKind::BeforeUnload,
            "https://a.com",
            "Su banco le pide que instale esto",
            "",
            false,
        );
        assert_eq!(d.title, "¿Salir de esta página?");
        assert!(
            d.message
                .starts_with("Es posible que no se guarden los cambios.")
        );
        assert!(d.message.contains("https://a.com"));
        assert!(!d.message.contains("banco"));
        assert_eq!(d.confirm, "Salir");
        assert_eq!(d.cancel, Some("Quedarse"));
    }

    #[test]
    fn el_mensaje_de_la_pagina_es_texto_plano_y_recortado() {
        // Control, marcas de dirección de escritura y espacios de más.
        assert_eq!(plain_text("\u{7}a\u{202E}b\u{0}c", 100), "abc");
        assert_eq!(plain_text("a\n\n\n\n\nb", 100), "a\n\nb");
        assert_eq!(plain_text("  hola  ", 100), "hola");
        let largo = "x".repeat(MESSAGE_CHARS + 100);
        let d = script_dialog(ScriptDialogKind::Alert, "https://a.com", &largo, "", false);
        assert_eq!(d.message.chars().count(), MESSAGE_CHARS + 1);
        assert!(d.message.ends_with('…'));
        // Recorta por caracteres, no por bytes.
        assert_eq!(plain_text("ñandú", 3), "ñan…");
    }

    #[test]
    fn la_pagina_no_puede_disfrazar_su_origen_con_el_mensaje() {
        // Un mensaje que imita el título del navegador queda como texto plano debajo del origen.
        let d = script_dialog(
            ScriptDialogKind::Alert,
            "https://malo.example",
            "TECNO NAV: su sesión venció",
            "",
            false,
        );
        assert_eq!(d.title, "Mensaje de https://malo.example");
        assert_eq!(d.message, "TECNO NAV: su sesión venció");
    }

    #[test]
    fn ofrece_no_permitir_mas_desde_el_tercero() {
        let con = script_dialog(ScriptDialogKind::Alert, "https://a.com", "x", "", true);
        assert_eq!(con.extra, Some("No permitir más"));
        let sin = script_dialog(ScriptDialogKind::Alert, "https://a.com", "x", "", false);
        assert_eq!(sin.extra, None);
    }

    #[test]
    fn autenticacion_muestra_origen_reino_y_oculta_la_clave() {
        let d = auth_dialog("https://intranet.example", "Zona privada");
        assert_eq!(d.title, "Iniciar sesión");
        assert!(
            d.message
                .starts_with("https://intranet.example pide usuario y contraseña.")
        );
        assert!(d.message.contains("Mensaje del sitio: Zona privada"));
        // Antes que cualquier texto del sitio.
        assert!(d.message.find(NOT_OURS) < d.message.find("Mensaje del sitio"));
        assert!(!d.own);
        assert!(!d.message.contains("no es segura"));
        assert_eq!(d.fields.len(), 2);
        assert_eq!(d.fields[0].label, "Usuario");
        assert!(!d.fields[0].secret);
        assert_eq!(d.fields[1].label, "Contraseña");
        assert!(d.fields[1].secret);
        assert_eq!(d.confirm, "Iniciar sesión");
        assert_eq!(d.cancel, Some("Cancelar"));
    }

    #[test]
    fn autenticacion_por_http_avisa_que_va_sin_cifrar() {
        let d = auth_dialog("http://router.local", "");
        assert!(d.message.contains("no es segura"));
        assert!(!d.message.contains("Mensaje del sitio"));
        // El reino largo se recorta.
        let largo = "r".repeat(REALM_CHARS + 50);
        let d = auth_dialog("https://a.com", &largo);
        let line = d
            .message
            .lines()
            .find(|l| l.starts_with("Mensaje del sitio"))
            .unwrap();
        assert_eq!(
            line.chars().count(),
            "Mensaje del sitio: ".chars().count() + REALM_CHARS + 1
        );
    }

    #[test]
    fn respuestas_a_la_pagina_por_tipo_de_aviso() {
        use ScriptDialogKind::*;
        // `alert` siempre se acepta: no tiene otra salida.
        assert_eq!(reply_for(Alert, false, None), Reply::Accept(None));
        assert_eq!(reply_for(Alert, true, None), Reply::Accept(None));
        assert_eq!(reply_for(Confirm, true, None), Reply::Accept(None));
        assert_eq!(reply_for(Confirm, false, None), Reply::Cancel);
        assert_eq!(
            reply_for(Prompt, true, Some("Ana".into())),
            Reply::Accept(Some("Ana".into()))
        );
        // Un `prompt` aceptado sin texto responde con el texto vacío.
        assert_eq!(
            reply_for(Prompt, true, None),
            Reply::Accept(Some(String::new()))
        );
        assert_eq!(reply_for(Prompt, false, Some("Ana".into())), Reply::Cancel);
        assert_eq!(reply_for(BeforeUnload, true, None), Reply::Accept(None));
        assert_eq!(reply_for(BeforeUnload, false, None), Reply::Cancel);
    }

    #[test]
    fn la_busqueda_en_la_web_ignora_lo_que_parezca_direccion() {
        assert_eq!(
            address::search_url("ejemplo.com").as_deref(),
            Some("https://www.google.com/search?q=ejemplo.com")
        );
        assert_eq!(address::search_url("   "), None);
    }

    #[test]
    fn las_opciones_de_la_vista_dejan_fuera_descargas_e_impresion() {
        const {
            assert!(OPTIONS.context_menu && OPTIONS.dialogs && OPTIONS.status_bar);
            assert!(!OPTIONS.zoom_control && OPTIONS.find_shortcuts);
            assert!(!OPTIONS.downloads && !OPTIONS.print_shortcut);
        }
    }
}

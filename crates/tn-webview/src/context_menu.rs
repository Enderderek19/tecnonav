//! Menú de clic derecho propio (`ContextMenuRequested`).
//!
//! El motor entrega la lista de comandos que ofrece para el elemento pulsado (con etiquetas en
//! el idioma del sistema). La aplicación arma su propio menú con textos en español y responde
//! con el id del comando elegido; el motor lo ejecuta. Los textos del motor no se usan para
//! decidir nada: la clave interna sale del nombre canónico en inglés ([`CommandKey`]).
//!
//! Nada de lo que contiene la petición (dirección del enlace o de la imagen, texto
//! seleccionado) va a registros (regla 6).

use std::{fmt, rc::Rc};

use webview2_com::{
    ContextMenuRequestedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_CHECK_BOX, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_RADIO,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU,
        ICoreWebView2, ICoreWebView2_11, ICoreWebView2ContextMenuItem,
        ICoreWebView2ContextMenuItemCollection, ICoreWebView2ContextMenuRequestedEventArgs,
        ICoreWebView2Controller,
    },
};
use windows::{
    Win32::Foundation::{POINT, RECT},
    core::Interface,
};

use crate::{Result, Shared, UiEvent, read_string, ui::truncate_chars};

/// Máximo de caracteres del texto seleccionado que se entrega.
pub const SELECTION_LIMIT: usize = 256;
/// Tope de elementos por nivel y de niveles de submenú (el motor ofrece muchos menos).
const MAX_ITEMS: u32 = 64;
const MAX_DEPTH: u8 = 4;

/// Sobre qué se hizo clic. El orden de prioridad es: campo editable, enlace, imagen, audio,
/// video, texto seleccionado y, si nada de eso, la página.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextTarget {
    Page,
    Image,
    Selection,
    Link,
    Editable,
    Audio,
    Video,
}

impl ContextTarget {
    /// Clasifica a partir de lo que dice el motor (`COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND`:
    /// 0 página, 1 imagen, 2 texto seleccionado, 3 audio, 4 video). Lógica pura.
    pub fn classify(kind_raw: i32, editable: bool, has_link: bool) -> Self {
        if editable {
            Self::Editable
        } else if has_link {
            Self::Link
        } else {
            match kind_raw {
                1 => Self::Image,
                2 => Self::Selection,
                3 => Self::Audio,
                4 => Self::Video,
                _ => Self::Page,
            }
        }
    }
}

/// Clave interna de un comando del motor, a partir de su nombre canónico en inglés
/// (`ICoreWebView2ContextMenuItem.Name`). Un nombre que no se reconoce queda como `Other`: la
/// aplicación puede mostrarlo con la etiqueta del motor o esconderlo.
///
/// Nombres vistos en un motor real (158.0.4370.45, laboratorio del 2026-11-28): `back`,
/// `forward`, `reload`, `saveAs`, `print`, `moreTools`, `share`, `inspectElement`,
/// `openLinkInNewWindow`, `saveLinkAs`, `copyLinkLocation`, `saveImageAs`, `copyImage`,
/// `copyImageLocation`, `magnifyImage`, `emoji`, `undo`, `redo`, `cut`, `copy`, `paste`,
/// `pasteAndMatchStyle`, `selectAll`. Los elementos que el motor añade sin nombre canónico
/// (por ejemplo «Importar contraseñas» o «Dirección de escritura») llegan con el nombre
/// `other` y la clave `Other`: la aplicación debe ocultarlos o mostrarlos con su etiqueta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommandKey {
    Back,
    Forward,
    Reload,
    SaveAs,
    Print,
    Share,
    /// Submenú «Más herramientas» del motor (compartir, ampliar imagen...).
    MoreTools,
    Cut,
    Copy,
    Paste,
    PasteAsPlainText,
    SelectAll,
    Undo,
    Redo,
    Delete,
    Emoji,
    OpenLinkInNewTab,
    OpenLinkInNewWindow,
    OpenLinkInIncognito,
    CopyLinkLocation,
    SaveLinkAs,
    SaveImageAs,
    CopyImage,
    CopyImageLocation,
    OpenImageInNewTab,
    SearchImage,
    CopyVideoLocation,
    SaveVideoAs,
    CopyAudioLocation,
    SaveAudioAs,
    Loop,
    Controls,
    ShowControls,
    PictureInPicture,
    SearchSelection,
    Spellcheck,
    LanguageSettings,
    InspectElement,
    ViewSource,
    WebCapture,
    Translate,
    ReadAloud,
    Other,
}

impl CommandKey {
    /// Clave a partir del nombre canónico. No distingue mayúsculas ni espacios, guiones o
    /// guiones bajos. Lógica pura.
    pub fn from_name(name: &str) -> Self {
        let norm: String = name
            .chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .map(|c| c.to_ascii_lowercase())
            .collect();
        match norm.as_str() {
            "back" => Self::Back,
            "forward" => Self::Forward,
            "reload" => Self::Reload,
            "saveas" | "savepageas" => Self::SaveAs,
            "print" => Self::Print,
            "share" => Self::Share,
            "moretools" => Self::MoreTools,
            "cut" => Self::Cut,
            "copy" => Self::Copy,
            "paste" => Self::Paste,
            "pasteasplaintext" | "pasteandmatchstyle" => Self::PasteAsPlainText,
            "selectall" => Self::SelectAll,
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            "delete" => Self::Delete,
            "emoji" => Self::Emoji,
            "openlinkinnewtab" => Self::OpenLinkInNewTab,
            "openlinkinnewwindow" => Self::OpenLinkInNewWindow,
            "openlinkinincognito" | "openlinkininprivatewindow" => Self::OpenLinkInIncognito,
            "copylinklocation" | "copylinkaddress" => Self::CopyLinkLocation,
            "savelinkas" => Self::SaveLinkAs,
            "saveimageas" => Self::SaveImageAs,
            "copyimage" => Self::CopyImage,
            "copyimagelocation" | "copyimageaddress" => Self::CopyImageLocation,
            "openimageinnewtab" => Self::OpenImageInNewTab,
            "searchimage" | "searchimagewith" => Self::SearchImage,
            "copyvideolocation" | "copyvideoaddress" => Self::CopyVideoLocation,
            "savevideoas" => Self::SaveVideoAs,
            "copyaudiolocation" | "copyaudioaddress" => Self::CopyAudioLocation,
            "saveaudioas" => Self::SaveAudioAs,
            "loop" => Self::Loop,
            "controls" => Self::Controls,
            "showcontrols" => Self::ShowControls,
            "pictureinpicture" => Self::PictureInPicture,
            "searchselection" | "searchwebfor" => Self::SearchSelection,
            "spellcheck" => Self::Spellcheck,
            "languagesettings" => Self::LanguageSettings,
            "inspectelement" | "inspect" => Self::InspectElement,
            "viewsource" | "viewpagesource" => Self::ViewSource,
            "webcapture" | "screenshot" => Self::WebCapture,
            "translate" => Self::Translate,
            "readaloud" => Self::ReadAloud,
            _ => Self::Other,
        }
    }
}

/// Tipo de un elemento del menú del motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItemKind {
    Command,
    CheckBox,
    Radio,
    Separator,
    Submenu,
}

/// Un elemento del menú que ofrece el motor.
#[derive(Clone, PartialEq, Eq)]
pub struct MenuItem {
    /// Id del motor; es lo que se devuelve en [`ContextMenuRequest::choose`].
    pub id: i32,
    /// Nombre canónico en inglés (`GetName`), vacío en separadores.
    pub name: String,
    /// Clave interna según `name`.
    pub key: CommandKey,
    /// Etiqueta del motor en el idioma del sistema, sin el `&` del acelerador.
    pub label: String,
    pub enabled: bool,
    /// Casilla marcada (solo para `CheckBox` y `Radio`).
    pub checked: bool,
    pub kind: MenuItemKind,
    /// Elementos del submenú (solo para `Submenu`).
    pub children: Vec<MenuItem>,
}

impl fmt::Debug for MenuItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Sin la etiqueta: a veces lleva texto de la página (por ejemplo, la búsqueda).
        f.debug_struct("MenuItem")
            .field("id", &self.id)
            .field("key", &self.key)
            .field("kind", &self.kind)
            .finish()
    }
}

/// Quita el `&` de acelerador de una etiqueta del motor (`&&` es un `&` literal).
pub(crate) fn strip_mnemonic(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if chars.peek() == Some(&'&') {
                out.push('&');
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Respuesta de un solo uso a un clic derecho. Soltarla sin responder deja que salga el menú
/// del motor (respaldo).
pub struct ContextMenuResponder {
    finish: Option<Box<dyn FnOnce(Decision)>>,
}

/// Qué hacer con la petición.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Ejecutar el comando con este id y no mostrar el menú del motor.
    Command(i32),
    /// No mostrar el menú del motor ni ejecutar nada.
    Dismiss,
    /// Mostrar el menú del motor.
    EngineMenu,
}

impl Drop for ContextMenuResponder {
    fn drop(&mut self) {
        if let Some(finish) = self.finish.take() {
            finish(Decision::EngineMenu);
        }
    }
}

/// Un clic derecho que la aplicación debe atender.
pub struct ContextMenuRequest {
    /// Posición del clic en píxeles físicos del área de la ventana que contiene la vista (la
    /// misma unidad y origen que `set_bounds`): el motor la da relativa a la vista y aquí se le
    /// suma el origen de la vista. Con pantalla al 150 % un clic en el punto CSS (100, 100) llega
    /// como (150, 150) más el origen.
    pub x: i32,
    pub y: i32,
    pub target: ContextTarget,
    /// El clic fue sobre un campo editable.
    pub editable: bool,
    /// Texto seleccionado, recortado a [`SELECTION_LIMIT`] caracteres. Solo para la aplicación.
    pub selection: String,
    /// Dirección del enlace, si el clic fue sobre uno. Solo para la aplicación.
    pub link: Option<String>,
    /// Dirección de la imagen, si el clic fue sobre una. Solo para la aplicación.
    pub image: Option<String>,
    /// Comandos que ofrece el motor, en su orden.
    pub items: Vec<MenuItem>,
    responder: ContextMenuResponder,
}

impl ContextMenuRequest {
    /// La persona eligió el comando con este id (de [`MenuItem::id`]); el motor lo ejecuta.
    pub fn choose(mut self, command_id: i32) {
        self.answer(Decision::Command(command_id));
    }

    /// Palabra mal escrita bajo el clic, si el motor la marcó: ofrece elementos de ortografía y
    /// dejó la palabra seleccionada. Solo para la aplicación.
    pub fn misspelled(&self) -> Option<&str> {
        misspelled_word(self.editable, &self.items, &self.selection)
    }

    /// La persona cerró el menú sin elegir: no sale ningún menú ni se ejecuta nada.
    pub fn dismiss(mut self) {
        self.answer(Decision::Dismiss);
    }

    /// Que salga el menú del motor en vez del propio.
    pub fn use_engine_menu(mut self) {
        self.answer(Decision::EngineMenu);
    }

    fn answer(&mut self, decision: Decision) {
        if let Some(finish) = self.responder.finish.take() {
            finish(decision);
        }
    }
}

impl fmt::Debug for ContextMenuRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Sin dirección ni texto seleccionado.
        f.debug_struct("ContextMenuRequest")
            .field("target", &self.target)
            .field("editable", &self.editable)
            .field("items", &self.items.len())
            .finish()
    }
}

/// Registra el manejador. Si el runtime es viejo y no ofrece `ICoreWebView2_11`, no es fatal.
pub(crate) fn register(
    controller: &ICoreWebView2Controller,
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
) -> Result<()> {
    let Ok(core11) = core.cast::<ICoreWebView2_11>() else {
        log::warn!("el runtime no ofrece ICoreWebView2_11 (menú contextual propio)");
        return Ok(());
    };
    let s = shared.clone();
    let c = controller.clone();
    let handler = ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
        // Apagado, sin manejador o cualquier falla: se deja el menú del motor.
        if !s.ui_options.get().context_menu {
            return Ok(());
        }
        let Some(args) = args else {
            return Ok(());
        };
        let Some(read) = read_request(&args, &c) else {
            return Ok(());
        };
        // SAFETY: `args` válido en su hilo; el aplazamiento mantiene viva la petición hasta que
        // la respuesta (o su `Drop`) la complete.
        let Ok(deferral) = (unsafe { args.GetDeferral() }) else {
            return Ok(());
        };
        let reply = args.clone();
        let responder = ContextMenuResponder {
            finish: Some(Box::new(move |decision| {
                // SAFETY: interfaces COM válidas, usadas en el hilo de interfaz que las recibió.
                unsafe {
                    match decision {
                        Decision::Command(id) => {
                            let _ = reply.SetSelectedCommandId(id);
                            let _ = reply.SetHandled(true);
                        }
                        Decision::Dismiss => {
                            let _ = reply.SetHandled(true);
                        }
                        Decision::EngineMenu => {
                            let _ = reply.SetHandled(false);
                        }
                    }
                    let _ = deferral.Complete();
                }
            })),
        };
        // Solo conteos: sin direcciones ni textos (regla 6).
        log::info!("menú contextual pedido: {} comandos", read.items.len());
        let request = ContextMenuRequest {
            x: read.x,
            y: read.y,
            target: read.target,
            editable: read.editable,
            selection: read.selection,
            link: read.link,
            image: read.image,
            items: read.items,
            responder,
        };
        // Sin manejador o con reentrada la petición se suelta aquí y su `Drop` deja el menú
        // del motor.
        let _ = s.ui.with(move |h| h(UiEvent::ContextMenu(request)));
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: interfaz COM y manejador válidos; el token no se usa porque el manejador vive
    // tanto como la vista.
    unsafe { core11.add_ContextMenuRequested(&handler, &mut token) }?;
    Ok(())
}

/// Datos leídos de la petición, antes de armar el responder.
struct Read {
    x: i32,
    y: i32,
    target: ContextTarget,
    editable: bool,
    selection: String,
    link: Option<String>,
    image: Option<String>,
    items: Vec<MenuItem>,
}

fn read_request(
    args: &ICoreWebView2ContextMenuRequestedEventArgs,
    controller: &ICoreWebView2Controller,
) -> Option<Read> {
    let mut point = POINT::default();
    let mut origin = RECT::default();
    // La posición del motor es relativa a la esquina de la vista: se suma el origen de la vista
    // para entregarla en coordenadas de la ventana que la contiene.
    // SAFETY: controlador COM válido en su hilo; puntero a un local vivo.
    let _ = unsafe { controller.Bounds(&mut origin) };
    // SAFETY: `args` válido en su hilo; el puntero apunta a un local vivo.
    unsafe { args.Location(&mut point) }.ok()?;
    // SAFETY: igual que arriba.
    let target = unsafe { args.ContextMenuTarget() }.ok()?;
    let mut kind = Default::default();
    // SAFETY: interfaz COM válida en su hilo; punteros a locales vivos.
    unsafe { target.Kind(&mut kind) }.ok()?;
    let flag = |read: &dyn Fn(*mut windows::core::BOOL) -> windows::core::Result<()>| {
        let mut value = windows::core::BOOL::default();
        read(&mut value).is_ok() && value.as_bool()
    };
    // SAFETY: elemento COM válido en su hilo; el puntero de cada lectura apunta a un local vivo.
    let editable = flag(&|out| unsafe { target.IsEditable(out) });
    // SAFETY: igual que arriba.
    let has_link = flag(&|out| unsafe { target.HasLinkUri(out) });
    // SAFETY: igual que arriba.
    let has_source = flag(&|out| unsafe { target.HasSourceUri(out) });
    // SAFETY: igual que arriba.
    let has_selection = flag(&|out| unsafe { target.HasSelection(out) });
    // SAFETY: igual que arriba; `read_string` libera la cadena.
    let link = has_link
        .then(|| read_string(|out| unsafe { target.LinkUri(out) }).ok())
        .flatten();
    // SAFETY: igual que arriba; `read_string` libera la cadena.
    let source = (has_source || kind.0 == 1)
        .then(|| read_string(|out| unsafe { target.SourceUri(out) }).ok())
        .flatten()
        .filter(|uri| !uri.is_empty());
    let selection = if has_selection {
        // SAFETY: igual que arriba; `read_string` libera la cadena.
        read_string(|out| unsafe { target.SelectionText(out) })
            .map(|text| truncate_chars(&text, SELECTION_LIMIT))
            .unwrap_or_default()
    } else {
        String::new()
    };
    // SAFETY: igual que arriba.
    let collection = unsafe { args.MenuItems() }.ok()?;
    let items = read_items(&collection, 0);
    let target_kind = ContextTarget::classify(kind.0, editable, link.is_some());
    // La dirección de origen solo vale como "imagen" si el clic fue sobre una imagen.
    let image = (kind.0 == 1).then_some(source).flatten();
    Some(Read {
        x: point.x.saturating_add(origin.left),
        y: point.y.saturating_add(origin.top),
        target: target_kind,
        editable,
        selection,
        link,
        image,
        items,
    })
}

/// La palabra seleccionada, si el motor ofrece elementos de ortografía sobre un campo editable.
/// El motor no da el texto de sus sugerencias (WebView2Feedback #2340): se piden al corrector de
/// Windows con esta palabra. Lógica pura.
fn misspelled_word<'a>(editable: bool, items: &[MenuItem], selection: &'a str) -> Option<&'a str> {
    let word = selection.trim();
    (editable
        && items.iter().any(|i| i.key == CommandKey::Spellcheck)
        && !word.is_empty()
        && word.chars().count() <= crate::spelling::MAX_WORD
        && !word.chars().any(|c| c.is_whitespace() || c.is_control()))
    .then_some(word)
}

fn read_items(collection: &ICoreWebView2ContextMenuItemCollection, depth: u8) -> Vec<MenuItem> {
    let mut count = 0u32;
    // SAFETY: colección COM válida en su hilo; puntero a un local vivo.
    if unsafe { collection.Count(&mut count) }.is_err() {
        return Vec::new();
    }
    (0..count.min(MAX_ITEMS))
        .filter_map(|index| {
            // SAFETY: índice dentro de `Count`.
            let item = unsafe { collection.GetValueAtIndex(index) }.ok()?;
            read_item(&item, depth)
        })
        .collect()
}

fn read_item(item: &ICoreWebView2ContextMenuItem, depth: u8) -> Option<MenuItem> {
    let mut raw_kind = Default::default();
    // SAFETY: elemento COM válido en su hilo; puntero a un local vivo.
    unsafe { item.Kind(&mut raw_kind) }.ok()?;
    let kind = if raw_kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR {
        MenuItemKind::Separator
    } else if raw_kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU {
        MenuItemKind::Submenu
    } else if raw_kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_CHECK_BOX {
        MenuItemKind::CheckBox
    } else if raw_kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_RADIO {
        MenuItemKind::Radio
    } else {
        MenuItemKind::Command
    };
    let mut id = 0i32;
    let mut enabled = windows::core::BOOL::default();
    let mut checked = windows::core::BOOL::default();
    // SAFETY: elemento COM válido en su hilo; punteros a locales vivos; `read_string` libera
    // las cadenas.
    let (name, label) = unsafe {
        let _ = item.CommandId(&mut id);
        let _ = item.IsEnabled(&mut enabled);
        let _ = item.IsChecked(&mut checked);
        (
            read_string(|out| item.Name(out)).unwrap_or_default(),
            read_string(|out| item.Label(out)).unwrap_or_default(),
        )
    };
    let children = if kind == MenuItemKind::Submenu && depth < MAX_DEPTH {
        // SAFETY: elemento COM válido en su hilo.
        unsafe { item.Children() }
            .map(|c| read_items(&c, depth + 1))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Some(MenuItem {
        id,
        key: CommandKey::from_name(&name),
        name,
        label: strip_mnemonic(&label),
        enabled: enabled.as_bool(),
        checked: checked.as_bool(),
        kind,
        children,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_canonicos() {
        assert_eq!(CommandKey::from_name("copy"), CommandKey::Copy);
        assert_eq!(CommandKey::from_name("saveAs"), CommandKey::SaveAs);
        assert_eq!(
            CommandKey::from_name("Paste As Plain Text"),
            CommandKey::PasteAsPlainText
        );
        assert_eq!(
            CommandKey::from_name("open_link_in_new_tab"),
            CommandKey::OpenLinkInNewTab
        );
        assert_eq!(
            CommandKey::from_name("inspectElement"),
            CommandKey::InspectElement
        );
        assert_eq!(
            CommandKey::from_name("pasteAndMatchStyle"),
            CommandKey::PasteAsPlainText
        );
        assert_eq!(CommandKey::from_name("moreTools"), CommandKey::MoreTools);
        assert_eq!(CommandKey::from_name("magnifyImage"), CommandKey::Other);
        assert_eq!(CommandKey::from_name("other"), CommandKey::Other);
        assert_eq!(
            CommandKey::from_name("algo-nuevo-del-motor"),
            CommandKey::Other
        );
        assert_eq!(CommandKey::from_name(""), CommandKey::Other);
    }

    #[test]
    fn prioridad_del_objetivo() {
        assert_eq!(
            ContextTarget::classify(0, false, false),
            ContextTarget::Page
        );
        assert_eq!(
            ContextTarget::classify(1, false, false),
            ContextTarget::Image
        );
        assert_eq!(ContextTarget::classify(1, false, true), ContextTarget::Link);
        assert_eq!(
            ContextTarget::classify(2, false, false),
            ContextTarget::Selection
        );
        assert_eq!(
            ContextTarget::classify(2, true, true),
            ContextTarget::Editable
        );
        assert_eq!(
            ContextTarget::classify(3, false, false),
            ContextTarget::Audio
        );
        assert_eq!(
            ContextTarget::classify(4, false, false),
            ContextTarget::Video
        );
        assert_eq!(
            ContextTarget::classify(99, false, false),
            ContextTarget::Page
        );
    }

    #[test]
    fn palabra_mal_escrita_solo_si_el_motor_la_marco() {
        let item = |name: &str| MenuItem {
            id: 41000,
            name: name.to_owned(),
            key: CommandKey::from_name(name),
            label: String::new(),
            enabled: true,
            checked: false,
            kind: MenuItemKind::Command,
            children: Vec::new(),
        };
        let marked = [item("spellcheck"), item("copy")];
        let plain = [item("copy")];
        assert_eq!(
            misspelled_word(true, &marked, " naciemiento "),
            Some("naciemiento")
        );
        assert_eq!(misspelled_word(true, &plain, "naciemiento"), None);
        assert_eq!(misspelled_word(false, &marked, "naciemiento"), None);
        assert_eq!(misspelled_word(true, &marked, ""), None);
        assert_eq!(misspelled_word(true, &marked, "dos palabras"), None);
        assert_eq!(misspelled_word(true, &marked, &"a".repeat(200)), None);
    }

    #[test]
    fn acelerador_fuera_de_la_etiqueta() {
        assert_eq!(strip_mnemonic("&Copiar"), "Copiar");
        assert_eq!(strip_mnemonic("Ctrl && Alt"), "Ctrl & Alt");
        assert_eq!(strip_mnemonic("Sin acelerador"), "Sin acelerador");
        assert_eq!(strip_mnemonic("Final&"), "Final");
    }

    #[test]
    fn soltar_sin_responder_deja_el_menu_del_motor() {
        use std::{cell::RefCell, rc::Rc};
        let log = Rc::new(RefCell::new(Vec::new()));
        let sink = log.clone();
        let responder = ContextMenuResponder {
            finish: Some(Box::new(move |d| sink.borrow_mut().push(d))),
        };
        let request = ContextMenuRequest {
            x: 0,
            y: 0,
            target: ContextTarget::Page,
            editable: false,
            selection: String::new(),
            link: None,
            image: None,
            items: Vec::new(),
            responder,
        };
        drop(request);
        assert_eq!(*log.borrow(), vec![Decision::EngineMenu]);
    }

    #[test]
    fn elegir_ejecuta_una_sola_vez() {
        use std::{cell::RefCell, rc::Rc};
        let log = Rc::new(RefCell::new(Vec::new()));
        let sink = log.clone();
        let request = ContextMenuRequest {
            x: 0,
            y: 0,
            target: ContextTarget::Page,
            editable: false,
            selection: String::new(),
            link: None,
            image: None,
            items: Vec::new(),
            responder: ContextMenuResponder {
                finish: Some(Box::new(move |d| sink.borrow_mut().push(d))),
            },
        };
        request.choose(41);
        assert_eq!(*log.borrow(), vec![Decision::Command(41)]);
    }
}

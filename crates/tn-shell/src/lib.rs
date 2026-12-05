//! Interfaz nativa: ventana sin barra de título estándar (la barra de pestañas hace de barra
//! de título, con botones de ventana propios), barra de herramientas con campo de dirección,
//! tema claro y nocturno, animaciones y cortina de cambio de tema.
//!
//! Uno de los dos crates donde se permite `unsafe` (llamadas a Win32 y COM).
//! Cada bloque lleva su comentario `// SAFETY:`; clippy lo exige.
//!
//! El contenido web lo pone otro crate como ventana hija en [`Window::content_rect`].

#![deny(clippy::undocumented_unsafe_blocks)]

mod anim;
mod appicon;
mod avatar;
mod clipboard;
mod curtain;
mod default_browser;
mod dialog;
mod downloads_panel;
mod engine_windows;
mod field_panel;
mod file_icon;
mod find_bar;
mod floating;
mod gate;
mod gdi;
mod handoff;
mod icons;
mod launch;
mod layout;
mod main_menu;
mod menu;
mod native;
mod page_dialog;
mod paint;
mod permission_panel;
mod print_dialog;
mod save_panel;
mod shield_panel;
mod status_bubble;
mod suggest;
mod theme;
mod tips;
mod toast;
mod update_os;
mod window;

pub use avatar::avatar_seed;
pub use clipboard::clipboard_sequence;
pub use default_browser::{default_browser, open_default_apps};
pub use downloads_panel::{
    DownloadAction, DownloadFailure, DownloadItem, DownloadStatus, MAX_ITEMS as MAX_DOWNLOADS,
    actions_for as download_actions, format_bytes, is_live as download_is_live,
};
pub use engine_windows::{brand_engine_windows, wait_engine_exit};
pub use file_icon::{FileIcon, file_icons, file_kind};
pub use find_bar::{FindEvent, FindView, counter_label};
pub use handoff::{hand_off, hand_off_front, request_close};
pub use launch::launch_sibling;
pub use main_menu::{MainMenuChoice, MainMenuState};
pub use menu::{MenuEntry, MenuIcon};
pub use native::{
    OpenResult, OpenVerdict, Printers, documents_folder, is_network_path, is_risky_kind,
    list_printers, open_file, open_folder, open_verdict, show_in_folder,
};
pub use page_dialog::{PageAnswer, PageDialog, PageField};
pub use print_dialog::{MarginChoice, PrintAnswer, PrintChoices, PrintDestination, PrintForm};
pub use toast::{TOAST_APP_ID, show_own_toast, show_toast};
pub use update_os::{
    UPDATE_PUBLIC_KEY_LEN, UPDATE_SIGNATURE_LEN, other_instances_running, system_shutting_down,
    trim_own_memory, verify_update_signature, wait_for_installer,
};
pub use window::{
    Waker, Window, WindowBounds, enable_dpi_awareness, escape_open_panel, live_window_count,
    run_message_loop, show_notice, system_memory_load, system_theme, wake_any, work_area_at,
};
pub use windows::core::Result;

/// Rectángulo en píxeles físicos, en coordenadas del área cliente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Tema de la interfaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

/// Fila del menú de la llave del gestor de contraseñas ([`Window::pick_key_menu`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyMenuEntry {
    /// Título de sección: no se elige.
    Header(String),
    /// Orden elegible; `command` (mayor que cero) es lo que devuelve el menú.
    Item {
        label: String,
        command: usize,
        enabled: bool,
    },
    Separator,
}

/// Señal de conexión sin cifrar, a la izquierda de la dirección. Con `https` no hay ninguna.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConnectionMark {
    /// Conexión cifrada, o no es una página web.
    #[default]
    None,
    /// `http` a un sitio de internet.
    NotSecure,
    /// `http` a un equipo de la red local.
    LocalNetwork,
}

impl ConnectionMark {
    /// Lo que dice la píldora; vacío si no hay.
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::NotSecure => "No seguro",
            Self::LocalNetwork => "Red local, sin cifrar",
        }
    }
}

/// Sonido de una pestaña: decide si lleva la bocina (y cuál) junto a la X.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TabAudio {
    /// Sin sonido: sin bocina.
    #[default]
    Silent,
    /// Suena: bocina con ondas. Un clic la silencia.
    Playing,
    /// Silenciada: bocina tachada. Un clic le devuelve el sonido.
    Muted,
}

/// Pestaña tal como se muestra en la barra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabItem {
    pub id: u64,
    pub title: String,
    pub loading: bool,
    /// Ícono del sitio: bytes de una imagen (PNG). `None` deja la pestaña sin ícono. Son datos
    /// de sitios web, no confiables: si no se pueden decodificar o la imagen mide más de
    /// 512 px de lado, la pestaña queda sin ícono. Pasar el mismo `Rc` en cada llamada a
    /// [`Window::set_tabs`] evita decodificarlo de nuevo.
    pub icon: Option<std::rc::Rc<[u8]>>,
    /// Bocina de la pestaña.
    pub audio: TabAudio,
    /// Fijada. Las fijadas van siempre primero en la lista (quien integra mantiene ese orden):
    /// se dibujan angostas, solo con el ícono.
    pub pinned: bool,
    /// Grupo al que pertenece (identificador de [`GroupItem`]); `None` si no tiene. Las
    /// pestañas de un grupo van contiguas en la lista y ninguna fijada está en un grupo.
    pub group: Option<u64>,
}

/// Un grupo de pestañas tal como se muestra: etiqueta al inicio de sus pestañas y línea del
/// color del grupo bajo ellas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupItem {
    pub id: u64,
    /// Nombre; vacío si no tiene (la etiqueta dice entonces cuántas pestañas hay).
    pub name: String,
    /// Cuántas pestañas tiene.
    pub count: usize,
    /// Posición del color en la paleta que se dio con [`Window::set_group_palette`].
    pub color: usize,
    /// Plegado: sus pestañas no se dibujan y solo queda la etiqueta.
    pub collapsed: bool,
}

impl GroupItem {
    /// Lo que dice su etiqueta: el nombre o, sin nombre, el número de pestañas.
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            self.count.to_string()
        } else {
            self.name.clone()
        }
    }
}

/// Un color de la paleta de grupos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupColorInfo {
    /// Nombre para mostrar, en español.
    pub name: String,
    /// `0xRRGGBB` en tema claro.
    pub rgb: u32,
    /// `0xRRGGBB` en tema nocturno.
    pub rgb_night: u32,
    /// El texto sobre este color (tema claro) debe ser oscuro; si no, claro.
    pub dark_text: bool,
}

/// Un contexto en el menú del selector de contexto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextMenuItem {
    pub name: String,
    /// Color `0xRRGGBB` del contexto: el fondo de su avatar en el menú.
    pub color: u32,
    /// Semilla del dibujo de su avatar ([`avatar_seed`]).
    pub avatar: u64,
    /// Es el contexto de la pestaña activa: lleva la marca de elegido.
    pub current: bool,
}

/// Lo que se eligió en el menú del selector de contexto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextChoice {
    /// Abrir una pestaña nueva en el contexto con ese índice de la lista.
    Open(usize),
    /// Crear un contexto nuevo.
    Create,
    /// Abrir los ajustes de perfiles (renombrar y borrar).
    Manage,
}

/// Estado del botón del escudo para la pestaña activa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShieldState {
    /// El sitio admite pausa: es una página web (no interna ni local de archivo).
    pub available: bool,
    /// El bloqueo de anuncios está en pausa en este sitio.
    pub paused: bool,
    /// Peticiones detenidas en la página actual.
    pub blocked: u32,
}

/// Contenido del panel del escudo: lo que se muestra del sitio de la pestaña activa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShieldPanel {
    /// Solo el host del sitio, nunca la dirección completa.
    pub host: String,
    /// Peticiones detenidas en la página actual.
    pub blocked: u32,
    /// El bloqueo de anuncios está en pausa en este sitio.
    pub paused: bool,
    /// Permisos que la persona ya contestó en este sitio (vacío: no se muestra el bloque).
    pub permissions: Vec<PermissionLine>,
}

/// Un permiso contestado en el sitio, en el panel del escudo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionLine {
    /// Nombre del permiso («Cámara»).
    pub name: &'static str,
    /// Permitido (o bloqueado).
    pub allowed: bool,
}

/// Contenido del aviso de permisos: quién pide y qué quiere hacer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionPrompt {
    /// Solo el host de la página que pide (vacío si no tiene), nunca la dirección completa.
    pub host: String,
    /// Una línea por permiso, en español claro y tratando de usted.
    pub lines: Vec<String>,
}

/// Lo que la persona decidió en el aviso de permisos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionChoice {
    /// Botón "Permitir".
    Allow,
    /// Botón "Bloquear".
    Block,
    /// X, Esc, clic fuera o cambio de tamaño: se niega solo esta vez.
    Dismiss,
}

/// Contenido del aviso de guardar (contraseña o inicio con un proveedor).
#[derive(Clone, PartialEq, Eq)]
pub struct SavePrompt {
    /// Título, p. ej. «¿Guardar la contraseña en la bóveda?», «¿Actualizar la contraseña?» o
    /// «¿Recordar cómo entra en este sitio?».
    pub title: String,
    /// Solo el host, nunca la dirección completa.
    pub host: String,
    /// Líneas de detalle (p. ej. el usuario o «Usted entra con Google»). Texto plano; se
    /// muestran como máximo tres. Nunca la contraseña.
    pub lines: Vec<String>,
    /// Texto del botón principal: «Guardar», «Actualizar», «Recordar».
    pub primary: String,
}

impl std::fmt::Debug for SavePrompt {
    /// Sin contenido: lleva el sitio y el usuario.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SavePrompt { .. }")
    }
}

/// Lo que la persona decidió en el aviso de guardar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveChoice {
    /// Botón principal («Guardar», «Actualizar» o «Recordar»).
    Save,
    /// Botón «Ahora no».
    NotNow,
    /// Enlace «Nunca en este sitio».
    Never,
    /// X, Esc, o lo reemplazó otro aviso de guardar: no se guarda y no se recuerda nada.
    Dismiss,
    /// El aviso cedió su lugar al de permisos: no fue una respuesta de la persona.
    Displaced,
}

/// Ícono de una fila del panel junto al campo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldIcon {
    Key,
    Lock,
    Clock,
    Globe,
}

/// Fila del panel junto al campo. `command` es mayor que cero; con `enabled: false` (o con
/// `command` cero) la fila es solo informativa: sin hover y sin efecto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRow {
    /// Nombre de la cuenta (o la acción).
    pub label: String,
    /// Segundo renglón, más pequeño; vacío si no hace falta.
    pub detail: String,
    pub icon: FieldIcon,
    pub command: usize,
    pub enabled: bool,
}

/// Contenido del panel junto a un campo de la página (máximo 7 filas; las demás se ignoran).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldPanel {
    pub title: String,
    pub rows: Vec<FieldRow>,
}

/// Un marcador de la barra de marcadores. Un enlace trae `url`; una carpeta trae `url` en
/// `None` y sus `children` (al pulsarla se abre un menú). Las carpetas pueden anidarse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkBarItem {
    /// Identificador del marcador en la base, para distinguirlo.
    pub id: i64,
    pub title: String,
    /// Dirección del enlace; `None` en una carpeta.
    pub url: Option<String>,
    /// Ícono del sitio (bytes de imagen); `None` si no se guardó. Solo en enlaces.
    pub favicon: Option<Vec<u8>>,
    /// Contenido de la carpeta; vacío en un enlace.
    pub children: Vec<BookmarkBarItem>,
}

/// De dónde sale una sugerencia; decide su ícono y su texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionKind {
    /// Buscar lo escrito: `url` es el texto tal cual.
    Search,
    /// Ir a la dirección escrita: `url` es la dirección ya completa.
    Address,
    Bookmark,
    History,
}

/// Una sugerencia de la lista bajo el campo de dirección.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Dirección completa (o el texto a buscar): es lo que se abre al elegirla.
    pub url: String,
    /// Título de la página; vacío si no se conoce.
    pub title: String,
    pub kind: SuggestionKind,
    /// Ícono del sitio (bytes de imagen) si se conoce. Las filas de lo escrito no lo llevan.
    pub favicon: Option<std::sync::Arc<[u8]>>,
}

/// Una persona en el selector de arranque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonaCard {
    pub name: String,
    /// Color `0xRRGGBB` del círculo de la persona.
    pub color: u32,
    /// Semilla del dibujo de su avatar ([`avatar_seed`]).
    pub avatar: u64,
    /// Tiene clave: al elegirla se pide antes de abrir.
    pub locked: bool,
}

/// Texto secreto (una clave). Su `Debug` no muestra el contenido y al soltarse se sobrescribe
/// la memoria que ocupaba, hasta donde el sistema lo permite. Nunca debe ir a un registro.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Envuelve un texto secreto.
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// El texto, para quien debe usarlo (verificar la clave) y nadie más.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        // Evita que el compilador elimine la escritura por no leerse después.
        std::hint::black_box(&bytes);
    }
}

/// Tecla pulsada con sus modificadores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    pub virtual_key: u16,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Lo que la interfaz le avisa a quien la usa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellEvent {
    TabSelected(u64),
    /// La persona arrastró la pestaña `id` y la soltó en otro lugar: `to_index` es su índice
    /// final. La franja ya la muestra ahí; quien integra reordena su lista y la confirma con
    /// [`Window::set_tabs`].
    TabMoved {
        id: u64,
        to_index: usize,
    },
    /// Clic en la X de la pestaña o clic central sobre la pestaña.
    TabCloseRequested(u64),
    /// Clic en la bocina de la pestaña: silenciarla o devolverle el sonido. No cambia nada por
    /// sí solo.
    TabMuteToggled(u64),
    /// "Fijar pestaña" o "Dejar de fijar" del menú de la pestaña (clic derecho): trae el
    /// identificador y el estado pedido. No cambia nada por sí solo.
    TabPinRequested {
        id: u64,
        pinned: bool,
    },
    /// "Nueva pestaña a la derecha" del menú de la pestaña `id`.
    TabNewRightRequested(u64),
    /// "Recargar" del menú de la pestaña `id` (puede no ser la activa).
    TabReloadRequested(u64),
    /// "Duplicar" del menú de la pestaña `id`.
    TabDuplicateRequested(u64),
    /// "Mover a una ventana nueva" del menú de la pestaña `id`.
    TabMoveToNewWindowRequested(u64),
    /// La persona soltó la pestaña `id` lejos de la barra de pestañas (más de 40 DIP arriba o
    /// abajo): quiere sacarla a una ventana nueva. `x` e `y` son la posición del puntero en la
    /// pantalla, en píxeles. No cambia nada por sí solo; la franja ya la muestra en su lugar.
    TabDraggedOut {
        id: u64,
        x: i32,
        y: i32,
    },
    /// "Cerrar otras pestañas" del menú de la pestaña `id`.
    TabCloseOthersRequested(u64),
    /// "Cerrar las pestañas de la derecha" del menú de la pestaña `id`.
    TabCloseRightRequested(u64),
    /// "Reabrir pestaña cerrada" del menú de una pestaña.
    ReopenClosedTabRequested,
    /// "Agregar a un grupo nuevo" del menú de la pestaña `id`: quien integra crea el grupo con
    /// un color de la paleta por turno y, si es simple, pide el nombre con
    /// [`Window::prompt_group_name`].
    TabNewGroupRequested(u64),
    /// "Agregar al grupo" del menú de la pestaña `id`: va al grupo `group`.
    TabAddToGroupRequested {
        id: u64,
        group: u64,
    },
    /// "Quitar del grupo" del menú de la pestaña `id`.
    TabRemoveFromGroupRequested(u64),
    /// Clic en la etiqueta de un grupo: plegarlo o desplegarlo.
    GroupToggleRequested(u64),
    /// La persona arrastró la etiqueta de un grupo y lo soltó en otro lugar: `to_index` es el
    /// hueco de destino contado sobre las demás pestañas. Quien integra lo mueve y lo confirma
    /// con [`Window::set_tabs`].
    GroupMoved {
        group: u64,
        to_index: usize,
    },
    /// "Cambiar el nombre…" del menú del grupo (texto ya escrito; puede venir vacío, que quita
    /// el nombre).
    GroupRenameRequested {
        group: u64,
        name: String,
    },
    /// Un color del menú del grupo (posición en la paleta de [`Window::set_group_palette`]).
    GroupColorRequested {
        group: u64,
        color: usize,
    },
    /// "Nueva pestaña en el grupo".
    GroupNewTabRequested(u64),
    /// "Desagrupar": las pestañas se quedan donde están.
    GroupUngroupRequested(u64),
    /// "Cerrar el grupo": se cierran todas sus pestañas.
    GroupCloseRequested(u64),
    /// Botón +.
    NewTabRequested,
    BackRequested,
    ForwardRequested,
    ReloadRequested,
    StopRequested,
    /// Enter en el campo de dirección (texto sin espacios en los bordes; nunca vacío).
    AddressSubmitted(String),
    /// Esc en el campo de dirección.
    AddressEditCancelled,
    /// La persona cambió el texto del campo de dirección (sin espacios en los bordes; puede
    /// venir vacío). Quien integra responde con [`Window::set_suggestions`].
    AddressEdited(String),
    /// Cambió dónde va el contenido web.
    ContentRectChanged(Rect),
    /// La ventana se movió.
    Moved,
    /// Respuesta diferida a [`Window::wake`].
    Wake,
    /// Clic en el botón de tema (luna o sol). No cambia el tema por sí solo.
    ThemeToggleRequested,
    /// Clic en el botón del escudo con un sitio que admite pausa y el panel cerrado: quien
    /// usa la ventana lo muestra con [`Window::show_shield_panel`]. No cambia nada por sí solo.
    ShieldPanelRequested,
    /// La persona pulsó "Pausar" o "Reanudar" en el panel del escudo (que ya se cerró). No
    /// cambia nada por sí solo.
    ShieldToggleRequested,
    /// Cambiar la respuesta de un permiso desde el panel del escudo: su puesto en
    /// [`ShieldPanel::permissions`].
    SitePermissionToggled(usize),
    /// La persona respondió el aviso de permisos (que ya se cerró). Quien integra responde a la
    /// página. Lo cierra [`Window::hide_permission`] sin emitir este evento.
    PermissionAnswered(PermissionChoice),
    /// La persona respondió el aviso de guardar (que ya se cerró). Lo cierra
    /// [`Window::hide_save_prompt`] sin emitir este evento.
    SaveAnswered(SaveChoice),
    /// La persona eligió una fila del panel junto al campo (que ya se cerró); lleva su
    /// `command`. Lo cierra [`Window::hide_field_panel`] sin emitir este evento.
    FieldPicked(usize),
    /// Clic en el botón de video flotante. No cambia nada por sí solo.
    PictureInPictureRequested,
    /// La persona pulsó un botón del panel de descargas. `id` es el de la descarga (el que dio
    /// quien integra con [`Window::set_downloads`]); con [`DownloadAction::OpenFolder`] vale 0.
    /// No cambia nada por sí solo.
    DownloadAction {
        id: u64,
        action: DownloadAction,
    },
    /// Clic en la llave del gestor de contraseñas (campo de dirección). Quien integra arma el
    /// menú y lo muestra con [`Window::pick_key_menu`].
    KeyRequested,
    /// La persona eligió un enlace de la barra de marcadores (o de una de sus carpetas). Trae
    /// la dirección a abrir. Quien integra la carga en la pestaña activa.
    BookmarkActivated(String),
    /// La persona pulsó una carpeta de la barra de marcadores (por índice entre los que se
    /// muestran). Quien integra abre su menú con [`Window::open_bookmark_folder`], que avisa
    /// lo elegido con otros eventos.
    BookmarkFolderRequested(usize),
    /// La persona pulsó el botón de desborde de la barra de marcadores. Quien integra abre su
    /// menú con [`Window::open_bookmark_overflow`].
    BookmarkOverflowRequested,
    /// La persona eligió "Abrir en una pestaña nueva" en un enlace de la barra. Quien integra
    /// abre la dirección en una pestaña nueva.
    BookmarkOpenNewTab(String),
    /// La persona cambió el nombre de un marcador desde la barra (texto sin espacios en los
    /// bordes; nunca vacío). Quien integra lo guarda.
    BookmarkRenamed {
        id: i64,
        title: String,
    },
    /// La persona pidió quitar un marcador desde la barra. Quien integra lo borra (una carpeta,
    /// con su contenido).
    BookmarkRemoveRequested(i64),
    /// Clic central, Ctrl+clic o "Abrir en segundo plano" en un enlace: pestaña nueva sin
    /// dejar la actual.
    BookmarkOpenInBackground(String),
    /// "Abrir todos" (o clic central) en una carpeta: sus enlaces directos, en pestañas de
    /// fondo. Si eran muchos, la persona ya lo confirmó.
    BookmarkOpenAll(Vec<String>),
    /// La persona movió un marcador (arrastrándolo o con "Mover a"): va a la carpeta `parent`
    /// (`None`, la barra) en la posición `index` entre lo que ya hay (de más, al final).
    BookmarkMoved {
        id: i64,
        parent: Option<i64>,
        index: usize,
    },
    /// La persona editó un marcador: nombre (nunca vacío) y, en un enlace, la dirección tal
    /// como la escribió (quien integra la revisa con las reglas de la barra de direcciones).
    BookmarkEdited {
        id: i64,
        title: String,
        url: Option<String>,
    },
    /// "Agregar carpeta…": una carpeta nueva con ese nombre en `parent`, posición `index`.
    BookmarkFolderCreated {
        parent: Option<i64>,
        index: usize,
        title: String,
    },
    /// "Agregar esta página aquí": quien integra guarda la página activa en `parent`, posición
    /// `index`.
    BookmarkAddCurrentRequested {
        parent: Option<i64>,
        index: usize,
        /// Nombre elegido en el diálogo de la estrella; `None` usa el título de la página.
        title: Option<String>,
    },
    /// "Guardar todas las pestañas": quien integra crea la carpeta `title` en `parent` con un
    /// enlace por pestaña web de esta ventana.
    BookmarkSaveTabsRequested {
        parent: Option<i64>,
        title: String,
    },
    /// "Ordenar por nombre" de la carpeta `parent` (`None`, la barra).
    BookmarkSortRequested(Option<i64>),
    /// "Administrador de marcadores" desde el menú de la barra.
    BookmarkManagerRequested,
    /// "Ocultar la barra de marcadores" desde su menú.
    BookmarksBarToggleRequested,
    /// Clic en el selector de contexto: quien usa la ventana muestra el menú con
    /// [`Window::pick_context`].
    ContextMenuRequested,
    /// Clic en el botón de tres puntos: quien usa la ventana muestra el menú con
    /// [`Window::pick_main_menu`].
    MainMenuRequested,
    /// La interfaz ya está en el tema indicado (ver [`Window::set_theme`]).
    ThemeApplied(Theme),
    /// Venció el temporizador pedido con [`Window::schedule_tick`].
    Tick,
    /// Venció el temporizador pedido con [`Window::schedule_save`].
    SaveDue,
    /// La sesión de Windows se bloqueó, se desconectó (consola o escritorio remoto) o se cerró
    /// (`WM_WTSSESSION_CHANGE`), o el equipo va a suspenderse o hibernar (`WM_POWERBROADCAST` con
    /// `PBT_APMSUSPEND`). El gestor de contraseñas se bloquea con este aviso.
    SessionLocked,
    /// La ventana se minimizó (`true`) o se restauró (`false`). Solo se avisa cuando cambia.
    WindowMinimized(bool),
    /// Windows se apaga o cierra la sesión del usuario (`WM_ENDSESSION`). Lo pendiente se
    /// guarda ya: al volver de este aviso Windows puede terminar el proceso sin más mensajes.
    SessionEnding,
    /// Otra `tecnonav.exe` sobre la misma carpeta de datos pidió abrir estas direcciones (texto
    /// sin validar, una por elemento; puede venir vacío). La ventana ya se trajo al frente si
    /// correspondía.
    OpenRequested(Vec<String>),
    /// Otra `tecnonav.exe` solo pidió traer esta ventana al frente (la de un perfil que otra
    /// ventana pidió abrir y ya estaba abierta). No se abre nada ni se pregunta el perfil. La
    /// ventana ya se trajo al frente si correspondía.
    FrontRequested,
    /// La barra de búsqueda de la página pide algo (ver [`FindEvent`]). No cambia nada por sí
    /// sola: quien integra ejecuta la búsqueda contra la vista web.
    Find(FindEvent),
    /// Clic en el indicador de zoom de la barra de direcciones: volver a 100 %.
    ZoomResetRequested,
    /// La persona activó la ventana. Si se dejó un foco pendiente por no tener el primer
    /// plano, este es el momento de darlo.
    Activated,
    /// Otra instancia pidió cerrar esta (por ejemplo, al borrar el perfil que tiene abierto):
    /// quien integra guarda la sesión y cierra todas las ventanas.
    CloseAllRequested,
    /// La ventana se destruyó (la persona la cerró). Es el último aviso de esa ventana: ya no
    /// está en la lista de ventanas vivas, así que los despertares van a otra. Con varias
    /// ventanas, el bucle de mensajes termina cuando se destruye la última.
    Destroyed,
    /// La persona eligió una tarjeta del selector de arranque ([`Window::show_persona_gate`]).
    /// `index` es la posición en la lista que se pasó. `password` viene solo si la tarjeta
    /// tiene clave. Quien integra verifica y responde con [`Window::hide_persona_gate`] o con
    /// [`Window::set_persona_gate_message`].
    PersonaChosen {
        index: usize,
        password: Option<Secret>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_debug_never_shows_the_text() {
        let secret = Secret::new("clave-muy-secreta".to_owned());
        assert_eq!(format!("{secret:?}"), "Secret(..)");
        assert_eq!(format!("{secret:#?}"), "Secret(..)");
        assert_eq!(secret.expose(), "clave-muy-secreta");
        let event = ShellEvent::PersonaChosen {
            index: 1,
            password: Some(secret),
        };
        let shown = format!("{event:?}");
        assert!(shown.contains("Secret(..)"));
        assert!(!shown.contains("secreta"));
    }

    #[test]
    fn secret_compares_by_content() {
        assert_eq!(Secret::new("a".into()), Secret::new("a".into()));
        assert_ne!(Secret::new("a".into()), Secret::new("b".into()));
        assert_eq!(Secret::new("a".into()).clone().expose(), "a");
    }
}

//! Panel de descargas: ventana emergente bajo el botón de descargas con las últimas descargas de
//! la sesión de la ventana (nombre, sitio, avance, estado) y sus acciones.
//!
//! Sigue el patrón del panel del escudo: `WS_POPUP` dueña de la ventana principal, sin tomar la
//! activación, con la captura del ratón mientras está abierto (un clic fuera lo cierra) y las
//! teclas atendidas por la ventana principal. Cada descarga es una fila: pulsarla abre el archivo
//! y lo demás son botones de ícono a su derecha, que dicen qué hacen en el segundo renglón. Se crea la primera vez que se abre; oculto no
//! pinta ni recibe nada y no usa temporizadores: el avance llega por los eventos de las propias
//! descargas y solo repinta si el panel está abierto y cambió algo que se ve.
//!
//! La lista vive en memoria (la guarda quien integra, no la base de datos). Aquí no hay rutas
//! de archivo: la interfaz solo conoce el nombre, el sitio y las cifras.

use std::cell::RefCell;

use windows::{
    Win32::{
        Foundation::{ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, RECT},
        Graphics::{
            Direct2D::{
                Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT},
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
                D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
                D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget,
                ID2D1RenderTarget, ID2D1SolidColorBrush,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_METRICS,
                DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWriteCreateFactory,
                IDWriteFactory, IDWriteTextFormat,
            },
            Dwm::{
                DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
                DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, GetClientRect, IDC_ARROW, LoadCursorW, RegisterClassW, WNDCLASSW,
            WNDPROC, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{BOOL, Error, HSTRING, Interface, PCWSTR, Result, w},
};

use crate::{
    Theme,
    file_icon::FileIcon,
    icons::{Icon, IconSet},
    layout::RectF,
    shield_panel::{BRAND_MONO, FALLBACK_MONO, Style, d2d, pick_family, rgb, text_format},
    theme::{colorref, lerp_color},
};

const CLASS: PCWSTR = w!("TecnoNavPanelDescargas");

/// Máximo de descargas que recuerda la lista de la sesión.
pub const MAX_ITEMS: usize = 50;

/// Por qué falló una descarga, en palabras que la persona entiende.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadFailure {
    /// Se perdió la conexión.
    Network,
    /// El sitio no entregó el archivo.
    Server,
    /// No se pudo escribir el archivo en el equipo.
    File,
    /// Sin espacio en el disco.
    NoSpace,
    /// El motor la bloqueó por seguridad.
    Blocked,
    /// Se cerró la pestaña o el navegador antes de terminar.
    Closed,
    /// Otra causa.
    Other,
}

impl DownloadFailure {
    /// Motivo para mostrar, tratando de usted.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Network => "se perdió la conexión",
            Self::Server => "el sitio no entregó el archivo",
            Self::File => "no se pudo guardar el archivo",
            Self::NoSpace => "no hay espacio en el disco",
            Self::Blocked => "el navegador la bloqueó por seguridad",
            Self::Closed => "se cerró antes de terminar",
            Self::Other => "error desconocido",
        }
    }
}

/// Estado de una descarga de la lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStatus {
    InProgress,
    Paused,
    Canceled,
    Failed(DownloadFailure),
    Completed,
}

/// Una descarga de la lista de la sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadItem {
    /// Identificador que pone quien integra; vuelve en las acciones.
    pub id: u64,
    /// Solo el nombre del archivo, nunca la ruta.
    pub file_name: String,
    /// Solo el host del sitio de origen.
    pub host: String,
    /// Bytes recibidos.
    pub bytes: u64,
    /// Tamaño total, si el sitio lo dijo.
    pub total: Option<u64>,
    pub status: DownloadStatus,
    /// El icono que Windows tiene para su tipo; `None` mientras no se sabe.
    pub icon: Option<FileIcon>,
}

/// Lo que la persona pidió con una descarga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadAction {
    /// Abrir el archivo con su programa predeterminado.
    Open,
    /// Mostrar el archivo en su carpeta.
    ShowInFolder,
    Pause,
    Resume,
    /// Cancelar la descarga en curso o en pausa.
    Cancel,
    /// Quitar la descarga de la lista (no borra el archivo).
    Remove,
    /// Abrir la carpeta de descargas (no se refiere a una descarga en particular).
    OpenFolder,
    /// Abrir la página con todas las descargas guardadas (`tecnonav://descargas`); tampoco se
    /// refiere a una descarga en particular.
    OpenPage,
}

impl DownloadAction {
    /// Texto del botón.
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Abrir",
            Self::ShowInFolder => "Mostrar en la carpeta",
            Self::Pause => "Pausar",
            Self::Resume => "Reanudar",
            Self::Cancel => "Cancelar",
            Self::Remove => "Quitar de la lista",
            Self::OpenFolder => "Abrir la carpeta de descargas",
            Self::OpenPage => "Ver todas las descargas",
        }
    }
}

/// Acciones que ofrece una descarga según su estado, de izquierda a derecha.
pub fn actions_for(status: DownloadStatus) -> &'static [DownloadAction] {
    match status {
        DownloadStatus::InProgress => &[DownloadAction::Pause, DownloadAction::Cancel],
        DownloadStatus::Paused => &[DownloadAction::Resume, DownloadAction::Cancel],
        DownloadStatus::Completed => &[
            DownloadAction::Open,
            DownloadAction::ShowInFolder,
            DownloadAction::Remove,
        ],
        DownloadStatus::Canceled | DownloadStatus::Failed(_) => &[DownloadAction::Remove],
    }
}

/// ¿Sigue la descarga viva (en curso o en pausa)?
pub fn is_live(status: DownloadStatus) -> bool {
    matches!(status, DownloadStatus::InProgress | DownloadStatus::Paused)
}

/// Texto del estado.
pub fn status_text(status: DownloadStatus) -> String {
    match status {
        DownloadStatus::InProgress => "En curso".to_owned(),
        DownloadStatus::Paused => "En pausa".to_owned(),
        DownloadStatus::Canceled => "Cancelada".to_owned(),
        DownloadStatus::Failed(why) => format!("Falló: {}", why.reason()),
        DownloadStatus::Completed => "Terminada".to_owned(),
    }
}

/// Cifra con coma decimal: una decimal por debajo de 10, entera desde 10 (`2,4`, `10`, `512`).
fn number(value: f64) -> String {
    if value >= 10.0 {
        format!("{}", value.round() as u64)
    } else {
        let text = format!("{value:.1}").replace('.', ",");
        text.strip_suffix(",0").map_or(text.clone(), str::to_owned)
    }
}

/// Unidad (divisor y nombre) que corresponde a `reference` bytes.
fn unit(reference: u64) -> (f64, &'static str) {
    const KB: f64 = 1024.0;
    let r = reference as f64;
    if r >= KB * KB * KB {
        (KB * KB * KB, "GB")
    } else if r >= KB * KB {
        (KB * KB, "MB")
    } else if r >= KB {
        (KB, "KB")
    } else {
        (1.0, "B")
    }
}

/// Tamaño suelto: `10 MB`, `2,4 GB`, `512 KB`.
pub fn format_bytes(bytes: u64) -> String {
    let (div, name) = unit(bytes);
    format!("{} {name}", number(bytes as f64 / div))
}

/// Cifras que se muestran a la derecha de la descarga: `2,4 de 10 MB` mientras avanza, el
/// tamaño suelto al terminar y nada si no hay nada recibido.
pub fn size_text(item: &DownloadItem) -> String {
    match (item.status, item.total) {
        (DownloadStatus::Completed, Some(total)) => format_bytes(total.max(item.bytes)),
        (DownloadStatus::Completed, None) => format_bytes(item.bytes),
        (DownloadStatus::InProgress | DownloadStatus::Paused, Some(total)) if total > 0 => {
            let (div, name) = unit(total);
            format!(
                "{} de {} {name}",
                number(item.bytes as f64 / div),
                number(total as f64 / div)
            )
        }
        _ if item.bytes > 0 => format_bytes(item.bytes),
        _ => String::new(),
    }
}

/// Avance de una descarga de 0 a 1, si se conoce el total.
pub fn fraction(item: &DownloadItem) -> Option<f32> {
    let total = item.total.filter(|t| *t > 0)?;
    Some((item.bytes as f64 / total as f64).clamp(0.0, 1.0) as f32)
}

/// Avance de todo lo que está en curso, para la barrita del botón: `None` si nada está en
/// curso; sin totales conocidos, `Some(0.0)` (algo corre, no se sabe cuánto). Se cuantiza a
/// 1/36 para que el botón no se repinte por cada bloque recibido.
pub fn overall_progress(items: &[DownloadItem]) -> Option<f32> {
    let (mut got, mut all, mut running) = (0u64, 0u64, false);
    for item in items {
        if item.status != DownloadStatus::InProgress {
            continue;
        }
        running = true;
        if let Some(total) = item.total.filter(|t| *t > 0) {
            got = got.saturating_add(item.bytes.min(total));
            all = all.saturating_add(total);
        }
    }
    if !running {
        return None;
    }
    if all == 0 {
        return Some(0.0);
    }
    let steps = 36.0;
    Some(((got as f64 / all as f64) * steps).floor() as f32 / steps as f32)
}

/// ¿Se ven igual las dos listas? Compara lo que el panel dibuja (el avance cuenta por su cifra
/// en pantalla y su barra en pasos de 1/200), no cada byte recibido: así un avance que no
/// cambia nada visible no repinta.
pub fn visibly_equal(a: &[DownloadItem], b: &[DownloadItem]) -> bool {
    let key = |i: &DownloadItem| {
        (
            i.id,
            i.status,
            size_text(i),
            fraction(i).map(|f| (f * 200.0) as u32),
        )
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.file_name == y.file_name && x.host == y.host && x.icon == y.icon && key(x) == key(y)
        })
}

// ---- Medidas (DIP, desde la esquina superior izquierda del panel) ------------------------------

/// Ancho del panel.
pub(crate) const WIDTH: f32 = 372.0;
/// Separación entre el botón de descargas y el panel.
pub(crate) const GAP: f32 = 4.0;
const HEADER_H: f32 = 46.0;
const ROW_H: f32 = 60.0;
/// Línea, aire y las dos filas del pie: «Abrir la carpeta de descargas» y «Ver todas las
/// descargas».
const FOOTER_H: f32 = 86.0;
/// Alto de cada fila del pie.
const FOOTER_ROW_H: f32 = 36.0;
/// Lo que dice el aviso de lista vacía (la lista de la sesión; lo anterior está en la página).
const EMPTY_TEXT: &str =
    "Aquí verá lo que descargue. Lo de antes está en «Ver todas las descargas».";
/// Alto del aviso de lista vacía.
const EMPTY_H: f32 = 96.0;
/// Filas que se ven a la vez; el resto se desplaza con la rueda.
pub(crate) const MAX_VISIBLE: usize = 5;
/// Aire entre el borde del panel y el resaltado de una fila.
const INSET: f32 = 6.0;
/// Recuadro con el tipo de archivo.
const TILE: f32 = 36.0;
/// Lado del icono de Windows dentro del recuadro: su tamaño normal, para que salga nítido.
const FILE_ICON: f32 = 32.0;
/// Iconos de tipo de archivo que el dibujo guarda a la vez.
const MAX_FILE_BITMAPS: usize = 24;
/// Cuánto se ve el icono de lo que no llegó a ser un archivo.
const GONE_OPACITY: f32 = 0.45;
const TILE_X: f32 = 14.0;
/// Donde empieza el texto: el nombre, el detalle y la fila del pie comparten esta línea.
const TEXT_X: f32 = TILE_X + TILE + 12.0;
/// Botón de ícono (mostrar en la carpeta, quitar, pausar…).
const TOOL: f32 = 30.0;
const TOOL_GAP: f32 = 2.0;
/// Borde derecho de los botones de ícono.
const TOOLS_RIGHT: f32 = WIDTH - 12.0;
const ROW_RADIUS: f32 = 8.0;
const TOOL_RADIUS: f32 = 6.0;
/// Radio con que Windows 11 recorta la ventana.
const WINDOW_RADIUS: f32 = 8.0;
const BAR_H: f32 = 3.0;
const THUMB_W: f32 = 3.0;

/// Filas que se muestran con `total` descargas y `scroll` filas ya pasadas.
pub(crate) fn visible_rows(total: usize, scroll: usize) -> usize {
    total.saturating_sub(scroll).min(MAX_VISIBLE)
}

/// Mayor desplazamiento posible (en filas) con `total` descargas.
pub(crate) fn max_scroll(total: usize) -> usize {
    total.saturating_sub(MAX_VISIBLE)
}

fn body_height(shown: usize) -> f32 {
    if shown == 0 {
        EMPTY_H
    } else {
        shown as f32 * ROW_H
    }
}

/// Alto del panel con `shown` filas a la vista.
pub(crate) fn height(shown: usize) -> f32 {
    HEADER_H + body_height(shown) + FOOTER_H
}

/// Acciones con botón propio: todas menos «Abrir», que es pulsar la fila.
fn tools_for(status: DownloadStatus) -> impl Iterator<Item = DownloadAction> {
    actions_for(status)
        .iter()
        .copied()
        .filter(|a| *a != DownloadAction::Open)
}

/// ¿Se abre el archivo al pulsar la fila?
fn opens(status: DownloadStatus) -> bool {
    actions_for(status).contains(&DownloadAction::Open)
}

fn tool_icon(action: DownloadAction) -> (Icon, f32) {
    match action {
        DownloadAction::Pause => (Icon::Pause, 14.0),
        DownloadAction::Resume => (Icon::Play, 14.0),
        DownloadAction::Cancel | DownloadAction::Remove => (Icon::Close, 9.0),
        DownloadAction::Open
        | DownloadAction::ShowInFolder
        | DownloadAction::OpenFolder
        | DownloadAction::OpenPage => (Icon::Folder, 16.0),
    }
}

/// Zonas de una fila.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RowZones {
    /// Toda la fila: lo que se resalta y se pulsa.
    pub row: RectF,
    pub tile: RectF,
    pub name: RectF,
    pub detail: RectF,
    /// Barra de avance, si la descarga sigue viva.
    pub bar: Option<RectF>,
    pub tools: Vec<(DownloadAction, RectF)>,
}

/// Zonas de la fila que ocupa la posición `slot` (0 = la de arriba) con ese estado.
pub(crate) fn row_zones(slot: usize, status: DownloadStatus) -> RowZones {
    let top = HEADER_H + slot as f32 * ROW_H;
    let count = tools_for(status).count() as f32;
    let width = count * TOOL + (count - 1.0).max(0.0) * TOOL_GAP;
    let mut x = TOOLS_RIGHT - width;
    let text_w = x - 8.0 - TEXT_X;
    let tools = tools_for(status)
        .map(|action| {
            let rect = RectF::new(x, top + (ROW_H - TOOL) / 2.0, TOOL, TOOL);
            x += TOOL + TOOL_GAP;
            (action, rect)
        })
        .collect();
    // Con barra de avance, los dos renglones suben para que el conjunto quede centrado.
    let (name, detail) = if is_live(status) {
        (top + 7.0, top + 26.0)
    } else {
        (top + 11.0, top + 31.0)
    };
    RowZones {
        row: RectF::new(INSET, top + 2.0, WIDTH - 2.0 * INSET, ROW_H - 4.0),
        tile: RectF::new(TILE_X, top + (ROW_H - TILE) / 2.0, TILE, TILE),
        name: RectF::new(TEXT_X, name, text_w, 19.0),
        detail: RectF::new(TEXT_X, detail, text_w, 18.0),
        bar: is_live(status).then(|| RectF::new(TEXT_X, top + 48.0, text_w, BAR_H)),
        tools,
    }
}

/// Zonas fijas: título, cierre, aviso de lista vacía y las dos filas del pie.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FrameZones {
    pub title: RectF,
    pub close: RectF,
    pub empty: RectF,
    /// Línea que separa la lista del pie.
    pub rule: RectF,
    pub folder: RectF,
    /// Fila «Ver todas las descargas», debajo de la de la carpeta.
    pub page: RectF,
}

pub(crate) fn frame_zones(shown: usize) -> FrameZones {
    let bottom = HEADER_H + body_height(shown);
    FrameZones {
        title: RectF::new(TILE_X + 2.0, 11.0, 240.0, 24.0),
        close: RectF::new(TOOLS_RIGHT - TOOL, 8.0, TOOL, TOOL),
        empty: RectF::new(TILE_X, HEADER_H, WIDTH - 2.0 * TILE_X, EMPTY_H),
        rule: RectF::new(0.0, bottom, WIDTH, 1.0),
        folder: RectF::new(INSET, bottom + 5.0, WIDTH - 2.0 * INSET, FOOTER_ROW_H),
        page: RectF::new(
            INSET,
            bottom + 5.0 + FOOTER_ROW_H + 4.0,
            WIDTH - 2.0 * INSET,
            FOOTER_ROW_H,
        ),
    }
}

/// Marca de desplazamiento al borde derecho, si la lista no cabe entera.
fn thumb(total: usize, scroll: usize, shown: usize) -> Option<RectF> {
    if total <= shown || shown == 0 {
        return None;
    }
    let track = body_height(shown) - 4.0;
    let height = (track * shown as f32 / total as f32).max(20.0);
    let max = max_scroll(total).max(1) as f32;
    let y = HEADER_H + 2.0 + (track - height) * (scroll as f32 / max).clamp(0.0, 1.0);
    Some(RectF::new(WIDTH - THUMB_W - 2.0, y, THUMB_W, height))
}

/// Elemento del panel bajo el puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hit {
    Close,
    Folder,
    /// «Ver todas las descargas».
    Page,
    /// La fila `slot` (posición a la vista, no índice de la lista) de un archivo que se abre.
    Row {
        slot: usize,
    },
    /// Un botón de la fila `slot`.
    Tool {
        slot: usize,
        action: DownloadAction,
    },
}

impl Hit {
    /// Fila a la que pertenece.
    pub(crate) fn slot(self) -> Option<usize> {
        match self {
            Self::Row { slot } | Self::Tool { slot, .. } => Some(slot),
            Self::Close | Self::Folder | Self::Page => None,
        }
    }

    /// Lo que pide la persona al pulsarlo; `None` en el cierre, que no sale del panel.
    pub(crate) fn action(self) -> Option<DownloadAction> {
        match self {
            Self::Close => None,
            Self::Folder => Some(DownloadAction::OpenFolder),
            Self::Page => Some(DownloadAction::OpenPage),
            Self::Row { .. } => Some(DownloadAction::Open),
            Self::Tool { action, .. } => Some(action),
        }
    }
}

/// Elemento bajo `(x, y)` (DIP dentro del panel) con las filas a la vista.
pub(crate) fn hit(x: f32, y: f32, shown: &[DownloadItem]) -> Option<Hit> {
    let frame = frame_zones(shown.len());
    if frame.close.contains(x, y) {
        return Some(Hit::Close);
    }
    if frame.folder.contains(x, y) {
        return Some(Hit::Folder);
    }
    if frame.page.contains(x, y) {
        return Some(Hit::Page);
    }
    for (slot, item) in shown.iter().enumerate() {
        let zones = row_zones(slot, item.status);
        for (action, rect) in zones.tools {
            if rect.contains(x, y) {
                return Some(Hit::Tool { slot, action });
            }
        }
        if opens(item.status) && zones.row.contains(x, y) {
            return Some(Hit::Row { slot });
        }
    }
    None
}

/// Posición del panel en DIP del cliente: su borde derecho con el del botón, sin salirse por la
/// izquierda de la ventana.
pub(crate) fn origin(button: RectF) -> (f32, f32) {
    ((button.right() - WIDTH).max(0.0), button.bottom() + GAP)
}

/// Estado visual del panel en un cuadro.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub hover: Option<Hit>,
    pub pressed: Option<Hit>,
}

/// Lo que se dibuja: las filas a la vista y dónde va la lista.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PanelView<'a> {
    pub shown: &'a [DownloadItem],
    pub total: usize,
    pub scroll: usize,
    pub look: Look,
}

/// Segunda línea de una fila: la cifra (va en Plex Mono) y lo demás. Con el puntero sobre un
/// botón, dice qué hace; sobre la fila de un archivo terminado, que se abre.
fn detail_parts(item: &DownloadItem, hover: Option<Hit>) -> (String, String) {
    if let Some(Hit::Tool { action, .. }) = hover {
        return (String::new(), action.label().to_owned());
    }
    let (size, rest) = match item.status {
        DownloadStatus::Completed if matches!(hover, Some(Hit::Row { .. })) => {
            (size_text(item), DownloadAction::Open.label().to_owned())
        }
        DownloadStatus::Completed => (size_text(item), item.host.clone()),
        DownloadStatus::InProgress => {
            let size = size_text(item);
            let rest = if size.is_empty() {
                status_text(item.status)
            } else {
                item.host.clone()
            };
            (size, rest)
        }
        DownloadStatus::Paused => (size_text(item), status_text(item.status)),
        DownloadStatus::Canceled | DownloadStatus::Failed(_) => {
            (String::new(), status_text(item.status))
        }
    };
    if size.is_empty() || rest.is_empty() {
        (size, rest)
    } else {
        (size, format!(" \u{00B7} {rest}"))
    }
}

/// Crea la ventana emergente, oculta, con `owner` como dueña.
pub(crate) fn create_window(owner: HWND, proc: WNDPROC) -> Option<HWND> {
    // SAFETY: con `None` devuelve el módulo del ejecutable actual.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    // SAFETY: carga un cursor del sistema; `IDC_ARROW` es un identificador válido.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.ok()?;
    let class = WNDCLASSW {
        lpfnWndProc: proc,
        hInstance: instance,
        hCursor: cursor,
        lpszClassName: CLASS,
        ..Default::default()
    };
    // SAFETY: `class` está completa y vive durante la llamada.
    if unsafe { RegisterClassW(&class) } == 0
        && Error::from_thread().code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult()
    {
        return None;
    }
    // SAFETY: la clase está registrada y la dueña es la ventana principal. Sin `WS_VISIBLE`.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            CLASS,
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            Some(instance),
            None,
        )
    }
    .ok()?;
    // Esquinas redondeadas en Windows 11; Windows 10 no lo admite y queda recta.
    set_dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
    Some(hwnd)
}

/// El borde que pone Windows 11 sobre la ventana, del color del tema.
pub(crate) fn set_border(hwnd: HWND, theme: Theme) {
    set_dwm(hwnd, DWMWA_BORDER_COLOR, &colorref(theme.palette().divider));
}

/// Con `on`, la ventana existe y pinta pero no se compone en el escritorio: se abre ya dibujada,
/// sin un cuadro en blanco.
pub(crate) fn set_cloaked(hwnd: HWND, on: bool) {
    set_dwm(hwnd, DWMWA_CLOAK, &BOOL::from(on));
}

/// Pone un atributo del compositor. Lo que esta versión de Windows no admite se deja pasar.
fn set_dwm<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) {
    // SAFETY: `value` vive durante la llamada y su tamaño es el que se pasa.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            std::ptr::from_ref(value).cast(),
            size_of::<T>() as u32,
        )
    };
}

/// Dibujo del panel sobre su ventana.
pub(crate) struct PanelRenderer {
    target: ID2D1RenderTarget,
    /// El mismo destino, si es una ventana (en las pruebas es un mapa de bits).
    window: Option<ID2D1HwndRenderTarget>,
    dwrite: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    icons: IconSet,
    title: IDWriteTextFormat,
    name: IDWriteTextFormat,
    detail: IDWriteTextFormat,
    figures: IDWriteTextFormat,
    footer: IDWriteTextFormat,
    empty: IDWriteTextFormat,
    /// Iconos de tipo de archivo ya pasados a mapas de bits de este destino.
    file_icons: RefCell<Vec<(FileIcon, ID2D1Bitmap)>>,
}

/// Formato del nombre del archivo: si no cabe, los puntos suspensivos van antes de la
/// extensión («Plantilla de informaci….xlsx»), como en Chrome, para que siempre se vea el tipo.
fn keep_extension(dwrite: &IDWriteFactory, format: IDWriteTextFormat) -> Result<IDWriteTextFormat> {
    let trimming = DWRITE_TRIMMING {
        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
        // Se conserva el texto desde el último punto.
        delimiter: u32::from('.'),
        delimiterCount: 1,
    };
    // SAFETY: fábrica y formato válidos en su hilo; `trimming` vive durante la llamada.
    unsafe {
        let ellipsis = dwrite.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(&trimming, &ellipsis)?;
    }
    Ok(format)
}

impl PanelRenderer {
    pub(crate) fn new(hwnd: HWND, dpi: u32) -> Result<Self> {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        // Por procesador: es un dibujo chico y casi quieto. Medido (558 por 590 px): crearlo tarda
        // 3 ms en vez de 15 a 30 ms por la tarjeta gráfica, cada cuadro lo mismo (1 ms), y no
        // espera a la tarjeta cuando está ocupada con un video ni le reserva memoria.
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: (rect.right - rect.left).max(1) as u32,
                height: (rect.bottom - rect.top).max(1) as u32,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        // SAFETY: crea objetos COM de dibujo; todo lo pasado vive durante cada llamada.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let window = factory.CreateHwndRenderTarget(&props, &hwnd_props)?;
            let mut renderer = Self::with_target(&factory, window.cast()?, dpi)?;
            renderer.window = Some(window);
            Ok(renderer)
        }
    }

    /// Dibujo sobre `target` (la ventana, o un mapa de bits en las pruebas).
    fn with_target(factory: &ID2D1Factory, target: ID2D1RenderTarget, dpi: u32) -> Result<Self> {
        // SAFETY: crea objetos COM de dibujo; todo lo pasado vive durante cada llamada.
        let (dwrite, brush): (IDWriteFactory, _) = unsafe {
            target.SetDpi(dpi as f32, dpi as f32);
            (
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                target.CreateSolidColorBrush(&rgb(0), None)?,
            )
        };
        let icons = IconSet::new(factory)?;
        let sans = crate::gdi::text_family();
        let mono: HSTRING = pick_family(&dwrite, BRAND_MONO, FALLBACK_MONO);
        let base = Style {
            weight: DWRITE_FONT_WEIGHT_NORMAL,
            size: 12.0,
            wrap: false,
            center: false,
            middle: true,
        };
        let sized = |family: &HSTRING, weight, size, center| {
            text_format(
                &dwrite,
                family,
                Style {
                    weight,
                    size,
                    center,
                    ..base
                },
            )
        };
        Ok(Self {
            title: sized(&sans, DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.0, false)?,
            name: keep_extension(
                &dwrite,
                sized(&sans, DWRITE_FONT_WEIGHT_SEMI_BOLD, 13.0, false)?,
            )?,
            detail: sized(&sans, DWRITE_FONT_WEIGHT_NORMAL, 12.0, false)?,
            figures: sized(&mono, DWRITE_FONT_WEIGHT_NORMAL, 12.0, false)?,
            footer: sized(&sans, DWRITE_FONT_WEIGHT_NORMAL, 13.0, false)?,
            // El aviso de lista vacía es largo: se parte en renglones.
            empty: text_format(
                &dwrite,
                &sans,
                Style {
                    weight: DWRITE_FONT_WEIGHT_NORMAL,
                    size: 13.0,
                    wrap: true,
                    center: true,
                    ..base
                },
            )?,
            target,
            window: None,
            dwrite,
            brush,
            icons,
            file_icons: RefCell::default(),
        })
    }

    pub(crate) fn resize(&self, width: u32, height: u32) -> Result<()> {
        let size = D2D_SIZE_U {
            width: width.max(1),
            height: height.max(1),
        };
        match &self.window {
            // SAFETY: `size` es válido durante la llamada.
            Some(window) => unsafe { window.Resize(&size) },
            None => Ok(()),
        }
    }

    pub(crate) fn set_dpi(&self, dpi: u32) {
        // SAFETY: llamada sin punteros sobre un destino válido.
        unsafe { self.target.SetDpi(dpi as f32, dpi as f32) };
    }

    fn text(&self, text: &str, format: &IDWriteTextFormat, rect: RectF, hex: u32) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: destino, formato y pincel válidos; `wide` y el rectángulo viven durante la
        // llamada.
        unsafe {
            self.brush.SetColor(&rgb(hex));
            self.target.DrawText(
                &wide,
                format,
                &d2d(rect),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Ancho que ocupa `text`, con sus espacios del final.
    fn width(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: formato válido; `wide` y `metrics` viven durante cada llamada.
        let measured = unsafe {
            self.dwrite
                .CreateTextLayout(&wide, format, WIDTH, ROW_H)
                .and_then(|layout| layout.GetMetrics(&mut metrics))
        };
        match measured {
            Ok(()) => metrics.widthIncludingTrailingWhitespace,
            Err(_) => 0.0,
        }
    }

    fn fill(&self, rect: RectF, radius: f32, hex: u32) {
        let rounded = D2D1_ROUNDED_RECT {
            rect: d2d(rect),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(hex));
            self.target.FillRoundedRectangle(&rounded, &self.brush);
        }
    }

    fn icon(&self, (icon, size): (Icon, f32), rect: RectF, hex: u32) {
        // SAFETY: llamada sin punteros sobre un pincel válido.
        unsafe { self.brush.SetColor(&rgb(hex)) };
        self.icons.draw_sized(
            &self.target,
            &self.brush,
            icon,
            (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0),
            size,
        );
    }

    /// Dibuja el icono de Windows de un tipo de archivo en el centro de `tile`. `false` si no se
    /// pudo.
    fn file_icon(&self, icon: &FileIcon, tile: RectF, opacity: f32) -> bool {
        let Ok(mut cache) = self.file_icons.try_borrow_mut() else {
            return false;
        };
        let at = match cache.iter().position(|(known, _)| known == icon) {
            Some(at) => at,
            None => {
                let Ok(bitmap) = self.bitmap(icon) else {
                    return false;
                };
                // Los que se ven son pocos: si hay de sobra, son de filas que ya se fueron.
                if cache.len() >= MAX_FILE_BITMAPS {
                    cache.clear();
                }
                cache.push((icon.clone(), bitmap));
                cache.len() - 1
            }
        };
        let place = RectF::new(
            tile.x + (tile.width - FILE_ICON) / 2.0,
            tile.y + (tile.height - FILE_ICON) / 2.0,
            FILE_ICON,
            FILE_ICON,
        );
        // SAFETY: destino y mapa de bits válidos entre BeginDraw y EndDraw; el rectángulo vive
        // durante la llamada.
        unsafe {
            self.target.DrawBitmap(
                &cache[at].1,
                Some(&d2d(place)),
                opacity,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
        true
    }

    fn bitmap(&self, icon: &FileIcon) -> Result<ID2D1Bitmap> {
        let side = icon.side();
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        // SAFETY: `pixels` tiene `side * side * 4` bytes (lo asegura `FileIcon`) y vive durante la
        // llamada, que los copia.
        unsafe {
            self.target.CreateBitmap(
                D2D_SIZE_U {
                    width: side,
                    height: side,
                },
                Some(icon.pixels().as_ptr().cast()),
                side * 4,
                &props,
            )
        }
    }

    /// Fondo de lo que está bajo el puntero o pulsado, si lo está.
    fn backdrop(&self, hit: Hit, rect: RectF, radius: f32, look: Look, theme: Theme) {
        let pal = theme.palette();
        if look.pressed == Some(hit) && look.hover == Some(hit) {
            self.fill(rect, radius, lerp_color(pal.hover, pal.text, 0.14));
        } else if look.hover == Some(hit) {
            self.fill(rect, radius, pal.hover);
        }
    }

    fn draw_row(&self, slot: usize, item: &DownloadItem, look: Look, theme: Theme) {
        let pal = theme.palette();
        let zones = row_zones(slot, item.status);
        let hover = look.hover.filter(|h| h.slot() == Some(slot));
        // Lo que no llegó a ser un archivo se ve apagado.
        let gone = matches!(
            item.status,
            DownloadStatus::Canceled | DownloadStatus::Failed(_)
        );
        self.backdrop(Hit::Row { slot }, zones.row, ROW_RADIUS, look, theme);

        let ink = if gone { pal.muted } else { pal.text };
        let opacity = if gone { GONE_OPACITY } else { 1.0 };
        let drawn = item
            .icon
            .as_ref()
            .is_some_and(|icon| self.file_icon(icon, zones.tile, opacity));
        if !drawn {
            self.fill(zones.tile, ROW_RADIUS, pal.strip);
            self.icon((Icon::File, 18.0), zones.tile, ink);
        }

        self.text(&item.file_name, &self.name, zones.name, ink);
        let (size, rest) = detail_parts(item, hover);
        let mut at = zones.detail;
        if !size.is_empty() {
            self.text(&size, &self.figures, at, pal.muted);
            let used = self.width(&size, &self.figures).min(at.width);
            at.x += used;
            at.width -= used;
        }
        if at.width > 1.0 {
            self.text(&rest, &self.detail, at, pal.muted);
        }

        if let Some(track) = zones.bar {
            self.fill(track, BAR_H / 2.0, pal.line);
            let (done, color) = match (fraction(item), item.status) {
                (Some(f), DownloadStatus::Paused) => (f, pal.muted),
                (Some(f), _) => (f, pal.mark),
                // Sin total: una cuña corta, que dice que algo corre sin inventar un porcentaje.
                (None, _) => (0.06, pal.mark),
            };
            if done > 0.0 {
                let bar = RectF::new(track.x, track.y, track.width * done, track.height);
                self.fill(bar, BAR_H / 2.0, color);
            }
        }
        for (action, rect) in &zones.tools {
            let this = Hit::Tool {
                slot,
                action: *action,
            };
            self.backdrop(this, *rect, TOOL_RADIUS, look, theme);
            let ink = if look.hover == Some(this) {
                pal.text
            } else {
                pal.muted
            };
            self.icon(tool_icon(*action), *rect, ink);
        }
    }

    /// Dibuja el panel con las filas a la vista. Devuelve el error de `EndDraw`; con
    /// `D2DERR_RECREATE_TARGET` quien llama suelta el dibujo y lo recrea.
    pub(crate) fn draw(&self, view: PanelView<'_>, theme: Theme) -> Result<()> {
        let pal = theme.palette();
        let PanelView { shown, look, .. } = view;
        let frame = frame_zones(shown.len());
        // SAFETY: destino válido; BeginDraw y EndDraw se emparejan en esta función.
        let size = unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&rgb(pal.field)));
            self.target.GetSize()
        };
        self.text("Descargas", &self.title, frame.title, pal.text);
        self.backdrop(Hit::Close, frame.close, TOOL_RADIUS, look, theme);
        self.icon((Icon::Close, 9.0), frame.close, pal.muted);

        if shown.is_empty() {
            let mark = RectF::new(frame.empty.x, frame.empty.y + 8.0, frame.empty.width, 24.0);
            self.icon((Icon::Download, 20.0), mark, pal.muted);
            let text = RectF::new(frame.empty.x, frame.empty.y + 38.0, frame.empty.width, 52.0);
            self.text(EMPTY_TEXT, &self.empty, text, pal.muted);
        }
        for (slot, item) in shown.iter().enumerate() {
            self.draw_row(slot, item, look, theme);
        }
        if let Some(thumb) = thumb(view.total, view.scroll, shown.len()) {
            self.fill(thumb, THUMB_W / 2.0, lerp_color(pal.line, pal.muted, 0.4));
        }

        self.fill(frame.rule, 0.0, pal.line);
        self.backdrop(Hit::Folder, frame.folder, ROW_RADIUS, look, theme);
        let mark = RectF::new(TILE_X, frame.folder.y, TILE, frame.folder.height);
        self.icon((Icon::Folder, 16.0), mark, pal.muted);
        let label = RectF::new(
            TEXT_X,
            frame.folder.y,
            TOOLS_RIGHT - TEXT_X,
            frame.folder.height,
        );
        self.text(
            DownloadAction::OpenFolder.label(),
            &self.footer,
            label,
            pal.text,
        );
        self.backdrop(Hit::Page, frame.page, ROW_RADIUS, look, theme);
        let mark = RectF::new(TILE_X, frame.page.y, TILE, frame.page.height);
        self.icon((Icon::Download, 16.0), mark, pal.muted);
        let label = RectF::new(
            TEXT_X,
            frame.page.y,
            TOOLS_RIGHT - TEXT_X,
            frame.page.height,
        );
        self.text(
            DownloadAction::OpenPage.label(),
            &self.footer,
            label,
            pal.text,
        );

        let edge = D2D1_ROUNDED_RECT {
            rect: d2d(RectF::new(0.0, 0.0, size.width, size.height).inflate(-0.5)),
            radiusX: WINDOW_RADIUS,
            radiusY: WINDOW_RADIUS,
        };
        // SAFETY: destino y pincel válidos; empareja el BeginDraw de arriba.
        unsafe {
            self.brush.SetColor(&rgb(pal.line));
            self.target
                .DrawRoundedRectangle(&edge, &self.brush, 1.0, None);
            self.target.EndDraw(None, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, bytes: u64, total: Option<u64>, status: DownloadStatus) -> DownloadItem {
        DownloadItem {
            id,
            file_name: format!("archivo{id}.zip"),
            host: "descargas.example".to_owned(),
            bytes,
            total,
            status,
            icon: None,
        }
    }

    const MB: u64 = 1024 * 1024;

    #[test]
    fn el_tamano_se_escribe_con_coma_decimal() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1,5 KB");
        assert_eq!(format_bytes(10 * MB), "10 MB");
        assert_eq!(format_bytes(MB * 5 / 2), "2,5 MB");
        assert_eq!(format_bytes(3 * 1024 * MB), "3 GB");
    }

    #[test]
    fn el_avance_dice_cuanto_lleva_de_cuanto() {
        let en_curso = item(1, MB * 12 / 5, Some(10 * MB), DownloadStatus::InProgress);
        assert_eq!(size_text(&en_curso), "2,4 de 10 MB");
        let sin_total = item(2, 3 * MB, None, DownloadStatus::InProgress);
        assert_eq!(size_text(&sin_total), "3 MB");
        let terminada = item(3, 10 * MB, Some(10 * MB), DownloadStatus::Completed);
        assert_eq!(size_text(&terminada), "10 MB");
        let nada = item(4, 0, None, DownloadStatus::Canceled);
        assert_eq!(size_text(&nada), "");
        // Unidad por el total: 500 KB de 2 MB se leen en MB.
        let pausada = item(5, 512 * 1024, Some(2 * MB), DownloadStatus::Paused);
        assert_eq!(size_text(&pausada), "0,5 de 2 MB");
    }

    #[test]
    fn el_estado_se_dice_en_espanol_con_el_motivo() {
        assert_eq!(status_text(DownloadStatus::InProgress), "En curso");
        assert_eq!(status_text(DownloadStatus::Paused), "En pausa");
        assert_eq!(status_text(DownloadStatus::Canceled), "Cancelada");
        assert_eq!(status_text(DownloadStatus::Completed), "Terminada");
        assert_eq!(
            status_text(DownloadStatus::Failed(DownloadFailure::NoSpace)),
            "Falló: no hay espacio en el disco"
        );
        assert!(
            status_text(DownloadStatus::Failed(DownloadFailure::Blocked)).contains("seguridad")
        );
    }

    #[test]
    fn cada_estado_ofrece_sus_acciones() {
        use DownloadAction::*;
        assert_eq!(actions_for(DownloadStatus::InProgress), [Pause, Cancel]);
        assert_eq!(actions_for(DownloadStatus::Paused), [Resume, Cancel]);
        assert_eq!(
            actions_for(DownloadStatus::Completed),
            [Open, ShowInFolder, Remove]
        );
        assert_eq!(actions_for(DownloadStatus::Canceled), [Remove]);
        assert_eq!(
            actions_for(DownloadStatus::Failed(DownloadFailure::Network)),
            [Remove]
        );
        // Abrir solo se ofrece con el archivo terminado.
        for status in [
            DownloadStatus::InProgress,
            DownloadStatus::Paused,
            DownloadStatus::Canceled,
            DownloadStatus::Failed(DownloadFailure::File),
        ] {
            assert!(!actions_for(status).contains(&Open));
        }
    }

    #[test]
    fn la_barrita_del_boton_resume_lo_que_esta_en_curso() {
        assert_eq!(overall_progress(&[]), None);
        let terminada = item(1, 10, Some(10), DownloadStatus::Completed);
        assert_eq!(overall_progress(&[terminada]), None);
        let mitad = item(1, 5 * MB, Some(10 * MB), DownloadStatus::InProgress);
        assert_eq!(overall_progress(std::slice::from_ref(&mitad)), Some(0.5));
        // Sin total conocido: algo corre, pero no se sabe cuánto.
        let ciega = item(2, 5 * MB, None, DownloadStatus::InProgress);
        assert_eq!(overall_progress(std::slice::from_ref(&ciega)), Some(0.0));
        // Dos descargas: se suman las que tienen total.
        let otra = item(3, 5 * MB, Some(30 * MB), DownloadStatus::InProgress);
        let junto = overall_progress(&[mitad, ciega, otra]).unwrap();
        assert!((junto - 10.0 / 40.0).abs() < 1.0 / 36.0);
        // Una pausada no cuenta.
        let pausada = item(4, MB, Some(10 * MB), DownloadStatus::Paused);
        assert_eq!(overall_progress(&[pausada]), None);
    }

    #[test]
    fn un_avance_que_no_cambia_lo_que_se_ve_no_repinta() {
        let a = vec![item(
            1,
            1_000_000,
            Some(100 * MB),
            DownloadStatus::InProgress,
        )];
        // Unos cientos de bytes más: misma cifra y misma barra.
        let b = vec![item(
            1,
            1_000_300,
            Some(100 * MB),
            DownloadStatus::InProgress,
        )];
        assert!(visibly_equal(&a, &b));
        // Un megabyte más cambia la cifra.
        let c = vec![item(
            1,
            2_100_000,
            Some(100 * MB),
            DownloadStatus::InProgress,
        )];
        assert!(!visibly_equal(&a, &c));
        // Cambiar de estado siempre se ve.
        let d = vec![item(1, 1_000_000, Some(100 * MB), DownloadStatus::Paused)];
        assert!(!visibly_equal(&a, &d));
        assert!(!visibly_equal(&a, &[]));
    }

    #[test]
    fn las_filas_a_la_vista_y_el_desplazamiento_se_acotan() {
        assert_eq!(visible_rows(0, 0), 0);
        assert_eq!(visible_rows(3, 0), 3);
        assert_eq!(visible_rows(50, 0), MAX_VISIBLE);
        assert_eq!(visible_rows(50, 48), 2);
        assert_eq!(max_scroll(3), 0);
        assert_eq!(max_scroll(50), 50 - MAX_VISIBLE);
        assert!(height(MAX_VISIBLE) > height(1));
        assert!(height(0) > HEADER_H + FOOTER_H);
    }

    #[test]
    fn las_zonas_caben_en_el_panel_y_no_se_pisan() {
        for shown in 0..=MAX_VISIBLE {
            let h = height(shown);
            let frame = frame_zones(shown);
            let mut zones = vec![
                frame.title,
                frame.close,
                frame.rule,
                frame.folder,
                frame.page,
            ];
            if shown == 0 {
                zones.push(frame.empty);
            }
            for slot in 0..shown {
                let status = match slot % 3 {
                    0 => DownloadStatus::Completed,
                    1 => DownloadStatus::InProgress,
                    _ => DownloadStatus::Canceled,
                };
                let z = row_zones(slot, status);
                assert!(z.row.x >= 0.0 && z.row.right() <= WIDTH);
                for inside in [z.tile, z.name, z.detail].into_iter().chain(z.bar) {
                    assert!(
                        inside.y >= z.row.y && inside.bottom() <= z.row.bottom(),
                        "{inside:?} se sale de su fila {:?}",
                        z.row
                    );
                }
                zones.extend([z.tile, z.name, z.detail].into_iter().chain(z.bar));
                zones.extend(z.tools.iter().map(|(_, r)| *r));
            }
            for (i, a) in zones.iter().enumerate() {
                assert!(
                    a.x >= 0.0 && a.right() <= WIDTH && a.y >= 0.0 && a.bottom() <= h,
                    "zona {i} fuera del panel con {shown} filas: {a:?}"
                );
                for b in &zones[i + 1..] {
                    assert!(!a.intersects(*b), "las zonas se pisan: {a:?} y {b:?}");
                }
            }
        }
    }

    #[test]
    fn el_aviso_de_lista_vacia_dice_donde_estan_las_anteriores() {
        assert_eq!(
            EMPTY_TEXT,
            "Aquí verá lo que descargue. Lo de antes está en «Ver todas las descargas»."
        );
        assert_eq!(DownloadAction::OpenPage.label(), "Ver todas las descargas");
        // El aviso cabe en el alto de la lista vacía.
        let frame = frame_zones(0);
        assert!(frame.empty.y + 38.0 + 52.0 <= frame.empty.bottom());
        // El enlace a la página no cuelga de ninguna descarga: ninguna fila lo ofrece.
        for status in [
            DownloadStatus::InProgress,
            DownloadStatus::Paused,
            DownloadStatus::Completed,
            DownloadStatus::Canceled,
            DownloadStatus::Failed(DownloadFailure::Network),
        ] {
            assert!(!actions_for(status).contains(&DownloadAction::OpenPage));
        }
    }

    #[test]
    fn abrir_es_la_fila_y_lo_demas_son_botones() {
        use DownloadAction::*;
        let tools = |status| tools_for(status).collect::<Vec<_>>();
        assert_eq!(tools(DownloadStatus::Completed), [ShowInFolder, Remove]);
        assert_eq!(tools(DownloadStatus::InProgress), [Pause, Cancel]);
        assert_eq!(tools(DownloadStatus::Paused), [Resume, Cancel]);
        assert_eq!(tools(DownloadStatus::Canceled), [Remove]);
        assert!(opens(DownloadStatus::Completed));
        assert!(!opens(DownloadStatus::InProgress));
        // Ninguna acción se quedó sin sitio: cada una es un botón o la fila.
        for status in [
            DownloadStatus::InProgress,
            DownloadStatus::Paused,
            DownloadStatus::Completed,
            DownloadStatus::Canceled,
            DownloadStatus::Failed(DownloadFailure::Network),
        ] {
            let count = tools(status).len() + usize::from(opens(status));
            assert_eq!(count, actions_for(status).len());
        }
    }

    #[test]
    fn el_icono_que_llega_se_repinta() {
        let sin = item(1, MB, Some(MB), DownloadStatus::Completed);
        let mut con = sin.clone();
        con.icon = FileIcon::new(1, vec![0; 4]);
        assert!(!visibly_equal(
            std::slice::from_ref(&sin),
            std::slice::from_ref(&con)
        ));
        assert!(visibly_equal(
            std::slice::from_ref(&con),
            std::slice::from_ref(&con.clone())
        ));
    }

    #[test]
    fn el_segundo_renglon_dice_lo_que_toca() {
        let lista = item(1, 10 * MB, Some(10 * MB), DownloadStatus::Completed);
        let parts = |i: &DownloadItem, h| {
            let (a, b) = detail_parts(i, h);
            format!("{a}{b}")
        };
        assert_eq!(parts(&lista, None), "10 MB · descargas.example");
        let fila = Some(Hit::Row { slot: 0 });
        assert_eq!(parts(&lista, fila), "10 MB · Abrir");
        let boton = Some(Hit::Tool {
            slot: 0,
            action: DownloadAction::ShowInFolder,
        });
        assert_eq!(parts(&lista, boton), "Mostrar en la carpeta");
        let corre = item(2, MB * 12 / 5, Some(10 * MB), DownloadStatus::InProgress);
        assert_eq!(parts(&corre, None), "2,4 de 10 MB · descargas.example");
        let empieza = item(3, 0, None, DownloadStatus::InProgress);
        assert_eq!(parts(&empieza, None), "En curso");
        let pausa = item(4, 5 * MB, Some(10 * MB), DownloadStatus::Paused);
        assert_eq!(parts(&pausa, None), "5 de 10 MB · En pausa");
        let falla = item(
            5,
            MB,
            Some(10 * MB),
            DownloadStatus::Failed(DownloadFailure::NoSpace),
        );
        assert_eq!(parts(&falla, None), "Falló: no hay espacio en el disco");
    }

    #[test]
    fn la_marca_de_desplazamiento_solo_sale_si_no_cabe_todo() {
        assert_eq!(thumb(0, 0, 0), None);
        assert_eq!(thumb(MAX_VISIBLE, 0, MAX_VISIBLE), None);
        let arriba = thumb(20, 0, MAX_VISIBLE).unwrap();
        let abajo = thumb(20, max_scroll(20), MAX_VISIBLE).unwrap();
        assert!(arriba.y >= HEADER_H);
        assert!(abajo.y > arriba.y);
        assert!(abajo.bottom() <= HEADER_H + MAX_VISIBLE as f32 * ROW_H);
        assert!(abajo.right() <= WIDTH);
    }

    #[test]
    fn la_prueba_de_impacto_encuentra_cada_boton() {
        let shown = vec![
            item(1, MB, Some(10 * MB), DownloadStatus::InProgress),
            item(2, 10 * MB, Some(10 * MB), DownloadStatus::Completed),
        ];
        let frame = frame_zones(shown.len());
        assert_eq!(
            hit(frame.close.x + 1.0, frame.close.y + 1.0, &shown),
            Some(Hit::Close)
        );
        assert_eq!(
            hit(frame.folder.x + 1.0, frame.folder.y + 1.0, &shown),
            Some(Hit::Folder)
        );
        assert_eq!(
            hit(frame.page.x + 1.0, frame.page.y + 1.0, &shown),
            Some(Hit::Page)
        );
        assert_eq!(
            Hit::Page.action(),
            Some(DownloadAction::OpenPage),
            "la fila no apunta a ninguna descarga"
        );
        assert_eq!(Hit::Page.slot(), None);
        let z0 = row_zones(0, DownloadStatus::InProgress);
        let (action, rect) = z0.tools[1];
        assert_eq!(action, DownloadAction::Cancel);
        assert_eq!(
            hit(rect.x + 1.0, rect.y + 1.0, &shown),
            Some(Hit::Tool { slot: 0, action })
        );
        // Un archivo a medias no se abre al pulsar su fila; uno terminado, sí.
        assert_eq!(hit(z0.name.x + 1.0, z0.name.y + 1.0, &shown), None);
        let z1 = row_zones(1, DownloadStatus::Completed);
        let fila = Some(Hit::Row { slot: 1 });
        assert_eq!(hit(z1.name.x + 1.0, z1.name.y + 1.0, &shown), fila);
        assert_eq!(hit(z1.tile.x + 1.0, z1.tile.y + 1.0, &shown), fila);
        assert_eq!(fila.and_then(Hit::action), Some(DownloadAction::Open));
        let (action, rect) = z1.tools[0];
        assert_eq!(action, DownloadAction::ShowInFolder);
        assert_eq!(
            hit(rect.x + 1.0, rect.y + 1.0, &shown),
            Some(Hit::Tool { slot: 1, action })
        );
        assert_eq!(hit(-3.0, -3.0, &shown), None);
    }

    #[test]
    fn el_panel_cuelga_del_boton_y_no_se_sale_por_la_izquierda() {
        let button = RectF::new(900.0, 8.0, 36.0, 36.0);
        let (x, y) = origin(button);
        assert_eq!(x + WIDTH, button.right());
        assert_eq!(y, button.bottom() + GAP);
        let (x, _) = origin(RectF::new(100.0, 8.0, 36.0, 36.0));
        assert_eq!(x, 0.0);
    }

    // ---- Captura a mano --------------------------------------------------------------------------

    use windows::Win32::{
        Graphics::{
            Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT},
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::{GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, WICBitmapLockRead},
        },
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
    };

    fn muestra() -> Vec<DownloadItem> {
        let one = |id, name: &str, host: &str, bytes, total, status| DownloadItem {
            id,
            file_name: name.to_owned(),
            host: host.to_owned(),
            bytes,
            total,
            status,
            icon: crate::file_icon::file_icons(&[crate::file_icon::file_kind(name)])
                .pop()
                .flatten(),
        };
        use DownloadStatus::*;
        vec![
            one(
                1,
                "instalador-herramienta-4.2.0-x64.msi",
                "descargas.example",
                66 * MB,
                Some(148 * MB),
                InProgress,
            ),
            one(
                2,
                "Foto del evento de noviembre con todo el equipo.jpg.jpeg",
                "fotos.example",
                576 * 1024,
                Some(576 * 1024),
                Completed,
            ),
            one(
                3,
                "Informe trimestral.pdf",
                "correo.example",
                2 * MB + MB / 3,
                Some(2 * MB + MB / 3),
                Completed,
            ),
            one(
                4,
                "copia.backup",
                "nube.example",
                310 * MB,
                Some(1200 * MB),
                Paused,
            ),
            one(
                5,
                "video.mp4",
                "videos.example",
                MB,
                Some(90 * MB),
                Failed(DownloadFailure::Network),
            ),
            one(6, "base.csv", "datos.example", 0, None, Canceled),
        ]
    }

    fn render_to_bmp(view: PanelView<'_>, theme: Theme, path: &str) {
        let dpi = 144;
        let px = |v: f32| (v * dpi as f32 / 96.0).round() as u32;
        let (w, h) = (px(WIDTH), px(height(view.shown.len())));
        // SAFETY: objetos COM de la prueba; todo vive durante cada llamada.
        unsafe {
            let wic = crate::paint::create_wic_factory().unwrap();
            let bitmap = wic
                .CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
                .unwrap();
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            };
            let target = factory
                .CreateWicBitmapRenderTarget(&bitmap, &props)
                .unwrap();
            let renderer = PanelRenderer::with_target(&factory, target, dpi).unwrap();
            renderer.draw(view, theme).unwrap();
            drop(renderer);
            let lock = bitmap
                .Lock(std::ptr::null(), WICBitmapLockRead.0 as u32)
                .unwrap();
            let (mut size, mut data) = (0u32, std::ptr::null_mut::<u8>());
            lock.GetDataPointer(&mut size, &mut data).unwrap();
            let stride = lock.GetStride().unwrap() as usize;
            let len = (w * h * 4) as usize;
            let mut file = b"BM".to_vec();
            for n in [(54 + len) as u32, 0, 54, 40, w, (-(h as i32)) as u32] {
                file.extend_from_slice(&n.to_le_bytes());
            }
            file.extend_from_slice(&[1, 0, 32, 0]);
            file.extend_from_slice(&[0u8; 24]);
            let pixels = std::slice::from_raw_parts(data, size as usize);
            for row in 0..h as usize {
                file.extend_from_slice(&pixels[row * stride..row * stride + w as usize * 4]);
            }
            std::fs::write(path, file).unwrap();
        }
    }

    /// Dibuja el panel sobre mapas de bits y los guarda como BMP en la carpeta de
    /// `TECNONAV_CAPTURAS`. No abre ventanas. A mano:
    /// `cargo test -p tn-shell downloads_panel::tests::captura -- --ignored`.
    #[test]
    #[ignore = "escribe imágenes; se corre a mano para revisar el dibujo"]
    fn captura_del_dibujo() {
        let Ok(dir) = std::env::var("TECNONAV_CAPTURAS") else {
            return;
        };
        // SAFETY: inicializa COM en este hilo para WIC.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let items = muestra();
        for (theme, tone) in [(Theme::Light, "claro"), (Theme::Dark, "oscuro")] {
            let looks = [
                ("quieto", None),
                ("fila", Some(Hit::Row { slot: 1 })),
                (
                    "boton",
                    Some(Hit::Tool {
                        slot: 2,
                        action: DownloadAction::ShowInFolder,
                    }),
                ),
                ("pie", Some(Hit::Folder)),
                ("pie-todas", Some(Hit::Page)),
            ];
            for (name, hover) in looks {
                let view = PanelView {
                    shown: &items[..MAX_VISIBLE],
                    total: items.len(),
                    scroll: 0,
                    look: Look {
                        hover,
                        pressed: None,
                    },
                };
                render_to_bmp(view, theme, &format!("{dir}\\descargas-{tone}-{name}.bmp"));
            }
            let vacio = PanelView {
                shown: &[],
                total: 0,
                scroll: 0,
                look: Look::default(),
            };
            render_to_bmp(vacio, theme, &format!("{dir}\\descargas-{tone}-vacio.bmp"));
        }
    }
}

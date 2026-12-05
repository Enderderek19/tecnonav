//! Menú emergente propio, con el tema del navegador. Reemplaza los menús blancos de Windows en
//! las carpetas y el desborde de la barra de marcadores, el clic derecho sobre un marcador y el
//! selector de contexto.
//!
//! Cada nivel es una ventana `WS_POPUP` (dueña la ventana principal) dibujada con Direct2D:
//! fondo y borde del tema, ícono del sitio (o un globo), carpetas con submenú, avatar de color
//! con inicial para los contextos, títulos largos cortados con puntos suspensivos y
//! desplazamiento con la rueda cuando la lista no cabe en la pantalla.
//!
//! [`track`] abre el menú y espera la elección con su propio bucle de mensajes, como
//! `TrackPopupMenuEx`: la captura del ratón queda en el primer nivel para que un clic fuera
//! (incluso sobre la página web) lo cierre, y las teclas se atienden dentro del bucle. Los
//! demás mensajes se despachan normalmente. No toma la activación de la ventana principal.
//!
//! El único temporizador es el de abrir un submenú al dejar el puntero sobre una carpeta; vive
//! solo mientras el menú está abierto (tabla "Despertadores" de `docs/rendimiento.md`).

/// Punto de Direct2D. El tipo viene de `windows_numerics` (no reexportado), así que se obtiene
/// de un valor por defecto sin nombrarlo.
macro_rules! point {
    ($x:expr, $y:expr) => {{
        let mut p = ::windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE::default().point;
        p.X = $x;
        p.Y = $y;
        p
    }};
}

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{
            D2DERR_RECREATE_TARGET, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT,
            POINT, RECT, WPARAM,
        },
        Graphics::{
            Direct2D::{
                Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_COLOR_F},
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
                D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
                D2D1_LINE_JOIN_ROUND, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
                D2D1_STROKE_STYLE_PROPERTIES, D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory,
                ID2D1HwndRenderTarget, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
                DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
                IDWriteTextFormat,
            },
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
            Gdi::{
                BeginPaint, ClientToScreen, EndPaint, GetMonitorInfoW, InvalidateRect,
                MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PAINTSTRUCT,
            },
            Imaging::IWICImagingFactory,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                GetCapture, GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus,
                VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_F10, VK_HOME, VK_LEFT, VK_MENU, VK_NEXT,
                VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                GetForegroundWindow, GetMessageW, IDC_ARROW, IsWindow, KillTimer, LoadCursorW,
                MA_NOACTIVATE, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SWP_NOACTIVATE,
                SWP_NOZORDER, SWP_SHOWWINDOW, SetTimer, SetWindowPos, TranslateMessage,
                WM_CANCELMODE, WM_CAPTURECHANGED, WM_CHAR, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP,
                WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEACTIVATE,
                WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_NCMOUSEMOVE,
                WM_NCXBUTTONDBLCLK, WM_NULL, WM_PAINT, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
                WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WM_XBUTTONDOWN, WNDCLASSW,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
    core::{Error, PCWSTR, Result, w},
};

use crate::{
    Theme,
    avatar::{self, AvatarArt},
    icons::{Icon, IconSet},
    paint::{context_ink, create_wic_factory, load_tab_icon},
};

const CLASS: PCWSTR = w!("TecnoNavMenu");

/// Margen entre el borde del menú y las filas, en DIP.
const PAD: f32 = 4.0;
/// Alto de una fila con texto, en DIP.
const ROW_HEIGHT: f32 = 32.0;
/// Alto de un separador, en DIP.
const SEPARATOR_HEIGHT: f32 = 8.0;
/// Alto de un título de sección, en DIP.
const HEADER_HEIGHT: f32 = 26.0;
/// Lado del ícono de una fila, en DIP.
const ICON_SIZE: f32 = 16.0;
/// Distancia del borde de la fila al ícono, en DIP.
const ICON_INSET: f32 = 10.0;
/// Inicio del texto cuando el nivel lleva íconos, desde el borde de la fila.
const TEXT_WITH_ICON: f32 = ICON_INSET + ICON_SIZE + 10.0;
/// Inicio del texto cuando el nivel no lleva íconos.
const TEXT_PLAIN: f32 = 12.0;
/// Diámetro de la muestra de color de una fila.
const SWATCH: f32 = 12.0;
/// Espacio a la derecha para la flecha de submenú o la marca de elegido.
const TRAIL: f32 = 30.0;
/// Espacio mínimo entre el texto de una fila y su atajo.
const HINT_GAP: f32 = 24.0;
/// Ancho mínimo y máximo de un nivel, en DIP.
const MIN_WIDTH: f32 = 200.0;
const MAX_WIDTH: f32 = 360.0;
/// Radio del resaltado de una fila.
const ROW_RADIUS: f32 = 4.0;
/// Separación entre lo que abre el menú y el menú, en DIP.
const GAP: f32 = 2.0;
/// Margen que el menú deja libre en el borde de la pantalla, en DIP.
const SCREEN_MARGIN: f32 = 8.0;
/// Filas que avanza un paso de la rueda.
const WHEEL_ROWS: f32 = 3.0;
/// Espera antes de abrir (o cerrar) un submenú al dejar el puntero sobre una fila.
const SUBMENU_DELAY_MS: u32 = 250;
const SUBMENU_TIMER: usize = 1;
/// Ancho de la barra de desplazamiento.
const SCROLLBAR: f32 = 3.0;
/// Texto de una carpeta sin nada dentro.
const EMPTY_FOLDER: &str = "Carpeta vacía";

/// Ícono a la izquierda de una fila.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuIcon {
    None,
    /// Bytes de la imagen del ícono del sitio.
    Favicon(Rc<[u8]>),
    /// Enlace sin ícono de sitio: un globo de línea.
    Globe,
    Folder,
    /// Contexto: círculo de su color con su dibujo propio.
    Avatar {
        color: u32,
        art: Rc<AvatarArt>,
    },
    Plus,
    /// Muestra de un color `0xRRGGBB`.
    Swatch(u32),
    /// Ícono de línea de [`crate::icons`], del color del texto de la fila.
    Symbol(Icon),
}

/// Una fila del menú.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    /// Orden elegible. `command` es lo que devuelve [`track`] (mayor que cero).
    Item {
        label: String,
        icon: MenuIcon,
        command: usize,
        enabled: bool,
        checked: bool,
        /// Atajo de teclado que se muestra a la derecha (vacío: sin atajo).
        hint: String,
    },
    /// Fila que abre otro nivel. Con `command` mayor que cero, el clic derecho o central sobre
    /// la fila la elige (una carpeta de marcadores); el izquierdo abre el nivel.
    Submenu {
        label: String,
        icon: MenuIcon,
        command: usize,
        children: Vec<MenuEntry>,
    },
    /// Título de sección: texto secundario, no se elige.
    Header(String),
    Separator,
}

impl MenuEntry {
    pub fn item(label: impl Into<String>, command: usize) -> Self {
        MenuEntry::Item {
            label: label.into(),
            icon: MenuIcon::None,
            command,
            enabled: true,
            checked: false,
            hint: String::new(),
        }
    }

    /// La misma fila con el atajo `text` a la derecha. En otras filas no cambia nada.
    pub fn with_hint(mut self, text: impl Into<String>) -> Self {
        if let MenuEntry::Item { hint, .. } = &mut self {
            *hint = text.into();
        }
        self
    }

    /// Atajo mostrado a la derecha de la fila; vacío si no tiene.
    fn hint(&self) -> &str {
        match self {
            MenuEntry::Item { hint, .. } => hint,
            _ => "",
        }
    }

    /// Ancho del contenido de la fila: el texto y, si lleva atajo, el hueco y el atajo.
    fn content_width(&self, measure_text: impl Fn(&str) -> f32) -> f32 {
        let hint = self.hint();
        let extra = if hint.is_empty() {
            0.0
        } else {
            HINT_GAP + measure_text(hint)
        };
        measure_text(self.label()) + extra
    }

    /// La misma fila con `icon`. En un título o separador no cambia nada.
    pub fn with_icon(mut self, new: MenuIcon) -> Self {
        match &mut self {
            MenuEntry::Item { icon, .. } | MenuEntry::Submenu { icon, .. } => *icon = new,
            MenuEntry::Header(_) | MenuEntry::Separator => {}
        }
        self
    }

    pub fn with_enabled(mut self, on: bool) -> Self {
        if let MenuEntry::Item { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }

    pub fn with_checked(mut self, on: bool) -> Self {
        if let MenuEntry::Item { checked, .. } = &mut self {
            *checked = on;
        }
        self
    }

    fn height(&self) -> f32 {
        match self {
            MenuEntry::Separator => SEPARATOR_HEIGHT,
            MenuEntry::Header(_) => HEADER_HEIGHT,
            _ => ROW_HEIGHT,
        }
    }

    fn label(&self) -> &str {
        match self {
            MenuEntry::Item { label, .. }
            | MenuEntry::Submenu { label, .. }
            | MenuEntry::Header(label) => label,
            MenuEntry::Separator => "",
        }
    }

    fn icon(&self) -> &MenuIcon {
        match self {
            MenuEntry::Item { icon, .. } | MenuEntry::Submenu { icon, .. } => icon,
            _ => &MenuIcon::None,
        }
    }

    /// Se puede resaltar y elegir: una orden activa o un submenú.
    fn selectable(&self) -> bool {
        matches!(
            self,
            MenuEntry::Item { enabled: true, .. } | MenuEntry::Submenu { .. }
        )
    }
}

/// Botón con que se eligió una fila.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// Lo elegido en un menú: la orden, con qué botón y si Ctrl estaba apretada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub command: usize,
    pub button: Button,
    pub ctrl: bool,
}

/// Dónde se abre el primer nivel respecto al rectángulo que lo abre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// Borde izquierdo del menú con el izquierdo del ancla.
    Left,
    /// Borde derecho del menú con el derecho del ancla.
    Right,
}

// ---- Geometría pura -------------------------------------------------------------------------

/// Borde superior de cada fila dentro del contenido (sin el margen) y alto total.
fn row_tops(entries: &[MenuEntry]) -> (Vec<f32>, f32) {
    let mut tops = Vec::with_capacity(entries.len());
    let mut y = 0.0;
    for entry in entries {
        tops.push(y);
        y += entry.height();
    }
    (tops, y)
}

/// Fila bajo `y` (dentro del contenido, ya sumado el desplazamiento).
fn row_at(tops: &[f32], entries: &[MenuEntry], y: f32) -> Option<usize> {
    if y < 0.0 {
        return None;
    }
    let i = tops.partition_point(|&top| top <= y).checked_sub(1)?;
    (y < tops[i] + entries[i].height()).then_some(i)
}

/// Siguiente fila elegible desde `from` hacia abajo (`down`) o arriba, dando la vuelta.
fn step(entries: &[MenuEntry], from: Option<usize>, down: bool) -> Option<usize> {
    let n = entries.len();
    if n == 0 {
        return None;
    }
    let mut i = match (from, down) {
        (None, true) => n - 1,
        (None, false) => 0,
        (Some(i), _) => i.min(n - 1),
    };
    for _ in 0..n {
        i = if down { (i + 1) % n } else { (i + n - 1) % n };
        if entries[i].selectable() {
            return Some(i);
        }
    }
    None
}

/// Primera fila elegible (`first`) o última.
fn edge(entries: &[MenuEntry], first: bool) -> Option<usize> {
    if first {
        entries.iter().position(MenuEntry::selectable)
    } else {
        entries.iter().rposition(MenuEntry::selectable)
    }
}

/// Siguiente fila elegible, después de `from`, cuyo texto empieza con `c` (sin distinguir
/// mayúsculas).
fn find_letter(entries: &[MenuEntry], from: Option<usize>, c: char) -> Option<usize> {
    let n = entries.len();
    let start = from.map_or(0, |i| i + 1);
    let lower: String = c.to_lowercase().collect();
    (0..n).map(|k| (start + k) % n).find(|&i| {
        entries[i].selectable()
            && entries[i]
                .label()
                .trim_start()
                .to_lowercase()
                .starts_with(&lower)
    })
}

/// Ancho de un nivel con textos de `label_max` DIP.
fn level_width(label_max: f32, has_icons: bool) -> f32 {
    let text = if has_icons {
        TEXT_WITH_ICON
    } else {
        TEXT_PLAIN
    };
    (2.0 * PAD + text + label_max + TRAIL).clamp(MIN_WIDTH, MAX_WIDTH)
}

/// Desplazamiento acotado a lo posible.
fn clamp_scroll(scroll: f32, content: f32, view: f32) -> f32 {
    scroll.clamp(0.0, (content - view).max(0.0))
}

/// Desplazamiento mínimo para que la fila `[top, top + height)` se vea entera.
fn reveal(scroll: f32, top: f32, height: f32, view: f32) -> f32 {
    if top < scroll {
        top
    } else if top + height > scroll + view {
        top + height - view
    } else {
        scroll
    }
}

/// Posición de una ventana de `size` dentro de `work` (todo en píxeles de pantalla). Se
/// prefiere `(x, y)`; si no cabe abajo se usa `y_up` (abrirse hacia arriba) y, si tampoco,
/// se pega al borde. Lo mismo a lo ancho con `x_alt`.
fn place(
    (x, y): (i32, i32),
    (x_alt, y_up): (i32, i32),
    (w, h): (i32, i32),
    work: RECT,
) -> (i32, i32) {
    let fit_x = |v: i32| v >= work.left && v + w <= work.right;
    let fit_y = |v: i32| v >= work.top && v + h <= work.bottom;
    let px = if fit_x(x) {
        x
    } else if fit_x(x_alt) {
        x_alt
    } else {
        x.min(work.right - w).max(work.left)
    };
    let py = if fit_y(y) {
        y
    } else if fit_y(y_up) {
        y_up
    } else {
        y.min(work.bottom - h).max(work.top)
    };
    (px, py)
}

// ---- Estado del menú abierto ----------------------------------------------------------------

struct Level {
    hwnd: HWND,
    entries: Vec<MenuEntry>,
    tops: Vec<f32>,
    content: f32,
    /// Alto visible de las filas (sin los márgenes), en DIP.
    view: f32,
    width: f32,
    has_icons: bool,
    scroll: f32,
    hot: Option<usize>,
    /// Fila cuyo submenú es el nivel siguiente.
    open_child: Option<usize>,
    /// Posición en pantalla, en píxeles.
    rect: RECT,
    renderer: Option<LevelRenderer>,
}

struct Session {
    owner: HWND,
    scale: f32,
    theme: Theme,
    dwrite: IDWriteFactory,
    measure: IDWriteTextFormat,
    levels: Vec<Level>,
    result: Option<Pick>,
    done: bool,
    /// Nivel que espera el temporizador de submenú.
    pending: Option<usize>,
    /// Zonas de la ventana dueña (en pantalla) que, al pasar el puntero, cierran el menú para
    /// abrir otro: las demás carpetas de la barra de marcadores.
    zones: Vec<RECT>,
    /// Zona a la que pasó el puntero.
    switched: Option<usize>,
    /// Las filas con orden se pueden sacar del menú arrastrándolas (menús de la barra).
    drag_out: bool,
    /// Fila apretada con el botón izquierdo: su orden y dónde se apretó (pantalla).
    press: Option<(usize, POINT)>,
    /// Orden de la fila que se sacó arrastrando.
    dragged: Option<usize>,
    /// Antes de esta hora nada se elige: el menú salió porque una página lo pidió.
    settles: Option<Instant>,
}

/// Distancia (en DIP) que el puntero recorre con el botón apretado antes de que sea un arrastre.
const DRAG_THRESHOLD: f32 = 5.0;

/// Qué hace el menú de abajo después del menú que se abrió encima con el clic derecho.
pub enum Nested {
    /// Sigue abierto como estaba.
    Keep,
    /// Sigue abierto con estas filas (se borró o se movió algo).
    Reload(Vec<MenuEntry>),
    /// Se cierra.
    Close,
}

/// Atiende el clic derecho sobre una fila con el menú todavía a la vista.
type OnRight<'a> = &'a mut dyn FnMut(Pick) -> Nested;

thread_local! {
    /// Menús abiertos; el último es el que recibe el ratón y el teclado. Hay más de uno solo
    /// mientras [`OnRight`] muestra su menú encima del que lo llamó.
    static SESSIONS: RefCell<Vec<Session>> = const { RefCell::new(Vec::new()) };
    /// El próximo menú puede abrirse encima del que está abierto.
    static NEST: Cell<bool> = const { Cell::new(false) };
    /// Plazo de gracia del próximo menú.
    static GRACE: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// En el próximo menú no se puede elegir nada hasta que pase `grace`: para los que salen porque una
/// página lo pidió, en medio de un clic o un Enter que iban para otra cosa.
pub fn settle_next(grace: Duration) {
    GRACE.set(Some(grace));
}

fn rgb(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

fn text_format(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    centered: bool,
) -> Result<IDWriteTextFormat> {
    // SAFETY: crea un formato de texto; las cadenas son constantes.
    unsafe {
        let format = dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("es-ES"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        if centered {
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        } else {
            let ellipsis = dwrite.CreateEllipsisTrimmingSign(&format)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            format.SetTrimming(&trimming, &ellipsis)?;
        }
        Ok(format)
    }
}

fn measure(dwrite: &IDWriteFactory, format: &IDWriteTextFormat, text: &str) -> f32 {
    let wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: fábrica y formato válidos; `wide` vive durante la llamada.
    let Ok(layout) = (unsafe { dwrite.CreateTextLayout(&wide, format, 10_000.0, ROW_HEIGHT) })
    else {
        return text.chars().count() as f32 * 7.0;
    };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    // SAFETY: `metrics` es un destino válido durante la llamada.
    match unsafe { layout.GetMetrics(&mut metrics) } {
        Ok(()) => metrics.widthIncludingTrailingWhitespace,
        Err(_) => text.chars().count() as f32 * 7.0,
    }
}

/// Zona de trabajo (sin la barra de tareas) del monitor de `pt`, en píxeles.
fn work_area(pt: POINT) -> RECT {
    // SAFETY: consulta sin punteros; siempre devuelve un monitor con NEAREST.
    let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` es válido y lleva su tamaño.
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        }
    }
}

fn register_class() -> Option<HINSTANCE> {
    // SAFETY: con `None` devuelve el módulo del ejecutable actual.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    // SAFETY: carga un cursor del sistema; `IDC_ARROW` es un identificador válido.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.ok()?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(menu_proc),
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
    Some(instance)
}

/// Crea la ventana de un nivel, oculta.
fn create_level_window(owner: HWND) -> Option<HWND> {
    let instance = register_class()?;
    // SAFETY: la clase está registrada y la dueña es la ventana principal. Sin `WS_VISIBLE`.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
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
    let corner = DWMWCP_ROUND;
    // SAFETY: `corner` vive durante la llamada y su tamaño es el que se pasa.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast(),
            size_of_val(&corner) as u32,
        )
    };
    Some(hwnd)
}

impl Session {
    /// Arma un nivel con `entries`; la ventana todavía no tiene lugar.
    fn build_level(&self, mut entries: Vec<MenuEntry>) -> Option<Level> {
        if entries.is_empty() {
            entries.push(MenuEntry::item(EMPTY_FOLDER, 0).with_enabled(false));
        }
        let hwnd = create_level_window(self.owner)?;
        let has_icons = entries.iter().any(|e| *e.icon() != MenuIcon::None);
        let label_max = entries
            .iter()
            .filter(|e| !matches!(e, MenuEntry::Separator))
            .map(|e| e.content_width(|t| measure(&self.dwrite, &self.measure, t)))
            .fold(0.0_f32, f32::max);
        let (tops, content) = row_tops(&entries);
        Some(Level {
            hwnd,
            entries,
            tops,
            content,
            view: content,
            width: level_width(label_max, has_icons),
            has_icons,
            scroll: 0.0,
            hot: None,
            open_child: None,
            rect: RECT::default(),
            renderer: None,
        })
    }

    /// Fija el alto visible según la pantalla y pone el nivel en `(x, y)` preferido.
    fn show_level(&self, level: &mut Level, preferred: (i32, i32), alternative: (i32, i32)) {
        let s = self.scale;
        let work = work_area(POINT {
            x: preferred.0,
            y: preferred.1,
        });
        let max_view =
            ((work.bottom - work.top) as f32 / s - 2.0 * SCREEN_MARGIN - 2.0 * PAD).max(ROW_HEIGHT);
        level.view = level.content.min(max_view);
        let w = (level.width * s).round() as i32;
        let h = ((level.view + 2.0 * PAD) * s).round() as i32;
        let (x, y) = place(preferred, alternative, (w, h), work);
        level.rect = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        // SAFETY: ventana propia; se muestra sin activarla.
        let _ = unsafe {
            SetWindowPos(
                level.hwnd,
                None,
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
            )
        };
        invalidate(level.hwnd);
    }

    /// Nivel más hondo que contiene el punto de pantalla `pt`.
    fn level_at(&self, pt: POINT) -> Option<usize> {
        self.levels.iter().rposition(|l| {
            pt.x >= l.rect.left && pt.x < l.rect.right && pt.y >= l.rect.top && pt.y < l.rect.bottom
        })
    }

    /// Fila del nivel `li` bajo el punto de pantalla `pt`.
    fn row_under(&self, li: usize, pt: POINT) -> Option<usize> {
        let level = &self.levels[li];
        let y = (pt.y - level.rect.top) as f32 / self.scale - PAD;
        if y < 0.0 || y >= level.view {
            return None;
        }
        row_at(&level.tops, &level.entries, y + level.scroll)
    }

    /// Cierra los niveles más hondos que `li`.
    fn close_below(&mut self, li: usize) {
        while self.levels.len() > li + 1 {
            if let Some(level) = self.levels.pop() {
                destroy(level.hwnd);
            }
        }
        if let Some(level) = self.levels.get_mut(li) {
            level.open_child = None;
            invalidate(level.hwnd);
        }
    }

    /// Abre el submenú de la fila `row` del nivel `li` (cierra antes los más hondos). Con
    /// `focus_first`, resalta su primera fila (al abrirlo con el teclado).
    fn open_submenu(&mut self, li: usize, row: usize, focus_first: bool) {
        let children = match self.levels[li].entries.get(row) {
            Some(MenuEntry::Submenu { children, .. }) => children.clone(),
            _ => return,
        };
        if self.levels[li].open_child == Some(row) && self.levels.len() > li + 1 {
            if focus_first {
                let child = &mut self.levels[li + 1];
                child.hot = edge(&child.entries, true);
                invalidate(child.hwnd);
            }
            return;
        }
        self.close_below(li);
        let Some(mut child) = self.build_level(children) else {
            return;
        };
        let s = self.scale;
        let parent = &self.levels[li];
        let row_top =
            parent.rect.top + ((PAD + parent.tops[row] - parent.scroll - PAD) * s).round() as i32;
        let w = (child.width * s).round() as i32;
        let overlap = (GAP * s).round() as i32;
        let preferred = (parent.rect.right - overlap, row_top);
        let alternative = (parent.rect.left - w + overlap, row_top);
        self.show_level(&mut child, preferred, alternative);
        if focus_first {
            child.hot = edge(&child.entries, true);
        }
        self.levels[li].open_child = Some(row);
        invalidate(self.levels[li].hwnd);
        self.levels.push(child);
    }

    /// Cambia las filas del menú abierto sin cerrarlo: cada submenú abierto se busca por su
    /// nombre y sigue abierto; el que ya no está se cierra.
    fn reload(&mut self, entries: Vec<MenuEntry>) {
        self.stop_submenu_timer();
        let path: Vec<(String, usize)> = self
            .levels
            .iter()
            .filter_map(|l| {
                let row = l.open_child?;
                match l.entries.get(row)? {
                    MenuEntry::Submenu { label, .. } => Some((label.clone(), row)),
                    _ => None,
                }
            })
            .collect();
        let mut next = Some(entries);
        let mut li = 0;
        while let Some(entries) = next.take() {
            self.refill(li, entries);
            let child = path
                .get(li)
                .filter(|_| li + 1 < self.levels.len())
                .and_then(|(label, row)| same_submenu(&self.levels[li].entries, label, *row));
            match child {
                Some(row) => {
                    if let MenuEntry::Submenu { children, .. } = &self.levels[li].entries[row] {
                        next = Some(children.clone());
                    }
                    let level = &mut self.levels[li];
                    level.open_child = Some(row);
                    level.hot = Some(row);
                }
                None => self.close_below(li),
            }
            li += 1;
        }
    }

    /// Pone `entries` en el nivel `li`, en su mismo lugar y conservando el desplazamiento.
    fn refill(&mut self, li: usize, mut entries: Vec<MenuEntry>) {
        if entries.is_empty() {
            entries.push(MenuEntry::item(EMPTY_FOLDER, 0).with_enabled(false));
        }
        let (tops, content) = row_tops(&entries);
        let has_icons = entries.iter().any(|e| *e.icon() != MenuIcon::None);
        let label_max = entries
            .iter()
            .filter(|e| !matches!(e, MenuEntry::Separator))
            .map(|e| e.content_width(|t| measure(&self.dwrite, &self.measure, t)))
            .fold(0.0_f32, f32::max);
        // El lado que ya tenía el nivel no cambia aunque cambie su ancho.
        let mut level = self.levels.remove(li);
        level.width = level_width(label_max, has_icons).max(level.width);
        level.entries = entries;
        level.tops = tops;
        level.content = content;
        level.has_icons = has_icons;
        level.hot = None;
        level.open_child = None;
        level.renderer = None;
        let corner = (level.rect.left, level.rect.top);
        self.show_level(&mut level, corner, corner);
        level.scroll = clamp_scroll(level.scroll, level.content, level.view);
        self.levels.insert(li, level);
    }

    fn set_hot(&mut self, li: usize, hot: Option<usize>) {
        let level = &mut self.levels[li];
        if level.hot != hot {
            level.hot = hot;
            invalidate(level.hwnd);
        }
    }

    /// Asegura que la fila resaltada del nivel `li` se vea.
    fn reveal_hot(&mut self, li: usize) {
        let level = &mut self.levels[li];
        if let Some(i) = level.hot {
            let scroll = reveal(
                level.scroll,
                level.tops[i],
                level.entries[i].height(),
                level.view,
            );
            if scroll != level.scroll {
                level.scroll = clamp_scroll(scroll, level.content, level.view);
                invalidate(level.hwnd);
            }
        }
    }

    fn start_submenu_timer(&mut self, li: usize) {
        self.pending = Some(li);
        // SAFETY: ventana propia; el temporizador se mata al dispararse o al cerrar el menú.
        unsafe {
            SetTimer(
                Some(self.levels[0].hwnd),
                SUBMENU_TIMER,
                SUBMENU_DELAY_MS,
                None,
            )
        };
    }

    fn stop_submenu_timer(&mut self) {
        if self.pending.take().is_some() {
            // SAFETY: ventana propia.
            let _ = unsafe { KillTimer(Some(self.levels[0].hwnd), SUBMENU_TIMER) };
        }
    }

    /// El temporizador de submenú venció: abre el submenú de la fila resaltada o, si ya no es
    /// una carpeta, cierra el que estaba abierto.
    fn on_submenu_timer(&mut self) {
        let Some(li) = self.pending else {
            self.stop_submenu_timer();
            return;
        };
        self.stop_submenu_timer();
        let Some(level) = self.levels.get(li) else {
            return;
        };
        match level.hot {
            Some(row) if matches!(level.entries[row], MenuEntry::Submenu { .. }) => {
                self.open_submenu(li, row, false);
            }
            Some(_) => self.close_below(li),
            None => {}
        }
    }

    fn on_mouse_move(&mut self, pt: POINT) {
        // Fila apretada y puntero que se aleja: se saca del menú arrastrándola.
        if let Some((command, start)) = self.press {
            let limit = (DRAG_THRESHOLD * self.scale).round() as i32;
            if (pt.x - start.x).abs() > limit || (pt.y - start.y).abs() > limit {
                self.press = None;
                self.dragged = Some(command);
                self.done = true;
                return;
            }
        }
        if self.level_at(pt).is_none()
            && let Some(k) = self
                .zones
                .iter()
                .position(|z| pt.x >= z.left && pt.x < z.right && pt.y >= z.top && pt.y < z.bottom)
        {
            self.switched = Some(k);
            self.done = true;
            return;
        }
        let Some(li) = self.level_at(pt) else {
            // Fuera de todo: el nivel más hondo pierde el resaltado (los de arriba lo
            // conservan en la fila de su submenú abierto).
            let last = self.levels.len() - 1;
            if self.levels[last].open_child.is_none() {
                self.set_hot(last, None);
            }
            return;
        };
        let row = self
            .row_under(li, pt)
            .filter(|&r| self.levels[li].entries[r].selectable());
        // Volver a un nivel de arriba sobre la fila de su submenú abierto no cambia nada.
        if row.is_some() && row == self.levels[li].open_child {
            self.stop_submenu_timer();
            self.set_hot(li, row);
            if li + 1 < self.levels.len() {
                // El submenú sigue abierto sin fila resaltada propia.
                let below = li + 1;
                if self.levels[below].open_child.is_none() {
                    self.set_hot(below, None);
                }
            }
            return;
        }
        if self.levels[li].hot == row {
            return;
        }
        self.set_hot(li, row);
        // Las filas de los niveles de abajo ya no se resaltan: el puntero está arriba.
        let deeper_open = self.levels[li].open_child.is_some();
        let is_submenu =
            row.is_some_and(|r| matches!(self.levels[li].entries[r], MenuEntry::Submenu { .. }));
        if is_submenu || deeper_open {
            self.start_submenu_timer(li);
        } else {
            self.stop_submenu_timer();
        }
    }

    /// Botón soltado (izquierdo o derecho) en `pt`.
    fn on_button_up(&mut self, pt: POINT, button: Button) {
        self.press = None;
        let Some(li) = self.level_at(pt) else {
            return;
        };
        let Some(row) = self.row_under(li, pt) else {
            return;
        };
        self.activate_with(li, row, button);
    }

    /// Botón presionado: fuera de todo cierra el menú (el clic no llega a lo de abajo).
    fn on_button_down(&mut self, pt: POINT) {
        let Some(li) = self.level_at(pt) else {
            self.done = true;
            return;
        };
        self.press = None;
        if !self.drag_out {
            return;
        }
        let command = self
            .row_under(li, pt)
            .and_then(|r| match &self.levels[li].entries[r] {
                MenuEntry::Item {
                    enabled: true,
                    command,
                    ..
                }
                | MenuEntry::Submenu { command, .. } => Some(*command).filter(|&c| c > 0),
                _ => None,
            });
        self.press = command.map(|c| (c, pt));
    }

    fn activate(&mut self, li: usize, row: usize) {
        self.activate_with(li, row, Button::Left);
    }

    fn activate_with(&mut self, li: usize, row: usize, button: Button) {
        if self.settles.is_some_and(|at| Instant::now() < at) {
            return;
        }
        // SAFETY: consulta sin punteros.
        let ctrl = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0;
        match &self.levels[li].entries[row] {
            MenuEntry::Item {
                enabled: true,
                command,
                ..
            } => {
                if *command > 0 {
                    self.result = Some(Pick {
                        command: *command,
                        button,
                        ctrl,
                    });
                }
                self.done = true;
            }
            MenuEntry::Submenu { command, .. } if *command > 0 && button != Button::Left => {
                self.result = Some(Pick {
                    command: *command,
                    button,
                    ctrl,
                });
                self.done = true;
            }
            MenuEntry::Submenu { .. } => {
                self.stop_submenu_timer();
                self.open_submenu(li, row, false);
            }
            _ => {}
        }
    }

    fn on_wheel(&mut self, pt: POINT, delta: i16) {
        let li = self.level_at(pt).unwrap_or(self.levels.len() - 1);
        let level = &mut self.levels[li];
        let scroll = level.scroll - f32::from(delta) / 120.0 * WHEEL_ROWS * ROW_HEIGHT;
        let scroll = clamp_scroll(scroll, level.content, level.view);
        if scroll != level.scroll {
            level.scroll = scroll;
            invalidate(level.hwnd);
            if li + 1 < self.levels.len() {
                self.close_below(li);
            }
        }
    }

    fn on_key(&mut self, vk: u16) {
        let li = self.levels.len() - 1;
        let page = (self.levels[li].view / ROW_HEIGHT).floor().max(1.0) as usize;
        let entries_len = self.levels[li].entries.len();
        match vk {
            v if v == VK_DOWN.0 || v == VK_UP.0 => {
                let hot = step(
                    &self.levels[li].entries,
                    self.levels[li].hot,
                    v == VK_DOWN.0,
                );
                self.stop_submenu_timer();
                self.set_hot(li, hot);
                self.reveal_hot(li);
            }
            v if v == VK_HOME.0 || v == VK_END.0 => {
                let hot = edge(&self.levels[li].entries, v == VK_HOME.0);
                self.set_hot(li, hot);
                self.reveal_hot(li);
            }
            v if v == VK_NEXT.0 || v == VK_PRIOR.0 => {
                let from = self.levels[li].hot.unwrap_or(0);
                let target = if v == VK_NEXT.0 {
                    (from + page).min(entries_len.saturating_sub(1))
                } else {
                    from.saturating_sub(page)
                };
                let entries = &self.levels[li].entries;
                let hot = (target..entries_len)
                    .chain((0..target).rev())
                    .find(|&i| entries[i].selectable());
                self.set_hot(li, hot);
                self.reveal_hot(li);
            }
            v if v == VK_RIGHT.0 => {
                if let Some(row) = self.levels[li].hot
                    && matches!(self.levels[li].entries[row], MenuEntry::Submenu { .. })
                {
                    self.open_submenu(li, row, true);
                }
            }
            v if v == VK_LEFT.0 => {
                if li > 0 {
                    self.close_below(li - 1);
                }
            }
            v if v == VK_ESCAPE.0 => {
                if li > 0 {
                    self.close_below(li - 1);
                } else {
                    self.done = true;
                }
            }
            v if v == VK_RETURN.0 || v == VK_SPACE.0 => {
                if let Some(row) = self.levels[li].hot {
                    if matches!(self.levels[li].entries[row], MenuEntry::Submenu { .. }) {
                        self.open_submenu(li, row, true);
                    } else {
                        self.activate(li, row);
                    }
                }
            }
            v if v == VK_TAB.0 || v == VK_MENU.0 || v == VK_F10.0 => self.done = true,
            _ => {}
        }
    }

    fn on_char(&mut self, c: char) {
        if c.is_control() || c == ' ' {
            return;
        }
        let li = self.levels.len() - 1;
        let hot = find_letter(&self.levels[li].entries, self.levels[li].hot, c);
        if hot.is_some() {
            self.set_hot(li, hot);
            self.reveal_hot(li);
        }
    }

    fn paint(&mut self, hwnd: HWND) {
        let (scale, theme) = (self.scale, self.theme);
        let Some(level) = self.levels.iter_mut().find(|l| l.hwnd == hwnd) else {
            return;
        };
        if level.renderer.is_none() {
            match LevelRenderer::new(hwnd, level, scale) {
                Ok(r) => level.renderer = Some(r),
                Err(err) => {
                    log::error!("no se pudo crear el dibujo del menú: {err}");
                    return;
                }
            }
        }
        let Some(renderer) = level.renderer.as_mut() else {
            return;
        };
        let view = LevelView {
            entries: &level.entries,
            tops: &level.tops,
            content: level.content,
            view: level.view,
            scroll: level.scroll,
            hot: level.hot,
            open_child: level.open_child,
            has_icons: level.has_icons,
        };
        if let Err(err) = renderer.draw(&view, theme, scale) {
            if err.code() == D2DERR_RECREATE_TARGET {
                level.renderer = None;
                invalidate(hwnd);
            } else {
                log::error!("fallo al dibujar el menú: {err}");
            }
        }
    }
}

/// Fila de `entries` que es el submenú `label`; si hay varios con ese nombre, el más cercano a
/// la posición `row` que tenía.
fn same_submenu(entries: &[MenuEntry], label: &str, row: usize) -> Option<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, MenuEntry::Submenu { label: l, .. } if l == label))
        .map(|(i, _)| i)
        .min_by_key(|i| i.abs_diff(row))
}

fn invalidate(hwnd: HWND) {
    // SAFETY: ventana propia.
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

fn destroy(hwnd: HWND) {
    // SAFETY: ventana propia del menú; se destruye en el mismo hilo que la creó.
    let _ = unsafe { DestroyWindow(hwnd) };
}

extern "system" fn menu_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // El menú nunca toma la activación.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: `ps` es válido y se empareja con `EndPaint`.
            let _ = unsafe { BeginPaint(hwnd, &mut ps) };
            SESSIONS.with(|cell| {
                if let Ok(mut open) = cell.try_borrow_mut()
                    && let Some(session) = open
                        .iter_mut()
                        .find(|s| s.levels.iter().any(|l| l.hwnd == hwnd))
                {
                    session.paint(hwnd);
                }
            });
            // SAFETY: empareja el `BeginPaint` anterior.
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        // Otra ventana tomó la captura (otra aplicación, Alt+Tab): el menú se cierra.
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            // Solo cuenta para el menú de encima: al abrir otro sobre este (o al cerrarlo) la
            // captura pasa de uno a otro y ninguno se cierra por eso.
            let lost = SESSIONS.with(|cell| {
                cell.try_borrow().is_ok_and(|open| {
                    open.last().is_some_and(|s| {
                        s.levels.iter().any(|l| l.hwnd == hwnd)
                            && !s.levels.iter().any(|l| l.hwnd.0 as isize == lparam.0)
                    })
                })
            });
            if msg == WM_CANCELMODE || lost {
                with_session(|s| s.done = true);
                // Despierta el bucle del menú, que está esperando en `GetMessageW`.
                // SAFETY: ventana propia.
                let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
            }
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Abre el menú `entries` junto a `anchor` (rectángulo en píxeles de pantalla) y espera la
/// elección: la orden elegida, con qué botón y si Ctrl estaba apretada; `None` si se cerró sin
/// elegir. `dpi` es el de la ventana `owner`.
pub fn track_pick(
    owner: HWND,
    entries: Vec<MenuEntry>,
    anchor: RECT,
    align: Align,
    dpi: u32,
    theme: Theme,
) -> Option<Pick> {
    match track_zones(
        owner,
        entries,
        anchor,
        align,
        dpi,
        theme,
        Vec::new(),
        false,
        None,
    ) {
        Tracked::Picked(pick) => Some(pick),
        Tracked::Switch(_) | Tracked::Drag(_) | Tracked::Closed => None,
    }
}

/// Cómo terminó un menú con zonas de paso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tracked {
    Picked(Pick),
    /// El puntero pasó a la zona `k`: quien llama abre lo que corresponde a ella.
    Switch(usize),
    /// Se sacó del menú arrastrándola la fila con esta orden; el botón izquierdo sigue
    /// apretado y quien llama sigue el arrastre.
    Drag(usize),
    Closed,
}

/// Igual que [`track_pick`], y si el puntero pasa por una de `zones` (rectángulos de pantalla
/// fuera del menú) el menú se cierra con [`Tracked::Switch`]: así se pasa de una carpeta de la
/// barra a otra sin hacer clic, como en los demás navegadores. Con `drag_out`, apretar una fila
/// con orden y mover el puntero cierra el menú con [`Tracked::Drag`]. Con `on_right`, el clic
/// derecho sobre una fila no cierra el menú: se llama a `on_right`, que puede abrir otro encima,
/// y lo que devuelve dice si este sigue abierto, cambia de filas o se cierra.
#[allow(clippy::too_many_arguments)]
pub fn track_zones(
    owner: HWND,
    entries: Vec<MenuEntry>,
    anchor: RECT,
    align: Align,
    dpi: u32,
    theme: Theme,
    zones: Vec<RECT>,
    drag_out: bool,
    on_right: Option<OnRight<'_>>,
) -> Tracked {
    let grace = GRACE.take();
    if entries.is_empty() {
        return Tracked::Closed;
    }
    // Un menú dentro de otro solo se abre desde `on_right`.
    let nested = NEST.take();
    if SESSIONS.with(|cell| {
        cell.try_borrow()
            .map_or(true, |open| !open.is_empty() && !nested)
    }) {
        return Tracked::Closed;
    }
    let scale = dpi as f32 / 96.0;
    // SAFETY: crea la fábrica de texto compartida del proceso.
    let Ok(dwrite) = (unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) })
    else {
        return Tracked::Closed;
    };
    let Ok(measure) = text_format(&dwrite, 13.0, DWRITE_FONT_WEIGHT_NORMAL, false) else {
        return Tracked::Closed;
    };
    let mut session = Session {
        owner,
        scale,
        theme,
        dwrite,
        measure,
        levels: Vec::new(),
        result: None,
        done: false,
        pending: None,
        zones,
        switched: None,
        drag_out,
        press: None,
        dragged: None,
        settles: grace.map(|grace| Instant::now() + grace),
    };
    let Some(mut root) = session.build_level(entries) else {
        return Tracked::Closed;
    };
    let w = (root.width * scale).round() as i32;
    let gap = (GAP * scale).round() as i32;
    let x = match align {
        Align::Left => anchor.left,
        Align::Right => anchor.right - w,
    };
    let x_alt = match align {
        Align::Left => anchor.right - w,
        Align::Right => anchor.left,
    };
    let h = ((root.content + 2.0 * PAD) * scale).round() as i32;
    session.show_level(
        &mut root,
        (x, anchor.bottom + gap),
        (x_alt, anchor.top - gap - h),
    );
    let root_hwnd = root.hwnd;
    session.levels.push(root);
    SESSIONS.with(|cell| cell.borrow_mut().push(session));

    // Las teclas llegan a la ventana con el foco: se lleva a la principal mientras dura el menú.
    // SAFETY: consultas y cambios de foco y captura sobre ventanas propias.
    let previous_focus = unsafe { GetFocus() };
    // SAFETY: ventanas propias del mismo hilo; la captura se suelta al cerrar el menú.
    unsafe {
        let _ = SetFocus(Some(owner));
        SetCapture(root_hwnd);
    }
    run_loop(root_hwnd, on_right);

    let session = SESSIONS.with(|cell| cell.borrow_mut().pop());
    let result = match session.as_ref() {
        Some(Session {
            result: Some(pick), ..
        }) => Tracked::Picked(*pick),
        Some(Session {
            dragged: Some(c), ..
        }) => Tracked::Drag(*c),
        Some(Session {
            switched: Some(k), ..
        }) => Tracked::Switch(*k),
        _ => Tracked::Closed,
    };
    if let Some(session) = session {
        // SAFETY: ventana propia.
        let _ = unsafe { KillTimer(Some(root_hwnd), SUBMENU_TIMER) };
        for level in session.levels.iter().rev() {
            destroy(level.hwnd);
        }
    }
    // SAFETY: consulta sin punteros; la captura solo se suelta si sigue siendo del menú.
    if unsafe { GetCapture() } == root_hwnd {
        // SAFETY: libera la captura propia.
        let _ = unsafe { ReleaseCapture() };
    }
    // SAFETY: devuelve el foco a donde estaba, si esa ventana sigue existiendo.
    unsafe {
        if !previous_focus.is_invalid() && IsWindow(Some(previous_focus)).as_bool() {
            let _ = SetFocus(Some(previous_focus));
        }
    }
    result
}

/// Mensajes del ratón del área de cliente (`WM_MOUSEFIRST..=WM_MOUSELAST`).
fn is_mouse(msg: u32) -> bool {
    (WM_MOUSEMOVE..=WM_MOUSEHWHEEL).contains(&msg)
}

/// Mensajes del ratón del borde de una ventana.
fn is_nc_mouse(msg: u32) -> bool {
    (WM_NCMOUSEMOVE..=WM_NCXBUTTONDBLCLK).contains(&msg)
}

/// Menú que recibe el ratón y el teclado: el último abierto.
fn with_session(f: impl FnOnce(&mut Session)) {
    SESSIONS.with(|cell| {
        if let Ok(mut open) = cell.try_borrow_mut()
            && let Some(session) = open.last_mut()
        {
            f(session);
        }
    });
}

fn is_done() -> bool {
    SESSIONS.with(|cell| {
        cell.try_borrow()
            .is_ok_and(|open| open.last().is_none_or(|s| s.done))
    })
}

/// Cierra también los menús de abajo: todos, o solo los que no tienen el punto `pt` dentro.
fn close_outer(pt: Option<POINT>) {
    SESSIONS.with(|cell| {
        if let Ok(mut open) = cell.try_borrow_mut() {
            let top = open.len().saturating_sub(1);
            for session in &mut open[..top] {
                if pt.is_none_or(|pt| session.level_at(pt).is_none()) {
                    session.done = true;
                }
            }
        }
    });
}

/// Si el menú terminó por un clic derecho sobre una fila, lo deja abierto y devuelve la fila.
fn take_right_pick() -> Option<Pick> {
    let mut pick = None;
    with_session(|s| {
        if s.result.is_some_and(|p| p.button == Button::Right) {
            pick = s.result.take();
            s.done = false;
            s.press = None;
            s.stop_submenu_timer();
        }
    });
    pick
}

/// Espera hasta que el menú termine. Con `on_right`, el clic derecho no lo termina.
fn run_loop(root: HWND, mut on_right: Option<OnRight<'_>>) {
    // SAFETY: consulta sin punteros.
    let foreground = unsafe { GetForegroundWindow() };
    loop {
        pump(root, foreground);
        let Some(on_right) = on_right.as_mut() else {
            return;
        };
        let Some(pick) = take_right_pick() else {
            return;
        };
        NEST.set(true);
        let after = on_right(pick);
        NEST.set(false);
        match after {
            Nested::Keep => {}
            Nested::Reload(entries) => with_session(|s| s.reload(entries)),
            Nested::Close => with_session(|s| s.done = true),
        }
        if !is_done() {
            // SAFETY: ventana propia del mismo hilo; la captura se suelta al cerrar el menú.
            unsafe { SetCapture(root) };
        }
    }
}

/// Punto del ratón de `msg` en pantalla, tomado del mensaje mismo (no de `msg.pt`, que es dónde
/// estaba el puntero al encolarlo: con un mensaje enviado por otro programa no coincide).
fn mouse_point(msg: &MSG) -> POINT {
    let x = (msg.lParam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((msg.lParam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    let mut pt = POINT { x, y };
    // La rueda ya trae coordenadas de pantalla; el resto, de cliente de la ventana destino.
    if msg.message != WM_MOUSEWHEEL && msg.message != WM_MOUSEHWHEEL {
        // SAFETY: `pt` es un destino válido; la ventana puede no ser nuestra y falla sin efecto.
        let _ = unsafe { ClientToScreen(msg.hwnd, &mut pt) };
    }
    pt
}

/// Bucle de mensajes del menú abierto: ratón y teclado van al menú; lo demás se despacha.
fn pump(root: HWND, foreground_at_start: HWND) {
    let mut msg = MSG::default();
    while !is_done() {
        // SAFETY: `msg` es un destino válido.
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 == 0 || got.0 == -1 {
            if msg.message == WM_QUIT {
                // Se devuelve el aviso de salida al bucle principal.
                // SAFETY: llamada sin punteros.
                unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            }
            with_session(|s| s.done = true);
            break;
        }
        let m = msg.message;
        if is_mouse(m) {
            let pt = mouse_point(&msg);
            let mut outside = false;
            with_session(|s| match m {
                WM_MOUSEMOVE => s.on_mouse_move(pt),
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
                    s.on_button_down(pt);
                    outside = s.done;
                }
                WM_LBUTTONUP => s.on_button_up(pt, Button::Left),
                WM_RBUTTONUP => s.on_button_up(pt, Button::Right),
                WM_MBUTTONUP => s.on_button_up(pt, Button::Middle),
                WM_MOUSEWHEEL => s.on_wheel(pt, ((msg.wParam.0 >> 16) & 0xFFFF) as u16 as i16),
                _ => {}
            });
            if outside {
                close_outer(Some(pt));
            }
            continue;
        }
        if is_nc_mouse(m) {
            if m == WM_NCLBUTTONDOWN {
                with_session(|s| s.done = true);
                close_outer(None);
            }
            continue;
        }
        match m {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = msg.wParam.0 as u16;
                with_session(|s| s.on_key(vk));
                continue;
            }
            WM_CHAR => {
                if let Some(c) = char::from_u32(msg.wParam.0 as u32) {
                    with_session(|s| s.on_char(c));
                }
                continue;
            }
            WM_KEYUP | WM_SYSKEYUP | WM_SYSCHAR => continue,
            WM_TIMER if msg.hwnd == root && msg.wParam.0 == SUBMENU_TIMER => {
                with_session(Session::on_submenu_timer);
                continue;
            }
            _ => {}
        }
        // SAFETY: `msg` viene de `GetMessageW`.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Otra ventana pasó al frente (otra aplicación, Alt+Tab): se cierra.
        // SAFETY: consulta sin punteros.
        let foreground = unsafe { GetForegroundWindow() };
        if foreground != foreground_at_start {
            with_session(|s| s.done = true);
            close_outer(None);
        }
    }
}

// ---- Dibujo ---------------------------------------------------------------------------------

struct LevelView<'a> {
    entries: &'a [MenuEntry],
    tops: &'a [f32],
    content: f32,
    view: f32,
    scroll: f32,
    hot: Option<usize>,
    open_child: Option<usize>,
    has_icons: bool,
}

struct LevelRenderer {
    target: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    stroke: ID2D1StrokeStyle,
    label: IDWriteTextFormat,
    header: IDWriteTextFormat,
    /// Atajo de una fila, pegado al borde derecho del texto.
    hint: IDWriteTextFormat,
    wic: Option<IWICImagingFactory>,
    /// Ícono de sitio decodificado de cada fila que ya se dibujó (`None`: no se pudo).
    icons: HashMap<usize, Option<ID2D1Bitmap>>,
    /// Para armar [`Self::symbols`] la primera vez que una fila lleva un ícono de línea.
    factory: ID2D1Factory,
    /// Íconos de línea; solo se arman si el menú los usa (el principal sí, el de un enlace no).
    symbols: Option<IconSet>,
}

impl LevelRenderer {
    fn new(hwnd: HWND, level: &Level, scale: f32) -> Result<Self> {
        // Por procesador, como el panel de descargas: medido en el escritorio aparte, cada
        // emergente dibujado por la tarjeta gráfica dejaba de 17 a 21 MB privados en tecnonav.exe
        // que no volvían al cerrarlo (su propio dispositivo de Direct3D). Por procesador deja 0,2 MB
        // y un cuadro de este tamaño cuesta alrededor de 1 ms.
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: (level.rect.right - level.rect.left).max(1) as u32,
                height: (level.rect.bottom - level.rect.top).max(1) as u32,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        // SAFETY: crea objetos COM de dibujo; todo lo pasado vive durante cada llamada.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target: ID2D1HwndRenderTarget =
                factory.CreateHwndRenderTarget(&props, &hwnd_props)?;
            Self::with_target(&factory, target.into(), scale)
        }
    }

    /// Dibujo sobre `target` (una ventana, o un mapa de bits en las pruebas).
    fn with_target(factory: &ID2D1Factory, target: ID2D1RenderTarget, scale: f32) -> Result<Self> {
        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        // SAFETY: crea objetos COM de dibujo; todo lo pasado vive durante cada llamada.
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            target.SetDpi(96.0 * scale, 96.0 * scale);
            let brush = target.CreateSolidColorBrush(&rgb(0, 1.0), None)?;
            let stroke = factory.CreateStrokeStyle(&stroke_props, None)?;
            Ok(Self {
                target,
                brush,
                stroke,
                label: text_format(&dwrite, 13.0, DWRITE_FONT_WEIGHT_NORMAL, false)?,
                header: text_format(&dwrite, 12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?,
                hint: {
                    let format = text_format(&dwrite, 12.0, DWRITE_FONT_WEIGHT_NORMAL, false)?;
                    format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
                    format
                },
                wic: create_wic_factory().ok(),
                icons: HashMap::new(),
                factory: factory.clone(),
                symbols: None,
            })
        }
    }

    fn set(&self, hex: u32, a: f32) {
        // SAFETY: pincel válido.
        unsafe { self.brush.SetColor(&rgb(hex, a)) };
    }

    fn line(&self, (x1, y1): (f32, f32), (x2, y2): (f32, f32), width: f32) {
        // SAFETY: destino, pincel y trazo válidos entre BeginDraw y EndDraw.
        unsafe {
            self.target.DrawLine(
                point!(x1, y1),
                point!(x2, y2),
                &self.brush,
                width,
                &self.stroke,
            );
        }
    }

    fn text(&self, text: &str, format: &IDWriteTextFormat, r: D2D_RECT_F) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: destino, formato y pincel válidos; `wide` y `r` viven durante la llamada.
        unsafe {
            self.target.DrawText(
                &wide,
                format,
                &r,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32, fill: bool, width: f32) {
        let mut e = D2D1_ELLIPSE::default();
        e.point.X = cx;
        e.point.Y = cy;
        e.radiusX = rx;
        e.radiusY = ry;
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            if fill {
                self.target.FillEllipse(&e, &self.brush);
            } else {
                self.target.DrawEllipse(&e, &self.brush, width, None);
            }
        }
    }

    fn rounded(&self, r: D2D_RECT_F, radius: f32) {
        let rr = D2D1_ROUNDED_RECT {
            rect: r,
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe { self.target.FillRoundedRectangle(&rr, &self.brush) };
    }

    /// Ícono de la fila `index` con su esquina en `(x, y)` y lado [`ICON_SIZE`]. `enabled` solo
    /// cambia los íconos de línea, que van del color del texto de la fila.
    fn draw_icon(
        &mut self,
        index: usize,
        icon: &MenuIcon,
        (x, y): (f32, f32),
        theme: Theme,
        enabled: bool,
    ) {
        let pal = theme.palette();
        let s = ICON_SIZE;
        let (cx, cy) = (x + s / 2.0, y + s / 2.0);
        match icon {
            MenuIcon::None => {}
            MenuIcon::Favicon(bytes) => {
                if !self.icons.contains_key(&index) {
                    // SAFETY: consulta sin punteros sobre un destino válido.
                    let dpi = unsafe {
                        let (mut dx, mut _dy) = (0.0, 0.0);
                        self.target.GetDpi(&mut dx, &mut _dy);
                        dx
                    };
                    let px = (s * dpi / 96.0).round().max(1.0) as u32;
                    let bitmap = self
                        .wic
                        .as_ref()
                        .and_then(|wic| load_tab_icon(wic, &self.target, bytes, px).ok());
                    self.icons.insert(index, bitmap);
                }
                match self.icons.get(&index) {
                    Some(Some(bitmap)) => {
                        // SAFETY: llamadas sin punteros sobre un bitmap y un destino válidos.
                        let (size, dpi) = unsafe {
                            let (mut dx, mut dy) = (0.0, 0.0);
                            self.target.GetDpi(&mut dx, &mut dy);
                            (bitmap.GetPixelSize(), dx)
                        };
                        // Píxeles del bitmap a DIP del destino.
                        let (w, h) = (
                            size.width as f32 * 96.0 / dpi,
                            size.height as f32 * 96.0 / dpi,
                        );
                        let dest = D2D_RECT_F {
                            left: cx - w / 2.0,
                            top: cy - h / 2.0,
                            right: cx + w / 2.0,
                            bottom: cy + h / 2.0,
                        };
                        // SAFETY: destino y bitmap válidos; `dest` vive durante la llamada.
                        unsafe {
                            self.target.DrawBitmap(
                                bitmap,
                                Some(&dest),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                        }
                    }
                    _ => self.draw_icon(index, &MenuIcon::Globe, (x, y), theme, enabled),
                }
            }
            MenuIcon::Globe => {
                self.set(pal.muted, 1.0);
                let r = s / 2.0 - 1.5;
                self.ellipse(cx, cy, r, r, false, 1.3);
                self.ellipse(cx, cy, r * 0.45, r, false, 1.3);
                self.line((cx - r, cy), (cx + r, cy), 1.3);
            }
            MenuIcon::Folder => {
                self.set(pal.muted, 1.0);
                let tab = D2D_RECT_F {
                    left: x + 1.0,
                    top: y + 2.5,
                    right: x + 8.0,
                    bottom: y + 7.0,
                };
                let body = D2D_RECT_F {
                    left: x + 1.0,
                    top: y + 4.5,
                    right: x + s - 1.0,
                    bottom: y + s - 2.0,
                };
                self.rounded(tab, 1.5);
                self.rounded(body, 2.0);
            }
            MenuIcon::Avatar { color, art } => {
                let r = s / 2.0 + 2.0;
                let base = context_ink(*color, theme);
                if let Err(err) = avatar::draw(&self.target, cx, cy, r, base, pal.line, art) {
                    log::warn!("menú: no se pudo dibujar un avatar: {err}");
                }
            }
            MenuIcon::Plus => {
                self.set(pal.muted, 1.0);
                self.line((cx - 5.5, cy), (cx + 5.5, cy), 1.5);
                self.line((cx, cy - 5.5), (cx, cy + 5.5), 1.5);
            }
            MenuIcon::Swatch(color) => {
                self.set(*color, 1.0);
                self.ellipse(cx, cy, SWATCH / 2.0, SWATCH / 2.0, true, 0.0);
            }
            MenuIcon::Symbol(symbol) => {
                if self.symbols.is_none() {
                    match IconSet::new(&self.factory) {
                        Ok(set) => self.symbols = Some(set),
                        Err(err) => {
                            log::warn!("menú: no se pudieron armar los íconos: {err}");
                            return;
                        }
                    }
                }
                if enabled {
                    self.set(pal.text, 1.0);
                } else {
                    self.set(pal.muted, 0.7);
                }
                if let Some(set) = &self.symbols {
                    set.draw_in_box(&self.target, &self.brush, *symbol, (cx, cy), s);
                }
            }
        }
    }

    fn draw(&mut self, v: &LevelView<'_>, theme: Theme, scale: f32) -> Result<()> {
        let pal = theme.palette();
        // SAFETY: llamada sin punteros sobre un destino válido.
        let size = unsafe { self.target.GetSize() };
        let width = size.width;
        // SAFETY: destino válido; BeginDraw y EndDraw se emparejan en esta función.
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&rgb(pal.field, 1.0)));
        }
        let clip = D2D_RECT_F {
            left: 0.0,
            top: PAD,
            right: width,
            bottom: PAD + v.view,
        };
        // SAFETY: se empareja con PopAxisAlignedClip más abajo.
        unsafe {
            self.target
                .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let snap = |val: f32| (val * scale).round() / scale;
        let text_left = if v.has_icons {
            TEXT_WITH_ICON
        } else {
            TEXT_PLAIN
        };
        for (i, entry) in v.entries.iter().enumerate() {
            let top = PAD + v.tops[i] - v.scroll;
            let height = entry.height();
            if top + height < 0.0 || top > PAD + v.view {
                continue;
            }
            let row = D2D_RECT_F {
                left: PAD,
                top,
                right: width - PAD,
                bottom: top + height,
            };
            match entry {
                MenuEntry::Separator => {
                    let y = snap(top + height / 2.0) - 0.5;
                    self.set(pal.line, 1.0);
                    // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
                    unsafe {
                        self.target.DrawLine(
                            point!(PAD + 8.0, y),
                            point!(width - PAD - 8.0, y),
                            &self.brush,
                            1.0,
                            None,
                        );
                    }
                }
                MenuEntry::Header(label) => {
                    self.set(pal.muted, 1.0);
                    let r = D2D_RECT_F {
                        left: row.left + TEXT_PLAIN,
                        top: row.top + 2.0,
                        right: row.right - TEXT_PLAIN,
                        bottom: row.bottom,
                    };
                    let format = self.header.clone();
                    self.text(label, &format, r);
                }
                MenuEntry::Item { .. } | MenuEntry::Submenu { .. } => {
                    let enabled = entry.selectable();
                    if enabled && (v.hot == Some(i) || v.open_child == Some(i)) {
                        self.set(pal.hover, 1.0);
                        self.rounded(row, ROW_RADIUS);
                    }
                    let icon_pos = (
                        snap(row.left + ICON_INSET),
                        snap(top + (height - ICON_SIZE) / 2.0),
                    );
                    self.draw_icon(i, entry.icon(), icon_pos, theme, enabled);
                    let label_rect = D2D_RECT_F {
                        left: row.left + text_left,
                        top: row.top,
                        right: row.right - TRAIL + 6.0,
                        bottom: row.bottom,
                    };
                    if enabled {
                        self.set(pal.text, 1.0);
                    } else {
                        self.set(pal.muted, 0.7);
                    }
                    let format = self.label.clone();
                    self.text(entry.label(), &format, label_rect);
                    if !entry.hint().is_empty() {
                        self.set(pal.muted, if enabled { 1.0 } else { 0.7 });
                        let format = self.hint.clone();
                        self.text(entry.hint(), &format, label_rect);
                    }
                    let cx = row.right - TRAIL / 2.0;
                    let cy = top + height / 2.0;
                    match entry {
                        MenuEntry::Submenu { .. } => {
                            self.set(pal.muted, 1.0);
                            self.line((cx - 2.0, cy - 4.0), (cx + 2.0, cy), 1.5);
                            self.line((cx + 2.0, cy), (cx - 2.0, cy + 4.0), 1.5);
                        }
                        MenuEntry::Item { checked: true, .. } => {
                            self.set(pal.accent, 1.0);
                            self.line((cx - 5.0, cy), (cx - 1.5, cy + 3.5), 1.8);
                            self.line((cx - 1.5, cy + 3.5), (cx + 5.0, cy - 3.5), 1.8);
                        }
                        _ => {}
                    }
                }
            }
        }
        // SAFETY: empareja el PushAxisAlignedClip de arriba.
        unsafe { self.target.PopAxisAlignedClip() };
        // Barra de desplazamiento fina cuando la lista no cabe.
        if v.content > v.view + 0.5 {
            let track = v.view - 4.0;
            let thumb = (track * v.view / v.content).max(24.0).min(track);
            let max_scroll = v.content - v.view;
            let y = PAD + 2.0 + (track - thumb) * (v.scroll / max_scroll);
            self.set(pal.line, 1.0);
            self.rounded(
                D2D_RECT_F {
                    left: width - PAD - SCROLLBAR + 2.0,
                    top: y,
                    right: width - PAD + 2.0,
                    bottom: y + thumb,
                },
                SCROLLBAR / 2.0,
            );
        }
        // Borde de una línea, como el de la lista de sugerencias.
        self.set(pal.divider, 1.0);
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.target.DrawRectangle(
                &D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: width - 0.5,
                    bottom: size.height - 0.5,
                },
                &self.brush,
                1.0,
                None,
            );
        }
        // SAFETY: empareja el BeginDraw de arriba.
        unsafe { self.target.EndDraw(None, None) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<MenuEntry> {
        vec![
            MenuEntry::Header("Abrir en".into()),
            MenuEntry::item("Uno", 1),
            MenuEntry::Separator,
            MenuEntry::item("Dos", 2).with_enabled(false),
            MenuEntry::Submenu {
                label: "Carpeta".into(),
                icon: MenuIcon::Folder,
                command: 0,
                children: vec![],
            },
            MenuEntry::item("Diez", 3),
        ]
    }

    #[test]
    fn rows_stack_by_their_heights() {
        let (tops, total) = row_tops(&sample());
        assert_eq!(
            tops,
            [
                0.0,
                HEADER_HEIGHT,
                HEADER_HEIGHT + ROW_HEIGHT,
                HEADER_HEIGHT + ROW_HEIGHT + SEPARATOR_HEIGHT,
                HEADER_HEIGHT + 2.0 * ROW_HEIGHT + SEPARATOR_HEIGHT,
                HEADER_HEIGHT + 3.0 * ROW_HEIGHT + SEPARATOR_HEIGHT,
            ]
        );
        assert_eq!(total, HEADER_HEIGHT + 4.0 * ROW_HEIGHT + SEPARATOR_HEIGHT);
    }

    #[test]
    fn hit_test_finds_the_row() {
        let entries = sample();
        let (tops, total) = row_tops(&entries);
        assert_eq!(row_at(&tops, &entries, -1.0), None);
        assert_eq!(row_at(&tops, &entries, 1.0), Some(0));
        assert_eq!(row_at(&tops, &entries, HEADER_HEIGHT + 1.0), Some(1));
        assert_eq!(row_at(&tops, &entries, total - 1.0), Some(5));
        assert_eq!(row_at(&tops, &entries, total + 1.0), None);
    }

    #[test]
    fn arrows_skip_headers_separators_and_disabled_rows() {
        let entries = sample();
        assert_eq!(step(&entries, None, true), Some(1));
        assert_eq!(step(&entries, Some(1), true), Some(4));
        assert_eq!(step(&entries, Some(4), true), Some(5));
        // Da la vuelta.
        assert_eq!(step(&entries, Some(5), true), Some(1));
        assert_eq!(step(&entries, None, false), Some(5));
        assert_eq!(step(&entries, Some(1), false), Some(5));
        assert_eq!(edge(&entries, true), Some(1));
        assert_eq!(edge(&entries, false), Some(5));
        assert_eq!(step(&[MenuEntry::Separator], None, true), None);
        assert_eq!(step(&[], None, true), None);
    }

    #[test]
    fn letters_jump_to_the_next_match() {
        let entries = sample();
        assert_eq!(find_letter(&entries, None, 'd'), Some(5));
        assert_eq!(find_letter(&entries, None, 'C'), Some(4));
        assert_eq!(find_letter(&entries, Some(4), 'c'), Some(4));
        assert_eq!(find_letter(&entries, None, 'z'), None);
    }

    #[test]
    fn width_stays_between_the_limits() {
        assert_eq!(level_width(0.0, false), MIN_WIDTH);
        assert_eq!(level_width(5_000.0, true), MAX_WIDTH);
        let mid = level_width(150.0, true);
        assert_eq!(mid, 2.0 * PAD + TEXT_WITH_ICON + 150.0 + TRAIL);
    }

    #[test]
    fn scroll_reveals_rows() {
        assert_eq!(clamp_scroll(-5.0, 300.0, 100.0), 0.0);
        assert_eq!(clamp_scroll(500.0, 300.0, 100.0), 200.0);
        assert_eq!(clamp_scroll(50.0, 80.0, 100.0), 0.0);
        assert_eq!(reveal(0.0, 150.0, 30.0, 100.0), 80.0);
        assert_eq!(reveal(100.0, 60.0, 30.0, 100.0), 60.0);
        assert_eq!(reveal(50.0, 60.0, 30.0, 100.0), 50.0);
    }

    #[test]
    fn placement_flips_and_clamps() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 800,
        };
        // Cabe donde se pidió.
        assert_eq!(place((10, 20), (0, 0), (200, 300), work), (10, 20));
        // No cabe abajo: se abre hacia arriba.
        assert_eq!(place((10, 600), (10, 250), (200, 300), work), (10, 250));
        // No cabe a la derecha: va a la alternativa.
        assert_eq!(place((900, 20), (700, 0), (200, 300), work), (700, 20));
        // Nada cabe: se pega al borde.
        assert_eq!(place((900, 700), (950, 750), (200, 300), work), (800, 500));
    }

    #[test]
    fn builders_only_touch_their_kind() {
        let item = MenuEntry::item("A", 7)
            .with_icon(MenuIcon::Plus)
            .with_checked(true)
            .with_enabled(false);
        assert_eq!(
            item,
            MenuEntry::Item {
                label: "A".into(),
                icon: MenuIcon::Plus,
                command: 7,
                enabled: false,
                checked: true,
                hint: String::new(),
            }
        );
        assert_eq!(
            MenuEntry::Separator.with_icon(MenuIcon::Globe),
            MenuEntry::Separator
        );
    }

    // ---- Captura a mano --------------------------------------------------------------------------

    use windows::Win32::{
        Graphics::{
            Direct2D::{
                Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT},
                D2D1_RENDER_TARGET_TYPE_DEFAULT,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::{GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, WICBitmapLockRead},
        },
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
    };

    /// Dibuja un nivel con `entries` sobre un mapa de bits (fondo gris de la página detrás) y lo
    /// guarda como BMP de 32 bits. `hot` y `open_child` como en el menú abierto.
    fn render_to_bmp(
        entries: Vec<MenuEntry>,
        hot: Option<usize>,
        open_child: Option<usize>,
        theme: Theme,
        path: &str,
    ) {
        let scale = 1.5;
        let has_icons = entries.iter().any(|e| *e.icon() != MenuIcon::None);
        // SAFETY: objetos COM de la prueba; todo vive durante cada llamada.
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
            let format = text_format(&dwrite, 13.0, DWRITE_FONT_WEIGHT_NORMAL, false).unwrap();
            let label_max = entries
                .iter()
                .map(|e| e.content_width(|t| measure(&dwrite, &format, t)))
                .fold(0.0_f32, f32::max);
            let width = level_width(label_max, has_icons);
            let (tops, content) = row_tops(&entries);
            let (w, h) = (
                (width * scale).round() as u32,
                ((content + 2.0 * PAD) * scale).round() as u32,
            );
            let wic = create_wic_factory().unwrap();
            let bitmap = wic
                .CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
                .unwrap();
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            };
            let target = factory
                .CreateWicBitmapRenderTarget(&bitmap, &props)
                .unwrap();
            let mut renderer = LevelRenderer::with_target(&factory, target, scale).unwrap();
            let view = LevelView {
                entries: &entries,
                tops: &tops,
                content,
                view: content,
                scroll: 0.0,
                hot,
                open_child,
                has_icons,
            };
            renderer.draw(&view, theme, scale).unwrap();
            drop(renderer);
            let lock = bitmap
                .Lock(std::ptr::null(), WICBitmapLockRead.0 as u32)
                .unwrap();
            let mut size = 0u32;
            let mut data: *mut u8 = std::ptr::null_mut();
            lock.GetDataPointer(&mut size, &mut data).unwrap();
            let stride = lock.GetStride().unwrap() as usize;
            let mut file = Vec::new();
            let len = (w * h * 4) as usize;
            file.extend_from_slice(b"BM");
            file.extend_from_slice(&((54 + len) as u32).to_le_bytes());
            file.extend_from_slice(&0u32.to_le_bytes());
            file.extend_from_slice(&54u32.to_le_bytes());
            file.extend_from_slice(&40u32.to_le_bytes());
            file.extend_from_slice(&(w as i32).to_le_bytes());
            file.extend_from_slice(&(-(h as i32)).to_le_bytes());
            file.extend_from_slice(&1u16.to_le_bytes());
            file.extend_from_slice(&32u16.to_le_bytes());
            file.extend_from_slice(&[0u8; 24]);
            let pixels = std::slice::from_raw_parts(data, size as usize);
            for row in 0..h as usize {
                file.extend_from_slice(&pixels[row * stride..row * stride + w as usize * 4]);
            }
            std::fs::write(path, file).unwrap();
        }
    }

    /// Ícono de sitio de prueba: el de la aplicación a 32 px.
    fn favicon() -> MenuIcon {
        MenuIcon::Favicon(Rc::from(
            &include_bytes!("../../../assets/icono/windows/tecnonav-32.png")[..],
        ))
    }

    fn bookmarks_demo() -> Vec<MenuEntry> {
        let link =
            |label: &str, n: usize, icon: MenuIcon| MenuEntry::item(label, n).with_icon(icon);
        vec![
            MenuEntry::Submenu {
                label: "LABORATORIOS".into(),
                icon: MenuIcon::Folder,
                command: 0,
                children: vec![
                    link("Resultados de laboratorio", 20, favicon()),
                    link("Agenda de toma de muestras", 21, MenuIcon::Globe),
                    MenuEntry::Submenu {
                        label: "Proveedores".into(),
                        icon: MenuIcon::Folder,
                        command: 0,
                        children: vec![],
                    },
                ],
            },
            MenuEntry::Submenu {
                label: "CAMARAS".into(),
                icon: MenuIcon::Folder,
                command: 0,
                children: vec![],
            },
            link("Ticket de soporte", 1, favicon()),
            link("Portal de proveedores", 2, MenuIcon::Globe),
            link(
                "Copia de CONSOLIDADO 1 DE DICIEMBRE HASTA 26 DE DICIEMBRE 2023.xlsx - Hojas de cálculo de Google",
                3,
                favicon(),
            ),
            link("Mesa de ayuda web - Mis tickets", 4, MenuIcon::Globe),
            link("Consulta de afiliados", 5, favicon()),
            link("Inventario central", 6, MenuIcon::Globe),
        ]
    }

    fn contexts_demo() -> Vec<MenuEntry> {
        vec![
            MenuEntry::Header("Abrir una pestaña nueva en".into()),
            MenuEntry::item("Principal", 1)
                .with_icon(MenuIcon::Avatar {
                    color: 0x59C7CF,
                    art: AvatarArt::for_seed(avatar::avatar_seed("demo/0x59C7CF")),
                })
                .with_checked(true),
            MenuEntry::item("Perfil 2", 2).with_icon(MenuIcon::Avatar {
                color: 0x16365F,
                art: AvatarArt::for_seed(avatar::avatar_seed("demo/0x16365F")),
            }),
            MenuEntry::item("Compras", 3).with_icon(MenuIcon::Avatar {
                color: 0xAB2A26,
                art: AvatarArt::for_seed(avatar::avatar_seed("demo/0xAB2A26")),
            }),
            MenuEntry::Separator,
            MenuEntry::item("Nuevo perfil", 9).with_icon(MenuIcon::Plus),
        ]
    }

    /// Dibuja los menús de muestra sobre mapas de bits y los guarda como BMP en la carpeta de
    /// `TECNONAV_CAPTURAS`. No abre ventanas. A mano:
    /// `cargo test -p tn-shell menu::tests::captura -- --ignored`.
    #[test]
    #[ignore = "escribe imágenes; se corre a mano para revisar el dibujo"]
    fn captura_del_dibujo() {
        let Ok(dir) = std::env::var("TECNONAV_CAPTURAS") else {
            return;
        };
        // SAFETY: inicializa COM en este hilo para WIC.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let folder = match &bookmarks_demo()[0] {
            MenuEntry::Submenu { children, .. } => children.clone(),
            _ => unreachable!(),
        };
        for (name, theme) in [("oscuro", Theme::Dark), ("claro", Theme::Light)] {
            render_to_bmp(
                bookmarks_demo(),
                Some(0),
                Some(0),
                theme,
                &format!("{dir}\\menu-marcadores-{name}.bmp"),
            );
            render_to_bmp(
                folder.clone(),
                Some(1),
                None,
                theme,
                &format!("{dir}\\menu-carpeta-{name}.bmp"),
            );
            render_to_bmp(
                contexts_demo(),
                Some(2),
                None,
                theme,
                &format!("{dir}\\menu-contextos-{name}.bmp"),
            );
            // Menú principal con todas sus filas; «Reabrir» deshabilitada y el puntero en
            // «Descargas».
            render_to_bmp(
                crate::main_menu::entries(&crate::main_menu::MainMenuState {
                    can_reopen: false,
                    new_window: true,
                    zoom_percent: Some(100),
                    passwords: true,
                    night_pages: true,
                    night_site: Some(true),
                }),
                Some(5),
                None,
                theme,
                &format!("{dir}\\menu-principal-{name}.bmp"),
            );
        }
    }
}

//! Ventana principal Win32: estado, procedimiento de ventana, ratón, teclado y pantalla completa.

use std::{
    cell::{Cell, RefCell},
    collections::{HashSet, VecDeque},
    ffi::c_void,
    mem::size_of,
    rc::Rc,
    sync::{
        Mutex,
        atomic::{AtomicIsize, Ordering},
    },
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{
            COLORREF, D2DERR_RECREATE_TARGET, ERROR_CLASS_ALREADY_EXISTS, ERROR_SUCCESS, HINSTANCE,
            HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
        },
        Graphics::{
            Dwm::{
                DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmFlush, DwmSetWindowAttribute,
            },
            Gdi::{
                BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COMPLEXREGION, ClientToScreen,
                CreateFontW, CreateRectRgn, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH,
                DeleteObject, EndPaint, FF_DONTCARE, FW_NORMAL, GetMonitorInfoW, GetRegionData,
                GetUpdateRgn, HBRUSH, HDC, HFONT, HGDIOBJ, InvalidateRect,
                MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint,
                MonitorFromWindow, OPAQUE, OUT_DEFAULT_PRECIS, PAINTSTRUCT, RGNDATA, RGNDATAHEADER,
                SIMPLEREGION, ScreenToClient, SetBkColor, SetBkMode, SetTextColor, UpdateWindow,
            },
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            LibraryLoader::GetModuleHandleW,
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        },
        UI::{
            Controls::{EM_SETLIMITTEXT, EM_SETSEL, WM_MOUSEHOVER, WM_MOUSELEAVE},
            HiDpi::{
                AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
            },
            Input::KeyboardAndMouse::{
                EnableWindow, GetCapture, GetKeyState, ReleaseCapture, SetCapture, SetFocus,
                TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL, VK_DOWN,
                VK_ESCAPE, VK_LEFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
                VK_SPACE, VK_TAB, VK_UP,
            },
            WindowsAndMessaging::{
                BeginDeferWindowPos, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW,
                DeferWindowPos, DestroyWindow, DispatchMessageW, EN_CHANGE, EN_KILLFOCUS,
                EN_SETFOCUS, ES_AUTOHSCROLL, ES_LEFT, ES_PASSWORD, EndDeferWindowPos, GA_ROOT,
                GA_ROOTOWNER, GWL_EXSTYLE, GWL_STYLE, GWLP_USERDATA, GetAncestor, GetClassNameW,
                GetClientRect, GetCursorPos, GetForegroundWindow, GetMessageW, GetParent,
                GetWindowLongPtrW, GetWindowPlacement, GetWindowTextLengthW, GetWindowTextW, HMENU,
                HTCAPTION, HTCLIENT, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTRIGHT, HTTOP,
                HTTOPLEFT, HTTOPRIGHT, HWND_TOP, IDC_ARROW, IsIconic, IsWindow, IsWindowVisible,
                IsZoomed, KillTimer, LoadCursorW, MA_NOACTIVATE, MB_ICONINFORMATION, MB_OK,
                MINMAXINFO, MSG, MessageBoxW, NCCALCSIZE_PARAMS, PBT_APMSUSPEND, PostMessageW,
                PostQuitMessage, RegisterClassW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE,
                SIZE_MINIMIZED, SM_CXDRAG, SM_CXPADDEDBORDER, SM_CYDRAG, SM_CYFRAME,
                SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWDEFAULT,
                SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageW,
                SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPlacement, SetWindowPos,
                SetWindowTextW, ShowWindow, SystemParametersInfoW, TranslateMessage, WA_INACTIVE,
                WINDOW_EX_STYLE, WINDOW_STYLE, WINDOWPLACEMENT, WM_ACTIVATE, WM_APP,
                WM_CAPTURECHANGED, WM_COMMAND, WM_COPYDATA, WM_CTLCOLOREDIT, WM_DESTROY,
                WM_DPICHANGED, WM_ENDSESSION, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN,
                WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL,
                WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
                WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_PAINT,
                WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETFONT, WM_SETTINGCHANGE, WM_SIZE,
                WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_CHILD,
                WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
                WTS_CONSOLE_DISCONNECT, WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK,
                WTS_SESSION_LOGOFF,
            },
        },
    },
    core::{BOOL, Error, HSTRING, PCWSTR, Result, w},
};

use crate::{
    BookmarkBarItem, ConnectionMark, ContextChoice, ContextMenuItem, FieldPanel, GroupColorInfo,
    GroupItem, KeyMenuEntry, KeyPress, PermissionChoice, PermissionPrompt, PersonaCard, Rect,
    SaveChoice, SavePrompt, Secret, ShellEvent, ShieldPanel, ShieldState, Suggestion, TabAudio,
    TabItem, Theme,
    anim::{self, Anim},
    appicon::{self, AppIcons},
    avatar::AvatarArt,
    clipboard,
    curtain::{self, Frame},
    dialog::{self, Choice, Field, Outcome, Prompt},
    field_panel::{self, PanelRenderer as FieldRenderer},
    gate::{self, Arrow, Focus, GateLayout, GateRenderer, GateView},
    handoff,
    layout::{self, DropSlot, Layout, NcZone, RectF, Target},
    menu::{self, Button, MenuEntry, MenuIcon, Nested, Pick, Tracked},
    paint::{BookmarkView, CurtainRenderer, GroupView, Renderer, Scene, TabDragView, TabView},
    permission_panel::{self, PromptRenderer},
    save_panel::{self, PromptRenderer as SaveRenderer},
    shield_panel::{self, Control as ShieldControl, Look as ShieldLook, PanelRenderer},
    suggest::{self, PopupRenderer},
    theme::colorref,
};

mod avisos;
mod descargas_ui;
mod interfaz_propia;

const CLASS_NAME: PCWSTR = w!("TecnoNavVentana");
const CLASS_NAME_TEXT: &str = "TecnoNavVentana";
/// Mensaje propio: un cuadro de la cortina. Mientras dura la cortina, cada cuadro espera a la
/// composición del escritorio (`DwmFlush`) y pide el siguiente con este mensaje. `WM_TIMER` no
/// sirve para esto: con la resolución normal del reloj de Windows, un temporizador de 16 ms
/// dispara cada ~31 ms.
const WM_CURTAIN_FRAME: u32 = WM_APP + 4;
/// Mensaje propio para entregar `ShellEvent::Wake` dentro del bucle de mensajes.
const WM_WAKE: u32 = WM_APP + 1;
/// Mensaje propio de otra instancia: cerrar todas las ventanas de esta (ver
/// [`crate::request_close`]).
pub(crate) const WM_CLOSE_ALL: u32 = WM_APP + 5;

/// Ventanas principales vivas, en el orden en que se crearon. Lo leen los hilos de trabajo
/// (por eso un cerrojo y no un `thread_local`): el despertador de una ventana ya cerrada pasa a
/// otra que siga viva.
static LIVE_WINDOWS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// Última ventana principal que se activó (0: ninguna). A ella va un despertar sin dueño.
static ACTIVE_WINDOW: AtomicIsize = AtomicIsize::new(0);

fn live_windows() -> std::sync::MutexGuard<'static, Vec<isize>> {
    LIVE_WINDOWS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A qué ventana va un despertar pedido para `preferred`: a ella si sigue viva; si no, a la
/// última que se activó y, si tampoco, a la más reciente. `None` si no queda ninguna.
fn wake_target(live: &[isize], preferred: isize, active: isize) -> Option<isize> {
    if live.contains(&preferred) {
        return Some(preferred);
    }
    if live.contains(&active) {
        return Some(active);
    }
    live.last().copied()
}

/// Área de trabajo (sin la barra de tareas) del monitor donde está el punto `x`, `y` de la
/// pantalla: `izquierda, arriba, derecha, abajo` en píxeles. Si el punto no está en ningún
/// monitor, el más cercano.
pub fn work_area_at(x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
    // SAFETY: llamada por valor, sin punteros.
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` es un destino válido con su tamaño.
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let w = info.rcWork;
    Some((w.left, w.top, w.right, w.bottom))
}

/// Cuántas ventanas principales siguen vivas.
pub fn live_window_count() -> usize {
    live_windows().len()
}

/// Despertador de la ventana que se puede mandar a otro hilo. Solo deja `WM_WAKE` en la cola;
/// no toca el estado de la ventana. Si la ventana ya se cerró, el aviso va a otra ventana viva
/// (el controlador es uno solo para todas); sin ninguna, no hace nada.
#[derive(Debug, Clone, Copy)]
pub struct Waker(isize);

impl Waker {
    pub fn wake(self) {
        let target = {
            let live = live_windows();
            wake_target(&live, self.0, ACTIVE_WINDOW.load(Ordering::Relaxed))
        };
        let Some(target) = target else {
            return;
        };
        let hwnd = HWND(target as *mut c_void);
        // SAFETY: `PostMessageW` se puede llamar desde cualquier hilo y el mensaje no lleva
        // punteros. Con una ventana ya destruida, la llamada falla sin efecto.
        if let Err(err) = unsafe { PostMessageW(Some(hwnd), WM_WAKE, WPARAM(0), LPARAM(0)) } {
            log::warn!("no se pudo dejar el aviso de despertar en la cola: {err}");
        }
    }
}

/// Despierta a la ventana activa (o a la que siga viva). Para quien no tiene a mano una
/// ventana concreta: el controlador atiende todas desde el mismo bucle.
pub fn wake_any() {
    Waker(ACTIVE_WINDOW.load(Ordering::Relaxed)).wake();
}

/// Posición y tamaño de una ventana (el rectángulo normal, aunque esté maximizada), en
/// píxeles de pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

/// Cuánto se corre cada ventana nueva respecto de la anterior, en píxeles.
const CASCADE_STEP: i32 = 32;

impl WindowBounds {
    /// Lugar de una ventana nueva "en cascada": corrida [`CASCADE_STEP`] hacia abajo y a la
    /// derecha. Si así se saldría del área de trabajo `work` (`izquierda, arriba, derecha,
    /// abajo`), vuelve a su esquina superior izquierda.
    pub fn cascaded(self, work: (i32, i32, i32, i32)) -> Self {
        let (left, top, right, bottom) = work;
        let (mut x, mut y) = (self.x + CASCADE_STEP, self.y + CASCADE_STEP);
        if x + self.width > right || y + self.height > bottom {
            (x, y) = (left, top);
        }
        Self { x, y, ..self }
    }
}

/// Un mensaje que tarda más de esto (ms) en despacharse se registra como lento.
const SLOW_MESSAGE_MS: u128 = 250;
/// Si un `DwmFlush` espera más de esto, la cortina se corta.
const CURTAIN_FLUSH_LIMIT: Duration = Duration::from_millis(100);

/// La cortina del tema solo se anima con la ventana a la vista y las animaciones activas.
/// ¿Este aviso de `WM_WTSSESSION_CHANGE` bloquea el gestor de contraseñas? Sí: bloqueo de la
/// sesión, desconexión de la consola o del escritorio remoto y cierre de sesión.
fn session_event_locks(code: u32) -> bool {
    matches!(
        code,
        WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT | WTS_SESSION_LOGOFF
    )
}

fn should_animate_curtain(minimized: bool, visible: bool, anim_on: bool) -> bool {
    !minimized && visible && anim_on
}

/// Un cuadro de la cortina que espera más del límite debe cortarse.
fn curtain_frame_too_slow(waited: Duration) -> bool {
    waited > CURTAIN_FLUSH_LIMIT
}
/// Mensaje propio: selecciona todo el texto del campo de dirección tras tomar el foco con clic.
const WM_SELECT_ALL: u32 = WM_APP + 2;
/// Identificador del control de edición dentro de la ventana principal.
const EDIT_ID: isize = 1001;
const EDIT_FONT_SIZE: i32 = 14;
/// Mensaje propio: entrega diferido de `ShellEvent::ThemeApplied`. `wParam` es 1 si el tema
/// aplicado es el nocturno y 0 si es el claro.
const WM_THEME_APPLIED: u32 = WM_APP + 3;
/// Único temporizador de animación de la ventana; vive solo mientras algo se mueve.
const ANIM_TIMER_ID: usize = 1;
/// Temporizador de un disparo para quien integra (`Window::schedule_tick`).
const TICK_TIMER_ID: usize = 2;
/// Segundo temporizador de un disparo, para el guardado diferido (`Window::schedule_save`).
const SAVE_TIMER_ID: usize = 3;
/// Temporizador de un disparo del reintento de dibujo tras perder el dispositivo gráfico.
const RETRY_TIMER_ID: usize = 4;
/// Temporizador de un disparo de la nota pasajera de la burbuja.
const NOTICE_TIMER_ID: usize = 5;
/// Con más trozos que esto en la zona por repintar, se repinta la franja entera.
const MAX_DIRTY_RECTS: usize = 8;
/// Margen, en DIP, de una zona repintada por [`State::kick_areas`]: cubre el borde suavizado
/// y la píldora del escudo, que sale 2 DIP del botón.
const AREA_MARGIN: f32 = 3.0;
/// Cuadros de la interfaz por línea de registro de la medición de dibujo.
const DRAW_PERF_FRAMES: u32 = 60;
/// Mayor plazo que admite `SetTimer`, en milisegundos.
const MAX_TIMER_MS: u128 = 0x7FFF_FFFF;
/// Un paso de rueda del ratón.
const WHEEL_DELTA: f32 = 120.0;
/// Cada cuánto se dibuja un cuadro de animación (unos 60 por segundo).
const FRAME_MS: u32 = 16;
/// Cuadro cuando solo giran los indicadores de carga (unos 30 por segundo). El giro sigue
/// el reloj, así que va a la misma velocidad con menos cuadros. 31 y no 33: con el reloj de
/// Windows a 15,6 ms, 31 cae en dos pasos y 33 en tres (unos 21 cuadros por segundo).
const SPINNER_FRAME_MS: u32 = 31;
const CURTAIN_CLASS: PCWSTR = w!("TecnoNavCortina");
const GATE_CLASS: PCWSTR = w!("TecnoNavSelector");
/// Identificador del campo de clave del selector de persona.
const GATE_EDIT_ID: isize = 1002;
/// Mayor tamaño de una clave, en bytes de UTF-8.
const MAX_PASSWORD_BYTES: usize = 1024;
/// Hasta esta cantidad de unidades UTF-16 una clave cabe seguro en `MAX_PASSWORD_BYTES`
/// (cada unidad ocupa a lo más tres bytes): por debajo no hace falta revisar el texto.
const SAFE_PASSWORD_UNITS: i32 = (MAX_PASSWORD_BYTES / 3) as i32;
/// Texto bajo el campo cuando se intenta abrir sin escribir la clave.
const EMPTY_PASSWORD_MESSAGE: &str = "Escriba su clave.";
/// Color del selector de contexto antes de saber el contexto: teal de la marca.
const DEFAULT_CONTEXT_COLOR: u32 = crate::theme::TEAL;
/// Color de la etiqueta de un grupo cuyo color no se conoce (paleta sin dar): el marino.
const DEFAULT_GROUP_RGB: u32 = crate::theme::NAVY;
/// Orden del menú del selector para "Nuevo contexto"; los contextos van de 1 en adelante.
const MENU_CREATE_CONTEXT: usize = 0xF000;
/// Orden del menú del selector para "Administrar perfiles".
const MENU_MANAGE_CONTEXTS: usize = 0xF001;
/// Hasta cuántos niveles de carpetas anidadas muestra el menú de un marcador.
const MAX_BOOKMARK_MENU_DEPTH: u32 = 4;
/// Identificadores del menú de clic derecho de la barra de marcadores.
const MENU_BK_OPEN_NEW: usize = 0xF010;
const MENU_BK_EDIT: usize = 0xF011;
const MENU_BK_REMOVE: usize = 0xF012;
const MENU_BK_OPEN_BG: usize = 0xF013;
const MENU_BK_OPEN_ALL: usize = 0xF014;
const MENU_BK_ADD_PAGE: usize = 0xF015;
const MENU_BK_ADD_FOLDER: usize = 0xF016;
const MENU_BK_SORT: usize = 0xF017;
const MENU_BK_MANAGER: usize = 0xF018;
const MENU_BK_HIDE_BAR: usize = 0xF019;
const MENU_BK_SAVE_TABS: usize = 0xF01A;
/// Menú de clic derecho de una pestaña: fijar o dejar de fijar.
const MENU_TAB_PIN: usize = 0xF030;
const MENU_TAB_MUTE: usize = 0xF031;
const MENU_TAB_NEW_RIGHT: usize = 0xF032;
const MENU_TAB_RELOAD: usize = 0xF033;
const MENU_TAB_DUPLICATE: usize = 0xF034;
const MENU_TAB_CLOSE: usize = 0xF035;
const MENU_TAB_CLOSE_OTHERS: usize = 0xF036;
const MENU_TAB_CLOSE_RIGHT: usize = 0xF037;
const MENU_TAB_REOPEN: usize = 0xF038;
const MENU_TAB_GROUP_NEW: usize = 0xF039;
const MENU_TAB_GROUP_REMOVE: usize = 0xF03A;
const MENU_TAB_MOVE_WINDOW: usize = 0xF03B;
/// "Agregar al grupo": cada grupo ofrecido va en `BASE + posición en la lista`.
const MENU_TAB_GROUP_BASE: usize = 0xF100;
const MENU_GROUP_RENAME: usize = 0xF040;
const MENU_GROUP_NEW_TAB: usize = 0xF041;
const MENU_GROUP_UNGROUP: usize = 0xF042;
const MENU_GROUP_CLOSE: usize = 0xF043;
/// Colores del menú del grupo: `BASE + posición en la paleta`.
const MENU_GROUP_COLOR_BASE: usize = 0xF050;
/// Nombre de la raíz en el selector de carpeta y en "Mover a".
const BAR_ROOT_NAME: &str = "Barra de marcadores";
/// Texto de una carpeta sin nada, en su menú.
const EMPTY_FOLDER: &str = "(vacía)";
/// "Mover a": cada carpeta destino es esta base más su posición en la lista de destinos.
const MENU_BK_MOVE_BASE: usize = 0xF100;
/// Desde cuántos enlaces "Abrir todos" pregunta antes (como Chrome).
const OPEN_ALL_CONFIRM: usize = 15;
/// Control de edición del renombrado en línea de un marcador.
const RENAME_EDIT_ID: isize = 1003;
/// Tope del nombre de un marcador al renombrarlo (la base además recorta el título).
const MAX_BOOKMARK_TITLE_BYTES: usize = 1024;

/// Posición del puntero en pantalla.
fn cursor_pos() -> POINT {
    let mut pt = POINT::default();
    // SAFETY: `pt` es un destino válido.
    let _ = unsafe { GetCursorPos(&mut pt) };
    pt
}

/// Lee el texto de un control de edición cualquiera.
fn read_control_text(edit: HWND) -> String {
    // SAFETY: el búfer tiene el tamaño pedido más el terminador.
    unsafe {
        let len = GetWindowTextLengthW(edit).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let copied = GetWindowTextW(edit, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..copied.min(len)])
    }
}

/// Un marcador tal como aparece en la barra o en un menú de carpeta: con su carpeta y su
/// posición en ella, para moverlo o agregar algo junto a él.
#[derive(Clone, Debug)]
struct BarRef {
    item: BookmarkBarItem,
    parent: Option<i64>,
    index: usize,
}

/// Sobre qué se abrió el menú de clic derecho de la barra.
enum BarTarget {
    /// Un marcador; `bar_index` es su lugar en la barra si está a la vista en ella.
    Item { r: BarRef, bar_index: Option<usize> },
    /// El hueco vacío de la barra.
    Empty,
}

/// Filas del menú de marcadores. Cada marcador recibe una orden (su posición en `refs`, base 1);
/// cada carpeta es un submenú, hasta [`MAX_BOOKMARK_MENU_DEPTH`] niveles, y su fila también
/// lleva orden para el clic derecho o central. `first` es la posición del primero en su carpeta.
fn bookmark_entries(
    items: &[BookmarkBarItem],
    parent: Option<i64>,
    first: usize,
    refs: &mut Vec<BarRef>,
    depth: u32,
) -> Vec<MenuEntry> {
    items
        .iter()
        .enumerate()
        .map(|(offset, item)| {
            refs.push(BarRef {
                item: item.clone(),
                parent,
                index: first + offset,
            });
            let command = refs.len();
            match &item.url {
                Some(url) => {
                    let label = if item.title.trim().is_empty() {
                        url.clone()
                    } else {
                        item.title.clone()
                    };
                    let icon = item.favicon.as_ref().map_or(MenuIcon::Globe, |bytes| {
                        MenuIcon::Favicon(Rc::from(bytes.as_slice()))
                    });
                    MenuEntry::item(label, command).with_icon(icon)
                }
                None if depth < MAX_BOOKMARK_MENU_DEPTH => {
                    let mut children =
                        bookmark_entries(&item.children, Some(item.id), 0, refs, depth + 1);
                    if children.is_empty() {
                        children.push(empty_folder_entry());
                    }
                    MenuEntry::Submenu {
                        label: item.title.clone(),
                        icon: MenuIcon::Folder,
                        command,
                        children,
                    }
                }
                None => MenuEntry::item(item.title.clone(), command).with_icon(MenuIcon::Folder),
            }
        })
        .collect()
}

/// Saca del árbol el marcador `id`, esté donde esté.
fn take_bookmark(items: &mut Vec<BookmarkBarItem>, id: i64) -> Option<BookmarkBarItem> {
    if let Some(i) = items.iter().position(|b| b.id == id) {
        return Some(items.remove(i));
    }
    items
        .iter_mut()
        .find_map(|b| take_bookmark(&mut b.children, id))
}

/// Carpeta `id` del árbol.
fn find_folder(items: &mut [BookmarkBarItem], id: i64) -> Option<&mut BookmarkBarItem> {
    items.iter_mut().find_map(|b| {
        if b.id == id && b.url.is_none() {
            Some(b)
        } else {
            find_folder(&mut b.children, id)
        }
    })
}

/// Fila apagada de una carpeta sin nada.
fn empty_folder_entry() -> MenuEntry {
    MenuEntry::item(EMPTY_FOLDER, 0).with_enabled(false)
}

/// Todas las carpetas para el selector de carpeta: la barra primero y luego cada carpeta con
/// su nivel, en orden de árbol.
fn folder_options(items: &[BookmarkBarItem]) -> Vec<(Option<i64>, String, u32)> {
    fn walk(items: &[BookmarkBarItem], depth: u32, out: &mut Vec<(Option<i64>, String, u32)>) {
        for folder in items.iter().filter(|b| b.url.is_none()) {
            out.push((Some(folder.id), folder.title.clone(), depth));
            if depth < MAX_BOOKMARK_MENU_DEPTH {
                walk(&folder.children, depth + 1, out);
            }
        }
    }
    let mut out = vec![(None, BAR_ROOT_NAME.to_owned(), 0)];
    walk(items, 1, &mut out);
    out
}

/// El primer enlace guardado con la dirección `url`, con su carpeta.
fn find_link(
    items: &[BookmarkBarItem],
    url: &str,
    parent: Option<i64>,
) -> Option<(BookmarkBarItem, Option<i64>)> {
    for item in items {
        match &item.url {
            Some(u) if same_page(u, url) => return Some((item.clone(), parent)),
            Some(_) => {}
            None => {
                if let Some(found) = find_link(&item.children, url, Some(item.id)) {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// Dos direcciones apuntan a la misma página (sin contar la barra final).
fn same_page(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Carpetas a las que se puede mover `moving` ("Mover a"): cada destino entra en `out` y su
/// orden es [`MENU_BK_MOVE_BASE`] más su posición. Una carpeta no se ofrece como destino de sí
/// misma ni de lo que contiene.
fn folder_targets(
    items: &[BookmarkBarItem],
    moving: i64,
    out: &mut Vec<Option<i64>>,
    depth: u32,
) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    for folder in items.iter().filter(|b| b.url.is_none() && b.id != moving) {
        out.push(Some(folder.id));
        let command = MENU_BK_MOVE_BASE + out.len() - 1;
        let inner = if depth < MAX_BOOKMARK_MENU_DEPTH {
            folder_targets(&folder.children, moving, out, depth + 1)
        } else {
            Vec::new()
        };
        if inner.is_empty() {
            entries
                .push(MenuEntry::item(folder.title.clone(), command).with_icon(MenuIcon::Folder));
        } else {
            let mut children = vec![
                MenuEntry::item(format!("En «{}»", folder.title), command)
                    .with_icon(MenuIcon::Folder),
                MenuEntry::Separator,
            ];
            children.extend(inner);
            entries.push(MenuEntry::Submenu {
                label: folder.title.clone(),
                icon: MenuIcon::Folder,
                command: 0,
                children,
            });
        }
    }
    entries
}

/// Enlaces directos de una carpeta (sin entrar a sus subcarpetas), para "Abrir todos".
fn direct_links(folder: &BookmarkBarItem) -> Vec<String> {
    folder
        .children
        .iter()
        .filter_map(|b| b.url.clone())
        .collect()
}

/// Posición nueva de un marcador de la barra que estaba en `src` y se soltó en `slot`, o
/// `None` si no se mueve. Devuelve la carpeta destino (`None`, la barra) y la posición.
fn drop_target(
    src: usize,
    slot: DropSlot,
    folder_id: impl Fn(usize) -> Option<i64>,
) -> Option<(Option<i64>, usize)> {
    match slot {
        DropSlot::Before(k) => {
            let index = if src < k { k - 1 } else { k };
            (index != src).then_some((None, index))
        }
        DropSlot::Into(f) if f != src => folder_id(f).map(|id| (Some(id), usize::MAX)),
        DropSlot::Into(_) => None,
    }
}

/// Qué menú de la barra está abierto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarMenu {
    Folder(usize),
    Overflow,
}

/// La página activa ya está guardada en algún lugar del árbol de la barra.
fn is_starred(model: &Model) -> bool {
    model
        .bk_page
        .as_ref()
        .is_some_and(|(url, _)| find_link(&model.bookmarks, url, None).is_some())
}

/// Arrastre de un marcador de la barra: empieza al apretar sobre él y se vuelve arrastre al
/// pasar el umbral del sistema. También sigue a lo que se saca arrastrando del menú de una
/// carpeta (`from_menu`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct BarDrag {
    /// Lugar en la barra del que se arrastra; `NOT_ON_BAR` si viene de dentro de una carpeta.
    src: usize,
    id: i64,
    from_menu: bool,
    start: (i32, i32),
    active: bool,
    slot: Option<DropSlot>,
}

/// Arrastre de una pestaña para reordenarla. Nace al apretar el botón sobre ella; pasado el
/// umbral (`layout::TAB_DRAG_THRESHOLD`) se vuelve activo y la pestaña sigue al puntero.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TabDrag {
    /// Pestaña arrastrada y su lugar de origen.
    id: u64,
    src: usize,
    /// Dónde se apretó, en píxeles de cliente.
    start_x: i32,
    /// Distancia, en DIP, del puntero al borde izquierdo de la pestaña al tomarla.
    grab_dx: f32,
    active: bool,
    /// Posición actual del puntero, en DIP.
    cursor_x: f32,
    /// Lugar donde caería: para una pestaña, su índice final; para un grupo, el hueco de
    /// destino contado sobre las demás pestañas.
    slot: usize,
    /// Se arrastra un grupo entero (por su etiqueta): `id` es el del grupo y `src` el índice
    /// de su etiqueta en la disposición.
    group: bool,
    /// Borde, en DIP, de la marca de inserción; solo con grupos en la franja (sin ellos las
    /// demás pestañas se corren para dejar el lugar).
    indicator: Option<f32>,
}

/// `BarDrag::src` de un marcador que no está en la barra (se sacó de una carpeta).
const NOT_ON_BAR: usize = usize::MAX;

/// Botón izquierdo apretado en el `wparam` de `WM_MOUSEMOVE` (`MK_LBUTTON`).
const MOUSE_LEFT_DOWN: usize = 0x0001;

type EventHandler = Box<dyn FnMut(ShellEvent)>;
type KeyHandler = Box<dyn FnMut(KeyPress) -> bool>;

/// Datos que se muestran en la interfaz.
struct Model {
    tabs: Vec<TabItem>,
    active: Option<u64>,
    saved_address: String,
    can_back: bool,
    can_forward: bool,
    loading: bool,
    shield: ShieldState,
    /// La llave del gestor de contraseñas está a la vista (la página activa pide contraseña).
    key_visible: bool,
    /// Señal de conexión sin cifrar y el ancho medido de su rótulo.
    connection: ConnectionMark,
    connection_w: f32,
    /// Nombre del perfil y el ancho medido si va escrito junto a su círculo (cero si no).
    profile_name: String,
    profile_w: f32,
    /// Pestañas dormidas: solo lo dice su aviso.
    sleeping: HashSet<u64>,
    /// Color del contexto de la pestaña activa.
    context_color: u32,
    /// Semilla y dibujo del avatar del contexto de la pestaña activa (en el selector).
    context_avatar: u64,
    context_art: Rc<AvatarArt>,
    hover: Target,
    pressed: Target,
    edit_focused: bool,
    edit_dirty: bool,
    dpi: u32,
    theme: Theme,
    anim: Anim,
    /// Marcadores de la barra de marcadores (los de la raíz, con sus carpetas).
    bookmarks: Vec<BookmarkBarItem>,
    /// Ancho medido del texto de cada marcador de la raíz, en el orden de `bookmarks`.
    bk_widths: Vec<f32>,
    /// Ícono de cada marcador de la raíz como `Rc` (para reusar su decodificación), en el
    /// orden de `bookmarks`.
    bk_favicons: Vec<Option<Rc<[u8]>>>,
    /// La barra de marcadores se muestra (preferencia de la persona).
    bar_visible: bool,
    /// Marcador de la barra que se está arrastrando.
    bk_drag: Option<BarDrag>,
    /// Pestaña que se está arrastrando.
    tab_drag: Option<TabDrag>,
    /// Página activa que se puede guardar como marcador: dirección y título. `None` en una
    /// página interna o vacía (la estrella no se muestra).
    bk_page: Option<(String, String)>,
    /// La página activa ya está en los marcadores (estrella llena).
    starred: bool,
    /// Hay una pestaña cerrada que reabrir (habilita "Reabrir pestaña cerrada" del menú).
    can_reopen: bool,
    /// Grupos de pestañas y el ancho medido del nombre de cada uno (mismo orden).
    groups: Vec<GroupItem>,
    group_widths: Vec<f32>,
    /// Paleta de colores de los grupos.
    group_palette: Vec<GroupColorInfo>,
}

/// Contenido de la lista de sugerencias.
#[derive(Default)]
struct SuggestList {
    items: Vec<Suggestion>,
    /// Fila elegida con las flechas; su dirección está en el campo.
    selected: Option<usize>,
    /// Fila bajo el puntero.
    hover: Option<usize>,
    /// Lo que escribió la persona, para devolverlo al campo al dejar de elegir con flechas.
    typed: String,
}

/// Panel del escudo mientras está abierto.
struct ShieldPanelModel {
    panel: ShieldPanel,
    look: ShieldLook,
}

/// Aviso de permisos mientras está abierto.
struct PermissionModel {
    prompt: PermissionPrompt,
    look: permission_panel::Look,
    /// Cuándo apareció: los clics de los primeros instantes no cuentan.
    opened: Instant,
}

/// Aviso de guardar mientras está abierto.
struct SaveModel {
    prompt: SavePrompt,
    look: save_panel::Look,
    /// Cuándo apareció: los clics de los primeros instantes no cuentan.
    opened: Instant,
}

/// Panel junto a un campo de la página mientras está abierto.
struct FieldModel {
    panel: FieldPanel,
    /// Ancho del panel, en DIP.
    width: f32,
    /// Alto de cada fila, en DIP.
    row: f32,
    /// Qué filas se pueden elegir (ver [`field_panel::selectable`]).
    selectable: Vec<bool>,
    look: field_panel::Look,
    /// Cuándo apareció: los clics de los primeros instantes no cuentan.
    opened: Instant,
}

/// Elemento del selector de persona bajo el puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateHit {
    Card(usize),
    Button,
}

/// Estado del selector de persona mientras está visible.
struct GateModel {
    cards: Vec<PersonaCard>,
    hover: Option<GateHit>,
    /// Elemento sobre el que se presionó el botón del ratón.
    pressed: Option<GateHit>,
    focus: Focus,
    /// Tarjeta con clave cuyo campo está abierto.
    open: Option<usize>,
    message: Option<String>,
    /// Se está verificando la clave: campo y botón deshabilitados.
    busy: bool,
}

/// Eventos que el selector de persona deja sin entregar: los de la interfaz de navegación,
/// que no se ve mientras se elige a la persona.
fn gate_blocks(event: &ShellEvent) -> bool {
    matches!(
        event,
        ShellEvent::TabSelected(_)
            | ShellEvent::TabCloseRequested(_)
            | ShellEvent::TabPinRequested { .. }
            | ShellEvent::TabNewRightRequested(_)
            | ShellEvent::TabReloadRequested(_)
            | ShellEvent::TabDuplicateRequested(_)
            | ShellEvent::TabMoveToNewWindowRequested(_)
            | ShellEvent::TabDraggedOut { .. }
            | ShellEvent::TabCloseOthersRequested(_)
            | ShellEvent::TabCloseRightRequested(_)
            | ShellEvent::ReopenClosedTabRequested
            | ShellEvent::TabMoved { .. }
            | ShellEvent::NewTabRequested
            | ShellEvent::BackRequested
            | ShellEvent::ForwardRequested
            | ShellEvent::ReloadRequested
            | ShellEvent::StopRequested
            | ShellEvent::AddressSubmitted(_)
            | ShellEvent::AddressEditCancelled
            | ShellEvent::AddressEdited(_)
            | ShellEvent::ShieldPanelRequested
            | ShellEvent::ShieldToggleRequested
            | ShellEvent::SitePermissionToggled(_)
            | ShellEvent::PictureInPictureRequested
            | ShellEvent::DownloadAction { .. }
            | ShellEvent::KeyRequested
            | ShellEvent::ContextMenuRequested
            | ShellEvent::MainMenuRequested
            | ShellEvent::ThemeToggleRequested
            | ShellEvent::BookmarkActivated(_)
            | ShellEvent::BookmarkFolderRequested(_)
            | ShellEvent::BookmarkOverflowRequested
            | ShellEvent::BookmarkOpenNewTab(_)
            | ShellEvent::BookmarkRenamed { .. }
            | ShellEvent::BookmarkRemoveRequested(_)
    )
}

/// Una hoja de la cortina: ventana hija con su dibujo.
struct Sheet {
    hwnd: HWND,
    side: curtain::Side,
    renderer: Option<CurtainRenderer>,
}

/// Cortina de cambio de tema en curso.
struct CurtainRun {
    /// Las dos hojas, izquierda y derecha.
    sheets: [Sheet; 2],
    /// Instante de arranque, en milisegundos de `State::now`.
    start: u64,
    /// Tema al que lleva la cortina.
    target: Theme,
    /// El tema ya se aplicó a la interfaz.
    applied: bool,
    /// Último cuadro calculado, el que pinta la ventana de la cortina.
    frame: Frame,
    /// Opacidad del símbolo con la que se pintaron las hojas por última vez.
    drawn_logo: f32,
    /// Cuadros movidos hasta ahora, para la medición.
    frames: u32,
    /// Instante del último cuadro y mayor intervalo entre cuadros, en milisegundos.
    last_frame: u64,
    max_gap: u64,
}

/// Estilo y posición previos a la pantalla completa.
struct SavedWindow {
    style: isize,
    placement: WINDOWPLACEMENT,
}

/// Estado de una ventana, compartido entre [`crate::Window`] y el procedimiento de ventana.
pub(crate) struct State {
    hwnd: HWND,
    /// Se pidió el foco para el campo de dirección sin tener el primer plano: se aplica al
    /// activarse la ventana (ver [`Window::focus_address`]).
    pending_address_focus: Cell<bool>,
    edit: HWND,
    model: RefCell<Model>,
    renderer: RefCell<Option<Renderer>>,
    on_event: RefCell<Option<EventHandler>>,
    on_key: RefCell<Option<KeyHandler>>,
    /// Pinceles del fondo del campo de dirección: `[claro, nocturno]`.
    edit_brushes: [HBRUSH; 2],
    font: Cell<HFONT>,
    fullscreen: Cell<bool>,
    saved: RefCell<Option<SavedWindow>>,
    last_content: Cell<Rect>,
    tracking: Cell<bool>,
    /// Verdadero mientras se cambia el texto del campo desde código (ignora `EN_CHANGE`).
    programmatic: Cell<bool>,
    /// Origen del reloj de animación.
    epoch: Instant,
    /// Periodo del temporizador de animación en milisegundos; 0 si está apagado.
    timer_ms: Cell<u32>,
    curtain: RefCell<Option<CurtainRun>>,
    /// Íconos de la aplicación puestos a la ventana; se liberan al destruirla.
    icons: Cell<AppIcons>,
    /// La burbuja muestra una nota pasajera (ver [`Window::flash`]).
    notice_on: Cell<bool>,
    /// El campo de dirección está vacío y muestra su texto guía.
    cue_on: Cell<bool>,
    /// Se está siguiendo la salida del puntero del área no cliente (`WM_NCMOUSELEAVE`).
    nc_tracking: Cell<bool>,
    /// Un bucle de `WM_CURTAIN_FRAME` lleva la cortina (y no el temporizador).
    curtain_loop: Cell<bool>,
    /// La ventana está minimizada: no se anima ni se repinta nada visible.
    minimized: Cell<bool>,
    /// Las animaciones del cliente están activas en Windows. Se consulta al crear la ventana y
    /// al recibir `WM_SETTINGCHANGE`, no en cada cuadro.
    anim_on: Cell<bool>,
    /// Último título puesto a la ventana de Windows.
    title: RefCell<String>,
    /// Coste de dibujar la interfaz; solo se llena con `TECNONAV_PERF=1`.
    draw_perf: Cell<DrawPerf>,
    /// Pérdidas seguidas del destino de dibujo (`D2DERR_RECREATE_TARGET`); un dibujo bueno la pone en 0.
    target_losses: Cell<u32>,
    /// Errores de dibujo seguidos, para registrar solo el primero de la racha.
    draw_errors: Cell<u32>,
    /// Cambio de DPI que llegó con el modelo ocupado; se aplica en el próximo dibujo.
    pending_dpi: Cell<Option<(u32, RECT)>>,
    /// Eventos para quien integra; los anidados esperan aquí a que termine el manejador en curso.
    events: RefCell<EventQueue<ShellEvent>>,
    /// Ventana de la lista de sugerencias; se crea la primera vez que hay algo que mostrar.
    suggest_hwnd: Cell<Option<HWND>>,
    suggest: RefCell<SuggestList>,
    suggest_renderer: RefCell<Option<PopupRenderer>>,
    /// Se está siguiendo la salida del puntero de la lista (`WM_MOUSELEAVE`).
    suggest_tracking: Cell<bool>,
    /// Ventana del panel del escudo; se crea la primera vez que se abre.
    shield_panel_hwnd: Cell<Option<HWND>>,
    /// Contenido del panel; `Some` solo mientras está abierto.
    shield_panel: RefCell<Option<ShieldPanelModel>>,
    shield_panel_renderer: RefCell<Option<PanelRenderer>>,
    /// Botón y panel de descargas (ver `window/descargas_ui.rs`).
    downloads_ui: descargas_ui::DownloadsUi,
    /// Ventana del aviso de permisos; se crea la primera vez que se abre.
    permission_hwnd: Cell<Option<HWND>>,
    /// Contenido del aviso; `Some` solo mientras está abierto.
    permission: RefCell<Option<PermissionModel>>,
    permission_renderer: RefCell<Option<PromptRenderer>>,
    /// Ventana del aviso de guardar; se crea la primera vez que se abre.
    save_hwnd: Cell<Option<HWND>>,
    /// Contenido del aviso; `Some` solo mientras está abierto.
    save: RefCell<Option<SaveModel>>,
    save_renderer: RefCell<Option<SaveRenderer>>,
    /// Ventana del panel junto a un campo; se crea la primera vez que se abre.
    field_hwnd: Cell<Option<HWND>>,
    /// Contenido del panel; `Some` solo mientras está abierto.
    field: RefCell<Option<FieldModel>>,
    field_renderer: RefCell<Option<FieldRenderer>>,
    /// El selector de persona está visible (la interfaz de navegación queda en pausa).
    gate_on: Cell<bool>,
    /// Ventana hija del selector y su campo de clave; existen solo mientras está visible.
    gate_hwnd: Cell<Option<HWND>>,
    gate_edit: Cell<Option<HWND>>,
    /// Control de edición del renombrado en línea de un marcador; se crea al primer uso.
    rename_edit: Cell<Option<HWND>>,
    /// Id del marcador que se está renombrando mientras el campo está abierto.
    rename_id: Cell<Option<i64>>,
    /// Fuente del campo de clave.
    gate_font: Cell<Option<HFONT>>,
    gate: RefCell<Option<GateModel>>,
    gate_renderer: RefCell<Option<GateRenderer>>,
    /// Se está siguiendo la salida del puntero del selector (`WM_MOUSELEAVE`).
    gate_tracking: Cell<bool>,
    /// Zoom de la página activa en por ciento cuando no es 100 (indicador de la barra de
    /// direcciones); `None` con el zoom normal.
    zoom_percent: Cell<Option<u32>>,
}

/// Cola de eventos con entrega en orden y sin reentrada del manejador.
struct EventQueue<T> {
    pending: VecDeque<T>,
    draining: bool,
}

impl<T> EventQueue<T> {
    fn new() -> Self {
        Self {
            pending: VecDeque::new(),
            draining: false,
        }
    }

    /// Encola `event`. Devuelve `true` si quien llama debe entregar la cola (nadie lo hace ya).
    fn push(&mut self, event: T) -> bool {
        self.pending.push_back(event);
        !std::mem::replace(&mut self.draining, true)
    }

    /// Siguiente evento a entregar; al vaciarse, la cola deja de estar en entrega.
    fn pop(&mut self) -> Option<T> {
        let next = self.pending.pop_front();
        if next.is_none() {
            self.draining = false;
        }
        next
    }
}

/// Espera, en milisegundos, antes de reintentar el dibujo tras la `n`-ésima pérdida seguida del
/// destino. `None` es reintentar de inmediato (la primera vez).
fn retry_delay_ms(losses: u32) -> Option<u32> {
    match losses {
        0 | 1 => None,
        2 => Some(100),
        3 => Some(250),
        4 => Some(500),
        5 => Some(1000),
        _ => Some(2000),
    }
}

/// Coste acumulado de los cuadros de la interfaz desde la última línea de registro.
#[derive(Debug, Default, Clone, Copy)]
struct DrawPerf {
    frames: u32,
    total_us: u64,
    max_us: u64,
    /// Cuadros que dibujaron la franja entera y lo que costaron.
    full: u32,
    full_us: u64,
    /// Zonas dibujadas en los cuadros por partes.
    regions: u32,
}

/// ¿Está activa la medición de rendimiento? Se lee una sola vez por proceso.
fn perf_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("TECNONAV_PERF").is_some_and(|v| v == "1"))
}

impl State {
    /// Libera los íconos de la aplicación, una sola vez.
    fn release_icons(&self) {
        appicon::release(self.icons.replace(AppIcons::default()));
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.release_icons();
        // SAFETY: los objetos GDI los creó esta estructura y no se usan después.
        unsafe {
            for brush in self.edit_brushes {
                let _ = DeleteObject(HGDIOBJ(brush.0));
            }
            let _ = DeleteObject(HGDIOBJ(self.font.get().0));
            if let Some(font) = self.gate_font.take() {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
        }
    }
}

fn make_edit_font(dpi: u32) -> HFONT {
    let height = -((EDIT_FONT_SIZE * dpi as i32 + 48) / 96);
    // SAFETY: parámetros por valor y cadena estática.
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Segoe UI"),
        )
    }
}

/// Las animaciones del cliente están activas en Windows.
fn query_animations_enabled() -> bool {
    let mut on = BOOL(1);
    // SAFETY: `pvParam` apunta a un `BOOL` válido durante la llamada, como pide esta consulta.
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut on as *mut BOOL).cast::<c_void>()),
            Default::default(),
        )
    };
    result.is_err() || on.as_bool()
}

/// Porcentaje de memoria física del equipo en uso (`dwMemoryLoad`, de 0 a 100). `None` si el
/// sistema no responde. Es una consulta puntual: no deja temporizadores ni hilos.
pub fn system_memory_load() -> Option<u32> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` es propio, está inicializado y `dwLength` lleva su tamaño, como exige
    // la API; el sistema solo escribe dentro de la estructura.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.dwMemoryLoad.min(100))
}

/// Tema de aplicaciones de Windows. Si no se puede leer, claro.
pub fn system_theme() -> Theme {
    let mut data: u32 = 1;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `data` y `size` son destinos válidos durante la llamada y las cadenas son estáticas.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut data as *mut u32).cast::<c_void>()),
            Some(&mut size),
        )
    };
    if status == ERROR_SUCCESS && data == 0 {
        Theme::Dark
    } else {
        Theme::Light
    }
}

/// Modo oscuro inmersivo y color del borde de la ventana según el tema. La barra de título es
/// propia, así que su color ya no importa. Si el sistema no lo admite (Windows 10), no pasa
/// nada.
fn apply_frame_theme(hwnd: HWND, theme: Theme) {
    let pal = theme.palette();
    let dark = BOOL(i32::from(theme == Theme::Dark));
    let border = COLORREF(colorref(pal.strip));
    // SAFETY: cada valor vive durante su llamada y el tamaño pasado es el del tipo apuntado.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast::<c_void>(),
            size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&border as *const COLORREF).cast::<c_void>(),
            size_of::<COLORREF>() as u32,
        );
    }
}

impl State {
    /// Milisegundos desde que se creó la ventana.
    fn now(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    fn curtain_active(&self) -> bool {
        // Si está prestada (en pleno dibujo), la cortina sigue en curso.
        self.curtain.try_borrow().map_or(true, |c| c.is_some())
    }

    /// Las animaciones del cliente están activas en Windows (valor guardado).
    fn animations_enabled(&self) -> bool {
        self.anim_on.get()
    }

    /// Hay algo que animar en `now`.
    fn animating(&self, now: u64) -> bool {
        if self.curtain_active() {
            return true;
        }
        // Minimizada no se ve nada: ni resaltados ni el giro de carga.
        if self.minimized.get() || self.chrome_px() == 0 {
            return false;
        }
        let animate = self.animations_enabled();
        let loading_tab = {
            let model = self.model.borrow();
            if model.anim.is_running(now) || (model.loading && animate) {
                return true;
            }
            animate && model.tabs.iter().any(|t| t.loading)
        };
        // Un indicador de carga fuera de la franja visible de pestañas no se ve: no se anima.
        loading_tab && {
            let layout = self.layout();
            let model = self.model.borrow();
            loading_indicator_visible(&layout, &model.tabs)
        }
    }

    /// Periodo de cuadro para lo que se anima en `now`: el lento si solo giran los
    /// indicadores de carga; el normal con la cortina, resaltados o indicador de pestaña.
    fn frame_ms(&self, now: u64) -> u32 {
        if self.curtain_active() || self.model.borrow().anim.is_running(now) {
            FRAME_MS
        } else {
            SPINNER_FRAME_MS
        }
    }

    /// Enciende el temporizador si hay algo que animar, o le cambia el periodo si lo que se
    /// anima cambió. `SetTimer` con el mismo identificador reemplaza el periodo.
    fn ensure_timer(&self) {
        let now = self.now();
        if !self.animating(now) {
            return;
        }
        let ms = self.frame_ms(now);
        if self.timer_ms.get() == ms {
            return;
        }
        // SAFETY: ventana propia; sin función de retorno, el aviso llega como `WM_TIMER`.
        let id = unsafe { SetTimer(Some(self.hwnd), ANIM_TIMER_ID, ms, None) };
        if id != 0 {
            self.timer_ms.set(ms);
        }
    }

    /// Redibuja y asegura el temporizador. Se llama tras cualquier cambio visible.
    fn kick(&self) {
        self.invalidate_chrome();
        self.ensure_timer();
    }

    /// Como [`State::kick`], pero repinta solo `areas` (DIP) de la franja. Un cambio que no
    /// mueve nada (el título o el ícono de una pestaña, el contador del escudo, los botones de
    /// navegación, la barrita de descargas) no obliga a dibujar la franja entera por
    /// procesador. Cada zona lleva [`AREA_MARGIN`] de más por el borde suavizado y por lo que
    /// asoma del botón (la píldora del escudo). Con una animación en curso el temporizador
    /// repinta la franja entera igual. Sin zonas solo asegura el temporizador.
    fn kick_areas(&self, areas: &[RectF]) {
        for area in areas {
            self.invalidate_area(area.inflate(AREA_MARGIN));
        }
        self.ensure_timer();
    }

    /// Marca para repintar el rectángulo `r` (DIP) de la franja, con un píxel de más por lado.
    fn invalidate_area(&self, r: RectF) {
        let scale = self.scale();
        let rect = RECT {
            left: ((r.x * scale).floor() as i32 - 1).max(0),
            top: ((r.y * scale).floor() as i32 - 1).max(0),
            right: (r.right() * scale).ceil() as i32 + 1,
            bottom: ((r.bottom() * scale).ceil() as i32 + 1).min(self.chrome_px()),
        };
        if rect.right <= rect.left || rect.bottom <= rect.top {
            return;
        }
        // SAFETY: `rect` vive durante la llamada; la ventana es nuestra.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), Some(&rect), false) };
    }

    fn on_timer(&self) {
        let now = self.now();
        // Si el bucle de cuadros sincronizado lleva la cortina, el temporizador no la toca.
        let curtain_by_timer = self.curtain_active() && !self.curtain_loop.get();
        if curtain_by_timer {
            self.tick_curtain(now);
        }
        // Con la cortina en marcha, la interfaz de abajo está tapada o se repinta sola al
        // destaparse: no hace falta repintarla en cada cuadro.
        if !self.curtain_active() {
            self.invalidate_animated(now);
        }
        self.settle_timer(now);
    }

    /// Repinta lo que se mueve en este cuadro: el arco de cada pestaña que carga y la barra de
    /// carga (R2), y los elementos que se animan (resaltados, giros de los botones, marco del
    /// campo de dirección, indicador de la pestaña activa; auditoría del 2026-12-03, H2), cada
    /// uno con [`AREA_MARGIN`] de más. La franja entera solo con el desplazamiento de las
    /// pestañas o algo que no se pudo ubicar.
    fn invalidate_animated(&self, now: u64) {
        let layout = self.layout();
        let rects = {
            let model = self.model.borrow();
            let mut rects = animated_rects(
                &layout,
                &model.tabs,
                model.loading,
                self.animations_enabled(),
            );
            if model.anim.is_running(now) {
                match moving_rects(&layout, &model.anim, &model.tabs, now) {
                    Some(more) if !more.is_empty() => {
                        rects.extend(more.into_iter().map(|r| r.inflate(AREA_MARGIN)));
                    }
                    _ => rects.clear(),
                }
            }
            rects
        };
        if rects.is_empty() {
            self.invalidate_chrome();
            return;
        }
        for r in rects {
            self.invalidate_area(r);
        }
    }

    /// Trozos de la zona por repintar, en píxeles. Se lee antes de `BeginPaint`, que la vacía.
    /// Vacío si no se pudo leer: entonces se pinta todo.
    fn update_rects(&self) -> Vec<RECT> {
        // SAFETY: la región es propia y se borra antes de salir; el búfer de `GetRegionData`
        // tiene el tamaño que la misma función pidió y está alineado a 8 bytes.
        unsafe {
            let rgn = CreateRectRgn(0, 0, 0, 0);
            if rgn.is_invalid() {
                return Vec::new();
            }
            let kind = GetUpdateRgn(self.hwnd, rgn, false);
            let mut out = Vec::new();
            if kind == SIMPLEREGION || kind == COMPLEXREGION {
                let size = GetRegionData(rgn, 0, None) as usize;
                let header = std::mem::size_of::<RGNDATAHEADER>();
                if size >= header {
                    let mut buf = vec![0u64; size.div_ceil(8)];
                    let data = buf.as_mut_ptr().cast::<RGNDATA>();
                    if GetRegionData(rgn, size as u32, Some(data)) as usize == size {
                        let count = (*data).rdh.nCount as usize;
                        let first = buf.as_ptr().cast::<u8>().add(header).cast::<RECT>();
                        if header + count * std::mem::size_of::<RECT>() <= size {
                            out = (0..count).map(|i| first.add(i).read_unaligned()).collect();
                        }
                    }
                }
            }
            let _ = DeleteObject(HGDIOBJ(rgn.0));
            out
        }
    }

    /// Apaga el temporizador de animación si ya no hay nada que animar, o baja al periodo
    /// lento cuando solo queda el giro de carga.
    fn settle_timer(&self, now: u64) {
        if self.timer_ms.get() == 0 {
            return;
        }
        if !self.animating(now) {
            // SAFETY: ventana propia; apaga el único temporizador.
            let _ = unsafe { KillTimer(Some(self.hwnd), ANIM_TIMER_ID) };
            self.timer_ms.set(0);
        } else {
            self.ensure_timer();
        }
    }

    /// Un cuadro de la cortina: mueve las hojas, repinta lo destapado, espera a que el
    /// escritorio componga ese cuadro y pide el siguiente. Solo existe mientras dura la cortina.
    fn on_curtain_frame(&self) {
        if !self.curtain_loop.get() || !self.curtain_active() {
            return;
        }
        let now = self.now();
        self.tick_curtain(now);
        if !self.curtain_active() {
            self.curtain_loop.set(false);
            self.settle_timer(now);
            return;
        }
        // Lo destapado se pinta aquí: este bucle de mensajes propios no deja pasar `WM_PAINT`.
        // SAFETY: ventana propia.
        let _ = unsafe { UpdateWindow(self.hwnd) };
        let flush_start = Instant::now();
        // SAFETY: llamada sin punteros; bloquea como mucho un cuadro de pantalla. Así el
        // siguiente cuadro se calcula con el reloj posterior a la composición y salen parejos.
        let synced = unsafe { DwmFlush() }.is_ok();
        let waited = flush_start.elapsed();
        if curtain_frame_too_slow(waited) {
            // El escritorio no compone: no se deja el hilo de interfaz esperando. Se cierra
            // la cortina ya, con el tema final aplicado.
            log::warn!("cortina cortada: DwmFlush tardó {} ms", waited.as_millis());
            self.finish_curtain_now(now);
            return;
        }
        if !synced {
            // Sin composición del escritorio no hay a qué sincronizar: sigue el temporizador.
            self.curtain_loop.set(false);
            return;
        }
        // SAFETY: mensaje sin punteros a nuestra ventana.
        let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CURTAIN_FRAME, WPARAM(0), LPARAM(0)) };
    }

    /// Termina la cortina de golpe: aplica el tema final si faltaba y destruye las hojas.
    fn finish_curtain_now(&self, now: u64) {
        self.curtain_loop.set(false);
        let (target, applied) = match self.curtain.try_borrow() {
            Ok(slot) => match slot.as_ref() {
                Some(run) => (run.target, run.applied),
                None => return,
            },
            Err(_) => return,
        };
        if !applied {
            self.apply_theme(target);
        }
        let run = self.curtain.borrow_mut().take();
        if let Some(run) = run {
            for sheet in &run.sheets {
                // SAFETY: las ventanas de la cortina son nuestras; ya no están prestadas.
                let _ = unsafe { DestroyWindow(sheet.hwnd) };
            }
        }
        self.invalidate_chrome();
        self.settle_timer(now);
    }

    /// Cambia el elemento bajo el puntero y arranca los resaltados que correspondan.
    fn set_hover(&self, target: Target) {
        let now = self.now();
        let animate = self.animations_enabled();
        let (changed, old) = {
            let mut model = self.model.borrow_mut();
            let old = model.hover;
            let changed = old != target;
            model.hover = target;
            if changed {
                model.anim.retarget_hover(target, now, animate);
            }
            (changed, old)
        };
        if changed {
            self.arm_tip(target);
            // Solo el elemento que deja de estar resaltado y el que pasa a estarlo (H2).
            let areas: Vec<RectF> = {
                let layout = self.layout();
                [old, target]
                    .into_iter()
                    .filter_map(|t| layout.rect_of(hover_owner(t)))
                    .collect()
            };
            self.kick_areas(&areas);
        }
    }

    fn set_focus_anim(&self, focused: bool) {
        let now = self.now();
        let duration = if self.animations_enabled() {
            anim::HOVER_MS
        } else {
            0
        };
        self.model
            .borrow_mut()
            .anim
            .focus
            .set(if focused { 1.0 } else { 0.0 }, now, duration);
    }

    /// Pasa la interfaz al tema `theme` y avisa de forma diferida con `ThemeApplied`.
    fn apply_theme(&self, theme: Theme) {
        self.model.borrow_mut().theme = theme;
        apply_frame_theme(self.hwnd, theme);
        avisos::set_cue_theme(self.edit, theme);
        // SAFETY: control propio; el fondo se repinta con los colores del tema nuevo.
        let _ = unsafe { InvalidateRect(Some(self.edit), None, true) };
        self.invalidate_gate(true);
        self.kick();
        // SAFETY: mensaje sin punteros a nuestra ventana.
        let _ = unsafe {
            PostMessageW(
                Some(self.hwnd),
                WM_THEME_APPLIED,
                WPARAM(usize::from(theme == Theme::Dark)),
                LPARAM(0),
            )
        };
    }

    fn request_theme(&self, theme: Theme, animated: bool) {
        if self.curtain_active() || self.model.borrow().theme == theme {
            return;
        }
        // SAFETY: `IsWindowVisible` acepta cualquier manejador.
        let visible = unsafe { IsWindowVisible(self.hwnd) }.as_bool();
        if animated
            && should_animate_curtain(self.minimized.get(), visible, self.animations_enabled())
            && self.start_curtain(theme)
        {
            return;
        }
        self.apply_theme(theme);
    }

    /// Crea las dos hojas de la cortina y la deja en marcha. `false` si no se pudo crear.
    fn start_curtain(&self, theme: Theme) -> bool {
        let Some(left) = create_curtain_window(self.hwnd) else {
            return false;
        };
        let Some(right) = create_curtain_window(self.hwnd) else {
            // SAFETY: ventana propia recién creada.
            let _ = unsafe { DestroyWindow(left) };
            return false;
        };
        // Se decodifica ya el símbolo del tema nuevo: aún no se mueve nada y no se nota. Así
        // aplicar el tema, a mitad de la cortina, no frena los cuadros.
        if let Ok(slot) = self.renderer.try_borrow()
            && let Some(renderer) = slot.as_ref()
        {
            renderer.sync_symbol(theme);
        }
        // Los dibujos de las hojas se crean ya, antes de arrancar el reloj: crearlos al primer
        // cuadro visible frenaría el inicio del movimiento.
        let dpi = self.model.borrow().dpi;
        let make = |hwnd: HWND, side: curtain::Side| Sheet {
            hwnd,
            side,
            renderer: CurtainRenderer::new(hwnd, dpi, theme, side)
                .map_err(|err| log::error!("no se pudo crear el dibujo de la cortina: {err}"))
                .ok(),
        };
        let sheets = [
            make(left, curtain::Side::Left),
            make(right, curtain::Side::Right),
        ];
        let now = self.now();
        *self.curtain.borrow_mut() = Some(CurtainRun {
            sheets,
            start: now,
            target: theme,
            applied: false,
            frame: curtain::frame(0),
            drawn_logo: 0.0,
            frames: 0,
            last_frame: now,
            max_gap: 0,
        });
        self.sync_curtain(true);
        self.ensure_timer();
        self.curtain_loop.set(true);
        // SAFETY: mensaje sin punteros a nuestra ventana.
        let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CURTAIN_FRAME, WPARAM(0), LPARAM(0)) };
        true
    }

    /// Avanza la cortina: aplica el tema al cerrarse, mueve las hojas y las destruye al terminar.
    fn tick_curtain(&self, now: u64) {
        let (hwnds, target, applied, elapsed) = {
            let slot = self.curtain.borrow();
            let Some(run) = slot.as_ref() else { return };
            (
                [run.sheets[0].hwnd, run.sheets[1].hwnd],
                run.target,
                run.applied,
                now.saturating_sub(run.start),
            )
        };
        let frame = curtain::frame(elapsed);
        if frame.theme_due && !applied {
            if let Some(run) = self.curtain.borrow_mut().as_mut() {
                run.applied = true;
            }
            self.apply_theme(target);
        }
        if frame.phase == curtain::Phase::Done {
            let run = self.curtain.borrow_mut().take();
            if let Some(run) = &run {
                log::info!(
                    "cortina: {} cuadros en {} ms (intervalo máximo {} ms)",
                    run.frames,
                    elapsed,
                    run.max_gap
                );
            }
            drop(run);
            for hwnd in hwnds {
                // SAFETY: las ventanas de la cortina son nuestras; ya no están prestadas.
                let _ = unsafe { DestroyWindow(hwnd) };
            }
            self.invalidate_chrome();
            return;
        }
        let logo_changed = {
            let mut slot = self.curtain.borrow_mut();
            let Some(run) = slot.as_mut() else { return };
            run.frame = frame;
            run.frames += 1;
            run.max_gap = run.max_gap.max(now.saturating_sub(run.last_frame));
            run.last_frame = now;
            let changed = (run.drawn_logo - frame.logo).abs() > 0.002;
            if changed {
                run.drawn_logo = frame.logo;
            }
            changed
        };
        self.sync_curtain(logo_changed);
    }

    /// Mueve las hojas a su posición actual, encima de todo. Con `repaint` repinta su
    /// contenido (solo cambia mientras aparece el símbolo); si no, solo se mueven.
    fn sync_curtain(&self, repaint: bool) {
        let (hwnds, sheet) = {
            let Ok(slot) = self.curtain.try_borrow() else {
                return;
            };
            let Some(run) = slot.as_ref() else { return };
            ([run.sheets[0].hwnd, run.sheets[1].hwnd], run.frame.sheet)
        };
        let (width, height) = self.client_px();
        let (left, right) = curtain::sheet_windows(width, sheet);
        // Las dos hojas se mueven de una sola vez, para que nunca se vea una sin la otra.
        // SAFETY: ventanas propias; `HWND_TOP` las mantiene sobre el contenido web. Si el lote
        // falla, `EndDeferWindowPos` no se llama con un manejador inválido.
        unsafe {
            if let Ok(mut batch) = BeginDeferWindowPos(2) {
                for (hwnd, (x, w)) in hwnds.into_iter().zip([left, right]) {
                    match DeferWindowPos(
                        batch,
                        hwnd,
                        Some(HWND_TOP),
                        x,
                        0,
                        w,
                        height,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    ) {
                        Ok(next) => batch = next,
                        Err(_) => return,
                    }
                }
                let _ = EndDeferWindowPos(batch);
            }
        }
        for hwnd in hwnds {
            if repaint {
                // SAFETY: ventana propia.
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            // Pinta ya lo que quedó a la vista, antes de que el escritorio componga el cuadro.
            // SAFETY: ventana propia.
            let _ = unsafe { UpdateWindow(hwnd) };
        }
    }

    /// Dibuja la hoja `hwnd`.
    fn paint_curtain(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `ps` es válido y se empareja con `EndPaint`.
        let _hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
        let dpi = self.model.borrow().dpi;
        let mut lost = false;
        if let Ok(mut slot) = self.curtain.try_borrow_mut()
            && let Some(run) = slot.as_mut()
        {
            let (target, logo) = (run.target, run.frame.logo);
            if let Some(sheet) = run.sheets.iter_mut().find(|s| s.hwnd == hwnd) {
                if sheet.renderer.is_none() {
                    match CurtainRenderer::new(hwnd, dpi, target, sheet.side) {
                        Ok(r) => sheet.renderer = Some(r),
                        Err(err) => {
                            log::error!("no se pudo crear el dibujo de la cortina: {err}")
                        }
                    }
                }
                if let Some(renderer) = &sheet.renderer
                    && let Err(err) = renderer.draw(target, logo)
                {
                    if err.code() == D2DERR_RECREATE_TARGET {
                        lost = true;
                    } else {
                        log::error!("fallo al dibujar la cortina: {err}");
                    }
                    sheet.renderer = None;
                }
            }
        }
        // SAFETY: empareja el `BeginPaint` anterior.
        let _ = unsafe { EndPaint(hwnd, &ps) };
        if lost {
            // Se pide otro cuadro para recrear el dibujo de la hoja.
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn resize_curtain(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        if let Ok(mut slot) = self.curtain.try_borrow_mut()
            && let Some(run) = slot.as_mut()
            && let Some(sheet) = run.sheets.iter_mut().find(|s| s.hwnd == hwnd)
            && let Some(renderer) = &sheet.renderer
            && let Err(err) = renderer.resize(
                (rect.right - rect.left).max(1) as u32,
                (rect.bottom - rect.top).max(1) as u32,
            )
        {
            log::warn!("no se pudo ajustar el dibujo de la cortina: {err}");
            // Se suelta; el próximo cuadro lo recrea.
            sheet.renderer = None;
        }
    }

    fn scale(&self) -> f32 {
        self.model.borrow().dpi as f32 / 96.0
    }

    fn is_maximized(&self) -> bool {
        // SAFETY: consulta sin punteros sobre una ventana propia.
        unsafe { IsZoomed(self.hwnd) }.as_bool()
    }

    fn client_px(&self) -> (i32, i32) {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    /// La barra de marcadores se muestra ahora: la persona la quiere y no estorba el selector
    /// de persona ni la pantalla completa.
    fn bar_visible_now(&self) -> bool {
        !self.fullscreen.get() && !self.gate_on.get() && self.model.borrow().bar_visible
    }

    /// Alto en píxeles de la franja de interfaz (cero en pantalla completa). Con la barra de
    /// marcadores visible, suma su alto.
    fn chrome_px(&self) -> i32 {
        if self.fullscreen.get() {
            0
        } else {
            let mut dip = layout::CHROME_HEIGHT;
            if self.bar_visible_now() {
                dip += layout::BOOKMARKS_BAR_HEIGHT;
            }
            (dip * self.scale()).round() as i32
        }
    }

    fn layout(&self) -> Layout {
        let now = self.now();
        let (width, _) = self.client_px();
        let show_bar = self.bar_visible_now();
        let model = self.model.borrow();
        let active = active_index(&model);
        let metrics: Vec<layout::BookmarkMetric> = if show_bar {
            model
                .bookmarks
                .iter()
                .enumerate()
                .map(|(i, _)| layout::BookmarkMetric {
                    label_width: model.bk_widths.get(i).copied().unwrap_or(0.0),
                    // Todos llevan ícono: carpeta, ícono del sitio o, sin él, un globo.
                    has_icon: true,
                })
                .collect()
        } else {
            Vec::new()
        };
        let base = layout::compute_plan(
            width as f32 * 96.0 / model.dpi as f32,
            &plan_of(&model),
            active,
            model.anim.scroll.value(now),
            show_bar.then_some(metrics.as_slice()),
        );
        base.with_profile(model.profile_w)
            .with_downloads(self.downloads_ui.visible())
            .with_connection(avisos::connection_width(
                model.connection,
                model.connection_w,
            ))
    }

    /// Ancho del área cliente en DIP.
    fn width_dip(&self) -> f32 {
        let (width, _) = self.client_px();
        width as f32 * 96.0 / self.model.borrow().dpi as f32
    }

    /// Reacomoda la meta del desplazamiento tras cambiar el ancho de la ventana o la escala:
    /// la acota (sin hueco a la derecha) y deja la pestaña activa entera a la vista.
    fn normalize_scroll(&self) {
        let width = self.width_dip();
        let now = self.now();
        let mut model = self.model.borrow_mut();
        let plan = plan_of(&model);
        let base = model.anim.scroll.target();
        let to = match active_index(&model) {
            Some(index) => layout::reveal_scroll_plan(width, &plan, base, index),
            None => base.clamp(0.0, layout::max_scroll_plan(width, &plan)),
        };
        model.anim.scroll.set(to, now, 0);
    }

    /// Rueda sobre la barra de pestañas. `x` e `y` son coordenadas de pantalla. Devuelve
    /// `true` si el mensaje quedó atendido.
    fn on_wheel(&self, x: i32, y: i32, delta: i16, horizontal: bool) -> bool {
        if !horizontal && self.downloads_wheel(delta) {
            return true;
        }
        if self.fullscreen.get() || self.gate_on.get() {
            return false;
        }
        let mut point = POINT { x, y };
        // SAFETY: ventana propia; `point` es válido durante la llamada.
        if !unsafe { ScreenToClient(self.hwnd, &mut point) }.as_bool() {
            return false;
        }
        let scale = self.scale();
        if point.y < 0 || point.y as f32 / scale >= layout::TAB_BAR_HEIGHT {
            return false;
        }
        let width = self.width_dip();
        let now = self.now();
        let changed = {
            let mut model = self.model.borrow_mut();
            let plan = plan_of(&model);
            let max = layout::max_scroll_plan(width, &plan);
            if max > 0.0 {
                let steps = f32::from(delta) / WHEEL_DELTA;
                // Rueda hacia arriba (delta positivo) lleva al inicio; la horizontal, al revés.
                let sign = if horizontal { 1.0 } else { -1.0 };
                let base = model.anim.scroll.value(now).clamp(0.0, max);
                let next =
                    (base + sign * steps * layout::scroll_step_plan(width, &plan)).clamp(0.0, max);
                model.anim.scroll.set(next, now, 0);
                (next - base).abs() > f32::EPSILON
            } else {
                false
            }
        };
        if changed {
            // Lo que hay bajo el puntero cambió de pestaña sin que el ratón se moviera.
            let target = self.hit(point.x, point.y);
            self.set_hover(target);
            self.kick();
        }
        true
    }

    fn content_rect(&self) -> Rect {
        let (width, height) = self.client_px();
        let chrome = self.chrome_px();
        Rect {
            x: 0,
            y: chrome,
            width: width.max(0),
            height: (height - chrome).max(0),
        }
    }

    /// Emite `ContentRectChanged` si el rectángulo de contenido cambió desde el último aviso.
    fn update_content_rect(&self) {
        // Con el selector de persona no hay contenido web: el cambio se avisa al ocultarlo.
        if self.gate_on.get() {
            return;
        }
        let rect = self.content_rect();
        if rect != self.last_content.get() {
            self.last_content.set(rect);
            self.place_interfaz();
            self.emit(ShellEvent::ContentRectChanged(rect));
        }
    }

    /// Trae la ventana al frente (restaurada si estaba minimizada). Solo cuando otra instancia
    /// le cedió el primer plano: si no, Windows lo negaría o quitaría el foco sin que la
    /// persona lo pidiera.
    /// Vuelve a mostrar la ventana si quedó oculta sin cerrarse. TECNO NAV nunca oculta su
    /// ventana principal a propósito: oculta, la persona pierde sus pestañas de vista sin que el
    /// proceso termine.
    fn reveal_if_hidden(&self) {
        // SAFETY: llamadas sin punteros sobre nuestra ventana.
        unsafe {
            if !IsWindowVisible(self.hwnd).as_bool() {
                log::warn!("la ventana estaba oculta sin cerrarse: se muestra de nuevo");
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    fn bring_to_front(&self) {
        // Una ventana que no está en ningún monitor (las pruebas la abren fuera de la pantalla)
        // nunca se trae al frente: le quitaría el foco a quien trabaja sin mostrarle nada.
        // Minimizada cuenta la posición que tenía antes.
        // SAFETY: llamada sin punteros sobre nuestra ventana.
        if unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONULL) }.is_invalid() {
            return;
        }
        // Primero el primer plano: si Windows lo niega (quien envía no lo tenía), la ventana
        // tampoco se restaura. Así nadie puede sacarla de minimizada sin que la persona actúe.
        // SAFETY: llamadas sin punteros sobre nuestra ventana.
        unsafe {
            if SetForegroundWindow(self.hwnd).as_bool() && IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
        }
    }

    fn emit(&self, event: ShellEvent) {
        if self.gate_on.get() && gate_blocks(&event) {
            return;
        }
        // Si el manejador ya se está ejecutando (reentrada), el evento anidado se encola y lo
        // entrega, en orden, quien ya está entregando, antes de devolver.
        if !self.events.borrow_mut().push(event) {
            return;
        }
        loop {
            // El préstamo de la cola se suelta antes de llamar al manejador.
            let next = self.events.borrow_mut().pop();
            let Some(event) = next else { break };
            if let Ok(mut slot) = self.on_event.try_borrow_mut()
                && let Some(handler) = slot.as_mut()
            {
                handler(event);
            }
        }
    }

    fn invalidate_chrome(&self) {
        let (width, _) = self.client_px();
        let rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: self.chrome_px(),
        };
        // SAFETY: `rect` vive durante la llamada; la ventana es nuestra.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), Some(&rect), false) };
    }

    /// Crea el destino de dibujo si todavía no existe (para medir texto antes del primer
    /// cuadro).
    fn ensure_renderer(&self) {
        let mut slot = self.renderer.borrow_mut();
        if slot.is_none() {
            let dpi = self.model.borrow().dpi;
            match Renderer::new(self.hwnd, dpi, self.chrome_px().max(1) as u32) {
                Ok(r) => *slot = Some(r),
                Err(err) => {
                    log::warn!("no se pudo crear el destino para medir los marcadores: {err}");
                }
            }
        }
    }

    /// Guarda los marcadores de la barra y mide el ancho de cada texto.
    fn set_bookmarks(&self, items: Vec<BookmarkBarItem>) {
        // Un renombrado en curso ya no corresponde a esta lista.
        if self.renaming() {
            self.finish_bookmark_rename(false);
        }
        self.ensure_renderer();
        let widths: Vec<f32> = {
            let slot = self.renderer.borrow();
            items
                .iter()
                .map(|b| match slot.as_ref() {
                    Some(r) => r.measure_label(&b.title),
                    None => b.title.chars().count() as f32 * 7.0,
                })
                .collect()
        };
        let favicons: Vec<Option<Rc<[u8]>>> = items
            .iter()
            .map(|b| b.favicon.as_ref().map(|v| Rc::from(v.as_slice())))
            .collect();
        {
            let mut model = self.model.borrow_mut();
            model.bookmarks = items;
            model.bk_widths = widths;
            model.bk_favicons = favicons;
            model.starred = is_starred(&model);
        }
        self.invalidate_chrome();
    }

    /// La página activa que la estrella guarda; recalcula si ya está guardada.
    fn set_bookmark_page(&self, page: Option<(String, String)>) {
        let changed = {
            let mut model = self.model.borrow_mut();
            if model.bk_page == page {
                return;
            }
            let before = (model.bk_page.is_some(), model.starred);
            model.bk_page = page;
            model.starred = is_starred(&model);
            before != (model.bk_page.is_some(), model.starred)
        };
        if changed {
            self.invalidate_chrome();
        }
    }

    /// Estrella o Ctrl+D: si la página no está guardada, pide nombre y carpeta y la guarda;
    /// si ya lo está, permite cambiar nombre, dirección o carpeta, o quitarla.
    fn on_star(&self) {
        let (page, tree) = {
            let model = self.model.borrow();
            (model.bk_page.clone(), model.bookmarks.clone())
        };
        let Some((url, title)) = page else {
            return;
        };
        let folders = folder_options(&tree);
        let choice = |selected: usize| Choice {
            label: "Carpeta",
            options: folders
                .iter()
                .map(|(_, name, depth)| (name.clone(), *depth))
                .collect(),
            selected,
        };
        match find_link(&tree, &url, None) {
            None => {
                let outcome = self.prompt_full(Prompt {
                    message: None,
                    title: "Agregar marcador".into(),
                    fields: vec![Field {
                        label: "Nombre",
                        value: title,
                    }],
                    choice: Some(choice(0)),
                    extra: None,
                    confirm: "Guardar",
                });
                if let Outcome::Saved { values, choice } = outcome {
                    let parent = folders.get(choice).and_then(|(id, _, _)| *id);
                    self.emit(ShellEvent::BookmarkAddCurrentRequested {
                        parent,
                        index: usize::MAX,
                        title: values.into_iter().next(),
                    });
                }
            }
            Some((item, parent)) => {
                let selected = folders
                    .iter()
                    .position(|(id, _, _)| *id == parent)
                    .unwrap_or(0);
                let outcome = self.prompt_full(Prompt {
                    message: None,
                    title: "Editar marcador".into(),
                    fields: vec![
                        Field {
                            label: "Nombre",
                            value: item.title.clone(),
                        },
                        Field {
                            label: "Dirección",
                            value: item.url.clone().unwrap_or_default(),
                        },
                    ],
                    choice: Some(choice(selected)),
                    extra: Some("Borrar"),
                    confirm: "Guardar",
                });
                match outcome {
                    Outcome::Saved { values, choice } => {
                        let mut values = values.into_iter();
                        if let (Some(new_title), Some(new_url)) = (values.next(), values.next())
                            && (new_title != item.title || Some(&new_url) != item.url.as_ref())
                        {
                            self.emit(ShellEvent::BookmarkEdited {
                                id: item.id,
                                title: new_title,
                                url: Some(new_url),
                            });
                        }
                        let target = folders.get(choice).and_then(|(id, _, _)| *id);
                        if choice != selected {
                            self.emit(ShellEvent::BookmarkMoved {
                                id: item.id,
                                parent: target,
                                index: usize::MAX,
                            });
                        }
                    }
                    Outcome::Extra => self.emit(ShellEvent::BookmarkRemoveRequested(item.id)),
                    Outcome::Cancelled => {}
                }
            }
        }
    }

    /// "Guardar todas las pestañas": pide nombre y carpeta de la carpeta nueva.
    fn ask_save_tabs(&self, parent: Option<i64>) {
        let tree = self.model.borrow().bookmarks.clone();
        let folders = folder_options(&tree);
        let selected = folders
            .iter()
            .position(|(id, _, _)| *id == parent)
            .unwrap_or(0);
        let outcome = self.prompt_full(Prompt {
            message: None,
            title: "Guardar todas las pestañas".into(),
            fields: vec![Field {
                label: "Nombre de la carpeta",
                value: "Pestañas guardadas".into(),
            }],
            choice: Some(Choice {
                label: "Dentro de",
                options: folders
                    .iter()
                    .map(|(_, name, depth)| (name.clone(), *depth))
                    .collect(),
                selected,
            }),
            extra: None,
            confirm: "Guardar",
        });
        if let Outcome::Saved { values, choice } = outcome
            && let Some(title) = values.into_iter().next()
        {
            let parent = folders.get(choice).and_then(|(id, _, _)| *id);
            self.emit(ShellEvent::BookmarkSaveTabsRequested { parent, title });
        }
    }

    /// Muestra u oculta la barra; si cambia, reacomoda el contenido web y repinta.
    fn set_bar_visible(&self, visible: bool) {
        let changed = {
            let mut model = self.model.borrow_mut();
            let changed = model.bar_visible != visible;
            model.bar_visible = visible;
            changed
        };
        if changed {
            if !visible && self.renaming() {
                self.finish_bookmark_rename(false);
            }
            self.update_content_rect();
            self.invalidate_chrome();
        }
    }

    /// Menú de una carpeta de la barra en la posición `index`. Lo elegido se avisa con eventos.
    fn open_bookmark_folder(&self, index: usize) {
        self.run_bar_menus(BarMenu::Folder(index));
    }

    /// Menú de desborde (los marcadores que no caben).
    fn open_bookmark_overflow(&self) {
        self.run_bar_menus(BarMenu::Overflow);
    }

    /// Contenido actual de un menú de la barra: los marcadores, su carpeta, la posición del
    /// primero y dónde se abre.
    #[allow(clippy::type_complexity)]
    fn bar_menu_items(
        &self,
        menu: BarMenu,
    ) -> Option<(Vec<BookmarkBarItem>, Option<i64>, usize, Option<RectF>)> {
        let layout = self.layout();
        let model = self.model.borrow();
        match menu {
            BarMenu::Folder(i) => match model.bookmarks.get(i) {
                Some(item) if item.url.is_none() => Some((
                    item.children.clone(),
                    Some(item.id),
                    0,
                    layout.bookmarks.get(i).map(|g| g.rect),
                )),
                _ => None,
            },
            BarMenu::Overflow => Some((
                model
                    .bookmarks
                    .iter()
                    .skip(layout.bookmarks.len())
                    .cloned()
                    .collect(),
                None,
                layout.bookmarks.len(),
                layout.bookmarks_overflow,
            )),
        }
    }

    /// Abre el menú de una carpeta de la barra (o el de desborde). Mientras está abierto, pasar
    /// el puntero por otra carpeta de la barra abre la de ella, como en los demás navegadores.
    /// El clic derecho abre su menú encima; si lo que se hizo no necesita cerrar la lista, la
    /// lista sigue abierta y al día.
    fn run_bar_menus(&self, first: BarMenu) {
        let mut current = first;
        // Tope de cambios seguidos: cada uno exige mover el puntero, nunca se llega en uso real.
        for _ in 0..256 {
            let layout = self.layout();
            let Some((items, parent, start, anchor)) = self.bar_menu_items(current) else {
                return;
            };
            // Zonas de paso: las demás carpetas a la vista y el desborde.
            let mut zones = Vec::new();
            let mut zone_menus = Vec::new();
            {
                let model = self.model.borrow();
                for (i, geo) in layout.bookmarks.iter().enumerate() {
                    let folder = model.bookmarks.get(i).is_some_and(|b| b.url.is_none());
                    if folder && current != BarMenu::Folder(i) {
                        zones.push(self.screen_rect(geo.rect));
                        zone_menus.push(BarMenu::Folder(i));
                    }
                }
            }
            if let Some(ov) = layout.bookmarks_overflow
                && current != BarMenu::Overflow
            {
                zones.push(self.screen_rect(ov));
                zone_menus.push(BarMenu::Overflow);
            }
            // La carpeta abierta queda resaltada mientras dura su menú.
            self.set_hover(match current {
                BarMenu::Folder(i) => Target::Bookmark(i),
                BarMenu::Overflow => Target::BookmarkOverflow,
            });
            let refs: RefCell<Vec<BarRef>> = RefCell::new(Vec::new());
            let fill = |items: &[BookmarkBarItem], parent: Option<i64>, start: usize| {
                let mut refs = refs.borrow_mut();
                refs.clear();
                let mut entries = bookmark_entries(items, parent, start, &mut refs, 0);
                if entries.is_empty() {
                    entries.push(empty_folder_entry());
                }
                entries
            };
            let find = |command: usize| {
                command
                    .checked_sub(1)
                    .and_then(|i| refs.borrow().get(i).cloned())
            };
            let entries = fill(&items, parent, start);
            let anchor = anchor.unwrap_or(RectF::new(
                layout::BOOKMARK_BAR_LEFT,
                layout::CHROME_HEIGHT,
                0.0,
                layout::BOOKMARKS_BAR_HEIGHT,
            ));
            // Orden del clic derecho que necesita la lista cerrada (diálogos, abrir, otra vista).
            let mut later: Option<(BarTarget, usize, Vec<Option<i64>>)> = None;
            let tracked = {
                let mut on_right = |pick: Pick| {
                    let Some(r) = find(pick.command) else {
                        return Nested::Keep;
                    };
                    let target = BarTarget::Item { r, bar_index: None };
                    let Some((command, destinations)) =
                        self.ask_bookmark_command(&target, cursor_pos())
                    else {
                        return Nested::Keep;
                    };
                    if !self.edit_in_open_menu(&target, command, &destinations) {
                        later = Some((target, command, destinations));
                        return Nested::Close;
                    }
                    match self.bar_menu_items(current) {
                        Some((items, parent, start, _)) => {
                            Nested::Reload(fill(&items, parent, start))
                        }
                        None => Nested::Close,
                    }
                };
                self.track_menu_zones(entries, self.screen_rect(anchor), zones, &mut on_right)
            };
            if let Some((target, command, destinations)) = later {
                // Quitar una carpeta con contenido pregunta primero; después se vuelve a la lista.
                let reopen = command == MENU_BK_REMOVE;
                if !reopen {
                    self.set_hover(Target::None);
                }
                self.run_bookmark_command(&target, command, &destinations);
                if reopen {
                    continue;
                }
                return;
            }
            match tracked {
                Tracked::Switch(k) => match zone_menus.get(k) {
                    Some(&next) => current = next,
                    None => break,
                },
                Tracked::Drag(command) => {
                    self.set_hover(Target::None);
                    if let Some(r) = find(command) {
                        self.start_menu_drag(&r);
                    }
                    return;
                }
                Tracked::Picked(pick) => {
                    self.set_hover(Target::None);
                    if let Some(r) = find(pick.command) {
                        self.on_bar_pick(r, pick);
                    }
                    return;
                }
                Tracked::Closed => break,
            }
        }
        self.set_hover(Target::None);
    }

    /// Hace, con la lista de la carpeta abierta, lo que no la necesita cerrada: eliminar (un
    /// enlace o una carpeta vacía) y mover. Devuelve `false` si la orden es otra. La barra se
    /// pone al día aquí mismo; la base confirma después por su camino.
    fn edit_in_open_menu(
        &self,
        target: &BarTarget,
        command: usize,
        destinations: &[Option<i64>],
    ) -> bool {
        let BarTarget::Item { r, .. } = target else {
            return false;
        };
        let item = &r.item;
        if command == MENU_BK_REMOVE {
            if item.url.is_none() && !item.children.is_empty() {
                return false;
            }
            self.remove_bookmark_now(item);
            return true;
        }
        let Some(&parent) = command
            .checked_sub(MENU_BK_MOVE_BASE)
            .and_then(|k| destinations.get(k))
        else {
            return false;
        };
        self.emit(ShellEvent::BookmarkMoved {
            id: item.id,
            parent,
            index: usize::MAX,
        });
        let mut items = self.model.borrow().bookmarks.clone();
        if let Some(moved) = take_bookmark(&mut items, item.id) {
            match parent.map(|id| find_folder(&mut items, id)) {
                None => items.push(moved),
                Some(Some(folder)) => folder.children.push(moved),
                Some(None) => {}
            }
            self.set_bookmarks(items);
        }
        true
    }

    /// Pide quitar un marcador y lo saca de la barra sin esperar a la base.
    fn remove_bookmark_now(&self, item: &BookmarkBarItem) {
        self.emit(ShellEvent::BookmarkRemoveRequested(item.id));
        let mut items = self.model.borrow().bookmarks.clone();
        if take_bookmark(&mut items, item.id).is_some() {
            self.set_bookmarks(items);
        }
    }

    /// Lo elegido en un menú de carpeta (el clic derecho se atiende con el menú abierto).
    fn on_bar_pick(&self, r: BarRef, pick: Pick) {
        match (pick.button, r.item.url.clone()) {
            (Button::Right, _) => {}
            (Button::Middle, Some(url)) => self.emit(ShellEvent::BookmarkOpenInBackground(url)),
            (Button::Left, Some(url)) if pick.ctrl => {
                self.emit(ShellEvent::BookmarkOpenInBackground(url));
            }
            (Button::Left, Some(url)) => self.emit(ShellEvent::BookmarkActivated(url)),
            (Button::Middle, None) => self.open_all(&r.item),
            (Button::Left, None) => {}
        }
    }

    /// Abre los enlaces directos de la carpeta en pestañas de fondo; si son muchos, pregunta.
    fn open_all(&self, folder: &BookmarkBarItem) {
        let urls = direct_links(folder);
        if urls.is_empty() {
            return;
        }
        if urls.len() >= OPEN_ALL_CONFIRM {
            let text = format!(
                "¿Abrir los {} marcadores de «{}» en pestañas nuevas?",
                urls.len(),
                folder.title
            );
            if !self.confirm("Abrir todos", text, "Abrir") {
                return;
            }
        }
        self.emit(ShellEvent::BookmarkOpenAll(urls));
    }

    /// Rectángulo del área de cliente (en DIP) pasado a píxeles de pantalla.
    fn screen_rect(&self, r: RectF) -> RECT {
        let scale = self.scale();
        let mut a = POINT {
            x: (r.x * scale).round() as i32,
            y: (r.y * scale).round() as i32,
        };
        let mut b = POINT {
            x: (r.right() * scale).round() as i32,
            y: (r.bottom() * scale).round() as i32,
        };
        // SAFETY: ventana propia; los puntos son destinos válidos durante cada llamada.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut a);
            let _ = ClientToScreen(self.hwnd, &mut b);
        }
        RECT {
            left: a.x,
            top: a.y,
            right: b.x,
            bottom: b.y,
        }
    }

    /// Abre el menú propio con el tema de la ventana y espera la elección.
    fn track_menu(
        &self,
        entries: Vec<MenuEntry>,
        anchor: RECT,
        align: menu::Align,
    ) -> Option<usize> {
        self.track_menu_pick(entries, anchor, align)
            .map(|pick| pick.command)
    }

    /// Igual que [`Self::track_menu`], con el botón usado y la tecla Ctrl.
    fn track_menu_pick(
        &self,
        entries: Vec<MenuEntry>,
        anchor: RECT,
        align: menu::Align,
    ) -> Option<Pick> {
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        self.hide_tip();
        self.hide_suggestions();
        self.hide_shield_panel();
        menu::track_pick(self.hwnd, entries, anchor, align, dpi, theme)
    }

    /// Diálogo propio con el tema de la ventana: el texto de cada campo, o `None` si se
    /// canceló.
    fn prompt(&self, title: &str, fields: Vec<Field>) -> Option<Vec<String>> {
        match self.prompt_full(Prompt::fields(title, fields)) {
            Outcome::Saved { values, .. } => Some(values),
            Outcome::Extra | Outcome::Cancelled => None,
        }
    }

    /// Confirmación con el diálogo propio: `true` si se eligió el botón principal.
    fn confirm(&self, title: &str, message: String, action: &'static str) -> bool {
        matches!(
            self.prompt_full(Prompt::confirmation(title, message, action)),
            Outcome::Saved { .. }
        )
    }

    /// Diálogo propio completo (selector de carpeta, botón extra).
    fn prompt_full(&self, request: Prompt) -> Outcome {
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        self.hide_suggestions();
        self.hide_shield_panel();
        dialog::prompt(self.hwnd, request, dpi, theme)
    }

    /// Menú de carpeta con zonas de paso a otras carpetas de la barra.
    fn track_menu_zones(
        &self,
        entries: Vec<MenuEntry>,
        anchor: RECT,
        zones: Vec<RECT>,
        on_right: &mut dyn FnMut(Pick) -> Nested,
    ) -> Tracked {
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        self.hide_suggestions();
        self.hide_shield_panel();
        menu::track_zones(
            self.hwnd,
            entries,
            anchor,
            menu::Align::Left,
            dpi,
            theme,
            zones,
            true,
            Some(on_right),
        )
    }

    /// Clic derecho en la barra de marcadores: menú del marcador bajo el puntero, o el de la
    /// barra si se hizo en el hueco vacío.
    fn on_right_up(&self, x_px: i32, y_px: i32) {
        self.hide_tip();
        if self.fullscreen.get() || self.gate_on.get() {
            return;
        }
        let mut origin = POINT { x: x_px, y: y_px };
        // SAFETY: ventana propia; `origin` válido durante la llamada.
        let _ = unsafe { ClientToScreen(self.hwnd, &mut origin) };
        let target = match self.hit(x_px, y_px) {
            Target::Bookmark(i) => {
                let item = self.model.borrow().bookmarks.get(i).cloned();
                let Some(item) = item else {
                    return;
                };
                BarTarget::Item {
                    r: BarRef {
                        item,
                        parent: None,
                        index: i,
                    },
                    bar_index: Some(i),
                }
            }
            Target::None | Target::BookmarkOverflow if self.in_bookmarks_bar(x_px, y_px) => {
                BarTarget::Empty
            }
            Target::Tab(i) | Target::TabClose(i) | Target::TabAudio(i) => {
                self.show_tab_context_menu(i, origin);
                return;
            }
            Target::GroupLabel(i) => {
                self.show_group_context_menu(i, origin);
                return;
            }
            _ => return,
        };
        self.show_bookmark_context_menu(target, origin);
    }

    /// Menú de clic derecho de una pestaña, como el de Chrome y Brave: nueva a la derecha,
    /// recargar, duplicar, fijar, silenciar, cerrar (esta, otras, las de la derecha) y reabrir
    /// la última cerrada. "Silenciar pestaña" está siempre, también cuando la bocina no
    /// aparece (una pestaña fijada no la muestra, y hay sonidos que el motor no marca como
    /// audio de la página). Solo avisa lo pedido con eventos; quien integra decide qué hacer.
    fn show_tab_context_menu(&self, index: usize, at: POINT) {
        let (id, pinned, muted, can_reopen, own_group, groups, palette) = {
            let model = self.model.borrow();
            let Some(tab) = model.tabs.get(index) else {
                return;
            };
            (
                tab.id,
                tab.pinned,
                tab.audio == TabAudio::Muted,
                model.can_reopen,
                tab.group,
                model.groups.clone(),
                model.group_palette.clone(),
            )
        };
        let (pin_label, mute_label) = tab_menu_labels(pinned, muted);
        let mut entries = vec![
            MenuEntry::item("Nueva pestaña a la derecha", MENU_TAB_NEW_RIGHT),
            MenuEntry::item("Recargar", MENU_TAB_RELOAD),
            MenuEntry::item("Duplicar", MENU_TAB_DUPLICATE),
            MenuEntry::item(pin_label, MENU_TAB_PIN),
            MenuEntry::item(mute_label, MENU_TAB_MUTE),
            MenuEntry::Separator,
            MenuEntry::item("Cerrar", MENU_TAB_CLOSE),
            MenuEntry::item("Cerrar otras pestañas", MENU_TAB_CLOSE_OTHERS),
            MenuEntry::item("Cerrar las pestañas de la derecha", MENU_TAB_CLOSE_RIGHT),
            MenuEntry::Separator,
            MenuEntry::item("Reabrir pestaña cerrada", MENU_TAB_REOPEN).with_enabled(can_reopen),
        ];
        // Una pestaña fijada no se agrupa.
        let targets: Vec<&GroupItem> = groups
            .iter()
            .filter(|g| Some(g.id) != own_group && !pinned)
            .collect();
        if !pinned {
            entries.insert(5, MenuEntry::Separator);
            entries.insert(
                6,
                MenuEntry::item("Agregar a un grupo nuevo", MENU_TAB_GROUP_NEW),
            );
            let mut at = 7;
            if !targets.is_empty() {
                let children = targets
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        MenuEntry::item(group_menu_label(g, &palette), MENU_TAB_GROUP_BASE + i)
                    })
                    .collect();
                entries.insert(
                    at,
                    MenuEntry::Submenu {
                        label: "Agregar al grupo".into(),
                        icon: MenuIcon::None,
                        command: 0,
                        children,
                    },
                );
                at += 1;
            }
            if own_group.is_some() {
                entries.insert(
                    at,
                    MenuEntry::item("Quitar del grupo", MENU_TAB_GROUP_REMOVE),
                );
            }
        }
        // Justo después de "Silenciar", antes de la primera línea de separación.
        entries.insert(
            5,
            MenuEntry::item("Mover a una ventana nueva", MENU_TAB_MOVE_WINDOW),
        );
        let anchor = RECT {
            left: at.x,
            top: at.y,
            right: at.x,
            bottom: at.y,
        };
        match self.track_menu(entries, anchor, menu::Align::Left) {
            Some(MENU_TAB_MOVE_WINDOW) => self.emit(ShellEvent::TabMoveToNewWindowRequested(id)),
            Some(MENU_TAB_NEW_RIGHT) => self.emit(ShellEvent::TabNewRightRequested(id)),
            Some(MENU_TAB_RELOAD) => self.emit(ShellEvent::TabReloadRequested(id)),
            Some(MENU_TAB_DUPLICATE) => self.emit(ShellEvent::TabDuplicateRequested(id)),
            Some(MENU_TAB_PIN) => self.emit(ShellEvent::TabPinRequested {
                id,
                pinned: !pinned,
            }),
            Some(MENU_TAB_MUTE) => self.emit(ShellEvent::TabMuteToggled(id)),
            Some(MENU_TAB_CLOSE) => self.emit(ShellEvent::TabCloseRequested(id)),
            Some(MENU_TAB_CLOSE_OTHERS) => self.emit(ShellEvent::TabCloseOthersRequested(id)),
            Some(MENU_TAB_CLOSE_RIGHT) => self.emit(ShellEvent::TabCloseRightRequested(id)),
            Some(MENU_TAB_REOPEN) => self.emit(ShellEvent::ReopenClosedTabRequested),
            Some(MENU_TAB_GROUP_NEW) => self.emit(ShellEvent::TabNewGroupRequested(id)),
            Some(MENU_TAB_GROUP_REMOVE) => self.emit(ShellEvent::TabRemoveFromGroupRequested(id)),
            Some(command) if command >= MENU_TAB_GROUP_BASE => {
                if let Some(group) = targets.get(command - MENU_TAB_GROUP_BASE) {
                    self.emit(ShellEvent::TabAddToGroupRequested {
                        id,
                        group: group.id,
                    });
                }
            }
            _ => {}
        }
    }

    /// Menú de clic derecho de la etiqueta de un grupo: nombre, color (con el actual marcado),
    /// nueva pestaña en el grupo, desagrupar y cerrar el grupo. Solo avisa con eventos.
    fn show_group_context_menu(&self, label: usize, at: POINT) {
        let Some(id) = self.layout().labels.get(label).map(|l| l.id) else {
            return;
        };
        let (group, palette, theme) = {
            let model = self.model.borrow();
            (
                model.groups.iter().find(|g| g.id == id).cloned(),
                model.group_palette.clone(),
                model.theme,
            )
        };
        let Some(group) = group else {
            return;
        };
        let mut entries = vec![
            MenuEntry::item("Cambiar el nombre…", MENU_GROUP_RENAME),
            MenuEntry::Separator,
            MenuEntry::Header("Color".into()),
        ];
        for (i, color) in palette.iter().enumerate() {
            let swatch = match theme {
                Theme::Light => color.rgb,
                Theme::Dark => color.rgb_night,
            };
            entries.push(
                MenuEntry::item(color.name.clone(), MENU_GROUP_COLOR_BASE + i)
                    .with_icon(MenuIcon::Swatch(swatch))
                    .with_checked(i == group.color),
            );
        }
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::item(
            "Nueva pestaña en el grupo",
            MENU_GROUP_NEW_TAB,
        ));
        entries.push(MenuEntry::item("Desagrupar", MENU_GROUP_UNGROUP));
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::item("Cerrar el grupo", MENU_GROUP_CLOSE));
        let anchor = RECT {
            left: at.x,
            top: at.y,
            right: at.x,
            bottom: at.y,
        };
        match self.track_menu(entries, anchor, menu::Align::Left) {
            Some(MENU_GROUP_RENAME) => {
                if let Some(name) = self.prompt_group_name(&group.name) {
                    self.emit(ShellEvent::GroupRenameRequested { group: id, name });
                }
            }
            Some(MENU_GROUP_NEW_TAB) => self.emit(ShellEvent::GroupNewTabRequested(id)),
            Some(MENU_GROUP_UNGROUP) => self.emit(ShellEvent::GroupUngroupRequested(id)),
            Some(MENU_GROUP_CLOSE) => self.emit(ShellEvent::GroupCloseRequested(id)),
            Some(command)
                if (MENU_GROUP_COLOR_BASE..MENU_GROUP_COLOR_BASE + palette.len())
                    .contains(&command) =>
            {
                self.emit(ShellEvent::GroupColorRequested {
                    group: id,
                    color: command - MENU_GROUP_COLOR_BASE,
                });
            }
            _ => {}
        }
    }

    /// Diálogo del nombre de un grupo con el texto actual. `None` si se canceló; vacío quita
    /// el nombre.
    fn prompt_group_name(&self, current: &str) -> Option<String> {
        let values = self.prompt(
            "Nombre del grupo",
            vec![Field {
                label: "Nombre",
                value: current.to_owned(),
            }],
        )?;
        values.into_iter().next().map(|v| v.trim().to_owned())
    }

    /// El punto (píxeles del área de cliente) cae en la barra de marcadores.
    fn in_bookmarks_bar(&self, x_px: i32, y_px: i32) -> bool {
        let scale = self.scale();
        self.layout()
            .bookmarks_bar
            .is_some_and(|bar| bar.contains(x_px as f32 / scale, y_px as f32 / scale))
    }

    /// Menú de clic derecho de la barra de marcadores (como el de Brave): abrir, editar, mover,
    /// eliminar, agregar aquí, ordenar, administrador y ocultar la barra.
    fn show_bookmark_context_menu(&self, target: BarTarget, at: POINT) {
        if let Some((command, destinations)) = self.ask_bookmark_command(&target, at) {
            self.run_bookmark_command(&target, command, &destinations);
        }
    }

    /// Muestra el menú de clic derecho y devuelve la orden elegida, con los destinos de «Mover
    /// a» en el orden de sus órdenes.
    fn ask_bookmark_command(
        &self,
        target: &BarTarget,
        at: POINT,
    ) -> Option<(usize, Vec<Option<i64>>)> {
        let mut entries = Vec::new();
        let mut destinations: Vec<Option<i64>> = Vec::new();
        if let BarTarget::Item { r, .. } = target {
            if r.item.url.is_some() {
                entries.push(MenuEntry::item(
                    "Abrir en una pestaña nueva",
                    MENU_BK_OPEN_NEW,
                ));
                entries.push(MenuEntry::item(
                    "Abrir en otra pestaña sin salir de esta",
                    MENU_BK_OPEN_BG,
                ));
                entries.push(MenuEntry::Separator);
                entries.push(MenuEntry::item("Editar…", MENU_BK_EDIT));
            } else {
                let links = direct_links(&r.item).len();
                entries.push(
                    MenuEntry::item(format!("Abrir todos ({links})"), MENU_BK_OPEN_ALL)
                        .with_enabled(links > 0),
                );
                entries.push(MenuEntry::Separator);
                entries.push(MenuEntry::item("Cambiar el nombre…", MENU_BK_EDIT));
                entries.push(MenuEntry::item("Ordenar por nombre", MENU_BK_SORT));
            }
            destinations.push(None);
            let mut moves = vec![
                MenuEntry::item("Barra de marcadores", MENU_BK_MOVE_BASE)
                    .with_icon(MenuIcon::Folder),
            ];
            let tree = self.model.borrow().bookmarks.clone();
            moves.extend(folder_targets(&tree, r.item.id, &mut destinations, 0));
            entries.push(MenuEntry::Submenu {
                label: "Mover a".into(),
                icon: MenuIcon::None,
                command: 0,
                children: moves,
            });
            entries.push(MenuEntry::item("Borrar", MENU_BK_REMOVE));
            entries.push(MenuEntry::Separator);
        }
        let has_page = self.model.borrow().bk_page.is_some();
        entries.push(
            MenuEntry::item("Agregar esta página aquí", MENU_BK_ADD_PAGE).with_enabled(has_page),
        );
        entries.push(MenuEntry::item("Agregar carpeta…", MENU_BK_ADD_FOLDER));
        entries.push(MenuEntry::item(
            "Guardar todas las pestañas…",
            MENU_BK_SAVE_TABS,
        ));
        if matches!(target, BarTarget::Empty) {
            entries.push(MenuEntry::item("Ordenar la barra por nombre", MENU_BK_SORT));
        }
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::item(
            "Administrador de marcadores",
            MENU_BK_MANAGER,
        ));
        entries.push(MenuEntry::item(
            "Ocultar la barra de marcadores",
            MENU_BK_HIDE_BAR,
        ));
        let anchor = RECT {
            left: at.x,
            top: at.y,
            right: at.x,
            bottom: at.y,
        };
        self.track_menu(entries, anchor, menu::Align::Left)
            .map(|command| (command, destinations))
    }

    /// Cumple una orden del menú de clic derecho de la barra.
    fn run_bookmark_command(
        &self,
        target: &BarTarget,
        command: usize,
        destinations: &[Option<i64>],
    ) {
        // Dónde va lo que se agregue: después del enlace, dentro de la carpeta, o al final de la
        // barra.
        let (parent, index) = match target {
            BarTarget::Item { r, .. } if r.item.url.is_some() => (r.parent, r.index + 1),
            BarTarget::Item { r, .. } => (Some(r.item.id), usize::MAX),
            BarTarget::Empty => (None, usize::MAX),
        };
        match (command, target) {
            (MENU_BK_ADD_PAGE, _) => {
                self.emit(ShellEvent::BookmarkAddCurrentRequested {
                    parent,
                    index,
                    title: None,
                });
            }
            (MENU_BK_SAVE_TABS, _) => self.ask_save_tabs(parent),
            (MENU_BK_ADD_FOLDER, _) => {
                if let Some(values) = self.prompt(
                    "Carpeta nueva",
                    vec![Field {
                        label: "Nombre",
                        value: "Carpeta nueva".into(),
                    }],
                ) && let Some(title) = values.into_iter().next()
                {
                    self.emit(ShellEvent::BookmarkFolderCreated {
                        parent,
                        index,
                        title,
                    });
                }
            }
            (MENU_BK_MANAGER, _) => self.emit(ShellEvent::BookmarkManagerRequested),
            (MENU_BK_HIDE_BAR, _) => self.emit(ShellEvent::BookmarksBarToggleRequested),
            (MENU_BK_SORT, BarTarget::Empty) => self.emit(ShellEvent::BookmarkSortRequested(None)),
            (_, BarTarget::Empty) => {}
            (command, BarTarget::Item { r, bar_index }) => {
                self.on_item_command(command, r, *bar_index, destinations);
            }
        }
    }

    /// Orden del menú de clic derecho sobre un marcador.
    fn on_item_command(
        &self,
        command: usize,
        r: &BarRef,
        bar_index: Option<usize>,
        destinations: &[Option<i64>],
    ) {
        let item = &r.item;
        match command {
            MENU_BK_OPEN_NEW => {
                if let Some(url) = item.url.clone() {
                    self.emit(ShellEvent::BookmarkOpenNewTab(url));
                }
            }
            MENU_BK_OPEN_BG => {
                if let Some(url) = item.url.clone() {
                    self.emit(ShellEvent::BookmarkOpenInBackground(url));
                }
            }
            MENU_BK_OPEN_ALL => self.open_all(item),
            MENU_BK_SORT => self.emit(ShellEvent::BookmarkSortRequested(Some(item.id))),
            MENU_BK_REMOVE => self.request_remove_bookmark(item),
            MENU_BK_EDIT => match (&item.url, bar_index) {
                // Una carpeta a la vista en la barra se renombra ahí mismo.
                (None, Some(i)) => self.start_bookmark_rename(i),
                (None, None) => {
                    if let Some(values) = self.prompt(
                        "Cambiar el nombre de la carpeta",
                        vec![Field {
                            label: "Nombre",
                            value: item.title.clone(),
                        }],
                    ) && let Some(title) = values.into_iter().next()
                    {
                        self.emit(ShellEvent::BookmarkEdited {
                            id: item.id,
                            title,
                            url: None,
                        });
                    }
                }
                (Some(url), _) => {
                    if let Some(values) = self.prompt(
                        "Editar marcador",
                        vec![
                            Field {
                                label: "Nombre",
                                value: item.title.clone(),
                            },
                            Field {
                                label: "Dirección",
                                value: url.clone(),
                            },
                        ],
                    ) {
                        let mut values = values.into_iter();
                        if let (Some(title), Some(url)) = (values.next(), values.next()) {
                            self.emit(ShellEvent::BookmarkEdited {
                                id: item.id,
                                title,
                                url: Some(url),
                            });
                        }
                    }
                }
            },
            other => {
                if let Some(&parent) = other
                    .checked_sub(MENU_BK_MOVE_BASE)
                    .and_then(|k| destinations.get(k))
                {
                    self.emit(ShellEvent::BookmarkMoved {
                        id: item.id,
                        parent,
                        index: usize::MAX,
                    });
                }
            }
        }
    }

    /// Pide quitar el marcador; una carpeta con contenido se confirma antes.
    fn request_remove_bookmark(&self, item: &BookmarkBarItem) {
        if item.url.is_none() && !item.children.is_empty() {
            let text = format!("¿Borrar la carpeta «{}» y todo su contenido?", item.title);
            if !self.confirm("Borrar carpeta", text, "Borrar") {
                return;
            }
        }
        self.remove_bookmark_now(item);
    }

    /// Crea (si hace falta) el campo de edición del renombrado en línea.
    fn ensure_rename_edit(&self) -> Option<HWND> {
        if let Some(edit) = self.rename_edit.get() {
            return Some(edit);
        }
        // SAFETY: con `None` devuelve el módulo del ejecutable actual.
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .map(Into::into)
            .unwrap_or_default();
        // SAFETY: la clase `EDIT` es del sistema; la ventana padre es la principal. Sin
        // `WS_VISIBLE`: se muestra al empezar a renombrar.
        let edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                None,
                WINDOW_STYLE(
                    WS_CHILD.0 | WS_CLIPSIBLINGS.0 | ES_AUTOHSCROLL as u32 | ES_LEFT as u32,
                ),
                0,
                0,
                0,
                0,
                Some(self.hwnd),
                Some(HMENU(RENAME_EDIT_ID as *mut _)),
                Some(instance),
                None,
            )
        }
        .ok()?;
        // SAFETY: control propio; la fuente la conserva `State` (es la del campo de dirección).
        unsafe {
            SendMessageW(
                edit,
                WM_SETFONT,
                Some(WPARAM(self.font.get().0 as usize)),
                Some(LPARAM(1)),
            );
            SendMessageW(
                edit,
                EM_SETLIMITTEXT,
                Some(WPARAM(MAX_BOOKMARK_TITLE_BYTES)),
                Some(LPARAM(0)),
            );
        }
        self.rename_edit.set(Some(edit));
        Some(edit)
    }

    /// Empieza a renombrar el marcador en la posición `index` de la barra: un campo sobre él.
    fn start_bookmark_rename(&self, index: usize) {
        if !self.is_foreground() {
            return;
        }
        let Some(rect) = self.layout().bookmarks.get(index).map(|g| g.rect) else {
            return;
        };
        let (id, title) = {
            let model = self.model.borrow();
            match model.bookmarks.get(index) {
                Some(b) => (b.id, b.title.clone()),
                None => return,
            }
        };
        let Some(edit) = self.ensure_rename_edit() else {
            return;
        };
        let scale = self.scale();
        let px = |v: f32| (v * scale).round() as i32;
        // SAFETY: control propio; se muestra sin activar la ventana.
        unsafe {
            let _ = SetWindowPos(
                edit,
                Some(HWND_TOP),
                px(rect.x),
                px(rect.y),
                px(rect.width).max(60),
                px(rect.height),
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
            let _ = SetWindowTextW(edit, &HSTRING::from(title.as_str()));
            let _ = SetFocus(Some(edit));
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        self.rename_id.set(Some(id));
    }

    /// Termina el renombrado: con `commit`, guarda el texto; si no, lo descarta.
    fn finish_bookmark_rename(&self, commit: bool) {
        let Some(id) = self.rename_id.take() else {
            return;
        };
        let edit = self.rename_edit.get();
        let text = edit.map(|e| read_control_text(e).trim().to_owned());
        if let Some(edit) = edit {
            // SAFETY: control propio.
            unsafe {
                let _ = ShowWindow(edit, SW_HIDE);
                let _ = SetWindowTextW(edit, w!(""));
            }
        }
        if commit && let Some(title) = text.filter(|t| !t.is_empty()) {
            self.emit(ShellEvent::BookmarkRenamed { id, title });
        }
        // El foco vuelve a la ventana principal.
        // SAFETY: ventana propia.
        let _ = unsafe { SetFocus(Some(self.hwnd)) };
        self.invalidate_chrome();
    }

    /// ¿El renombrado en línea está abierto?
    fn renaming(&self) -> bool {
        self.rename_id.get().is_some()
    }

    /// Coloca (o esconde) el campo de dirección según la disposición vigente.
    fn relayout_edit(&self) {
        if self.fullscreen.get() || self.gate_on.get() {
            // SAFETY: llamada sobre un control propio.
            let _ = unsafe { ShowWindow(self.edit, SW_HIDE) };
            return;
        }
        let scale = self.scale();
        let l = self.layout();
        let a = l.address;
        // El texto termina antes de la estrella, de la llave y del indicador de zoom, si se ven.
        let key_visible = self.model.borrow().key_visible;
        let end = if self.zoom_percent.get().is_some() {
            layout::zoom_rect(&l, key_visible).x
        } else if key_visible {
            l.key.x
        } else {
            l.star.x
        };
        let start = l.address_text_x();
        let edit_w = (end - layout::STAR_INSET - start).max(0.0);
        let edit_y = a.y + (a.height - layout::EDIT_HEIGHT) / 2.0;
        // SAFETY: llamada sobre un control propio.
        let _ = unsafe {
            SetWindowPos(
                self.edit,
                None,
                (start * scale).round() as i32,
                (edit_y * scale).round() as i32,
                (edit_w * scale).round() as i32,
                (layout::EDIT_HEIGHT * scale).round() as i32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
    }

    fn apply_edit_font(&self, dpi: u32) {
        let font = make_edit_font(dpi);
        // SAFETY: el control es nuestro; se destruye la fuente anterior después de reemplazarla.
        unsafe {
            SendMessageW(
                self.edit,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            let old = self.font.replace(font);
            let _ = DeleteObject(HGDIOBJ(old.0));
        }
    }

    fn edit_text(&self) -> String {
        // SAFETY: el búfer tiene el tamaño pedido más el terminador.
        unsafe {
            let len = GetWindowTextLengthW(self.edit).max(0) as usize;
            let mut buf = vec![0u16; len + 1];
            let copied = GetWindowTextW(self.edit, &mut buf).max(0) as usize;
            String::from_utf16_lossy(&buf[..copied.min(len)])
        }
    }

    fn set_edit_text(&self, text: &str) {
        self.programmatic.set(true);
        // SAFETY: llamada sobre un control propio con una cadena que vive durante la llamada.
        let _ = unsafe { SetWindowTextW(self.edit, &HSTRING::from(text)) };
        self.programmatic.set(false);
    }

    fn select_all(&self) {
        // SAFETY: mensaje sin punteros a un control propio.
        unsafe {
            SendMessageW(self.edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }

    fn hit(&self, x_px: i32, y_px: i32) -> Target {
        if self.fullscreen.get() {
            return Target::None;
        }
        let scale = self.scale();
        let (x, y) = (x_px as f32 / scale, y_px as f32 / scale);
        let layout = self.layout();
        let mut target = layout.hit_test(x, y);
        // Sin página para guardar, la estrella no se muestra: es parte del campo.
        if target == Target::Star && self.model.borrow().bk_page.is_none() {
            target = Target::Address;
        }
        // La llave solo existe con una página que pide contraseña: es parte del campo.
        if target == Target::Key && !self.model.borrow().key_visible {
            target = Target::Address;
        }
        // El indicador de zoom solo existe con zoom distinto de 100 %: la disposición no lo sabe.
        if matches!(target, Target::Address | Target::Star)
            && self.zoom_percent.get().is_some()
            && layout::zoom_rect(&layout, self.model.borrow().key_visible).contains(x, y)
        {
            target = Target::Zoom;
        }
        // La bocina solo existe en una pestaña con sonido: la disposición no lo sabe.
        if let Target::Tab(i) | Target::TabClose(i) = target
            && layout
                .tabs
                .get(i)
                .is_some_and(|geo| geo.audio.contains(x, y))
            && self
                .model
                .borrow()
                .tabs
                .get(i)
                .is_some_and(|tab| tab.audio != TabAudio::Silent)
        {
            target = Target::TabAudio(i);
        }
        // Con el selector de persona solo responden los botones de ventana.
        if self.gate_on.get() && !is_window_button(target) {
            return Target::None;
        }
        target
    }

    /// Dibuja la franja; `regions` como en [`Renderer::draw`].
    fn render(&self, hdc: HDC, regions: &[RectF]) -> bool {
        let layout = self.layout();
        let now = self.now();
        let model = self.model.borrow();
        let views: Vec<TabView<'_>> = model
            .tabs
            .iter()
            .map(|t| {
                let active = Some(t.id) == model.active;
                let indicator = if !active {
                    0.0
                } else if model.anim.indicator_tab == Some(t.id) {
                    model.anim.indicator.value(now)
                } else {
                    1.0
                };
                TabView {
                    id: t.id,
                    title: &t.title,
                    icon: t.icon.as_ref(),
                    loading: t.loading,
                    active,
                    indicator,
                    audio: t.audio,
                    pinned: t.pinned,
                }
            })
            .collect();
        // Un color por etiqueta de la disposición, ya resuelto para el tema.
        let dark_theme = model.theme == Theme::Dark;
        let group_labels: Vec<(u64, String)> =
            model.groups.iter().map(|g| (g.id, g.label())).collect();
        let group_views: Vec<GroupView<'_>> = layout
            .labels
            .iter()
            .map(|label| {
                let group = model.groups.iter().find(|g| g.id == label.id);
                let info = group.and_then(|g| model.group_palette.get(g.color));
                let (rgb, dark_text) = match info {
                    Some(c) if dark_theme && c.rgb_night != c.rgb => {
                        (c.rgb_night, layout::prefers_dark_text(c.rgb_night))
                    }
                    Some(c) => (c.rgb, c.dark_text),
                    None => (DEFAULT_GROUP_RGB, false),
                };
                GroupView {
                    id: label.id,
                    label: group_labels
                        .iter()
                        .find(|(id, _)| *id == label.id)
                        .map_or("", |(_, text)| text.as_str()),
                    rgb,
                    dark_text,
                }
            })
            .collect();
        let bookmarks: Vec<BookmarkView<'_>> = model
            .bookmarks
            .iter()
            .take(layout.bookmarks.len())
            .enumerate()
            .map(|(i, b)| BookmarkView {
                id: b.id as u64,
                title: &b.title,
                is_folder: b.url.is_none(),
                favicon: model.bk_favicons.get(i).and_then(Option::as_ref),
            })
            .collect();
        let scene = Scene {
            layout: &layout,
            tabs: &views,
            theme: model.theme,
            hover: model.hover,
            can_go_back: model.can_back,
            can_go_forward: model.can_forward,
            loading: model.loading,
            shield: model.shield,
            connection: model.connection,
            profile: &model.profile_name,
            context_color: model.context_color,
            context_art: Rc::clone(&model.context_art),
            anim: &model.anim,
            now,
            animate: self.animations_enabled(),
            maximized: self.is_maximized(),
            downloads_progress: self.downloads_ui.ring(),
            gate: self.gate_on.get(),
            bookmarks: &bookmarks,
            bookmarks_overflow: layout.bookmarks_overflow.is_some(),
            bk_drag: model.bk_drag.filter(|d| d.active).map(|d| (d.src, d.slot)),
            groups: &group_views,
            tab_drag: model.tab_drag.filter(|d| d.active).map(|d| {
                let plan = plan_of(&model);
                let scroll = model.anim.scroll.value(now);
                let left = if plan.is_plain() && !d.group {
                    layout::tab_drag_left(
                        layout.tab_bar.width,
                        plan.count(),
                        plan.pinned(),
                        d.src,
                        scroll,
                        d.cursor_x,
                        d.grab_dx,
                    )
                } else {
                    let item = if d.group {
                        layout::DragItem::Group(d.src)
                    } else {
                        layout::DragItem::Tab(d.src)
                    };
                    layout::drag_left_plan(
                        layout.tab_bar.width,
                        &plan,
                        item,
                        scroll,
                        d.cursor_x,
                        d.grab_dx,
                    )
                };
                TabDragView {
                    src: d.src,
                    slot: d.slot,
                    left,
                    group: d.group,
                    indicator: d.indicator,
                }
            }),
            star: model.bk_page.as_ref().map(|_| model.starred),
            key: model.key_visible,
            zoom: self.zoom_percent.get(),
        };
        let mut slot = self.renderer.borrow_mut();
        if slot.is_none() {
            match Renderer::new(self.hwnd, model.dpi, self.chrome_px().max(1) as u32) {
                Ok(r) => *slot = Some(r),
                Err(err) => {
                    log::error!("no se pudo crear el destino de dibujo: {err}");
                    return false;
                }
            }
        }
        let Some(renderer) = slot.as_ref() else {
            return false;
        };
        // La franja cambia de alto sin que cambie la ventana (barra de marcadores).
        renderer.resize(
            self.client_px().0.max(1) as u32,
            self.chrome_px().max(1) as u32,
        );
        match renderer.draw(hdc, &scene, regions) {
            Ok(()) => {
                self.target_losses.set(0);
                let errors = self.draw_errors.replace(0);
                if errors > 0 {
                    log::info!("el dibujo de la interfaz se recuperó tras {errors} errores");
                }
                false
            }
            Err(err) if err.code() == D2DERR_RECREATE_TARGET => {
                self.target_losses
                    .set(self.target_losses.get().saturating_add(1));
                *slot = None;
                true
            }
            Err(err) => {
                // Solo el primero de una racha; al recuperarse se cuenta cuántos hubo.
                let errors = self.draw_errors.get();
                self.draw_errors.set(errors.saturating_add(1));
                if errors == 0 {
                    log::error!("fallo al dibujar la interfaz: {err}");
                }
                false
            }
        }
    }

    fn on_paint(&self) {
        if let Some((dpi, suggested)) = self.pending_dpi.take() {
            self.on_dpi_changed(dpi, suggested);
        }
        let chrome = self.chrome_px();
        let regions = if chrome > 0 {
            partial_regions(
                &self.update_rects(),
                self.client_px().0,
                chrome,
                self.scale(),
            )
        } else {
            Vec::new()
        };
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `ps` es válido y se empareja con `EndPaint`.
        let hdc: HDC = unsafe { BeginPaint(self.hwnd, &mut ps) };
        // Bajo la franja: el fondo que se ve mientras la vista web de una pestaña se crea. El
        // destino de Direct2D cubre solo la franja; las vistas hijas no se tocan (WS_CLIPCHILDREN).
        let below = RECT {
            top: ps.rcPaint.top.max(chrome),
            ..ps.rcPaint
        };
        if below.top < below.bottom && !hdc.is_invalid() {
            crate::gdi::fill(hdc, &below, self.model.borrow().theme.palette().surface);
        }
        let retry = chrome > 0 && {
            let start = perf_enabled().then(Instant::now);
            let retry = self.render(hdc, &regions);
            if let Some(start) = start {
                self.record_draw(start.elapsed(), regions.len());
            }
            retry
        };
        // SAFETY: empareja el `BeginPaint` anterior.
        let _ = unsafe { EndPaint(self.hwnd, &ps) };
        if retry {
            match retry_delay_ms(self.target_losses.get()) {
                None => self.invalidate_chrome(),
                Some(ms) => {
                    // Dispositivo perdido otra vez: se espera, para no ocupar un núcleo.
                    // SAFETY: ventana propia; un disparo, se apaga al vencer.
                    let id = unsafe { SetTimer(Some(self.hwnd), RETRY_TIMER_ID, ms, None) };
                    if id == 0 {
                        log::warn!("no se pudo armar el reintento de dibujo");
                        self.invalidate_chrome();
                    }
                }
            }
        }
    }

    /// Suma un cuadro a la medición y escribe una línea cada `DRAW_PERF_FRAMES` (solo cifras).
    /// `regions` es cuántas zonas se dibujaron; 0, la franja entera.
    fn record_draw(&self, elapsed: Duration, regions: usize) {
        let us = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
        let mut perf = self.draw_perf.get();
        perf.frames += 1;
        perf.total_us = perf.total_us.saturating_add(us);
        perf.max_us = perf.max_us.max(us);
        if regions == 0 {
            perf.full += 1;
            perf.full_us = perf.full_us.saturating_add(us);
        } else {
            perf.regions = perf
                .regions
                .saturating_add(u32::try_from(regions).unwrap_or(u32::MAX));
        }
        if perf.frames >= DRAW_PERF_FRAMES {
            log::info!(
                "dibujo de la interfaz: cuadros={} us_media={} us_max={} enteros={} us_enteros={} zonas={}",
                perf.frames,
                perf.total_us / u64::from(perf.frames),
                perf.max_us,
                perf.full,
                perf.full_us,
                perf.regions
            );
            perf = DrawPerf::default();
        }
        self.draw_perf.set(perf);
    }

    fn on_size(&self) {
        let width = self.client_px().0;
        let chrome = self.chrome_px();
        if let Ok(slot) = self.renderer.try_borrow()
            && let Some(renderer) = slot.as_ref()
        {
            renderer.resize(width.max(1) as u32, chrome.max(1) as u32);
        }
        self.relayout_edit();
        self.relayout_gate();
        self.normalize_scroll();
        self.invalidate_chrome();
        self.update_content_rect();
        self.sync_curtain(true);
        // Un cambio de ancho puede dejar a la vista una pestaña que carga.
        self.ensure_timer();
    }

    /// Cambia el estado minimizado. Devuelve `true` si cambió (el aviso se da solo entonces).
    fn set_minimized(&self, minimized: bool) -> bool {
        if self.minimized.replace(minimized) == minimized {
            return false;
        }
        if minimized {
            self.settle_timer(self.now());
        } else {
            self.invalidate_chrome();
            self.ensure_timer();
        }
        true
    }

    /// Windows cambió un ajuste: se vuelve a leer si las animaciones están activas.
    fn on_setting_change(&self) {
        let now = query_animations_enabled();
        if self.anim_on.replace(now) != now {
            self.kick();
        }
    }

    fn on_dpi_changed(&self, dpi: u32, suggested: RECT) {
        match self.model.try_borrow_mut() {
            Ok(mut model) => model.dpi = dpi.max(96),
            Err(_) => {
                // Modelo ocupado (dibujo en curso): se aplica en el próximo dibujo.
                self.pending_dpi.set(Some((dpi, suggested)));
                // SAFETY: ventana propia; no toca el modelo.
                let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
                return;
            }
        }
        if let Ok(slot) = self.renderer.try_borrow()
            && let Some(renderer) = slot.as_ref()
        {
            renderer.set_dpi(dpi);
        }
        self.apply_edit_font(dpi);
        self.apply_gate_dpi(dpi);
        if let Ok(mut slot) = self.curtain.try_borrow_mut()
            && let Some(run) = slot.as_mut()
        {
            // Se recrea con la escala nueva en el próximo cuadro.
            for sheet in &mut run.sheets {
                sheet.renderer = None;
            }
        }
        // SAFETY: ventana propia; el rectángulo lo sugiere Windows.
        let _ = unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        self.relayout_edit();
        self.relayout_gate();
        self.normalize_scroll();
        self.invalidate_chrome();
        self.update_content_rect();
    }

    fn on_mouse_move(&self, x: i32, y: i32, left_down: bool) {
        if !self.tracking.get() {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `track` está completa y vive durante la llamada.
            if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                self.tracking.set(true);
            }
        }
        // Lo sacado de un menú se suelta aunque el aviso del botón se haya perdido.
        if !left_down && self.model.borrow().bk_drag.is_some_and(|d| d.from_menu) {
            self.on_bar_drag_move(x, y);
            self.finish_bar_drag();
            return;
        }
        if self.on_tab_drag_move(x) || self.on_bar_drag_move(x, y) {
            return;
        }
        let target = self.hit(x, y);
        self.set_hover(target);
    }

    fn on_mouse_leave(&self) {
        self.tracking.set(false);
        // El puntero pasó a un botón de ventana (área no cliente): su resaltado lo apaga
        // `WM_NCMOUSELEAVE`, no esta salida.
        if !is_window_button(self.model.borrow().hover) {
            self.set_hover(Target::None);
        }
    }

    /// Movimiento del puntero sobre el área no cliente; `hit` es el código de `WM_NCHITTEST`.
    fn on_nc_mouse_move(&self, hit: u32) {
        if !self.nc_tracking.get() {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `track` está completa y vive durante la llamada.
            if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                self.nc_tracking.set(true);
            }
        }
        self.set_hover(button_for_hit(hit));
    }

    fn on_nc_mouse_leave(&self) {
        self.nc_tracking.set(false);
        if is_window_button(self.model.borrow().hover) {
            self.set_hover(Target::None);
        }
    }

    /// Clic izquierdo sobre un botón de ventana. `false` si `hit` no es uno.
    fn on_nc_button_down(&self, hit: u32) -> bool {
        let target = button_for_hit(hit);
        if target == Target::None {
            return false;
        }
        self.begin_press(target);
        true
    }

    /// Suelta el clic sobre un botón de ventana. `false` si `hit` no es uno.
    fn on_nc_button_up(&self, hit: u32) -> bool {
        let target = button_for_hit(hit);
        if target == Target::None {
            return false;
        }
        self.finish_press(target);
        true
    }

    /// Prueba de impacto no cliente: botones de ventana, borde superior y barra de título.
    fn on_nc_hit_test(&self, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios. El sistema resuelve
        // primero los bordes izquierdo, derecho e inferior.
        let default = unsafe { DefWindowProcW(self.hwnd, WM_NCHITTEST, wparam, lparam) };
        if self.fullscreen.get() {
            return default;
        }
        let (sx, sy) = lparam_xy(lparam);
        let mut point = POINT { x: sx, y: sy };
        // SAFETY: ventana propia; `point` es válido durante la llamada.
        if !unsafe { ScreenToClient(self.hwnd, &mut point) }.as_bool() {
            return default;
        }
        let scale = self.scale();
        let (x, y) = (point.x as f32 / scale, point.y as f32 / scale);
        let maximized = self.is_maximized();
        let on_top_edge = !maximized && y < layout::RESIZE_TOP;
        let code = match default.0 as u32 {
            HTCLIENT | HTCAPTION => match self.layout().nc_hit(x, y, maximized) {
                NcZone::Client => HTCLIENT,
                NcZone::Caption => HTCAPTION,
                NcZone::Minimize => HTMINBUTTON,
                NcZone::Maximize => HTMAXBUTTON,
                NcZone::Close => HTCLOSE,
                NcZone::ResizeTop => HTTOP,
                NcZone::ResizeTopLeft => HTTOPLEFT,
                NcZone::ResizeTopRight => HTTOPRIGHT,
            },
            // Los bordes laterales, junto al borde superior, son esquinas.
            HTLEFT if on_top_edge => HTTOPLEFT,
            HTRIGHT if on_top_edge => HTTOPRIGHT,
            other => other,
        };
        // Con el selector de persona, lo que no es botón de ventana en la barra de pestañas
        // (pestañas, botón +) es zona para arrastrar.
        let code =
            if self.gate_on.get() && code == HTCLIENT && (0.0..layout::TAB_BAR_HEIGHT).contains(&y)
            {
                HTCAPTION
            } else {
                code
            };
        LRESULT(code as isize)
    }

    /// Pide al sistema la acción de un botón de ventana.
    fn window_command(&self, target: Target) {
        let command = match target {
            Target::Minimize => SC_MINIMIZE,
            Target::Maximize if self.is_maximized() => SC_RESTORE,
            Target::Maximize => SC_MAXIMIZE,
            Target::CloseWindow => SC_CLOSE,
            _ => return,
        };
        // SAFETY: mensaje sin punteros a nuestra ventana.
        let _ = unsafe {
            PostMessageW(
                Some(self.hwnd),
                WM_SYSCOMMAND,
                WPARAM(command as usize),
                LPARAM(0),
            )
        };
    }

    fn on_left_down(&self, x: i32, y: i32) {
        let target = self.hit(x, y);
        // Un marcador de la barra puede arrastrarse; lo decide el movimiento.
        let mut model = self.model.borrow_mut();
        let id = match target {
            Target::Bookmark(src) => model.bookmarks.get(src).map(|b| b.id),
            _ => None,
        };
        model.bk_drag = match (target, id) {
            (Target::Bookmark(src), Some(id)) => Some(BarDrag {
                src,
                id,
                from_menu: false,
                start: (x, y),
                active: false,
                slot: None,
            }),
            _ => None,
        };
        drop(model);
        if let Target::Tab(_) | Target::GroupLabel(_) = target {
            let scale = self.scale();
            let layout = self.layout();
            let (group, src, left, id) = match target {
                Target::GroupLabel(n) => (
                    true,
                    n,
                    layout.labels.get(n).map_or(0.0, |l| l.rect.x),
                    layout.labels.get(n).map(|l| l.id),
                ),
                Target::Tab(n) => (
                    false,
                    n,
                    layout.tabs.get(n).map_or(0.0, |g| g.rect.x),
                    self.tab_id(n),
                ),
                _ => (false, 0, 0.0, None),
            };
            if let Some(id) = id {
                self.model.borrow_mut().tab_drag = Some(TabDrag {
                    id,
                    src,
                    start_x: x,
                    grab_dx: x as f32 / scale - left,
                    active: false,
                    cursor_x: x as f32 / scale,
                    slot: src,
                    group,
                    indicator: None,
                });
            }
        } else {
            self.model.borrow_mut().tab_drag = None;
        }
        self.begin_press(target);
    }

    /// Movimiento con una pestaña apretada: pasado el umbral es un arrastre; la pestaña sigue
    /// al puntero y se calcula su lugar. Solo repinta si algo visible cambia. Devuelve si se
    /// está arrastrando.
    fn on_tab_drag_move(&self, x: i32) -> bool {
        let Some(mut drag) = self.model.borrow().tab_drag else {
            return false;
        };
        let scale = self.scale();
        let cursor = x as f32 / scale;
        if !drag.active {
            if !layout::tab_drag_started(drag.start_x as f32 / scale, cursor) {
                return false;
            }
            drag.active = true;
        }
        let width = self.width_dip();
        let now = self.now();
        let (scroll, plan) = {
            let model = self.model.borrow();
            (model.anim.scroll.value(now), plan_of(&model))
        };
        drag.cursor_x = cursor;
        if plan.is_plain() && !drag.group {
            let (count, pinned) = (plan.count(), plan.pinned());
            let left =
                layout::tab_drag_left(width, count, pinned, drag.src, scroll, cursor, drag.grab_dx);
            drag.slot = layout::tab_drag_index(width, count, pinned, drag.src, scroll, left);
            drag.indicator = None;
        } else {
            // Con grupos en la franja las demás piezas no se corren: una marca muestra dónde
            // caería lo arrastrado.
            let item = if drag.group {
                layout::DragItem::Group(drag.src)
            } else {
                layout::DragItem::Tab(drag.src)
            };
            let left = layout::drag_left_plan(width, &plan, item, scroll, cursor, drag.grab_dx);
            if let Some(drop) = layout::drag_drop_plan(width, &plan, item, scroll, left) {
                drag.slot = drop.slot;
                drag.indicator = Some(drop.indicator_x);
            }
        }
        let changed = {
            let mut model = self.model.borrow_mut();
            let changed = model.tab_drag != Some(drag);
            model.tab_drag = Some(drag);
            model.hover = Target::None;
            changed
        };
        if changed {
            self.invalidate_chrome();
        }
        true
    }

    /// Suelta el arrastre de una pestaña: si cayó en otro lugar la reordena y avisa. Devuelve
    /// si había un arrastre (entonces no es un clic).
    fn finish_tab_drag(&self, y_px: i32) -> bool {
        let drag = self.model.borrow_mut().tab_drag.take();
        let Some(drag) = drag.filter(|d| d.active) else {
            return false;
        };
        // Soltada lejos de la barra de pestañas (una pestaña, no un grupo): se saca a una
        // ventana nueva. La franja no se reordena; quien integra decide y confirma con
        // `set_tabs`.
        if !drag.group && layout::tab_drag_detaches(y_px as f32 / self.scale()) {
            {
                let mut model = self.model.borrow_mut();
                model.pressed = Target::None;
                model.hover = Target::None;
                model.anim.clear_hover();
            }
            // SAFETY: libera la captura propia; falla sin consecuencias si no la teníamos.
            let _ = unsafe { ReleaseCapture() };
            self.invalidate_chrome();
            let at = cursor_pos();
            self.emit(ShellEvent::TabDraggedOut {
                id: drag.id,
                x: at.x,
                y: at.y,
            });
            return true;
        }
        // Un grupo se mueve si su hueco de destino difiere de dónde empieza hoy.
        let group_from = {
            let model = self.model.borrow();
            drag.group
                .then(|| plan_of(&model).spans().get(drag.src).map(|s| s.start))
                .flatten()
        };
        let moved = if drag.group {
            group_from.is_some_and(|from| from != drag.slot)
        } else {
            drag.slot != drag.src
        };
        {
            let mut model = self.model.borrow_mut();
            model.pressed = Target::None;
            model.hover = Target::None;
            // Con grupos en la franja la pestaña no se reordena aquí: su pertenencia a un
            // grupo la decide el modelo y llega con `set_tabs`.
            if !drag.group
                && model.groups.is_empty()
                && drag.slot != drag.src
                && drag.slot < model.tabs.len()
                && model.tabs.get(drag.src).is_some_and(|t| t.id == drag.id)
            {
                // Cambio inmediato en la franja; quien integra lo confirma con `set_tabs`.
                let tab = model.tabs.remove(drag.src);
                model.tabs.insert(drag.slot, tab);
            }
            model.anim.clear_hover();
        }
        // SAFETY: libera la captura propia; falla sin consecuencias si no la teníamos.
        let _ = unsafe { ReleaseCapture() };
        self.invalidate_chrome();
        if moved {
            if drag.group {
                self.emit(ShellEvent::GroupMoved {
                    group: drag.id,
                    to_index: drag.slot,
                });
            } else {
                self.emit(ShellEvent::TabMoved {
                    id: drag.id,
                    to_index: drag.slot,
                });
            }
        }
        true
    }

    /// Cancela el arrastre de una pestaña (Esc o captura perdida): vuelve al orden original.
    fn cancel_tab_drag(&self) -> bool {
        let had = self
            .model
            .borrow_mut()
            .tab_drag
            .take()
            .is_some_and(|d| d.active);
        if had {
            self.invalidate_chrome();
        }
        had
    }

    /// Lo que se sacó arrastrando del menú de una carpeta sigue arrastrándose sobre la barra
    /// hasta que se suelta el botón: puede caer en la barra o dentro de una carpeta de ella.
    fn start_menu_drag(&self, r: &BarRef) {
        let mut pt = cursor_pos();
        // SAFETY: ventana propia; `pt` es un destino válido durante la llamada.
        let _ = unsafe { ScreenToClient(self.hwnd, &mut pt) };
        // Un elemento de la barra (desde el menú de desborde) conserva su lugar en ella.
        let src = if r.parent.is_none() {
            r.index
        } else {
            NOT_ON_BAR
        };
        self.model.borrow_mut().bk_drag = Some(BarDrag {
            src,
            id: r.item.id,
            from_menu: true,
            start: (pt.x, pt.y),
            active: true,
            slot: None,
        });
        // SAFETY: ventana propia; se libera al soltar, con Esc o al perder la captura.
        unsafe { SetCapture(self.hwnd) };
        self.on_bar_drag_move(pt.x, pt.y);
    }

    /// Movimiento con un marcador apretado: pasado el umbral del sistema es un arrastre, y
    /// se calcula dónde caería. Solo repinta si cambia. Devuelve si se está arrastrando.
    fn on_bar_drag_move(&self, x: i32, y: i32) -> bool {
        let Some(mut drag) = self.model.borrow().bk_drag else {
            return false;
        };
        if !drag.active {
            let dpi = self.model.borrow().dpi;
            // SAFETY: consultas sin punteros.
            let (cx, cy) = unsafe {
                (
                    GetSystemMetricsForDpi(SM_CXDRAG, dpi),
                    GetSystemMetricsForDpi(SM_CYDRAG, dpi),
                )
            };
            if (x - drag.start.0).abs() <= cx.max(1) && (y - drag.start.1).abs() <= cy.max(1) {
                return false;
            }
            drag.active = true;
        }
        let scale = self.scale();
        let slot = {
            let model = self.model.borrow();
            let folders: Vec<bool> = model.bookmarks.iter().map(|b| b.url.is_none()).collect();
            self.layout()
                .drop_slot(x as f32 / scale, y as f32 / scale, &|i| {
                    folders.get(i).copied().unwrap_or(false)
                })
        };
        let changed = {
            let mut model = self.model.borrow_mut();
            let changed = model.bk_drag.map(|d| (d.active, d.slot)) != Some((true, slot));
            drag.slot = slot;
            model.bk_drag = Some(drag);
            model.hover = Target::None;
            changed
        };
        if changed {
            self.invalidate_chrome();
        }
        true
    }

    /// Suelta el arrastre de un marcador: lo mueve si cayó en otro lugar. Devuelve si había un
    /// arrastre (entonces no es un clic).
    fn finish_bar_drag(&self) -> bool {
        let drag = self.model.borrow_mut().bk_drag.take();
        let Some(drag) = drag.filter(|d| d.active) else {
            return false;
        };
        self.invalidate_chrome();
        let (id, target) = {
            let model = self.model.borrow();
            let id = drag.id;
            let target = drag.slot.and_then(|slot| {
                drop_target(drag.src, slot, |f| {
                    model
                        .bookmarks
                        .get(f)
                        .filter(|b| b.url.is_none())
                        .map(|b| b.id)
                })
            });
            (id, target)
        };
        // No se movió de lugar (el puntero tembló al hacer clic): es un clic normal, lo atiende
        // `finish_press` si se soltó sobre el mismo marcador. Lo sacado de un menú y soltado
        // fuera de la barra no se mueve.
        if target.is_none() {
            if drag.from_menu {
                // SAFETY: libera la captura propia.
                let _ = unsafe { ReleaseCapture() };
            }
            return drag.from_menu;
        }
        self.model.borrow_mut().pressed = Target::None;
        // SAFETY: libera la captura propia; falla sin consecuencias si no la teníamos.
        let _ = unsafe { ReleaseCapture() };
        if let Some((parent, index)) = target {
            // Cambio inmediato en la barra (si queda en ella); la base lo confirma al releer.
            if parent.is_none() {
                let mut model = self.model.borrow_mut();
                if drag.src < model.bookmarks.len() && model.bookmarks[drag.src].id == id {
                    let item = model.bookmarks.remove(drag.src);
                    let width = model.bk_widths.remove(drag.src);
                    let icon = model.bk_favicons.remove(drag.src);
                    let at = index.min(model.bookmarks.len());
                    model.bookmarks.insert(at, item);
                    model.bk_widths.insert(at, width);
                    model.bk_favicons.insert(at, icon);
                }
            }
            self.emit(ShellEvent::BookmarkMoved { id, parent, index });
        }
        true
    }

    /// Cancela un arrastre de marcador en curso (Esc o captura perdida).
    fn cancel_bar_drag(&self) -> bool {
        let had = self
            .model
            .borrow_mut()
            .bk_drag
            .take()
            .is_some_and(|d| d.active);
        if had {
            self.invalidate_chrome();
        }
        had
    }

    /// Empieza un clic sobre `target`: lo marca presionado y captura el ratón.
    fn begin_press(&self, target: Target) {
        self.hide_tip();
        self.model.borrow_mut().pressed = target;
        // Un clic en la interfaz saca el foco del campo de dirección. Con un clic real Windows ya
        // activó la ventana; un clic enviado con mensajes a una ventana de fondo (pruebas,
        // automatización) no debe activarla: `SetFocus` lo haría.
        // SAFETY: llamada sin argumentos.
        let front = unsafe { GetForegroundWindow() } == self.hwnd;
        if front && !matches!(target, Target::Address | Target::Connection) {
            // SAFETY: ventana propia.
            let _ = unsafe { SetFocus(Some(self.hwnd)) };
        }
        if target != Target::None {
            // SAFETY: ventana propia; se libera en `on_left_up` o al perder la captura.
            unsafe { SetCapture(self.hwnd) };
        }
        self.invalidate_chrome();
    }

    fn on_left_up(&self, x: i32, y: i32) {
        if self.finish_tab_drag(y) || self.finish_bar_drag() {
            return;
        }
        self.model.borrow_mut().bk_drag = None;
        let current = self.hit(x, y);
        self.finish_press(current);
    }

    /// Termina el clic: si se suelta sobre lo mismo que se presionó (`current`), actúa.
    fn finish_press(&self, current: Target) {
        let pressed = std::mem::take(&mut self.model.borrow_mut().pressed);
        // SAFETY: libera la captura propia; falla sin consecuencias si no la teníamos.
        let _ = unsafe { ReleaseCapture() };
        self.invalidate_chrome();
        if pressed == Target::None || current != pressed {
            return;
        }
        match pressed {
            Target::Tab(i) => {
                if let Some(id) = self.tab_id(i) {
                    self.emit(ShellEvent::TabSelected(id));
                }
            }
            Target::TabClose(i) => {
                if let Some(id) = self.tab_id(i) {
                    self.emit(ShellEvent::TabCloseRequested(id));
                }
            }
            Target::TabAudio(i) => {
                if let Some(id) = self.tab_id(i) {
                    self.emit(ShellEvent::TabMuteToggled(id));
                }
            }
            Target::GroupLabel(i) => {
                let id = self.layout().labels.get(i).map(|l| l.id);
                if let Some(id) = id {
                    self.emit(ShellEvent::GroupToggleRequested(id));
                }
            }
            Target::NewTab => self.emit(ShellEvent::NewTabRequested),
            Target::Theme => self.emit(ShellEvent::ThemeToggleRequested),
            Target::PictureInPicture => self.emit(ShellEvent::PictureInPictureRequested),
            Target::Downloads => {
                if self.downloads_panel_visible() {
                    self.hide_downloads_panel();
                } else {
                    self.show_downloads_panel();
                }
            }
            Target::Key => self.emit(ShellEvent::KeyRequested),
            Target::Context => self.emit(ShellEvent::ContextMenuRequested),
            Target::MainMenu => self.emit(ShellEvent::MainMenuRequested),
            Target::Shield => {
                if self.shield_panel_visible() {
                    self.hide_shield_panel();
                } else if self.model.borrow().shield.available {
                    self.emit(ShellEvent::ShieldPanelRequested);
                }
            }
            Target::Minimize | Target::Maximize | Target::CloseWindow => {
                self.window_command(pressed);
            }
            Target::Back => {
                if self.model.borrow().can_back {
                    self.emit(ShellEvent::BackRequested);
                }
            }
            Target::Forward => {
                if self.model.borrow().can_forward {
                    self.emit(ShellEvent::ForwardRequested);
                }
            }
            Target::Reload => {
                if self.model.borrow().loading {
                    self.emit(ShellEvent::StopRequested);
                } else {
                    self.emit(ShellEvent::ReloadRequested);
                }
            }
            Target::Bookmark(i) => {
                let url = self
                    .model
                    .borrow()
                    .bookmarks
                    .get(i)
                    .and_then(|b| b.url.clone());
                // SAFETY: consulta sin punteros.
                let ctrl = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0;
                match url {
                    // Enlace: se abre (con Ctrl, en una pestaña de fondo). Carpeta: quien integra
                    // pide el menú (ver `open_bookmark_folder`).
                    Some(url) if ctrl => self.emit(ShellEvent::BookmarkOpenInBackground(url)),
                    Some(url) => self.emit(ShellEvent::BookmarkActivated(url)),
                    None => self.emit(ShellEvent::BookmarkFolderRequested(i)),
                }
            }
            Target::BookmarkOverflow => self.emit(ShellEvent::BookmarkOverflowRequested),
            Target::Star => self.on_star(),
            Target::Zoom => self.emit(ShellEvent::ZoomResetRequested),
            // La señal de conexión está dentro del campo.
            Target::Address | Target::Connection => {
                // SAFETY: control propio.
                let _ = unsafe { SetFocus(Some(self.edit)) };
            }
            Target::None => {}
        }
    }

    fn on_middle_up(&self, x: i32, y: i32) {
        self.hide_tip();
        match self.hit(x, y) {
            Target::Tab(i) | Target::TabClose(i) | Target::TabAudio(i) => {
                if let Some(id) = self.tab_id(i) {
                    self.emit(ShellEvent::TabCloseRequested(id));
                }
            }
            // Clic central en la barra: el enlace en una pestaña de fondo; la carpeta, todos.
            Target::Bookmark(i) => {
                let item = self.model.borrow().bookmarks.get(i).cloned();
                if let Some(item) = item {
                    match item.url.clone() {
                        Some(url) => self.emit(ShellEvent::BookmarkOpenInBackground(url)),
                        None => self.open_all(&item),
                    }
                }
            }
            _ => {}
        }
    }

    fn tab_id(&self, index: usize) -> Option<u64> {
        self.model.borrow().tabs.get(index).map(|t| t.id)
    }

    fn on_edit_notification(&self, code: u32) {
        if code == EN_CHANGE {
            self.refresh_cue();
        }
        match code {
            EN_SETFOCUS => {
                {
                    let mut model = self.model.borrow_mut();
                    model.edit_focused = true;
                    model.edit_dirty = false;
                }
                self.set_focus_anim(true);
                self.kick();
                // Se difiere para que el clic que dio el foco no deshaga la selección.
                // SAFETY: mensaje sin punteros a nuestra ventana.
                let _ =
                    unsafe { PostMessageW(Some(self.hwnd), WM_SELECT_ALL, WPARAM(0), LPARAM(0)) };
            }
            EN_KILLFOCUS => {
                let (dirty, saved) = {
                    let mut model = self.model.borrow_mut();
                    model.edit_focused = false;
                    let dirty = model.edit_dirty;
                    model.edit_dirty = false;
                    (dirty, model.saved_address.clone())
                };
                self.hide_suggestions();
                // Sin envío, el texto editado se descarta y vuelve el de la página.
                self.set_edit_text(&saved);
                let _ = dirty;
                self.set_focus_anim(false);
                self.kick();
            }
            EN_CHANGE if !self.programmatic.get() => {
                let focused = {
                    let mut model = self.model.borrow_mut();
                    if model.edit_focused {
                        model.edit_dirty = true;
                    }
                    model.edit_focused
                };
                if focused {
                    let text = self.edit_text().trim().to_owned();
                    {
                        let mut list = self.suggest.borrow_mut();
                        list.selected = None;
                        list.typed.clone_from(&text);
                    }
                    if text.is_empty() {
                        self.hide_suggestions();
                    }
                    self.emit(ShellEvent::AddressEdited(text));
                }
            }
            _ => {}
        }
    }

    /// Enter en el campo de dirección.
    fn submit_address(&self) {
        self.hide_suggestions();
        let text = self.edit_text().trim().to_owned();
        {
            let mut model = self.model.borrow_mut();
            model.edit_dirty = false;
            if !text.is_empty() {
                model.saved_address = text.clone();
            }
        }
        if !text.is_empty() {
            self.emit(ShellEvent::AddressSubmitted(text));
        }
    }

    /// Esc en el campo de dirección.
    fn cancel_address(&self) {
        let saved = {
            let mut model = self.model.borrow_mut();
            model.edit_dirty = false;
            model.saved_address.clone()
        };
        self.set_edit_text(&saved);
        self.select_all();
        self.emit(ShellEvent::AddressEditCancelled);
    }

    fn edit_colors(&self, hdc: HDC) -> LRESULT {
        let theme = self.model.borrow().theme;
        let pal = theme.palette();
        let brush = self.edit_brushes[usize::from(theme == Theme::Dark)];
        // SAFETY: `hdc` lo entrega Windows para este mensaje; los pinceles son nuestros.
        unsafe {
            SetTextColor(hdc, COLORREF(colorref(pal.text)));
            SetBkColor(hdc, COLORREF(colorref(pal.field)));
            SetBkMode(hdc, OPAQUE);
        }
        LRESULT(brush.0 as isize)
    }

    pub(crate) fn set_fullscreen(&self, on: bool) {
        if on == self.fullscreen.get() {
            return;
        }
        self.hide_field_panel();
        if on {
            let mut placement = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            // SAFETY: ventana propia; `placement` es un destino válido.
            let style = unsafe {
                let _ = GetWindowPlacement(self.hwnd, &mut placement);
                GetWindowLongPtrW(self.hwnd, GWL_STYLE)
            };
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: ventana propia; `info` tiene `cbSize` fijado.
            let ok = unsafe {
                let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                GetMonitorInfoW(monitor, &mut info).as_bool()
            };
            if !ok {
                return;
            }
            *self.saved.borrow_mut() = Some(SavedWindow { style, placement });
            self.fullscreen.set(true);
            let r = info.rcMonitor;
            // SAFETY: ventana propia. Los mensajes de tamaño que provoca ya ven el estado nuevo.
            unsafe {
                SetWindowLongPtrW(
                    self.hwnd,
                    GWL_STYLE,
                    style & !(WS_OVERLAPPEDWINDOW.0 as isize),
                );
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOP),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                );
            }
        } else {
            let saved = self.saved.borrow_mut().take();
            self.fullscreen.set(false);
            if let Some(saved) = saved {
                // SAFETY: ventana propia; se restaura lo que se guardó al entrar.
                unsafe {
                    SetWindowLongPtrW(self.hwnd, GWL_STYLE, saved.style);
                    let _ = SetWindowPlacement(self.hwnd, &saved.placement);
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE
                            | SWP_NOSIZE
                            | SWP_NOZORDER
                            | SWP_NOOWNERZORDER
                            | SWP_FRAMECHANGED,
                    );
                }
            }
        }
        self.relayout_edit();
        self.relayout_gate();
        self.invalidate_chrome();
        self.update_content_rect();
    }
}

/// El elemento es uno de los botones de ventana (minimizar, maximizar, cerrar).
fn is_window_button(target: Target) -> bool {
    matches!(
        target,
        Target::Minimize | Target::Maximize | Target::CloseWindow
    )
}

/// Botón de ventana que corresponde a un código de `WM_NCHITTEST`, o `Target::None`.
fn button_for_hit(hit: u32) -> Target {
    match hit {
        HTMINBUTTON => Target::Minimize,
        HTMAXBUTTON => Target::Maximize,
        HTCLOSE => Target::CloseWindow,
        _ => Target::None,
    }
}

fn active_index(model: &Model) -> Option<usize> {
    let id = model.active?;
    model.tabs.iter().position(|t| t.id == id)
}

/// Declara el proceso consciente de la densidad de cada monitor.
/// Se llama una vez, antes de crear ventanas.
pub fn enable_dpi_awareness() {
    // SAFETY: llamada sin punteros. Falla si la densidad ya se fijó, y eso no es un error aquí.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// Ventana principal del navegador. Solo se usa desde el hilo que la creó.
pub struct Window {
    hwnd: HWND,
    state: Rc<State>,
}

impl Window {
    /// Crea la ventana, oculta. Se muestra con [`Window::show`].
    pub fn create(title: &str) -> Result<Self> {
        // SAFETY: inicializa COM en este hilo (lo pide WIC). Si ya estaba inicializado, con
        // otro modelo o el mismo, el resultado no importa: COM queda utilizable.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // SAFETY: con `None` devuelve el módulo del ejecutable actual.
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
        // SAFETY: carga un cursor del sistema; `IDC_ARROW` es un identificador válido.
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }?;

        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        // SAFETY: `class` está completa y vive durante la llamada.
        if unsafe { RegisterClassW(&class) } == 0 {
            let err = Error::from_thread();
            if err.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(err);
            }
        }

        // SAFETY: la clase está registrada y las cadenas viven durante la llamada.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS_NAME,
                &HSTRING::from(title),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                None,
                None,
                Some(instance),
                None,
            )
        }?;

        // SAFETY: `hwnd` es válida.
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);

        // SAFETY: la ventana padre es la recién creada; la clase `EDIT` es del sistema.
        let edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                None,
                WINDOW_STYLE(
                    WS_CHILD.0
                        | WS_VISIBLE.0
                        | WS_CLIPSIBLINGS.0
                        | ES_AUTOHSCROLL as u32
                        | ES_LEFT as u32,
                ),
                0,
                0,
                0,
                0,
                Some(hwnd),
                Some(HMENU(EDIT_ID as *mut _)),
                Some(instance),
                None,
            )
        };
        let edit = match edit {
            Ok(edit) => edit,
            Err(err) => {
                // SAFETY: ventana propia sin estado asociado todavía.
                let _ = unsafe { DestroyWindow(hwnd) };
                return Err(err);
            }
        };

        // Ícono de la aplicación para la barra de tareas y Alt+Tab; si falla, queda el de Windows.
        let icons = appicon::apply(hwnd, dpi);

        // SAFETY: colores constantes; los pinceles se liberan en `Drop for State`.
        let edit_brushes = unsafe {
            [
                CreateSolidBrush(COLORREF(colorref(Theme::Light.palette().field))),
                CreateSolidBrush(COLORREF(colorref(Theme::Dark.palette().field))),
            ]
        };

        let state = Rc::new(State {
            hwnd,
            edit,
            model: RefCell::new(Model {
                tabs: Vec::new(),
                active: None,
                saved_address: String::new(),
                can_back: false,
                can_forward: false,
                loading: false,
                shield: ShieldState::default(),
                key_visible: false,
                connection: ConnectionMark::None,
                connection_w: 0.0,
                profile_name: String::new(),
                profile_w: 0.0,
                sleeping: HashSet::new(),
                context_color: DEFAULT_CONTEXT_COLOR,
                context_avatar: 0,
                context_art: AvatarArt::for_seed(0),
                hover: Target::None,
                pressed: Target::None,
                edit_focused: false,
                edit_dirty: false,
                dpi,
                theme: Theme::Light,
                anim: Anim::default(),
                bookmarks: Vec::new(),
                bk_widths: Vec::new(),
                bk_favicons: Vec::new(),
                bar_visible: false,
                bk_drag: None,
                tab_drag: None,
                bk_page: None,
                starred: false,
                can_reopen: false,
                groups: Vec::new(),
                group_widths: Vec::new(),
                group_palette: Vec::new(),
            }),
            renderer: RefCell::new(None),
            on_event: RefCell::new(None),
            on_key: RefCell::new(None),
            edit_brushes,
            font: Cell::new(make_edit_font(dpi)),
            fullscreen: Cell::new(false),
            saved: RefCell::new(None),
            last_content: Cell::new(Rect::default()),
            tracking: Cell::new(false),
            programmatic: Cell::new(false),
            epoch: Instant::now(),
            timer_ms: Cell::new(0),
            curtain: RefCell::new(None),
            icons: Cell::new(icons),
            notice_on: Cell::new(false),
            cue_on: Cell::new(true),
            nc_tracking: Cell::new(false),
            curtain_loop: Cell::new(false),
            minimized: Cell::new(false),
            anim_on: Cell::new(query_animations_enabled()),
            title: RefCell::new(String::new()),
            draw_perf: Cell::new(DrawPerf::default()),
            target_losses: Cell::new(0),
            draw_errors: Cell::new(0),
            pending_dpi: Cell::new(None),
            pending_address_focus: Cell::new(false),
            events: RefCell::new(EventQueue::new()),
            suggest_hwnd: Cell::new(None),
            suggest: RefCell::new(SuggestList::default()),
            suggest_renderer: RefCell::new(None),
            suggest_tracking: Cell::new(false),
            shield_panel_hwnd: Cell::new(None),
            shield_panel: RefCell::new(None),
            shield_panel_renderer: RefCell::new(None),
            downloads_ui: descargas_ui::DownloadsUi::default(),
            permission_hwnd: Cell::new(None),
            permission: RefCell::new(None),
            permission_renderer: RefCell::new(None),
            save_hwnd: Cell::new(None),
            save: RefCell::new(None),
            save_renderer: RefCell::new(None),
            field_hwnd: Cell::new(None),
            field: RefCell::new(None),
            field_renderer: RefCell::new(None),
            gate_on: Cell::new(false),
            gate_hwnd: Cell::new(None),
            gate_edit: Cell::new(None),
            rename_edit: Cell::new(None),
            rename_id: Cell::new(None),
            gate_font: Cell::new(None),
            gate: RefCell::new(None),
            gate_renderer: RefCell::new(None),
            gate_tracking: Cell::new(false),
            zoom_percent: Cell::new(None),
        });
        let shared = Rc::into_raw(Rc::clone(&state));
        // SAFETY: `hwnd` es la ventana recién creada. El puntero guardado conserva una
        // referencia a `State`, que se libera en `WM_NCDESTROY`.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, shared as isize) };

        // SAFETY: control propio; la fuente la conserva `State` hasta destruirse.
        unsafe {
            SendMessageW(
                edit,
                WM_SETFONT,
                Some(WPARAM(state.font.get().0 as usize)),
                Some(LPARAM(1)),
            );
        }
        // El área cliente nació con la barra de título estándar: se recalcula ya con
        // `WM_NCCALCSIZE` propio para que llegue hasta arriba.
        // SAFETY: ventana propia; solo recalcula el marco, sin mover, cambiar tamaño ni activar.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        avisos::set_cue_theme(edit, Theme::Light);
        avisos::attach_cue(edit);
        state.relayout_edit();
        state.last_content.set(state.content_rect());
        apply_frame_theme(hwnd, Theme::Light);

        // Para bloquear el gestor de contraseñas con la sesión de Windows. Sin esto el gestor
        // sigue funcionando: solo se pierde ese bloqueo y se deja constancia.
        if !clipboard::register_session_notifications(hwnd) {
            log::warn!("no se pudo registrar el aviso de bloqueo de la sesión de Windows");
        }

        live_windows().push(hwnd.0 as isize);
        ACTIVE_WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
        Ok(Self { hwnd, state })
    }

    /// La ventana sigue existiendo (no la destruyó el cierre).
    pub fn is_alive(&self) -> bool {
        // SAFETY: `IsWindow` acepta cualquier valor.
        unsafe { IsWindow(Some(self.hwnd)) }.as_bool()
    }

    /// Posición y tamaño normales de la ventana, o `None` si ya no existe.
    pub fn bounds(&self) -> Option<WindowBounds> {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        // SAFETY: `placement` es un destino válido con su tamaño; la ventana es propia.
        unsafe { GetWindowPlacement(self.hwnd, &mut placement) }.ok()?;
        let r = placement.rcNormalPosition;
        Some(WindowBounds {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            maximized: placement.showCmd == SW_SHOWMAXIMIZED.0 as u32,
        })
    }

    /// Área de trabajo (sin la barra de tareas) del monitor donde está la ventana: `izquierda,
    /// arriba, derecha, abajo` en píxeles. `None` si no está en ningún monitor.
    pub fn work_area(&self) -> Option<(i32, i32, i32, i32)> {
        // SAFETY: llamada sin punteros sobre nuestra ventana.
        let monitor = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` es un destino válido con su tamaño.
        if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            return None;
        }
        let w = info.rcWork;
        Some((w.left, w.top, w.right, w.bottom))
    }

    /// Muestra la ventana en `bounds` (maximizada si así estaba la de origen). A diferencia de
    /// [`Window::show`], no depende de cómo se lanzó el programa. Con `activate` la ventana toma
    /// el foco (las que abre la persona); sin él se muestra detrás de lo que esté en uso (las
    /// que vuelven con la sesión).
    pub fn show_at(&self, bounds: WindowBounds, activate: bool) {
        // SAFETY: llamadas sin punteros sobre nuestra ventana.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                bounds.x,
                bounds.y,
                bounds.width.max(1),
                bounds.height.max(1),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = ShowWindow(
                self.hwnd,
                match (bounds.maximized, activate) {
                    (true, _) => SW_SHOWMAXIMIZED,
                    (false, true) => SW_SHOW,
                    (false, false) => SW_SHOWNOACTIVATE,
                },
            );
            let _ = UpdateWindow(self.hwnd);
        }
    }

    pub fn handle(&self) -> HWND {
        self.hwnd
    }

    /// Muestra la ventana como pidió quien lanzó el programa (`SW_SHOWDEFAULT`): normal desde
    /// el Explorador, minimizada si el acceso directo lo dice, y sin activarse si quien lanza
    /// pide `SW_SHOWNOACTIVATE`, como las pruebas en segundo plano.
    pub fn show(&self) {
        // SAFETY: llamadas sin punteros sobre nuestra ventana; si ya no existe, no hacen nada.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWDEFAULT);
            let _ = UpdateWindow(self.hwnd);
        }
    }

    /// Pide cerrar la ventana como si la persona pulsara el botón de cierre. No bloquea: el
    /// cierre ocurre desde el bucle de mensajes.
    pub fn close(&self) {
        // SAFETY: mensaje sin punteros a nuestra ventana; si ya no existe, no hace nada.
        let _ = unsafe {
            PostMessageW(
                Some(self.hwnd),
                WM_SYSCOMMAND,
                WPARAM(SC_CLOSE as usize),
                LPARAM(0),
            )
        };
    }

    /// Título de la ventana de Windows.
    /// Solo toca la ventana si el título cambió.
    pub fn set_title(&self, title: &str) {
        {
            let mut last = self.state.title.borrow_mut();
            if *last == title {
                return;
            }
            title.clone_into(&mut last);
        }
        // SAFETY: ventana propia y cadena viva durante la llamada.
        let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(title)) };
    }

    /// Registra quién recibe los eventos de la interfaz. Reemplaza al anterior.
    pub fn set_event_handler(&self, handler: impl FnMut(ShellEvent) + 'static) {
        if let Ok(mut slot) = self.state.on_event.try_borrow_mut() {
            *slot = Some(Box::new(handler));
        }
    }

    /// Atajos de teclado cuando el foco está en la ventana o en el campo de dirección.
    /// Devuelve `true` si la tecla quedó atendida (entonces no se despacha).
    pub fn set_key_handler(&self, handler: impl FnMut(KeyPress) -> bool + 'static) {
        if let Ok(mut slot) = self.state.on_key.try_borrow_mut() {
            *slot = Some(Box::new(handler));
        }
    }

    pub fn set_tabs(&self, tabs: &[TabItem], active: Option<u64>) {
        let now = self.state.now();
        let duration = if self.state.animations_enabled() {
            anim::INDICATOR_MS
        } else {
            0
        };
        let width = self.state.width_dip();
        let touched = {
            let mut model = self.state.model.borrow_mut();
            if model.active == active && model.tabs == tabs {
                // Nada visible cambió: ni repintado ni pérdida del resaltado.
                return;
            }
            let changed = model.active != active;
            let same_ids = same_tab_ids(&model.tabs, tabs);
            // La misma activa, las mismas pestañas en el mismo orden, con las mismas fijadas y
            // grupos, y sin arrastre: la disposición no se mueve y basta repintar las que
            // cambiaron (título, ícono, carga o sonido). Pasa muchas veces mientras cargan.
            let touched = (!changed
                && same_tab_shape(&model.tabs, tabs)
                && model.tab_drag.is_none_or(|d| !d.active))
            .then(|| changed_tabs(&model.tabs, tabs));
            model.tabs = tabs.to_vec();
            model.active = active;
            // Desplazamiento: se acota al nuevo número de pestañas y, si cambió la activa, se
            // ajusta para dejarla entera a la vista.
            let plan = plan_of(&model);
            let base = model.anim.scroll.target();
            match active_index(&model) {
                Some(index) if changed => {
                    let to = layout::reveal_scroll_plan(width, &plan, base, index);
                    let scroll_ms = if self.state.animations_enabled() {
                        anim::SCROLL_MS
                    } else {
                        0
                    };
                    model.anim.scroll.set(to, now, scroll_ms);
                }
                _ => {
                    let to = base.clamp(0.0, layout::max_scroll_plan(width, &plan));
                    model.anim.scroll.set(to, now, 0);
                }
            }
            // Con las mismas pestañas en el mismo orden, el puntero sigue sobre lo mismo: se
            // conserva el resaltado. Si la lista cambió, los índices ya no valen.
            if !same_ids {
                model.hover = Target::None;
                model.pressed = Target::None;
                model.tab_drag = None;
                model.anim.clear_hover();
            }
            if changed && active.is_some() {
                // El indicador de la pestaña recién activada crece desde su centro.
                model.anim.indicator_tab = active;
                model.anim.indicator.restart(0.0, 1.0, now, duration);
            }
            touched
        };
        match touched {
            Some(ids) => {
                let layout = self.state.layout();
                let areas = tab_areas(&layout, &self.state.model.borrow().tabs, &ids);
                self.state.kick_areas(&areas);
            }
            None => self.state.kick(),
        }
    }

    /// Paleta de colores de los grupos de pestañas (la misma que usa [`GroupItem::color`]). Se
    /// da una vez al crear la ventana.
    pub fn set_group_palette(&self, palette: &[GroupColorInfo]) {
        {
            let mut model = self.state.model.borrow_mut();
            if model.group_palette == palette {
                return;
            }
            model.group_palette = palette.to_vec();
        }
        self.state.kick();
    }

    /// Grupos de pestañas que se muestran. Va junto con [`Window::set_tabs`] (cada pestaña trae
    /// el grupo al que pertenece): se llama antes, en la misma pasada.
    pub fn set_tab_groups(&self, groups: &[GroupItem]) {
        self.state.ensure_renderer();
        let widths: Vec<f32> = {
            let slot = self.state.renderer.borrow();
            groups
                .iter()
                .map(|g| {
                    let text = g.label();
                    match slot.as_ref() {
                        Some(r) => r.measure_label(&text),
                        None => text.chars().count() as f32 * 7.0,
                    }
                })
                .collect()
        };
        {
            let mut model = self.state.model.borrow_mut();
            if model.groups == groups && model.group_widths == widths {
                return;
            }
            model.groups = groups.to_vec();
            model.group_widths = widths;
            // Las etiquetas cambian de lugar: los índices del resaltado y del arrastre ya no valen.
            model.hover = Target::None;
            model.tab_drag = None;
            model.anim.clear_hover();
        }
        self.state.normalize_scroll();
        self.state.kick();
    }

    /// Pide el nombre de un grupo con el diálogo propio, ya con `current` escrito. `None` si se
    /// canceló; un texto vacío quita el nombre.
    pub fn prompt_group_name(&self, current: &str) -> Option<String> {
        self.state.prompt_group_name(current)
    }

    /// Texto del campo de dirección. Si el usuario lo está editando, se guarda pero no se
    /// muestra hasta que envíe o cancele.
    pub fn set_address(&self, text: &str) {
        let editing = {
            let mut model = self.state.model.borrow_mut();
            model.saved_address = text.to_owned();
            model.edit_focused && model.edit_dirty
        };
        // Solo se escribe si el campo no tiene ya ese texto (evita redibujar el control).
        if !editing && self.state.edit_text() != text {
            self.state.set_edit_text(text);
        }
    }

    /// Sugerencias para lo escrito `query` (el texto de [`ShellEvent::AddressEdited`]). Se
    /// muestran solo si el campo sigue con el foco y con ese texto; vacías, cierran la lista.
    pub fn set_suggestions(&self, query: &str, items: Vec<Suggestion>) {
        self.state.show_suggestions(query, items);
    }

    pub fn set_navigation_state(&self, can_go_back: bool, can_go_forward: bool, loading: bool) {
        let (back, forward, load) = {
            let mut model = self.state.model.borrow_mut();
            if model.can_back == can_go_back
                && model.can_forward == can_go_forward
                && model.loading == loading
            {
                return;
            }
            let changes = (
                model.can_back != can_go_back,
                model.can_forward != can_go_forward,
                model.loading != loading,
            );
            model.can_back = can_go_back;
            model.can_forward = can_go_forward;
            model.loading = loading;
            changes
        };
        // Solo lo que cambió: atrás, adelante y, con la carga, recargar o detener y su barra.
        let l = self.state.layout();
        let mut areas = Vec::with_capacity(4);
        if back {
            areas.push(l.back);
        }
        if forward {
            areas.push(l.forward);
        }
        if load {
            areas.push(l.reload);
            areas.push(l.load_bar);
        }
        self.state.kick_areas(&areas);
    }

    /// Color `0xRRGGBB` y semilla del avatar ([`crate::avatar_seed`]) del contexto de la
    /// pestaña activa, para el selector de contexto. Solo repinta si cambió.
    pub fn set_context(&self, color: u32, avatar: u64) {
        {
            let mut model = self.state.model.borrow_mut();
            if model.context_color == color && model.context_avatar == avatar {
                return;
            }
            model.context_color = color;
            model.context_avatar = avatar;
            model.context_art = AvatarArt::for_seed(avatar);
        }
        self.state.kick();
    }

    /// Marcadores que muestra la barra de marcadores (los de la raíz, con sus carpetas). Mide
    /// el ancho de cada texto para disponerlos. No cambia si la barra se ve o no.
    pub fn set_bookmarks_bar(&self, items: Vec<BookmarkBarItem>) {
        self.state.set_bookmarks(items);
    }

    /// Muestra u oculta la barra de marcadores. Reacomoda el contenido web.
    /// Avisa si hay una pestaña cerrada que reabrir: habilita esa entrada del menú de la
    /// pestaña. No repinta (el menú se arma al abrirlo).
    pub fn set_can_reopen(&self, can_reopen: bool) {
        self.state.model.borrow_mut().can_reopen = can_reopen;
    }

    pub fn set_bookmarks_bar_visible(&self, visible: bool) {
        self.state.set_bar_visible(visible);
    }

    /// Abre el menú de la carpeta de marcadores en la posición `index` de la barra y espera la
    /// elección. Lo elegido llega como eventos (abrir, abrir de fondo, editar, mover…).
    pub fn open_bookmark_folder(&self, index: usize) {
        self.state.open_bookmark_folder(index);
    }

    /// Abre el menú de desborde (los marcadores que no caben en la barra) y espera la
    /// elección. Lo elegido llega como eventos.
    pub fn open_bookmark_overflow(&self) {
        self.state.open_bookmark_overflow();
    }

    /// Página activa que la estrella del campo de dirección puede guardar (dirección y
    /// título), o `None` si no es una página web.
    pub fn set_bookmark_page(&self, page: Option<(String, String)>) {
        self.state.set_bookmark_page(page);
    }

    /// Lo mismo que pulsar la estrella (Ctrl+D): agregar la página o editar su marcador.
    pub fn open_star(&self) {
        self.state.on_star();
    }

    /// Ctrl+Shift+D: pide nombre y carpeta y avisa con
    /// [`ShellEvent::BookmarkSaveTabsRequested`].
    pub fn open_save_tabs(&self) {
        self.state.ask_save_tabs(None);
    }

    /// Muestra el menú de perfiles bajo su botón y espera la elección. Cada perfil va con su
    /// avatar; el de esta ventana lleva la marca y lo dice. Sin `can_create`, «Perfil nuevo…»
    /// aparece desactivado. `None` si se cerró sin elegir.
    pub fn pick_context(
        &self,
        items: &[ContextMenuItem],
        can_create: bool,
    ) -> Option<ContextChoice> {
        let mut entries = vec![MenuEntry::Header("Perfiles".into())];
        for (index, item) in items.iter().enumerate() {
            entries.push(
                MenuEntry::item(context_menu_label(item), index + 1)
                    .with_icon(MenuIcon::Avatar {
                        color: item.color,
                        art: AvatarArt::for_seed(item.avatar),
                    })
                    .with_checked(item.current),
            );
        }
        entries.push(MenuEntry::Separator);
        entries.push(
            MenuEntry::item("Perfil nuevo…", MENU_CREATE_CONTEXT)
                .with_icon(MenuIcon::Plus)
                .with_enabled(can_create),
        );
        entries.push(MenuEntry::item(
            "Administrar perfiles",
            MENU_MANAGE_CONTEXTS,
        ));
        let button = self.state.layout().context;
        let anchor = self.state.screen_rect(button);
        match self.state.track_menu(entries, anchor, menu::Align::Right)? {
            MENU_CREATE_CONTEXT => can_create.then_some(ContextChoice::Create),
            MENU_MANAGE_CONTEXTS => Some(ContextChoice::Manage),
            n if n >= 1 && n <= items.len() => Some(ContextChoice::Open(n - 1)),
            _ => None,
        }
    }

    /// Muestra el menú principal bajo su botón y espera la elección. `new_window`,
    /// `zoom_percent`, `passwords` y los del modo nocturno los pone quien integra (ver [`MainMenuState`]); lo de
    /// reabrir sale del modelo. `None` si se cerró sin elegir.
    pub fn pick_main_menu(
        &self,
        new_window: bool,
        zoom_percent: Option<u32>,
        passwords: bool,
        night_pages: bool,
        night_site: Option<bool>,
    ) -> Option<crate::main_menu::MainMenuChoice> {
        let state = crate::main_menu::MainMenuState {
            can_reopen: self.state.model.borrow().can_reopen,
            new_window,
            zoom_percent,
            passwords,
            night_pages,
            night_site,
        };
        let anchor = self.state.screen_rect(self.state.layout().menu);
        let command = self.state.track_menu(
            crate::main_menu::entries(&state),
            anchor,
            menu::Align::Right,
        )?;
        crate::main_menu::MainMenuChoice::from_command(command)
    }

    /// Muestra u oculta la llave del gestor de contraseñas. Solo repinta (y recoloca el campo
    /// de dirección) si cambió.
    pub fn set_key_button(&self, visible: bool) {
        {
            let mut model = self.state.model.borrow_mut();
            if model.key_visible == visible {
                return;
            }
            model.key_visible = visible;
        }
        self.state.relayout_edit();
        self.state.kick();
    }

    /// Muestra el menú de la llave bajo su botón y espera la elección: el `command` de la fila
    /// elegida, o `None` si se cerró sin elegir.
    pub fn pick_key_menu(&self, entries: &[KeyMenuEntry]) -> Option<usize> {
        let entries: Vec<MenuEntry> = entries
            .iter()
            .map(|entry| match entry {
                KeyMenuEntry::Header(text) => MenuEntry::Header(text.clone()),
                KeyMenuEntry::Separator => MenuEntry::Separator,
                KeyMenuEntry::Item {
                    label,
                    command,
                    enabled,
                } => MenuEntry::item(label.clone(), *command).with_enabled(*enabled),
            })
            .collect();
        let anchor = self.state.screen_rect(self.state.layout().key);
        self.state
            .track_menu(entries, anchor, menu::Align::Left)
            .filter(|command| *command > 0)
    }

    /// Lo mismo para un menú que salió porque una página lo pidió: al principio no se puede elegir,
    /// por si el clic o el Enter iban para otra cosa.
    pub fn pick_passkey_menu(&self, entries: &[KeyMenuEntry]) -> Option<usize> {
        menu::settle_next(permission_panel::CLICK_GRACE);
        self.pick_key_menu(entries)
    }

    /// Pregunta si se reemplaza la contraseña ya guardada para el mismo sitio y usuario, con el
    /// diálogo propio. `true` si se eligió "Reemplazar".
    pub fn confirm_replace_password(&self) -> bool {
        self.state.confirm(
            "Contraseña ya guardada",
            "¿Reemplazar la contraseña guardada para este usuario?".to_owned(),
            "Reemplazar",
        )
    }

    /// Estado del botón del escudo para la pestaña activa. Solo repinta si cambió.
    pub fn set_shield(&self, shield: ShieldState) {
        {
            let mut model = self.state.model.borrow_mut();
            if model.shield == shield {
                return;
            }
            model.shield = shield;
        }
        // El contador sube con cada bloqueo mientras carga la página: solo el botón.
        let l = self.state.layout();
        self.state.kick_areas(&[l.shield]);
    }

    /// Abre el panel del escudo bajo su botón (o lo pone al día si ya está abierto). Se cierra
    /// con Esc, con un clic fuera, al perder la activación, al mover o cambiar el tamaño de la
    /// ventana, o al elegir su acción, que llega como [`ShellEvent::ShieldToggleRequested`].
    pub fn show_shield_panel(&self, panel: ShieldPanel) {
        if self.state.shield_panel_visible() {
            self.state.sync_shield_panel(Some(panel));
        } else {
            self.state.show_shield_panel(panel);
        }
    }

    /// ¿Está abierto el panel del escudo?
    pub fn shield_panel_open(&self) -> bool {
        self.state.shield_panel_visible()
    }

    /// Pone al día el panel abierto: nuevo contenido si sigue siendo el mismo sitio; con otro
    /// sitio o con `None` (página interna, sin sitio) se cierra. Sin panel abierto no hace
    /// nada.
    pub fn sync_shield_panel(&self, panel: Option<ShieldPanel>) {
        self.state.sync_shield_panel(panel);
    }

    /// Cierra el panel del escudo si estaba abierto.
    pub fn hide_shield_panel(&self) {
        self.state.hide_shield_panel();
    }

    /// Muestra el aviso de permisos anclado bajo la barra de direcciones, a la izquierda. No
    /// toma el foco ni captura el ratón: queda abierto hasta que la persona responde (llega
    /// como [`ShellEvent::PermissionAnswered`]) o quien integra lo cierra con
    /// [`Window::hide_permission`]. Devuelve `false` si no se pudo mostrar (pantalla completa,
    /// selector de persona o error de ventana): quien integra debe negar el permiso.
    pub fn show_permission(&self, prompt: PermissionPrompt) -> bool {
        self.state.show_permission(prompt)
    }

    /// ¿Está abierto el aviso de permisos?
    pub fn permission_open(&self) -> bool {
        self.state.permission_visible()
    }

    /// Cierra el aviso de permisos sin emitir respuesta (quien integra ya la resolvió).
    pub fn hide_permission(&self) {
        self.state.hide_permission();
    }

    /// Muestra el aviso de guardar anclado bajo la barra de direcciones, a la izquierda, como
    /// [`Window::show_permission`]: sin tomar el foco ni capturar el ratón. La respuesta llega
    /// como [`ShellEvent::SaveAnswered`]. Los clics de los primeros 500 ms se ignoran. Devuelve
    /// `false` si no se pudo mostrar (pantalla completa, selector de persona, error de ventana
    /// o un aviso de permisos abierto: ese tiene prioridad); quien integra descarta entonces lo
    /// capturado. Si ya había otro aviso de guardar abierto, este lo reemplaza y el anterior
    /// recibe [`SaveChoice::Dismiss`].
    pub fn show_save_prompt(&self, prompt: SavePrompt) -> bool {
        self.state.show_save_prompt(prompt)
    }

    /// ¿Está abierto el aviso de guardar?
    pub fn save_prompt_open(&self) -> bool {
        self.state.save_visible()
    }

    /// Cierra el aviso de guardar sin emitir respuesta (quien integra ya lo resolvió).
    pub fn hide_save_prompt(&self) {
        self.state.hide_save();
    }

    /// Muestra el panel de cuentas junto a un campo de la página, sin tomar el foco ni capturar
    /// el ratón: la persona sigue escribiendo en la página con el panel abierto. `field` va en
    /// píxeles físicos relativos a la esquina superior izquierda de la vista de la página (como
    /// lo informa el vigilante) y se recorta a ella. El panel se abre bajo el campo, alineado a
    /// su izquierda, o encima si no cabe. Los clics de los primeros 500 ms se ignoran. Una fila
    /// elegida cierra el panel y llega como [`ShellEvent::FieldPicked`]. Se cierra solo, sin
    /// evento, al mover o cambiar el tamaño de la ventana, al perder la activación, al abrir
    /// menús, paneles o avisos y con Esc. Devuelve `false` (y no muestra nada) sin filas, en
    /// pantalla completa, con el selector de persona o el aviso de permisos o de guardar
    /// abiertos, o si el campo recortado queda vacío. Si ya había un panel abierto, lo
    /// reemplaza. Solo se muestran las primeras 7 filas.
    pub fn show_field_panel(&self, panel: FieldPanel, field: Rect) -> bool {
        self.state.show_field_panel(panel, field)
    }

    /// Cierra el panel junto al campo sin emitir evento.
    pub fn hide_field_panel(&self) {
        self.state.hide_field_panel();
    }

    /// ¿Está abierto el panel junto al campo?
    pub fn field_panel_open(&self) -> bool {
        self.state.field_visible()
    }

    /// Foco al campo de dirección y selecciona todo el texto. Sin el primer plano queda
    /// pendiente hasta que la persona active la ventana: tomar el foco de un control activa
    /// la ventana y se lo quitaría a lo que la persona esté usando.
    /// Trae la ventana al frente (clic en un aviso de Windows). Windows decide si lo permite.
    pub fn bring_to_front(&self) {
        self.state.bring_to_front();
    }

    /// Vuelve a mostrar la ventana, sin activarla, si quedó oculta sin cerrarse.
    pub fn reveal_if_hidden(&self) {
        self.state.reveal_if_hidden();
    }

    pub fn focus_address(&self) {
        // Con el selector de persona, el campo de dirección no se ve: no toma el foco.
        if self.state.gate_on.get() {
            return;
        }
        if !self.is_foreground() {
            self.state.pending_address_focus.set(true);
            return;
        }
        self.state.pending_address_focus.set(false);
        // SAFETY: control propio.
        let _ = unsafe { SetFocus(Some(self.state.edit)) };
        self.state.select_all();
    }

    /// La ventana tiene el primer plano. Sin él no se toma el foco de teclado (ver
    /// [`ShellEvent::Activated`]).
    pub fn is_foreground(&self) -> bool {
        // SAFETY: llamada sin punteros.
        (unsafe { GetForegroundWindow() }) == self.hwnd
    }

    /// Área para el contenido web, en píxeles físicos.
    pub fn content_rect(&self) -> Rect {
        self.state.content_rect()
    }

    /// Ancho y alto del área cliente, en píxeles.
    pub fn client_size(&self) -> (i32, i32) {
        self.state.client_px()
    }

    pub fn set_fullscreen(&self, on: bool) {
        self.state.set_fullscreen(on);
    }

    pub fn is_fullscreen(&self) -> bool {
        self.state.fullscreen.get()
    }

    /// Pide un `ShellEvent::Wake` diferido: se entrega cuando el bucle de mensajes lo procese.
    pub fn wake(&self) {
        // SAFETY: mensaje sin punteros a nuestra ventana.
        if let Err(err) = unsafe { PostMessageW(Some(self.hwnd), WM_WAKE, WPARAM(0), LPARAM(0)) } {
            log::warn!("no se pudo dejar el aviso de despertar en la cola: {err}");
        }
    }

    /// Identificador de la ventana para que otra instancia le entregue direcciones con
    /// [`crate::hand_off`]. Es un número: no da acceso a nada por sí solo.
    pub fn instance_handle(&self) -> u64 {
        self.hwnd.0 as usize as u64
    }

    /// Despertador para hilos de trabajo: hace lo mismo que [`Window::wake`] desde otro hilo.
    pub fn waker(&self) -> Waker {
        Waker(self.hwnd.0 as isize)
    }

    /// Copia `text` al portapapeles de Windows marcado para que no entre al historial ni a la
    /// nube. Devuelve el número de secuencia del portapapeles con lo copiado, o `None` si falló.
    pub fn copy_secret_text(&self, text: &str) -> Option<u32> {
        clipboard::copy_secret_text(self.hwnd, text)
    }

    /// Vacía el portapapeles solo si su número de secuencia sigue siendo `sequence`. Devuelve
    /// si lo vació.
    pub fn clear_clipboard_if_unchanged(&self, sequence: u32) -> bool {
        clipboard::clear_if_unchanged(self.hwnd, sequence)
    }

    /// Pide un [`ShellEvent::Tick`] dentro de `after`. Reemplaza cualquier pedido anterior.
    /// Es de un disparo: al vencer se apaga solo y no mantiene la CPU despierta.
    pub fn schedule_tick(&self, after: Duration) {
        // `SetTimer` no admite 0 ms ni más de `MAX_TIMER_MS`.
        let ms = after.as_millis().clamp(1, MAX_TIMER_MS) as u32;
        // SAFETY: ventana propia; sin función de retorno, el aviso llega como `WM_TIMER`.
        // Con el mismo identificador, reemplaza el temporizador anterior.
        let id = unsafe { SetTimer(Some(self.hwnd), TICK_TIMER_ID, ms, None) };
        if id == 0 {
            log::warn!("no se pudo armar el temporizador de un disparo");
        }
    }

    /// Pide un [`ShellEvent::SaveDue`] dentro de `after`. Reemplaza cualquier pedido anterior,
    /// así que llamarlo en cada cambio da un guardado tras `after` sin cambios. Es de un
    /// disparo: al vencer se apaga solo.
    pub fn schedule_save(&self, after: Duration) {
        let ms = after.as_millis().clamp(1, MAX_TIMER_MS) as u32;
        // SAFETY: ventana propia; sin función de retorno, el aviso llega como `WM_TIMER`.
        // Con el mismo identificador, reemplaza (reinicia) el temporizador anterior.
        let id = unsafe { SetTimer(Some(self.hwnd), SAVE_TIMER_ID, ms, None) };
        if id == 0 {
            log::warn!("no se pudo armar el temporizador de guardado");
        }
    }

    /// Cancela el pedido de [`Window::schedule_save`], si lo hay.
    pub fn cancel_save(&self) {
        // SAFETY: ventana propia; apagar un temporizador que no existe no tiene efecto.
        let _ = unsafe { KillTimer(Some(self.hwnd), SAVE_TIMER_ID) };
    }

    /// El campo de dirección tiene el foco.
    pub fn address_focused(&self) -> bool {
        self.state.model.borrow().edit_focused
    }

    /// La ventana está minimizada.
    pub fn is_minimized(&self) -> bool {
        self.state.minimized.get()
    }

    /// Cancela el pedido de [`Window::schedule_tick`], si lo hay.
    pub fn cancel_tick(&self) {
        // SAFETY: ventana propia; apagar un temporizador que no existe no tiene efecto.
        let _ = unsafe { KillTimer(Some(self.hwnd), TICK_TIMER_ID) };
    }

    /// Tema actual de la interfaz. Una ventana nueva nace en [`Theme::Light`].
    pub fn theme(&self) -> Theme {
        self.state.model.borrow().theme
    }

    /// Cambia el tema de la interfaz.
    ///
    /// Con `animated == false` el cambio es inmediato; con `true`, va con la cortina (se omite
    /// si Windows tiene las animaciones desactivadas). En ambos casos se emite
    /// [`ShellEvent::ThemeApplied`] de forma diferida, cuando la interfaz ya está en el tema
    /// nuevo: con cortina, justo al terminar de cerrarse. Pedir el tema vigente, o pedir uno
    /// mientras hay una cortina en curso, no hace nada.
    pub fn set_theme(&self, theme: Theme, animated: bool) {
        self.state.request_theme(theme, animated);
    }

    /// Muestra el selector de persona bajo la barra de pestañas. Mientras está visible, la
    /// barra solo lleva la zona de arrastre y los botones de ventana, la barra de herramientas
    /// se oculta y no se entregan eventos de pestañas, navegación, dirección, escudo, video
    /// flotante, contexto ni del botón de tema. La elección llega como
    /// [`ShellEvent::PersonaChosen`]. Una lista vacía no hace nada; con el selector ya visible,
    /// lo reemplaza.
    pub fn show_persona_gate(&self, cards: Vec<PersonaCard>) {
        self.state.show_gate(cards);
    }

    /// Texto bajo el campo de clave del selector (un error o una espera); `None` lo quita. En
    /// ambos casos vacía el campo y le devuelve el foco. Sin selector visible no hace nada.
    pub fn set_persona_gate_message(&self, message: Option<&str>) {
        self.state.set_gate_message(message);
    }

    /// Mientras se verifica la clave (`busy`), el campo y el botón quedan deshabilitados. Al
    /// terminar (`false`), el foco vuelve al campo. Sin selector visible no hace nada.
    pub fn set_persona_gate_busy(&self, busy: bool) {
        self.state.set_gate_busy(busy);
    }

    /// Oculta el selector y devuelve la interfaz de navegación. Emite
    /// [`ShellEvent::ContentRectChanged`] si el área de contenido cambió mientras tanto.
    pub fn hide_persona_gate(&self) {
        self.state.hide_gate();
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: `IsWindow` acepta cualquier valor; solo se destruye si la ventana sigue viva.
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

/// Atiende mensajes hasta que la ventana principal se cierra. Devuelve el código de salida.
pub fn run_message_loop() -> i32 {
    let mut msg = MSG::default();
    loop {
        // SAFETY: `msg` es un destino válido durante la llamada.
        let result = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        match result.0 {
            -1 => {
                log::error!("GetMessageW falló: {}", Error::from_thread());
                return 1;
            }
            0 => return i32::try_from(msg.wParam.0).unwrap_or(0),
            _ => {
                if pretranslate_key(&msg) {
                    continue;
                }
                let started = Instant::now();
                // SAFETY: `msg` viene de `GetMessageW`.
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let ms = started.elapsed().as_millis();
                if ms > SLOW_MESSAGE_MS {
                    // Solo el número de mensaje: nada de contenido (regla 6).
                    log::warn!("mensaje lento: id=0x{:04x} ms={ms}", msg.message);
                }
            }
        }
    }
}

fn key_down(vk: u16) -> bool {
    // SAFETY: consulta sin punteros del estado de una tecla.
    unsafe { GetKeyState(i32::from(vk)) < 0 }
}

/// Atiende teclas dirigidas a nuestras ventanas principales. Devuelve `true` si el mensaje
/// quedó atendido y no debe despacharse.
fn pretranslate_key(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN {
        return false;
    }
    // El campo de la barra de búsqueda vive en su propia ventana: sus teclas se atienden antes.
    if crate::find_bar::pretranslate(msg) {
        return true;
    }
    // SAFETY: `GetAncestor` acepta cualquier ventana; devuelve nulo si no hay.
    let root = unsafe { GetAncestor(msg.hwnd, GA_ROOT) };
    if root.0.is_null() {
        return false;
    }
    if !is_main_window(root) {
        return false;
    }
    // SAFETY: la ventana es de nuestra clase y se atiende en este hilo.
    let Some(state) = (unsafe { shared_state(root) }) else {
        return false;
    };

    // Una tecla puede cambiar lo que hay bajo el puntero: el aviso ya no vale.
    state.hide_tip();
    let vk = (msg.wParam.0 & 0xFFFF) as u16;
    if state.gate_on.get() {
        // Con el selector de persona, ni los atajos de la aplicación ni el campo de dirección
        // reciben teclas: solo el selector.
        return state.gate_key(msg.hwnd, vk);
    }
    if state.shield_panel_visible() && state.shield_panel_key(vk) {
        return true;
    }
    if state.downloads_panel_visible() && state.downloads_panel_key(vk) {
        return true;
    }
    if state.permission_visible() && state.permission_key(vk) {
        return true;
    }
    if state.save_visible() && state.save_key(vk) {
        return true;
    }
    if state.field_visible() && vk == VK_ESCAPE.0 {
        state.hide_field_panel();
        return true;
    }
    if state.rename_edit.get() == Some(msg.hwnd) {
        if vk == VK_RETURN.0 {
            state.finish_bookmark_rename(true);
            return true;
        }
        if vk == VK_ESCAPE.0 {
            state.finish_bookmark_rename(false);
            return true;
        }
        return false;
    }
    if msg.hwnd == state.edit {
        if vk == VK_RETURN.0 {
            state.submit_address();
            return true;
        }
        if vk == VK_ESCAPE.0 {
            // Con la lista abierta, Esc solo la cierra y devuelve lo escrito.
            if !state.dismiss_suggestions() {
                state.cancel_address();
            }
            return true;
        }
        if (vk == VK_DOWN.0 || vk == VK_UP.0) && state.suggestions_visible() {
            state.step_suggestion(vk == VK_DOWN.0);
            return true;
        }
    }

    let press = KeyPress {
        virtual_key: vk,
        ctrl: key_down(VK_CONTROL.0),
        shift: key_down(VK_SHIFT.0),
        alt: key_down(VK_MENU.0),
    };
    // Si el manejador ya está en uso (reentrada), la tecla sigue su camino normal.
    if let Ok(mut slot) = state.on_key.try_borrow_mut()
        && let Some(handler) = slot.as_mut()
    {
        return handler(press);
    }
    false
}

/// Aviso modal sencillo de Windows, sin ventana propia detrás. Para cuando la interfaz no
/// existe, como en una segunda instancia que no pudo entregar sus direcciones.
pub fn show_notice(title: &str, text: &str) {
    // SAFETY: las cadenas viven durante la llamada; sin ventana dueña.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from(title),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// ¿`hwnd` es una ventana principal de TECNO NAV (de este u otro proceso)?
pub(crate) fn is_main_window(hwnd: HWND) -> bool {
    // SAFETY: `IsWindow` acepta cualquier valor.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let mut name = [0u16; 32];
    // SAFETY: el búfer es válido durante la llamada.
    let len = unsafe { GetClassNameW(hwnd, &mut name) }.max(0) as usize;
    String::from_utf16_lossy(&name[..len.min(name.len())]) == CLASS_NAME_TEXT
}

/// Esc pulsado con el foco en la página: cierra el panel que esté abierto (el del escudo o el de
/// descargas). `true` si había uno; entonces la página no recibe la tecla.
///
/// El panel abierto tiene la captura del ratón: por ella se llega a su ventana principal, sin
/// importar cuál muestre ahora la página.
pub fn escape_open_panel() -> bool {
    // SAFETY: consulta sin punteros; nulo si ninguna ventana de este hilo tiene la captura.
    let captured = unsafe { GetCapture() };
    if captured.0.is_null() {
        return false;
    }
    // SAFETY: `GetAncestor` acepta cualquier ventana; devuelve nulo si no hay.
    let owner = unsafe { GetAncestor(captured, GA_ROOTOWNER) };
    if owner.0.is_null() || !is_main_window(owner) {
        return false;
    }
    // SAFETY: la ventana es de nuestra clase y se atiende en este hilo.
    let Some(state) = (unsafe { shared_state(owner) }) else {
        return false;
    };
    let open = state.shield_panel_visible() || state.downloads_panel_visible();
    if open {
        state.hide_shield_panel();
    }
    open
}

/// Toma una referencia propia al estado guardado en la ventana, si lo hay.
///
/// # Safety
///
/// `hwnd` debe ser una ventana de la clase [`CLASS_NAME`], atendida en este hilo.
unsafe fn shared_state(hwnd: HWND) -> Option<Rc<State>> {
    // SAFETY: el dato de usuario es cero o el puntero que guardó `Window::create`.
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const State;
    if raw.is_null() {
        return None;
    }
    // SAFETY: `raw` sale de `Rc::into_raw` y esa referencia sigue viva hasta `WM_NCDESTROY`.
    // Se suma una referencia para que el estado sobreviva aunque la ventana se destruya
    // mientras se atiende el mensaje.
    unsafe {
        Rc::increment_strong_count(raw);
        Some(Rc::from_raw(raw))
    }
}

fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
    (
        i32::from((lparam.0 & 0xFFFF) as u16 as i16),
        i32::from(((lparam.0 >> 16) & 0xFFFF) as u16 as i16),
    )
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_GETMINMAXINFO {
        // SAFETY: Windows entrega en `lparam` un puntero válido a `MINMAXINFO`.
        unsafe { min_track_size(hwnd, lparam) };
        return LRESULT(0);
    }
    if msg == WM_ERASEBKGND {
        // Todo el fondo lo pinta Direct2D o el contenido hijo: evita parpadeo.
        return LRESULT(1);
    }
    if msg == WM_NCDESTROY {
        // SAFETY: `hwnd` es nuestra ventana. Se retira el puntero antes de liberar su
        // referencia para que ningún mensaje posterior lo use.
        let raw = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) } as *const State;
        if !raw.is_null() {
            // SAFETY: `raw` sale de `Rc::into_raw` en `Window::create` y se libera una sola vez.
            drop(unsafe { Rc::from_raw(raw) });
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    // SAFETY: Windows llama a este procedimiento solo con ventanas de nuestra clase.
    let Some(state) = (unsafe { shared_state(hwnd) }) else {
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };

    match msg {
        WM_PAINT => {
            state.on_paint();
            LRESULT(0)
        }
        WM_SIZE => {
            state.hide_suggestions();
            state.hide_shield_panel();
            if wparam.0 as u32 == SIZE_MINIMIZED {
                if state.set_minimized(true) {
                    state.emit(ShellEvent::WindowMinimized(true));
                }
            } else {
                state.on_size();
                if state.set_minimized(false) {
                    state.emit(ShellEvent::WindowMinimized(false));
                }
            }
            state.place_permission();
            state.place_save();
            state.place_interfaz();
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            state.on_setting_change();
            // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOVE => {
            state.hide_suggestions();
            state.hide_shield_panel();
            state.emit(ShellEvent::Moved);
            state.place_permission();
            state.place_save();
            state.place_interfaz();
            LRESULT(0)
        }
        WM_NCCALCSIZE if !state.fullscreen.get() => {
            // SAFETY: Windows entrega en `lparam` el puntero que corresponde a `wparam`.
            unsafe { nc_calc_size(hwnd, wparam, lparam) }
        }
        WM_NCHITTEST => state.on_nc_hit_test(wparam, lparam),
        WM_NCMOUSEMOVE => {
            state.on_nc_mouse_move(wparam.0 as u32);
            // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_NCMOUSELEAVE => {
            state.on_nc_mouse_leave();
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN => {
            if state.on_nc_button_down(wparam.0 as u32) {
                LRESULT(0)
            } else {
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_NCLBUTTONUP => {
            if state.on_nc_button_up(wparam.0 as u32) {
                LRESULT(0)
            } else {
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_DPICHANGED => {
            state.hide_suggestions();
            state.hide_shield_panel();
            let dpi = (wparam.0 & 0xFFFF) as u32;
            // SAFETY: en este mensaje, `lparam` apunta a un `RECT` válido sugerido por Windows.
            let suggested = unsafe { *(lparam.0 as *const RECT) };
            state.on_dpi_changed(dpi, suggested);
            state.place_permission();
            state.place_save();
            state.place_interfaz();
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lparam_xy(lparam);
            state.on_mouse_move(x, y, wparam.0 & MOUSE_LEFT_DOWN != 0);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.on_mouse_leave();
            LRESULT(0)
        }
        WM_MOUSEHOVER => {
            let (x, y) = lparam_xy(lparam);
            state.on_mouse_hover(x, y);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lparam_xy(lparam);
            state.on_left_down(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            state.on_left_up(x, y);
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            state.on_middle_up(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            state.on_right_up(x, y);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let changed = std::mem::take(&mut state.model.borrow_mut().pressed) != Target::None;
            state.cancel_bar_drag();
            state.cancel_tab_drag();
            if changed {
                state.invalidate_chrome();
            }
            LRESULT(0)
        }
        // Esc durante el arrastre de un marcador lo cancela.
        WM_KEYDOWN
            if wparam.0 == usize::from(VK_ESCAPE.0)
                && (state.cancel_bar_drag() || state.cancel_tab_drag()) =>
        {
            // SAFETY: libera la captura propia.
            let _ = unsafe { ReleaseCapture() };
            LRESULT(0)
        }
        WM_COMMAND => {
            if lparam.0 == state.edit.0 as isize {
                state.on_edit_notification(((wparam.0 >> 16) & 0xFFFF) as u32);
                LRESULT(0)
            } else if state
                .rename_edit
                .get()
                .is_some_and(|e| lparam.0 == e.0 as isize)
            {
                // Perder el foco (clic fuera) guarda el nombre.
                if ((wparam.0 >> 16) & 0xFFFF) as u32 == EN_KILLFOCUS {
                    state.finish_bookmark_rename(true);
                }
                LRESULT(0)
            } else {
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut _);
            if lparam.0 == state.edit.0 as isize
                || state
                    .rename_edit
                    .get()
                    .is_some_and(|e| lparam.0 == e.0 as isize)
            {
                state.edit_colors(hdc)
            } else {
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_WAKE => {
            state.emit(ShellEvent::Wake);
            LRESULT(0)
        }
        WM_CURTAIN_FRAME => {
            state.on_curtain_frame();
            LRESULT(0)
        }
        WM_THEME_APPLIED => {
            let theme = if wparam.0 == 1 {
                Theme::Dark
            } else {
                Theme::Light
            };
            state.emit(ShellEvent::ThemeApplied(theme));
            LRESULT(0)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let (x, y) = lparam_xy(lparam);
            let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
            if state.on_wheel(x, y, delta, msg == WM_MOUSEHWHEEL) {
                LRESULT(0)
            } else {
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_TIMER => {
            if wparam.0 == ANIM_TIMER_ID {
                state.on_timer();
                LRESULT(0)
            } else if wparam.0 == TICK_TIMER_ID {
                // Un disparo: se apaga antes de avisar, por si quien escucha pide otro.
                // SAFETY: ventana propia; apaga el temporizador de un disparo.
                let _ = unsafe { KillTimer(Some(hwnd), TICK_TIMER_ID) };
                state.emit(ShellEvent::Tick);
                LRESULT(0)
            } else if wparam.0 == RETRY_TIMER_ID {
                // Un disparo: se apaga y se pide el dibujo de nuevo.
                // SAFETY: ventana propia; apaga el temporizador de reintento.
                let _ = unsafe { KillTimer(Some(hwnd), RETRY_TIMER_ID) };
                state.invalidate_chrome();
                LRESULT(0)
            } else if wparam.0 == NOTICE_TIMER_ID {
                state.on_notice_timer();
                LRESULT(0)
            } else if wparam.0 == SAVE_TIMER_ID {
                // Un disparo, igual que el anterior.
                // SAFETY: ventana propia; apaga el temporizador de guardado.
                let _ = unsafe { KillTimer(Some(hwnd), SAVE_TIMER_ID) };
                state.emit(ShellEvent::SaveDue);
                LRESULT(0)
            } else {
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_CLOSE_ALL => {
            state.emit(ShellEvent::CloseAllRequested);
            LRESULT(0)
        }
        WM_SELECT_ALL => {
            if state.model.borrow().edit_focused {
                state.select_all();
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            // SAFETY: argumentos recibidos de Windows, pasados sin cambios. Va primero: pone el
            // foco en la ventana, y lo de abajo lo lleva a donde corresponde.
            let result = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            let active = (wparam.0 & 0xFFFF) != WA_INACTIVE as usize;
            if !active {
                state.hide_tip();
                state.hide_shield_panel();
            }
            let minimized = (wparam.0 >> 16) & 0xFFFF != 0;
            if active && !minimized {
                if state.pending_address_focus.replace(false) && !state.gate_on.get() {
                    // SAFETY: control propio.
                    let _ = unsafe { SetFocus(Some(state.edit)) };
                    state.select_all();
                }
                if state.gate_on.get() {
                    state.sync_gate_focus(true);
                }
                ACTIVE_WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
                state.emit(ShellEvent::Activated);
            }
            result
        }
        WM_COPYDATA => {
            // SAFETY: es el `lparam` del `WM_COPYDATA` que se atiende ahora.
            match unsafe { handoff::receive(wparam, lparam) } {
                Some(request) => {
                    // Una ventana oculta sin cerrar (vista en el equipo del dueño el 2026-12-05,
                    // causa sin aislar) vuelve a verse cuando la persona abre TECNO NAV otra vez.
                    state.reveal_if_hidden();
                    if request.may_activate {
                        state.bring_to_front();
                    }
                    state.emit(if request.front_only {
                        ShellEvent::FrontRequested
                    } else {
                        ShellEvent::OpenRequested(request.urls)
                    });
                    LRESULT(1)
                }
                None => LRESULT(0),
            }
        }
        WM_ENDSESSION => {
            // `wparam` distinto de cero: la sesión de Windows sí termina.
            if wparam.0 != 0 {
                state.emit(ShellEvent::SessionEnding);
            }
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            // El gestor de contraseñas se cierra con el bloqueo y también cuando la sesión se
            // desconecta o se cierra (G11-14).
            if session_event_locks(wparam.0 as u32) {
                state.emit(ShellEvent::SessionLocked);
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            // Al suspender o hibernar, las claves irían al archivo de hibernación: se bloquea
            // antes (G11-14). Es un aviso de un solo envío, sin temporizador.
            if wparam.0 as u32 == PBT_APMSUSPEND {
                state.emit(ShellEvent::SessionLocked);
            }
            // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DESTROY => {
            clipboard::unregister_session_notifications(hwnd);
            // SAFETY: llamadas sin punteros; apaga el temporizador y termina el bucle de
            // mensajes de este hilo.
            unsafe {
                let _ = KillTimer(Some(hwnd), ANIM_TIMER_ID);
                let _ = KillTimer(Some(hwnd), TICK_TIMER_ID);
                let _ = KillTimer(Some(hwnd), SAVE_TIMER_ID);
                let _ = KillTimer(Some(hwnd), RETRY_TIMER_ID);
                let _ = KillTimer(Some(hwnd), NOTICE_TIMER_ID);
            }
            // Fuera de la lista antes de avisar: los despertares ya no la eligen. El bucle de
            // mensajes termina con la última ventana.
            let last = {
                let mut live = live_windows();
                live.retain(|&h| h != hwnd.0 as isize);
                live.is_empty()
            };
            if ACTIVE_WINDOW.load(Ordering::Relaxed) == hwnd.0 as isize {
                ACTIVE_WINDOW.store(0, Ordering::Relaxed);
            }
            state.emit(ShellEvent::Destroyed);
            if last {
                // SAFETY: llamada sin punteros; termina el bucle de mensajes de este hilo.
                unsafe { PostQuitMessage(0) };
            }
            state.release_icons();
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---- Lista de sugerencias -------------------------------------------------------------------

impl State {
    fn suggestions_visible(&self) -> bool {
        // SAFETY: consulta sin punteros sobre una ventana propia.
        self.suggest_hwnd
            .get()
            .is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool())
    }

    /// Muestra `items` para lo escrito `query`. Se descartan si el campo ya no tiene el foco o
    /// su texto cambió desde que se pidieron.
    fn show_suggestions(&self, query: &str, items: Vec<Suggestion>) {
        let focused = self.model.borrow().edit_focused;
        if !focused || self.fullscreen.get() || self.edit_text().trim() != query {
            return;
        }
        if items.is_empty() {
            self.hide_suggestions();
            return;
        }
        let rows = items.len().min(suggest::MAX_ROWS);
        {
            let mut list = self.suggest.borrow_mut();
            list.items = items;
            list.selected = None;
            list.hover = None;
        }
        let hwnd = match self.suggest_hwnd.get() {
            Some(hwnd) => hwnd,
            None => {
                let Some(hwnd) = suggest::create_window(self.hwnd, Some(suggest_proc)) else {
                    log::warn!("no se pudo crear la lista de sugerencias");
                    return;
                };
                self.suggest_hwnd.set(Some(hwnd));
                hwnd
            }
        };
        let scale = self.scale();
        let field = self.layout().address;
        let mut origin = POINT {
            x: (field.x * scale).round() as i32,
            y: ((field.bottom() + suggest::GAP) * scale).round() as i32,
        };
        // SAFETY: `origin` es un destino válido durante la llamada.
        let _ = unsafe { ClientToScreen(self.hwnd, &mut origin) };
        let width = (field.width * scale).round() as i32;
        let height = (suggest::height_dip(rows) * scale).round() as i32;
        crate::floating::show(hwnd, origin.x, origin.y, width, height);
        // SAFETY: ventana propia.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }

    fn hide_suggestions(&self) {
        if let Some(hwnd) = self.suggest_hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        let mut list = self.suggest.borrow_mut();
        list.items.clear();
        list.selected = None;
        list.hover = None;
    }

    /// Esc con la lista abierta: la cierra y devuelve lo escrito al campo. `false` si no
    /// estaba abierta.
    fn dismiss_suggestions(&self) -> bool {
        if !self.suggestions_visible() {
            return false;
        }
        let typed = {
            let list = self.suggest.borrow();
            list.selected.map(|_| list.typed.clone())
        };
        self.hide_suggestions();
        if let Some(typed) = typed {
            self.set_edit_text(&typed);
            self.caret_to_end();
        }
        true
    }

    /// Flecha abajo o arriba: elige otra fila y pone su dirección en el campo (o lo escrito,
    /// al pasar del último o del primero).
    fn step_suggestion(&self, down: bool) {
        let text = {
            let mut list = self.suggest.borrow_mut();
            // La fila de lo escrito (la primera) cuenta como elegida cuando no hay otra: es la
            // que abre Enter. Volver a ella deja en el campo lo escrito.
            let typed_first = list.items.first().is_some_and(suggest::is_typed_row);
            let current = if typed_first {
                list.selected.or(Some(0))
            } else {
                list.selected
            };
            list.selected = suggest::step(current, list.items.len(), down)
                .filter(|&row| !(typed_first && row == 0));
            match list.selected {
                Some(i) => list.items[i].url.clone(),
                None => list.typed.clone(),
            }
        };
        self.set_edit_text(&text);
        self.caret_to_end();
        self.redraw_suggestions();
    }

    /// Clic en una fila: la abre como si se hubiera escrito y pulsado Enter.
    fn choose_suggestion(&self, row: usize) {
        let url = self.suggest.borrow().items.get(row).map(|s| s.url.clone());
        if let Some(url) = url {
            self.set_edit_text(&url);
            self.submit_address();
        }
    }

    fn caret_to_end(&self) {
        // SAFETY: mensaje sin punteros a un control propio.
        unsafe {
            SendMessageW(
                self.edit,
                EM_SETSEL,
                Some(WPARAM(-1isize as usize)),
                Some(LPARAM(-1)),
            );
        }
    }

    fn redraw_suggestions(&self) {
        if let Some(hwnd) = self.suggest_hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn on_suggest_mouse_move(&self, hwnd: HWND, y_px: i32) {
        if !self.suggest_tracking.get() {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `track` está completo y vive durante la llamada.
            if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                self.suggest_tracking.set(true);
            }
        }
        let row = {
            let list = self.suggest.borrow();
            suggest::row_at(y_px as f32 / self.scale(), list.items.len())
        };
        if self.suggest.borrow().hover != row {
            self.suggest.borrow_mut().hover = row;
            self.redraw_suggestions();
        }
    }

    fn on_suggest_mouse_leave(&self) {
        self.suggest_tracking.set(false);
        if self.suggest.borrow_mut().hover.take().is_some() {
            self.redraw_suggestions();
        }
    }

    fn on_suggest_click(&self, y_px: i32) {
        let row = suggest::row_at(
            y_px as f32 / self.scale(),
            self.suggest.borrow().items.len(),
        );
        if let Some(row) = row {
            self.choose_suggestion(row);
        }
    }

    fn paint_suggestions(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `ps` es válido y se empareja con `EndPaint`.
        let _hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        let mut slot = self.suggest_renderer.borrow_mut();
        if slot.is_none() {
            match PopupRenderer::new(hwnd, dpi) {
                Ok(r) => *slot = Some(r),
                Err(err) => log::error!("no se pudo crear el dibujo de las sugerencias: {err}"),
            }
        }
        let mut lost = false;
        if let Some(renderer) = slot.as_ref() {
            renderer.set_dpi(dpi);
            let list = self.suggest.borrow();
            // El puntero manda sobre las flechas mientras está encima de una fila. Sin ninguna,
            // se resalta la fila de lo escrito: es lo que abre Enter.
            let typed_row = list
                .items
                .first()
                .is_some_and(suggest::is_typed_row)
                .then_some(0);
            let highlighted = list.hover.or(list.selected).or(typed_row);
            if let Err(err) = renderer.draw(&list.items, highlighted, list.typed.trim(), theme) {
                if err.code() == D2DERR_RECREATE_TARGET {
                    lost = true;
                } else {
                    log::error!("fallo al dibujar las sugerencias: {err}");
                }
            }
        }
        if lost {
            *slot = None;
        }
        drop(slot);
        // SAFETY: empareja el `BeginPaint` anterior.
        let _ = unsafe { EndPaint(hwnd, &ps) };
        if lost {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn resize_suggestions(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let mut slot = self.suggest_renderer.borrow_mut();
        if let Some(renderer) = slot.as_ref()
            && renderer
                .resize(
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                )
                .is_err()
        {
            // Se suelta; la próxima pintura lo recrea.
            *slot = None;
        }
    }
}

extern "system" fn suggest_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // La lista nunca toma la activación: el foco sigue en el campo de dirección.
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: la dueña de la lista es la ventana principal, de nuestra clase.
    let state = unsafe { GetParent(hwnd) }
        .ok()
        // SAFETY: `owner` es la ventana principal de nuestra clase (ver arriba).
        .and_then(|owner| unsafe { shared_state(owner) });
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    match (msg, state) {
        (WM_PAINT, Some(state)) => {
            state.paint_suggestions(hwnd);
            LRESULT(0)
        }
        (WM_SIZE, Some(state)) => {
            state.resize_suggestions(hwnd);
            LRESULT(0)
        }
        (WM_MOUSEMOVE, Some(state)) => {
            state.on_suggest_mouse_move(hwnd, y);
            LRESULT(0)
        }
        (WM_MOUSELEAVE, Some(state)) => {
            state.on_suggest_mouse_leave();
            LRESULT(0)
        }
        (WM_LBUTTONDOWN, Some(state)) => {
            state.on_suggest_click(y);
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---- Panel del escudo -----------------------------------------------------------------------

impl State {
    fn shield_panel_visible(&self) -> bool {
        self.shield_panel.borrow().is_some()
    }

    /// Abre el panel bajo el botón del escudo, con su borde derecho alineado al del botón. Sin
    /// activarlo: el foco sigue donde estaba. Toma la captura del ratón para que un clic fuera
    /// (incluso sobre la página web) lo cierre.
    fn show_shield_panel(&self, panel: ShieldPanel) {
        if self.fullscreen.get() || self.gate_on.get() {
            return;
        }
        self.hide_suggestions();
        *self.shield_panel.borrow_mut() = Some(ShieldPanelModel {
            panel,
            look: ShieldLook::default(),
        });
        let hwnd = match self.shield_panel_hwnd.get() {
            Some(hwnd) => hwnd,
            None => {
                let Some(hwnd) = shield_panel::create_window(self.hwnd, Some(shield_panel_proc))
                else {
                    log::warn!("no se pudo crear el panel del escudo");
                    *self.shield_panel.borrow_mut() = None;
                    return;
                };
                self.shield_panel_hwnd.set(Some(hwnd));
                hwnd
            }
        };
        self.place_shield_panel(hwnd);
        // SAFETY: ventana propia; la captura se suelta al cerrar el panel o al perderla.
        unsafe { SetCapture(hwnd) };
        // SAFETY: ventana propia.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }

    /// Pone el panel bajo el botón del escudo, con el alto que piden sus permisos.
    fn place_shield_panel(&self, hwnd: HWND) {
        let scale = self.scale();
        let button = self.layout().shield;
        let rows = self
            .shield_panel
            .borrow()
            .as_ref()
            .map_or(0, |model| model.panel.permissions.len());
        let width = (shield_panel::WIDTH * scale).round() as i32;
        let height = (shield_panel::height(rows) * scale).round() as i32;
        let mut origin = POINT {
            x: (button.right() * scale).round() as i32 - width,
            y: ((button.bottom() + shield_panel::GAP) * scale).round() as i32,
        };
        // SAFETY: `origin` es un destino válido durante la llamada.
        let _ = unsafe { ClientToScreen(self.hwnd, &mut origin) };
        // Con muchos permisos en una pantalla baja sube lo necesario para verse entero.
        let work = avisos::work_area(&RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x + width,
            bottom: origin.y + height,
        });
        let y = origin.y.min(work.bottom - height).max(work.top);
        crate::floating::show(hwnd, origin.x, y, width, height);
    }

    fn hide_shield_panel(&self) {
        // Todo lo que cierra el panel del escudo cierra también el de cuentas junto al campo.
        self.hide_field_panel();
        // Todo lo que cierra el panel del escudo (mover o cambiar el tamaño de la ventana, abrir
        // un menú o un diálogo, perder la activación) cierra también el de descargas.
        self.hide_downloads_panel();
        if self.shield_panel.borrow_mut().take().is_none() {
            return;
        }
        if let Some(hwnd) = self.shield_panel_hwnd.get() {
            // SAFETY: consulta sin punteros; la captura solo se suelta si es del panel.
            if unsafe { GetCapture() } == hwnd {
                // SAFETY: libera la captura propia.
                let _ = unsafe { ReleaseCapture() };
            }
            // SAFETY: ventana propia.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
    }

    /// Pone al día el panel abierto con el sitio de la pestaña activa. Sin sitio, o con otro
    /// host, se cierra; si no, solo cambian la cifra y el estado de pausa.
    fn sync_shield_panel(&self, panel: Option<ShieldPanel>) {
        let (changed, resized) = {
            let mut slot = self.shield_panel.borrow_mut();
            let Some(open) = slot.as_mut() else {
                return;
            };
            match panel {
                Some(new) if new.host == open.panel.host => {
                    let changed = open.panel != new;
                    let resized = open.panel.permissions.len() != new.permissions.len();
                    open.panel = new;
                    if resized {
                        open.look.keep(open.panel.permissions.len());
                    }
                    (changed, resized)
                }
                _ => {
                    drop(slot);
                    self.hide_shield_panel();
                    return;
                }
            }
        };
        if resized && let Some(hwnd) = self.shield_panel_hwnd.get() {
            self.place_shield_panel(hwnd);
        }
        if changed {
            self.redraw_shield_panel();
        }
    }

    fn redraw_shield_panel(&self) {
        if let Some(hwnd) = self.shield_panel_hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    /// Acción de un control: cierra el panel y avisa a quien integra.
    fn activate_shield_panel(&self, control: ShieldControl) {
        self.hide_shield_panel();
        self.emit(match control {
            ShieldControl::Pause => ShellEvent::ShieldToggleRequested,
            ShieldControl::Permission(index) => ShellEvent::SitePermissionToggled(index),
        });
    }

    /// Tecla con el panel abierto. `true` si la atendió: Esc cierra; Enter y Espacio activan
    /// el control con el foco; Tab pasa al siguiente.
    fn shield_panel_key(&self, vk: u16) -> bool {
        match vk {
            v if v == VK_ESCAPE.0 => {
                self.hide_shield_panel();
                true
            }
            v if v == VK_RETURN.0 || v == VK_SPACE.0 => {
                let focus = self.shield_panel.borrow().as_ref().map(|m| m.look.focus);
                self.activate_shield_panel(focus.unwrap_or_default());
                true
            }
            v if v == VK_TAB.0 => {
                let back = key_down(VK_SHIFT.0);
                if let Some(model) = self.shield_panel.borrow_mut().as_mut() {
                    let rows = model.panel.permissions.len();
                    model.look.focus = shield_panel::step(model.look.focus, rows, back);
                }
                self.redraw_shield_panel();
                true
            }
            _ => false,
        }
    }

    /// Ratón sobre el panel (con la captura también llegan los movimientos y clics de fuera,
    /// con coordenadas fuera de la ventana). `down`: `Some(true)` al presionar, `Some(false)`
    /// al soltar, `None` al mover.
    fn on_shield_panel_mouse(&self, x_px: i32, y_px: i32, down: Option<bool>) {
        let scale = self.scale();
        let (x, y) = (x_px as f32 / scale, y_px as f32 / scale);
        let mut slot = self.shield_panel.borrow_mut();
        let Some(model) = slot.as_mut() else {
            return;
        };
        let rows = model.panel.permissions.len();
        let inside = (0.0..shield_panel::WIDTH).contains(&x)
            && (0.0..shield_panel::height(rows)).contains(&y);
        let over = if inside {
            shield_panel::hit(x, y, rows)
        } else {
            None
        };
        let before = model.look;
        model.look.hover = over;
        let mut activate = None;
        match down {
            // Presionar fuera del panel lo cierra (el clic no llega a lo de abajo).
            Some(true) if !inside => {
                drop(slot);
                self.hide_shield_panel();
                return;
            }
            Some(true) => model.look.pressed = over,
            Some(false) => {
                activate = over.filter(|_| model.look.pressed == over);
                model.look.pressed = None;
            }
            None => {}
        }
        let repaint = before != model.look;
        drop(slot);
        if repaint {
            self.redraw_shield_panel();
        }
        if let Some(control) = activate {
            self.activate_shield_panel(control);
        }
    }

    fn paint_shield_panel(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `ps` es válido y se empareja con `EndPaint`.
        let _hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        let mut slot = self.shield_panel_renderer.borrow_mut();
        if slot.is_none() {
            match PanelRenderer::new(hwnd, dpi) {
                Ok(r) => *slot = Some(r),
                Err(err) => log::error!("no se pudo crear el dibujo del panel del escudo: {err}"),
            }
        }
        let mut lost = false;
        if let Some(renderer) = slot.as_ref()
            && let Some(model) = self.shield_panel.borrow().as_ref()
        {
            renderer.set_dpi(dpi);
            if let Err(err) = renderer.draw(&model.panel, model.look, theme) {
                if err.code() == D2DERR_RECREATE_TARGET {
                    lost = true;
                } else {
                    log::error!("fallo al dibujar el panel del escudo: {err}");
                }
            }
        }
        if lost {
            *slot = None;
        }
        drop(slot);
        // SAFETY: empareja el `BeginPaint` anterior.
        let _ = unsafe { EndPaint(hwnd, &ps) };
        if lost {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn resize_shield_panel(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let mut slot = self.shield_panel_renderer.borrow_mut();
        if let Some(renderer) = slot.as_ref()
            && renderer
                .resize(
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                )
                .is_err()
        {
            *slot = None;
        }
    }
}

extern "system" fn shield_panel_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // El panel nunca toma la activación.
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: la dueña del panel es la ventana principal, de nuestra clase.
    let state = unsafe { GetParent(hwnd) }
        .ok()
        // SAFETY: `owner` es la ventana principal de nuestra clase (ver arriba).
        .and_then(|owner| unsafe { shared_state(owner) });
    let (x, y) = lparam_xy(lparam);
    match (msg, state) {
        (WM_PAINT, Some(state)) => {
            state.paint_shield_panel(hwnd);
            LRESULT(0)
        }
        (WM_SIZE, Some(state)) => {
            state.resize_shield_panel(hwnd);
            LRESULT(0)
        }
        (WM_MOUSEMOVE, Some(state)) => {
            state.on_shield_panel_mouse(x, y, None);
            LRESULT(0)
        }
        (WM_LBUTTONDOWN, Some(state)) => {
            state.on_shield_panel_mouse(x, y, Some(true));
            LRESULT(0)
        }
        (WM_LBUTTONUP, Some(state)) => {
            state.on_shield_panel_mouse(x, y, Some(false));
            LRESULT(0)
        }
        // Otra ventana tomó la captura (o se perdió): el panel se cierra.
        (WM_CAPTURECHANGED, Some(state)) => {
            if lparam.0 != hwnd.0 as isize {
                state.hide_shield_panel();
            }
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---- Aviso de permisos ----------------------------------------------------------------------

impl State {
    fn permission_visible(&self) -> bool {
        self.permission.borrow().is_some()
    }

    /// Rectángulo del aviso en píxeles de pantalla: `(x, y, ancho, alto)`.
    fn permission_rect_px(&self, lines: usize) -> (i32, i32, i32, i32) {
        let scale = self.scale();
        let (client_w, _) = self.client_px();
        let (x, y) = permission_panel::origin(self.layout().address, client_w as f32 / scale);
        let mut origin = POINT {
            x: (x * scale).round() as i32,
            y: (y * scale).round() as i32,
        };
        // SAFETY: `origin` es un destino válido durante la llamada.
        let _ = unsafe { ClientToScreen(self.hwnd, &mut origin) };
        (
            origin.x,
            origin.y,
            (permission_panel::WIDTH * scale).round() as i32,
            (permission_panel::height(lines) * scale).round() as i32,
        )
    }

    fn show_permission(&self, prompt: PermissionPrompt) -> bool {
        if self.fullscreen.get() || self.gate_on.get() || prompt.lines.is_empty() {
            return false;
        }
        // El aviso de permisos manda: si el de guardar estaba abierto, cede su lugar (quien
        // integra puede volver a mostrarlo después).
        self.answer_save(SaveChoice::Displaced);
        let hwnd = match self.permission_hwnd.get() {
            Some(hwnd) => hwnd,
            None => {
                let Some(hwnd) = permission_panel::create_window(self.hwnd, Some(permission_proc))
                else {
                    log::warn!("no se pudo crear el aviso de permisos");
                    return false;
                };
                self.permission_hwnd.set(Some(hwnd));
                hwnd
            }
        };
        self.hide_suggestions();
        self.hide_shield_panel();
        let lines = prompt.lines.len();
        *self.permission.borrow_mut() = Some(PermissionModel {
            prompt,
            look: permission_panel::Look::default(),
            opened: Instant::now(),
        });
        let (x, y, width, height) = self.permission_rect_px(lines);
        crate::floating::show(hwnd, x, y, width, height);
        // SAFETY: ventana propia.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        true
    }

    /// Vuelve a colocar el aviso abierto (la ventana se movió, cambió de tamaño o de DPI).
    fn place_permission(&self) {
        let Some(hwnd) = self.permission_hwnd.get() else {
            return;
        };
        let lines = match self.permission.borrow().as_ref() {
            Some(model) => model.prompt.lines.len(),
            None => return,
        };
        let (x, y, width, height) = self.permission_rect_px(lines);
        // SAFETY: ventana propia; sin activarla ni cambiar su orden.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                None,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        // SAFETY: ventana propia.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }

    /// Cierra el aviso sin emitir respuesta. `true` si estaba abierto.
    fn hide_permission(&self) -> bool {
        if self.permission.borrow_mut().take().is_none() {
            return false;
        }
        if let Some(hwnd) = self.permission_hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        true
    }

    /// La persona respondió: se cierra el aviso y se avisa a quien integra.
    fn answer_permission(&self, choice: PermissionChoice) {
        if self.hide_permission() {
            self.emit(ShellEvent::PermissionAnswered(choice));
        }
    }

    /// Tecla con el aviso abierto. Solo Esc la atiende: cierra como "Bloquear esta vez".
    /// Ninguna otra tecla concede nada.
    fn permission_key(&self, vk: u16) -> bool {
        if vk == VK_ESCAPE.0 {
            self.answer_permission(PermissionChoice::Dismiss);
            true
        } else {
            false
        }
    }

    /// Ratón sobre el aviso. `down`: `Some(true)` al presionar, `Some(false)` al soltar,
    /// `None` al mover; `leave` al salir el puntero.
    fn on_permission_mouse(&self, x_px: i32, y_px: i32, down: Option<bool>, leave: bool) {
        let scale = self.scale();
        let (x, y) = (x_px as f32 / scale, y_px as f32 / scale);
        let mut slot = self.permission.borrow_mut();
        let Some(model) = slot.as_mut() else {
            return;
        };
        let target = if leave {
            None
        } else {
            permission_panel::hit(x, y, model.prompt.lines.len())
        };
        let before = model.look;
        model.look.hover = target;
        let mut chosen = None;
        match down {
            // Un clic recién aparecido el aviso iba dirigido a la página: no cuenta.
            Some(true) if !permission_panel::accepts_click(model.opened.elapsed()) => {
                model.look.pressed = None;
            }
            Some(true) => model.look.pressed = target,
            Some(false) => {
                if model.look.pressed.is_some() && model.look.pressed == target {
                    chosen = target;
                }
                model.look.pressed = None;
            }
            None => {}
        }
        let repaint = before != model.look;
        drop(slot);
        if repaint && let Some(hwnd) = self.permission_hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
        if let Some(hit) = chosen {
            self.answer_permission(match hit {
                permission_panel::Hit::Allow => PermissionChoice::Allow,
                permission_panel::Hit::Block => PermissionChoice::Block,
                permission_panel::Hit::Close => PermissionChoice::Dismiss,
            });
        }
    }

    fn paint_permission(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `ps` es válido y se empareja con `EndPaint`.
        let _hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        let mut slot = self.permission_renderer.borrow_mut();
        if slot.is_none() {
            match PromptRenderer::new(hwnd, dpi) {
                Ok(r) => *slot = Some(r),
                Err(err) => log::error!("no se pudo crear el dibujo del aviso de permisos: {err}"),
            }
        }
        let mut lost = false;
        if let Some(renderer) = slot.as_ref()
            && let Some(model) = self.permission.borrow().as_ref()
        {
            renderer.set_dpi(dpi);
            if let Err(err) = renderer.draw(&model.prompt, model.look, theme) {
                if err.code() == D2DERR_RECREATE_TARGET {
                    lost = true;
                } else {
                    log::error!("fallo al dibujar el aviso de permisos: {err}");
                }
            }
        }
        if lost {
            *slot = None;
        }
        drop(slot);
        // SAFETY: empareja el `BeginPaint` anterior.
        let _ = unsafe { EndPaint(hwnd, &ps) };
        if lost {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn resize_permission(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let mut slot = self.permission_renderer.borrow_mut();
        if let Some(renderer) = slot.as_ref()
            && renderer
                .resize(
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                )
                .is_err()
        {
            *slot = None;
        }
    }
}

extern "system" fn permission_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // El aviso nunca toma la activación.
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: la dueña del aviso es la ventana principal, de nuestra clase.
    let state = unsafe { GetParent(hwnd) }
        .ok()
        // SAFETY: `owner` es la ventana principal de nuestra clase (ver arriba).
        .and_then(|owner| unsafe { shared_state(owner) });
    let (x, y) = lparam_xy(lparam);
    match (msg, state) {
        (WM_PAINT, Some(state)) => {
            state.paint_permission(hwnd);
            LRESULT(0)
        }
        (WM_SIZE, Some(state)) => {
            state.resize_permission(hwnd);
            LRESULT(0)
        }
        (WM_MOUSEMOVE, Some(state)) => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `track` es válido durante la llamada; pedir el aviso de salida varias
            // veces es inocuo.
            let _ = unsafe { TrackMouseEvent(&mut track) };
            state.on_permission_mouse(x, y, None, false);
            LRESULT(0)
        }
        (WM_MOUSELEAVE, Some(state)) => {
            state.on_permission_mouse(x, y, None, true);
            LRESULT(0)
        }
        (WM_LBUTTONDOWN, Some(state)) => {
            state.on_permission_mouse(x, y, Some(true), false);
            LRESULT(0)
        }
        (WM_LBUTTONUP, Some(state)) => {
            state.on_permission_mouse(x, y, Some(false), false);
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---- Aviso de guardar -----------------------------------------------------------------------

impl State {
    fn save_visible(&self) -> bool {
        self.save.borrow().is_some()
    }

    /// Rectángulo del aviso en píxeles de pantalla: `(x, y, ancho, alto)`.
    fn save_rect_px(&self, lines: usize) -> (i32, i32, i32, i32) {
        let scale = self.scale();
        let (client_w, _) = self.client_px();
        let (x, y) = save_panel::origin(self.layout().address, client_w as f32 / scale);
        let mut origin = POINT {
            x: (x * scale).round() as i32,
            y: (y * scale).round() as i32,
        };
        // SAFETY: `origin` es un destino válido durante la llamada.
        let _ = unsafe { ClientToScreen(self.hwnd, &mut origin) };
        (
            origin.x,
            origin.y,
            (save_panel::WIDTH * scale).round() as i32,
            (save_panel::height(lines) * scale).round() as i32,
        )
    }

    fn show_save_prompt(&self, prompt: SavePrompt) -> bool {
        // Con un aviso de permisos abierto este no cabe: el de permisos tiene prioridad.
        if self.fullscreen.get() || self.gate_on.get() || self.permission_visible() {
            return false;
        }
        let hwnd = match self.save_hwnd.get() {
            Some(hwnd) => hwnd,
            None => {
                let Some(hwnd) = save_panel::create_window(self.hwnd, Some(save_proc)) else {
                    log::warn!("no se pudo crear el aviso de guardar");
                    return false;
                };
                self.save_hwnd.set(Some(hwnd));
                hwnd
            }
        };
        // Un aviso anterior que se reemplaza se descarta como `Dismiss`.
        self.answer_save(SaveChoice::Dismiss);
        self.hide_suggestions();
        self.hide_shield_panel();
        let lines = prompt.lines.len();
        *self.save.borrow_mut() = Some(SaveModel {
            prompt,
            look: save_panel::Look::default(),
            opened: Instant::now(),
        });
        let (x, y, width, height) = self.save_rect_px(lines);
        crate::floating::show(hwnd, x, y, width, height);
        // SAFETY: ventana propia.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        true
    }

    /// Vuelve a colocar el aviso abierto (la ventana se movió, cambió de tamaño o de DPI).
    fn place_save(&self) {
        let Some(hwnd) = self.save_hwnd.get() else {
            return;
        };
        let lines = match self.save.borrow().as_ref() {
            Some(model) => model.prompt.lines.len(),
            None => return,
        };
        let (x, y, width, height) = self.save_rect_px(lines);
        // SAFETY: ventana propia; sin activarla ni cambiar su orden.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                None,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        // SAFETY: ventana propia.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }

    /// Cierra el aviso sin emitir respuesta. `true` si estaba abierto.
    fn hide_save(&self) -> bool {
        if self.save.borrow_mut().take().is_none() {
            return false;
        }
        if let Some(hwnd) = self.save_hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        true
    }

    /// La persona respondió (o el aviso cedió su lugar): se cierra y se avisa a quien integra.
    fn answer_save(&self, choice: SaveChoice) {
        if self.hide_save() {
            self.emit(ShellEvent::SaveAnswered(choice));
        }
    }

    /// Tecla con el aviso abierto. Solo Esc la atiende: cierra como `Dismiss`. Ninguna otra
    /// tecla guarda nada.
    fn save_key(&self, vk: u16) -> bool {
        if vk == VK_ESCAPE.0 {
            self.answer_save(SaveChoice::Dismiss);
            true
        } else {
            false
        }
    }

    /// Ratón sobre el aviso. `down`: `Some(true)` al presionar, `Some(false)` al soltar,
    /// `None` al mover; `leave` al salir el puntero.
    fn on_save_mouse(&self, x_px: i32, y_px: i32, down: Option<bool>, leave: bool) {
        let scale = self.scale();
        let (x, y) = (x_px as f32 / scale, y_px as f32 / scale);
        let mut slot = self.save.borrow_mut();
        let Some(model) = slot.as_mut() else {
            return;
        };
        let target = if leave {
            None
        } else {
            save_panel::hit(x, y, model.prompt.lines.len())
        };
        let before = model.look;
        model.look.hover = target;
        let mut chosen = None;
        match down {
            // Un clic recién aparecido el aviso iba dirigido a la página: no cuenta.
            Some(true) if !save_panel::accepts_click(model.opened.elapsed()) => {
                model.look.pressed = None;
            }
            Some(true) => model.look.pressed = target,
            Some(false) => {
                if model.look.pressed.is_some() && model.look.pressed == target {
                    chosen = target;
                }
                model.look.pressed = None;
            }
            None => {}
        }
        let repaint = before != model.look;
        drop(slot);
        if repaint && let Some(hwnd) = self.save_hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
        if let Some(hit) = chosen {
            self.answer_save(match hit {
                save_panel::Hit::Primary => SaveChoice::Save,
                save_panel::Hit::NotNow => SaveChoice::NotNow,
                save_panel::Hit::Never => SaveChoice::Never,
                save_panel::Hit::Close => SaveChoice::Dismiss,
            });
        }
    }

    fn paint_save(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `ps` es válido y se empareja con `EndPaint`.
        let _hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        let mut slot = self.save_renderer.borrow_mut();
        if slot.is_none() {
            match SaveRenderer::new(hwnd, dpi) {
                Ok(r) => *slot = Some(r),
                Err(err) => log::error!("no se pudo crear el dibujo del aviso de guardar: {err}"),
            }
        }
        let mut lost = false;
        if let Some(renderer) = slot.as_ref()
            && let Some(model) = self.save.borrow().as_ref()
        {
            renderer.set_dpi(dpi);
            if let Err(err) = renderer.draw(&model.prompt, model.look, theme) {
                if err.code() == D2DERR_RECREATE_TARGET {
                    lost = true;
                } else {
                    log::error!("fallo al dibujar el aviso de guardar: {err}");
                }
            }
        }
        if lost {
            *slot = None;
        }
        drop(slot);
        // SAFETY: empareja el `BeginPaint` anterior.
        let _ = unsafe { EndPaint(hwnd, &ps) };
        if lost {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn resize_save(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let mut slot = self.save_renderer.borrow_mut();
        if let Some(renderer) = slot.as_ref()
            && renderer
                .resize(
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                )
                .is_err()
        {
            *slot = None;
        }
    }
}

extern "system" fn save_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // El aviso nunca toma la activación.
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: la dueña del aviso es la ventana principal, de nuestra clase.
    let state = unsafe { GetParent(hwnd) }
        .ok()
        // SAFETY: `owner` es la ventana principal de nuestra clase (ver arriba).
        .and_then(|owner| unsafe { shared_state(owner) });
    let (x, y) = lparam_xy(lparam);
    match (msg, state) {
        (WM_PAINT, Some(state)) => {
            state.paint_save(hwnd);
            LRESULT(0)
        }
        (WM_SIZE, Some(state)) => {
            state.resize_save(hwnd);
            LRESULT(0)
        }
        (WM_MOUSEMOVE, Some(state)) => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `track` es válido durante la llamada; pedir el aviso de salida varias
            // veces es inocuo.
            let _ = unsafe { TrackMouseEvent(&mut track) };
            state.on_save_mouse(x, y, None, false);
            LRESULT(0)
        }
        (WM_MOUSELEAVE, Some(state)) => {
            state.on_save_mouse(x, y, None, true);
            LRESULT(0)
        }
        (WM_LBUTTONDOWN, Some(state)) => {
            state.on_save_mouse(x, y, Some(true), false);
            LRESULT(0)
        }
        (WM_LBUTTONUP, Some(state)) => {
            state.on_save_mouse(x, y, Some(false), false);
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---- Panel de cuentas junto al campo ---------------------------------------------------------

impl State {
    fn field_visible(&self) -> bool {
        self.field.borrow().is_some()
    }

    fn show_field_panel(&self, mut panel: FieldPanel, field: Rect) -> bool {
        if panel.rows.is_empty()
            || self.fullscreen.get()
            || self.gate_on.get()
            || self.permission_visible()
            || self.save_visible()
        {
            return false;
        }
        let content = self.content_rect();
        let Some(anchor) = field_panel::field_in_client(content, field) else {
            return false;
        };
        panel.rows.truncate(field_panel::MAX_ROWS);
        let hwnd = match self.field_hwnd.get() {
            Some(hwnd) => hwnd,
            None => {
                let Some(hwnd) = field_panel::create_window(self.hwnd, Some(field_proc)) else {
                    log::warn!("no se pudo crear el panel junto al campo");
                    return false;
                };
                self.field_hwnd.set(Some(hwnd));
                hwnd
            }
        };
        // Cierra lo que hubiera abierto (también un panel anterior, que se reemplaza).
        self.hide_suggestions();
        self.hide_shield_panel();
        let scale = self.scale();
        let width = field_panel::width_for(anchor.width as f32 / scale);
        let row = field_panel::row_height(&panel);
        let height = field_panel::height(panel.rows.len(), row);
        let (x, y) = field_panel::place(
            RectF::new(
                anchor.x as f32 / scale,
                anchor.y as f32 / scale,
                anchor.width as f32 / scale,
                anchor.height as f32 / scale,
            ),
            RectF::new(
                content.x as f32 / scale,
                content.y as f32 / scale,
                content.width as f32 / scale,
                content.height as f32 / scale,
            ),
            width,
            height,
        );
        let mut origin = POINT {
            x: (x * scale).round() as i32,
            y: (y * scale).round() as i32,
        };
        // SAFETY: `origin` es un destino válido durante la llamada.
        let _ = unsafe { ClientToScreen(self.hwnd, &mut origin) };
        let selectable = field_panel::selectable(&panel);
        *self.field.borrow_mut() = Some(FieldModel {
            panel,
            width,
            row,
            selectable,
            look: field_panel::Look::default(),
            opened: Instant::now(),
        });
        crate::floating::show(
            hwnd,
            origin.x,
            origin.y,
            (width * scale).round() as i32,
            (height * scale).round() as i32,
        );
        // SAFETY: ventana propia.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        true
    }

    /// Cierra el panel sin emitir respuesta. `true` si estaba abierto.
    fn hide_field_panel(&self) -> bool {
        if self.field.borrow_mut().take().is_none() {
            return false;
        }
        if let Some(hwnd) = self.field_hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        true
    }

    /// Ratón sobre el panel. `down`: `Some(true)` al presionar, `Some(false)` al soltar,
    /// `None` al mover; `leave` al salir el puntero.
    fn on_field_mouse(&self, x_px: i32, y_px: i32, down: Option<bool>, leave: bool) {
        let scale = self.scale();
        let (x, y) = (x_px as f32 / scale, y_px as f32 / scale);
        let mut slot = self.field.borrow_mut();
        let Some(model) = slot.as_mut() else {
            return;
        };
        let target = if leave {
            None
        } else {
            field_panel::hit(x, y, model.width, model.row, &model.selectable)
        };
        let before = model.look;
        model.look.hover = target;
        let mut chosen = None;
        match down {
            // Un clic recién aparecido el panel iba dirigido a la página: no cuenta.
            Some(true) if !field_panel::accepts_click(model.opened.elapsed()) => {
                model.look.pressed = None;
            }
            Some(true) => model.look.pressed = target,
            Some(false) => {
                if model.look.pressed.is_some() && model.look.pressed == target {
                    chosen = target.map(|i| model.panel.rows[i].command);
                }
                model.look.pressed = None;
            }
            None => {}
        }
        let repaint = before != model.look;
        drop(slot);
        if repaint && let Some(hwnd) = self.field_hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
        if let Some(command) = chosen {
            self.hide_field_panel();
            self.emit(ShellEvent::FieldPicked(command));
        }
    }

    fn paint_field(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `ps` es válido y se empareja con `EndPaint`.
        let _hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        let mut slot = self.field_renderer.borrow_mut();
        if slot.is_none() {
            match FieldRenderer::new(hwnd, dpi) {
                Ok(r) => *slot = Some(r),
                Err(err) => {
                    log::error!("no se pudo crear el dibujo del panel junto al campo: {err}");
                }
            }
        }
        let mut lost = false;
        if let Some(renderer) = slot.as_ref()
            && let Some(model) = self.field.borrow().as_ref()
        {
            renderer.set_dpi(dpi);
            if let Err(err) = renderer.draw(&model.panel, model.width, model.look, theme) {
                if err.code() == D2DERR_RECREATE_TARGET {
                    lost = true;
                } else {
                    log::error!("fallo al dibujar el panel junto al campo: {err}");
                }
            }
        }
        if lost {
            *slot = None;
        }
        drop(slot);
        // SAFETY: empareja el `BeginPaint` anterior.
        let _ = unsafe { EndPaint(hwnd, &ps) };
        if lost {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn resize_field(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let mut slot = self.field_renderer.borrow_mut();
        if let Some(renderer) = slot.as_ref()
            && renderer
                .resize(
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                )
                .is_err()
        {
            *slot = None;
        }
    }
}

extern "system" fn field_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // El panel nunca toma la activación.
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: la dueña del panel es la ventana principal, de nuestra clase.
    let state = unsafe { GetParent(hwnd) }
        .ok()
        // SAFETY: `owner` es la ventana principal de nuestra clase (ver arriba).
        .and_then(|owner| unsafe { shared_state(owner) });
    let (x, y) = lparam_xy(lparam);
    match (msg, state) {
        (WM_PAINT, Some(state)) => {
            state.paint_field(hwnd);
            LRESULT(0)
        }
        (WM_SIZE, Some(state)) => {
            state.resize_field(hwnd);
            LRESULT(0)
        }
        (WM_MOUSEMOVE, Some(state)) => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `track` es válido durante la llamada; pedir el aviso de salida varias
            // veces es inocuo.
            let _ = unsafe { TrackMouseEvent(&mut track) };
            state.on_field_mouse(x, y, None, false);
            LRESULT(0)
        }
        (WM_MOUSELEAVE, Some(state)) => {
            state.on_field_mouse(x, y, None, true);
            LRESULT(0)
        }
        (WM_LBUTTONDOWN, Some(state)) => {
            state.on_field_mouse(x, y, Some(true), false);
            LRESULT(0)
        }
        (WM_LBUTTONUP, Some(state)) => {
            state.on_field_mouse(x, y, Some(false), false);
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---- Selector de persona --------------------------------------------------------------------

impl State {
    /// Zona del selector en píxeles `(x, y, ancho, alto)`: todo lo que queda bajo la barra de
    /// pestañas (en pantalla completa, todo el cliente).
    fn gate_rect_px(&self) -> (i32, i32, i32, i32) {
        let (width, height) = self.client_px();
        let top = if self.fullscreen.get() {
            0
        } else {
            ((layout::TAB_BAR_HEIGHT * self.scale()).round() as i32).min(height)
        };
        (0, top, width.max(0), (height - top).max(0))
    }

    /// Disposición del selector para el tamaño actual de su ventana.
    fn gate_layout(&self) -> Option<GateLayout> {
        let hwnd = self.gate_hwnd.get()?;
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let scale = self.scale();
        let guard = self.gate.try_borrow().ok()?;
        let model = guard.as_ref()?;
        Some(gate::compute(
            (rect.right - rect.left) as f32 / scale,
            (rect.bottom - rect.top) as f32 / scale,
            model.cards.len(),
            model.cards.iter().any(|c| c.locked),
        ))
    }

    /// Tarjeta con el campo de clave abierto, si hay.
    fn gate_open(&self) -> Option<usize> {
        self.gate.try_borrow().ok()?.as_ref()?.open
    }

    fn invalidate_gate(&self, erase_edit: bool) {
        if let Some(hwnd) = self.gate_hwnd.get() {
            // SAFETY: ventanas propias.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
        if erase_edit && let Some(edit) = self.gate_edit.get() {
            // SAFETY: control propio; el fondo se repinta con los colores del tema nuevo.
            let _ = unsafe { InvalidateRect(Some(edit), None, true) };
        }
    }

    fn show_gate(&self, cards: Vec<PersonaCard>) {
        if cards.is_empty() {
            log::warn!("el selector de persona no tiene tarjetas");
            return;
        }
        self.hide_suggestions();
        self.hide_shield_panel();
        self.destroy_gate_window();
        let Some(hwnd) = create_gate_window(self.hwnd) else {
            log::error!("no se pudo crear el selector de persona");
            return;
        };
        let dpi = self.model.borrow().dpi;
        let font = make_edit_font(dpi);
        // SAFETY: con `None` devuelve el módulo del ejecutable actual.
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .map(Into::into)
            .unwrap_or_default();
        // SAFETY: la ventana padre es la recién creada; la clase `EDIT` es del sistema. Sin
        // `WS_VISIBLE`: el campo aparece al abrir una tarjeta con clave.
        let edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                None,
                WINDOW_STYLE(
                    WS_CHILD.0
                        | WS_CLIPSIBLINGS.0
                        | ES_AUTOHSCROLL as u32
                        | ES_LEFT as u32
                        | ES_PASSWORD as u32,
                ),
                0,
                0,
                0,
                0,
                Some(hwnd),
                Some(HMENU(GATE_EDIT_ID as *mut _)),
                Some(instance),
                None,
            )
        };
        let edit = match edit {
            Ok(edit) => edit,
            Err(err) => {
                log::error!("no se pudo crear el campo de clave: {err}");
                // SAFETY: ventana y fuente propias, sin uso posterior.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                    let _ = DeleteObject(HGDIOBJ(font.0));
                }
                return;
            }
        };
        // SAFETY: control propio; la fuente la conserva `State` hasta destruirse el campo.
        unsafe {
            SendMessageW(
                edit,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            // El tope en unidades UTF-16; el de bytes se vigila en cada cambio.
            SendMessageW(
                edit,
                EM_SETLIMITTEXT,
                Some(WPARAM(MAX_PASSWORD_BYTES)),
                Some(LPARAM(0)),
            );
        }
        self.gate_hwnd.set(Some(hwnd));
        self.gate_edit.set(Some(edit));
        self.gate_font.set(Some(font));
        *self.gate.borrow_mut() = Some(GateModel {
            cards,
            hover: None,
            pressed: None,
            focus: Focus::Card(0),
            open: None,
            message: None,
            busy: false,
        });
        self.gate_on.set(true);
        {
            // Lo que estaba bajo el puntero en la barra ya no existe.
            let mut model = self.model.borrow_mut();
            model.hover = Target::None;
            model.pressed = Target::None;
            model.anim.clear_hover();
        }
        self.relayout_edit();
        self.relayout_gate();
        self.invalidate_chrome();
        self.sync_gate_focus(false);
    }

    /// Coloca el selector y su campo de clave según el tamaño actual.
    fn relayout_gate(&self) {
        let Some(hwnd) = self.gate_hwnd.get() else {
            return;
        };
        let (x, y, width, height) = self.gate_rect_px();
        // SAFETY: ventana propia; sin activarla ni cambiar su orden.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                None,
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
        self.place_gate_edit();
        self.invalidate_gate(false);
    }

    /// Muestra el campo de clave en su sitio si hay una tarjeta abierta; si no, lo esconde.
    fn place_gate_edit(&self) {
        let Some(edit) = self.gate_edit.get() else {
            return;
        };
        let Some(layout) = self.gate_layout().filter(|_| self.gate_open().is_some()) else {
            // SAFETY: control propio.
            let _ = unsafe { ShowWindow(edit, SW_HIDE) };
            return;
        };
        let scale = self.scale();
        let r = layout.edit_rect();
        // SAFETY: control propio.
        let _ = unsafe {
            SetWindowPos(
                edit,
                None,
                (r.x * scale).round() as i32,
                (r.y * scale).round() as i32,
                (r.width * scale).round() as i32,
                (r.height * scale).round() as i32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
    }

    /// Lleva el foco de Windows adonde lo marca el selector: el campo de clave, o la ventana
    /// del selector para tarjetas y botón. Sin `force`, solo si la ventana tiene el primer
    /// plano (tomar el foco de un control la activaría).
    fn sync_gate_focus(&self, force: bool) {
        if !force && !self.is_foreground() {
            return;
        }
        let focus = self
            .gate
            .try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|m| m.focus));
        let target = match focus {
            Some(Focus::Field) => self.gate_edit.get(),
            Some(_) => self.gate_hwnd.get(),
            None => None,
        };
        if let Some(target) = target {
            // SAFETY: ventana o control propio.
            let _ = unsafe { SetFocus(Some(target)) };
        }
    }

    fn is_foreground(&self) -> bool {
        // SAFETY: llamada sin punteros.
        (unsafe { GetForegroundWindow() }) == self.hwnd
    }

    /// Escala nueva: fuente del campo, dibujo y posiciones.
    fn apply_gate_dpi(&self, dpi: u32) {
        if !self.gate_on.get() {
            return;
        }
        if let Ok(slot) = self.gate_renderer.try_borrow()
            && let Some(renderer) = slot.as_ref()
        {
            renderer.set_dpi(dpi);
        }
        if let Some(edit) = self.gate_edit.get() {
            let font = make_edit_font(dpi);
            // SAFETY: el control es nuestro; se destruye la fuente anterior después de
            // reemplazarla.
            unsafe {
                SendMessageW(
                    edit,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
                if let Some(old) = self.gate_font.replace(Some(font)) {
                    let _ = DeleteObject(HGDIOBJ(old.0));
                }
            }
        }
    }

    /// Destruye la ventana del selector (y su campo) y suelta su fuente.
    fn destroy_gate_window(&self) {
        self.gate_edit.set(None);
        if let Some(hwnd) = self.gate_hwnd.take() {
            // SAFETY: ventana propia; destruirla destruye también su campo.
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        if let Some(font) = self.gate_font.take() {
            // SAFETY: la fuente es nuestra y el campo que la usaba ya no existe.
            let _ = unsafe { DeleteObject(HGDIOBJ(font.0)) };
        }
        if let Ok(mut slot) = self.gate_renderer.try_borrow_mut() {
            *slot = None;
        }
        self.gate_tracking.set(false);
    }

    fn hide_gate(&self) {
        if !self.gate_on.get() {
            return;
        }
        // Vacía el campo antes de destruirlo: lo escrito no queda en su memoria.
        self.clear_gate_edit_text();
        self.gate_on.set(false);
        if self.is_foreground() {
            // Sin esto el foco quedaría en una ventana que se destruye.
            // SAFETY: ventana propia.
            let _ = unsafe { SetFocus(Some(self.hwnd)) };
        }
        self.destroy_gate_window();
        if let Ok(mut model) = self.gate.try_borrow_mut() {
            *model = None;
        }
        self.relayout_edit();
        self.invalidate_chrome();
        self.update_content_rect();
    }

    fn clear_gate_edit_text(&self) {
        if let Some(edit) = self.gate_edit.get() {
            // SAFETY: control propio; cadena vacía estática.
            let _ = unsafe { SetWindowTextW(edit, w!("")) };
        }
    }

    fn set_gate_message(&self, message: Option<&str>) {
        if !self.gate_on.get() {
            return;
        }
        let (open, busy) = {
            let Ok(mut guard) = self.gate.try_borrow_mut() else {
                return;
            };
            let Some(model) = guard.as_mut() else { return };
            model.message = message.map(str::to_owned);
            let open = model.open.is_some();
            if open {
                model.focus = Focus::Field;
            }
            (open, model.busy)
        };
        if open {
            self.clear_gate_edit_text();
            if !busy {
                self.sync_gate_focus(false);
            }
        }
        self.invalidate_gate(false);
    }

    fn set_gate_busy(&self, busy: bool) {
        if !self.gate_on.get() {
            return;
        }
        let open = {
            let Ok(mut guard) = self.gate.try_borrow_mut() else {
                return;
            };
            let Some(model) = guard.as_mut() else { return };
            if model.busy == busy {
                return;
            }
            model.busy = busy;
            model.pressed = None;
            let open = model.open.is_some();
            if open && !busy {
                model.focus = Focus::Field;
            }
            open
        };
        if let Some(edit) = self.gate_edit.get() {
            // SAFETY: control propio.
            let _ = unsafe { EnableWindow(edit, !busy) };
        }
        if open && !busy {
            self.sync_gate_focus(false);
        }
        self.invalidate_gate(false);
    }

    /// Elige la tarjeta `index`: sin clave, avisa de inmediato; con clave, abre el campo.
    fn gate_choose(&self, index: usize) {
        let locked = {
            let Ok(mut guard) = self.gate.try_borrow_mut() else {
                return;
            };
            let Some(model) = guard.as_mut() else { return };
            let Some(card) = model.cards.get(index) else {
                return;
            };
            let locked = card.locked;
            if locked {
                if model.open != Some(index) {
                    model.message = None;
                }
                model.open = Some(index);
                model.focus = Focus::Field;
            } else {
                model.focus = Focus::Card(index);
            }
            locked
        };
        if !locked {
            self.emit(ShellEvent::PersonaChosen {
                index,
                password: None,
            });
            return;
        }
        self.clear_gate_edit_text();
        self.place_gate_edit();
        self.sync_gate_focus(false);
        self.invalidate_gate(false);
    }

    /// Cierra el campo de clave (Esc) y devuelve el foco a su tarjeta.
    fn gate_close_field(&self) {
        let closed = {
            let Ok(mut guard) = self.gate.try_borrow_mut() else {
                return;
            };
            let Some(model) = guard.as_mut() else { return };
            let Some(index) = model.open.take() else {
                return;
            };
            model.message = None;
            model.focus = Focus::Card(index);
            true
        };
        if closed {
            self.clear_gate_edit_text();
            self.place_gate_edit();
            self.sync_gate_focus(false);
            self.invalidate_gate(false);
        }
    }

    /// Lee la clave del campo, sin pasar de `MAX_PASSWORD_BYTES`. El búfer intermedio se
    /// sobrescribe antes de soltarlo.
    fn read_gate_password(&self) -> String {
        let Some(edit) = self.gate_edit.get() else {
            return String::new();
        };
        // SAFETY: el búfer tiene el tamaño pedido más el terminador.
        let mut buf = unsafe {
            let len = GetWindowTextLengthW(edit).max(0) as usize;
            let mut buf = vec![0u16; len + 1];
            let copied = GetWindowTextW(edit, &mut buf).max(0) as usize;
            buf.truncate(copied.min(len));
            buf
        };
        let text = String::from_utf16_lossy(&buf);
        buf.fill(0);
        std::hint::black_box(&buf);
        gate::clamp_utf8(&text, MAX_PASSWORD_BYTES).to_owned()
    }

    /// Enter en el campo o clic en "Abrir": avisa con la clave y vacía el campo.
    fn gate_submit(&self) {
        let index = {
            let Ok(guard) = self.gate.try_borrow() else {
                return;
            };
            match guard.as_ref() {
                Some(model) if !model.busy => model.open,
                _ => None,
            }
        };
        let Some(index) = index else { return };
        let text = self.read_gate_password();
        if text.is_empty() {
            self.set_gate_message(Some(EMPTY_PASSWORD_MESSAGE));
            return;
        }
        // La clave viaja solo en el evento: el campo queda vacío.
        self.clear_gate_edit_text();
        self.emit(ShellEvent::PersonaChosen {
            index,
            password: Some(Secret::new(text)),
        });
    }

    /// El texto del campo cambió: si pasa de `MAX_PASSWORD_BYTES`, se recorta.
    fn on_gate_edit_change(&self) {
        let Some(edit) = self.gate_edit.get() else {
            return;
        };
        // SAFETY: consulta sin punteros sobre un control propio.
        let units = unsafe { GetWindowTextLengthW(edit) };
        if units <= SAFE_PASSWORD_UNITS {
            return;
        }
        let text = self.read_gate_password();
        // `read_gate_password` ya recortó; si no cambió el largo, cabe.
        // SAFETY: igual que arriba.
        let current = unsafe { GetWindowTextLengthW(edit) };
        if text.encode_utf16().count() as i32 == current {
            return;
        }
        // SAFETY: control propio; el texto vive durante la llamada.
        unsafe {
            let _ = SetWindowTextW(edit, &HSTRING::from(text.as_str()));
            SendMessageW(
                edit,
                EM_SETSEL,
                Some(WPARAM(-1isize as usize)),
                Some(LPARAM(-1)),
            );
        }
    }

    /// Cambia el foco del teclado dentro del selector.
    fn gate_set_focus(&self, focus: Focus) {
        if let Ok(mut guard) = self.gate.try_borrow_mut()
            && let Some(model) = guard.as_mut()
        {
            model.focus = focus;
        }
        self.sync_gate_focus(true);
        self.invalidate_gate(false);
    }

    /// Tecla dirigida al selector. Devuelve `true` si quedó atendida.
    fn gate_key(&self, hwnd: HWND, vk: u16) -> bool {
        let in_edit = Some(hwnd) == self.gate_edit.get();
        if !in_edit && Some(hwnd) != self.gate_hwnd.get() {
            return false;
        }
        let (busy, focus, count, open) = {
            let Ok(guard) = self.gate.try_borrow() else {
                return false;
            };
            let Some(model) = guard.as_ref() else {
                return false;
            };
            let focus = if in_edit { Focus::Field } else { model.focus };
            (model.busy, focus, model.cards.len(), model.open)
        };
        if busy {
            return false;
        }
        let activate = |focus: Focus| match focus {
            Focus::Card(i) => self.gate_choose(i),
            Focus::Field | Focus::Button => self.gate_submit(),
        };
        match vk {
            v if v == VK_TAB.0 => {
                let back = key_down(VK_SHIFT.0);
                self.gate_set_focus(gate::next_focus(focus, count, open.is_some(), back));
                true
            }
            v if v == VK_ESCAPE.0 => {
                self.gate_close_field();
                true
            }
            v if v == VK_RETURN.0 => {
                activate(focus);
                true
            }
            v if v == VK_SPACE.0 && !in_edit => {
                activate(focus);
                true
            }
            v if !in_edit
                && (v == VK_LEFT.0 || v == VK_RIGHT.0 || v == VK_UP.0 || v == VK_DOWN.0) =>
            {
                if let Focus::Card(i) = focus
                    && let Some(layout) = self.gate_layout()
                {
                    let arrow = match v {
                        k if k == VK_LEFT.0 => Arrow::Left,
                        k if k == VK_RIGHT.0 => Arrow::Right,
                        k if k == VK_UP.0 => Arrow::Up,
                        _ => Arrow::Down,
                    };
                    let to = gate::arrow_target(i, count, layout.per_row, arrow);
                    self.gate_set_focus(Focus::Card(to));
                }
                true
            }
            _ => false,
        }
    }

    /// Elemento del selector bajo el punto `(x, y)` en píxeles de su ventana.
    fn gate_hit(&self, x_px: i32, y_px: i32) -> Option<GateHit> {
        let layout = self.gate_layout()?;
        let scale = self.scale();
        let (x, y) = (x_px as f32 / scale, y_px as f32 / scale);
        if let Some(i) = layout.card_at(x, y) {
            return Some(GateHit::Card(i));
        }
        (self.gate_open().is_some() && layout.button_hit(x, y)).then_some(GateHit::Button)
    }

    fn on_gate_mouse_move(&self, hwnd: HWND, x: i32, y: i32) {
        if !self.gate_tracking.get() {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `track` está completo y vive durante la llamada.
            if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                self.gate_tracking.set(true);
            }
        }
        let hit = self.gate_hit(x, y);
        let changed = {
            let Ok(mut guard) = self.gate.try_borrow_mut() else {
                return;
            };
            let Some(model) = guard.as_mut() else { return };
            let changed = model.hover != hit;
            model.hover = hit;
            changed
        };
        if changed {
            self.invalidate_gate(false);
        }
    }

    fn on_gate_mouse_leave(&self) {
        self.gate_tracking.set(false);
        if let Ok(mut guard) = self.gate.try_borrow_mut()
            && let Some(model) = guard.as_mut()
        {
            model.hover = None;
            model.pressed = None;
        }
        self.invalidate_gate(false);
    }

    fn on_gate_left_down(&self, x: i32, y: i32) {
        let hit = self.gate_hit(x, y);
        {
            let Ok(mut guard) = self.gate.try_borrow_mut() else {
                return;
            };
            let Some(model) = guard.as_mut() else { return };
            if model.busy {
                return;
            }
            model.pressed = hit;
            match hit {
                Some(GateHit::Card(i)) => model.focus = Focus::Card(i),
                Some(GateHit::Button) => model.focus = Focus::Button,
                None => {}
            }
        }
        self.sync_gate_focus(false);
        self.invalidate_gate(false);
    }

    fn on_gate_left_up(&self, x: i32, y: i32) {
        let hit = self.gate_hit(x, y);
        let pressed = {
            let Ok(mut guard) = self.gate.try_borrow_mut() else {
                return;
            };
            let Some(model) = guard.as_mut() else { return };
            if model.busy {
                return;
            }
            model.pressed.take()
        };
        // Se actúa solo si se suelta sobre lo mismo que se presionó. Lo de abajo puede ocultar
        // el selector: después no se toca nada.
        if pressed.is_some() && pressed == hit {
            match hit {
                Some(GateHit::Card(i)) => self.gate_choose(i),
                Some(GateHit::Button) => self.gate_submit(),
                None => {}
            }
        }
    }

    fn paint_gate(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `ps` es válido y se empareja con `EndPaint`.
        let _hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        let mut lost = false;
        if let Some(layout) = self.gate_layout()
            && let Ok(guard) = self.gate.try_borrow()
            && let Some(model) = guard.as_ref()
        {
            let mut slot = self.gate_renderer.borrow_mut();
            if slot.is_none() {
                match GateRenderer::new(hwnd, dpi) {
                    Ok(r) => *slot = Some(r),
                    Err(err) => log::error!("no se pudo crear el dibujo del selector: {err}"),
                }
            }
            if let Some(renderer) = slot.as_ref() {
                renderer.set_dpi(dpi);
                let view = GateView {
                    cards: &model.cards,
                    layout: &layout,
                    hover: match model.hover {
                        Some(GateHit::Card(i)) => Some(i),
                        _ => None,
                    },
                    focus: model.focus,
                    open: model.open,
                    message: model.message.as_deref(),
                    busy: model.busy,
                    button_hover: model.hover == Some(GateHit::Button),
                    theme,
                };
                if let Err(err) = renderer.draw(&view) {
                    if err.code() == D2DERR_RECREATE_TARGET {
                        lost = true;
                    } else {
                        log::error!("fallo al dibujar el selector: {err}");
                    }
                }
            }
            if lost {
                *slot = None;
            }
        }
        // SAFETY: empareja el `BeginPaint` anterior.
        let _ = unsafe { EndPaint(hwnd, &ps) };
        if lost {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn resize_gate(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        if let Ok(mut slot) = self.gate_renderer.try_borrow_mut()
            && let Some(renderer) = slot.as_ref()
            && renderer
                .resize(
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                )
                .is_err()
        {
            // Se suelta; la próxima pintura lo recrea.
            *slot = None;
        }
        self.place_gate_edit();
        self.invalidate_gate(false);
    }
}

/// Crea la ventana hija del selector de persona, oculta. `None` si no se pudo.
fn create_gate_window(parent: HWND) -> Option<HWND> {
    // SAFETY: con `None` devuelve el módulo del ejecutable actual.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    // SAFETY: carga un cursor del sistema; `IDC_ARROW` es un identificador válido.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.ok()?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(gate_proc),
        hInstance: instance,
        hCursor: cursor,
        lpszClassName: GATE_CLASS,
        ..Default::default()
    };
    // SAFETY: `class` está completa y vive durante la llamada.
    if unsafe { RegisterClassW(&class) } == 0
        && Error::from_thread().code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult()
    {
        return None;
    }
    // SAFETY: la clase está registrada y el padre es la ventana principal. Sin `WS_VISIBLE`.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            GATE_CLASS,
            None,
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(instance),
            None,
        )
    }
    .ok()
}

extern "system" fn gate_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: el padre del selector es la ventana principal, de nuestra clase.
    let state = unsafe { GetParent(hwnd) }
        .ok()
        // SAFETY: `owner` es la ventana principal de nuestra clase (ver arriba).
        .and_then(|owner| unsafe { shared_state(owner) });
    let (x, y) = lparam_xy(lparam);
    match (msg, state) {
        (WM_PAINT, Some(state)) => {
            state.paint_gate(hwnd);
            LRESULT(0)
        }
        (WM_SIZE, Some(state)) => {
            state.resize_gate(hwnd);
            LRESULT(0)
        }
        (WM_MOUSEMOVE, Some(state)) => {
            state.on_gate_mouse_move(hwnd, x, y);
            LRESULT(0)
        }
        (WM_MOUSELEAVE, Some(state)) => {
            state.on_gate_mouse_leave();
            LRESULT(0)
        }
        (WM_LBUTTONDOWN, Some(state)) => {
            state.on_gate_left_down(x, y);
            LRESULT(0)
        }
        (WM_LBUTTONUP, Some(state)) => {
            state.on_gate_left_up(x, y);
            LRESULT(0)
        }
        (WM_COMMAND, Some(state))
            if state
                .gate_edit
                .get()
                .is_some_and(|edit| lparam.0 == edit.0 as isize) =>
        {
            if ((wparam.0 >> 16) & 0xFFFF) as u32 == EN_CHANGE {
                state.on_gate_edit_change();
            }
            LRESULT(0)
        }
        (WM_CTLCOLOREDIT, Some(state))
            if state
                .gate_edit
                .get()
                .is_some_and(|edit| lparam.0 == edit.0 as isize) =>
        {
            state.edit_colors(HDC(wparam.0 as *mut _))
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Crea la ventana hija de la cortina, oculta. `None` si no se pudo.
fn create_curtain_window(parent: HWND) -> Option<HWND> {
    // SAFETY: con `None` devuelve el módulo del ejecutable actual.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    // SAFETY: carga un cursor del sistema; `IDC_ARROW` es un identificador válido.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.ok()?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(curtain_proc),
        hInstance: instance,
        hCursor: cursor,
        lpszClassName: CURTAIN_CLASS,
        ..Default::default()
    };
    // SAFETY: `class` está completa y vive durante la llamada.
    if unsafe { RegisterClassW(&class) } == 0
        && Error::from_thread().code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult()
    {
        return None;
    }
    // SAFETY: la clase está registrada y el padre es la ventana principal. Sin `WS_VISIBLE`:
    // se muestra cuando ya tiene su forma.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CURTAIN_CLASS,
            None,
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(instance),
            None,
        )
    }
    .ok()
}

extern "system" fn curtain_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Todo el fondo lo pinta Direct2D: evita parpadeo.
        WM_ERASEBKGND => return LRESULT(1),
        // La cortina nunca toma la activación.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT | WM_SIZE => {
            // SAFETY: el padre de la cortina es la ventana principal, de nuestra clase.
            let state = unsafe { GetParent(hwnd) }
                .ok()
                .and_then(|parent| unsafe { shared_state(parent) });
            if let Some(state) = state {
                if msg == WM_PAINT {
                    state.paint_curtain(hwnd);
                    return LRESULT(0);
                }
                state.resize_curtain(hwnd);
            }
        }
        _ => {}
    }
    // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Quita el área no cliente superior (marco y barra de título) para que el área cliente llegue
/// hasta arriba. Los bordes izquierdo, derecho e inferior los calcula el sistema.
///
/// Maximizada, Windows saca la ventana del monitor por el grosor del marco: se compensa
/// bajando el borde superior, para que el contenido no quede cortado.
///
/// # Safety
///
/// `lparam` debe ser el que entrega `WM_NCCALCSIZE`: con `wparam` distinto de cero, un puntero
/// a `NCCALCSIZE_PARAMS`; con cero, un puntero a `RECT`.
unsafe fn nc_calc_size(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let top: *mut i32 = if wparam.0 != 0 {
        // SAFETY: según el contrato, `lparam` apunta a un `NCCALCSIZE_PARAMS` válido.
        unsafe { std::ptr::addr_of_mut!((*(lparam.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0].top) }
    } else {
        // SAFETY: según el contrato, `lparam` apunta a un `RECT` válido.
        unsafe { std::ptr::addr_of_mut!((*(lparam.0 as *mut RECT)).top) }
    };
    // SAFETY: `top` apunta dentro de la estructura que entregó Windows.
    let proposed_top = unsafe { *top };
    // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
    let result = unsafe { DefWindowProcW(hwnd, WM_NCCALCSIZE, wparam, lparam) };
    let mut new_top = proposed_top;
    // SAFETY: consultas sin punteros sobre la ventana que atiende el mensaje.
    let (maximized, dpi) = unsafe { (IsZoomed(hwnd).as_bool(), GetDpiForWindow(hwnd).max(96)) };
    if maximized {
        // SAFETY: consultas sin punteros.
        new_top += unsafe {
            GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
        };
    }
    // SAFETY: mismo puntero de arriba; solo se cambia el borde superior.
    unsafe { *top = new_top };
    result
}

/// Fija el tamaño mínimo de la ventana (480 x 320 DIP de área cliente).
///
/// # Safety
///
/// `lparam` debe ser el puntero a `MINMAXINFO` que entrega `WM_GETMINMAXINFO`.
unsafe fn min_track_size(hwnd: HWND, lparam: LPARAM) {
    // SAFETY: consultas sobre la ventana que atiende el mensaje.
    let (dpi, style, ex_style) = unsafe {
        (
            GetDpiForWindow(hwnd).max(96),
            GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
        )
    };
    let scale = dpi as f32 / 96.0;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: (layout::MIN_WIDTH * scale).round() as i32,
        bottom: (layout::MIN_HEIGHT * scale).round() as i32,
    };
    // SAFETY: `rect` es válido durante la llamada.
    let _ = unsafe {
        AdjustWindowRectExForDpi(
            &mut rect,
            WINDOW_STYLE(style),
            false,
            WINDOW_EX_STYLE(ex_style),
            dpi,
        )
    };
    // SAFETY: `lparam` apunta a un `MINMAXINFO` válido según el contrato de esta función.
    let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
    // Sin barra de título ni marco superior, el borde de abajo es lo único que se suma en alto.
    info.ptMinTrackSize = POINT {
        x: rect.right - rect.left,
        y: rect.bottom,
    };
}

/// Las dos listas tienen las mismas pestañas (por identificador) en el mismo orden.
/// Cuántas de las primeras pestañas están fijadas.
/// Textos del menú de una pestaña: (fijar, sonido).
fn tab_menu_labels(pinned: bool, muted: bool) -> (&'static str, &'static str) {
    let pin = if pinned {
        "Dejar de fijar"
    } else {
        "Fijar pestaña"
    };
    let mute = if muted {
        "Activar el sonido"
    } else {
        "Silenciar pestaña"
    };
    (pin, mute)
}

/// Disposición de la franja de pestañas del modelo: con la etiqueta de cada grupo y sus
/// pestañas plegadas.
fn plan_of(model: &Model) -> layout::Plan {
    let pinned = pinned_of(&model.tabs);
    if model.groups.is_empty() {
        return layout::Plan::plain(model.tabs.len(), pinned);
    }
    let per_tab: Vec<Option<u64>> = model.tabs.iter().map(|t| t.group).collect();
    let spans = layout::spans_from_groups(&per_tab, pinned, &|id| {
        let i = model.groups.iter().position(|g| g.id == id)?;
        let g = &model.groups[i];
        let text = model.group_widths.get(i).copied().unwrap_or(0.0);
        Some((g.collapsed, layout::group_label_width(text)))
    });
    layout::Plan::new(model.tabs.len(), pinned, spans)
}

/// Lo que dice la fila de un perfil: el de esta ventana se nombra; los demás, lo que se hará.
fn context_menu_label(item: &ContextMenuItem) -> String {
    if item.current {
        format!("{} (esta ventana)", item.name)
    } else {
        format!("Abrir {}", item.name)
    }
}

/// Texto de un grupo en el menú de una pestaña: su nombre o, sin nombre, "Grupo sin nombre" con
/// su color para distinguirlo.
fn group_menu_label(group: &GroupItem, palette: &[GroupColorInfo]) -> String {
    if !group.name.is_empty() {
        return group.name.clone();
    }
    match palette.get(group.color) {
        Some(color) => format!("Grupo sin nombre ({})", color.name.to_lowercase()),
        None => "Grupo sin nombre".to_owned(),
    }
}

fn pinned_of(tabs: &[TabItem]) -> usize {
    tabs.iter().take_while(|tab| tab.pinned).count()
}

fn same_tab_ids(old: &[TabItem], new: &[TabItem]) -> bool {
    old.len() == new.len() && old.iter().zip(new).all(|(a, b)| a.id == b.id)
}

/// Las mismas pestañas en el mismo orden, con las mismas fijadas y los mismos grupos: la
/// disposición de la franja no cambia.
fn same_tab_shape(old: &[TabItem], new: &[TabItem]) -> bool {
    old.len() == new.len()
        && old
            .iter()
            .zip(new)
            .all(|(a, b)| a.id == b.id && a.pinned == b.pinned && a.group == b.group)
}

/// Ids de las pestañas que cambiaron algo de lo que se ve (título, ícono, carga o sonido).
/// Supone [`same_tab_shape`].
fn changed_tabs(old: &[TabItem], new: &[TabItem]) -> Vec<u64> {
    old.iter()
        .zip(new)
        .filter(|(a, b)| a != b)
        .map(|(_, b)| b.id)
        .collect()
}

/// Zonas de la franja de las pestañas `ids`, recortadas al área donde se ven las pestañas. Una
/// pestaña escondida en un grupo plegado o fuera de la vista no da zona.
fn tab_areas(layout: &layout::Layout, tabs: &[TabItem], ids: &[u64]) -> Vec<RectF> {
    tabs.iter()
        .zip(&layout.tabs)
        .filter(|(tab, geo)| ids.contains(&tab.id) && geo.rect.width > 0.0)
        .filter_map(|(_, geo)| {
            let left = geo.rect.x.max(layout.tabs_clip_left);
            let right = geo.rect.right().min(layout.tabs_clip_right);
            (right > left).then(|| RectF::new(left, geo.rect.y, right - left, geo.rect.height))
        })
        .collect()
}

/// Alguna pestaña que carga tiene su indicador (el hueco del ícono) dentro de la franja donde
/// se dibujan las pestañas.
/// Zonas que cambian en un cuadro en que solo giran los indicadores de carga, en DIP: el arco
/// de cada pestaña que carga dentro del área visible de pestañas y, si la pestaña activa
/// carga, la barra de carga. Vacío si las animaciones están apagadas.
fn animated_rects(
    layout: &layout::Layout,
    tabs: &[TabItem],
    loading: bool,
    animate: bool,
) -> Vec<RectF> {
    if !animate {
        return Vec::new();
    }
    let mut out: Vec<RectF> = tabs
        .iter()
        .zip(&layout.tabs)
        // Una pestaña oculta por un grupo plegado no se ve: su arco no se anima.
        .filter(|(tab, geo)| tab.loading && geo.rect.width > 0.0)
        .map(|(_, geo)| layout::spinner_area(geo))
        .filter(|r| r.right() > layout.tabs_clip_left && r.x < layout.tabs_clip_right)
        .collect();
    if loading {
        out.push(layout.load_bar);
    }
    out
}

/// Elemento que se repinta cuando el puntero está sobre `target`: la X y la bocina de una
/// pestaña resaltan la pestaña entera.
fn hover_owner(target: Target) -> Target {
    match target {
        Target::TabClose(i) | Target::TabAudio(i) => Target::Tab(i),
        other => other,
    }
}

/// Zonas, en DIP, de lo que se anima en `now` sin contar los arcos de carga: ver
/// [`Anim::moving_targets`] y el indicador de la pestaña activa. `None` pide la franja entera.
fn moving_rects(
    layout: &layout::Layout,
    anim: &Anim,
    tabs: &[TabItem],
    now: u64,
) -> Option<Vec<RectF>> {
    let mut out = Vec::new();
    for target in anim.moving_targets(now)? {
        out.push(layout.rect_of(target)?);
    }
    if anim.indicator.is_running(now) {
        let index = tabs.iter().position(|t| Some(t.id) == anim.indicator_tab)?;
        out.push(layout.tabs.get(index)?.rect);
    }
    Some(out)
}

/// Zonas a dibujar por separado, en DIP, a partir de los trozos de la zona por repintar en
/// píxeles. Los trozos de una misma fila se juntan en una zona (ver [`merge_rows`]). Vacío pide
/// la franja entera: sin trozos, con demasiadas zonas, con algún trozo fuera de la franja (el
/// área de la página también se limpia) o cubriendo más de la mitad de ella.
fn partial_regions(rects: &[RECT], width: i32, chrome: i32, scale: f32) -> Vec<RectF> {
    if rects.is_empty() || width <= 0 || chrome <= 0 {
        return Vec::new();
    }
    for r in rects {
        let inside = r.left >= 0 && r.top >= 0 && r.right <= width && r.bottom <= chrome;
        if !inside || r.right <= r.left || r.bottom <= r.top {
            return Vec::new();
        }
    }
    let rows = merge_rows(rects);
    if rows.len() > MAX_DIRTY_RECTS {
        return Vec::new();
    }
    let area: i64 = rows
        .iter()
        .map(|r| i64::from(r.right - r.left) * i64::from(r.bottom - r.top))
        .sum();
    if area * 2 > i64::from(width) * i64::from(chrome) {
        return Vec::new();
    }
    rows.iter()
        .map(|r| {
            RectF::new(
                r.left as f32 / scale,
                r.top as f32 / scale,
                (r.right - r.left) as f32 / scale,
                (r.bottom - r.top) as f32 / scale,
            )
        })
        .collect()
}

/// Junta en uno, del ancho de todos, los trozos que comparten alguna fila de píxeles. Cada
/// zona es un pase de dibujo completo por procesador (ligar el destino, recorrer la franja y
/// copiar a la ventana), que cuesta mucho más que los píxeles de más entre dos trozos: con seis
/// pestañas cargando, seis arcos en la misma fila pasan a ser un solo pase.
fn merge_rows(rects: &[RECT]) -> Vec<RECT> {
    let mut sorted = rects.to_vec();
    sorted.sort_by_key(|r| (r.top, r.left));
    let mut rows: Vec<RECT> = Vec::with_capacity(sorted.len());
    for r in sorted {
        match rows.last_mut() {
            Some(row) if r.top < row.bottom => {
                row.left = row.left.min(r.left);
                row.right = row.right.max(r.right);
                row.bottom = row.bottom.max(r.bottom);
            }
            _ => rows.push(r),
        }
    }
    rows
}

fn loading_indicator_visible(layout: &layout::Layout, tabs: &[TabItem]) -> bool {
    tabs.iter().zip(&layout.tabs).any(|(tab, geometry)| {
        tab.loading
            && geometry.rect.width > 0.0
            && geometry.icon.right() > layout.tabs_clip_left
            && geometry.icon.x < layout.tabs_clip_right
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g11_14_session_events_that_lock_the_vault() {
        // Bloqueo, desconexión (consola y remota) y cierre de sesión.
        for code in [
            WTS_SESSION_LOCK,
            WTS_CONSOLE_DISCONNECT,
            WTS_REMOTE_DISCONNECT,
            WTS_SESSION_LOGOFF,
        ] {
            assert!(session_event_locks(code), "{code}");
        }
        // Conexión, inicio de sesión y desbloqueo no bloquean (0x1 conexión, 0x5 inicio, 0x8 desbloqueo).
        for code in [1u32, 3, 5, 8, 9, 0] {
            assert!(!session_event_locks(code), "{code}");
        }
    }

    fn bk(id: i64, url: Option<&str>, children: Vec<BookmarkBarItem>) -> BookmarkBarItem {
        BookmarkBarItem {
            id,
            title: format!("m{id}"),
            url: url.map(str::to_owned),
            favicon: None,
            children,
        }
    }

    #[test]
    fn dropping_in_the_bar_computes_the_new_place() {
        let folder = |f: usize| (f == 2).then_some(70);
        // Hacia la derecha la posición descuenta el que se saca; en su propio lugar no se mueve.
        assert_eq!(drop_target(0, DropSlot::Before(3), folder), Some((None, 2)));
        assert_eq!(drop_target(3, DropSlot::Before(0), folder), Some((None, 0)));
        assert_eq!(drop_target(1, DropSlot::Before(1), folder), None);
        assert_eq!(drop_target(1, DropSlot::Before(2), folder), None);
        // Sobre una carpeta: al final de ella. Sobre sí misma o sobre un enlace: nada.
        assert_eq!(
            drop_target(0, DropSlot::Into(2), folder),
            Some((Some(70), usize::MAX))
        );
        assert_eq!(drop_target(2, DropSlot::Into(2), folder), None);
        assert_eq!(drop_target(0, DropSlot::Into(1), folder), None);
    }

    #[test]
    fn move_targets_skip_the_folder_itself_and_its_insides() {
        let tree = vec![
            bk(
                1,
                None,
                vec![bk(2, None, vec![]), bk(3, Some("https://a.test/"), vec![])],
            ),
            bk(4, None, vec![]),
        ];
        let mut out = Vec::new();
        let entries = folder_targets(&tree, 1, &mut out, 0);
        assert_eq!(out, [Some(4)]);
        assert_eq!(entries.len(), 1);
        let mut out = Vec::new();
        folder_targets(&tree, 3, &mut out, 0);
        assert_eq!(out, [Some(1), Some(2), Some(4)]);
    }

    #[test]
    fn menu_refs_keep_parent_and_position() {
        let items = vec![
            bk(1, Some("https://a.test/"), vec![]),
            bk(2, None, vec![bk(5, Some("https://b.test/"), vec![])]),
        ];
        let mut refs = Vec::new();
        bookmark_entries(&items, Some(9), 3, &mut refs, 0);
        let places: Vec<(i64, Option<i64>, usize)> = refs
            .iter()
            .map(|r| (r.item.id, r.parent, r.index))
            .collect();
        assert_eq!(places, [(1, Some(9), 3), (2, Some(9), 4), (5, Some(2), 0)]);
        assert_eq!(direct_links(&items[1]), ["https://b.test/"]);
    }

    fn px(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn solo_se_repinta_por_partes_lo_poco_y_dentro_de_la_franja() {
        // El arco y la barra de carga: dos trozos chicos, se pintan por separado.
        let r = partial_regions(&[px(10, 8, 30, 28), px(0, 90, 1280, 93)], 1280, 96, 1.0);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0], RectF::new(10.0, 8.0, 20.0, 20.0));
        // A 150 % se pasa a DIP.
        let r = partial_regions(&[px(15, 12, 45, 42)], 1920, 144, 1.5);
        assert_eq!(r, vec![RectF::new(10.0, 8.0, 20.0, 20.0)]);
        // Sin zona, con un trozo que baja a la página o con más de la mitad: todo.
        assert!(partial_regions(&[], 1280, 96, 1.0).is_empty());
        assert!(partial_regions(&[px(0, 0, 100, 200)], 1280, 96, 1.0).is_empty());
        assert!(partial_regions(&[px(0, 0, 1280, 60)], 1280, 96, 1.0).is_empty());
        // Nueve filas distintas: demasiadas zonas.
        let many: Vec<RECT> = (0..9).map(|i| px(0, i * 10, 5, i * 10 + 5)).collect();
        assert!(partial_regions(&many, 1280, 96, 1.0).is_empty());
    }

    #[test]
    fn los_arcos_de_una_misma_fila_se_dibujan_en_un_solo_pase() {
        // Seis arcos en la fila de pestañas y la barra de carga más abajo: dos pases, no siete.
        let mut rects: Vec<RECT> = (0..6)
            .map(|i| px(20 + i * 200, 10, 40 + i * 200, 30))
            .collect();
        rects.push(px(0, 90, 1280, 93));
        let r = partial_regions(&rects, 1280, 120, 1.0);
        assert_eq!(
            r,
            vec![
                RectF::new(20.0, 10.0, 1020.0, 20.0),
                RectF::new(0.0, 90.0, 1280.0, 3.0)
            ]
        );
        // Diez arcos ya no pasan a la franja entera por ser más de ocho trozos.
        let ten: Vec<RECT> = (0..10)
            .map(|i| px(20 + i * 100, 10, 40 + i * 100, 30))
            .collect();
        assert_eq!(partial_regions(&ten, 1280, 120, 1.0).len(), 1);
        // Trozos que se tocan en alto se encadenan; los que no, quedan aparte.
        assert_eq!(
            merge_rows(&[px(0, 0, 10, 10), px(50, 5, 60, 20), px(0, 20, 10, 25)]),
            vec![px(0, 0, 60, 20), px(0, 20, 10, 25)]
        );
    }

    #[test]
    fn el_selector_deja_pasar_la_eleccion_y_frena_la_interfaz_de_navegacion() {
        let chosen = ShellEvent::PersonaChosen {
            index: 0,
            password: None,
        };
        assert!(!gate_blocks(&chosen));
        for blocked in [
            ShellEvent::TabSelected(1),
            ShellEvent::TabCloseRequested(1),
            ShellEvent::NewTabRequested,
            ShellEvent::BackRequested,
            ShellEvent::ForwardRequested,
            ShellEvent::ReloadRequested,
            ShellEvent::StopRequested,
            ShellEvent::AddressSubmitted("a".into()),
            ShellEvent::AddressEditCancelled,
            ShellEvent::AddressEdited("a".into()),
            ShellEvent::ShieldPanelRequested,
            ShellEvent::ShieldToggleRequested,
            ShellEvent::SitePermissionToggled(0),
            ShellEvent::PictureInPictureRequested,
            ShellEvent::KeyRequested,
            ShellEvent::ContextMenuRequested,
            ShellEvent::MainMenuRequested,
            ShellEvent::ThemeToggleRequested,
        ] {
            assert!(gate_blocks(&blocked), "{blocked:?}");
        }
        // Lo que no es de la navegación sigue llegando.
        for open in [
            ShellEvent::Wake,
            ShellEvent::Tick,
            ShellEvent::SaveDue,
            ShellEvent::FieldPicked(1),
            ShellEvent::Moved,
            ShellEvent::SessionEnding,
            ShellEvent::Activated,
            ShellEvent::WindowMinimized(true),
            ShellEvent::ThemeApplied(Theme::Dark),
        ] {
            assert!(!gate_blocks(&open), "{open:?}");
        }
    }

    #[test]
    fn la_cortina_solo_anima_con_ventana_a_la_vista() {
        assert!(should_animate_curtain(false, true, true));
        assert!(!should_animate_curtain(true, true, true));
        assert!(!should_animate_curtain(false, false, true));
        assert!(!should_animate_curtain(false, true, false));
    }

    #[test]
    fn la_cortina_se_corta_si_el_cuadro_tarda_demasiado() {
        assert!(!curtain_frame_too_slow(Duration::from_millis(100)));
        assert!(curtain_frame_too_slow(Duration::from_millis(101)));
    }

    #[test]
    fn el_reintento_de_dibujo_crece_y_tiene_tope() {
        assert_eq!(retry_delay_ms(1), None);
        let esperas: Vec<_> = (2..=8).map(|n| retry_delay_ms(n).unwrap()).collect();
        assert_eq!(esperas, [100, 250, 500, 1000, 2000, 2000, 2000]);
    }

    #[test]
    fn el_evento_anidado_se_entrega_en_orden_sin_reentrar() {
        let mut q = EventQueue::new();
        assert!(q.push(1), "el primero entrega");
        assert_eq!(q.pop(), Some(1));
        // Durante el manejador del 1 llegan dos más: no entregan, esperan.
        assert!(!q.push(2));
        assert!(!q.push(3));
        assert_eq!(q.pop(), Some(2));
        assert_eq!(q.pop(), Some(3));
        assert_eq!(q.pop(), None);
        // Vacía: el siguiente evento vuelve a entregar.
        assert!(q.push(4));
    }

    fn tab(id: u64, loading: bool) -> TabItem {
        TabItem {
            id,
            title: format!("p{id}"),
            loading,
            icon: None,
            audio: TabAudio::Silent,
            pinned: false,
            group: None,
        }
    }

    #[test]
    fn mismos_identificadores_en_el_mismo_orden() {
        let a = [tab(1, false), tab(2, false)];
        let b = [tab(1, true), tab(2, false)];
        assert!(same_tab_ids(&a, &b));
        assert!(!same_tab_ids(&a, &[tab(2, false), tab(1, false)]));
        assert!(!same_tab_ids(&a, &[tab(1, false)]));
    }

    #[test]
    fn indicador_de_carga_fuera_de_la_franja_no_cuenta() {
        // Muchas pestañas en un ancho corto: la franja desplaza y algunas quedan fuera.
        let tabs: Vec<TabItem> = (0..40).map(|i| tab(i, i == 39)).collect();
        let at_start = layout::compute(600.0, tabs.len(), 0, Some(0), 0.0, None);
        assert!(!loading_indicator_visible(&at_start, &tabs));
        let at_end = layout::compute(600.0, tabs.len(), 0, Some(39), f32::MAX, None);
        assert!(loading_indicator_visible(&at_end, &tabs));
    }

    #[test]
    fn cuenta_las_fijadas_del_inicio() {
        let mut tabs: Vec<TabItem> = (0..4).map(|i| tab(i, false)).collect();
        assert_eq!(pinned_of(&tabs), 0);
        tabs[0].pinned = true;
        tabs[1].pinned = true;
        assert_eq!(pinned_of(&tabs), 2);
        assert_eq!(pinned_of(&[]), 0);
        assert_eq!(
            tab_menu_labels(false, false),
            ("Fijar pestaña", "Silenciar pestaña")
        );
        assert_eq!(
            tab_menu_labels(true, true),
            ("Dejar de fijar", "Activar el sonido")
        );
        // Cambiar el estado de fijada cambia el orden: se limpian los resaltados.
        let mut moved = tabs.clone();
        moved.swap(0, 2);
        assert!(!same_tab_ids(&tabs, &moved));
    }

    #[test]
    fn indicador_de_carga_de_una_fijada_se_ve_en_su_icono() {
        let mut tabs: Vec<TabItem> = (0..3).map(|i| tab(i, i == 0)).collect();
        tabs[0].pinned = true;
        let l = layout::compute(900.0, tabs.len(), pinned_of(&tabs), Some(0), 0.0, None);
        assert!(loading_indicator_visible(&l, &tabs));
        let area = layout::spinner_area(&l.tabs[0]);
        assert!(area.x >= l.tabs[0].rect.x && area.right() <= l.tabs[0].rect.right());
    }

    #[test]
    fn un_cambio_de_titulo_o_carga_repinta_solo_esa_pestana() {
        let old: Vec<TabItem> = (0..3).map(|i| tab(i, false)).collect();
        let mut new = old.clone();
        new[1].title = "otro".into();
        new[2].loading = true;
        assert!(same_tab_shape(&old, &new));
        assert_eq!(changed_tabs(&old, &new), vec![1, 2]);
        let l = layout::compute(900.0, new.len(), 0, Some(0), 0.0, None);
        let areas = tab_areas(&l, &new, &[1, 2]);
        assert_eq!(areas, vec![l.tabs[1].rect, l.tabs[2].rect]);
        // La zona de cada una queda dentro de la franja de pestañas.
        assert!(areas.iter().all(|a| a.bottom() <= l.tab_bar.bottom()));
    }

    #[test]
    fn fijar_o_agrupar_mueve_la_disposicion_y_repinta_todo() {
        let old: Vec<TabItem> = (0..3).map(|i| tab(i, false)).collect();
        let mut pinned = old.clone();
        pinned[0].pinned = true;
        assert!(!same_tab_shape(&old, &pinned));
        let mut grouped = old.clone();
        grouped[2].group = Some(7);
        assert!(!same_tab_shape(&old, &grouped));
        let mut moved = old.clone();
        moved.swap(0, 1);
        assert!(!same_tab_shape(&old, &moved));
        assert!(!same_tab_shape(&old, &old[..2]));
    }

    #[test]
    fn una_pestana_fuera_de_la_vista_no_da_zona() {
        // 40 pestañas en 600 DIP: al inicio, la última queda fuera de la franja visible.
        let tabs: Vec<TabItem> = (0..40).map(|i| tab(i, false)).collect();
        let l = layout::compute(600.0, tabs.len(), 0, Some(0), 0.0, None);
        assert!(tab_areas(&l, &tabs, &[39]).is_empty());
        // La primera sí, recortada al área de pestañas.
        let first = tab_areas(&l, &tabs, &[0]);
        assert_eq!(first.len(), 1);
        assert!(first[0].x >= l.tabs_clip_left && first[0].right() <= l.tabs_clip_right);
    }

    #[test]
    fn sin_pestanas_cargando_nada_es_visible() {
        let tabs: Vec<TabItem> = (0..3).map(|i| tab(i, false)).collect();
        let l = layout::compute(900.0, tabs.len(), 0, Some(0), 0.0, None);
        assert!(!loading_indicator_visible(&l, &tabs));
        let tabs: Vec<TabItem> = (0..3).map(|i| tab(i, i == 1)).collect();
        assert!(loading_indicator_visible(&l, &tabs));
    }

    #[test]
    fn group_menu_labels_name_unnamed_groups_by_color() {
        let palette = vec![
            GroupColorInfo {
                name: "Marino".into(),
                rgb: 0x16365F,
                rgb_night: 0x5B86BF,
                dark_text: false,
            },
            GroupColorInfo {
                name: "Coral".into(),
                rgb: 0xE4572E,
                rgb_night: 0xE4572E,
                dark_text: false,
            },
        ];
        let group = |name: &str, color: usize| GroupItem {
            id: 1,
            name: name.into(),
            count: 2,
            color,
            collapsed: false,
        };
        assert_eq!(group_menu_label(&group("Trabajo", 0), &palette), "Trabajo");
        assert_eq!(
            group_menu_label(&group("", 1), &palette),
            "Grupo sin nombre (coral)"
        );
        // Sin paleta o con un color fuera de ella, solo el texto base.
        assert_eq!(
            group_menu_label(&group("", 9), &palette),
            "Grupo sin nombre"
        );
        assert_eq!(group_menu_label(&group("", 0), &[]), "Grupo sin nombre");
    }

    #[test]
    fn the_profile_menu_says_what_each_row_does() {
        let item = |current| ContextMenuItem {
            name: "Trabajo".into(),
            color: 0,
            avatar: 1,
            current,
        };
        assert_eq!(context_menu_label(&item(true)), "Trabajo (esta ventana)");
        assert_eq!(context_menu_label(&item(false)), "Abrir Trabajo");
    }

    #[test]
    fn spans_follow_known_groups_and_ignore_unknown_ones() {
        let item = |id: u64, group: Option<u64>| TabItem {
            group,
            ..tab(id, false)
        };
        let tabs = vec![
            item(1, None),
            item(2, Some(10)),
            item(3, Some(10)),
            item(4, Some(99)),
        ];
        let groups = [GroupItem {
            id: 10,
            name: "A".into(),
            count: 2,
            color: 0,
            collapsed: true,
        }];
        let model_tabs = tabs.clone();
        let spans = layout::spans_from_groups(
            &model_tabs.iter().map(|t| t.group).collect::<Vec<_>>(),
            pinned_of(&model_tabs),
            &|id| {
                groups
                    .iter()
                    .find(|g| g.id == id)
                    .map(|g| (g.collapsed, 30.0))
            },
        );
        let plan = layout::Plan::new(tabs.len(), 0, spans);
        assert_eq!(plan.spans().len(), 1);
        assert_eq!((plan.spans()[0].start, plan.spans()[0].end), (1, 3));
        assert!(plan.spans()[0].collapsed);
    }

    #[test]
    fn a_wake_goes_to_its_window_while_it_lives() {
        let live = [10, 20, 30];
        assert_eq!(wake_target(&live, 20, 30), Some(20));
    }

    #[test]
    fn a_wake_for_a_closed_window_goes_to_the_active_one_then_to_the_newest() {
        let live = [10, 20, 30];
        // La ventana 99 se cerró: la última activa recibe el aviso.
        assert_eq!(wake_target(&live, 99, 10), Some(10));
        // Sin activa viva, la más reciente.
        assert_eq!(wake_target(&live, 99, 0), Some(30));
        assert_eq!(wake_target(&live, 99, 77), Some(30));
        // Sin ventanas no hay a quién despertar.
        assert_eq!(wake_target(&[], 99, 10), None);
    }

    #[test]
    fn a_new_window_cascades_and_wraps_inside_the_work_area() {
        let work = (0, 0, 1920, 1040);
        let first = WindowBounds {
            x: 100,
            y: 80,
            width: 1200,
            height: 800,
            maximized: false,
        };
        let next = first.cascaded(work);
        assert_eq!((next.x, next.y), (132, 112));
        assert_eq!((next.width, next.height), (1200, 800));
        // Si ya no cabe corrida, vuelve a la esquina del área de trabajo.
        let low = WindowBounds { y: 300, ..first };
        let wrapped = low.cascaded(work);
        assert_eq!((wrapped.x, wrapped.y), (0, 0));
        // Maximizada se conserva la marca.
        let maximized = WindowBounds {
            maximized: true,
            ..first
        };
        assert!(maximized.cascaded(work).maximized);
    }
}

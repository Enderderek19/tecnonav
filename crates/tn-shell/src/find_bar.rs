//! Barra de búsqueda en la página (Etapa 10): ventana emergente flotante en la esquina superior
//! derecha del área de la página, con su campo de texto, el contador («3 de 12»), anterior y
//! siguiente, la casilla «Distinguir mayúsculas» y el cierre.
//!
//! Por qué una ventana aparte y no una franja de la interfaz: no mueve ni redimensiona la
//! página al abrirse (la página no se reacomoda por buscar), no toca la disposición de la barra
//! de pestañas ni la de direcciones y no compite por el orden de las ventanas hijas con la vista
//! web. Es `WS_POPUP` dueña de la ventana principal, así que siempre queda encima de ella y se
//! esconde al minimizarla.
//!
//! Sin temporizadores ni hilos: reacciona a mensajes de Windows y solo repinta cuando cambia
//! algo visible (contador, casilla, resaltado del puntero). Cerrada, la ventana no existe.
//!
//! El campo de texto es un control `EDIT` del sistema, como el de la barra de direcciones. Enter
//! y Shift+Enter pasan a la siguiente y a la anterior; Esc cierra. Lo que la barra quiere hacer
//! sale como [`FindEvent`] y quien integra lo ejecuta contra la vista web.

use std::{cell::RefCell, rc::Rc};

use windows::{
    Win32::{
        Foundation::{
            COLORREF, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
        },
        Graphics::{
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
            Gdi::{
                BeginPaint, CreateSolidBrush, DT_CENTER, DT_LEFT, DT_RIGHT, DeleteObject, EndPaint,
                FW_NORMAL, HBRUSH, HDC, HFONT, HGDIOBJ, InvalidateRect, PAINTSTRUCT, SelectObject,
                SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{EM_SETLIMITTEXT, EM_SETSEL, WM_MOUSELEAVE},
            Input::KeyboardAndMouse::{
                EnableWindow, GetKeyState, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
                VK_CONTROL, VK_ESCAPE, VK_F3, VK_RETURN, VK_SHIFT,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, EN_CHANGE, ES_AUTOHSCROLL, ES_LEFT,
                GetClientRect, GetWindowTextLengthW, GetWindowTextW, HMENU, IDC_ARROW,
                IsWindowVisible, LoadCursorW, MSG, RegisterClassW, SW_SHOW, SWP_NOACTIVATE,
                SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowPos, SetWindowTextW,
                ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND, WM_CTLCOLOREDIT,
                WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETFONT,
                WNDCLASSW, WS_CHILD, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    Theme,
    gdi::{self, MONO},
    layout::RectF,
    theme::colorref,
};

const CLASS: PCWSTR = w!("TecnoNavBusqueda");
const EDIT_ID: isize = 1;

/// Medidas en DIP.
pub(crate) const WIDTH: f32 = 508.0;
pub(crate) const HEIGHT: f32 = 44.0;
/// Separación de la barra con el borde derecho y el superior del área de la página.
const MARGIN_RIGHT: f32 = 20.0;
const MARGIN_TOP: f32 = 8.0;
/// Tope de lo que se escribe: el motor admite 512 y esto deja margen para los pares sustitutos.
const MAX_CHARS: usize = 256;
const TEXT_SIZE: f32 = 13.0;
const ICON_SIZE: f32 = 12.0;
/// Colores de la marca para la casilla marcada.
const NAVY_DEEP: u32 = crate::theme::NAVY_DEEP;
const WHITE: u32 = 0xFFFFFF;

// Glifos de Segoe MDL2 Assets.
const GLYPH_UP: &str = "\u{E70E}";
const GLYPH_DOWN: &str = "\u{E70D}";
const GLYPH_CLOSE: &str = "\u{E711}";
const GLYPH_CHECK: &str = "\u{E73E}";

/// Lo que la barra le pide a quien la usa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindEvent {
    /// El texto cambió (cada pulsación). Texto tal cual, puede venir vacío.
    Text(String),
    /// Enter, F3, Ctrl+G o el botón de abajo: siguiente coincidencia.
    Next,
    /// Shift+Enter, Shift+F3 o el botón de arriba: coincidencia anterior.
    Previous,
    /// La casilla «Distinguir mayúsculas» cambió; trae el valor nuevo.
    MatchCase(bool),
    /// Esc o la X: la persona cerró la barra. Quien integra detiene la búsqueda y la cierra con
    /// [`crate::Window::hide_find`].
    Close,
}

/// Cómo se abre la barra.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FindView {
    /// Texto con que empieza (se selecciona todo para escribir encima).
    pub text: String,
    pub match_case: bool,
}

/// Qué hace una tecla dentro del campo de la barra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyAction {
    Next,
    Previous,
    Close,
    SelectAll,
}

const VK_F: u16 = 0x46;
const VK_G: u16 = 0x47;

/// Acción de una tecla pulsada con el foco en el campo de la barra; `None` deja que el campo la
/// procese (escribir, borrar, copiar y pegar). Lógica pura.
pub(crate) fn key_action(vk: u16, ctrl: bool, shift: bool) -> Option<KeyAction> {
    let step = |shift: bool| {
        if shift {
            KeyAction::Previous
        } else {
            KeyAction::Next
        }
    };
    match (vk, ctrl) {
        (v, false) if v == VK_RETURN.0 || v == VK_F3.0 => Some(step(shift)),
        (v, false) if v == VK_ESCAPE.0 => Some(KeyAction::Close),
        (VK_G, true) => Some(step(shift)),
        (VK_F, true) if !shift => Some(KeyAction::SelectAll),
        _ => None,
    }
}

/// Texto del contador. Sin texto buscado o sin resultado todavía, vacío; sin coincidencias,
/// «0 de 0». El índice activo del motor cuenta desde 1 y se acota al total. Lógica pura.
pub fn counter_label(has_text: bool, count: Option<i32>, active: Option<i32>) -> String {
    if !has_text {
        return String::new();
    }
    let Some(count) = count else {
        return String::new();
    };
    let count = count.max(0);
    if count == 0 {
        return "0 de 0".to_owned();
    }
    let shown = active.unwrap_or(1).clamp(1, count);
    format!("{shown} de {count}")
}

/// Elemento de la barra bajo el puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hit {
    Previous,
    Next,
    MatchCase,
    Close,
}

/// Zonas de la barra en DIP, desde su esquina superior izquierda.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BarLayout {
    pub field: RectF,
    pub counter: RectF,
    pub previous: RectF,
    pub next: RectF,
    pub case_box: RectF,
    pub case_label: RectF,
    pub close: RectF,
}

pub(crate) fn layout() -> BarLayout {
    let y = 6.0;
    let button = |x: f32| RectF::new(x, 8.0, 28.0, 28.0);
    BarLayout {
        field: RectF::new(8.0, y, 150.0, 32.0),
        counter: RectF::new(164.0, y, 76.0, 32.0),
        previous: button(242.0),
        next: button(272.0),
        case_box: RectF::new(310.0, 15.0, 14.0, 14.0),
        case_label: RectF::new(330.0, y, 140.0, 32.0),
        close: button(472.0),
    }
}

/// Elemento bajo el punto (DIP, dentro de la barra). La casilla responde también sobre su
/// etiqueta.
pub(crate) fn hit(x: f32, y: f32) -> Option<Hit> {
    let l = layout();
    if l.close.contains(x, y) {
        Some(Hit::Close)
    } else if l.previous.contains(x, y) {
        Some(Hit::Previous)
    } else if l.next.contains(x, y) {
        Some(Hit::Next)
    } else if l.case_box.inflate(4.0).contains(x, y) || l.case_label.contains(x, y) {
        Some(Hit::MatchCase)
    } else {
        None
    }
}

/// Esquina superior izquierda (píxeles de pantalla) de la barra de ancho `width_px` dentro del
/// área de la página `content` (píxeles de pantalla): arriba a la derecha. Si el área es más
/// angosta que la barra, pega la barra al borde izquierdo. Lógica pura.
pub(crate) fn origin(content: RECT, width_px: i32, scale: f32) -> (i32, i32) {
    let x = content.right - width_px - gdi::px(MARGIN_RIGHT, scale);
    (
        x.max(content.left),
        content.top + gdi::px(MARGIN_TOP, scale),
    )
}

fn rect_px(r: RectF, scale: f32) -> RECT {
    RECT {
        left: gdi::px(r.x, scale),
        top: gdi::px(r.y, scale),
        right: gdi::px(r.right(), scale),
        bottom: gdi::px(r.bottom(), scale),
    }
}

struct Bar {
    hwnd: HWND,
    owner: HWND,
    edit: HWND,
    theme: Theme,
    scale: f32,
    dpi: u32,
    sans: HFONT,
    mono: HFONT,
    icons: HFONT,
    field_brush: HBRUSH,
    match_case: bool,
    /// Texto del contador ya armado.
    counter: String,
    hot: Option<Hit>,
    tracking: bool,
    /// El texto se cambia desde código: `EN_CHANGE` no es una pulsación.
    programmatic: bool,
    emit: Rc<dyn Fn(FindEvent)>,
}

thread_local! {
    static BAR: RefCell<Option<Bar>> = const { RefCell::new(None) };
}

fn with_bar<R>(f: impl FnOnce(&mut Bar) -> R) -> Option<R> {
    BAR.with(|b| {
        let mut slot = b.try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    })
}

/// ¿Está abierta la barra?
pub(crate) fn is_open() -> bool {
    BAR.with(|b| b.try_borrow().is_ok_and(|b| b.is_some()))
}

/// Ventana dueña de la barra abierta. Hay una sola barra por proceso: con varias ventanas del
/// mismo perfil, cada ventana solo maneja la barra si es suya.
pub(crate) fn owner_window() -> Option<HWND> {
    BAR.with(|b| {
        b.try_borrow()
            .ok()
            .and_then(|b| b.as_ref().map(|bar| bar.owner))
    })
}

fn read_text(edit: HWND) -> String {
    // SAFETY: el búfer tiene el tamaño pedido más el terminador.
    unsafe {
        let len = GetWindowTextLengthW(edit).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let copied = GetWindowTextW(edit, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..copied.min(len)])
    }
}

/// Avisa a quien integra sin tener la barra prestada (el aviso no debe encontrarla ocupada).
fn notify(event: FindEvent) {
    let emit = with_bar(|b| b.emit.clone());
    if let Some(emit) = emit {
        emit(event);
    }
}

/// Abre la barra sobre `content` (área de la página, píxeles de pantalla) y le da el foco. Si ya
/// está abierta, solo le da el foco y selecciona su texto. Devuelve `false` si no se pudo crear.
pub(crate) fn show(
    owner: HWND,
    content: RECT,
    theme: Theme,
    dpi: u32,
    view: &FindView,
    emit: Rc<dyn Fn(FindEvent)>,
) -> bool {
    if owner_window() == Some(owner) {
        focus_select();
        return true;
    }
    // Abierta en otra ventana del mismo perfil: se cierra allí (su dueña recibe el aviso de
    // cierre por su buzón y detiene su búsqueda) y se abre en esta.
    if is_open() {
        let previous = with_bar(|b| b.emit.clone());
        hide();
        if let Some(emit) = previous {
            emit(FindEvent::Close);
        }
    }
    let scale = dpi as f32 / 96.0;
    // SAFETY: con `None` devuelve el módulo del ejecutable actual.
    let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
        return false;
    };
    let instance: HINSTANCE = module.into();
    let class = WNDCLASSW {
        lpfnWndProc: Some(bar_proc),
        hInstance: instance,
        lpszClassName: CLASS,
        // SAFETY: cursor del sistema.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada; registrar dos veces falla sin efecto.
    if unsafe { RegisterClassW(&class) } == 0
        && windows::core::Error::from_thread().code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult()
    {
        log::warn!("no se pudo registrar la clase de la barra de búsqueda");
        return false;
    }
    let (w_px, h_px) = (gdi::px(WIDTH, scale), gdi::px(HEIGHT, scale));
    let (x, y) = origin(content, w_px, scale);
    // SAFETY: clase registrada arriba; la ventana es dueña de `owner`. Sin `WS_VISIBLE`.
    let created = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            None,
            WS_POPUP,
            x,
            y,
            w_px,
            h_px,
            Some(owner),
            None,
            Some(instance),
            None,
        )
    };
    let Ok(hwnd) = created else {
        return false;
    };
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

    let sans = gdi::make_font(&gdi::text_family(), TEXT_SIZE, FW_NORMAL.0 as i32, scale);
    let mono = gdi::make_font(&gdi::family(MONO), TEXT_SIZE, FW_NORMAL.0 as i32, scale);
    let icons = gdi::make_font(
        &HSTRING::from(gdi::ICONS),
        ICON_SIZE,
        FW_NORMAL.0 as i32,
        scale,
    );
    let pal = theme.palette();
    // SAFETY: color por valor; se borra al cerrar.
    let field_brush = unsafe { CreateSolidBrush(COLORREF(colorref(pal.field))) };

    let l = layout();
    let edit_h = gdi::px(22.0, scale);
    let inset = 8.0;
    // SAFETY: control del sistema, hijo de la barra.
    let edit = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            &HSTRING::from(view.text.as_str()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | ES_AUTOHSCROLL as u32 | ES_LEFT as u32),
            gdi::px(l.field.x + inset, scale),
            gdi::px(l.field.y, scale) + (gdi::px(l.field.height, scale) - edit_h) / 2,
            gdi::px(l.field.width - 2.0 * inset, scale),
            edit_h,
            Some(hwnd),
            Some(HMENU(EDIT_ID as *mut _)),
            Some(instance),
            None,
        )
    };
    let Ok(edit) = edit else {
        // SAFETY: ventana y objetos propios recién creados.
        unsafe {
            let _ = DestroyWindow(hwnd);
            let _ = DeleteObject(HGDIOBJ(field_brush.0));
        }
        gdi::delete_font(sans);
        gdi::delete_font(mono);
        gdi::delete_font(icons);
        return false;
    };
    // SAFETY: control propio; la fuente vive hasta cerrar la barra.
    unsafe {
        SendMessageW(
            edit,
            WM_SETFONT,
            Some(WPARAM(sans.0 as usize)),
            Some(LPARAM(1)),
        );
        SendMessageW(
            edit,
            EM_SETLIMITTEXT,
            Some(WPARAM(MAX_CHARS)),
            Some(LPARAM(0)),
        );
    }
    BAR.with(|b| {
        *b.borrow_mut() = Some(Bar {
            hwnd,
            owner,
            edit,
            theme,
            scale,
            dpi,
            sans,
            mono,
            icons,
            field_brush,
            match_case: view.match_case,
            counter: String::new(),
            hot: None,
            tracking: false,
            programmatic: false,
            emit,
        });
    });
    // SAFETY: ventanas propias del mismo hilo.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    focus_select();
    true
}

/// Cierra la barra sin avisar (quien integra ya lo decidió). Devuelve la ventana a primer plano
/// si la barra la tenía.
pub(crate) fn hide() {
    let Some(bar) = BAR.with(|b| b.try_borrow_mut().ok().and_then(|mut b| b.take())) else {
        return;
    };
    // SAFETY: ventana y objetos propios; cada uno se suelta una sola vez. La barra tenía el
    // foco: la ventana principal lo recupera para que las teclas sigan llegando a la página.
    unsafe {
        let had_focus = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == bar.hwnd;
        let _ = DestroyWindow(bar.hwnd);
        if had_focus {
            let _ = SetForegroundWindow(bar.owner);
        }
        let _ = DeleteObject(HGDIOBJ(bar.field_brush.0));
    }
    gdi::delete_font(bar.sans);
    gdi::delete_font(bar.mono);
    gdi::delete_font(bar.icons);
}

/// Habilita o deshabilita la barra. Mientras un diálogo modal tiene deshabilitada la ventana
/// principal, la barra (otra ventana) también debe quedar quieta.
pub(crate) fn set_enabled(enabled: bool) {
    with_bar(|b| {
        // SAFETY: ventana propia.
        let _ = unsafe { EnableWindow(b.hwnd, enabled) };
    });
}

/// Foco al campo y selecciona todo el texto.
pub(crate) fn focus_select() {
    if let Some(edit) = with_bar(|b| b.edit) {
        // SAFETY: control propio.
        unsafe {
            let _ = SetFocus(Some(edit));
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }
}

/// Fija el texto del campo sin avisar como pulsación.
pub(crate) fn set_text(text: &str) {
    with_bar(|b| {
        b.programmatic = true;
        // SAFETY: control propio y cadena que vive durante la llamada.
        let _ = unsafe { SetWindowTextW(b.edit, &HSTRING::from(text)) };
        b.programmatic = false;
    });
}

/// Pone el contador de coincidencias (ver [`counter_label`]) y repinta si cambió.
pub(crate) fn set_result(count: Option<i32>, active: Option<i32>) {
    with_bar(|b| {
        let has_text = !read_text(b.edit).is_empty();
        let label = counter_label(has_text, count, active);
        if label != b.counter {
            b.counter = label;
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(b.hwnd), None, false) };
        }
    });
}

/// Recoloca la barra sobre `content` tras mover, redimensionar o cambiar el área de la página.
/// Devuelve `false` si cambió la escala de la pantalla (la barra no se reajusta: se cierra).
pub(crate) fn place(content: RECT, dpi: u32) -> bool {
    with_bar(|b| {
        if b.dpi != dpi {
            return false;
        }
        let (w_px, h_px) = (gdi::px(WIDTH, b.scale), gdi::px(HEIGHT, b.scale));
        let (x, y) = origin(content, w_px, b.scale);
        // SAFETY: ventana propia.
        let _ = unsafe {
            SetWindowPos(
                b.hwnd,
                None,
                x,
                y,
                w_px,
                h_px,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        true
    })
    .unwrap_or(true)
}

fn key_down(vk: u16) -> bool {
    // SAFETY: consulta sin punteros del estado de una tecla.
    unsafe { GetKeyState(i32::from(vk)) < 0 }
}

/// Atiende las teclas del campo de la barra antes de que lleguen al control. Devuelve `true` si
/// el mensaje quedó atendido y no debe despacharse.
pub(crate) fn pretranslate(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN {
        return false;
    }
    let Some(edit) = with_bar(|b| b.edit) else {
        return false;
    };
    if msg.hwnd != edit {
        return false;
    }
    let vk = (msg.wParam.0 & 0xFFFF) as u16;
    let Some(action) = key_action(vk, key_down(VK_CONTROL.0), key_down(VK_SHIFT.0)) else {
        return false;
    };
    match action {
        KeyAction::Next => notify(FindEvent::Next),
        KeyAction::Previous => notify(FindEvent::Previous),
        KeyAction::Close => notify(FindEvent::Close),
        KeyAction::SelectAll => focus_select(),
    }
    true
}

/// Casilla marcada o no, para cuando la persona la cambia.
fn toggle_case() {
    let Some(on) = with_bar(|b| {
        b.match_case = !b.match_case;
        // SAFETY: ventana propia.
        let _ = unsafe { InvalidateRect(Some(b.hwnd), None, false) };
        b.match_case
    }) else {
        return;
    };
    notify(FindEvent::MatchCase(on));
}

fn paint(bar: &Bar) {
    let pal = bar.theme.palette();
    let s = bar.scale;
    let l = layout();
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: dentro de `WM_PAINT` de la ventana propia.
    let hdc: HDC = unsafe { BeginPaint(bar.hwnd, &mut ps) };
    let mut client = RECT::default();
    // SAFETY: ventana propia.
    let _ = unsafe { GetClientRect(bar.hwnd, &mut client) };
    gdi::boxed(hdc, &client, pal.surface, pal.divider);
    // SAFETY: contexto de dibujo válido durante `WM_PAINT`.
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
    }

    // Marco del campo; con el foco en el campo, borde de acento.
    // SAFETY: consulta sin punteros.
    let focused = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == bar.edit;
    gdi::boxed(
        hdc,
        &rect_px(l.field, s),
        pal.field,
        if focused { pal.accent } else { pal.line },
    );

    // Contador en Plex Mono, a la derecha de su zona.
    // SAFETY: fuente propia, válida mientras la barra exista.
    unsafe {
        SelectObject(hdc, HGDIOBJ(bar.mono.0));
    }
    gdi::text(
        hdc,
        &bar.counter,
        &rect_px(l.counter, s),
        pal.muted,
        DT_RIGHT.0,
    );

    // Botones con ícono.
    // SAFETY: igual que arriba.
    unsafe {
        SelectObject(hdc, HGDIOBJ(bar.icons.0));
    }
    for (which, rect, glyph) in [
        (Hit::Previous, l.previous, GLYPH_UP),
        (Hit::Next, l.next, GLYPH_DOWN),
        (Hit::Close, l.close, GLYPH_CLOSE),
    ] {
        let r = rect_px(rect, s);
        if bar.hot == Some(which) {
            gdi::fill(hdc, &r, pal.hover);
        }
        gdi::text(hdc, glyph, &r, pal.text, DT_CENTER.0);
    }

    // Casilla «Distinguir mayúsculas».
    let boxr = rect_px(l.case_box, s);
    if bar.match_case {
        gdi::fill(hdc, &boxr, pal.accent);
        let ink = if bar.theme == Theme::Dark {
            NAVY_DEEP
        } else {
            WHITE
        };
        gdi::text(hdc, GLYPH_CHECK, &boxr, ink, DT_CENTER.0);
    } else {
        let line = if bar.hot == Some(Hit::MatchCase) {
            pal.accent
        } else {
            pal.muted
        };
        gdi::boxed(hdc, &boxr, pal.field, line);
    }
    // SAFETY: igual que arriba.
    unsafe {
        SelectObject(hdc, HGDIOBJ(bar.sans.0));
    }
    gdi::text(
        hdc,
        "Distinguir mayúsculas",
        &rect_px(l.case_label, s),
        pal.text,
        DT_LEFT.0,
    );
    // SAFETY: cierra el `BeginPaint` de arriba.
    unsafe {
        let _ = EndPaint(bar.hwnd, &ps);
    }
}

fn set_hot(hot: Option<Hit>) {
    with_bar(|b| {
        if b.hot != hot {
            b.hot = hot;
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(b.hwnd), None, false) };
        }
    });
}

extern "system" fn bar_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Todo lo pinta `WM_PAINT`: sin borrar el fondo no hay parpadeo.
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let painted = BAR.with(|b| {
                b.try_borrow().is_ok_and(|slot| {
                    slot.as_ref().is_some_and(|bar| {
                        if bar.hwnd == hwnd {
                            paint(bar);
                            true
                        } else {
                            false
                        }
                    })
                })
            });
            if painted {
                LRESULT(0)
            } else {
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_CTLCOLOREDIT => {
            let styled = with_bar(|b| {
                let pal = b.theme.palette();
                let hdc = HDC(wparam.0 as *mut _);
                // SAFETY: el contexto lo entrega Windows para este mensaje.
                unsafe {
                    SetTextColor(hdc, COLORREF(colorref(pal.text)));
                    SetBkColor(hdc, COLORREF(colorref(pal.field)));
                }
                b.field_brush
            });
            match styled {
                Some(brush) => LRESULT(brush.0 as isize),
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_COMMAND => {
            if ((wparam.0 >> 16) & 0xFFFF) as u32 == EN_CHANGE {
                let typed = with_bar(|b| (!b.programmatic).then(|| read_text(b.edit))).flatten();
                if let Some(text) = typed {
                    notify(FindEvent::Text(text));
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = gdi::lparam_xy(lparam);
            let hit_now = with_bar(|b| hit(x as f32 / b.scale, y as f32 / b.scale)).flatten();
            set_hot(hit_now);
            // Para saber cuándo el puntero sale (y apagar el resaltado).
            let needs_track = with_bar(|b| !std::mem::replace(&mut b.tracking, true));
            if needs_track == Some(true) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: `track` es válido durante la llamada.
                let _ = unsafe { TrackMouseEvent(&mut track) };
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_bar(|b| b.tracking = false);
            set_hot(None);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = gdi::lparam_xy(lparam);
            match with_bar(|b| hit(x as f32 / b.scale, y as f32 / b.scale)).flatten() {
                Some(Hit::Previous) => notify(FindEvent::Previous),
                Some(Hit::Next) => notify(FindEvent::Next),
                Some(Hit::MatchCase) => toggle_case(),
                Some(Hit::Close) => notify(FindEvent::Close),
                None => {}
            }
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// ¿La ventana de la barra está a la vista? (Para pruebas de integración y diagnóstico.)
#[allow(dead_code)]
pub(crate) fn is_visible() -> bool {
    with_bar(|b| {
        // SAFETY: consulta sin punteros sobre una ventana propia.
        unsafe { IsWindowVisible(b.hwnd) }.as_bool()
    })
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTER: u16 = 0x0D;
    const ESC: u16 = 0x1B;
    const F3: u16 = 0x72;

    #[test]
    fn enter_sigue_y_mayus_enter_vuelve() {
        assert_eq!(key_action(ENTER, false, false), Some(KeyAction::Next));
        assert_eq!(key_action(ENTER, false, true), Some(KeyAction::Previous));
        assert_eq!(key_action(F3, false, false), Some(KeyAction::Next));
        assert_eq!(key_action(F3, false, true), Some(KeyAction::Previous));
        assert_eq!(key_action(VK_G, true, false), Some(KeyAction::Next));
        assert_eq!(key_action(VK_G, true, true), Some(KeyAction::Previous));
    }

    #[test]
    fn esc_cierra_y_ctrl_f_selecciona() {
        assert_eq!(key_action(ESC, false, false), Some(KeyAction::Close));
        assert_eq!(key_action(VK_F, true, false), Some(KeyAction::SelectAll));
        // Escribir, copiar y pegar siguen su camino.
        assert_eq!(key_action(0x41, false, false), None);
        assert_eq!(key_action(0x43, true, false), None);
        assert_eq!(key_action(0x56, true, false), None);
        // Ctrl+Enter no es «siguiente».
        assert_eq!(key_action(ENTER, true, false), None);
    }

    #[test]
    fn contador_del_motor() {
        assert_eq!(counter_label(true, Some(12), Some(3)), "3 de 12");
        assert_eq!(counter_label(true, Some(1), Some(1)), "1 de 1");
        // Sin coincidencias.
        assert_eq!(counter_label(true, Some(0), Some(0)), "0 de 0");
        assert_eq!(counter_label(true, Some(0), Some(-1)), "0 de 0");
        // Sin texto o sin resultado aún no hay nada que contar.
        assert_eq!(counter_label(false, Some(5), Some(2)), "");
        assert_eq!(counter_label(true, None, None), "");
        // Si el motor aún no dio el índice, es la primera.
        assert_eq!(counter_label(true, Some(4), None), "1 de 4");
        // Un índice fuera de rango se acota.
        assert_eq!(counter_label(true, Some(4), Some(9)), "4 de 4");
        assert_eq!(counter_label(true, Some(4), Some(0)), "1 de 4");
    }

    #[test]
    fn zonas_dentro_de_la_barra_y_sin_solaparse() {
        let l = layout();
        for r in [
            l.field,
            l.counter,
            l.previous,
            l.next,
            l.case_box,
            l.case_label,
            l.close,
        ] {
            assert!(r.x >= 0.0 && r.right() <= WIDTH, "fuera de ancho: {r:?}");
            assert!(r.y >= 0.0 && r.bottom() <= HEIGHT, "fuera de alto: {r:?}");
        }
        assert!(l.field.right() <= l.counter.x);
        assert!(l.counter.right() <= l.previous.x);
        assert!(l.previous.right() <= l.next.x);
        assert!(l.next.right() <= l.case_box.x);
        assert!(l.case_label.right() <= l.close.x);
    }

    #[test]
    fn clic_en_cada_boton() {
        let l = layout();
        let center = |r: RectF| (r.x + r.width / 2.0, r.y + r.height / 2.0);
        let (x, y) = center(l.previous);
        assert_eq!(hit(x, y), Some(Hit::Previous));
        let (x, y) = center(l.next);
        assert_eq!(hit(x, y), Some(Hit::Next));
        let (x, y) = center(l.close);
        assert_eq!(hit(x, y), Some(Hit::Close));
        let (x, y) = center(l.case_label);
        assert_eq!(hit(x, y), Some(Hit::MatchCase));
        let (x, y) = center(l.case_box);
        assert_eq!(hit(x, y), Some(Hit::MatchCase));
        let (x, y) = center(l.field);
        assert_eq!(hit(x, y), None);
    }

    #[test]
    fn la_barra_va_arriba_a_la_derecha() {
        let content = RECT {
            left: 100,
            top: 200,
            right: 1100,
            bottom: 900,
        };
        let (x, y) = origin(content, 450, 1.0);
        assert_eq!((x, y), (1100 - 450 - 20, 208));
        // Con escala 1,5 los márgenes crecen.
        let (x, y) = origin(content, 675, 1.5);
        assert_eq!((x, y), (1100 - 675 - 30, 212));
        // Un área angosta no deja la barra fuera por la izquierda.
        let narrow = RECT {
            left: 100,
            top: 0,
            right: 400,
            bottom: 300,
        };
        assert_eq!(origin(narrow, 450, 1.0).0, 100);
    }
}

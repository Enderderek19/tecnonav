//! Diálogo propio para editar un marcador, nombrar una carpeta, guardar la página con la
//! estrella o confirmar algo (quitar una carpeta, abrir muchas pestañas): título, un mensaje o
//! campos de texto, un selector de carpeta opcional y los botones, con los colores del tema
//! (los diálogos de Windows salen blancos).
//!
//! Es modal: deshabilita la ventana principal mientras está abierto y corre su propio bucle de
//! mensajes, como el menú. Enter guarda, Esc o Alt+F4 cancelan y Tab pasa de un campo a otro.

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{
            COLORREF, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT,
            WPARAM,
        },
        Graphics::Gdi::{
            BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, ClientToScreen, CreateFontW,
            CreatePen, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_EDITCONTROL,
            DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
            DeleteObject, DrawTextW, Ellipse, EndPaint, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD,
            FillRect, GetStockObject, HBRUSH, HDC, HFONT, HGDIOBJ, HOLLOW_BRUSH, InvalidateRect,
            LineTo, MoveToEx, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SelectObject, SetBkColor,
            SetBkMode, SetTextColor, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{EM_SETLIMITTEXT, EM_SETSEL},
            Input::KeyboardAndMouse::{
                EnableWindow, GetKeyState, SetFocus, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_TAB,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, ES_AUTOHSCROLL,
                ES_LEFT, ES_PASSWORD, GetClientRect, GetMessageW, GetWindowRect,
                GetWindowTextLengthW, GetWindowTextW, HMENU, IDC_ARROW, KillTimer, LoadCursorW,
                MSG, PostQuitMessage, RegisterClassW, SW_SHOW, SendMessageW, SetForegroundWindow,
                SetTimer, SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
                WINDOW_STYLE, WM_CLOSE, WM_CTLCOLOREDIT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
                WM_MOUSEMOVE, WM_PAINT, WM_QUIT, WM_SETFONT, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW,
                WS_CHILD, WS_EX_TOOLWINDOW, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    Theme,
    menu::{self, MenuEntry, MenuIcon},
    save_panel::CLICK_GRACE,
    theme::colorref,
};

const CLASS_NAME: PCWSTR = w!("TecnoNavDialogo");
/// Medidas en DIP.
const WIDTH: f32 = 440.0;
const PAD: f32 = 20.0;
const TITLE_HEIGHT: f32 = 30.0;
const LABEL_HEIGHT: f32 = 20.0;
const FIELD_HEIGHT: f32 = 34.0;
const FIELD_GAP: f32 = 12.0;
const FIELD_INSET: f32 = 9.0;
/// Alto del control de edición dentro de su caja: deja aire para acentos y descendentes.
const EDIT_HEIGHT: f32 = 24.0;
const BUTTON_WIDTH: f32 = 104.0;
const BUTTON_HEIGHT: f32 = 34.0;
const BUTTON_GAP: f32 = 8.0;
const TEXT_SIZE: f32 = 14.0;
const TITLE_SIZE: f32 = 17.0;
/// Alto del mensaje de una confirmación: dos renglones.
const MESSAGE_HEIGHT: f32 = 46.0;
/// Franja navy de lo que pide TECNO NAV y no una página: su alto, el aire bajo ella y el lado de
/// la llave.
const BAND_HEIGHT: f32 = 46.0;
const BAND_GAP: f32 = 12.0;
const KEY_SIZE: f32 = 18.0;
/// Temporizador de un disparo del plazo.
const TIMEOUT_TIMER: usize = 1;
/// Tope de lo que se escribe en un campo (una dirección larga cabe).
const MAX_FIELD_CHARS: usize = 8 * 1024;
/// Sangría por nivel en la lista de carpetas del selector.
const CHOICE_INDENT: &str = "    ";
/// Navy y teal de la marca, para el botón principal.
pub(crate) use crate::theme::{NAVY, NAVY_DEEP, TEAL};

/// Un campo del diálogo: su etiqueta y el texto con que empieza.
pub(crate) struct Field {
    pub label: &'static str,
    pub value: String,
}

/// Selector de una opción de una lista (la carpeta de un marcador). Cada opción lleva su nivel
/// de anidado, para sangrarla en la lista.
pub(crate) struct Choice {
    pub label: &'static str,
    pub options: Vec<(String, u32)>,
    pub selected: usize,
}

/// Lo que se le pide al diálogo.
pub(crate) struct Prompt {
    pub title: String,
    /// Texto bajo el título (confirmaciones); los campos van debajo si hay.
    pub message: Option<String>,
    pub fields: Vec<Field>,
    pub choice: Option<Choice>,
    /// Botón a la izquierda que cierra con [`Outcome::Extra`] (por ejemplo, "Quitar").
    pub extra: Option<&'static str>,
    /// Texto del botón principal.
    pub confirm: &'static str,
}

impl Prompt {
    /// Diálogo simple: campos de texto, Guardar y Cancelar.
    pub(crate) fn fields(title: &str, fields: Vec<Field>) -> Self {
        Self {
            title: title.to_owned(),
            message: None,
            fields,
            choice: None,
            extra: None,
            confirm: "Guardar",
        }
    }

    /// Confirmación: un mensaje, el botón principal con `confirm` y Cancelar.
    pub(crate) fn confirmation(title: &str, message: String, confirm: &'static str) -> Self {
        Self {
            title: title.to_owned(),
            message: Some(message),
            fields: Vec::new(),
            choice: None,
            extra: None,
            confirm,
        }
    }
}

/// Ajustes de un diálogo para las páginas web (avisos, autenticación). Los diálogos de la
/// interfaz usan [`Options::default`] y se comportan como siempre.
pub(crate) struct Options {
    /// Texto del botón de cancelar; `None` lo quita (un `alert` solo tiene «Aceptar»).
    pub cancel_label: Option<&'static str>,
    /// Los campos se devuelven tal cual: sin recortar espacios y sin exigir que no estén
    /// vacíos (una contraseña puede llevar espacios; un `prompt` puede quedar vacío).
    pub raw: bool,
    /// Campos que ocultan lo escrito (contraseñas), por posición.
    pub secret: Vec<bool>,
    /// Alto del mensaje en DIP.
    pub message_h: f32,
    /// Lo pide TECNO NAV y no una página: franja navy con la llave.
    pub own: bool,
    /// Esquina superior izquierda en píxeles de pantalla; sin ella va centrado.
    pub anchor: Option<(i32, i32)>,
    /// Se cancela solo a este plazo.
    pub timeout: Option<Duration>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            cancel_label: Some("Cancelar"),
            raw: false,
            secret: Vec::new(),
            message_h: MESSAGE_HEIGHT,
            own: false,
            anchor: None,
            timeout: None,
        }
    }
}

/// Aire de más entre el título y el mensaje.
fn band_gap(own: bool) -> f32 {
    if own { BAND_GAP } else { 0.0 }
}

/// Cómo se cerró el diálogo.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Botón principal o Enter: el texto de cada campo (sin espacios en los bordes, ninguno
    /// vacío; ninguno en una confirmación) y la opción elegida del selector (0 si no hay).
    Saved {
        values: Vec<String>,
        choice: usize,
    },
    /// El botón extra.
    Extra,
    Cancelled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hot {
    None,
    Confirm,
    Cancel,
    Extra,
    Choice,
}

struct DialogState {
    hwnd: HWND,
    title: String,
    message: Option<String>,
    /// Alto del mensaje en DIP (0 sin mensaje); corre las filas hacia abajo.
    message_h: f32,
    labels: Vec<&'static str>,
    edits: Vec<HWND>,
    choice: Option<Choice>,
    choice_rect: RECT,
    extra_label: Option<&'static str>,
    confirm_label: &'static str,
    opts: Options,
    theme: Theme,
    scale: f32,
    dpi: u32,
    font: HFONT,
    title_font: HFONT,
    field_brush: HBRUSH,
    confirm: RECT,
    cancel: RECT,
    extra: RECT,
    hot: Hot,
    /// Botón apretado: solo vale si se suelta sobre él mismo.
    pressed: Hot,
    /// Cuándo se mostró.
    shown: Instant,
    result: Option<Outcome>,
}

thread_local! {
    static DIALOG: RefCell<Option<DialogState>> = const { RefCell::new(None) };
}

pub(crate) fn px(v: f32, scale: f32) -> i32 {
    (v * scale).round() as i32
}

pub(crate) fn make_font(size: f32, weight: i32, scale: f32) -> HFONT {
    // SAFETY: parámetros por valor y cadena estática.
    unsafe {
        CreateFontW(
            -px(size, scale),
            0,
            0,
            0,
            weight,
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

pub(crate) fn read_text(edit: HWND) -> String {
    // SAFETY: el búfer tiene el tamaño pedido más el terminador.
    unsafe {
        let len = GetWindowTextLengthW(edit).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let copied = GetWindowTextW(edit, &mut buf).max(0) as usize;
        let text = String::from_utf16_lossy(&buf[..copied.min(len)]);
        // El búfer pudo llevar una contraseña: no queda copia en memoria libre.
        buf.fill(0);
        text
    }
}

/// Alto de una fila (etiqueta, caja y separación).
fn row_height() -> f32 {
    LABEL_HEIGHT + FIELD_HEIGHT + FIELD_GAP
}

/// Parte de arriba de la fila `i`, en DIP, bajo un mensaje de alto `message_h`.
fn row_top(i: usize, message_h: f32) -> f32 {
    PAD + TITLE_HEIGHT + message_h + i as f32 * row_height()
}

/// Alto total del diálogo con `rows` filas (campos más selector), en DIP.
fn dialog_height(rows: usize, message_h: f32) -> f32 {
    row_top(rows, message_h) + 8.0 + BUTTON_HEIGHT + PAD
}

/// Muestra el diálogo sobre `owner` y espera.
pub(crate) fn prompt(owner: HWND, request: Prompt, dpi: u32, theme: Theme) -> Outcome {
    prompt_with(owner, request, dpi, theme, Options::default())
}

/// Igual que [`prompt`], con los ajustes de `opts` (ver [`Options`]).
pub(crate) fn prompt_with(
    owner: HWND,
    request: Prompt,
    dpi: u32,
    theme: Theme,
    opts: Options,
) -> Outcome {
    let busy = DIALOG.with(|d| d.try_borrow().map_or(true, |d| d.is_some()));
    let empty = request.fields.is_empty() && request.choice.is_none() && request.message.is_none();
    if empty || busy {
        return Outcome::Cancelled;
    }
    let scale = dpi as f32 / 96.0;
    // SAFETY: con `None` devuelve el módulo del ejecutable actual.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .map(Into::into)
        .unwrap_or_default();
    let class = WNDCLASSW {
        lpfnWndProc: Some(dialog_proc),
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        // SAFETY: cursor del sistema.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada; registrar dos veces falla sin efecto.
    if unsafe { RegisterClassW(&class) } == 0 {
        let err = windows::core::Error::from_thread();
        if err.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
            log::warn!("no se pudo registrar la clase del diálogo: {err}");
            return Outcome::Cancelled;
        }
    }

    let rows = request.fields.len() + usize::from(request.choice.is_some());
    let message_h = band_gap(opts.own)
        + if request.message.is_some() {
            opts.message_h
        } else {
            0.0
        };
    let height = dialog_height(rows, message_h);
    let (w_px, h_px) = (px(WIDTH, scale), px(height, scale));
    let mut owner_rect = RECT::default();
    // SAFETY: ventana del llamador; `owner_rect` es un destino válido.
    let _ = unsafe { GetWindowRect(owner, &mut owner_rect) };
    let centered = (
        owner_rect.left + ((owner_rect.right - owner_rect.left) - w_px) / 2,
        owner_rect.top + px(110.0, scale),
    );
    let (x, y) = opts.anchor.unwrap_or(centered);
    let timeout = opts.timeout;
    // SAFETY: clase registrada arriba; la ventana es propiedad de `owner`.
    let created = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME,
            &HSTRING::from(request.title.as_str()),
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
        return Outcome::Cancelled;
    };

    let font = make_font(TEXT_SIZE, FW_NORMAL.0 as i32, scale);
    let title_font = make_font(TITLE_SIZE, FW_SEMIBOLD.0 as i32, scale);
    let pal = theme.palette();
    // SAFETY: color por valor; se borra al cerrar.
    let field_brush = unsafe { CreateSolidBrush(COLORREF(colorref(pal.field))) };
    let mut edits = Vec::new();
    let mut labels = Vec::new();
    for (i, field) in request.fields.iter().enumerate() {
        let box_top = px(row_top(i, message_h) + LABEL_HEIGHT, scale);
        let edit_h = px(EDIT_HEIGHT, scale);
        // SAFETY: control del sistema, hijo del diálogo.
        let edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                &HSTRING::from(field.value.as_str()),
                WINDOW_STYLE(
                    WS_CHILD.0
                        | WS_VISIBLE.0
                        | WS_TABSTOP.0
                        | ES_AUTOHSCROLL as u32
                        | ES_LEFT as u32
                        | if opts.secret.get(i).copied().unwrap_or(false) {
                            ES_PASSWORD as u32
                        } else {
                            0
                        },
                ),
                px(PAD + FIELD_INSET, scale),
                box_top + (px(FIELD_HEIGHT, scale) - edit_h) / 2,
                px(WIDTH - 2.0 * (PAD + FIELD_INSET), scale),
                edit_h,
                Some(hwnd),
                Some(HMENU((100 + i) as *mut _)),
                Some(instance),
                None,
            )
        };
        let Ok(edit) = edit else {
            // SAFETY: ventana y objetos propios recién creados.
            unsafe {
                let _ = DestroyWindow(hwnd);
                let _ = DeleteObject(HGDIOBJ(font.0));
                let _ = DeleteObject(HGDIOBJ(title_font.0));
                let _ = DeleteObject(HGDIOBJ(field_brush.0));
            }
            return Outcome::Cancelled;
        };
        // SAFETY: control propio; la fuente vive hasta cerrar el diálogo.
        unsafe {
            SendMessageW(
                edit,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            SendMessageW(
                edit,
                EM_SETLIMITTEXT,
                Some(WPARAM(MAX_FIELD_CHARS)),
                Some(LPARAM(0)),
            );
        }
        edits.push(edit);
        labels.push(field.label);
    }
    let choice_row = request.fields.len();
    let choice_rect = RECT {
        left: px(PAD, scale),
        top: px(row_top(choice_row, message_h) + LABEL_HEIGHT, scale),
        right: w_px - px(PAD, scale),
        bottom: px(
            row_top(choice_row, message_h) + LABEL_HEIGHT + FIELD_HEIGHT,
            scale,
        ),
    };
    let buttons_top = px(height - PAD - BUTTON_HEIGHT, scale);
    let confirm = RECT {
        left: w_px - px(PAD + BUTTON_WIDTH, scale),
        top: buttons_top,
        right: w_px - px(PAD, scale),
        bottom: buttons_top + px(BUTTON_HEIGHT, scale),
    };
    let cancel = RECT {
        left: confirm.left - px(BUTTON_GAP + BUTTON_WIDTH, scale),
        right: confirm.left - px(BUTTON_GAP, scale),
        ..confirm
    };
    let extra = RECT {
        left: px(PAD, scale),
        right: px(PAD + BUTTON_WIDTH, scale),
        ..confirm
    };
    DIALOG.with(|d| {
        *d.borrow_mut() = Some(DialogState {
            hwnd,
            title: request.title,
            message: request.message,
            message_h,
            labels,
            edits: edits.clone(),
            choice: request.choice,
            choice_rect,
            extra_label: request.extra,
            confirm_label: request.confirm,
            opts,
            theme,
            scale,
            dpi,
            font,
            title_font,
            field_brush,
            confirm,
            cancel,
            extra,
            hot: Hot::None,
            pressed: Hot::None,
            shown: Instant::now(),
            result: None,
        });
    });

    // SAFETY: ventanas propias del mismo hilo. La principal se vuelve a habilitar antes de
    // destruir el diálogo, para que Windows le devuelva la activación.
    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        if let Some(&first) = edits.first() {
            let _ = SetFocus(Some(first));
            SendMessageW(first, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        } else {
            let _ = SetFocus(Some(hwnd));
        }
    }
    if let Some(timeout) = timeout {
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: ventana propia; se mata al cerrar.
        unsafe { SetTimer(Some(hwnd), TIMEOUT_TIMER, ms.max(1), None) };
    }
    run_loop(&edits);
    if timeout.is_some() {
        // SAFETY: ventana propia, aún viva.
        let _ = unsafe { KillTimer(Some(hwnd), TIMEOUT_TIMER) };
    }

    let state = DIALOG.with(|d| d.borrow_mut().take());
    // Lo escrito en un campo oculto se borra del control antes de destruirlo.
    if let Some(state) = &state {
        for (i, &edit) in state.edits.iter().enumerate() {
            if state.opts.secret.get(i).copied().unwrap_or(false) {
                // SAFETY: control propio, aún vivo.
                let _ = unsafe { SetWindowTextW(edit, &HSTRING::new()) };
            }
        }
    }
    // SAFETY: ventanas y objetos propios; se sueltan una sola vez.
    unsafe {
        let _ = EnableWindow(owner, true);
        let _ = DestroyWindow(hwnd);
        let _ = SetForegroundWindow(owner);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(title_font.0));
        let _ = DeleteObject(HGDIOBJ(field_brush.0));
    }
    state.and_then(|s| s.result).unwrap_or(Outcome::Cancelled)
}

fn is_done() -> bool {
    DIALOG.with(|d| {
        d.try_borrow()
            .is_ok_and(|d| d.as_ref().is_none_or(|s| s.result.is_some()))
    })
}

fn with_state<R>(f: impl FnOnce(&mut DialogState) -> R) -> Option<R> {
    DIALOG.with(|d| {
        let mut slot = d.try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    })
}

/// Guarda si ningún campo está vacío; si no, pone el foco en el vacío.
fn try_save(state: &mut DialogState) {
    if state.opts.raw {
        let values: Vec<String> = state.edits.iter().map(|&e| read_text(e)).collect();
        let choice = state.choice.as_ref().map_or(0, |c| c.selected);
        state.result = Some(Outcome::Saved { values, choice });
        return;
    }
    let values: Vec<String> = state
        .edits
        .iter()
        .map(|&e| read_text(e).trim().to_owned())
        .collect();
    if let Some(empty) = values.iter().position(String::is_empty) {
        // SAFETY: llamada sin punteros sobre un control propio.
        let _ = unsafe { SetFocus(Some(state.edits[empty])) };
        return;
    }
    let choice = state.choice.as_ref().map_or(0, |c| c.selected);
    state.result = Some(Outcome::Saved { values, choice });
}

/// ¿Vale ya una respuesta? Una pregunta de TECNO NAV sin campos puede salir porque una página lo
/// pide, en medio de un clic o un Enter que iban para otra cosa: los primeros no cuentan. Lógica
/// pura.
fn settled(own: bool, has_fields: bool, shown_for: Duration) -> bool {
    !own || has_fields || shown_for >= CLICK_GRACE
}

impl DialogState {
    fn settled(&self) -> bool {
        settled(self.opts.own, !self.edits.is_empty(), self.shown.elapsed())
    }

    /// ¿Vale este Enter? Uno que ya venía apretado desde antes, no.
    fn accepts_enter(&self, repeated: bool) -> bool {
        self.settled() && !(repeated && self.opts.own && self.edits.is_empty())
    }
}

fn cancel(state: &mut DialogState) {
    state.result = Some(Outcome::Cancelled);
}

fn run_loop(edits: &[HWND]) {
    let mut msg = MSG::default();
    while !is_done() {
        // SAFETY: `msg` es un destino válido.
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 == 0 || got.0 == -1 {
            if msg.message == WM_QUIT {
                // SAFETY: llamada sin punteros; el bucle principal recibe la salida.
                unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            }
            with_state(cancel);
            break;
        }
        if msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN {
            let vk = msg.wParam.0 as u16;
            if vk == VK_RETURN.0 {
                // Bit 30: la tecla ya estaba apretada.
                let repeated = msg.lParam.0 & (1 << 30) != 0;
                with_state(|s| {
                    if s.accepts_enter(repeated) {
                        try_save(s);
                    }
                });
                continue;
            }
            if vk == VK_ESCAPE.0 {
                with_state(cancel);
                continue;
            }
            if vk == VK_TAB.0 && edits.len() > 1 {
                // SAFETY: consulta sin punteros.
                let back = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
                let current = edits.iter().position(|&e| e == msg.hwnd).unwrap_or(0);
                let next = if back {
                    (current + edits.len() - 1) % edits.len()
                } else {
                    (current + 1) % edits.len()
                };
                // SAFETY: control propio.
                unsafe {
                    let _ = SetFocus(Some(edits[next]));
                    SendMessageW(edits[next], EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                continue;
            }
        }
        // SAFETY: `msg` viene de `GetMessageW`.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub(crate) fn contains(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Qué botón o selector queda bajo `(x, y)`.
fn hot_at(state: &DialogState, x: i32, y: i32) -> Hot {
    if contains(&state.confirm, x, y) {
        Hot::Confirm
    } else if state.opts.cancel_label.is_some() && contains(&state.cancel, x, y) {
        Hot::Cancel
    } else if state.extra_label.is_some() && contains(&state.extra, x, y) {
        Hot::Extra
    } else if state.choice.is_some() && contains(&state.choice_rect, x, y) {
        Hot::Choice
    } else {
        Hot::None
    }
}

/// Abre la lista del selector bajo su caja y guarda lo elegido.
fn pick_choice() {
    let Some((hwnd, mut anchor, entries, dpi, theme)) = with_state(|s| {
        let choice = s.choice.as_ref()?;
        let entries: Vec<MenuEntry> = choice
            .options
            .iter()
            .enumerate()
            .map(|(i, (label, depth))| {
                let indent = CHOICE_INDENT.repeat(*depth as usize);
                MenuEntry::item(format!("{indent}{label}"), i + 1)
                    .with_icon(MenuIcon::Folder)
                    .with_checked(i == choice.selected)
            })
            .collect();
        Some((s.hwnd, s.choice_rect, entries, s.dpi, s.theme))
    })
    .flatten() else {
        return;
    };
    let mut origin = POINT {
        x: anchor.left,
        y: anchor.top,
    };
    let mut corner = POINT {
        x: anchor.right,
        y: anchor.bottom,
    };
    // SAFETY: ventana propia; los puntos viven durante las llamadas.
    unsafe {
        let _ = ClientToScreen(hwnd, &mut origin);
        let _ = ClientToScreen(hwnd, &mut corner);
    }
    anchor = RECT {
        left: origin.x,
        top: origin.y,
        right: corner.x,
        bottom: corner.y,
    };
    let picked = menu::track_pick(hwnd, entries, anchor, menu::Align::Left, dpi, theme);
    if let Some(pick) = picked {
        with_state(|s| {
            if let Some(choice) = s.choice.as_mut()
                && pick.command >= 1
                && pick.command <= choice.options.len()
            {
                choice.selected = pick.command - 1;
            }
        });
    }
    // SAFETY: ventana propia.
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

pub(crate) fn fill(hdc: HDC, r: &RECT, hex: u32) {
    // SAFETY: pincel temporal; se borra enseguida.
    unsafe {
        let brush = CreateSolidBrush(COLORREF(colorref(hex)));
        FillRect(hdc, r, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

/// Rectángulo con borde de 1 px: fondo `bg` y borde `line`.
pub(crate) fn boxed(hdc: HDC, r: &RECT, bg: u32, line: u32) {
    fill(hdc, r, line);
    let inner = RECT {
        left: r.left + 1,
        top: r.top + 1,
        right: r.right - 1,
        bottom: r.bottom - 1,
    };
    fill(hdc, &inner, bg);
}

pub(crate) fn text(hdc: HDC, s: &str, r: &RECT, hex: u32, align: u32) {
    // Vacío no se dibuja: ver `gdi::text` (DrawTextW lee el puntero colgante de un búfer vacío).
    if s.is_empty() {
        return;
    }
    let mut wide: Vec<u16> = s.encode_utf16().collect();
    let mut rect = *r;
    // SAFETY: el texto y el rectángulo viven durante la llamada.
    unsafe {
        SetTextColor(hdc, COLORREF(colorref(hex)));
        DrawTextW(
            hdc,
            &mut wide,
            &mut rect,
            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(align)
                | DT_VCENTER
                | DT_SINGLELINE
                | DT_END_ELLIPSIS,
        );
    }
}

/// Texto en varios renglones, cortado con puntos suspensivos si no cabe.
fn paragraph(hdc: HDC, s: &str, r: &RECT, hex: u32) {
    // Vacío no se dibuja (un `alert("")` de una página llegaría aquí): ver `gdi::text`.
    if s.is_empty() {
        return;
    }
    let mut wide: Vec<u16> = s.encode_utf16().collect();
    let mut rect = *r;
    // SAFETY: el texto y el rectángulo viven durante la llamada.
    unsafe {
        SetTextColor(hdc, COLORREF(colorref(hex)));
        DrawTextW(
            hdc,
            &mut wide,
            &mut rect,
            DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS,
        );
    }
}

/// Botón principal: navy con texto blanco; al pasar, teal con texto navy profundo. En oscuro,
/// teal con texto navy profundo y, al pasar, blanco.
pub(crate) fn primary_colors(dark: bool, hot: bool) -> (u32, u32) {
    match (dark, hot) {
        (false, false) => (NAVY, 0xFFFFFF),
        (false, true) | (true, false) => (TEAL, NAVY_DEEP),
        (true, true) => (0xFFFFFF, NAVY_DEEP),
    }
}

/// Franja navy con la llave, el título y el nombre del navegador: lo que distingue un diálogo de
/// TECNO NAV de uno que pide una página.
fn paint_band(hdc: HDC, state: &DialogState, client: &RECT) {
    let s = state.scale;
    let band = RECT {
        left: 0,
        top: 0,
        right: client.right,
        bottom: px(BAND_HEIGHT, s),
    };
    fill(hdc, &band, NAVY);
    let left = px(PAD, s);
    let key_top = (band.bottom - px(KEY_SIZE, s)) / 2;
    key(hdc, left, key_top, px(KEY_SIZE, s), px(1.7, s).max(1));
    let title = RECT {
        left: left + px(KEY_SIZE + 10.0, s),
        right: client.right - px(PAD, s),
        ..band
    };
    text(hdc, &state.title, &title, 0xFFFFFF, DT_LEFT.0);
    // SAFETY: contexto de dibujo válido durante `WM_PAINT`.
    unsafe { SelectObject(hdc, HGDIOBJ(state.font.0)) };
    text(hdc, "TECNO NAV", &title, TEAL, DT_RIGHT.0);
}

/// La llave de Lucide (la de la barra de direcciones), en teal: cuadrícula de 24 llevada a `side`.
fn key(hdc: HDC, x: i32, y: i32, side: i32, width: i32) {
    let at = |v: f32| (v * side as f32 / 24.0).round() as i32;
    // SAFETY: lápiz propio, seleccionado y soltado aquí; el resto son llamadas por valor.
    unsafe {
        let pen = CreatePen(PS_SOLID, width, COLORREF(colorref(TEAL)));
        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
        let old_brush = SelectObject(hdc, GetStockObject(HOLLOW_BRUSH));
        let _ = Ellipse(hdc, x + at(2.0), y + at(10.0), x + at(13.0), y + at(21.0));
        for (from, to) in [
            ((21.0, 2.0), (11.4, 11.6)),
            ((15.5, 7.5), (18.5, 10.5)),
            ((18.5, 10.5), (22.0, 7.0)),
            ((22.0, 7.0), (19.0, 4.0)),
        ] {
            let _ = MoveToEx(hdc, x + at(from.0), y + at(from.1), None);
            let _ = LineTo(hdc, x + at(to.0), y + at(to.1));
        }
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn paint(state: &DialogState) {
    let pal = state.theme.palette();
    let s = state.scale;
    let dark = state.theme == Theme::Dark;
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: dentro de `WM_PAINT` de la ventana propia.
    let hdc = unsafe { BeginPaint(state.hwnd, &mut ps) };
    let mut client = RECT::default();
    // SAFETY: ventana propia.
    let _ = unsafe { GetClientRect(state.hwnd, &mut client) };
    boxed(hdc, &client, pal.surface, pal.divider);
    // SAFETY: contexto de dibujo válido durante `WM_PAINT`.
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        SelectObject(hdc, HGDIOBJ(state.title_font.0));
    }
    if state.opts.own {
        paint_band(hdc, state, &client);
    } else {
        let title = RECT {
            left: px(PAD, s),
            top: px(PAD - 6.0, s),
            right: client.right - px(PAD, s),
            bottom: px(PAD - 6.0 + TITLE_HEIGHT, s),
        };
        text(hdc, &state.title, &title, pal.text, DT_LEFT.0);
    }
    // SAFETY: igual que arriba.
    unsafe {
        SelectObject(hdc, HGDIOBJ(state.font.0));
    }
    if let Some(message) = &state.message {
        let area = RECT {
            left: px(PAD, s),
            top: px(PAD + TITLE_HEIGHT + band_gap(state.opts.own), s),
            right: client.right - px(PAD, s),
            bottom: px(PAD + TITLE_HEIGHT + state.message_h - 8.0, s),
        };
        paragraph(hdc, message, &area, pal.text);
    }
    let mut labels: Vec<&str> = state.labels.clone();
    if let Some(choice) = &state.choice {
        labels.push(choice.label);
    }
    for (i, label) in labels.iter().enumerate() {
        let top = row_top(i, state.message_h);
        let label_rect = RECT {
            left: px(PAD, s),
            top: px(top, s),
            right: client.right - px(PAD, s),
            bottom: px(top + LABEL_HEIGHT - 2.0, s),
        };
        text(hdc, label, &label_rect, pal.muted, DT_LEFT.0);
        let field = RECT {
            left: px(PAD, s),
            top: px(top + LABEL_HEIGHT, s),
            right: client.right - px(PAD, s),
            bottom: px(top + LABEL_HEIGHT + FIELD_HEIGHT, s),
        };
        let line = if i == state.labels.len() && state.hot == Hot::Choice {
            pal.accent
        } else {
            pal.line
        };
        boxed(hdc, &field, pal.field, line);
    }
    if let Some(choice) = &state.choice {
        let inner = RECT {
            left: state.choice_rect.left + px(FIELD_INSET, s),
            right: state.choice_rect.right - px(FIELD_INSET, s),
            ..state.choice_rect
        };
        let current = choice
            .options
            .get(choice.selected)
            .map_or("", |(label, _)| label.as_str());
        text(hdc, current, &inner, pal.text, DT_LEFT.0);
        text(hdc, "\u{25BE}", &inner, pal.muted, DT_RIGHT.0);
    }
    let (bg, fg) = primary_colors(dark, state.hot == Hot::Confirm);
    fill(hdc, &state.confirm, bg);
    text(hdc, state.confirm_label, &state.confirm, fg, DT_CENTER.0);
    if let Some(label) = state.opts.cancel_label {
        secondary(
            hdc,
            &state.cancel,
            label,
            state.hot == Hot::Cancel,
            dark,
            pal,
        );
    }
    if let Some(extra) = state.extra_label {
        secondary(hdc, &state.extra, extra, state.hot == Hot::Extra, dark, pal);
    }
    // SAFETY: cierra el `BeginPaint` de arriba.
    unsafe {
        let _ = EndPaint(state.hwnd, &ps);
    }
}

/// Botón secundario: borde y texto; al pasar se invierte (claro: navy con texto blanco;
/// oscuro: blanco con texto navy).
pub(crate) fn secondary(
    hdc: HDC,
    r: &RECT,
    label: &str,
    hot: bool,
    dark: bool,
    pal: &crate::theme::Palette,
) {
    if hot {
        let (bg, fg) = if dark {
            (0xFFFFFF, NAVY)
        } else {
            (NAVY, 0xFFFFFF)
        };
        fill(hdc, r, bg);
        text(hdc, label, r, fg, DT_CENTER.0);
    } else {
        boxed(hdc, r, pal.surface, pal.line);
        text(hdc, label, r, pal.text, DT_CENTER.0);
    }
}

pub(crate) fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut painted = false;
            DIALOG.with(|d| {
                if let Ok(slot) = d.try_borrow()
                    && let Some(state) = slot.as_ref()
                    && state.hwnd == hwnd
                {
                    paint(state);
                    painted = true;
                }
            });
            if painted {
                LRESULT(0)
            } else {
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_CTLCOLOREDIT => {
            let mut brush = None;
            DIALOG.with(|d| {
                if let Ok(slot) = d.try_borrow()
                    && let Some(state) = slot.as_ref()
                {
                    let pal = state.theme.palette();
                    let hdc = HDC(wparam.0 as *mut _);
                    // SAFETY: el contexto lo entrega Windows para este mensaje.
                    unsafe {
                        SetTextColor(hdc, COLORREF(colorref(pal.text)));
                        SetBkColor(hdc, COLORREF(colorref(pal.field)));
                    }
                    brush = Some(state.field_brush);
                }
            });
            match brush {
                Some(b) => LRESULT(b.0 as isize),
                // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_MOUSEMOVE => {
            let (x, y) = lparam_xy(lparam);
            let changed = with_state(|s| {
                let hot = hot_at(s, x, y);
                std::mem::replace(&mut s.hot, hot) != hot
            });
            if changed == Some(true) {
                // SAFETY: ventana propia.
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lparam_xy(lparam);
            with_state(|s| {
                s.pressed = if s.settled() {
                    hot_at(s, x, y)
                } else {
                    Hot::None
                };
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            let hot = with_state(|s| {
                let pressed = std::mem::replace(&mut s.pressed, Hot::None);
                if hot_at(s, x, y) == pressed {
                    pressed
                } else {
                    Hot::None
                }
            })
            .unwrap_or(Hot::None);
            match hot {
                Hot::Confirm => {
                    with_state(try_save);
                }
                Hot::Cancel => {
                    with_state(cancel);
                }
                Hot::Extra => {
                    with_state(|s| s.result = Some(Outcome::Extra));
                }
                Hot::Choice => pick_choice(),
                Hot::None => {}
            }
            LRESULT(0)
        }
        // Venció el plazo: se cancela y lo escrito se borra como siempre.
        WM_TIMER if wparam.0 == TIMEOUT_TIMER => {
            with_state(cancel);
            LRESULT(0)
        }
        // Alt+F4 o cerrar desde fuera: se cancela por el bucle propio; destruir la ventana
        // aquí dejaría la principal deshabilitada.
        WM_CLOSE => {
            with_state(cancel);
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_questions_ignore_the_first_moment() {
        let soon = Duration::from_millis(100);
        assert!(!settled(true, false, soon));
        assert!(settled(true, false, CLICK_GRACE));
        // Los de página y los que piden la clave responden de una vez.
        assert!(settled(false, false, soon));
        assert!(settled(true, true, soon));
    }

    #[test]
    fn hit_test_of_buttons() {
        let r = RECT {
            left: 10,
            top: 10,
            right: 20,
            bottom: 20,
        };
        assert!(contains(&r, 10, 10));
        assert!(!contains(&r, 20, 15));
        assert_eq!(px(10.0, 1.5), 15);
    }

    #[test]
    fn rows_stack_and_the_buttons_go_below() {
        assert!(row_top(1, 0.0) > row_top(0, 0.0));
        assert!(dialog_height(2, 0.0) > row_top(2, 0.0) + BUTTON_HEIGHT);
    }

    #[test]
    fn a_message_pushes_the_rows_and_buttons_down() {
        assert_eq!(row_top(0, MESSAGE_HEIGHT), row_top(0, 0.0) + MESSAGE_HEIGHT);
        assert!(dialog_height(0, MESSAGE_HEIGHT) > row_top(0, 0.0) + MESSAGE_HEIGHT);
        let ask = Prompt::confirmation("Quitar carpeta", "¿Seguro?".into(), "Quitar");
        assert!(ask.fields.is_empty() && ask.message.is_some());
    }

    #[test]
    fn primary_button_inverts_on_hover() {
        assert_eq!(primary_colors(false, false), (NAVY, 0xFFFFFF));
        assert_eq!(primary_colors(false, true), (TEAL, NAVY_DEEP));
    }
}

//! Pantalla de impresión propia (Etapa 10): destino, copias, orientación, páginas, color,
//! márgenes, encabezados, fondos y escala, con los colores del tema (la de Edge sale blanca y
//! con su propio estilo).
//!
//! Es modal como [`crate::dialog`]: deshabilita la ventana principal y corre su propio bucle de
//! mensajes. Enter imprime, Esc o Alt+F4 cancelan y Tab pasa de un campo de texto a otro. Las
//! listas se abren con el menú propio.
//!
//! Sin vista previa en esta versión: el motor de páginas no ofrece una vista previa que se
//! pueda dibujar dentro de una pantalla propia sin cargar la de Edge; queda como mejora.
//!
//! Este módulo no habla con el motor: devuelve las elecciones ([`PrintChoices`]) y quien integra
//! las traduce y las valida (con un `validate` que le da el texto del error en español).

use std::cell::RefCell;

use windows::{
    Win32::{
        Foundation::{
            COLORREF, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT,
            WPARAM,
        },
        Graphics::Gdi::{
            BeginPaint, ClientToScreen, CreateSolidBrush, DT_CENTER, DT_LEFT, DT_RIGHT,
            DeleteObject, EndPaint, HBRUSH, HDC, HFONT, HGDIOBJ, InvalidateRect, PAINTSTRUCT,
            SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{EM_SETLIMITTEXT, EM_SETSEL},
            Input::KeyboardAndMouse::{
                EnableWindow, GetKeyState, SetFocus, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_TAB,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, ES_AUTOHSCROLL,
                ES_LEFT, GetClientRect, GetMessageW, GetWindowRect, HMENU, IDC_ARROW, LoadCursorW,
                MSG, PostQuitMessage, RegisterClassW, SW_SHOW, SendMessageW, SetForegroundWindow,
                ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE,
                WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
                WM_PAINT, WM_QUIT, WM_SETFONT, WM_SYSKEYDOWN, WNDCLASSW, WS_CHILD,
                WS_EX_TOOLWINDOW, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    Theme,
    dialog::{
        boxed, contains, fill, lparam_xy, make_font, primary_colors, px, read_text, secondary, text,
    },
    menu::{self, MenuEntry},
    theme::colorref,
};

const CLASS_NAME: PCWSTR = w!("TecnoNavDialogoImprimir");
/// Medidas en DIP.
const WIDTH: f32 = 460.0;
const PAD: f32 = 20.0;
const TITLE_HEIGHT: f32 = 30.0;
const ROW_HEIGHT: f32 = 34.0;
const CONTROL_HEIGHT: f32 = 28.0;
/// Columna de las etiquetas.
const LABEL_WIDTH: f32 = 150.0;
const FIELD_INSET: f32 = 8.0;
const EDIT_HEIGHT: f32 = 20.0;
const MESSAGE_HEIGHT: f32 = 24.0;
const BUTTON_WIDTH: f32 = 104.0;
const BUTTON_HEIGHT: f32 = 34.0;
const BUTTON_GAP: f32 = 8.0;
const TEXT_SIZE: f32 = 14.0;
const TITLE_SIZE: f32 = 17.0;
const MAX_FIELD_CHARS: usize = 64;
/// Rojo sobrio para el texto de error (sin degradados ni íconos).
const ERROR_LIGHT: u32 = crate::theme::DANGER;
const ERROR_DARK: u32 = crate::theme::DANGER_DARK;

/// A dónde va la impresión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintDestination {
    /// Una impresora instalada, por su nombre.
    Printer(String),
    /// Un archivo PDF.
    Pdf,
}

/// Márgenes que se pueden elegir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginChoice {
    Default,
    None,
    Minimum,
}

/// Lo que se le pide a la pantalla: las impresoras que hay y cuál es la predeterminada.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrintForm {
    pub printers: Vec<String>,
    pub default_printer: Option<String>,
}

/// Lo que la persona eligió. Los números van como los escribió: quien integra los valida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintChoices {
    pub destination: PrintDestination,
    pub copies: String,
    pub landscape: bool,
    /// `None` = todas las páginas; `Some` = el rango escrito (`1-3, 5`).
    pub pages: Option<String>,
    pub grayscale: bool,
    pub margins: MarginChoice,
    pub header_footer: bool,
    pub backgrounds: bool,
    /// Escala en porcentaje (`100`).
    pub scale_percent: String,
}

/// Revisa las elecciones antes de cerrar: el error, en español, se muestra en la pantalla.
pub(crate) type Validate = Box<dyn Fn(&PrintChoices) -> Result<(), String>>;

/// Cómo se cerró la pantalla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintAnswer {
    /// Imprimir (o guardar el PDF) con estas elecciones, ya revisadas por quien validó.
    Print(PrintChoices),
    /// "Usar el diálogo del sistema…".
    SystemDialog,
    Cancelled,
}

// ---- Modelo (lógica pura) -----------------------------------------------------------------------

/// Cada fila de la pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Destination,
    Copies,
    Orientation,
    Pages,
    Range,
    Color,
    Margins,
    HeaderFooter,
    Backgrounds,
    Scale,
}

const ROWS: [Row; 10] = [
    Row::Destination,
    Row::Copies,
    Row::Orientation,
    Row::Pages,
    Row::Range,
    Row::Color,
    Row::Margins,
    Row::HeaderFooter,
    Row::Backgrounds,
    Row::Scale,
];

impl Row {
    fn label(self) -> &'static str {
        match self {
            Row::Destination => "Destino",
            Row::Copies => "Copias",
            Row::Orientation => "Orientación",
            Row::Pages => "Páginas",
            Row::Range => "Rango (ej. 1-3, 5)",
            Row::Color => "Color",
            Row::Margins => "Márgenes",
            Row::HeaderFooter => "Encabezados y pies",
            Row::Backgrounds => "Gráficos de fondo",
            Row::Scale => "Escala (%)",
        }
    }

    /// Es un campo de texto (si no, una lista).
    fn is_edit(self) -> bool {
        matches!(self, Row::Copies | Row::Range | Row::Scale)
    }
}

/// Elecciones de las listas. Los textos de los campos viven en sus controles.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Model {
    printers: Vec<String>,
    /// Índice en `printers`; `printers.len()` es "Guardar como PDF".
    destination: usize,
    landscape: bool,
    range: bool,
    grayscale: bool,
    margins: MarginChoice,
    header_footer: bool,
    backgrounds: bool,
}

const MARGIN_OPTIONS: [(&str, MarginChoice); 3] = [
    ("Predeterminados", MarginChoice::Default),
    ("Ninguno", MarginChoice::None),
    ("Mínimos", MarginChoice::Minimum),
];

impl Model {
    fn new(form: &PrintForm) -> Self {
        let destination = form
            .default_printer
            .as_ref()
            .and_then(|d| form.printers.iter().position(|p| p == d))
            // Sin predeterminada conocida, la primera; sin impresoras, el PDF.
            .unwrap_or(0);
        Self {
            printers: form.printers.clone(),
            destination,
            landscape: false,
            range: false,
            grayscale: false,
            margins: MarginChoice::Default,
            header_footer: false,
            backgrounds: false,
        }
    }

    fn is_pdf(&self) -> bool {
        self.destination >= self.printers.len()
    }

    /// Opciones de una fila de lista, en el orden en que se muestran.
    fn options(&self, row: Row) -> Vec<String> {
        let yes_no = || vec!["No".to_owned(), "Sí".to_owned()];
        match row {
            Row::Destination => self
                .printers
                .iter()
                .cloned()
                .chain(std::iter::once("Guardar como PDF".to_owned()))
                .collect(),
            Row::Orientation => vec!["Vertical".to_owned(), "Horizontal".to_owned()],
            Row::Pages => vec!["Todas".to_owned(), "Un rango".to_owned()],
            Row::Color => vec!["Color".to_owned(), "Blanco y negro".to_owned()],
            Row::Margins => MARGIN_OPTIONS
                .iter()
                .map(|(n, _)| (*n).to_owned())
                .collect(),
            Row::HeaderFooter | Row::Backgrounds => yes_no(),
            Row::Copies | Row::Range | Row::Scale => Vec::new(),
        }
    }

    fn selected(&self, row: Row) -> usize {
        match row {
            Row::Destination => self.destination,
            Row::Orientation => usize::from(self.landscape),
            Row::Pages => usize::from(self.range),
            Row::Color => usize::from(self.grayscale),
            Row::Margins => MARGIN_OPTIONS
                .iter()
                .position(|(_, m)| *m == self.margins)
                .unwrap_or(0),
            Row::HeaderFooter => usize::from(self.header_footer),
            Row::Backgrounds => usize::from(self.backgrounds),
            Row::Copies | Row::Range | Row::Scale => 0,
        }
    }

    fn select(&mut self, row: Row, index: usize) {
        match row {
            Row::Destination => self.destination = index.min(self.printers.len()),
            Row::Orientation => self.landscape = index == 1,
            Row::Pages => self.range = index == 1,
            Row::Color => self.grayscale = index == 1,
            Row::Margins => {
                self.margins = MARGIN_OPTIONS
                    .get(index)
                    .map_or(MarginChoice::Default, |(_, m)| *m);
            }
            Row::HeaderFooter => self.header_footer = index == 1,
            Row::Backgrounds => self.backgrounds = index == 1,
            Row::Copies | Row::Range | Row::Scale => {}
        }
    }

    /// El campo del rango solo se usa con "Un rango".
    fn range_enabled(&self) -> bool {
        self.range
    }

    /// Texto del botón principal.
    fn confirm_label(&self) -> &'static str {
        if self.is_pdf() { "Guardar" } else { "Imprimir" }
    }

    fn choices(&self, copies: &str, range: &str, scale: &str) -> PrintChoices {
        PrintChoices {
            destination: if self.is_pdf() {
                PrintDestination::Pdf
            } else {
                PrintDestination::Printer(self.printers[self.destination].clone())
            },
            copies: copies.trim().to_owned(),
            landscape: self.landscape,
            pages: self.range.then(|| range.trim().to_owned()),
            grayscale: self.grayscale,
            margins: self.margins,
            header_footer: self.header_footer,
            backgrounds: self.backgrounds,
            scale_percent: scale.trim().to_owned(),
        }
    }
}

// ---- Medidas ------------------------------------------------------------------------------------

/// Parte de arriba de la fila `i`, en DIP.
fn row_top(i: usize) -> f32 {
    PAD + TITLE_HEIGHT + 6.0 + i as f32 * ROW_HEIGHT
}

/// Caja del control de la fila `i`, en DIP: `(x, y, ancho, alto)`.
fn control_box(i: usize) -> (f32, f32, f32, f32) {
    (
        PAD + LABEL_WIDTH,
        row_top(i) + (ROW_HEIGHT - CONTROL_HEIGHT) / 2.0,
        WIDTH - 2.0 * PAD - LABEL_WIDTH,
        CONTROL_HEIGHT,
    )
}

/// Parte de arriba de la línea del mensaje de error.
fn message_top() -> f32 {
    row_top(ROWS.len()) + 2.0
}

/// Alto total de la pantalla, en DIP.
fn dialog_height() -> f32 {
    message_top() + MESSAGE_HEIGHT + 8.0 + BUTTON_HEIGHT + PAD
}

// ---- Estado de la ventana -----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hot {
    None,
    Confirm,
    Cancel,
    System,
    Row(usize),
}

struct DialogState {
    hwnd: HWND,
    model: Model,
    /// Un control de texto por cada fila que lo es (`None` en las listas).
    edits: Vec<Option<HWND>>,
    validate: Validate,
    error: Option<String>,
    theme: Theme,
    scale: f32,
    dpi: u32,
    font: HFONT,
    title_font: HFONT,
    field_brush: HBRUSH,
    confirm: RECT,
    cancel: RECT,
    system: RECT,
    hot: Hot,
    result: Option<PrintAnswer>,
}

thread_local! {
    static DIALOG: RefCell<Option<DialogState>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut DialogState) -> R) -> Option<R> {
    DIALOG.with(|d| {
        let mut slot = d.try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    })
}

fn is_done() -> bool {
    DIALOG.with(|d| {
        d.try_borrow()
            .is_ok_and(|d| d.as_ref().is_none_or(|s| s.result.is_some()))
    })
}

/// Controles de texto que hoy se pueden usar (el rango solo con "Un rango").
fn live_edits(state: &DialogState) -> Vec<HWND> {
    ROWS.iter()
        .zip(&state.edits)
        .filter(|(row, _)| **row != Row::Range || state.model.range_enabled())
        .filter_map(|(_, e)| *e)
        .collect()
}

fn edit_text(state: &DialogState, row: Row) -> String {
    ROWS.iter()
        .position(|r| *r == row)
        .and_then(|i| state.edits[i])
        .map(read_text)
        .unwrap_or_default()
}

fn current_choices(state: &DialogState) -> PrintChoices {
    state.model.choices(
        &edit_text(state, Row::Copies),
        &edit_text(state, Row::Range),
        &edit_text(state, Row::Scale),
    )
}

/// Imprimir: se revisan las elecciones; si no valen, el motivo queda en la pantalla.
fn try_confirm(state: &mut DialogState) {
    let choices = current_choices(state);
    match (state.validate)(&choices) {
        Ok(()) => state.result = Some(PrintAnswer::Print(choices)),
        Err(message) => {
            state.error = Some(message);
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(state.hwnd), None, false) };
        }
    }
}

fn cancel(state: &mut DialogState) {
    state.result = Some(PrintAnswer::Cancelled);
}

/// Pone el campo del rango al día con la elección de páginas.
fn sync_range_edit(state: &DialogState) {
    if let Some(Some(edit)) = ROWS
        .iter()
        .position(|r| *r == Row::Range)
        .map(|i| state.edits[i])
    {
        // SAFETY: control propio.
        let _ = unsafe { EnableWindow(edit, state.model.range_enabled()) };
        // SAFETY: control propio; se repinta con el color que toca.
        let _ = unsafe { InvalidateRect(Some(edit), None, true) };
    }
}

/// Muestra la pantalla sobre `owner` y espera. `validate` revisa las elecciones antes de cerrar.
pub(crate) fn run(
    owner: HWND,
    form: &PrintForm,
    validate: Validate,
    dpi: u32,
    theme: Theme,
) -> PrintAnswer {
    let busy = DIALOG.with(|d| d.try_borrow().map_or(true, |d| d.is_some()));
    if busy {
        return PrintAnswer::Cancelled;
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
            log::warn!("no se pudo registrar la clase de la pantalla de impresión: {err}");
            return PrintAnswer::Cancelled;
        }
    }

    let height = dialog_height();
    let (w_px, h_px) = (px(WIDTH, scale), px(height, scale));
    let mut owner_rect = RECT::default();
    // SAFETY: ventana del llamador; `owner_rect` es un destino válido.
    let _ = unsafe { GetWindowRect(owner, &mut owner_rect) };
    let x = owner_rect.left + ((owner_rect.right - owner_rect.left) - w_px) / 2;
    let free = (owner_rect.bottom - owner_rect.top) - h_px;
    let y = owner_rect.top
        + (free / 2)
            .max(px(8.0, scale))
            .min(px(60.0, scale).max(free.max(0)));
    // SAFETY: clase registrada arriba; la ventana es propiedad de `owner`.
    let created = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME,
            &HSTRING::from("Imprimir"),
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
        return PrintAnswer::Cancelled;
    };

    let font = make_font(TEXT_SIZE, 400, scale);
    let title_font = make_font(TITLE_SIZE, 600, scale);
    let pal = theme.palette();
    // SAFETY: color por valor; se borra al cerrar.
    let field_brush = unsafe { CreateSolidBrush(COLORREF(colorref(pal.field))) };
    let model = Model::new(form);
    let initial = ["", "1", "", "", "", "", "", "", "", "100"];
    let mut edits: Vec<Option<HWND>> = Vec::new();
    for (i, row) in ROWS.iter().enumerate() {
        if !row.is_edit() {
            edits.push(None);
            continue;
        }
        let (bx, by, bw, bh) = control_box(i);
        let edit_h = px(EDIT_HEIGHT, scale);
        // SAFETY: control del sistema, hijo de la pantalla.
        let edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                &HSTRING::from(initial[i]),
                WINDOW_STYLE(
                    WS_CHILD.0
                        | WS_VISIBLE.0
                        | WS_TABSTOP.0
                        | ES_AUTOHSCROLL as u32
                        | ES_LEFT as u32,
                ),
                px(bx + FIELD_INSET, scale),
                px(by, scale) + (px(bh, scale) - edit_h) / 2,
                px(bw - 2.0 * FIELD_INSET, scale),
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
            return PrintAnswer::Cancelled;
        };
        // SAFETY: control propio; la fuente vive hasta cerrar la pantalla.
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
        edits.push(Some(edit));
    }

    let buttons_top = px(height - PAD - BUTTON_HEIGHT, scale);
    let confirm = RECT {
        left: w_px - px(PAD + BUTTON_WIDTH, scale),
        top: buttons_top,
        right: w_px - px(PAD, scale),
        bottom: buttons_top + px(BUTTON_HEIGHT, scale),
    };
    let cancel_rect = RECT {
        left: confirm.left - px(BUTTON_GAP + BUTTON_WIDTH, scale),
        right: confirm.left - px(BUTTON_GAP, scale),
        ..confirm
    };
    // El enlace del diálogo del sistema ocupa el resto de la fila de botones, a la izquierda.
    let system = RECT {
        left: px(PAD, scale),
        right: cancel_rect.left - px(BUTTON_GAP, scale),
        ..confirm
    };
    let first_live = edits.get(1).copied().flatten();
    DIALOG.with(|d| {
        *d.borrow_mut() = Some(DialogState {
            hwnd,
            model,
            edits: edits.clone(),
            validate,
            error: None,
            theme,
            scale,
            dpi,
            font,
            title_font,
            field_brush,
            confirm,
            cancel: cancel_rect,
            system,
            hot: Hot::None,
            result: None,
        });
    });
    with_state(|s| sync_range_edit(s));

    // SAFETY: ventanas propias del mismo hilo. La principal se vuelve a habilitar antes de
    // destruir la pantalla, para que Windows le devuelva la activación.
    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        if let Some(first) = first_live {
            let _ = SetFocus(Some(first));
            SendMessageW(first, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        } else {
            let _ = SetFocus(Some(hwnd));
        }
    }
    run_loop();

    let state = DIALOG.with(|d| d.borrow_mut().take());
    // SAFETY: ventanas y objetos propios; se sueltan una sola vez.
    unsafe {
        let _ = EnableWindow(owner, true);
        let _ = DestroyWindow(hwnd);
        let _ = SetForegroundWindow(owner);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(title_font.0));
        let _ = DeleteObject(HGDIOBJ(field_brush.0));
    }
    state
        .and_then(|s| s.result)
        .unwrap_or(PrintAnswer::Cancelled)
}

fn run_loop() {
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
                with_state(try_confirm);
                continue;
            }
            if vk == VK_ESCAPE.0 {
                with_state(cancel);
                continue;
            }
            if vk == VK_TAB.0 {
                let edits = with_state(|s| live_edits(s)).unwrap_or_default();
                if edits.len() > 1 {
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

/// Rectángulo en píxeles de la caja del control de la fila `i`.
fn control_rect_px(i: usize, scale: f32) -> RECT {
    let (x, y, w, h) = control_box(i);
    RECT {
        left: px(x, scale),
        top: px(y, scale),
        right: px(x + w, scale),
        bottom: px(y + h, scale),
    }
}

fn hot_at(state: &DialogState, x: i32, y: i32) -> Hot {
    if contains(&state.confirm, x, y) {
        return Hot::Confirm;
    }
    if contains(&state.cancel, x, y) {
        return Hot::Cancel;
    }
    if contains(&state.system, x, y) {
        return Hot::System;
    }
    for (i, row) in ROWS.iter().enumerate() {
        if !row.is_edit() && contains(&control_rect_px(i, state.scale), x, y) {
            return Hot::Row(i);
        }
    }
    Hot::None
}

/// Abre la lista de la fila `i` bajo su caja y guarda lo elegido.
fn pick_row(i: usize) {
    let Some((hwnd, anchor_px, entries, dpi, theme)) = with_state(|s| {
        let row = ROWS[i];
        let selected = s.model.selected(row);
        let entries: Vec<MenuEntry> = s
            .model
            .options(row)
            .into_iter()
            .enumerate()
            .map(|(n, label)| MenuEntry::item(label, n + 1).with_checked(n == selected))
            .collect();
        (s.hwnd, control_rect_px(i, s.scale), entries, s.dpi, s.theme)
    }) else {
        return;
    };
    let mut origin = POINT {
        x: anchor_px.left,
        y: anchor_px.top,
    };
    let mut corner = POINT {
        x: anchor_px.right,
        y: anchor_px.bottom,
    };
    // SAFETY: ventana propia; los puntos viven durante las llamadas.
    unsafe {
        let _ = ClientToScreen(hwnd, &mut origin);
        let _ = ClientToScreen(hwnd, &mut corner);
    }
    let anchor = RECT {
        left: origin.x,
        top: origin.y,
        right: corner.x,
        bottom: corner.y,
    };
    if let Some(pick) = menu::track_pick(hwnd, entries, anchor, menu::Align::Left, dpi, theme) {
        with_state(|s| {
            let row = ROWS[i];
            if pick.command >= 1 && pick.command <= s.model.options(row).len() {
                s.model.select(row, pick.command - 1);
                s.error = None;
                sync_range_edit(s);
            }
        });
    }
    // SAFETY: ventana propia.
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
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
    let title = RECT {
        left: px(PAD, s),
        top: px(PAD - 6.0, s),
        right: client.right - px(PAD, s),
        bottom: px(PAD - 6.0 + TITLE_HEIGHT, s),
    };
    text(hdc, "Imprimir", &title, pal.text, DT_LEFT.0);
    // SAFETY: igual que arriba.
    unsafe {
        SelectObject(hdc, HGDIOBJ(state.font.0));
    }
    for (i, row) in ROWS.iter().enumerate() {
        let muted = *row == Row::Range && !state.model.range_enabled();
        let top = row_top(i);
        let label = RECT {
            left: px(PAD, s),
            top: px(top, s),
            right: px(PAD + LABEL_WIDTH - 8.0, s),
            bottom: px(top + ROW_HEIGHT, s),
        };
        text(
            hdc,
            row.label(),
            &label,
            if muted { pal.line } else { pal.muted },
            DT_LEFT.0,
        );
        let field = control_rect_px(i, s);
        let line = if matches!(state.hot, Hot::Row(r) if r == i) {
            pal.accent
        } else {
            pal.line
        };
        boxed(hdc, &field, pal.field, line);
        if !row.is_edit() {
            let inner = RECT {
                left: field.left + px(FIELD_INSET, s),
                right: field.right - px(FIELD_INSET, s),
                ..field
            };
            let options = state.model.options(*row);
            let current = options
                .get(state.model.selected(*row))
                .map_or("", String::as_str);
            text(hdc, current, &inner, pal.text, DT_LEFT.0);
            text(hdc, "\u{25BE}", &inner, pal.muted, DT_RIGHT.0);
        }
    }
    if let Some(error) = &state.error {
        let area = RECT {
            left: px(PAD, s),
            top: px(message_top(), s),
            right: client.right - px(PAD, s),
            bottom: px(message_top() + MESSAGE_HEIGHT, s),
        };
        text(
            hdc,
            error,
            &area,
            if dark { ERROR_DARK } else { ERROR_LIGHT },
            DT_LEFT.0,
        );
    }
    // Enlace al diálogo del sistema: texto de acento; al pasar, se subraya con el color de texto.
    let link_color = if state.hot == Hot::System {
        pal.text
    } else {
        pal.accent
    };
    text(
        hdc,
        "Usar el diálogo del sistema\u{2026}",
        &state.system,
        link_color,
        DT_LEFT.0,
    );
    let (bg, fg) = primary_colors(dark, state.hot == Hot::Confirm);
    fill(hdc, &state.confirm, bg);
    text(
        hdc,
        state.model.confirm_label(),
        &state.confirm,
        fg,
        DT_CENTER.0,
    );
    secondary(
        hdc,
        &state.cancel,
        "Cancelar",
        state.hot == Hot::Cancel,
        dark,
        pal,
    );
    // SAFETY: cierra el `BeginPaint` de arriba.
    unsafe {
        let _ = EndPaint(state.hwnd, &ps);
    }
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
        // Un campo apagado (el rango sin "Un rango") avisa como control estático.
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let mut brush = None;
            DIALOG.with(|d| {
                if let Ok(slot) = d.try_borrow()
                    && let Some(state) = slot.as_ref()
                {
                    let pal = state.theme.palette();
                    let hdc = HDC(wparam.0 as *mut _);
                    let disabled = msg == WM_CTLCOLORSTATIC;
                    // SAFETY: el contexto lo entrega Windows para este mensaje.
                    unsafe {
                        SetTextColor(
                            hdc,
                            COLORREF(colorref(if disabled { pal.line } else { pal.text })),
                        );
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
        WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            match with_state(|s| hot_at(s, x, y)).unwrap_or(Hot::None) {
                Hot::Confirm => {
                    with_state(try_confirm);
                }
                Hot::Cancel => {
                    with_state(cancel);
                }
                Hot::System => {
                    with_state(|s| s.result = Some(PrintAnswer::SystemDialog));
                }
                Hot::Row(i) => pick_row(i),
                Hot::None => {}
            }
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

    fn form() -> PrintForm {
        PrintForm {
            printers: vec!["Oficina".to_owned(), "Recepción".to_owned()],
            default_printer: Some("Recepción".to_owned()),
        }
    }

    #[test]
    fn la_impresora_predeterminada_viene_elegida() {
        let m = Model::new(&form());
        assert_eq!(m.selected(Row::Destination), 1);
        assert!(!m.is_pdf());
        assert_eq!(m.confirm_label(), "Imprimir");
        // Una predeterminada que ya no existe: la primera.
        let m = Model::new(&PrintForm {
            printers: vec!["A".into()],
            default_printer: Some("B".into()),
        });
        assert_eq!(m.selected(Row::Destination), 0);
    }

    #[test]
    fn sin_impresoras_solo_queda_el_pdf() {
        let m = Model::new(&PrintForm::default());
        assert!(m.is_pdf());
        assert_eq!(m.options(Row::Destination), ["Guardar como PDF"]);
        assert_eq!(m.confirm_label(), "Guardar");
        let c = m.choices("1", "", "100");
        assert_eq!(c.destination, PrintDestination::Pdf);
    }

    #[test]
    fn el_destino_lista_las_impresoras_y_el_pdf_al_final() {
        let m = Model::new(&form());
        assert_eq!(
            m.options(Row::Destination),
            ["Oficina", "Recepción", "Guardar como PDF"]
        );
        let mut m = m;
        m.select(Row::Destination, 2);
        assert!(m.is_pdf());
        assert_eq!(m.confirm_label(), "Guardar");
        m.select(Row::Destination, 99);
        assert!(m.is_pdf(), "un índice de más cae en el PDF, no se sale");
    }

    #[test]
    fn las_elecciones_se_traducen_a_lo_que_se_ve() {
        let mut m = Model::new(&form());
        m.select(Row::Orientation, 1);
        m.select(Row::Color, 1);
        m.select(Row::Margins, 2);
        m.select(Row::HeaderFooter, 1);
        m.select(Row::Backgrounds, 1);
        m.select(Row::Pages, 1);
        let c = m.choices(" 2 ", " 1-3, 5 ", " 90 ");
        assert_eq!(c.destination, PrintDestination::Printer("Recepción".into()));
        assert_eq!(c.copies, "2");
        assert!(c.landscape && c.grayscale && c.header_footer && c.backgrounds);
        assert_eq!(c.margins, MarginChoice::Minimum);
        assert_eq!(c.pages.as_deref(), Some("1-3, 5"));
        assert_eq!(c.scale_percent, "90");
    }

    #[test]
    fn por_omision_se_imprime_todo_vertical_a_color_con_margenes_normales() {
        let m = Model::new(&form());
        let c = m.choices("1", "", "100");
        assert!(!c.landscape && !c.grayscale && !c.header_footer && !c.backgrounds);
        assert_eq!(c.pages, None);
        assert_eq!(c.margins, MarginChoice::Default);
        assert_eq!(c.scale_percent, "100");
    }

    #[test]
    fn el_rango_solo_cuenta_con_un_rango_elegido() {
        let mut m = Model::new(&form());
        assert!(!m.range_enabled());
        // Con "Todas" el texto del rango se ignora aunque haya algo escrito.
        assert_eq!(m.choices("1", "5-9", "100").pages, None);
        m.select(Row::Pages, 1);
        assert!(m.range_enabled());
        assert_eq!(m.choices("1", "5-9", "100").pages.as_deref(), Some("5-9"));
    }

    #[test]
    fn cada_lista_tiene_la_opcion_elegida_dentro_de_sus_opciones() {
        let mut m = Model::new(&form());
        for row in ROWS {
            if row.is_edit() {
                assert!(m.options(row).is_empty());
                continue;
            }
            for i in 0..m.options(row).len() {
                m.select(row, i);
                assert_eq!(m.selected(row), i, "{row:?}");
            }
        }
    }

    #[test]
    fn la_pantalla_cabe_en_un_portatil_con_la_escala_al_150() {
        // 768 px de alto menos la barra de tareas, a 150 %.
        assert!(dialog_height() * 1.5 < 728.0, "{}", dialog_height());
        // Las filas no se salen de la pantalla ni pisan el mensaje.
        let last = control_box(ROWS.len() - 1);
        assert!(last.1 + last.3 <= message_top());
        assert!(message_top() + MESSAGE_HEIGHT < dialog_height());
        for i in 0..ROWS.len() {
            let (x, _, w, _) = control_box(i);
            assert!(x + w <= WIDTH - PAD + 0.001);
        }
    }
}

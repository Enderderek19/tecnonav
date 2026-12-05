//! Burbuja de estado (Etapa 10): el destino del enlace bajo el puntero, abajo a la izquierda del
//! área de la página, con el estilo de la marca en vez de la barra de estado de Edge.
//!
//! `WS_POPUP` dueña de la ventana principal, sin tomar la activación y transparente al ratón
//! (`HTTRANSPARENT`): nunca estorba un clic. Aparece y desaparece con los eventos del motor
//! (texto con contenido, texto vacío): sin temporizadores. Creada la primera vez que hace falta;
//! oculta no pinta ni recibe nada. La misma ventana, en otro ejemplar, es el aviso al pasar el
//! ratón sobre un control de la barra ([`Kind::Tip`]).
//!
//! El texto lo escribe la página (la dirección de un enlace es suya): se muestra solo como texto
//! plano, sin caracteres de control ni de dirección de escritura (que permitirían disfrazar la
//! dirección) y recortado.

use std::cell::RefCell;

use windows::{
    Win32::{
        Foundation::{
            COLORREF, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SIZE,
            WPARAM,
        },
        Graphics::{
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
            Gdi::{
                BeginPaint, CreateRoundRectRgn, CreateSolidBrush, DT_LEFT, DeleteObject, EndPaint,
                FW_NORMAL, FrameRgn, GetDC, GetTextExtentPoint32W, HFONT, HGDIOBJ, PAINTSTRUCT,
                ReleaseDC, SelectObject, SetBkMode, SetWindowRgn, TRANSPARENT,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, IDC_ARROW, IsIconic,
            IsWindow, IsWindowVisible, LoadCursorW, RegisterClassW, SW_HIDE, ShowWindow,
            WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{PCWSTR, w},
};

use crate::{Theme, gdi, theme::colorref};

const CLASS: PCWSTR = w!("TecnoNavEstado");

/// Medidas en DIP.
const HEIGHT: f32 = 26.0;
const PAD_X: f32 = 10.0;
const RADIUS: f32 = 6.0;
const TEXT_SIZE: f32 = 12.0;
/// Ancho mínimo y máximo de la burbuja, en DIP. El máximo también se acota a la mitad del área.
const MIN_WIDTH: f32 = 60.0;
const MAX_WIDTH: f32 = 640.0;
/// Máximo de caracteres que se muestran de un texto de estado.
pub(crate) const MAX_CHARS: usize = 400;

/// `HTTRANSPARENT`: el clic sigue a la ventana de debajo.
const HTTRANSPARENT: isize = -1;
/// `MA_NOACTIVATE`.
const MA_NOACTIVATE: isize = 3;

/// El texto de estado listo para mostrar: sin caracteres de control ni de dirección de
/// escritura, sin espacios en los bordes y recortado a [`MAX_CHARS`] con «…». Vacío si no queda
/// nada que mostrar. Lógica pura.
pub(crate) fn status_label(text: &str) -> String {
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control() && !is_bidi_control(*c))
        .collect();
    let clean = clean.trim();
    match clean.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}…", &clean[..end]),
        None => clean.to_owned(),
    }
}

/// Marcas de dirección de escritura (U+200E, U+200F, U+202A a U+202E, U+2066 a U+2069): con
/// ellas una dirección se puede mostrar al revés y disfrazar su dominio.
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Ancho de la burbuja en píxeles para un texto de `text_px` píxeles de ancho dentro de un área
/// de `content_px`. Lógica pura.
pub(crate) fn bubble_width(text_px: i32, content_px: i32, scale: f32) -> i32 {
    let pad = gdi::px(2.0 * PAD_X, scale);
    let min = gdi::px(MIN_WIDTH, scale);
    let cap = gdi::px(MAX_WIDTH, scale).min((content_px / 2).max(min));
    (text_px + pad).clamp(min, cap)
}

/// Los dos ejemplares de la burbuja.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Abajo a la izquierda de la página: destino del enlace o nota pasajera.
    Status,
    /// Junto a un control de la barra.
    Tip,
}

struct Bubble {
    hwnd: HWND,
    owner: HWND,
    theme: Theme,
    scale: f32,
    font: HFONT,
    text: String,
}

thread_local! {
    static BUBBLES: [RefCell<Option<Bubble>>; 2] =
        const { [RefCell::new(None), RefCell::new(None)] };
}

fn with_bubble<R>(kind: Kind, f: impl FnOnce(&mut Bubble) -> R) -> Option<R> {
    BUBBLES.with(|all| {
        let mut slot = all[kind as usize].try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    })
}

/// Esconde la burbuja de `owner` (si estaba a la vista). La de otra ventana no se toca.
pub(crate) fn hide(kind: Kind, owner: HWND) {
    with_bubble(kind, |b| {
        if b.owner == owner {
            // SAFETY: ventana propia.
            let _ = unsafe { ShowWindow(b.hwnd, SW_HIDE) };
        }
    });
}

/// La burbuja `kind` sobre la ventana `owner`. Cada ventana principal quiere la suya: si la que
/// hay es de otra (o murió con ella), se cambia.
fn ensure(kind: Kind, owner: HWND, theme: Theme, dpi: u32) -> bool {
    let ready = with_bubble(kind, |b| {
        // SAFETY: consulta sobre un identificador de ventana, vivo o no.
        b.owner == owner && unsafe { IsWindow(Some(b.hwnd)) }.as_bool()
    });
    if ready == Some(true) {
        return true;
    }
    let old = BUBBLES.with(|all| all[kind as usize].try_borrow_mut().ok()?.take());
    if let Some(old) = old {
        gdi::delete_font(old.font);
        // SAFETY: ventana propia; si ya murió, la llamada falla sin efecto.
        let _ = unsafe { DestroyWindow(old.hwnd) };
    }
    let Some(bubble) = create(owner, theme, dpi) else {
        return false;
    };
    BUBBLES.with(|all| match all[kind as usize].try_borrow_mut() {
        Ok(mut slot) => {
            *slot = Some(bubble);
            true
        }
        Err(_) => false,
    })
}

fn create(owner: HWND, theme: Theme, dpi: u32) -> Option<Bubble> {
    let scale = dpi as f32 / 96.0;
    // SAFETY: con `None` devuelve el módulo del ejecutable actual.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    let class = WNDCLASSW {
        lpfnWndProc: Some(bubble_proc),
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
        return None;
    }
    // SAFETY: clase registrada arriba; la ventana es dueña de `owner`. Sin `WS_VISIBLE`.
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
    let font = gdi::make_font(&gdi::text_family(), TEXT_SIZE, FW_NORMAL.0 as i32, scale);
    Some(Bubble {
        hwnd,
        owner,
        theme,
        scale,
        font,
        text: String::new(),
    })
}

/// Muestra `text` abajo a la izquierda de `content` (área de la página, píxeles de pantalla). Un
/// texto sin nada que mostrar, o una ventana principal minimizada u oculta, la esconde.
pub(crate) fn show(owner: HWND, content: RECT, theme: Theme, dpi: u32, text: &str) {
    present(
        Kind::Status,
        owner,
        theme,
        dpi,
        text,
        |_, height| (content.left, (content.bottom - height).max(content.top)),
        content.right - content.left,
    );
}

/// Muestra `text` en la burbuja `kind`. `place` da la esquina según el ancho y el alto, en
/// píxeles; `room` es el ancho del lugar donde se pone (la burbuja ocupa a lo sumo la mitad).
pub(crate) fn present(
    kind: Kind,
    owner: HWND,
    theme: Theme,
    dpi: u32,
    text: &str,
    place: impl FnOnce(i32, i32) -> (i32, i32),
    room: i32,
) {
    let label = status_label(text);
    // SAFETY: consultas sin punteros sobre una ventana propia.
    let owner_visible =
        unsafe { IsWindowVisible(owner) }.as_bool() && !unsafe { IsIconic(owner) }.as_bool();
    if label.is_empty() || !owner_visible {
        hide(kind, owner);
        return;
    }
    if !ensure(kind, owner, theme, dpi) {
        return;
    }
    with_bubble(kind, |b| {
        let scale = dpi as f32 / 96.0;
        if (scale - b.scale).abs() > f32::EPSILON {
            // La escala cambió: fuente nueva para la medida y el dibujo.
            gdi::delete_font(b.font);
            b.font = gdi::make_font(&gdi::text_family(), TEXT_SIZE, FW_NORMAL.0 as i32, scale);
            b.scale = scale;
        }
        b.theme = theme;
        b.text = label;
        let wide: Vec<u16> = b.text.encode_utf16().collect();
        let mut extent = SIZE::default();
        // SAFETY: contexto temporal de la propia ventana, liberado enseguida; la fuente es
        // propia y se deselecciona al terminar.
        unsafe {
            let hdc = GetDC(Some(b.hwnd));
            let old = SelectObject(hdc, HGDIOBJ(b.font.0));
            let _ = GetTextExtentPoint32W(hdc, &wide, &mut extent);
            SelectObject(hdc, old);
            ReleaseDC(Some(b.hwnd), hdc);
        }
        let width = bubble_width(extent.cx, room, scale);
        let height = gdi::px(HEIGHT, scale);
        let (x, y) = place(width, height);
        crate::floating::show(b.hwnd, x, y, width, height);
        // SAFETY: ventana propia; la región pasa a ser del sistema.
        unsafe {
            let r = gdi::px(RADIUS * 2.0, scale);
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, r, r);
            let _ = SetWindowRgn(b.hwnd, Some(region), true);
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(b.hwnd), None, false);
        }
    });
}

fn paint(bubble: &Bubble) {
    let pal = bubble.theme.palette();
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: dentro de `WM_PAINT` de la ventana propia.
    let hdc = unsafe { BeginPaint(bubble.hwnd, &mut ps) };
    let mut client = RECT::default();
    // SAFETY: ventana propia.
    let _ = unsafe { GetClientRect(bubble.hwnd, &mut client) };
    gdi::fill(hdc, &client, pal.surface);
    // Borde de 1 px siguiendo la forma redondeada.
    // SAFETY: región y pincel temporales; se borran enseguida.
    unsafe {
        let r = gdi::px(RADIUS * 2.0, bubble.scale);
        let region = CreateRoundRectRgn(0, 0, client.right + 1, client.bottom + 1, r, r);
        let brush = CreateSolidBrush(COLORREF(colorref(pal.divider)));
        let _ = FrameRgn(hdc, region, brush, 1, 1);
        let _ = DeleteObject(HGDIOBJ(brush.0));
        let _ = DeleteObject(HGDIOBJ(region.0));
        SetBkMode(hdc, TRANSPARENT);
        SelectObject(hdc, HGDIOBJ(bubble.font.0));
    }
    let area = RECT {
        left: gdi::px(PAD_X, bubble.scale),
        right: client.right - gdi::px(PAD_X, bubble.scale),
        ..client
    };
    gdi::text(hdc, &bubble.text, &area, pal.text, DT_LEFT.0);
    // SAFETY: cierra el `BeginPaint` de arriba.
    unsafe {
        let _ = EndPaint(bubble.hwnd, &ps);
    }
}

extern "system" fn bubble_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let painted = BUBBLES.with(|all| {
                all.iter().any(|b| {
                    b.try_borrow().is_ok_and(|slot| {
                        slot.as_ref().is_some_and(|bubble| {
                            let own = bubble.hwnd == hwnd;
                            if own {
                                paint(bubble);
                            }
                            own
                        })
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
        // Nunca recibe el ratón: los clics y el movimiento siguen a la página de debajo.
        WM_NCHITTEST => LRESULT(HTTRANSPARENT),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE),
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_texto_de_estado_va_limpio() {
        assert_eq!(
            status_label("https://ejemplo.com/a"),
            "https://ejemplo.com/a"
        );
        assert_eq!(
            status_label("  https://ejemplo.com  "),
            "https://ejemplo.com"
        );
        assert_eq!(status_label(""), "");
        assert_eq!(status_label("   "), "");
        // Sin caracteres de control.
        assert_eq!(status_label("a\nb\tc\u{7}d"), "abcd");
    }

    #[test]
    fn sin_marcas_de_direccion_de_escritura() {
        // Una marca que invierte el orden no puede disfrazar el dominio.
        assert_eq!(
            status_label("https://bien.com/\u{202E}moc.malo"),
            "https://bien.com/moc.malo"
        );
        assert_eq!(status_label("\u{2066}a\u{2069}"), "a");
    }

    #[test]
    fn el_texto_largo_se_recorta() {
        let largo = "a".repeat(MAX_CHARS + 50);
        let shown = status_label(&largo);
        assert_eq!(shown.chars().count(), MAX_CHARS + 1);
        assert!(shown.ends_with('…'));
        // Recorta por caracteres, no por bytes.
        let eñes = "ñ".repeat(MAX_CHARS + 5);
        assert_eq!(status_label(&eñes).chars().count(), MAX_CHARS + 1);
        // Justo en el tope no se toca.
        let justo = "b".repeat(MAX_CHARS);
        assert_eq!(status_label(&justo), justo);
    }

    #[test]
    fn el_ancho_se_acota() {
        // Texto corto: el mínimo.
        assert_eq!(bubble_width(5, 1000, 1.0), 60);
        // Texto medio: texto más márgenes.
        assert_eq!(bubble_width(200, 1000, 1.0), 220);
        // Texto enorme: la mitad del área, sin pasar del máximo.
        assert_eq!(bubble_width(5000, 1000, 1.0), 500);
        assert_eq!(bubble_width(5000, 4000, 1.0), 640);
        // Un área muy angosta no baja del mínimo.
        assert_eq!(bubble_width(5000, 40, 1.0), 60);
        // Con escala 2 todo se duplica.
        assert_eq!(bubble_width(200, 4000, 2.0), 240);
    }
}

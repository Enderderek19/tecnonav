//! Ayudas de dibujo GDI para las ventanas emergentes pequeñas de la interfaz propia (barra de
//! búsqueda, burbuja de estado). Colores planos de la paleta del tema, sin degradados.
//!
//! Las fuentes de marca (IBM Plex Sans y Plex Mono) se usan solo si están instaladas en el
//! sistema; si no, Segoe UI y Consolas, igual que el resto de la interfaz.

use windows::{
    Win32::{
        Foundation::{COLORREF, LPARAM, RECT},
        Graphics::{
            DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory},
            Gdi::{
                CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush,
                DEFAULT_CHARSET, DEFAULT_PITCH, DRAW_TEXT_FORMAT, DT_END_ELLIPSIS, DT_SINGLELINE,
                DT_VCENTER, DeleteObject, DrawTextW, FF_DONTCARE, FillRect, HDC, HFONT, HGDIOBJ,
                OUT_DEFAULT_PRECIS, SetTextColor,
            },
        },
    },
    core::HSTRING,
};

use crate::{shield_panel::pick_family, theme::colorref};

/// Familias de la marca y su respaldo.
pub(crate) const MONO: (&str, &str) = ("IBM Plex Mono", "Consolas");
/// Fuente de íconos de Windows 10 y 11 (cerrar, flechas).
pub(crate) const ICONS: &str = "Segoe MDL2 Assets";

/// De DIP a píxeles.
pub(crate) fn px(v: f32, scale: f32) -> i32 {
    (v * scale).round() as i32
}

/// Letra del texto de la interfaz: la misma en la barra, los menús y los paneles.
pub(crate) fn text_family() -> HSTRING {
    HSTRING::from("Segoe UI")
}

/// Familia instalada: la de marca o su respaldo.
pub(crate) fn family(pair: (&str, &str)) -> HSTRING {
    // SAFETY: crea la fábrica de texto compartida del proceso.
    match unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) } {
        Ok(dwrite) => pick_family(&dwrite, pair.0, pair.1),
        Err(_) => HSTRING::from(pair.1),
    }
}

/// Fuente de `size` DIP. Quien la pide la libera con [`delete_font`].
pub(crate) fn make_font(face: &HSTRING, size: f32, weight: i32, scale: f32) -> HFONT {
    // SAFETY: parámetros por valor y cadena que vive durante la llamada.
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
            face,
        )
    }
}

pub(crate) fn delete_font(font: HFONT) {
    // SAFETY: fuente propia, liberada una sola vez.
    unsafe {
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
}

/// Rectángulo relleno de `hex`.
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

/// Texto de una línea en `r`, centrado en vertical, con puntos suspensivos si no cabe. `align`
/// es un `DT_LEFT`, `DT_CENTER` o `DT_RIGHT`.
pub(crate) fn text(hdc: HDC, s: &str, r: &RECT, hex: u32, align: u32) {
    // Un texto vacío no se dibuja: el búfer vacío llega a `DrawTextW` como puntero colgante con
    // largo 0 y, con `DT_END_ELLIPSIS`, Windows lo lee igual (violación de acceso en user32 al
    // pintar el contador vacío de la barra de búsqueda, 2026-11-28).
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
            DRAW_TEXT_FORMAT(align) | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

/// Coordenadas de un `lparam` de ratón.
pub(crate) fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dip_a_pixeles_redondea() {
        assert_eq!(px(10.0, 1.0), 10);
        assert_eq!(px(10.0, 1.5), 15);
        assert_eq!(px(7.0, 1.25), 9);
    }

    #[test]
    fn coordenadas_con_signo() {
        // x = -2, y = 5 empaquetados como lo hace Windows.
        let lparam = LPARAM((5isize << 16) | 0xFFFE);
        assert_eq!(lparam_xy(lparam), (-2, 5));
    }
}

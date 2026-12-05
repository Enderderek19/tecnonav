//! Lista de sugerencias bajo el campo de dirección, como la de los navegadores comunes: arriba
//! lo escrito (buscarlo o ir a esa dirección) y debajo marcadores e historial. Cada fila lleva
//! su ícono (lupa, globo, estrella o reloj), el título y la dirección en una línea, con lo
//! escrito en negrita.
//!
//! Es una ventana emergente real (`WS_POPUP`, dueña la ventana principal) para quedar por
//! encima de la vista web, que es una ventana hija. No toma la activación ni el foco: el foco
//! sigue en el campo de dirección mientras se escribe, se elige con flechas o se hace clic.
//!
//! La ventana y su dibujo se crean la primera vez que hay algo que mostrar; oculta no pinta
//! ni recibe nada.

use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};

use windows::{
    Win32::{
        Foundation::{ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, RECT},
        Graphics::{
            Direct2D::{
                Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_COLOR_F},
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
                D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
                D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_RENDER_TARGET_PROPERTIES,
                D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT, D2D1CreateFactory,
                ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE,
                DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
                IDWriteTextFormat,
            },
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
            Imaging::IWICImagingFactory,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CS_DROPSHADOW, CreateWindowExW, GetClientRect, IDC_ARROW, LoadCursorW, RegisterClassW,
            WNDCLASSW, WNDPROC, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{Error, PCWSTR, Result, w},
};

use crate::{
    Suggestion, SuggestionKind, Theme,
    icons::{Icon, IconSet},
    paint::{create_wic_factory, load_tab_icon},
};

const CLASS: PCWSTR = w!("TecnoNavSugerencias");

/// Filas visibles como máximo: lo escrito y seis de marcadores e historial.
pub(crate) const MAX_ROWS: usize = 7;
/// Alto de una fila de una línea, en DIP.
pub(crate) const ROW_HEIGHT: f32 = 36.0;
/// Margen entre el borde de la lista y las filas, en DIP.
pub(crate) const PADDING: f32 = 6.0;
/// Separación entre el campo de dirección y la lista, en DIP.
pub(crate) const GAP: f32 = 4.0;
/// Centro del ícono desde el borde izquierdo de la fila, en DIP.
const ICON_X: f32 = 22.0;
/// Comienzo del texto desde el borde izquierdo de la fila, en DIP.
const TEXT_X: f32 = 44.0;
/// Margen derecho del texto, en DIP.
const TEXT_RIGHT: f32 = 14.0;
/// Radio del resaltado de una fila, en DIP.
const ROW_RADIUS: f32 = 6.0;
/// Ancho de la marca teal a la izquierda de la fila resaltada, en DIP.
const MARK_WIDTH: f32 = 3.0;
/// Lado del ícono de sitio, igual al de los íconos de línea, en DIP.
const FAVICON_SIZE: f32 = 16.0;
/// Lado de la estrella que marca un marcador sobre su ícono de sitio, en DIP.
const BADGE_SIZE: f32 = 9.0;
/// Radio del fondo que separa la estrella del ícono, en DIP.
const BADGE_HALO: f32 = 5.5;
/// Separador entre el título y la dirección.
const DASH: &str = " \u{2013} ";
/// Parte del ancho que puede ocupar el título cuando hay dirección al lado.
const TITLE_SHARE: f32 = 0.6;

/// Alto de la lista con `rows` filas, en DIP.
pub(crate) fn height_dip(rows: usize) -> f32 {
    rows.min(MAX_ROWS) as f32 * ROW_HEIGHT + 2.0 * PADDING
}

/// Fila bajo `y_dip` (desde el borde superior de la lista), si hay.
pub(crate) fn row_at(y_dip: f32, rows: usize) -> Option<usize> {
    let y = y_dip - PADDING;
    if y < 0.0 {
        return None;
    }
    let row = (y / ROW_HEIGHT) as usize;
    (row < rows.min(MAX_ROWS)).then_some(row)
}

/// Siguiente fila elegida con las flechas. Pasado el último (o antes del primero) se vuelve a
/// ninguna, que deja en el campo lo que escribió la persona.
pub(crate) fn step(selected: Option<usize>, rows: usize, down: bool) -> Option<usize> {
    let rows = rows.min(MAX_ROWS);
    if rows == 0 {
        return None;
    }
    match (selected, down) {
        (None, true) => Some(0),
        (None, false) => Some(rows - 1),
        (Some(i), true) => (i + 1 < rows).then_some(i + 1),
        (Some(i), false) => i.checked_sub(1),
    }
}

/// Dirección como se muestra en la lista: sin `https://`, que no aporta.
pub(crate) fn shown_url(url: &str) -> &str {
    url.strip_prefix("https://").unwrap_or(url)
}

/// Fila de lo escrito (buscar o ir): es la que se abre con Enter, por eso va resaltada
/// mientras no se elija otra.
pub(crate) fn is_typed_row(item: &Suggestion) -> bool {
    matches!(item.kind, SuggestionKind::Search | SuggestionKind::Address)
}

/// Texto principal y secundario de una fila.
fn row_texts(item: &Suggestion) -> (&str, &str) {
    match item.kind {
        SuggestionKind::Search => (item.url.as_str(), "Buscar en Google"),
        SuggestionKind::Address => (shown_url(&item.url), "Ir a la dirección"),
        SuggestionKind::Bookmark | SuggestionKind::History => {
            let url = shown_url(&item.url);
            if item.title.trim().is_empty() {
                (url, "")
            } else {
                (item.title.as_str(), url)
            }
        }
    }
}

fn row_icon(kind: SuggestionKind) -> Icon {
    match kind {
        SuggestionKind::Search => Icon::Search,
        SuggestionKind::Address => Icon::Globe,
        SuggestionKind::Bookmark => Icon::Star,
        SuggestionKind::History => Icon::Clock,
    }
}

/// Dónde aparece `query` dentro de `text` sin distinguir mayúsculas: inicio y largo en
/// unidades UTF-16, como las cuenta DirectWrite.
pub(crate) fn match_range(text: &str, query: &str) -> Option<(u32, u32)> {
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let hay: Vec<char> = text.chars().collect();
    let needle: Vec<char> = query.trim().chars().map(fold).collect();
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    let start = (0..=hay.len() - needle.len()).find(|&i| {
        hay[i..i + needle.len()]
            .iter()
            .zip(&needle)
            .all(|(&a, &b)| fold(a) == b)
    })?;
    let utf16 = |cs: &[char]| cs.iter().map(|c| c.len_utf16() as u32).sum::<u32>();
    Some((
        utf16(&hay[..start]),
        utf16(&hay[start..start + needle.len()]),
    ))
}

/// Crea la ventana emergente, oculta, con `owner` como dueña.
pub(crate) fn create_window(owner: HWND, proc: WNDPROC) -> Option<HWND> {
    // SAFETY: con `None` devuelve el módulo del ejecutable actual.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    // SAFETY: carga un cursor del sistema; `IDC_ARROW` es un identificador válido.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.ok()?;
    let class = WNDCLASSW {
        // Sombra corta del sistema, como la de los menús: separa la lista de la página.
        style: CS_DROPSHADOW,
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
    // Esquinas redondeadas pequeñas en Windows 11; Windows 10 no lo admite y queda recta.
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

/// Los mismos bytes: el mismo `Arc` o, si se pidió de nuevo, el mismo contenido.
fn same_bytes(a: &Arc<[u8]>, b: &Arc<[u8]>) -> bool {
    Arc::ptr_eq(a, b) || **a == **b
}

const fn rgb(hex: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

fn text_format(dwrite: &IDWriteFactory, size: f32) -> Result<IDWriteTextFormat> {
    // SAFETY: crea un formato de texto; las cadenas son constantes.
    unsafe {
        let format = dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("es-ES"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        let ellipsis = dwrite.CreateEllipsisTrimmingSign(&format)?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        format.SetTrimming(&trimming, &ellipsis)?;
        Ok(format)
    }
}

/// Bytes de un ícono de sitio y su bitmap; `None` si no se pudo decodificar.
type FaviconEntry = (Arc<[u8]>, Option<ID2D1Bitmap>);

/// Dibujo de la lista sobre su ventana.
pub(crate) struct PopupRenderer {
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    dwrite: IDWriteFactory,
    icons: IconSet,
    primary: IDWriteTextFormat,
    secondary: IDWriteTextFormat,
    dpi: Cell<u32>,
    wic: RefCell<Option<IWICImagingFactory>>,
    /// Íconos de sitio ya decodificados, uno por bytes distintos de las filas a la vista.
    /// `None` es un ícono que no se pudo decodificar: no se reintenta en cada pintado.
    favicons: RefCell<Vec<FaviconEntry>>,
}

impl PopupRenderer {
    pub(crate) fn new(hwnd: HWND, dpi: u32) -> Result<Self> {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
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
                width: (rect.right - rect.left).max(1) as u32,
                height: (rect.bottom - rect.top).max(1) as u32,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        // SAFETY: crea objetos COM de dibujo; todo lo pasado vive durante cada llamada.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = factory.CreateHwndRenderTarget(&props, &hwnd_props)?;
            target.SetDpi(dpi as f32, dpi as f32);
            let brush = target.CreateSolidColorBrush(&rgb(0), None)?;
            let icons = IconSet::new(&factory)?;
            Ok(Self {
                target,
                brush,
                primary: text_format(&dwrite, 14.0)?,
                secondary: text_format(&dwrite, 13.0)?,
                dwrite,
                icons,
                dpi: Cell::new(dpi),
                wic: RefCell::new(None),
                favicons: RefCell::new(Vec::new()),
            })
        }
    }

    pub(crate) fn resize(&self, width: u32, height: u32) -> Result<()> {
        let size = D2D_SIZE_U {
            width: width.max(1),
            height: height.max(1),
        };
        // SAFETY: `size` es válido durante la llamada.
        unsafe { self.target.Resize(&size) }
    }

    pub(crate) fn set_dpi(&self, dpi: u32) {
        if self.dpi.replace(dpi) != dpi {
            // Los bitmaps se decodificaron al tamaño en píxeles de la escala anterior.
            self.favicons.borrow_mut().clear();
        }
        // SAFETY: llamada sin punteros sobre un destino válido.
        unsafe { self.target.SetDpi(dpi as f32, dpi as f32) };
    }

    /// Deja decodificado el ícono de sitio de cada fila a la vista y suelta el de las que ya no
    /// están, así el caché nunca pasa de [`MAX_ROWS`] bitmaps.
    fn sync_favicons(&self, items: &[Suggestion]) {
        let shown = || {
            items
                .iter()
                .take(MAX_ROWS)
                .filter(|i| !is_typed_row(i))
                .filter_map(|i| i.favicon.as_ref())
        };
        let mut cache = self.favicons.borrow_mut();
        cache.retain(|(bytes, _)| shown().any(|b| same_bytes(b, bytes)));
        let px = (FAVICON_SIZE * self.dpi.get() as f32 / 96.0)
            .round()
            .max(1.0) as u32;
        for bytes in shown() {
            if cache.iter().any(|(known, _)| same_bytes(known, bytes)) {
                continue;
            }
            let bitmap = self
                .wic_factory()
                .and_then(|wic| load_tab_icon(&wic, &self.target, bytes, px));
            if let Err(err) = &bitmap {
                log::debug!("ícono de sitio descartado en las sugerencias: {err}");
            }
            cache.push((Arc::clone(bytes), bitmap.ok()));
        }
    }

    fn wic_factory(&self) -> Result<IWICImagingFactory> {
        if let Some(factory) = self.wic.borrow().as_ref() {
            return Ok(factory.clone());
        }
        let factory = create_wic_factory()?;
        *self.wic.borrow_mut() = Some(factory.clone());
        Ok(factory)
    }

    /// Dibuja el ícono de sitio de `bytes` centrado en `center`. `false` si no hay bitmap
    /// (no se pudo decodificar): quien llama dibuja entonces el ícono de línea.
    fn draw_favicon(&self, bytes: &Arc<[u8]>, center: (f32, f32)) -> bool {
        let cache = self.favicons.borrow();
        let Some((_, Some(bitmap))) = cache.iter().find(|(known, _)| same_bytes(known, bytes))
        else {
            return false;
        };
        let dpi = self.dpi.get() as f32;
        // SAFETY: consulta sin punteros sobre un bitmap válido.
        let size = unsafe { bitmap.GetPixelSize() };
        // Píxeles del bitmap a DIP del destino.
        let (w, h) = (
            size.width as f32 * 96.0 / dpi,
            size.height as f32 * 96.0 / dpi,
        );
        let dest = D2D_RECT_F {
            left: center.0 - w / 2.0,
            top: center.1 - h / 2.0,
            right: center.0 + w / 2.0,
            bottom: center.1 + h / 2.0,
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
        true
    }

    /// Dibuja `text` desde `(left, top)` con ancho máximo `max_width`, con lo que coincide con
    /// `query` en negrita. Devuelve el ancho que ocupó.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        query: &str,
        left: f32,
        top: f32,
        max_width: f32,
        hex: u32,
    ) -> f32 {
        if text.is_empty() || max_width <= 1.0 {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: fábrica y formato válidos; `wide` vive durante la llamada.
        let Ok(layout) = (unsafe {
            self.dwrite
                .CreateTextLayout(&wide, format, max_width, ROW_HEIGHT)
        }) else {
            return 0.0;
        };
        if let Some((start, length)) = match_range(text, query) {
            let range = DWRITE_TEXT_RANGE {
                startPosition: start,
                length,
            };
            // SAFETY: disposición válida; el rango cae dentro del texto.
            let _ = unsafe { layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range) };
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` es un destino válido durante la llamada.
        let width = match unsafe { layout.GetMetrics(&mut metrics) } {
            Ok(()) => metrics.widthIncludingTrailingWhitespace.min(max_width),
            Err(_) => max_width,
        };
        let mut origin = D2D1_ELLIPSE::default().point;
        origin.X = left;
        origin.Y = top;
        // SAFETY: destino, disposición y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(hex));
            self.target
                .DrawTextLayout(origin, &layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        width
    }

    /// Dibuja las filas, con `highlighted` resaltada y lo escrito (`query`) en negrita.
    /// Devuelve el error de `EndDraw`; con `D2DERR_RECREATE_TARGET` quien llama suelta el
    /// dibujo y lo recrea.
    pub(crate) fn draw(
        &self,
        items: &[Suggestion],
        highlighted: Option<usize>,
        query: &str,
        theme: Theme,
    ) -> Result<()> {
        let pal = theme.palette();
        self.sync_favicons(items);
        // SAFETY: llamada sin punteros sobre un destino válido.
        let size = unsafe { self.target.GetSize() };
        // SAFETY: destino válido; BeginDraw y EndDraw se emparejan en esta función.
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&rgb(pal.field)));
            // Borde de una línea, como el del campo de dirección.
            self.brush.SetColor(&rgb(pal.divider));
            self.target.DrawRectangle(
                &D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: size.width - 0.5,
                    bottom: size.height - 0.5,
                },
                &self.brush,
                1.0,
                None,
            );
        }
        for (i, item) in items.iter().take(MAX_ROWS).enumerate() {
            let top = PADDING + i as f32 * ROW_HEIGHT;
            let row = D2D_RECT_F {
                left: PADDING,
                top,
                right: size.width - PADDING,
                bottom: top + ROW_HEIGHT,
            };
            let lit = highlighted == Some(i);
            if lit {
                let rounded = D2D1_ROUNDED_RECT {
                    rect: row,
                    radiusX: ROW_RADIUS,
                    radiusY: ROW_RADIUS,
                };
                let mark = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: row.left,
                        top: row.top + 8.0,
                        right: row.left + MARK_WIDTH,
                        bottom: row.bottom - 8.0,
                    },
                    radiusX: MARK_WIDTH / 2.0,
                    radiusY: MARK_WIDTH / 2.0,
                };
                // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
                unsafe {
                    self.brush.SetColor(&rgb(pal.hover));
                    self.target.FillRoundedRectangle(&rounded, &self.brush);
                    self.brush.SetColor(&rgb(pal.indicator));
                    self.target.FillRoundedRectangle(&mark, &self.brush);
                }
            }
            let icon = row_icon(item.kind);
            let center = (row.left + ICON_X, top + ROW_HEIGHT / 2.0);
            let has_favicon = !is_typed_row(item)
                && item
                    .favicon
                    .as_ref()
                    .is_some_and(|bytes| self.draw_favicon(bytes, center));
            if has_favicon {
                // Un marcador se distingue del historial por una estrella pequeña teal en la
                // esquina del ícono, sobre un fondo del color de la fila.
                if item.kind == SuggestionKind::Bookmark {
                    let badge = (center.0 + 6.0, center.1 + 6.0);
                    let mut halo = D2D1_ELLIPSE {
                        radiusX: BADGE_HALO,
                        radiusY: BADGE_HALO,
                        ..Default::default()
                    };
                    halo.point.X = badge.0;
                    halo.point.Y = badge.1;
                    // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
                    unsafe {
                        self.brush
                            .SetColor(&rgb(if lit { pal.hover } else { pal.field }));
                        self.target.FillEllipse(&halo, &self.brush);
                        self.brush.SetColor(&rgb(pal.accent));
                    }
                    self.icons
                        .draw_badge(&self.target, &self.brush, icon, badge, BADGE_SIZE);
                }
            } else {
                let icon_hex = match item.kind {
                    SuggestionKind::Bookmark => pal.accent,
                    _ if lit => pal.text,
                    _ => pal.muted,
                };
                // SAFETY: llamada sin punteros sobre un pincel válido.
                unsafe { self.brush.SetColor(&rgb(icon_hex)) };
                if item.kind == SuggestionKind::Bookmark {
                    self.icons
                        .draw_filled(&self.target, &self.brush, icon, center);
                } else {
                    self.icons
                        .draw(&self.target, &self.brush, icon, center, 0.0);
                }
            }

            let (main, extra) = row_texts(item);
            let left = row.left + TEXT_X;
            let room = (row.right - TEXT_RIGHT - left).max(0.0);
            let main_room = if extra.is_empty() {
                room
            } else {
                room * TITLE_SHARE
            };
            let mut x = left;
            x += self.text(main, &self.primary, query, x, top, main_room, pal.text);
            if !extra.is_empty() {
                let rest = (row.right - TEXT_RIGHT - x).max(0.0);
                x += self.text(DASH, &self.secondary, "", x, top, rest, pal.muted);
                let rest = (row.right - TEXT_RIGHT - x).max(0.0);
                let (extra_hex, extra_query) = if is_typed_row(item) {
                    (pal.muted, "")
                } else {
                    (pal.accent, query)
                };
                self.text(extra, &self.secondary, extra_query, x, top, rest, extra_hex);
            }
        }
        // SAFETY: empareja el BeginDraw de arriba.
        unsafe { self.target.EndDraw(None, None) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_caps_at_max_rows() {
        assert_eq!(height_dip(1), ROW_HEIGHT + 2.0 * PADDING);
        assert_eq!(height_dip(50), height_dip(MAX_ROWS));
    }

    #[test]
    fn row_hit_test() {
        assert_eq!(row_at(0.0, 3), None);
        assert_eq!(row_at(PADDING + 1.0, 3), Some(0));
        assert_eq!(row_at(PADDING + ROW_HEIGHT + 1.0, 3), Some(1));
        assert_eq!(row_at(PADDING + 3.0 * ROW_HEIGHT + 1.0, 3), None);
    }

    #[test]
    fn arrows_cycle_through_none() {
        assert_eq!(step(None, 3, true), Some(0));
        assert_eq!(step(Some(2), 3, true), None);
        assert_eq!(step(None, 3, false), Some(2));
        assert_eq!(step(Some(0), 3, false), None);
        assert_eq!(step(None, 0, true), None);
        assert_eq!(step(None, 20, false), Some(MAX_ROWS - 1));
    }

    #[test]
    fn match_is_case_insensitive_in_utf16_units() {
        assert_eq!(match_range("SaludSystem", "salud"), Some((0, 5)));
        assert_eq!(match_range("http://192.168.0.6/", "192"), Some((7, 3)));
        assert_eq!(match_range("Ñandú éxito", "ÉXI"), Some((6, 3)));
        assert_eq!(match_range("😀abc", "b"), Some((3, 1)));
        assert_eq!(match_range("abc", "x"), None);
        assert_eq!(match_range("abc", "  "), None);
        assert_eq!(match_range("ab", "abc"), None);
    }

    #[test]
    fn rows_say_what_enter_does() {
        let row = |kind, url: &str, title: &str| Suggestion {
            url: url.into(),
            title: title.into(),
            kind,
            favicon: None,
        };
        assert_eq!(
            row_texts(&row(SuggestionKind::Search, "192", "")),
            ("192", "Buscar en Google")
        );
        assert_eq!(
            row_texts(&row(SuggestionKind::Address, "https://a.test/", "")),
            ("a.test/", "Ir a la dirección")
        );
        assert_eq!(
            row_texts(&row(SuggestionKind::History, "http://b.test/", "B")),
            ("B", "http://b.test/")
        );
        assert_eq!(
            row_texts(&row(SuggestionKind::Bookmark, "https://c.test/", " ")),
            ("c.test/", "")
        );
        assert!(is_typed_row(&row(SuggestionKind::Search, "x", "")));
        assert!(!is_typed_row(&row(SuggestionKind::History, "x", "")));
    }

    #[test]
    fn hides_https_scheme_only() {
        assert_eq!(shown_url("https://a.test/x"), "a.test/x");
        assert_eq!(shown_url("http://a.test/"), "http://a.test/");
    }
}

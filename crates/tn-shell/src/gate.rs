//! Selector de persona al arrancar: disposición, navegación con teclado y dibujo.
//!
//! Se elige antes de crear el entorno de WebView2, así que es nativo: una ventana hija que
//! ocupa todo lo que queda bajo la barra de pestañas, con su propio dibujo Direct2D. La
//! disposición y la navegación son lógica pura con pruebas; el dibujo va al final.

use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::{
            Direct2D::{
                Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_COLOR_F},
                D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
                D2D1CreateFactory, ID2D1Brush, ID2D1Factory, ID2D1HwndRenderTarget,
                ID2D1RenderTarget, ID2D1SolidColorBrush,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TRIMMING,
                DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
                DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
            },
        },
        UI::WindowsAndMessaging::GetClientRect,
    },
    core::{BOOL, HSTRING, Result, w},
};

use crate::{
    PersonaCard, Theme,
    avatar::{self, AvatarArt},
    icons::{Icon, IconSet},
    layout::{self, RectF},
    theme::lerp_color,
};

/// Margen mínimo entre el contenido y los bordes de la ventana, en DIP.
const MARGIN: f32 = 24.0;
/// Alto del título, en DIP.
const TITLE_HEIGHT: f32 = 40.0;
/// Espacio entre el título y las tarjetas, en DIP.
const TITLE_GAP: f32 = 32.0;
/// Espacio entre las tarjetas y el campo de clave, en DIP.
const FIELD_GAP: f32 = 20.0;
/// Alto del campo de clave y del botón, en DIP.
const FIELD_HEIGHT: f32 = 44.0;
/// Ancho del botón "Abrir", en DIP.
const BUTTON_WIDTH: f32 = 96.0;
/// Espacio entre el campo y el botón, en DIP.
const BUTTON_GAP: f32 = 12.0;
/// Mayor ancho de la fila del campo y el botón, en DIP.
const FIELD_ROW_MAX: f32 = 420.0;
/// Alto de la línea de mensaje y espacio sobre ella, en DIP.
const MESSAGE_HEIGHT: f32 = 24.0;
const MESSAGE_GAP: f32 = 10.0;
/// Sangría del texto dentro del campo, en DIP.
const FIELD_INSET: f32 = 14.0;
/// Radio de la tarjeta, del campo y del botón, en DIP.
const CARD_RADIUS: f32 = 14.0;
const FIELD_RADIUS: f32 = 10.0;
/// Grosor del anillo de foco, en DIP.
const RING_WIDTH: f32 = 2.0;
/// Diámetro de la insignia del candado sobre el círculo, en DIP.
const BADGE_SIZE: f32 = 26.0;
/// Color del anillo de foco: el teal de la marca.
const RING_COLOR: u32 = crate::theme::TEAL;
/// Tinta sobre el teal y sobre colores claros: navy profundo de la marca.
const NAVY_INK: u32 = crate::theme::NAVY_DEEP;
/// Tipografía de la marca; si no está instalada se usa la del sistema.
const BRAND_FAMILY: &str = "IBM Plex Sans";
const FALLBACK_FAMILY: &str = "Segoe UI";

/// Medidas de una tarjeta, en DIP.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Metrics {
    pub card_w: f32,
    pub card_h: f32,
    pub circle: f32,
    pub gap: f32,
}

const NORMAL: Metrics = Metrics {
    card_w: 148.0,
    card_h: 164.0,
    circle: 80.0,
    gap: 24.0,
};
/// Para cuando el tamaño normal no cabe a lo alto.
const COMPACT: Metrics = Metrics {
    card_w: 116.0,
    card_h: 124.0,
    circle: 56.0,
    gap: 16.0,
};

/// Disposición del selector para un tamaño de ventana, en DIP.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GateLayout {
    pub metrics: Metrics,
    /// Tarjetas por fila.
    pub per_row: usize,
    pub title: RectF,
    pub cards: Vec<RectF>,
    /// Marco del campo de clave (el control de edición va dentro).
    pub field: RectF,
    pub button: RectF,
    pub message: RectF,
}

impl GateLayout {
    /// Qué tarjeta queda bajo `(x, y)`.
    pub(crate) fn card_at(&self, x: f32, y: f32) -> Option<usize> {
        self.cards.iter().position(|c| c.contains(x, y))
    }

    pub(crate) fn button_hit(&self, x: f32, y: f32) -> bool {
        self.button.contains(x, y)
    }

    /// Centro y radio del círculo de la tarjeta `index`.
    pub(crate) fn avatar(&self, index: usize) -> Option<(f32, f32, f32)> {
        let card = self.cards.get(index)?;
        let r = self.metrics.circle / 2.0;
        Some((card.x + card.width / 2.0, card.y + 14.0 + r, r))
    }

    /// Área del control de edición, dentro del marco del campo.
    pub(crate) fn edit_rect(&self) -> RectF {
        let f = self.field;
        RectF::new(
            f.x + FIELD_INSET,
            f.y + (f.height - layout::EDIT_HEIGHT) / 2.0,
            (f.width - 2.0 * FIELD_INSET).max(0.0),
            layout::EDIT_HEIGHT,
        )
    }
}

/// Disposición para una ventana de `width` x `height` DIP con `count` tarjetas. Con
/// `reserve_field` deja sitio fijo al campo de clave y su mensaje, para que abrirlo no mueva
/// las tarjetas. Las tarjetas van en filas que se ajustan al ancho; si no caben a lo alto,
/// pasan a un tamaño compacto.
pub(crate) fn compute(width: f32, height: f32, count: usize, reserve_field: bool) -> GateLayout {
    let width = width.max(0.0);
    let height = height.max(0.0);
    let avail = (width - 2.0 * MARGIN).max(0.0);
    let field_block = if reserve_field {
        FIELD_GAP + FIELD_HEIGHT + MESSAGE_GAP + MESSAGE_HEIGHT
    } else {
        0.0
    };
    let shape = |m: Metrics| {
        let per_row =
            (((avail + m.gap) / (m.card_w + m.gap)).floor() as usize).clamp(1, count.max(1));
        let rows = count.max(1).div_ceil(per_row);
        let block = TITLE_HEIGHT
            + TITLE_GAP
            + rows as f32 * m.card_h
            + (rows - 1) as f32 * m.gap
            + field_block;
        (per_row, rows, block)
    };
    let mut metrics = NORMAL;
    let (mut per_row, mut rows, mut block) = shape(metrics);
    if block > height - 2.0 * MARGIN {
        metrics = COMPACT;
        (per_row, rows, block) = shape(metrics);
    }

    let top = ((height - block) * 0.42).max(MARGIN.min(height / 2.0));
    let title = RectF::new(MARGIN.min(width / 2.0), top, avail, TITLE_HEIGHT);
    let cards_top = top + TITLE_HEIGHT + TITLE_GAP;
    let mut cards = Vec::with_capacity(count);
    for i in 0..count {
        let (row, col) = (i / per_row, i % per_row);
        let in_row = per_row.min(count - row * per_row);
        let row_w = in_row as f32 * metrics.card_w + (in_row - 1) as f32 * metrics.gap;
        let x = (width - row_w) / 2.0 + col as f32 * (metrics.card_w + metrics.gap);
        let y = cards_top + row as f32 * (metrics.card_h + metrics.gap);
        cards.push(RectF::new(x, y, metrics.card_w, metrics.card_h));
    }
    let cards_bottom = cards_top + rows as f32 * metrics.card_h + (rows - 1) as f32 * metrics.gap;
    let row_w = FIELD_ROW_MAX.min(avail);
    let row_x = (width - row_w) / 2.0;
    let field_y = cards_bottom + FIELD_GAP;
    let field_w = (row_w - BUTTON_WIDTH - BUTTON_GAP).max(0.0);
    GateLayout {
        metrics,
        per_row,
        title,
        cards,
        field: RectF::new(row_x, field_y, field_w, FIELD_HEIGHT),
        button: RectF::new(
            row_x + field_w + BUTTON_GAP,
            field_y,
            BUTTON_WIDTH.min(row_w),
            FIELD_HEIGHT,
        ),
        message: RectF::new(
            row_x,
            field_y + FIELD_HEIGHT + MESSAGE_GAP,
            row_w,
            MESSAGE_HEIGHT,
        ),
    }
}

/// Dónde está el foco del teclado dentro del selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    Card(usize),
    /// El campo de clave (solo con el campo abierto).
    Field,
    /// El botón "Abrir" (solo con el campo abierto).
    Button,
}

/// Siguiente foco con Tab (o el anterior con Shift+Tab): tarjetas, luego campo y botón si el
/// campo está abierto, y de vuelta a la primera tarjeta.
pub(crate) fn next_focus(current: Focus, count: usize, open: bool, backwards: bool) -> Focus {
    let extra = if open { 2 } else { 0 };
    let total = count + extra;
    if total == 0 {
        return current;
    }
    let position = match current {
        Focus::Card(i) => i.min(count.saturating_sub(1)),
        Focus::Field => count,
        Focus::Button => count + 1,
    };
    let next = if backwards {
        (position + total - 1) % total
    } else {
        (position + 1) % total
    };
    if next < count {
        Focus::Card(next)
    } else if next == count {
        Focus::Field
    } else {
        Focus::Button
    }
}

/// Flecha pulsada sobre las tarjetas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

/// Tarjeta a la que lleva una flecha desde `index`. En los bordes se queda donde está.
pub(crate) fn arrow_target(index: usize, count: usize, per_row: usize, arrow: Arrow) -> usize {
    if count == 0 {
        return 0;
    }
    let last = count - 1;
    let index = index.min(last);
    let per_row = per_row.max(1);
    match arrow {
        Arrow::Left => index.saturating_sub(1),
        Arrow::Right => (index + 1).min(last),
        Arrow::Up => index.checked_sub(per_row).unwrap_or(index),
        // Hacia abajo, si la fila de abajo es más corta, se llega a la última tarjeta.
        Arrow::Down => {
            if index + per_row <= last {
                index + per_row
            } else if index / per_row < last / per_row {
                last
            } else {
                index
            }
        }
    }
}

/// Recorta `text` a lo más `max` bytes sin partir un carácter.
pub(crate) fn clamp_utf8(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

pub(crate) use crate::theme::danger_ink;

const fn rgb(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

fn d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

/// Familia de la marca si está instalada; si no, Segoe UI.
fn pick_family(dwrite: &IDWriteFactory) -> HSTRING {
    let mut collection = None;
    // SAFETY: `collection` es un destino válido durante la llamada.
    let ok = unsafe { dwrite.GetSystemFontCollection(&mut collection, false) }.is_ok();
    if ok && let Some(collection) = collection {
        let mut index = 0u32;
        let mut exists = BOOL(0);
        // SAFETY: `index` y `exists` son destinos válidos durante la llamada.
        let found = unsafe {
            collection.FindFamilyName(&HSTRING::from(BRAND_FAMILY), &mut index, &mut exists)
        };
        if found.is_ok() && exists.as_bool() {
            return HSTRING::from(BRAND_FAMILY);
        }
    }
    HSTRING::from(FALLBACK_FAMILY)
}

/// Formato de texto de una sola línea, centrado en horizontal, con puntos suspensivos.
fn text_format(
    dwrite: &IDWriteFactory,
    family: &HSTRING,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
    middle: bool,
) -> Result<IDWriteTextFormat> {
    // SAFETY: crea un formato de texto; las cadenas viven durante la llamada.
    unsafe {
        let format = dwrite.CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("es-ES"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(if middle {
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER
        } else {
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR
        })?;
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

/// Lo que el dibujo necesita saber del selector en este cuadro.
pub(crate) struct GateView<'a> {
    pub cards: &'a [PersonaCard],
    pub layout: &'a GateLayout,
    pub hover: Option<usize>,
    pub focus: Focus,
    /// Tarjeta con el campo de clave abierto.
    pub open: Option<usize>,
    pub message: Option<&'a str>,
    pub busy: bool,
    pub button_hover: bool,
    pub theme: Theme,
}

/// Dibujo del selector sobre su ventana.
pub(crate) struct GateRenderer {
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    icons: IconSet,
    title: IDWriteTextFormat,
    name: IDWriteTextFormat,
    button: IDWriteTextFormat,
    message: IDWriteTextFormat,
}

impl GateRenderer {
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
            let brush = target.CreateSolidColorBrush(&rgb(0, 1.0), None)?;
            let family = pick_family(&dwrite);
            let text = crate::gdi::text_family();
            Ok(Self {
                icons: IconSet::new(&factory)?,
                title: text_format(&dwrite, &family, DWRITE_FONT_WEIGHT_SEMI_BOLD, 26.0, true)?,
                name: text_format(&dwrite, &text, DWRITE_FONT_WEIGHT_NORMAL, 14.0, false)?,
                button: text_format(&dwrite, &text, DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.0, true)?,
                message: text_format(&dwrite, &text, DWRITE_FONT_WEIGHT_NORMAL, 13.0, true)?,
                target,
                brush,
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
        // SAFETY: llamada sin punteros sobre un destino válido.
        unsafe { self.target.SetDpi(dpi as f32, dpi as f32) };
    }

    fn color(&self, hex: u32, opacity: f32) -> ID2D1Brush {
        // SAFETY: el pincel es válido; el color vive durante la llamada.
        unsafe {
            self.brush.SetColor(&rgb(hex, 1.0));
            self.brush.SetOpacity(opacity);
        }
        self.brush.clone().into()
    }

    fn fill_round(&self, r: RectF, radius: f32, hex: u32, opacity: f32) {
        let brush = self.color(hex, opacity);
        let rounded = D2D1_ROUNDED_RECT {
            rect: d2d_rect(r),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe { self.target.FillRoundedRectangle(&rounded, &brush) };
    }

    /// Borde de `width` DIP que queda por dentro de `r`.
    fn stroke_round(&self, r: RectF, radius: f32, width: f32, hex: u32, opacity: f32) {
        let brush = self.color(hex, opacity);
        let half = width / 2.0;
        let rounded = D2D1_ROUNDED_RECT {
            rect: d2d_rect(RectF::new(
                r.x + half,
                r.y + half,
                r.width - width,
                r.height - width,
            )),
            radiusX: (radius - half).max(0.0),
            radiusY: (radius - half).max(0.0),
        };
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.target
                .DrawRoundedRectangle(&rounded, &brush, width, None);
        }
    }

    fn circle(&self, cx: f32, cy: f32, radius: f32, hex: u32) {
        let brush = self.color(hex, 1.0);
        // Punto de Direct2D: su tipo viene de `windows_numerics` (no reexportado).
        let mut ellipse = D2D1_ELLIPSE::default();
        ellipse.point.X = cx;
        ellipse.point.Y = cy;
        ellipse.radiusX = radius;
        ellipse.radiusY = radius;
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe { self.target.FillEllipse(&ellipse, &brush) };
    }

    fn text(&self, text: &str, format: &IDWriteTextFormat, r: RectF, hex: u32, opacity: f32) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let brush = self.color(hex, opacity);
        // SAFETY: destino, formato y pincel válidos; `wide` y el rectángulo viven durante la
        // llamada.
        unsafe {
            self.target.DrawText(
                &wide,
                format,
                &d2d_rect(r),
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Dibuja el selector. Devuelve el error de `EndDraw`; con `D2DERR_RECREATE_TARGET` quien
    /// llama suelta el dibujo y lo recrea.
    pub(crate) fn draw(&self, view: &GateView<'_>) -> Result<()> {
        let pal = view.theme.palette();
        let l = view.layout;
        // SAFETY: destino válido; BeginDraw y EndDraw se emparejan en esta función.
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&rgb(pal.surface, 1.0)));
        }
        self.text("¿Quién va a navegar?", &self.title, l.title, pal.text, 1.0);
        for (i, card) in view.cards.iter().enumerate() {
            let Some(&rect) = l.cards.get(i) else { break };
            let is_open = view.open == Some(i);
            if is_open {
                self.fill_round(rect, CARD_RADIUS, pal.field, 1.0);
                self.stroke_round(rect, CARD_RADIUS, 1.0, pal.line, 1.0);
            } else if view.hover == Some(i) {
                self.fill_round(rect, CARD_RADIUS, pal.hover, 1.0);
            }
            if view.focus == Focus::Card(i) {
                self.stroke_round(rect, CARD_RADIUS, RING_WIDTH, RING_COLOR, 1.0);
            }
            if let Some((cx, cy, r)) = l.avatar(i) {
                let target: ID2D1RenderTarget = self.target.clone().into();
                let art = AvatarArt::for_seed(card.avatar);
                if let Err(err) = avatar::draw(&target, cx, cy, r, card.color, pal.line, &art) {
                    log::warn!("selector: no se pudo dibujar un avatar: {err}");
                    self.circle(cx, cy, r, card.color);
                }
                if card.locked {
                    self.lock_badge(cx + r * 0.72, cy + r * 0.72, view);
                }
                self.text(
                    &card.name,
                    &self.name,
                    RectF::new(rect.x + 6.0, cy + r + 12.0, rect.width - 12.0, 26.0),
                    pal.text,
                    1.0,
                );
            }
        }
        if view.open.is_some() {
            self.password_row(view);
        }
        // SAFETY: empareja el BeginDraw de arriba.
        unsafe { self.target.EndDraw(None, None) }
    }

    /// Insignia del candado: círculo con borde y el candado de línea dentro.
    fn lock_badge(&self, cx: f32, cy: f32, view: &GateView<'_>) {
        let pal = view.theme.palette();
        let r = BADGE_SIZE / 2.0;
        self.circle(cx, cy, r, pal.line);
        self.circle(cx, cy, r - 1.0, pal.field);
        let brush = self.color(pal.text, 1.0);
        let target: ID2D1RenderTarget = self.target.clone().into();
        self.icons.draw(&target, &brush, Icon::Lock, (cx, cy), 0.0);
    }

    /// Marco del campo de clave, botón "Abrir" y mensaje.
    fn password_row(&self, view: &GateView<'_>) {
        let pal = view.theme.palette();
        let l = view.layout;
        let dim = if view.busy { 0.5 } else { 1.0 };
        self.fill_round(l.field, FIELD_RADIUS, pal.field, 1.0);
        let (border, width) = if view.focus == Focus::Field {
            (pal.accent, RING_WIDTH)
        } else {
            (pal.line, 1.0)
        };
        self.stroke_round(l.field, FIELD_RADIUS, width, border, 1.0);

        let fill = if view.button_hover && !view.busy {
            lerp_color(pal.mark, 0xFFFFFF, 0.18)
        } else {
            pal.mark
        };
        self.fill_round(l.button, FIELD_RADIUS, fill, dim);
        if view.focus == Focus::Button {
            let ring = RectF::new(
                l.button.x - 3.0,
                l.button.y - 3.0,
                l.button.width + 6.0,
                l.button.height + 6.0,
            );
            self.stroke_round(ring, FIELD_RADIUS + 3.0, RING_WIDTH, pal.accent, 1.0);
        }
        self.text("Abrir", &self.button, l.button, NAVY_INK, dim);

        if let Some(message) = view.message {
            self.text(
                message,
                &self.message,
                l.message,
                danger_ink(view.theme),
                1.0,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects_overlap(a: RectF, b: RectF) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn cards_flow_into_rows_that_fit_the_width() {
        // 1280 x 800: caben seis tarjetas normales en una fila (6 * 148 + 5 * 24 = 1008).
        let wide = compute(1280.0, 800.0, 5, true);
        assert_eq!(wide.metrics, NORMAL);
        assert_eq!(wide.per_row, 5);
        assert!(
            wide.cards
                .iter()
                .all(|c| (c.y - wide.cards[0].y).abs() < 0.01)
        );
        // 480 de ancho (el mínimo): dos por fila y las demás bajan.
        let narrow = compute(480.0, 900.0, 5, true);
        assert_eq!(narrow.per_row, 2);
        assert_eq!(narrow.cards.len(), 5);
        assert!(narrow.cards[2].y > narrow.cards[0].y);
        // La última fila, de una sola tarjeta, queda centrada.
        let last = narrow.cards[4];
        assert!((last.x + last.width / 2.0 - 240.0).abs() < 0.01);
    }

    #[test]
    fn cards_never_overlap_and_stay_inside_the_window() {
        for (w, h, n) in [(480.0, 276.0, 3), (800.0, 600.0, 4), (1280.0, 900.0, 8)] {
            let l = compute(w, h, n, true);
            for (i, a) in l.cards.iter().enumerate() {
                assert!(
                    a.x >= 0.0 && a.right() <= w,
                    "{w}x{h}/{n}: tarjeta {i} fuera"
                );
                for b in &l.cards[i + 1..] {
                    assert!(!rects_overlap(*a, *b), "{w}x{h}/{n}: se pisan");
                }
            }
        }
    }

    #[test]
    fn a_short_window_switches_to_the_compact_size() {
        let tall = compute(800.0, 800.0, 4, true);
        let short = compute(800.0, 330.0, 4, true);
        assert_eq!(tall.metrics, NORMAL);
        assert_eq!(short.metrics, COMPACT);
    }

    #[test]
    fn the_password_row_sits_below_the_cards_and_does_not_move_them() {
        let with = compute(900.0, 700.0, 3, true);
        let bottom = with.cards.iter().map(|c| c.bottom()).fold(0.0, f32::max);
        assert!(with.field.y > bottom);
        assert!(with.message.y > with.field.bottom());
        assert!(with.button.x >= with.field.right());
        let edit = with.edit_rect();
        assert!(edit.x >= with.field.x && edit.right() <= with.field.right());
        assert!(edit.y >= with.field.y && edit.bottom() <= with.field.bottom());
    }

    #[test]
    fn hit_test_follows_the_layout_at_any_scale() {
        let l = compute(1000.0, 700.0, 3, true);
        let card = l.cards[1];
        let (cx, cy) = (card.x + card.width / 2.0, card.y + card.height / 2.0);
        for scale in [1.0_f32, 1.25, 1.5, 2.0] {
            // El puntero llega en píxeles; se pasa a DIP como hace la ventana.
            let (px, py) = ((cx * scale).round(), (cy * scale).round());
            assert_eq!(l.card_at(px / scale, py / scale), Some(1), "escala {scale}");
        }
        assert_eq!(l.card_at(card.x - 1.0, card.y - 1.0), None);
        assert_eq!(l.card_at(0.0, 0.0), None);
        let b = l.button;
        assert!(l.button_hit(b.x + 1.0, b.y + 1.0));
        assert!(!l.button_hit(b.x - 1.0, b.y + 1.0));
    }

    #[test]
    fn a_single_card_and_no_cards_do_not_panic() {
        assert_eq!(compute(480.0, 276.0, 1, false).cards.len(), 1);
        let none = compute(480.0, 276.0, 0, false);
        assert!(none.cards.is_empty());
        let tiny = compute(0.0, 0.0, 2, true);
        assert_eq!(tiny.cards.len(), 2);
    }

    #[test]
    fn tab_cycles_cards_then_field_then_button() {
        assert_eq!(next_focus(Focus::Card(0), 3, false, false), Focus::Card(1));
        assert_eq!(next_focus(Focus::Card(2), 3, false, false), Focus::Card(0));
        assert_eq!(next_focus(Focus::Card(0), 3, false, true), Focus::Card(2));
        assert_eq!(next_focus(Focus::Card(2), 3, true, false), Focus::Field);
        assert_eq!(next_focus(Focus::Field, 3, true, false), Focus::Button);
        assert_eq!(next_focus(Focus::Button, 3, true, false), Focus::Card(0));
        assert_eq!(next_focus(Focus::Card(0), 3, true, true), Focus::Button);
        assert_eq!(next_focus(Focus::Field, 3, true, true), Focus::Card(2));
    }

    #[test]
    fn arrows_move_by_one_and_by_row() {
        // Cinco tarjetas, dos por fila: (0 1) (2 3) (4).
        assert_eq!(arrow_target(0, 5, 2, Arrow::Right), 1);
        assert_eq!(arrow_target(0, 5, 2, Arrow::Left), 0);
        assert_eq!(arrow_target(4, 5, 2, Arrow::Right), 4);
        assert_eq!(arrow_target(0, 5, 2, Arrow::Down), 2);
        assert_eq!(arrow_target(1, 5, 2, Arrow::Down), 3);
        // Bajar desde la 3 lleva a la última, que está sola en su fila.
        assert_eq!(arrow_target(3, 5, 2, Arrow::Down), 4);
        assert_eq!(arrow_target(4, 5, 2, Arrow::Down), 4);
        assert_eq!(arrow_target(2, 5, 2, Arrow::Up), 0);
        assert_eq!(arrow_target(1, 5, 2, Arrow::Up), 1);
        assert_eq!(arrow_target(0, 0, 2, Arrow::Down), 0);
    }

    #[test]
    fn the_password_is_cut_on_a_character_boundary() {
        assert_eq!(clamp_utf8("clave", 1024), "clave");
        assert_eq!(clamp_utf8("abcdef", 3), "abc");
        // "ñ" mide dos bytes: con tope impar no se parte.
        assert_eq!(clamp_utf8("añb", 2), "a");
        assert_eq!(clamp_utf8("añb", 3), "añ");
        let long = "é".repeat(700);
        assert_eq!(clamp_utf8(&long, 1024).len(), 1024);
        assert_eq!(clamp_utf8(&"€".repeat(400), 1024).len(), 1023);
    }

    #[test]
    fn danger_is_lighter_on_the_dark_theme() {
        assert_ne!(danger_ink(Theme::Light), danger_ink(Theme::Dark));
    }
}

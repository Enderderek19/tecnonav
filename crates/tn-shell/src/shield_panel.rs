//! Panel del escudo: ventana emergente bajo el botón del escudo con los bloqueos del sitio
//! actual y el botón para pausar o reanudar el escudo en ese sitio.
//!
//! Es una ventana emergente real (`WS_POPUP`, dueña la ventana principal) para quedar por
//! encima de la vista web. No toma la activación: el foco sigue donde estaba y las teclas
//! (Esc, Enter, Espacio, Tab) las atiende la ventana principal mientras el panel está abierto.
//! La ventana y su dibujo se crean la primera vez que se abre; oculta no pinta ni recibe nada.
//! No usa temporizadores: la cifra se repinta con los mismos avisos que ya mueven el contador
//! del botón.

use windows::{
    Win32::{
        Foundation::{ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, RECT},
        Graphics::{
            Direct2D::{
                Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_COLOR_F},
                D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
                D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING,
                DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
                DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
            },
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, GetClientRect, IDC_ARROW, LoadCursorW, RegisterClassW, WNDCLASSW,
            WNDPROC, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{BOOL, Error, HSTRING, PCWSTR, Result, w},
};

use crate::{PermissionLine, ShieldPanel, Theme, layout::RectF, theme::Palette};

const CLASS: PCWSTR = w!("TecnoNavPanelEscudo");

/// Ancho del panel, en DIP.
pub(crate) const WIDTH: f32 = 288.0;
/// Alto del panel sin permisos, en DIP.
const BASE_HEIGHT: f32 = 252.0;
/// Alto del título «Permisos de este sitio», con su separación de arriba.
const PERMISSIONS_TITLE: f32 = 34.0;
/// Alto de una fila de permiso.
const PERMISSION_ROW: f32 = 34.0;
/// Aire bajo la última fila.
const PERMISSIONS_PAD: f32 = 10.0;
/// Ancho del botón de una fila.
const PERMISSION_BUTTON: f32 = 78.0;
/// Filas que caben; las demás se ven en Ajustes.
pub(crate) const MAX_PERMISSIONS: usize = 5;
/// Separación entre el botón del escudo y el panel, en DIP.
pub(crate) const GAP: f32 = 4.0;
/// Margen interior, en DIP.
const PAD: f32 = 16.0;
/// Radio del botón de acción, en DIP.
const BUTTON_RADIUS: f32 = 6.0;

pub(crate) const BRAND_MONO: &str = "IBM Plex Mono";
pub(crate) const FALLBACK_MONO: &str = "Consolas";

/// Zonas del panel en DIP, desde su esquina superior izquierda.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PanelLayout {
    pub host: RectF,
    pub count: RectF,
    pub legend: RectF,
    pub button: RectF,
    pub note: RectF,
}

pub(crate) fn layout() -> PanelLayout {
    let inner = WIDTH - 2.0 * PAD;
    PanelLayout {
        host: RectF::new(PAD, 14.0, inner, 22.0),
        count: RectF::new(PAD, 40.0, inner, 42.0),
        legend: RectF::new(PAD, 84.0, inner, 36.0),
        button: RectF::new(PAD, 130.0, inner, 38.0),
        note: RectF::new(PAD, 178.0, inner, 60.0),
    }
}

/// Control del panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Control {
    /// Pausar o reanudar el escudo.
    #[default]
    Pause,
    /// Cambiar la respuesta del permiso de esa fila.
    Permission(usize),
}

impl Look {
    /// Quedaron `permissions` filas: se conserva lo señalado que siga existiendo.
    pub(crate) fn keep(&mut self, permissions: usize) {
        let there = |control: &Control| match control {
            Control::Pause => true,
            Control::Permission(index) => *index < permissions.min(MAX_PERMISSIONS),
        };
        self.hover = self.hover.filter(there);
        // Una fila puede ser ya la de otro permiso: solo sigue en pie el clic en el botón fijo.
        self.pressed = self.pressed.filter(|control| *control == Control::Pause);
        if !there(&self.focus) {
            self.focus = Control::default();
        }
    }
}

/// Alto del panel con `permissions` filas de permisos, en DIP.
pub(crate) fn height(permissions: usize) -> f32 {
    match permissions.min(MAX_PERMISSIONS) {
        0 => BASE_HEIGHT,
        n => BASE_HEIGHT + PERMISSIONS_TITLE + n as f32 * PERMISSION_ROW + PERMISSIONS_PAD,
    }
}

/// Título del bloque de permisos.
fn permissions_title() -> RectF {
    RectF::new(
        PAD,
        BASE_HEIGHT + 8.0,
        WIDTH - 2.0 * PAD,
        PERMISSIONS_TITLE - 8.0,
    )
}

/// Texto y botón de la fila `index`.
fn permission_row(index: usize) -> (RectF, RectF) {
    let top = BASE_HEIGHT + PERMISSIONS_TITLE + index as f32 * PERMISSION_ROW;
    let button = RectF::new(
        WIDTH - PAD - PERMISSION_BUTTON,
        top + 3.0,
        PERMISSION_BUTTON,
        PERMISSION_ROW - 6.0,
    );
    let text = RectF::new(PAD, top, button.x - PAD - 8.0, PERMISSION_ROW);
    (text, button)
}

/// Zona de un control.
fn control_rect(control: Control) -> RectF {
    match control {
        Control::Pause => layout().button,
        Control::Permission(index) => permission_row(index).1,
    }
}

/// Control bajo el punto (en DIP, dentro del panel).
pub(crate) fn hit(x: f32, y: f32, permissions: usize) -> Option<Control> {
    if control_rect(Control::Pause).contains(x, y) {
        return Some(Control::Pause);
    }
    (0..permissions.min(MAX_PERMISSIONS))
        .map(Control::Permission)
        .find(|control| control_rect(*control).contains(x, y))
}

/// Control siguiente (o anterior) al recorrer el panel con Tab.
pub(crate) fn step(current: Control, permissions: usize, back: bool) -> Control {
    let count = 1 + permissions.min(MAX_PERMISSIONS);
    let at = match current {
        Control::Pause => 0,
        Control::Permission(index) => 1 + index,
    };
    let next = if back { at + count - 1 } else { at + 1 } % count;
    match next {
        0 => Control::Pause,
        n => Control::Permission(n - 1),
    }
}

/// «Cámara: bloqueada».
fn permission_text(line: &PermissionLine) -> String {
    let state = if line.allowed {
        "permitido"
    } else {
        "bloqueado"
    };
    format!("{}: {state}", line.name)
}

/// Lo que hace el botón de la fila.
fn permission_button(line: &PermissionLine) -> &'static str {
    if line.allowed { "Bloquear" } else { "Permitir" }
}

/// Cifra con punto de millares, como se escribe en español: `1.234`.
pub(crate) fn format_count(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

/// Leyenda bajo la cifra.
pub(crate) fn legend(blocked: u32, paused: bool) -> &'static str {
    if paused {
        "El escudo está en pausa: no se bloquean anuncios en este sitio."
    } else if blocked == 1 {
        "anuncio o rastreador bloqueado en esta página"
    } else {
        "anuncios y rastreadores bloqueados en esta página"
    }
}

/// Texto del botón de acción.
pub(crate) fn button_label(paused: bool) -> &'static str {
    if paused {
        "Reanudar el escudo en este sitio"
    } else {
        "Pausar el escudo en este sitio"
    }
}

/// Explicación bajo el botón.
pub(crate) fn note(paused: bool) -> &'static str {
    if paused {
        "Al reanudar, la página se recarga con los bloqueos activos. Las amenazas conocidas se siguen deteniendo."
    } else {
        "Al pausar, la página se recarga sin bloqueos y la pausa se guarda para este sitio. Las amenazas conocidas se siguen deteniendo."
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

pub(crate) const fn rgb(hex: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

pub(crate) fn d2d(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

/// `brand` si está instalada; si no, `fallback`.
pub(crate) fn pick_family(dwrite: &IDWriteFactory, brand: &str, fallback: &str) -> HSTRING {
    let mut collection = None;
    // SAFETY: `collection` es un destino válido durante la llamada.
    let ok = unsafe { dwrite.GetSystemFontCollection(&mut collection, false) }.is_ok();
    if ok && let Some(collection) = collection {
        let mut index = 0u32;
        let mut exists = BOOL(0);
        // SAFETY: `index` y `exists` son destinos válidos durante la llamada.
        let found =
            unsafe { collection.FindFamilyName(&HSTRING::from(brand), &mut index, &mut exists) };
        if found.is_ok() && exists.as_bool() {
            return HSTRING::from(brand);
        }
    }
    HSTRING::from(fallback)
}

#[derive(Clone, Copy)]
pub(crate) struct Style {
    pub weight: DWRITE_FONT_WEIGHT,
    pub size: f32,
    pub wrap: bool,
    pub center: bool,
    pub middle: bool,
}

pub(crate) fn text_format(
    dwrite: &IDWriteFactory,
    family: &HSTRING,
    style: Style,
) -> Result<IDWriteTextFormat> {
    // SAFETY: crea un formato de texto; las cadenas viven durante la llamada.
    unsafe {
        let format = dwrite.CreateTextFormat(
            family,
            None,
            style.weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            style.size,
            w!("es-ES"),
        )?;
        format.SetWordWrapping(if style.wrap {
            DWRITE_WORD_WRAPPING_WRAP
        } else {
            DWRITE_WORD_WRAPPING_NO_WRAP
        })?;
        format.SetTextAlignment(if style.center {
            DWRITE_TEXT_ALIGNMENT_CENTER
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        })?;
        format.SetParagraphAlignment(if style.middle {
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER
        } else {
            DWRITE_PARAGRAPH_ALIGNMENT_NEAR
        })?;
        if !style.wrap {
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

/// Estado visual de los controles en un cuadro.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub hover: Option<Control>,
    pub pressed: Option<Control>,
    pub focus: Control,
}

/// Dibujo del panel sobre su ventana.
pub(crate) struct PanelRenderer {
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    host: IDWriteTextFormat,
    count: IDWriteTextFormat,
    legend: IDWriteTextFormat,
    button: IDWriteTextFormat,
    note: IDWriteTextFormat,
    row: IDWriteTextFormat,
}

impl PanelRenderer {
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
            let sans = crate::gdi::text_family();
            let mono = pick_family(&dwrite, BRAND_MONO, FALLBACK_MONO);
            let base = Style {
                weight: DWRITE_FONT_WEIGHT_NORMAL,
                size: 12.0,
                wrap: true,
                center: false,
                middle: false,
            };
            Ok(Self {
                target,
                brush,
                host: text_format(
                    &dwrite,
                    &sans,
                    Style {
                        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        size: 14.0,
                        wrap: false,
                        middle: true,
                        ..base
                    },
                )?,
                count: text_format(
                    &dwrite,
                    &mono,
                    Style {
                        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        size: 34.0,
                        wrap: false,
                        middle: true,
                        ..base
                    },
                )?,
                legend: text_format(&dwrite, &sans, base)?,
                button: text_format(
                    &dwrite,
                    &sans,
                    Style {
                        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        size: 13.0,
                        wrap: false,
                        center: true,
                        middle: true,
                    },
                )?,
                note: text_format(&dwrite, &sans, base)?,
                row: text_format(
                    &dwrite,
                    &sans,
                    Style {
                        size: 13.0,
                        wrap: false,
                        middle: true,
                        ..base
                    },
                )?,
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

    /// Dibuja el panel. Devuelve el error de `EndDraw`; con `D2DERR_RECREATE_TARGET` quien
    /// llama suelta el dibujo y lo recrea.
    pub(crate) fn draw(&self, panel: &ShieldPanel, look: Look, theme: Theme) -> Result<()> {
        let pal = theme.palette();
        let l = layout();
        // SAFETY: llamada sin punteros sobre un destino válido.
        let size = unsafe { self.target.GetSize() };
        // SAFETY: destino válido; BeginDraw y EndDraw se emparejan en esta función.
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&rgb(pal.field)));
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
        self.text(&panel.host, &self.host, l.host, pal.text);
        let count_color = if panel.paused { pal.muted } else { pal.text };
        self.text(
            &format_count(panel.blocked),
            &self.count,
            l.count,
            count_color,
        );
        self.text(
            legend(panel.blocked, panel.paused),
            &self.legend,
            l.legend,
            pal.muted,
        );

        // Botón de acción: el botón principal de los diálogos. El borde de foco se ve en el control
        // que activan Enter y Espacio.
        let hover = look.hover == Some(Control::Pause);
        let (fill, ink) = crate::dialog::primary_colors(theme == Theme::Dark, hover);
        let fill = if look.pressed == Some(Control::Pause) {
            crate::theme::lerp_color(fill, crate::theme::NAVY_DEEP, 0.15)
        } else {
            fill
        };
        let rounded = D2D1_ROUNDED_RECT {
            rect: d2d(l.button),
            radiusX: BUTTON_RADIUS,
            radiusY: BUTTON_RADIUS,
        };
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(fill));
            self.target.FillRoundedRectangle(&rounded, &self.brush);
        }
        self.text(button_label(panel.paused), &self.button, l.button, ink);
        self.text(note(panel.paused), &self.note, l.note, pal.muted);
        self.draw_permissions(panel, look, pal);
        let focus = control_rect(look.focus);
        let ring = D2D1_ROUNDED_RECT {
            rect: d2d(RectF::new(
                focus.x - 2.0,
                focus.y - 2.0,
                focus.width + 4.0,
                focus.height + 4.0,
            )),
            radiusX: BUTTON_RADIUS + 2.0,
            radiusY: BUTTON_RADIUS + 2.0,
        };
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(pal.indicator));
            self.target
                .DrawRoundedRectangle(&ring, &self.brush, 1.5, None);
        }
        // SAFETY: empareja el BeginDraw de arriba.
        unsafe { self.target.EndDraw(None, None) }
    }

    /// Bloque «Permisos de este sitio»: una fila por permiso contestado, con su botón.
    fn draw_permissions(&self, panel: &ShieldPanel, look: Look, pal: &Palette) {
        if panel.permissions.is_empty() {
            return;
        }
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(pal.line));
            self.target.FillRectangle(
                &d2d(RectF::new(PAD, BASE_HEIGHT, WIDTH - 2.0 * PAD, 1.0)),
                &self.brush,
            );
        }
        self.text(
            "Permisos de este sitio",
            &self.row,
            permissions_title(),
            pal.muted,
        );
        for (index, line) in panel.permissions.iter().take(MAX_PERMISSIONS).enumerate() {
            let (text, button) = permission_row(index);
            self.text(&permission_text(line), &self.row, text, pal.text);
            let control = Some(Control::Permission(index));
            let fill = if look.pressed == control {
                pal.pressed
            } else if look.hover == control {
                pal.hover
            } else {
                pal.field
            };
            let rounded = D2D1_ROUNDED_RECT {
                rect: d2d(RectF::new(
                    button.x + 0.5,
                    button.y + 0.5,
                    button.width - 1.0,
                    button.height - 1.0,
                )),
                radiusX: BUTTON_RADIUS,
                radiusY: BUTTON_RADIUS,
            };
            // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
            unsafe {
                self.brush.SetColor(&rgb(fill));
                self.target.FillRoundedRectangle(&rounded, &self.brush);
                self.brush.SetColor(&rgb(pal.divider));
                self.target
                    .DrawRoundedRectangle(&rounded, &self.brush, 1.0, None);
            }
            self.text(permission_button(line), &self.button, button, pal.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_fits_inside_the_panel_without_overlaps() {
        let l = layout();
        let zones = [l.host, l.count, l.legend, l.button, l.note];
        for (i, a) in zones.iter().enumerate() {
            assert!(
                a.x >= PAD && a.right() <= WIDTH - PAD,
                "zona {i} fuera del margen"
            );
            assert!(
                a.y >= 0.0 && a.bottom() <= BASE_HEIGHT,
                "zona {i} fuera del alto"
            );
            for b in &zones[i + 1..] {
                assert!(!a.intersects(*b), "las zonas se pisan: {a:?} y {b:?}");
            }
        }
        // El anillo de foco (2 DIP) cabe sobre los vecinos.
        assert!(l.button.y - 2.0 >= l.legend.bottom());
        assert!(l.button.bottom() + 2.0 <= l.note.y);
    }

    #[test]
    fn button_hit_test_covers_only_the_button() {
        let l = layout();
        let on = |x: f32, y: f32| hit(x, y, 0) == Some(Control::Pause);
        assert!(on(l.button.x + 1.0, l.button.y + 1.0));
        assert!(on(l.button.right() - 1.0, l.button.bottom() - 1.0));
        assert!(!on(l.button.x - 1.0, l.button.y + 1.0));
        assert!(!on(l.button.x + 1.0, l.button.bottom() + 1.0));
        assert!(!on(l.host.x + 1.0, l.host.y + 1.0));
    }

    #[test]
    fn permission_rows_fit_and_answer_only_when_shown() {
        for count in 1..=MAX_PERMISSIONS {
            let (text, button) = permission_row(count - 1);
            assert!(button.bottom() <= height(count));
            assert!(button.right() <= WIDTH - PAD);
            assert!(text.right() <= button.x && text.width > 100.0);
            let middle = (button.x + 10.0, button.y + 10.0);
            assert_eq!(
                hit(middle.0, middle.1, count),
                Some(Control::Permission(count - 1))
            );
            assert_eq!(hit(middle.0, middle.1, count - 1), None);
        }
        assert!(permissions_title().bottom() <= permission_row(0).0.y);
        // De más, el panel no crece: el resto se ve en Ajustes.
        assert_eq!(height(MAX_PERMISSIONS), height(40));
        assert_eq!(height(0), BASE_HEIGHT);
    }

    #[test]
    fn tab_walks_every_control_and_comes_back() {
        let mut at = Control::Pause;
        let mut seen = vec![at];
        for _ in 0..2 {
            at = step(at, 2, false);
            seen.push(at);
        }
        assert_eq!(
            seen,
            [
                Control::Pause,
                Control::Permission(0),
                Control::Permission(1)
            ]
        );
        assert_eq!(step(at, 2, false), Control::Pause);
        assert_eq!(step(Control::Pause, 2, true), Control::Permission(1));
        assert_eq!(step(Control::Pause, 0, false), Control::Pause);
    }

    #[test]
    fn a_permission_says_its_state_and_its_button_the_opposite() {
        let mut line = PermissionLine {
            name: "Cámara",
            allowed: false,
        };
        assert_eq!(permission_text(&line), "Cámara: bloqueado");
        assert_eq!(permission_button(&line), "Permitir");
        line.allowed = true;
        assert_eq!(permission_text(&line), "Cámara: permitido");
        assert_eq!(permission_button(&line), "Bloquear");
    }

    #[test]
    fn legend_is_singular_for_one_and_plural_otherwise() {
        assert_eq!(
            legend(1, false),
            "anuncio o rastreador bloqueado en esta página"
        );
        assert_eq!(
            legend(0, false),
            "anuncios y rastreadores bloqueados en esta página"
        );
        assert_eq!(
            legend(2, false),
            "anuncios y rastreadores bloqueados en esta página"
        );
        assert!(legend(7, true).contains("pausa"));
    }

    #[test]
    fn labels_follow_the_pause_state() {
        assert_eq!(button_label(false), "Pausar el escudo en este sitio");
        assert_eq!(button_label(true), "Reanudar el escudo en este sitio");
        assert!(note(false).contains("se recarga sin bloqueos"));
        assert!(note(false).contains("se guarda"));
        assert!(note(true).contains("se recarga con los bloqueos"));
    }

    #[test]
    fn counts_use_the_spanish_thousands_separator() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1000), "1.000");
        assert_eq!(format_count(12345), "12.345");
        assert_eq!(format_count(1_234_567), "1.234.567");
    }
}

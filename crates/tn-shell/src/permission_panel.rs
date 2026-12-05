//! Aviso de permisos: ventana emergente anclada bajo la barra de direcciones, a la izquierda,
//! pegada a la barra (sin separación) y con un borde de acento que la une a ella.
//!
//! `WS_POPUP` dueña de la ventana principal, sin tomar la activación ni la captura del ratón:
//! un clic fuera no lo cierra. Esc y la X niegan esta vez sin recordar. Los clics de los
//! primeros [`CLICK_GRACE`] se ignoran, para que un clic dirigido a la página (un doble clic,
//! por ejemplo) no caiga sobre "Permitir". Se crea la primera vez que se abre; oculto no pinta
//! ni recibe nada y no usa temporizadores.

use windows::{
    Win32::{
        Foundation::{ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, RECT},
        Graphics::{
            Direct2D::{
                Common::D2D_SIZE_U, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
                D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1RenderTarget,
                ID2D1SolidColorBrush,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWriteCreateFactory,
                IDWriteFactory, IDWriteTextFormat,
            },
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, GetClientRect, IDC_ARROW, LoadCursorW, RegisterClassW, WNDCLASSW,
            WNDPROC, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{Error, PCWSTR, Result, w},
};

use crate::{
    PermissionPrompt, Theme,
    icons::{Icon, IconSet},
    layout::RectF,
    shield_panel::{Style, d2d, rgb, text_format},
    theme::lerp_color,
};

const CLASS: PCWSTR = w!("TecnoNavAvisoPermisos");

/// Ancho del aviso, en DIP.
pub(crate) const WIDTH: f32 = 320.0;
/// Separación entre la barra de direcciones y el aviso: ninguna, va unido a la barra.
pub(crate) const GAP: f32 = 0.0;
/// Margen interior, en DIP.
const PAD: f32 = 16.0;
/// Alto de una línea de permiso, en DIP.
const ROW: f32 = 24.0;
/// Alto de los botones, en DIP.
const BUTTON_HEIGHT: f32 = 36.0;
/// Radio de los botones, en DIP.
const BUTTON_RADIUS: f32 = 6.0;
/// Grosor del borde de acento que une el aviso a la barra, en DIP.
const ANCHOR_EDGE: f32 = 2.0;
/// Máximo de líneas de permiso que se muestran.
pub(crate) const MAX_LINES: usize = 4;

/// Ink del texto sobre el teal (el navy profundo de la marca).
const INK_ON_TEAL: u32 = crate::theme::NAVY_DEEP;
/// Navy primario de la marca.
const NAVY: u32 = crate::theme::NAVY;

/// Elemento del aviso bajo el puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hit {
    Close,
    Block,
    Allow,
}

/// Zonas del aviso en DIP, desde su esquina superior izquierda.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PromptLayout {
    pub title: RectF,
    pub close: RectF,
    /// Primera línea de permiso; las demás bajan `ROW` cada una.
    pub first_row: RectF,
    pub block: RectF,
    pub allow: RectF,
    pub height: f32,
}

/// Líneas que se muestran de verdad (al menos una, como máximo [`MAX_LINES`]).
pub(crate) fn shown_lines(lines: usize) -> usize {
    lines.clamp(1, MAX_LINES)
}

pub(crate) fn layout(lines: usize) -> PromptLayout {
    let n = shown_lines(lines) as f32;
    let inner = WIDTH - 2.0 * PAD;
    let title = RectF::new(PAD, 14.0, inner - 28.0, 22.0);
    let close = RectF::new(WIDTH - PAD - 24.0 + 4.0, 12.0, 24.0, 24.0);
    let first_row = RectF::new(PAD, 44.0, inner, ROW);
    let buttons_y = first_row.y + n * ROW + 14.0;
    let button_width = (inner - 8.0) / 2.0;
    PromptLayout {
        title,
        close,
        first_row,
        block: RectF::new(PAD, buttons_y, button_width, BUTTON_HEIGHT),
        allow: RectF::new(
            PAD + button_width + 8.0,
            buttons_y,
            button_width,
            BUTTON_HEIGHT,
        ),
        height: buttons_y + BUTTON_HEIGHT + PAD,
    }
}

/// Alto del aviso, en DIP.
pub(crate) fn height(lines: usize) -> f32 {
    layout(lines).height
}

/// Elemento bajo el punto (en DIP, dentro del aviso).
pub(crate) fn hit(x: f32, y: f32, lines: usize) -> Option<Hit> {
    let l = layout(lines);
    if l.close.contains(x, y) {
        Some(Hit::Close)
    } else if l.block.contains(x, y) {
        Some(Hit::Block)
    } else if l.allow.contains(x, y) {
        Some(Hit::Allow)
    } else {
        None
    }
}

/// Tiempo desde que aparece el aviso durante el cual sus clics no cuentan.
pub(crate) const CLICK_GRACE: std::time::Duration = std::time::Duration::from_millis(500);

/// Un clic que empieza `since_open` después de mostrar el aviso puede responderlo.
pub(crate) fn accepts_click(since_open: std::time::Duration) -> bool {
    since_open >= CLICK_GRACE
}

/// Caracteres del host que caben en el título junto a "quiere".
const HOST_CHARS: usize = 22;

/// Título del aviso: quién pide. Sin host (página local) se dice "Esta página". Un host largo
/// se recorta por la izquierda con "…": lo que identifica al sitio es el final
/// (`…seguridad.atacante.com`), no el principio (`mail.google.com.cuenta…`).
pub(crate) fn title(host: &str) -> String {
    if host.is_empty() {
        return "Esta página quiere".to_owned();
    }
    let count = host.chars().count();
    if count <= HOST_CHARS {
        return format!("{host} quiere");
    }
    let tail: String = host.chars().skip(count - (HOST_CHARS - 1)).collect();
    format!("…{tail} quiere")
}

/// Posición del aviso en DIP dentro del cliente: borde izquierdo y borde inferior de la barra
/// de direcciones, sin salirse por la derecha de la ventana.
pub(crate) fn origin(address: RectF, client_width: f32) -> (f32, f32) {
    let max_x = (client_width - WIDTH).max(0.0);
    (address.x.min(max_x), address.bottom() + GAP)
}

/// Estado visual de los botones en un cuadro.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub hover: Option<Hit>,
    pub pressed: Option<Hit>,
}

/// Crea la ventana emergente, oculta, con `owner` como dueña.
pub(crate) fn create_window(owner: HWND, proc: WNDPROC) -> Option<HWND> {
    create_popup(owner, proc, CLASS)
}

/// Igual que [`create_window`] con otra clase de ventana: lo comparten los avisos anclados bajo
/// la barra de direcciones (permisos y guardar contraseña).
pub(crate) fn create_popup(owner: HWND, proc: WNDPROC, class_name: PCWSTR) -> Option<HWND> {
    // SAFETY: con `None` devuelve el módulo del ejecutable actual.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    // SAFETY: carga un cursor del sistema; `IDC_ARROW` es un identificador válido.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.ok()?;
    let class = WNDCLASSW {
        lpfnWndProc: proc,
        hInstance: instance,
        hCursor: cursor,
        lpszClassName: class_name,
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
            class_name,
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

/// Dibujo del aviso sobre su ventana.
pub(crate) struct PromptRenderer {
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    icons: IconSet,
    title: IDWriteTextFormat,
    row: IDWriteTextFormat,
    button: IDWriteTextFormat,
}

impl PromptRenderer {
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
            let sans = crate::gdi::text_family();
            let base = Style {
                weight: DWRITE_FONT_WEIGHT_NORMAL,
                size: 13.0,
                wrap: false,
                center: false,
                middle: true,
            };
            Ok(Self {
                target,
                brush,
                icons,
                title: text_format(
                    &dwrite,
                    &sans,
                    Style {
                        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        size: 14.0,
                        ..base
                    },
                )?,
                row: text_format(&dwrite, &sans, base)?,
                button: text_format(
                    &dwrite,
                    &sans,
                    Style {
                        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        center: true,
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

    fn fill(&self, rect: RectF, hex: u32) {
        let rounded = D2D1_ROUNDED_RECT {
            rect: d2d(rect),
            radiusX: BUTTON_RADIUS,
            radiusY: BUTTON_RADIUS,
        };
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(hex));
            self.target.FillRoundedRectangle(&rounded, &self.brush);
        }
    }

    fn outline(&self, rect: RectF, hex: u32) {
        let rounded = D2D1_ROUNDED_RECT {
            rect: d2d(rect.inflate(-0.5)),
            radiusX: BUTTON_RADIUS,
            radiusY: BUTTON_RADIUS,
        };
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(hex));
            self.target
                .DrawRoundedRectangle(&rounded, &self.brush, 1.0, None);
        }
    }

    /// Dibuja el aviso. Devuelve el error de `EndDraw`; con `D2DERR_RECREATE_TARGET` quien
    /// llama suelta el dibujo y lo recrea.
    pub(crate) fn draw(&self, prompt: &PermissionPrompt, look: Look, theme: Theme) -> Result<()> {
        let pal = theme.palette();
        let l = layout(prompt.lines.len());
        let rt: ID2D1RenderTarget = windows::core::Interface::cast(&self.target)?;
        // SAFETY: llamada sin punteros sobre un destino válido.
        let size = unsafe { self.target.GetSize() };
        // SAFETY: destino válido; BeginDraw y EndDraw se emparejan en esta función.
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&rgb(pal.field)));
        }
        self.outline(RectF::new(0.0, 0.0, size.width, size.height), pal.divider);
        // Borde de acento arriba: une visualmente el aviso con la barra de direcciones.
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(pal.mark));
            self.target.FillRectangle(
                &d2d(RectF::new(0.0, 0.0, size.width, ANCHOR_EDGE)),
                &self.brush,
            );
        }
        self.text(&title(&prompt.host), &self.title, l.title, pal.text);

        // X: cerrar es "Bloquear esta vez".
        if look.hover == Some(Hit::Close) {
            self.fill(l.close, pal.hover);
        }
        // SAFETY: llamada sin punteros sobre un destino válido.
        unsafe { self.brush.SetColor(&rgb(pal.muted)) };
        self.icons.draw(
            &rt,
            &self.brush,
            Icon::Close,
            (
                l.close.x + l.close.width / 2.0,
                l.close.y + l.close.height / 2.0,
            ),
            0.0,
        );

        for (i, line) in prompt.lines.iter().take(MAX_LINES).enumerate() {
            let mut row = l.first_row;
            row.y += i as f32 * ROW;
            self.text(line, &self.row, row, pal.muted);
        }

        // Bloquear: secundario, con borde. Permitir: primario navy; al pasar el puntero pasa a
        // fondo teal con texto navy profundo.
        let block_fill = match (look.pressed, look.hover) {
            (Some(Hit::Block), _) => Some(pal.pressed),
            (_, Some(Hit::Block)) => Some(pal.hover),
            _ => None,
        };
        if let Some(fill) = block_fill {
            self.fill(l.block, fill);
        }
        self.outline(l.block, pal.divider);
        self.text("Bloquear", &self.button, l.block, pal.text);

        let (allow_fill, allow_ink) = match (look.pressed, look.hover) {
            (Some(Hit::Allow), _) => (lerp_color(pal.mark, 0x000000, 0.15), INK_ON_TEAL),
            (_, Some(Hit::Allow)) => (pal.mark, INK_ON_TEAL),
            _ => (NAVY, 0xFFFFFF),
        };
        self.fill(l.allow, allow_fill);
        if theme == Theme::Dark && allow_fill == NAVY {
            self.outline(l.allow, pal.mark);
        }
        self.text("Permitir", &self.button, l.allow, allow_ink);
        // SAFETY: empareja el BeginDraw de arriba.
        unsafe { self.target.EndDraw(None, None) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_fit_inside_the_prompt_without_overlaps() {
        for lines in 1..=MAX_LINES {
            let l = layout(lines);
            let mut zones = vec![l.title, l.block, l.allow, l.close];
            for i in 0..lines {
                let mut row = l.first_row;
                row.y += i as f32 * ROW;
                zones.push(row);
            }
            for (i, a) in zones.iter().enumerate() {
                assert!(
                    a.x >= 0.0 && a.right() <= WIDTH && a.y >= 0.0 && a.bottom() <= l.height,
                    "zona {i} fuera del aviso con {lines} líneas"
                );
                for b in &zones[i + 1..] {
                    assert!(!a.intersects(*b), "las zonas se pisan: {a:?} y {b:?}");
                }
            }
        }
    }

    #[test]
    fn height_grows_one_row_per_line_and_is_capped() {
        assert_eq!(height(2) - height(1), ROW);
        assert_eq!(height(MAX_LINES), height(MAX_LINES + 5));
        assert_eq!(height(0), height(1));
    }

    #[test]
    fn hit_test_finds_buttons_and_close() {
        let l = layout(1);
        assert_eq!(hit(l.block.x + 1.0, l.block.y + 1.0, 1), Some(Hit::Block));
        assert_eq!(hit(l.allow.x + 1.0, l.allow.y + 1.0, 1), Some(Hit::Allow));
        assert_eq!(hit(l.close.x + 1.0, l.close.y + 1.0, 1), Some(Hit::Close));
        assert_eq!(hit(l.title.x + 1.0, l.title.y + 1.0, 1), None);
        assert_eq!(hit(-5.0, -5.0, 1), None);
    }

    #[test]
    fn title_names_the_host_or_falls_back() {
        assert_eq!(title("mail.google.com"), "mail.google.com quiere");
        assert_eq!(title(""), "Esta página quiere");
        // Un host largo deja ver su final, que es el sitio de verdad.
        let largo = title("mail.google.com.cuenta-verificacion-segura.atacante.com");
        assert!(largo.starts_with('…'));
        assert!(largo.ends_with("atacante.com quiere"));
        assert!(!largo.contains("mail.google"));
        assert_eq!(
            title("a".repeat(22).as_str()),
            format!("{} quiere", "a".repeat(22))
        );
    }

    #[test]
    fn early_clicks_do_not_count() {
        assert!(!accepts_click(std::time::Duration::from_millis(0)));
        assert!(!accepts_click(std::time::Duration::from_millis(120)));
        assert!(accepts_click(CLICK_GRACE));
        assert!(accepts_click(std::time::Duration::from_secs(3)));
    }

    #[test]
    fn prompt_is_anchored_to_the_address_bar_and_stays_in_the_window() {
        let address = RectF::new(120.0, 8.0, 600.0, 36.0);
        let (x, y) = origin(address, 1200.0);
        assert_eq!(x, 120.0);
        assert_eq!(y, address.bottom());
        // Ventana angosta: no se sale por la derecha.
        let (x, _) = origin(address, 400.0);
        assert_eq!(x, 80.0);
        let (x, _) = origin(address, 200.0);
        assert_eq!(x, 0.0);
    }
}

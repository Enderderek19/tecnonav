//! Panel de cuentas junto a un campo de la página: ventana emergente sin foco que ofrece las
//! cuentas guardadas (o un par de acciones) justo bajo el campo de acceso en el que la persona
//! hizo clic, como el de Edge o Chrome. La persona sigue escribiendo en la página con el panel
//! abierto.
//!
//! Mismo patrón que `save_panel.rs`: `WS_POPUP` dueña de la ventana principal, `WS_EX_NOACTIVATE`
//! y `MA_NOACTIVATE`, sin tomar la activación ni la captura del ratón. Los clics de los primeros
//! [`CLICK_GRACE`] se ignoran para que un clic dirigido a la página no elija una fila. Oculto no
//! pinta ni recibe nada y no usa temporizadores.

use windows::{
    Win32::{
        Foundation::{HWND, RECT},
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
        },
        UI::WindowsAndMessaging::{GetClientRect, WNDPROC},
    },
    core::{PCWSTR, Result, w},
};

use crate::{
    FieldIcon, FieldPanel, Rect, Theme,
    icons::{Icon, IconSet},
    layout::RectF,
    permission_panel,
    shield_panel::{Style, d2d, rgb, text_format},
};

const CLASS: PCWSTR = w!("TecnoNavPanelCampo");

/// Máximo de filas que muestra el panel.
pub(crate) const MAX_ROWS: usize = 7;
/// Ancho mínimo del panel, en DIP.
pub(crate) const MIN_WIDTH: f32 = 240.0;
/// Ancho máximo del panel, en DIP.
pub(crate) const MAX_WIDTH: f32 = 360.0;
/// Separación entre el campo y el panel, en DIP.
pub(crate) const GAP: f32 = 2.0;
/// Alto del título, en DIP.
const TITLE_HEIGHT: f32 = 28.0;
/// Alto de una fila de un renglón, en DIP.
const ROW_HEIGHT: f32 = 36.0;
/// Alto de una fila de dos renglones (nombre y detalle), en DIP.
const TALL_ROW_HEIGHT: f32 = 48.0;
/// Alto de cada renglón de una fila de dos, en DIP.
const LINE_HEIGHT: f32 = 18.0;
/// Margen horizontal de las filas y del título, en DIP.
const PAD: f32 = 6.0;
/// Margen inferior, en DIP.
const PAD_BOTTOM: f32 = 6.0;
/// Radio de la fila resaltada, en DIP.
const ROW_RADIUS: f32 = 6.0;
/// Centro horizontal del ícono dentro de la fila, en DIP.
const ICON_CENTER_X: f32 = 20.0;
/// Inicio del texto de la fila, en DIP.
const TEXT_X: f32 = 40.0;

/// Tiempo desde que aparece el panel durante el cual sus clics no cuentan.
pub(crate) const CLICK_GRACE: std::time::Duration = std::time::Duration::from_millis(500);

/// Un clic que empieza `since_open` después de mostrar el panel puede elegir una fila.
pub(crate) fn accepts_click(since_open: std::time::Duration) -> bool {
    since_open >= CLICK_GRACE
}

/// Rectángulo del campo de una página, en píxeles del cliente de la ventana: `field` viene
/// relativo a la esquina de la vista `content` y se recorta a ella (una página no puede
/// anclar el panel fuera de su vista). `None` si no queda nada dentro.
pub(crate) fn field_in_client(content: Rect, field: Rect) -> Option<Rect> {
    let left = i64::from(content.x) + i64::from(field.x.max(0));
    let top = i64::from(content.y) + i64::from(field.y.max(0));
    let right = (i64::from(content.x) + i64::from(field.x) + i64::from(field.width.max(0)))
        .min(i64::from(content.x) + i64::from(content.width));
    let bottom = (i64::from(content.y) + i64::from(field.y) + i64::from(field.height.max(0)))
        .min(i64::from(content.y) + i64::from(content.height));
    if right <= left || bottom <= top {
        return None;
    }
    Some(Rect {
        x: left as i32,
        y: top as i32,
        width: (right - left) as i32,
        height: (bottom - top) as i32,
    })
}

/// Filas que se muestran de verdad (de cero a [`MAX_ROWS`]).
pub(crate) fn shown_rows(rows: usize) -> usize {
    rows.min(MAX_ROWS)
}

/// Ancho del panel en DIP: el del campo, entre [`MIN_WIDTH`] y [`MAX_WIDTH`].
pub(crate) fn width_for(field_width: f32) -> f32 {
    if field_width.is_nan() {
        return MIN_WIDTH;
    }
    field_width.clamp(MIN_WIDTH, MAX_WIDTH)
}

/// Alto de las filas del panel: todas iguales, de dos renglones si alguna lleva detalle.
pub(crate) fn row_height(panel: &FieldPanel) -> f32 {
    let tall = panel
        .rows
        .iter()
        .take(MAX_ROWS)
        .any(|row| !row.detail.is_empty());
    if tall { TALL_ROW_HEIGHT } else { ROW_HEIGHT }
}

/// Alto del panel en DIP con `rows` filas de `row` de alto.
pub(crate) fn height(rows: usize, row: f32) -> f32 {
    TITLE_HEIGHT + shown_rows(rows) as f32 * row + PAD_BOTTOM
}

/// Zona del título, en DIP desde la esquina superior izquierda del panel.
pub(crate) fn title_rect(width: f32) -> RectF {
    RectF::new(
        PAD + 8.0,
        0.0,
        (width - 2.0 * PAD - 16.0).max(0.0),
        TITLE_HEIGHT,
    )
}

/// Zona de la fila `index`, en DIP desde la esquina superior izquierda del panel. Dibujo y clic
/// usan esta misma función.
pub(crate) fn row_rect(index: usize, width: f32, row: f32) -> RectF {
    RectF::new(
        PAD,
        TITLE_HEIGHT + index as f32 * row,
        (width - 2.0 * PAD).max(0.0),
        row,
    )
}

/// Fila elegible bajo el punto (en DIP, dentro del panel). `selectable[i]` dice si la fila `i`
/// se puede elegir; una informativa no responde al puntero.
pub(crate) fn hit(x: f32, y: f32, width: f32, row: f32, selectable: &[bool]) -> Option<usize> {
    (0..shown_rows(selectable.len()))
        .find(|&i| row_rect(i, width, row).contains(x, y))
        .filter(|&i| selectable[i])
}

/// Posición del panel en DIP dentro del cliente: bajo el campo, alineado a su izquierda y con
/// [`GAP`] de separación; si no cabe hasta el borde inferior de `content`, encima del campo.
/// Nunca se sale de `content` por la derecha ni por arriba.
pub(crate) fn place(field: RectF, content: RectF, width: f32, height: f32) -> (f32, f32) {
    let max_x = (content.right() - width).max(content.x);
    let x = field.x.min(max_x).max(content.x);
    let below = field.bottom() + GAP;
    let y = if below + height <= content.bottom() {
        below
    } else {
        let above = field.y - GAP - height;
        if above >= content.y {
            above
        } else {
            // No cabe ni arriba ni abajo: pegado al borde inferior sin subir sobre la barra.
            (content.bottom() - height).max(content.y)
        }
    };
    (x, y)
}

/// Qué fila puede elegirse: habilitada y con un `command` mayor que cero.
pub(crate) fn selectable(panel: &FieldPanel) -> Vec<bool> {
    panel
        .rows
        .iter()
        .take(MAX_ROWS)
        .map(|row| row.enabled && row.command > 0)
        .collect()
}

fn icon_for(icon: FieldIcon) -> Icon {
    match icon {
        FieldIcon::Key => Icon::Key,
        FieldIcon::Lock => Icon::Lock,
        FieldIcon::Clock => Icon::Clock,
        FieldIcon::Globe => Icon::Globe,
    }
}

/// Estado visual de las filas en un cuadro.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub hover: Option<usize>,
    pub pressed: Option<usize>,
}

/// Crea la ventana emergente, oculta, con `owner` como dueña.
pub(crate) fn create_window(owner: HWND, proc: WNDPROC) -> Option<HWND> {
    permission_panel::create_popup(owner, proc, CLASS)
}

/// Dibujo del panel sobre su ventana.
pub(crate) struct PanelRenderer {
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    icons: IconSet,
    title: IDWriteTextFormat,
    row: IDWriteTextFormat,
    /// Nombre de una fila de dos renglones.
    name: IDWriteTextFormat,
    /// Segundo renglón.
    detail: IDWriteTextFormat,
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
                        size: 12.0,
                        ..base
                    },
                )?,
                row: text_format(&dwrite, &sans, base)?,
                name: text_format(
                    &dwrite,
                    &sans,
                    Style {
                        weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        ..base
                    },
                )?,
                detail: text_format(&dwrite, &sans, Style { size: 12.0, ..base })?,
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
            radiusX: ROW_RADIUS,
            radiusY: ROW_RADIUS,
        };
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(hex));
            self.target.FillRoundedRectangle(&rounded, &self.brush);
        }
    }

    /// Dibuja el panel de `width` DIP. Devuelve el error de `EndDraw`; con
    /// `D2DERR_RECREATE_TARGET` quien llama suelta el dibujo y lo recrea.
    pub(crate) fn draw(
        &self,
        panel: &FieldPanel,
        width: f32,
        look: Look,
        theme: Theme,
    ) -> Result<()> {
        let pal = theme.palette();
        let rt: ID2D1RenderTarget = windows::core::Interface::cast(&self.target)?;
        let can = selectable(panel);
        // SAFETY: llamada sin punteros sobre un destino válido.
        let size = unsafe { self.target.GetSize() };
        // SAFETY: destino válido; BeginDraw y EndDraw se emparejan en esta función.
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&rgb(pal.field)));
        }
        // Borde de 1 px alrededor del panel.
        // SAFETY: destino y pincel válidos entre BeginDraw y EndDraw.
        unsafe {
            self.brush.SetColor(&rgb(pal.divider));
            self.target.DrawRectangle(
                &d2d(RectF::new(0.0, 0.0, size.width, size.height).inflate(-0.5)),
                &self.brush,
                1.0,
                None,
            );
        }
        self.text(&panel.title, &self.title, title_rect(width), pal.muted);

        let tall = row_height(panel);
        for (i, row) in panel.rows.iter().take(MAX_ROWS).enumerate() {
            let rect = row_rect(i, width, tall);
            let live = can[i];
            if live {
                if look.pressed == Some(i) && look.hover == Some(i) {
                    self.fill(rect, pal.pressed);
                } else if look.hover == Some(i) {
                    self.fill(rect, pal.hover);
                }
            }
            let ink = if live { pal.text } else { pal.muted };
            // SAFETY: llamada sin punteros sobre un destino válido.
            unsafe {
                self.brush
                    .SetColor(&rgb(if live { pal.accent } else { pal.muted }))
            };
            self.icons.draw(
                &rt,
                &self.brush,
                icon_for(row.icon),
                (rect.x + ICON_CENTER_X, rect.y + rect.height / 2.0),
                0.0,
            );
            let label = RectF::new(
                rect.x + TEXT_X,
                rect.y,
                (rect.width - TEXT_X - PAD).max(0.0),
                rect.height,
            );
            if row.detail.is_empty() {
                let format = if tall > ROW_HEIGHT && live {
                    &self.name
                } else {
                    &self.row
                };
                self.text(&row.label, format, label, ink);
            } else {
                // Nombre arriba y detalle abajo, centrados juntos en la fila.
                let top = rect.y + (rect.height - 2.0 * LINE_HEIGHT) / 2.0;
                let line = |n: f32| RectF {
                    y: top + n * LINE_HEIGHT,
                    height: LINE_HEIGHT,
                    ..label
                };
                self.text(&row.label, &self.name, line(0.0), ink);
                self.text(&row.detail, &self.detail, line(1.0), pal.muted);
            }
        }
        // SAFETY: empareja el BeginDraw de arriba.
        unsafe { self.target.EndDraw(None, None) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FieldRow;

    fn r(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn zones_fit_inside_the_panel_without_overlaps() {
        for (rows, tall) in (1..=MAX_ROWS).flat_map(|n| [(n, ROW_HEIGHT), (n, TALL_ROW_HEIGHT)]) {
            for width in [MIN_WIDTH, 300.0, MAX_WIDTH] {
                let h = height(rows, tall);
                let mut zones = vec![title_rect(width)];
                zones.extend((0..rows).map(|i| row_rect(i, width, tall)));
                for (i, a) in zones.iter().enumerate() {
                    assert!(
                        a.x >= 0.0 && a.right() <= width && a.y >= 0.0 && a.bottom() <= h,
                        "zona {i} fuera del panel con {rows} filas y {width} de ancho"
                    );
                    for b in &zones[i + 1..] {
                        assert!(!a.intersects(*b), "las zonas se pisan: {a:?} y {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn height_grows_one_row_per_row_and_is_capped() {
        assert_eq!(height(2, 36.0) - height(1, 36.0), 36.0);
        assert_eq!(height(MAX_ROWS, 48.0), height(MAX_ROWS + 5, 48.0));
        let row = |detail: &str| FieldRow {
            label: "Caja".into(),
            detail: detail.into(),
            icon: FieldIcon::Key,
            command: 1,
            enabled: true,
        };
        let panel = |rows| FieldPanel {
            title: "t".into(),
            rows,
        };
        assert_eq!(row_height(&panel(vec![row("")])), ROW_HEIGHT);
        assert_eq!(
            row_height(&panel(vec![row(""), row("ana")])),
            TALL_ROW_HEIGHT
        );
    }

    #[test]
    fn width_follows_the_field_within_limits() {
        assert_eq!(width_for(100.0), MIN_WIDTH);
        assert_eq!(width_for(300.0), 300.0);
        assert_eq!(width_for(900.0), MAX_WIDTH);
        assert_eq!(width_for(f32::NAN), MIN_WIDTH);
    }

    #[test]
    fn the_panel_opens_below_the_field_aligned_to_its_left() {
        let content = RectF::new(0.0, 100.0, 800.0, 600.0);
        let field = RectF::new(50.0, 140.0, 300.0, 30.0);
        let (x, y) = place(field, content, 300.0, height(3, ROW_HEIGHT));
        assert_eq!(x, 50.0);
        assert_eq!(y, field.bottom() + GAP);
    }

    #[test]
    fn the_panel_opens_above_when_it_does_not_fit_below() {
        let content = RectF::new(0.0, 100.0, 800.0, 600.0);
        let field = RectF::new(50.0, 640.0, 300.0, 30.0);
        let h = height(3, ROW_HEIGHT);
        let (_, y) = place(field, content, 300.0, h);
        assert_eq!(y, field.y - GAP - h);
        assert!(y >= content.y);
    }

    #[test]
    fn the_panel_touching_the_bottom_edge_still_goes_below() {
        let content = RectF::new(0.0, 100.0, 800.0, 600.0);
        let h = height(2, ROW_HEIGHT);
        // Cabe justo: el borde inferior del panel coincide con el de la vista.
        let field = RectF::new(0.0, content.bottom() - h - GAP - 30.0, 300.0, 30.0);
        let (_, y) = place(field, content, 300.0, h);
        assert_eq!(y + h, content.bottom());
        // Un píxel más abajo ya no cabe.
        let field = RectF::new(0.0, field.y + 1.0, 300.0, 30.0);
        let (_, y) = place(field, content, 300.0, h);
        assert_eq!(y, field.y - GAP - h);
    }

    #[test]
    fn the_panel_never_leaves_the_view_by_the_right_or_the_top() {
        let content = RectF::new(0.0, 100.0, 800.0, 600.0);
        // Campo pegado a la derecha: el panel se corre a la izquierda.
        let (x, _) = place(
            RectF::new(700.0, 140.0, 100.0, 30.0),
            content,
            300.0,
            height(2, ROW_HEIGHT),
        );
        assert_eq!(x, 500.0);
        // Sin sitio arriba ni abajo (vista baja): se queda dentro, sin subir sobre la barra.
        let low = RectF::new(0.0, 100.0, 800.0, 120.0);
        let (_, y) = place(
            RectF::new(10.0, 150.0, 200.0, 30.0),
            low,
            300.0,
            height(7, ROW_HEIGHT),
        );
        assert!(y >= low.y);
        // Panel más ancho que la vista: queda en su borde izquierdo.
        let narrow = RectF::new(10.0, 100.0, 200.0, 600.0);
        let (x, _) = place(
            RectF::new(50.0, 140.0, 100.0, 30.0),
            narrow,
            300.0,
            height(1, ROW_HEIGHT),
        );
        assert_eq!(x, narrow.x);
    }

    #[test]
    fn early_clicks_do_not_count() {
        assert!(!accepts_click(std::time::Duration::from_millis(0)));
        assert!(!accepts_click(std::time::Duration::from_millis(499)));
        assert!(accepts_click(CLICK_GRACE));
        assert!(accepts_click(std::time::Duration::from_secs(3)));
    }

    #[test]
    fn informative_rows_are_not_hit() {
        let width = 300.0;
        let can = [true, false, true];
        for (i, expected) in [Some(0), None, Some(2)].into_iter().enumerate() {
            let rect = row_rect(i, width, ROW_HEIGHT);
            assert_eq!(
                hit(rect.x + 1.0, rect.y + 1.0, width, ROW_HEIGHT, &can),
                expected
            );
        }
        // El título y fuera del panel no son filas.
        assert_eq!(hit(10.0, 5.0, width, ROW_HEIGHT, &can), None);
        assert_eq!(hit(-5.0, -5.0, width, ROW_HEIGHT, &can), None);
        // Las filas más allá del máximo no existen.
        let many = [true; MAX_ROWS + 2];
        let past = row_rect(MAX_ROWS, width, ROW_HEIGHT);
        assert_eq!(
            hit(past.x + 1.0, past.y + 1.0, width, ROW_HEIGHT, &many),
            None
        );
    }

    #[test]
    fn a_row_needs_to_be_enabled_and_have_a_command_to_be_chosen() {
        let row = |command, enabled| FieldRow {
            label: "x".into(),
            detail: String::new(),
            icon: FieldIcon::Key,
            command,
            enabled,
        };
        let panel = FieldPanel {
            title: "t".into(),
            rows: vec![row(1, true), row(2, false), row(0, true)],
        };
        assert_eq!(selectable(&panel), vec![true, false, false]);
    }

    #[test]
    fn field_anchor_is_shifted_and_clipped_to_the_page_view() {
        let view = r(0, 100, 800, 600);
        // Dentro: solo se desplaza al origen de la vista.
        assert_eq!(
            field_in_client(view, r(50, 40, 200, 30)),
            Some(r(50, 140, 200, 30))
        );
        // Asoma por la derecha y por abajo: se recorta.
        assert_eq!(
            field_in_client(view, r(700, 580, 300, 100)),
            Some(r(700, 680, 100, 20))
        );
        // Asoma por arriba y por la izquierda: se recorta (no sube sobre la barra).
        assert_eq!(
            field_in_client(view, r(-20, -10, 100, 50)),
            Some(r(0, 100, 80, 40))
        );
        // Fuera por completo, vacío o con medidas locas: nada.
        assert_eq!(field_in_client(view, r(900, 10, 50, 20)), None);
        assert_eq!(field_in_client(view, r(10, 700, 50, 20)), None);
        assert_eq!(field_in_client(view, r(-200, 10, 50, 20)), None);
        assert_eq!(field_in_client(view, r(10, 10, 0, 20)), None);
        assert_eq!(field_in_client(view, r(10, 10, -5, 20)), None);
        assert_eq!(
            field_in_client(view, r(i32::MAX, i32::MAX, i32::MAX, i32::MAX)),
            None
        );
        assert_eq!(
            field_in_client(view, r(i32::MIN, i32::MIN, i32::MAX, i32::MAX)),
            None
        );
        assert_eq!(
            field_in_client(view, r(0, 0, i32::MAX, i32::MAX)),
            Some(r(0, 100, 800, 600))
        );
    }
}

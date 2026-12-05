//! Avatar de cada contexto: un círculo de su color con un dibujo geométrico propio encima, en
//! tonos del mismo color (sin degradados). El dibujo sale del crate `ferrav` a partir de una
//! semilla fija por contexto: el mismo contexto se ve igual siempre y dos contextos casi nunca
//! se parecen. `ferrav` solo entrega figuras (polígonos y círculos); aquí se dibujan con
//! Direct2D, nítidas a cualquier escala.

use std::rc::Rc;

use ferrav::{Avatar, ColorOptions, Geometry};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED},
        D2D1_ELLIPSE, ID2D1RenderTarget, ID2D1SolidColorBrush,
    },
    core::Result,
};

use crate::{paint::avatar_ink, theme::lerp_color};

/// Lado, en unidades de `ferrav`, del cuadrado donde se arma el dibujo (se normaliza a 0..1).
const ART_SIZE: u32 = 120;
/// Margen del dibujo dentro del cuadrado. Con 0,15 la cuadrícula cabe entera en el círculo:
/// su esquina queda a 0,35·√2 ≈ 0,495 del centro.
const ART_PADDING: f32 = 0.15;
/// Cuánto se acerca cada figura al color de tinta (blanco o navy profundo): de lo más tenue a
/// lo más marcado.
const TONE_MIN: f32 = 0.22;
const TONE_MAX: f32 = 0.72;

/// Una figura del dibujo en el cuadrado 0..1.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Figure {
    Polygon(Vec<(f32, f32)>),
    Circle { cx: f32, cy: f32, r: f32 },
}

/// Dibujo de un avatar: figuras en orden, cada una con su tono (0 tenue, 1 marcado).
#[derive(Debug, Clone, PartialEq)]
pub struct AvatarArt {
    figures: Vec<(Figure, f32)>,
}

impl AvatarArt {
    /// Dibujo del contexto con semilla `seed`.
    pub fn for_seed(seed: u64) -> Rc<Self> {
        // Todo en grises: `ferrav` decide la forma y la intensidad; el color es el del contexto.
        let colors = ColorOptions {
            hues: vec![0.0],
            saturation: 0.0,
            lightness: (0.3, 0.7),
            grayscale_saturation: 0.0,
            grayscale_lightness: (0.15, 0.85),
        };
        let built = Avatar::builder()
            .seed(seed)
            .size(ART_SIZE)
            .padding(ART_PADDING)
            .colors(colors)
            .build();
        let Ok(avatar) = built else {
            // Los valores de arriba son fijos y válidos; si una versión futura los rechazara,
            // queda el círculo liso.
            return Rc::new(Self {
                figures: Vec::new(),
            });
        };
        let size = ART_SIZE as f32;
        let figures = avatar
            .scene()
            .shapes
            .iter()
            .filter_map(|shape| {
                let figure = match &shape.geometry {
                    Geometry::Polygon(points) => {
                        Figure::Polygon(points.iter().map(|p| (p.x / size, p.y / size)).collect())
                    }
                    Geometry::Circle { center, radius } => Figure::Circle {
                        cx: center.x / size,
                        cy: center.y / size,
                        r: radius / size,
                    },
                    _ => return None,
                };
                // Más oscuro en `ferrav`, más marcado aquí.
                let tone = 1.0 - f32::from(shape.fill.r) / 255.0;
                Some((figure, tone))
            })
            .collect();
        Rc::new(Self { figures })
    }
}

/// Semilla del avatar de `key` (el identificador de una persona o de un contexto): la misma
/// clave da siempre el mismo dibujo.
pub fn avatar_seed(key: &str) -> u64 {
    // FNV-1a de 64 bits sobre la clave, con un prefijo propio.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in b"tecnonav-avatar:".iter().chain(key.as_bytes()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn rgb(hex: u32) -> D2D1_COLOR_F {
    let ch = |shift: u32| ((hex >> shift) & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F {
        r: ch(16),
        g: ch(8),
        b: ch(0),
        a: 1.0,
    }
}

/// Dibuja el avatar en el círculo de centro (`cx`, `cy`) y radio `radius`, con fondo `base`
/// (color `0xRRGGBB` ya ajustado al tema) y el borde fino `border`. Va entre `BeginDraw` y
/// `EndDraw` de `target`.
pub(crate) fn draw(
    target: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    radius: f32,
    base: u32,
    border: u32,
    art: &AvatarArt,
) -> Result<()> {
    let ink = avatar_ink(base);
    let side = radius * 2.0;
    let (left, top) = (cx - radius, cy - radius);
    let map = |(x, y): (f32, f32)| {
        let mut p = D2D1_ELLIPSE::default().point;
        p.X = left + x * side;
        p.Y = top + y * side;
        p
    };
    // SAFETY: destino válido entre BeginDraw y EndDraw; el pincel, la fábrica y las geometrías
    // son objetos COM propios que viven durante cada llamada.
    unsafe {
        let brush: ID2D1SolidColorBrush = target.CreateSolidColorBrush(&rgb(base), None)?;
        let mut circle = D2D1_ELLIPSE {
            point: map((0.5, 0.5)),
            radiusX: radius,
            radiusY: radius,
        };
        target.FillEllipse(&circle, &brush);
        let factory = target.GetFactory()?;
        for (figure, tone) in &art.figures {
            let amount = TONE_MIN + (TONE_MAX - TONE_MIN) * tone.clamp(0.0, 1.0);
            brush.SetColor(&rgb(lerp_color(base, ink, amount)));
            match figure {
                Figure::Polygon(points) => {
                    let Some((&first, rest)) = points.split_first() else {
                        continue;
                    };
                    let path = factory.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    sink.BeginFigure(map(first), D2D1_FIGURE_BEGIN_FILLED);
                    let rest: Vec<_> = rest.iter().map(|&p| map(p)).collect();
                    sink.AddLines(&rest);
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    target.FillGeometry(&path, &brush, None);
                }
                Figure::Circle { cx, cy, r } => {
                    let dot = D2D1_ELLIPSE {
                        point: map((*cx, *cy)),
                        radiusX: r * side,
                        radiusY: r * side,
                    };
                    target.FillEllipse(&dot, &brush);
                }
            }
        }
        brush.SetColor(&rgb(border));
        circle.radiusX = radius - 0.5;
        circle.radiusY = radius - 0.5;
        target.DrawEllipse(&circle, &brush, 1.0, None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_context_same_drawing_and_different_contexts_differ() {
        let a = AvatarArt::for_seed(avatar_seed("persona/1"));
        assert_eq!(a, AvatarArt::for_seed(avatar_seed("persona/1")));
        assert!(!a.figures.is_empty());
        let others: Vec<_> = (2..12)
            .map(|id| AvatarArt::for_seed(avatar_seed(&format!("persona/{id}"))))
            .collect();
        assert!(others.iter().all(|other| *other != a));
    }

    #[test]
    fn the_drawing_fits_inside_the_circle() {
        for id in 0..50 {
            let art = AvatarArt::for_seed(avatar_seed(&format!("c{id}")));
            for (figure, tone) in &art.figures {
                assert!((0.0..=1.0).contains(tone));
                let inside = |(x, y): (f32, f32)| {
                    ((x - 0.5).powi(2) + (y - 0.5).powi(2)).sqrt() <= 0.5 + 1e-3
                };
                match figure {
                    Figure::Polygon(points) => assert!(points.iter().all(|&p| inside(p))),
                    Figure::Circle { cx, cy, r } => {
                        assert!(inside((*cx, *cy)) && *r > 0.0 && *r < 0.5);
                    }
                }
            }
        }
    }
}

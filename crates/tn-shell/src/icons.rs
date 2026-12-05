//! Íconos de línea al estilo Lucide, dibujados con geometría Direct2D (sin fuentes de íconos).
//!
//! Cada ícono se define en una cuadrícula de 24 unidades con trazo redondeado y se escala
//! para que su extensión visible coincida con el tamaño pedido por el diseño.

/// Punto de Direct2D. El tipo viene de `windows_numerics` (no reexportado), así que se obtiene
/// de un valor por defecto sin nombrarlo.
macro_rules! point {
    ($x:expr, $y:expr) => {{
        let mut p = ::windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE::default().point;
        p.X = $x;
        p.Y = $y;
        p
    }};
}

use windows::{
    Win32::Graphics::Direct2D::{
        Common::{
            D2D_RECT_F, D2D_SIZE_F, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED,
            D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
        },
        D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
        D2D1_LINE_JOIN_ROUND, D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
        D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, ID2D1Brush, ID2D1Factory, ID2D1Geometry,
        ID2D1PathGeometry, ID2D1RenderTarget, ID2D1StrokeStyle,
    },
    core::{Interface, Result},
};

/// Grosor del trazo, en DIP reales.
pub const STROKE_WIDTH: f32 = 1.75;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Plus,
    Moon,
    Sun,
    /// Escudo activo.
    Shield,
    /// Escudo en pausa en este sitio: el escudo cruzado.
    ShieldOff,
    /// Video flotante: pantalla con un recuadro en la esquina.
    PictureInPicture,
    /// Candado: persona con clave en el selector.
    Lock,
    /// Bocina con ondas: la pestaña suena.
    Speaker,
    /// Bocina tachada: la pestaña está silenciada.
    SpeakerOff,
    /// Estrella de la barra de direcciones: guardar la página en los marcadores.
    Star,
    /// Lupa: buscar lo escrito (lista de sugerencias).
    Search,
    /// Reloj: página del historial (lista de sugerencias).
    Clock,
    /// Globo: ir a la dirección escrita (lista de sugerencias).
    Globe,
    /// Llave: gestor de contraseñas en el campo de dirección.
    Key,
    /// Flecha hacia una bandeja: botón de descargas de la barra de herramientas.
    Download,
    /// Tres puntos en línea: botón del menú principal.
    Dots,
    /// Carpeta (panel de descargas).
    Folder,
    /// Hoja con la esquina doblada: archivo sin extensión conocida.
    File,
    /// Dos barras: pausar una descarga.
    Pause,
    /// Triángulo: reanudar una descarga.
    Play,
    /// Ventana con su barra de título: abrir otra ventana (menú principal).
    Window,
    /// Flecha que gira hacia atrás: reabrir la pestaña cerrada (menú principal).
    RotateBack,
    /// Impresora (menú principal).
    Printer,
    /// Engranaje de seis dientes: ajustes (menú principal).
    Gear,
    /// Signo de pregunta en un círculo: ayuda y atajos (menú principal).
    Help,
}

impl Icon {
    const ALL: [Icon; 29] = [
        Icon::Back,
        Icon::Forward,
        Icon::Reload,
        Icon::Close,
        Icon::Plus,
        Icon::Moon,
        Icon::Sun,
        Icon::Shield,
        Icon::ShieldOff,
        Icon::PictureInPicture,
        Icon::Lock,
        Icon::Speaker,
        Icon::SpeakerOff,
        Icon::Star,
        Icon::Search,
        Icon::Clock,
        Icon::Globe,
        Icon::Key,
        Icon::Download,
        Icon::Dots,
        Icon::Folder,
        Icon::File,
        Icon::Pause,
        Icon::Play,
        Icon::Window,
        Icon::RotateBack,
        Icon::Printer,
        Icon::Gear,
        Icon::Help,
    ];

    fn index(self) -> usize {
        match self {
            Icon::Back => 0,
            Icon::Forward => 1,
            Icon::Reload => 2,
            Icon::Close => 3,
            Icon::Plus => 4,
            Icon::Moon => 5,
            Icon::Sun => 6,
            Icon::Shield => 7,
            Icon::ShieldOff => 8,
            Icon::PictureInPicture => 9,
            Icon::Lock => 10,
            Icon::Speaker => 11,
            Icon::SpeakerOff => 12,
            Icon::Star => 13,
            Icon::Search => 14,
            Icon::Clock => 15,
            Icon::Globe => 16,
            Icon::Key => 17,
            Icon::Download => 18,
            Icon::Dots => 19,
            Icon::Folder => 20,
            Icon::File => 21,
            Icon::Pause => 22,
            Icon::Play => 23,
            Icon::Window => 24,
            Icon::RotateBack => 25,
            Icon::Printer => 26,
            Icon::Gear => 27,
            Icon::Help => 28,
        }
    }

    /// Extensión visible del ícono dentro de la cuadrícula de 24.
    fn extent(self) -> f32 {
        match self {
            Icon::Back | Icon::Forward | Icon::Plus => 14.0,
            Icon::Reload => 18.0,
            Icon::Close => 12.0,
            Icon::Moon => 18.0,
            Icon::Sun => 20.0,
            Icon::Shield
            | Icon::ShieldOff
            | Icon::PictureInPicture
            | Icon::Lock
            | Icon::Speaker
            | Icon::SpeakerOff
            | Icon::Star
            | Icon::Clock
            | Icon::Key
            | Icon::Download
            | Icon::Dots
            | Icon::Globe => 20.0,
            Icon::Search => 18.0,
            Icon::Folder | Icon::File => 20.0,
            Icon::Pause => 16.0,
            Icon::Play => 18.0,
            Icon::Window | Icon::Printer | Icon::Gear | Icon::Help => 20.0,
            Icon::RotateBack => 18.0,
        }
    }
}

/// Segmento de una figura abierta.
#[derive(Clone, Copy)]
enum Seg {
    Line(f32, f32),
    /// Curva cúbica: dos puntos de control y el destino.
    Curve([f32; 6]),
    /// Arco circular de radio `r`.
    Arc {
        to: (f32, f32),
        r: f32,
        large: bool,
        clockwise: bool,
    },
}

/// Una figura: punto inicial, segmentos y si se cierra.
type Figure = ((f32, f32), Vec<Seg>, bool);

/// Figuras de cada ícono (cuadrícula de 24, como Lucide).
/// Círculo completo de centro `(cx, cy)` y radio `r`, como dos medios arcos.
fn circle(cx: f32, cy: f32, r: f32) -> Figure {
    let half = |to: (f32, f32)| Seg::Arc {
        to,
        r,
        large: false,
        clockwise: true,
    };
    (
        (cx + r, cy),
        vec![half((cx - r, cy)), half((cx + r, cy))],
        true,
    )
}

/// Rectángulo de esquinas redondeadas de radio `r`, recorrido en sentido horario.
fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Figure {
    let corner = |to: (f32, f32)| Seg::Arc {
        to,
        r,
        large: false,
        clockwise: true,
    };
    (
        (x + r, y),
        vec![
            Seg::Line(x + w - r, y),
            corner((x + w, y + r)),
            Seg::Line(x + w, y + h - r),
            corner((x + w - r, y + h)),
            Seg::Line(x + r, y + h),
            corner((x, y + h - r)),
            Seg::Line(x, y + r),
            corner((x + r, y)),
        ],
        true,
    )
}

/// Engranaje de seis dientes con la punta de radio 10 y el pie de radio 7,6, centrado en
/// (12, 12) y con un diente arriba. Los huecos quedan abiertos aun con el trazo a 16 DIP.
fn gear_outline() -> Figure {
    const TEETH: usize = 6;
    const TIP: f32 = 10.0;
    const ROOT: f32 = 7.6;
    // Medio ancho del diente en grados, en el pie y en la punta.
    const ROOT_HALF: f32 = 13.0;
    const TIP_HALF: f32 = 8.0;
    let at = |deg: f32, r: f32| {
        let (sin, cos) = deg.to_radians().sin_cos();
        (12.0 + r * cos, 12.0 + r * sin)
    };
    let arc = |to: (f32, f32), r: f32| Seg::Arc {
        to,
        r,
        large: false,
        clockwise: true,
    };
    let first = -90.0;
    let mut segs = Vec::with_capacity(TEETH * 4);
    for k in 0..TEETH {
        let center = first + 360.0 / TEETH as f32 * k as f32;
        let tip_start = at(center - TIP_HALF, TIP);
        segs.push(Seg::Line(tip_start.0, tip_start.1));
        segs.push(arc(at(center + TIP_HALF, TIP), TIP));
        let root_end = at(center + ROOT_HALF, ROOT);
        segs.push(Seg::Line(root_end.0, root_end.1));
        let next = center + 360.0 / TEETH as f32;
        segs.push(arc(at(next - ROOT_HALF, ROOT), ROOT));
    }
    (at(first - ROOT_HALF, ROOT), segs, true)
}

fn figures(icon: Icon) -> Vec<Figure> {
    use Seg::{Arc, Curve, Line};
    match icon {
        // "app-window" de Lucide: la ventana y la línea bajo su barra de título.
        Icon::Window => vec![
            rounded_rect(2.0, 4.0, 20.0, 16.0, 2.0),
            ((2.0, 9.0), vec![Line(22.0, 9.0)], false),
        ],
        // "rotate-ccw" de Lucide: casi una vuelta hacia atrás y la punta de la flecha.
        Icon::RotateBack => vec![
            (
                (3.0, 12.0),
                vec![
                    Arc {
                        to: (12.0, 3.0),
                        r: 9.0,
                        large: true,
                        clockwise: false,
                    },
                    Arc {
                        to: (5.26, 5.74),
                        r: 9.75,
                        large: false,
                        clockwise: false,
                    },
                    Line(3.0, 8.0),
                ],
                false,
            ),
            ((3.0, 3.0), vec![Line(3.0, 8.0), Line(8.0, 8.0)], false),
        ],
        // "printer" de Lucide: cuerpo, bandeja de papel arriba y hoja que sale abajo.
        Icon::Printer => {
            let corner = |to: (f32, f32), r: f32| Arc {
                to,
                r,
                large: false,
                clockwise: true,
            };
            vec![
                (
                    (6.0, 18.0),
                    vec![
                        Line(4.0, 18.0),
                        corner((2.0, 16.0), 2.0),
                        Line(2.0, 11.0),
                        corner((4.0, 9.0), 2.0),
                        Line(20.0, 9.0),
                        corner((22.0, 11.0), 2.0),
                        Line(22.0, 16.0),
                        corner((20.0, 18.0), 2.0),
                        Line(18.0, 18.0),
                    ],
                    false,
                ),
                (
                    (6.0, 9.0),
                    vec![
                        Line(6.0, 3.0),
                        corner((7.0, 2.0), 1.0),
                        Line(17.0, 2.0),
                        corner((18.0, 3.0), 1.0),
                        Line(18.0, 9.0),
                    ],
                    false,
                ),
                rounded_rect(6.0, 14.0, 12.0, 8.0, 1.0),
            ]
        }
        Icon::Gear => vec![gear_outline(), circle(12.0, 12.0, 3.0)],
        // "circle-help" de Lucide: círculo, la curva de la pregunta y el punto.
        Icon::Help => vec![
            circle(12.0, 12.0, 10.0),
            (
                (9.09, 9.0),
                vec![
                    Arc {
                        to: (14.92, 10.0),
                        r: 3.0,
                        large: false,
                        clockwise: true,
                    },
                    Curve([14.92, 12.0, 11.92, 13.0, 11.92, 13.0]),
                ],
                false,
            ),
            ((12.0, 17.0), vec![Line(12.01, 17.0)], false),
        ],
        // Lupa de Lucide: círculo de radio 8 en (11, 11) y el mango.
        Icon::Search => vec![
            circle(11.0, 11.0, 8.0),
            ((21.0, 21.0), vec![Line(16.65, 16.65)], false),
        ],
        // Reloj de Lucide: círculo de radio 10 y las agujas.
        Icon::Clock => vec![
            circle(12.0, 12.0, 10.0),
            ((12.0, 6.0), vec![Line(12.0, 12.0), Line(16.0, 14.0)], false),
        ],
        // Globo de Lucide: círculo, meridiano y ecuador.
        Icon::Globe => vec![
            circle(12.0, 12.0, 10.0),
            (
                (12.0, 2.0),
                vec![
                    Arc {
                        to: (12.0, 22.0),
                        r: 14.5,
                        large: false,
                        clockwise: false,
                    },
                    Arc {
                        to: (12.0, 2.0),
                        r: 14.5,
                        large: false,
                        clockwise: false,
                    },
                ],
                true,
            ),
            ((2.0, 12.0), vec![Line(22.0, 12.0)], false),
        ],
        // Llave de Lucide: anillo de radio 5,5 en (7,5; 15,5), el cuerpo diagonal y los dientes.
        Icon::Dots => vec![
            circle(5.0, 12.0, 1.0),
            circle(12.0, 12.0, 1.0),
            circle(19.0, 12.0, 1.0),
        ],
        Icon::Key => vec![
            circle(7.5, 15.5, 5.5),
            ((21.0, 2.0), vec![Line(11.4, 11.6)], false),
            (
                (15.5, 7.5),
                vec![Line(18.5, 10.5), Line(22.0, 7.0), Line(19.0, 4.0)],
                false,
            ),
        ],
        // "folder" de Lucide: cuerpo con esquinas de radio 2 y la pestaña arriba a la izquierda.
        Icon::Folder => {
            let corner = |to: (f32, f32)| Arc {
                to,
                r: 2.0,
                large: false,
                clockwise: false,
            };
            vec![(
                (20.0, 20.0),
                vec![
                    corner((22.0, 18.0)),
                    Line(22.0, 8.0),
                    corner((20.0, 6.0)),
                    Line(12.1, 6.0),
                    Curve([11.43, 6.0, 10.8, 5.66, 10.41, 5.1]),
                    Line(9.6, 3.9),
                    Curve([9.23, 3.34, 8.6, 3.0, 7.93, 3.0]),
                    Line(4.0, 3.0),
                    corner((2.0, 5.0)),
                    Line(2.0, 18.0),
                    corner((4.0, 20.0)),
                ],
                true,
            )]
        }
        // "file" de Lucide: hoja con la esquina superior derecha doblada.
        Icon::File => {
            let corner = |to: (f32, f32)| Arc {
                to,
                r: 2.0,
                large: false,
                clockwise: false,
            };
            vec![
                (
                    (15.0, 2.0),
                    vec![
                        Line(6.0, 2.0),
                        corner((4.0, 4.0)),
                        Line(4.0, 20.0),
                        corner((6.0, 22.0)),
                        Line(18.0, 22.0),
                        corner((20.0, 20.0)),
                        Line(20.0, 7.0),
                    ],
                    true,
                ),
                (
                    (14.0, 2.0),
                    vec![Line(14.0, 6.0), corner((16.0, 8.0)), Line(20.0, 8.0)],
                    false,
                ),
            ]
        }
        Icon::Pause => vec![
            ((8.0, 4.0), vec![Line(8.0, 20.0)], false),
            ((16.0, 4.0), vec![Line(16.0, 20.0)], false),
        ],
        Icon::Play => vec![((6.0, 3.0), vec![Line(20.0, 12.0), Line(6.0, 21.0)], true)],
        // "download" de Lucide: bandeja con esquinas de radio 2, flecha hacia abajo y su punta.
        Icon::Download => {
            let corner = |to: (f32, f32)| Arc {
                to,
                r: 2.0,
                large: false,
                clockwise: true,
            };
            vec![
                (
                    (21.0, 15.0),
                    vec![
                        Line(21.0, 19.0),
                        corner((19.0, 21.0)),
                        Line(5.0, 21.0),
                        corner((3.0, 19.0)),
                        Line(3.0, 15.0),
                    ],
                    false,
                ),
                ((7.0, 10.0), vec![Line(12.0, 15.0), Line(17.0, 10.0)], false),
                ((12.0, 15.0), vec![Line(12.0, 3.0)], false),
            ]
        }
        Icon::Back => vec![
            ((12.0, 19.0), vec![Line(5.0, 12.0), Line(12.0, 5.0)], false),
            ((19.0, 12.0), vec![Line(5.0, 12.0)], false),
        ],
        Icon::Forward => vec![
            ((5.0, 12.0), vec![Line(19.0, 12.0)], false),
            ((12.0, 5.0), vec![Line(19.0, 12.0), Line(12.0, 19.0)], false),
        ],
        Icon::Reload => vec![
            (
                (21.0, 12.0),
                vec![
                    Arc {
                        to: (12.0, 3.0),
                        r: 9.0,
                        large: true,
                        clockwise: true,
                    },
                    Curve([14.52, 3.0, 16.93, 4.0, 18.74, 5.74]),
                    Line(21.0, 8.0),
                ],
                false,
            ),
            ((21.0, 3.0), vec![Line(21.0, 8.0), Line(16.0, 8.0)], false),
        ],
        Icon::Close => vec![
            ((18.0, 6.0), vec![Line(6.0, 18.0)], false),
            ((6.0, 6.0), vec![Line(18.0, 18.0)], false),
        ],
        Icon::Plus => vec![
            ((5.0, 12.0), vec![Line(19.0, 12.0)], false),
            ((12.0, 5.0), vec![Line(12.0, 19.0)], false),
        ],
        // Luna de Lucide: "M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z".
        Icon::Moon => vec![(
            (12.0, 3.0),
            vec![
                Arc {
                    to: (21.0, 12.0),
                    r: 6.0,
                    large: false,
                    clockwise: false,
                },
                Arc {
                    to: (12.0, 3.0),
                    r: 9.0,
                    large: true,
                    clockwise: true,
                },
            ],
            true,
        )],
        // Sol de Lucide: círculo de radio 4 y ocho rayos.
        Icon::Sun => {
            let ray = |x1: f32, y1: f32, x2: f32, y2: f32| ((x1, y1), vec![Line(x2, y2)], false);
            vec![
                (
                    (16.0, 12.0),
                    vec![
                        Arc {
                            to: (8.0, 12.0),
                            r: 4.0,
                            large: false,
                            clockwise: true,
                        },
                        Arc {
                            to: (16.0, 12.0),
                            r: 4.0,
                            large: false,
                            clockwise: true,
                        },
                    ],
                    true,
                ),
                ray(12.0, 2.0, 12.0, 4.0),
                ray(12.0, 20.0, 12.0, 22.0),
                ray(4.93, 4.93, 6.34, 6.34),
                ray(17.66, 17.66, 19.07, 19.07),
                ray(2.0, 12.0, 4.0, 12.0),
                ray(20.0, 12.0, 22.0, 12.0),
                ray(6.34, 17.66, 4.93, 19.07),
                ray(19.07, 4.93, 17.66, 6.34),
            ]
        }
        Icon::Shield => vec![shield_outline()],
        // "picture-in-picture-2" de Lucide: "M21 9V6a2 2 0 0 0-2-2H4a2 2 0 0 0-2 2v10c0 1.1.9 2
        // 2 2h4" y un rectángulo de 10 por 7 en (12, 13) con esquinas de radio 2.
        Icon::PictureInPicture => {
            let corner = |to: (f32, f32), clockwise: bool| Arc {
                to,
                r: 2.0,
                large: false,
                clockwise,
            };
            vec![
                (
                    (21.0, 9.0),
                    vec![
                        Line(21.0, 6.0),
                        corner((19.0, 4.0), false),
                        Line(4.0, 4.0),
                        corner((2.0, 6.0), false),
                        Line(2.0, 16.0),
                        Curve([2.0, 17.1, 2.9, 18.0, 4.0, 18.0]),
                        Line(8.0, 18.0),
                    ],
                    false,
                ),
                (
                    (14.0, 13.0),
                    vec![
                        Line(20.0, 13.0),
                        corner((22.0, 15.0), true),
                        Line(22.0, 18.0),
                        corner((20.0, 20.0), true),
                        Line(14.0, 20.0),
                        corner((12.0, 18.0), true),
                        Line(12.0, 15.0),
                        corner((14.0, 13.0), true),
                    ],
                    true,
                ),
            ]
        }
        // Candado de Lucide: cuerpo "rect 18 x 11 en (3, 11) con radio 2" y el arco
        // "M7 11V7a5 5 0 0 1 10 0v4".
        // Bocina de Lucide («volume-2» y «volume-x»): el cuerpo cerrado y las ondas o la X.
        // Estrella de Lucide: polígono de diez puntos.
        Icon::Star => vec![(
            (12.0, 2.0),
            vec![
                Line(15.09, 8.26),
                Line(22.0, 9.27),
                Line(17.0, 14.14),
                Line(18.18, 21.02),
                Line(12.0, 17.77),
                Line(5.82, 21.02),
                Line(7.0, 14.14),
                Line(2.0, 9.27),
                Line(8.91, 8.26),
            ],
            true,
        )],
        Icon::Speaker | Icon::SpeakerOff => {
            let body = (
                (11.0, 5.0),
                vec![
                    Line(6.0, 9.0),
                    Line(2.0, 9.0),
                    Line(2.0, 15.0),
                    Line(6.0, 15.0),
                    Line(11.0, 19.0),
                ],
                true,
            );
            if icon == Icon::Speaker {
                vec![
                    body,
                    (
                        (15.5, 8.5),
                        vec![Arc {
                            to: (15.5, 15.5),
                            r: 5.0,
                            large: false,
                            clockwise: true,
                        }],
                        false,
                    ),
                    (
                        (19.0, 5.0),
                        vec![Arc {
                            to: (19.0, 19.0),
                            r: 10.0,
                            large: false,
                            clockwise: true,
                        }],
                        false,
                    ),
                ]
            } else {
                vec![
                    body,
                    ((16.0, 9.0), vec![Line(22.0, 15.0)], false),
                    ((22.0, 9.0), vec![Line(16.0, 15.0)], false),
                ]
            }
        }
        Icon::Lock => {
            let corner = |to: (f32, f32)| Arc {
                to,
                r: 2.0,
                large: false,
                clockwise: true,
            };
            vec![
                (
                    (5.0, 11.0),
                    vec![
                        Line(19.0, 11.0),
                        corner((21.0, 13.0)),
                        Line(21.0, 20.0),
                        corner((19.0, 22.0)),
                        Line(5.0, 22.0),
                        corner((3.0, 20.0)),
                        Line(3.0, 13.0),
                        corner((5.0, 11.0)),
                    ],
                    true,
                ),
                (
                    (7.0, 11.0),
                    vec![
                        Line(7.0, 7.0),
                        Arc {
                            to: (17.0, 7.0),
                            r: 5.0,
                            large: false,
                            clockwise: true,
                        },
                        Line(17.0, 11.0),
                    ],
                    false,
                ),
            ]
        }
        // Escudo de Lucide con una diagonal: dice "en pausa" sin texto.
        Icon::ShieldOff => vec![
            shield_outline(),
            ((3.0, 3.0), vec![Line(21.0, 21.0)], false),
        ],
    }
}

/// Contorno del escudo de Lucide: "M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5
/// 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19
/// 5a1 1 0 0 1 1 1z".
fn shield_outline() -> Figure {
    use Seg::{Arc, Curve, Line};
    let corner = |to: (f32, f32), r: f32| Arc {
        to,
        r,
        large: false,
        clockwise: true,
    };
    (
        (20.0, 13.0),
        vec![
            Curve([20.0, 18.0, 16.5, 20.5, 12.34, 21.95]),
            corner((11.67, 21.94), 1.0),
            Curve([7.5, 20.5, 4.0, 18.0, 4.0, 13.0]),
            Line(4.0, 6.0),
            corner((5.0, 5.0), 1.0),
            Curve([7.0, 5.0, 9.5, 3.8, 11.24, 2.28]),
            corner((12.76, 2.28), 1.17),
            Curve([14.51, 3.81, 17.0, 5.0, 19.0, 5.0]),
            corner((20.0, 6.0), 1.0),
        ],
        true,
    )
}

fn build_geometry(factory: &ID2D1Factory, icon: Icon) -> Result<ID2D1PathGeometry> {
    // SAFETY: el factory es válido; la geometría y el sink se usan solo en este bloque.
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        for (start, segs, closed) in figures(icon) {
            // La estrella también se rellena (página ya guardada): su figura lleva relleno.
            let begin = if icon == Icon::Star {
                D2D1_FIGURE_BEGIN_FILLED
            } else {
                D2D1_FIGURE_BEGIN_HOLLOW
            };
            sink.BeginFigure(point!(start.0, start.1), begin);
            for seg in segs {
                match seg {
                    Seg::Line(x, y) => sink.AddLine(point!(x, y)),
                    Seg::Curve(c) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: point!(c[0], c[1]),
                        point2: point!(c[2], c[3]),
                        point3: point!(c[4], c[5]),
                    }),
                    Seg::Arc {
                        to,
                        r,
                        large,
                        clockwise,
                    } => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: point!(to.0, to.1),
                        size: D2D_SIZE_F {
                            width: r,
                            height: r,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: if clockwise {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    }),
                }
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
        }
        sink.Close()?;
        Ok(geometry)
    }
}

/// Radio del arco de carga: el diámetro exterior (trazo incluido) mide 12 DIP.
const SPINNER_RADIUS: f32 = 6.0 - STROKE_WIDTH / 2.0;

/// Geometrías y estilo de trazo de los íconos. Son recursos independientes del dispositivo.
pub struct IconSet {
    geometries: Vec<ID2D1PathGeometry>,
    /// Arco de 270 grados centrado en el origen, para el giro de carga.
    spinner: ID2D1PathGeometry,
    stroke: ID2D1StrokeStyle,
}

fn build_spinner(factory: &ID2D1Factory) -> Result<ID2D1PathGeometry> {
    // SAFETY: el factory es válido; la geometría y el sink se usan solo en este bloque.
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(point!(SPINNER_RADIUS, 0.0), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: point!(0.0, -SPINNER_RADIUS),
            size: D2D_SIZE_F {
                width: SPINNER_RADIUS,
                height: SPINNER_RADIUS,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_LARGE,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        Ok(geometry)
    }
}

impl IconSet {
    pub fn new(factory: &ID2D1Factory) -> Result<Self> {
        let geometries = Icon::ALL
            .iter()
            .map(|icon| build_geometry(factory, *icon))
            .collect::<Result<Vec<_>>>()?;
        let spinner = build_spinner(factory)?;
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        // SAFETY: `props` vive durante la llamada; sin guiones, por eso no hay lista de guiones.
        let stroke = unsafe { factory.CreateStrokeStyle(&props, None)? };
        Ok(Self {
            geometries,
            spinner,
            stroke,
        })
    }

    /// Dibuja `icon` centrado en `(cx, cy)`, girado `angle_deg` grados en sentido horario.
    pub fn draw(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1Brush,
        icon: Icon,
        center: (f32, f32),
        angle_deg: f32,
    ) {
        self.draw_with(target, brush, icon, center, angle_deg, Style::Outline);
    }

    /// Como [`Self::draw`], sin giro y de `size` DIP en vez del tamaño propio del ícono.
    pub fn draw_sized(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1Brush,
        icon: Icon,
        center: (f32, f32),
        size: f32,
    ) {
        self.draw_with(target, brush, icon, center, 0.0, Style::Sized(size));
    }

    /// Como [`Self::draw_sized`], con la proporción de la cuadrícula de 24: un ícono que ocupa
    /// toda la zona útil (20 de 24) mide `box_size` DIP y uno más pequeño (la cruz, la lupa)
    /// queda más pequeño, como en el dibujo original. Así una columna de íconos se ve pareja.
    pub fn draw_in_box(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1Brush,
        icon: Icon,
        center: (f32, f32),
        box_size: f32,
    ) {
        self.draw_sized(target, brush, icon, center, box_size * icon.extent() / 20.0);
    }

    /// Como [`Self::draw`], y además rellena la figura (solo las que lo admiten: la estrella).
    pub fn draw_filled(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1Brush,
        icon: Icon,
        center: (f32, f32),
    ) {
        self.draw_with(target, brush, icon, center, 0.0, Style::Filled);
    }

    /// Figura rellena, sin trazo, de `size` DIP: la marca pequeña que se pone en la esquina de
    /// otra imagen (la estrella de un marcador sobre su ícono de sitio).
    pub fn draw_badge(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1Brush,
        icon: Icon,
        center: (f32, f32),
        size: f32,
    ) {
        self.draw_with(target, brush, icon, center, 0.0, Style::Badge(size));
    }

    fn draw_with(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1Brush,
        icon: Icon,
        (cx, cy): (f32, f32),
        angle_deg: f32,
        style: Style,
    ) {
        let size = match style {
            Style::Badge(size) | Style::Sized(size) => size,
            _ => icon_size(icon),
        };
        let scale = size / icon.extent();
        let geometry: Result<ID2D1Geometry> = self.geometries[icon.index()].cast();
        let Ok(geometry) = geometry else { return };
        let (sin, cos) = angle_deg.to_radians().sin_cos();
        let (a, b) = (scale * cos, scale * sin);
        // Escala y gira alrededor del centro (12, 12) de la cuadrícula y lleva ese centro a
        // (cx, cy). El tipo de la matriz no se nombra: viene de `windows_numerics`. Respeta la
        // traslación que ya tenga el destino (dibujo por zonas) y la deja como estaba.
        let mut transform = Default::default();
        // SAFETY: todos los objetos son válidos; la transformación se restablece al terminar.
        unsafe {
            target.GetTransform(&mut transform);
            let (base_x, base_y) = (transform.M31, transform.M32);
            transform.M11 = a;
            transform.M12 = b;
            transform.M21 = -b;
            transform.M22 = a;
            transform.M31 = cx - 12.0 * a + 12.0 * b + base_x;
            transform.M32 = cy - 12.0 * b - 12.0 * a + base_y;
            target.SetTransform(&transform);
            if matches!(style, Style::Filled | Style::Badge(_)) {
                target.FillGeometry(&geometry, brush, None);
            }
            if !matches!(style, Style::Badge(_)) {
                // El grosor se compensa para que, ya escalado, mida `STROKE_WIDTH` DIP reales.
                target.DrawGeometry(&geometry, brush, STROKE_WIDTH / scale, &self.stroke);
            }
            transform.M11 = 1.0;
            transform.M12 = 0.0;
            transform.M21 = 0.0;
            transform.M22 = 1.0;
            transform.M31 = base_x;
            transform.M32 = base_y;
            target.SetTransform(&transform);
        }
    }

    /// Dibuja un glifo de botón de ventana, de `size` DIP, centrado en `(cx, cy)`. `scale` es
    /// la escala del destino (píxeles por DIP): la esquina se alinea a la cuadrícula física.
    pub fn draw_glyph(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1Brush,
        glyph: Glyph,
        (cx, cy): (f32, f32),
        size: f32,
        scale: f32,
    ) {
        let snap = |v: f32| (v * scale).round() / scale;
        let strokes = glyph_strokes(glyph, snap(cx - size / 2.0), snap(cy - size / 2.0), size);
        // SAFETY: destino y pincel válidos; los puntos y el rectángulo viven durante cada llamada.
        unsafe {
            for (x1, y1, x2, y2) in strokes.lines {
                target.DrawLine(point!(x1, y1), point!(x2, y2), brush, 1.0, None);
            }
            for (x1, y1, x2, y2) in strokes.rects {
                let rect = D2D_RECT_F {
                    left: x1,
                    top: y1,
                    right: x2,
                    bottom: y2,
                };
                target.DrawRectangle(&rect, brush, 1.0, None);
            }
        }
    }

    /// Dibuja el arco de carga centrado en `(cx, cy)`, girado `angle_deg` grados.
    pub fn draw_spinner(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1Brush,
        (cx, cy): (f32, f32),
        angle_deg: f32,
    ) {
        let geometry: Result<ID2D1Geometry> = self.spinner.cast();
        let Ok(geometry) = geometry else { return };
        let (sin, cos) = angle_deg.to_radians().sin_cos();
        let mut transform = Default::default();
        // SAFETY: todos los objetos son válidos; la transformación se restablece al terminar.
        // Respeta la traslación que ya tenga el destino (dibujo por zonas).
        unsafe {
            target.GetTransform(&mut transform);
            let (base_x, base_y) = (transform.M31, transform.M32);
            transform.M11 = cos;
            transform.M12 = sin;
            transform.M21 = -sin;
            transform.M22 = cos;
            transform.M31 = cx + base_x;
            transform.M32 = cy + base_y;
            target.SetTransform(&transform);
            target.DrawGeometry(&geometry, brush, STROKE_WIDTH, &self.stroke);
            transform.M11 = 1.0;
            transform.M12 = 0.0;
            transform.M21 = 0.0;
            transform.M22 = 1.0;
            transform.M31 = base_x;
            transform.M32 = base_y;
            target.SetTransform(&transform);
        }
    }
}

/// Ícono de línea de un botón de ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// Trazos de un glifo de `size` DIP con su esquina superior izquierda en `(left, top)`, como
/// `(x1, y1, x2, y2)` de líneas y `(x1, y1, x2, y2)` de rectángulos. Con trazo de 1 DIP, las
/// coordenadas con `.5` caen en el centro de un píxel a 100 % de escala.
pub struct GlyphStrokes {
    pub lines: Vec<(f32, f32, f32, f32)>,
    pub rects: Vec<(f32, f32, f32, f32)>,
}

/// Geometría pura de los glifos de ventana.
pub fn glyph_strokes(glyph: Glyph, left: f32, top: f32, size: f32) -> GlyphStrokes {
    let right = left + size;
    let bottom = top + size;
    let mid = top + (size / 2.0).floor() + 0.5;
    match glyph {
        Glyph::Minimize => GlyphStrokes {
            lines: vec![(left, mid, right, mid)],
            rects: vec![],
        },
        Glyph::Maximize => GlyphStrokes {
            lines: vec![],
            rects: vec![(left + 0.5, top + 0.5, right - 0.5, bottom - 0.5)],
        },
        Glyph::Restore => GlyphStrokes {
            // Cuadrado delantero y, detrás, la "L" invertida del cuadrado trasero.
            lines: vec![
                (left + 2.5, top, left + 2.5, top + 2.0),
                (left + 2.0, top + 0.5, right, top + 0.5),
                (right - 0.5, top, right - 0.5, bottom - 2.0),
                (right - 2.0, bottom - 2.5, right, bottom - 2.5),
            ],
            rects: vec![(left + 0.5, top + 2.5, right - 2.5, bottom - 0.5)],
        },
        Glyph::Close => GlyphStrokes {
            lines: vec![(left, top, right, bottom), (right, top, left, bottom)],
            rects: vec![],
        },
    }
}

/// Cómo se pinta un ícono de línea.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Style {
    Outline,
    Filled,
    /// Solo trazo, con el tamaño dado en DIP.
    Sized(f32),
    /// Solo relleno, con el tamaño dado en DIP.
    Badge(f32),
}

/// Extensión visible de cada ícono según el diseño, en DIP.
pub fn icon_size(icon: Icon) -> f32 {
    match icon {
        Icon::Back | Icon::Forward | Icon::Reload | Icon::Moon | Icon::Sun => 18.0,
        Icon::Shield | Icon::ShieldOff | Icon::PictureInPicture => 18.0,
        Icon::Plus => 14.0,
        Icon::Dots => 18.0,
        Icon::Close => 8.0,
        Icon::Lock => 14.0,
        // Cabe en la zona de 20 de la pestaña, como la X pero más visible.
        Icon::Speaker | Icon::SpeakerOff => 14.0,
        Icon::Star => 16.0,
        Icon::Search | Icon::Clock | Icon::Globe | Icon::Key => 16.0,
        Icon::Download => 18.0,
        Icon::Folder | Icon::File | Icon::Pause | Icon::Play => 16.0,
        Icon::Window | Icon::RotateBack | Icon::Printer | Icon::Gear | Icon::Help => 16.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_stay_inside_their_10_dip_box() {
        for glyph in [
            Glyph::Minimize,
            Glyph::Maximize,
            Glyph::Restore,
            Glyph::Close,
        ] {
            let g = glyph_strokes(glyph, 20.0, 17.0, 10.0);
            assert!(!g.lines.is_empty() || !g.rects.is_empty());
            let all = g.lines.iter().chain(g.rects.iter());
            for &(x1, y1, x2, y2) in all {
                for x in [x1, x2] {
                    assert!((20.0..=30.0).contains(&x), "{glyph:?} x {x}");
                }
                for y in [y1, y2] {
                    assert!((17.0..=27.0).contains(&y), "{glyph:?} y {y}");
                }
            }
        }
    }

    #[test]
    fn minimize_is_a_single_horizontal_line_across_the_box() {
        let g = glyph_strokes(Glyph::Minimize, 0.0, 0.0, 10.0);
        assert_eq!(g.lines, vec![(0.0, 5.5, 10.0, 5.5)]);
        assert!(g.rects.is_empty());
    }

    #[test]
    fn every_icon_has_figures_and_a_size() {
        for icon in Icon::ALL {
            assert!(!figures(icon).is_empty());
            assert!(icon_size(icon) > 0.0);
            assert!(icon.extent() > 0.0);
            assert_eq!(Icon::ALL[icon.index()], icon);
        }
    }
}

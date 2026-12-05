//! Cortina de cambio de tema: máquina de estados por tiempo. Lógica pura, con pruebas.
//!
//! Línea de tiempo, en milisegundos desde que arranca la cortina:
//!
//! | Fase | Duración | Qué pasa |
//! |---|---|---|
//! | `Closing` | 240 | Dos hojas entran desde los lados hasta encontrarse (desaceleración). |
//! | `Holding` | 220 | Cerrada. Al empezar se aplica el tema; el símbolo aparece en 120. |
//! | `Opening` | 300 | Las hojas se abren (aceleración y frenado suaves). |
//!
//! Al abrirse, cada hoja se lleva su mitad del símbolo: la T a la izquierda y la S a la
//! derecha. Cada hoja es una ventana hija propia que solo se mueve; su contenido es fijo.

use crate::anim::{ease_in_out, ease_out};

pub const CLOSE_MS: u64 = 240;
pub const HOLD_MS: u64 = 220;
pub const LOGO_FADE_IN_MS: u64 = 120;
pub const OPEN_MS: u64 = 300;
/// Duración total de la cortina.
pub const TOTAL_MS: u64 = CLOSE_MS + HOLD_MS + OPEN_MS;

/// Tamaño del símbolo, en DIP.
pub const LOGO_WIDTH: f32 = 132.0;
pub const LOGO_HEIGHT: f32 = 107.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Closing,
    Holding,
    Opening,
    Done,
}

/// Cada una de las dos hojas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// Qué dibujar en un instante de la cortina.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub phase: Phase,
    /// Cuánto avanzó cada hoja hacia el centro: 0 abierta, 1 cerrada.
    pub sheet: f32,
    /// Opacidad del símbolo, de 0 a 1.
    pub logo: f32,
    /// Ya llegó el momento de aplicar el tema (las hojas terminaron de cerrarse).
    pub theme_due: bool,
}

/// Estado de la cortina `elapsed` milisegundos después de arrancar.
pub fn frame(elapsed: u64) -> Frame {
    let holding_end = CLOSE_MS + HOLD_MS;
    let (phase, sheet, logo) = if elapsed < CLOSE_MS {
        let t = elapsed as f32 / CLOSE_MS as f32;
        (Phase::Closing, ease_out(t), 0.0)
    } else if elapsed < holding_end {
        let t = (elapsed - CLOSE_MS) as f32 / LOGO_FADE_IN_MS as f32;
        (Phase::Holding, 1.0, t.clamp(0.0, 1.0))
    } else if elapsed < TOTAL_MS {
        let t = (elapsed - holding_end) as f32 / OPEN_MS as f32;
        (Phase::Opening, 1.0 - ease_in_out(t), 1.0)
    } else {
        (Phase::Done, 0.0, 0.0)
    };
    Frame {
        phase,
        sheet,
        logo,
        theme_due: elapsed >= CLOSE_MS,
    }
}

/// Posición `(x, ancho)` de la ventana de cada hoja, `(izquierda, derecha)`, en un área de
/// `width` píxeles. Cada ventana mide la mitad (redondeada hacia arriba), así que cerradas se
/// solapan y no dejan costura. Con `sheet == 0` quedan fuera del área, a cada lado.
pub fn sheet_windows(width: i32, sheet: f32) -> ((i32, i32), (i32, i32)) {
    let width = width.max(0);
    let half = (width + 1) / 2;
    let covered = ((width as f32 / 2.0 * sheet.clamp(0.0, 1.0)).ceil() as i32).min(half);
    ((covered - half, half), (width - covered, half))
}

/// Tamaño del símbolo en píxeles para la escala `scale` (1,0 = 96 DPI).
pub fn logo_size(scale: f32) -> (u32, u32) {
    (
        (LOGO_WIDTH * scale).round() as u32,
        (LOGO_HEIGHT * scale).round() as u32,
    )
}

/// Rectángulos `(izquierda, arriba, derecha, abajo)` en píxeles.
pub type Quad = (f32, f32, f32, f32);

/// Rectángulos de la mitad del símbolo que lleva la hoja `side`, dentro de su propia ventana de
/// `win_w` x `win_h` píxeles, con el símbolo entero de `logo_w` x `logo_h`.
///
/// Devuelve `(destino, origen)`. La mitad izquierda queda pegada al borde derecho de su ventana
/// y la derecha al borde izquierdo de la suya: donde se encuentran las hojas, el símbolo queda
/// entero y centrado.
pub fn logo_half(side: Side, win_w: i32, win_h: i32, logo_w: i32, logo_h: i32) -> (Quad, Quad) {
    let left_w = logo_w / 2;
    let right_w = logo_w - left_w;
    let top = ((win_h - logo_h) as f32 / 2.0).round();
    let bottom = top + logo_h as f32;
    let (lw, rw, h) = (left_w as f32, right_w as f32, logo_h as f32);
    match side {
        Side::Left => (
            ((win_w - left_w) as f32, top, win_w as f32, bottom),
            (0.0, 0.0, lw, h),
        ),
        Side::Right => ((0.0, top, rw, bottom), (lw, 0.0, logo_w as f32, h)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_totals_match_the_spec() {
        assert_eq!(CLOSE_MS, 240);
        assert_eq!(HOLD_MS, 220);
        assert_eq!(LOGO_FADE_IN_MS, 120);
        assert_eq!(OPEN_MS, 300);
        assert_eq!(TOTAL_MS, 760);
    }

    #[test]
    fn sheets_close_in_240_ms_slowing_down() {
        assert_eq!(frame(0).sheet, 0.0);
        assert_eq!(frame(0).phase, Phase::Closing);
        // Desaceleración: a mitad de tiempo ya pasó de la mitad del camino.
        assert!(frame(CLOSE_MS / 2).sheet > 0.8);
        assert_eq!(frame(CLOSE_MS - 1).phase, Phase::Closing);
        assert_eq!(frame(CLOSE_MS).phase, Phase::Holding);
        assert_eq!(frame(CLOSE_MS).sheet, 1.0);
        // Nunca retrocede.
        let mut prev = 0.0;
        for t in 0..CLOSE_MS {
            assert!(frame(t).sheet >= prev);
            prev = frame(t).sheet;
        }
    }

    #[test]
    fn theme_is_due_exactly_when_the_sheets_are_closed() {
        assert!(!frame(0).theme_due);
        assert!(!frame(CLOSE_MS - 1).theme_due);
        assert!(frame(CLOSE_MS).theme_due);
        assert!(frame(TOTAL_MS + 100).theme_due);
    }

    #[test]
    fn logo_fades_in_over_120_ms_after_closing() {
        assert_eq!(frame(CLOSE_MS - 1).logo, 0.0);
        assert_eq!(frame(CLOSE_MS).logo, 0.0);
        let half = frame(CLOSE_MS + 60).logo;
        assert!((half - 0.5).abs() < 1e-3);
        assert_eq!(frame(CLOSE_MS + 120).logo, 1.0);
        assert_eq!(frame(CLOSE_MS + HOLD_MS - 1).logo, 1.0);
    }

    #[test]
    fn stays_closed_220_ms_then_sheets_open_carrying_the_logo() {
        let hold_end = CLOSE_MS + HOLD_MS;
        assert_eq!(frame(hold_end - 1).phase, Phase::Holding);
        assert_eq!(frame(hold_end - 1).sheet, 1.0);
        assert_eq!(frame(hold_end).phase, Phase::Opening);
        assert_eq!(frame(hold_end).sheet, 1.0);
        // El símbolo no se desvanece: viaja con las hojas, a opacidad completa.
        for t in hold_end..TOTAL_MS {
            assert_eq!(frame(t).logo, 1.0);
        }
        // Aceleración y frenado: a mitad de tiempo, a mitad de camino.
        assert!((frame(hold_end + OPEN_MS / 2).sheet - 0.5).abs() < 1e-3);
        assert_eq!(frame(TOTAL_MS).phase, Phase::Done);
        assert_eq!(frame(TOTAL_MS).sheet, 0.0);
        assert_eq!(frame(TOTAL_MS).logo, 0.0);
    }

    #[test]
    fn logo_is_never_visible_before_the_sheets_close() {
        for t in 0..=TOTAL_MS + 50 {
            let f = frame(t);
            if f.logo > 0.0 {
                assert!(t >= CLOSE_MS, "en t={t}");
                if f.phase == Phase::Holding {
                    assert_eq!(f.sheet, 1.0, "en t={t}");
                }
            }
        }
    }

    #[test]
    fn sheet_windows_meet_in_the_middle_without_a_seam() {
        // Abiertas: fuera del área, a cada lado.
        assert_eq!(sheet_windows(1000, 0.0), ((-500, 500), (1000, 500)));
        assert_eq!(sheet_windows(1000, 0.5), ((-250, 500), (750, 500)));
        assert_eq!(sheet_windows(1000, 1.0), ((0, 500), (500, 500)));
        // Ancho impar: se solapan un píxel y juntas cubren todo.
        let ((lx, lw), (rx, rw)) = sheet_windows(1001, 1.0);
        assert!(lx + lw >= rx);
        assert_eq!((lx, rx + rw), (0, 1001));
        // Un ancho cero no rompe nada.
        assert_eq!(sheet_windows(0, 1.0), ((0, 0), (0, 0)));
    }

    #[test]
    fn logo_halves_meet_at_the_seam_and_cover_the_whole_logo() {
        let (win_w, win_h, lw, lh) = (500, 720, 132, 107);
        let (ld, ls) = logo_half(Side::Left, win_w, win_h, lw, lh);
        let (rd, rs) = logo_half(Side::Right, win_w, win_h, lw, lh);
        // La mitad izquierda termina justo en el borde derecho de su ventana.
        assert_eq!(ld.2, win_w as f32);
        assert_eq!(rd.0, 0.0);
        // Origen: las dos mitades suman el símbolo entero, sin huecos ni solapes.
        assert_eq!(ls.0, 0.0);
        assert_eq!(ls.2, rs.0);
        assert_eq!(rs.2, lw as f32);
        // Mismo ancho de destino que de origen: sin deformar.
        assert_eq!(ld.2 - ld.0, ls.2 - ls.0);
        assert_eq!(rd.2 - rd.0, rs.2 - rs.0);
        // Centrado en vertical.
        assert_eq!(ld.1, 307.0);
        assert_eq!(ld.3 - ld.1, 107.0);
        // Ancho impar del símbolo.
        let (_, ls) = logo_half(Side::Left, 400, 300, 165, 134);
        let (_, rs) = logo_half(Side::Right, 400, 300, 165, 134);
        assert_eq!(ls.2, rs.0);
        assert_eq!(rs.2, 165.0);
    }

    #[test]
    fn logo_size_scales_with_dpi() {
        assert_eq!(logo_size(1.0), (132, 107));
        assert_eq!(logo_size(1.5), (198, 161));
    }
}

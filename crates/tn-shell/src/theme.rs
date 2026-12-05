//! Paletas de color por tema y mezcla de colores. Lógica pura: sin Win32, con pruebas.
//!
//! Solo colores planos: la marca prohíbe degradados, sombras y brillos.

use crate::Theme;

/// Colores de un tema, como `0xRRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Barra de pestañas y barra de título.
    pub strip: u32,
    /// Barra de herramientas, pestaña activa y fondo bajo la interfaz.
    pub surface: u32,
    /// Campo de dirección.
    pub field: u32,
    pub hover: u32,
    /// Fondo de un botón mientras se pulsa.
    pub pressed: u32,
    /// Divisiones internas: separadores de menú, filas, casillas.
    pub line: u32,
    /// Borde del campo de dirección en reposo, contorno de los flotantes y separador entre
    /// pestañas.
    pub divider: u32,
    pub text: u32,
    /// Texto secundario e íconos.
    pub muted: u32,
    /// Borde con foco y giro de carga.
    pub accent: u32,
    /// Contador del escudo y realces de la marca.
    pub mark: u32,
    /// Indicador de pestaña activa, barra de carga y fila elegida.
    pub indicator: u32,
}

pub const LIGHT: Palette = Palette {
    strip: 0xE3EBF1,
    surface: 0xF3F8FC,
    field: 0xFAFCFD,
    hover: 0xD9E1E8,
    pressed: 0xC9D3DC,
    line: 0xD9E1E8,
    divider: 0xB4C0CC,
    text: 0x0B1E37,
    muted: 0x3C4858,
    accent: 0x1E7A80,
    mark: TEAL,
    indicator: 0x1E7A80,
};

pub const DARK: Palette = Palette {
    strip: 0x1B1C1F,
    surface: 0x232528,
    field: 0x2C2E32,
    hover: 0x34373C,
    pressed: 0x3E4147,
    line: 0x3A3D42,
    divider: 0x4E535A,
    text: 0xE6E8EA,
    muted: 0xB8BDC4,
    accent: TEAL,
    mark: TEAL,
    indicator: TEAL,
};

/// Colores de la marca que se pintan igual en los dos temas.
pub const NAVY: u32 = 0x16365F;
pub const NAVY_DEEP: u32 = 0x0B1E37;
pub const TEAL: u32 = 0x59C7CF;
/// Rojo de error y de borrar, sobre claro y sobre oscuro.
pub const DANGER: u32 = 0xAB2A26;
pub const DANGER_DARK: u32 = 0xF08A84;

/// Fondo del botón de cerrar ventana al pasar el ratón (el rojo de la marca).
pub const CLOSE_HOVER: u32 = DANGER;
/// Color del ícono de cerrar ventana sobre [`CLOSE_HOVER`].
pub const CLOSE_HOVER_ICON: u32 = 0xFFFFFF;

/// Rojo de peligro del tema.
pub fn danger_ink(theme: Theme) -> u32 {
    match theme {
        Theme::Light => DANGER,
        Theme::Dark => DANGER_DARK,
    }
}

impl Theme {
    pub fn palette(self) -> &'static Palette {
        match self {
            Theme::Light => &LIGHT,
            Theme::Dark => &DARK,
        }
    }
}

/// Mezcla dos colores `0xRRGGBB` canal por canal. `t` se acota a 0..=1.
pub fn lerp_color(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |shift: u32| {
        let ca = ((a >> shift) & 0xFF) as f32;
        let cb = ((b >> shift) & 0xFF) as f32;
        (ca + (cb - ca) * t).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// Convierte `0xRRGGBB` al formato `COLORREF` de GDI (`0x00BBGGRR`).
pub const fn colorref(hex: u32) -> u32 {
    ((hex & 0xFF) << 16) | (hex & 0xFF00) | ((hex >> 16) & 0xFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_match_the_approved_table() {
        assert_eq!(LIGHT.strip, 0xE3EBF1);
        assert_eq!(LIGHT.surface, 0xF3F8FC);
        assert_eq!(LIGHT.field, 0xFAFCFD);
        assert_eq!(LIGHT.accent, 0x1E7A80);
        assert_eq!(DARK.strip, 0x1B1C1F);
        assert_eq!(DARK.surface, 0x232528);
        assert_eq!(DARK.text, 0xE6E8EA);
        assert_eq!(DARK.accent, 0x59C7CF);
        assert_eq!(LIGHT.mark, DARK.mark);
        assert_eq!(DARK.muted, 0xB8BDC4);
        assert_eq!((LIGHT.divider, DARK.divider), (0xB4C0CC, 0x4E535A));
        assert_eq!((LIGHT.indicator, DARK.indicator), (0x1E7A80, TEAL));
        assert_eq!((LIGHT.pressed, DARK.pressed), (0xC9D3DC, 0x3E4147));
        assert_eq!(Theme::Dark.palette(), &DARK);
        assert_eq!(Theme::Light.palette(), &LIGHT);
    }

    /// Contraste WCAG entre dos colores.
    fn contrast(a: u32, b: u32) -> f64 {
        let luminance = |hex: u32| {
            let lin = |v: u32| {
                let s = f64::from(v & 0xFF) / 255.0;
                if s <= 0.03928 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * lin(hex >> 16) + 0.7152 * lin(hex >> 8) + 0.0722 * lin(hex)
        };
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_reads_on_every_surface() {
        for pal in [&LIGHT, &DARK] {
            for back in [pal.strip, pal.surface, pal.field] {
                assert!(
                    contrast(pal.text, back) >= 7.0,
                    "{:06X}/{back:06X}",
                    pal.text
                );
                assert!(
                    contrast(pal.muted, back) >= 4.5,
                    "{:06X}/{back:06X}",
                    pal.muted
                );
            }
            for back in [pal.surface, pal.field] {
                assert!(
                    contrast(pal.accent, back) >= 4.5,
                    "{:06X}/{back:06X}",
                    pal.accent
                );
            }
            // El indicador y los bordes se ven sin gritar.
            assert!(contrast(pal.indicator, pal.surface) >= 4.5);
            assert!(contrast(pal.divider, pal.strip) >= 1.5);
            assert!(contrast(pal.divider, pal.surface) >= 1.5);
            assert!(contrast(pal.text, pal.pressed) >= 4.5);
        }
        assert!(contrast(danger_ink(Theme::Light), LIGHT.surface) >= 4.5);
        assert!(contrast(danger_ink(Theme::Dark), DARK.surface) >= 4.5);
    }

    #[test]
    fn close_button_hover_uses_the_brand_red() {
        assert_eq!(CLOSE_HOVER, 0xAB2A26);
        assert_eq!(CLOSE_HOVER_ICON, 0xFFFFFF);
    }

    #[test]
    fn lerp_hits_both_ends_and_the_middle() {
        assert_eq!(lerp_color(0x000000, 0xFFFFFF, 0.0), 0x000000);
        assert_eq!(lerp_color(0x000000, 0xFFFFFF, 1.0), 0xFFFFFF);
        assert_eq!(lerp_color(0x000000, 0xFEFEFE, 0.5), 0x7F7F7F);
        assert_eq!(lerp_color(0x102030, 0x102030, 0.7), 0x102030);
        // Fuera de rango se acota.
        assert_eq!(lerp_color(0x000000, 0xFFFFFF, 2.0), 0xFFFFFF);
        assert_eq!(lerp_color(0x000000, 0xFFFFFF, -1.0), 0x000000);
    }

    #[test]
    fn colorref_swaps_red_and_blue() {
        assert_eq!(colorref(0x112233), 0x0033_2211);
        assert_eq!(colorref(0xFFFFFF), 0x00FF_FFFF);
    }
}

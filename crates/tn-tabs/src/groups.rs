//! Grupos de pestañas: identificador, color de la paleta cerrada y datos del grupo.
//!
//! Un grupo tiene id estable (no se reutiliza), nombre opcional de hasta
//! [`MAX_GROUP_NAME_CHARS`] caracteres, un color de [`GroupColor`] y un estado plegado. Las
//! operaciones sobre grupos viven en [`crate::TabStrip`]; aquí solo están los tipos.

/// Grupos máximos en una tira y en un archivo de sesión.
pub const MAX_GROUPS: usize = 100;
/// Caracteres máximos del nombre de un grupo.
pub const MAX_GROUP_NAME_CHARS: usize = 64;

/// Identificador de grupo. Nunca se reutiliza dentro de un [`crate::TabStrip`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GroupId(pub(crate) u64);

impl GroupId {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Paleta cerrada de 8 colores. Sin degradados: cada color es un valor plano.
///
/// `Marino` y `Turquesa` son los de la marca (`#16365F` y `#59C7CF`); los otros seis son de
/// tono medio para que se distingan sobre la franja clara y sobre la nocturna. El marino
/// sobre fondo nocturno casi no se ve: para ese caso existe [`GroupColor::hex_night`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GroupColor {
    #[default]
    Marino,
    Turquesa,
    Coral,
    Ambar,
    Verde,
    Violeta,
    Rosa,
    Grafito,
}

impl GroupColor {
    /// Los 8 colores, en el orden en que se ofrecen en el selector.
    pub const ALL: [GroupColor; 8] = [
        Self::Marino,
        Self::Turquesa,
        Self::Coral,
        Self::Ambar,
        Self::Verde,
        Self::Violeta,
        Self::Rosa,
        Self::Grafito,
    ];

    /// Nombre para mostrar, en español.
    pub fn name(self) -> &'static str {
        match self {
            Self::Marino => "Marino",
            Self::Turquesa => "Turquesa",
            Self::Coral => "Coral",
            Self::Ambar => "Ámbar",
            Self::Verde => "Verde",
            Self::Violeta => "Violeta",
            Self::Rosa => "Rosa",
            Self::Grafito => "Grafito",
        }
    }

    /// Valor `0xRRGGBB` en tema claro.
    pub fn rgb(self) -> u32 {
        match self {
            Self::Marino => 0x16365F,
            Self::Turquesa => 0x59C7CF,
            Self::Coral => 0xC04927,
            Self::Ambar => 0xE0A100,
            Self::Verde => 0x1B7B4F,
            Self::Violeta => 0x7B5EA7,
            Self::Rosa => 0xB8396F,
            Self::Grafito => 0x5F6B7A,
        }
    }

    /// Valor `0xRRGGBB` en tema nocturno. Solo el marino cambia (se aclara para que contraste
    /// con la franja oscura); los demás se ven bien en ambos temas.
    pub fn rgb_night(self) -> u32 {
        match self {
            Self::Marino => 0x4A75AF,
            other => other.rgb(),
        }
    }

    /// Igual que [`GroupColor::rgb`], como texto `#RRGGBB`.
    pub fn hex(self) -> String {
        format!("#{:06X}", self.rgb())
    }

    /// Igual que [`GroupColor::rgb_night`], como texto `#RRGGBB`.
    pub fn hex_night(self) -> String {
        format!("#{:06X}", self.rgb_night())
    }

    /// `true` si el texto sobre el relleno de este color (tema claro) debe ser oscuro (navy);
    /// `false` si debe ser claro. Luminancia relativa simple.
    pub fn prefers_dark_text(self) -> bool {
        let c = self.rgb();
        let lin = |v: u32| {
            let s = f64::from(v) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        let l =
            0.2126 * lin((c >> 16) & 0xFF) + 0.7152 * lin((c >> 8) & 0xFF) + 0.0722 * lin(c & 0xFF);
        l > 0.35
    }

    /// Clave estable para el archivo de sesión (ASCII, no cambia aunque cambie el nombre).
    pub fn key(self) -> &'static str {
        match self {
            Self::Marino => "marino",
            Self::Turquesa => "turquesa",
            Self::Coral => "coral",
            Self::Ambar => "ambar",
            Self::Verde => "verde",
            Self::Violeta => "violeta",
            Self::Rosa => "rosa",
            Self::Grafito => "grafito",
        }
    }

    /// Inversa de [`GroupColor::key`]; `None` si la clave no existe.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }
}

/// Un grupo de pestañas. Las pestañas que lo forman son siempre contiguas en la tira.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabGroup {
    pub(crate) id: GroupId,
    pub(crate) name: String,
    pub(crate) color: GroupColor,
    pub(crate) collapsed: bool,
}

impl TabGroup {
    pub fn id(&self) -> GroupId {
        self.id
    }

    /// Nombre del grupo; vacío si no tiene.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn color(&self) -> GroupColor {
        self.color
    }

    /// Plegado: sus pestañas no se dibujan (solo el rótulo del grupo).
    pub fn is_collapsed(&self) -> bool {
        self.collapsed
    }
}

/// Nombre limpio: sin caracteres de control, sin espacios en los bordes y recortado a
/// [`MAX_GROUP_NAME_CHARS`] caracteres (sin cortar un carácter).
pub(crate) fn clean_group_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_GROUP_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_is_closed_unique_and_has_brand_colors() {
        assert_eq!(GroupColor::ALL.len(), 8);
        let mut seen: Vec<u32> = GroupColor::ALL.iter().map(|c| c.rgb()).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 8);
        assert_eq!(GroupColor::Marino.hex(), "#16365F");
        assert_eq!(GroupColor::Turquesa.hex(), "#59C7CF");
        assert_ne!(GroupColor::Marino.rgb_night(), GroupColor::Marino.rgb());
        assert_eq!(GroupColor::Coral.rgb_night(), GroupColor::Coral.rgb());
        assert_eq!(GroupColor::default(), GroupColor::Marino);
    }

    #[test]
    fn keys_round_trip() {
        for color in GroupColor::ALL {
            assert_eq!(GroupColor::from_key(color.key()), Some(color));
            assert!(!color.name().is_empty());
        }
        assert_eq!(GroupColor::from_key("rojo"), None);
        assert_eq!(GroupColor::from_key(""), None);
    }

    #[test]
    fn text_contrast_choice() {
        assert!(!GroupColor::Marino.prefers_dark_text());
        assert!(GroupColor::Turquesa.prefers_dark_text());
    }

    /// Contraste de WCAG entre dos colores `0xRRGGBB`.
    fn contrast(a: u32, b: u32) -> f64 {
        let lin = |v: u32| {
            let s = f64::from(v) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        let lum = |c: u32| {
            0.2126 * lin((c >> 16) & 0xFF) + 0.7152 * lin((c >> 8) & 0xFF) + 0.0722 * lin(c & 0xFF)
        };
        let (la, lb) = (lum(a), lum(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn deep_colors_give_white_text_at_least_4_5() {
        assert_eq!(GroupColor::Coral.rgb(), 0xC04927);
        assert_eq!(GroupColor::Verde.rgb(), 0x1B7B4F);
        assert_eq!(GroupColor::Rosa.rgb(), 0xB8396F);
        assert_eq!(GroupColor::Marino.rgb_night(), 0x4A75AF);
        for color in [GroupColor::Coral, GroupColor::Verde, GroupColor::Rosa] {
            assert!(!color.prefers_dark_text(), "{color:?}");
            assert!(contrast(color.rgb(), 0xFFFFFF) >= 4.5, "{color:?}");
        }
        assert!(contrast(GroupColor::Marino.rgb_night(), 0xFFFFFF) >= 4.5);
    }

    #[test]
    fn names_are_cleaned_and_clipped() {
        assert_eq!(clean_group_name("  Trabajo \n"), "Trabajo");
        assert_eq!(clean_group_name(&"ñ".repeat(100)).chars().count(), 64);
        assert_eq!(clean_group_name("a\tb"), "ab");
        assert_eq!(clean_group_name(""), "");
    }
}

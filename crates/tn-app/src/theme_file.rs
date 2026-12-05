//! Formato anterior del tema (`tema.txt`). Solo se lee una vez, para pasarlo a `ajustes.json`
//! (ver `settings`).

use std::{
    fs,
    path::{Path, PathBuf},
};

use tn_shell::Theme;

const FILE_NAME: &str = "tema.txt";
const LIGHT: &str = "claro";
const DARK: &str = "nocturno";

pub fn path_in(data_root: &Path) -> PathBuf {
    data_root.join(FILE_NAME)
}

fn parse(text: &str) -> Option<Theme> {
    match text.trim() {
        LIGHT => Some(Theme::Light),
        DARK => Some(Theme::Dark),
        _ => None,
    }
}

/// Tema guardado, o `None` si no hay archivo o su contenido no es válido.
pub fn load(path: &Path) -> Option<Theme> {
    // El archivo correcto mide pocos bytes; uno enorme no es nuestro.
    if fs::metadata(path).ok()?.len() > 64 {
        return None;
    }
    parse(&fs::read_to_string(path).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_themes() {
        assert_eq!(parse("claro"), Some(Theme::Light));
        assert_eq!(parse("nocturno"), Some(Theme::Dark));
    }

    #[test]
    fn tolerates_surrounding_whitespace() {
        assert_eq!(parse("nocturno\r\n"), Some(Theme::Dark));
        assert_eq!(parse("  claro "), Some(Theme::Light));
    }

    #[test]
    fn rejects_anything_else() {
        for text in ["", "oscuro", "Claro", "claro nocturno", "1"] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }
}

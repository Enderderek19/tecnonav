//! Listas de filtros: cuáles se usan y cómo se valida su texto.

use std::fmt;

/// Tamaño máximo de una lista, ya descomprimida (25 MiB).
pub(crate) const MAX_LIST_BYTES: usize = 25 * 1024 * 1024;
/// Reglas mínimas para aceptar una lista como tal.
pub(crate) const MIN_RULES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Content,
    Threats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListSource {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub kind: ListKind,
    /// Puede usar reglas «de confianza» (`trusted-*`), que reescriben respuestas de la red de
    /// la página. Solo las listas de uBlock Origin, como en uBlock Origin y Brave.
    pub trusted: bool,
}

/// Listas con las que sale el navegador.
pub fn default_lists() -> Vec<ListSource> {
    vec![
        ListSource {
            id: "easylist",
            name: "EasyList",
            url: "https://easylist.to/easylist/easylist.txt",
            kind: ListKind::Content,
            trusted: false,
        },
        ListSource {
            id: "easyprivacy",
            name: "EasyPrivacy",
            url: "https://easylist.to/easylist/easyprivacy.txt",
            kind: ListKind::Content,
            trusted: false,
        },
        ListSource {
            id: "easylist-spanish",
            name: "EasyList Spanish",
            url: "https://easylist-downloads.adblockplus.org/easylistspanish.txt",
            kind: ListKind::Content,
            trusted: false,
        },
        // uBlock Origin (GPL-3.0): se bajan al usarse, nunca van en el instalador. Traen las
        // reglas de YouTube y de los sitios de noticias. `filters.min.txt` ya incluye sus
        // partes por año.
        ListSource {
            id: "ubo-filters",
            name: "uBlock filters",
            url: "https://ublockorigin.github.io/uAssets/filters/filters.min.txt",
            kind: ListKind::Content,
            trusted: true,
        },
        ListSource {
            id: "ubo-privacy",
            name: "uBlock filters – Privacy",
            url: "https://ublockorigin.github.io/uAssets/filters/privacy.txt",
            kind: ListKind::Content,
            trusted: true,
        },
        ListSource {
            id: "ubo-quick-fixes",
            name: "uBlock filters – Quick fixes",
            url: "https://ublockorigin.github.io/uAssets/filters/quick-fixes.txt",
            kind: ListKind::Content,
            trusted: true,
        },
        ListSource {
            id: "ubo-unbreak",
            name: "uBlock filters – Unbreak",
            url: "https://ublockorigin.github.io/uAssets/filters/unbreak.txt",
            kind: ListKind::Content,
            trusted: true,
        },
        ListSource {
            id: "urlhaus",
            name: "URLhaus (malware)",
            url: "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-ag-online.txt",
            kind: ListKind::Threats,
            trusted: false,
        },
        ListSource {
            id: "phishing",
            name: "Phishing (malware-filter)",
            url: "https://malware-filter.gitlab.io/malware-filter/phishing-filter-ag.txt",
            kind: ListKind::Threats,
            trusted: false,
        },
    ]
}

/// Por qué una lista no sirve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListError {
    /// La dirección no es `https://`.
    NotHttps,
    /// No se pudo bajar (red, certificado, estado HTTP, tiempo agotado).
    Network,
    Empty,
    TooLarge,
    NotUtf8,
    /// Parece una página HTML o contiene bytes nulos.
    NotAList,
    /// Menos reglas que [`MIN_RULES`].
    TooFewRules,
}

impl fmt::Display for ListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotHttps => "la dirección no es https",
            Self::Network => "no se pudo descargar",
            Self::Empty => "lista vacía",
            Self::TooLarge => "lista demasiado grande",
            Self::NotUtf8 => "la lista no es UTF-8",
            Self::NotAList => "no parece una lista de filtros",
            Self::TooFewRules => "la lista tiene muy pocas reglas",
        })
    }
}

impl std::error::Error for ListError {}

/// Valida los bytes de una lista y los devuelve como texto. Nunca interpreta su contenido:
/// solo revisa tamaño, codificación y que no sea una página de error.
pub(crate) fn validate_list(bytes: Vec<u8>) -> Result<String, ListError> {
    if bytes.is_empty() {
        return Err(ListError::Empty);
    }
    if bytes.len() > MAX_LIST_BYTES {
        return Err(ListError::TooLarge);
    }
    let mut text = String::from_utf8(bytes).map_err(|_| ListError::NotUtf8)?;
    // El BOM se quita del texto que se devuelve, no solo para validar: si se queda, la
    // primera regla de la lista empieza con él y nunca coincide.
    if text.starts_with('\u{feff}') {
        text.drain(..'\u{feff}'.len_utf8());
    }
    let body = text.as_str();
    if body.trim().is_empty() {
        return Err(ListError::Empty);
    }
    if body.trim_start().starts_with('<') || body.contains('\0') {
        return Err(ListError::NotAList);
    }
    if rule_lines(body).take(MIN_RULES).count() < MIN_RULES {
        return Err(ListError::TooFewRules);
    }
    Ok(text)
}

/// Líneas de regla: sin vacías, comentarios (`!`) ni cabeceras (`[`).
fn rule_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('['))
}

/// Cuántas reglas tiene una lista.
pub(crate) fn count_rules(text: &str) -> usize {
    rule_lines(text).count()
}

/// ¿Una lista nueva se encogió tanto frente a la copia guardada que parece dañada (servidor
/// caído que responde a medias, página de mantenimiento en texto plano)? Se exige que la
/// anterior tuviera un tamaño real, para que una lista chica pueda cambiar libremente.
pub(crate) fn shrank_too_much(old_rules: usize, new_rules: usize) -> bool {
    old_rules >= 100 && new_rules < old_rules / 2
}

/// Los identificadores de lista se usan como nombre de archivo: solo `a-z`, `0-9`, `-` y `_`.
pub(crate) fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(n: usize) -> String {
        (0..n).map(|i| format!("||ads{i}.example^\n")).collect()
    }

    #[test]
    fn accepts_a_filter_list() {
        let text = format!("[Adblock Plus 2.0]\n! Title: x\n{}", rules(20));
        assert_eq!(validate_list(text.clone().into_bytes()), Ok(text));
    }

    #[test]
    fn accepts_bom() {
        let text = format!("\u{feff}! Title: x\n{}", rules(20));
        assert!(validate_list(text.into_bytes()).is_ok());
    }

    #[test]
    fn a_list_that_shrank_by_half_looks_damaged() {
        assert!(shrank_too_much(100_000, 10));
        assert!(shrank_too_much(1_000, 499));
        assert!(!shrank_too_much(1_000, 500));
        assert!(!shrank_too_much(1_000, 5_000));
        // Una lista chica puede cambiar sin freno.
        assert!(!shrank_too_much(50, 10));
        assert_eq!(count_rules("! c\n[x]\n\na\n b \n"), 2);
    }

    #[test]
    fn strips_the_bom_so_the_first_rule_still_matches() {
        let body = rules(20);
        let text = format!("\u{feff}{body}");
        assert_eq!(validate_list(text.into_bytes()), Ok(body));
    }

    #[test]
    fn rejects_html() {
        let html = format!("<!DOCTYPE html><html>{}</html>", rules(50));
        assert_eq!(validate_list(html.into_bytes()), Err(ListError::NotAList));
        let html = format!("\n  <html>\n{}", rules(50));
        assert_eq!(validate_list(html.into_bytes()), Err(ListError::NotAList));
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(validate_list(Vec::new()), Err(ListError::Empty));
        assert_eq!(validate_list(b" \n\n ".to_vec()), Err(ListError::Empty));
    }

    #[test]
    fn rejects_non_utf8() {
        let mut bytes = rules(20).into_bytes();
        bytes.push(0xff);
        assert_eq!(validate_list(bytes), Err(ListError::NotUtf8));
    }

    #[test]
    fn rejects_too_large() {
        let bytes = vec![b'a'; MAX_LIST_BYTES + 1];
        assert_eq!(validate_list(bytes), Err(ListError::TooLarge));
    }

    #[test]
    fn rejects_too_few_rules() {
        assert_eq!(
            validate_list(format!("! solo comentarios\n{}", rules(3)).into_bytes()),
            Err(ListError::TooFewRules)
        );
    }

    #[test]
    fn rejects_nul_bytes() {
        let text = format!("{}\0", rules(20));
        assert_eq!(validate_list(text.into_bytes()), Err(ListError::NotAList));
    }

    #[test]
    fn safe_ids() {
        assert!(is_safe_id("easylist-spanish"));
        assert!(!is_safe_id(""));
        assert!(!is_safe_id("../x"));
        assert!(!is_safe_id("a/b"));
        assert!(!is_safe_id("A"));
    }

    #[test]
    fn default_lists_are_https_with_safe_ids() {
        let lists = default_lists();
        assert_eq!(lists.len(), 9);
        for l in &lists {
            assert!(l.url.starts_with("https://"));
            assert!(is_safe_id(l.id));
            // Solo las de uBlock Origin pueden usar reglas «de confianza».
            assert_eq!(
                l.trusted,
                l.url.starts_with("https://ublockorigin.github.io/uAssets/"),
                "{}",
                l.id
            );
            assert!(!(l.trusted && l.kind == ListKind::Threats));
        }
        assert_eq!(
            lists.iter().filter(|l| l.kind == ListKind::Threats).count(),
            2
        );
    }
}

//! Convierte los scriptlets y redirecciones de uBlock Origin a `adblock::resources::Resource`.
//!
//! Sin motor de JavaScript: un escáner mínimo (cadenas, plantillas, comentarios, expresiones
//! regulares y llaves balanceadas) saca cada función registrada con `registerScriptlet` o
//! `builtinScriptlets.push`, y `redirect-resources.js` da los nombres de las redirecciones.
//! Nace del prototipo del spike S1.
//!
//! Las entradas son archivos de uBlock Origin ya verificados por huella (`ubo.rs`), pero el
//! convertidor no confía en ellas: nada aquí puede entrar en pánico (en release un pánico
//! cierra el navegador). Por eso el módulo prohíbe índices y cortes sin comprobar.

#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

use std::collections::{HashMap, HashSet};

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};

use crate::engines::TRUSTED;

/// Largo máximo de un nombre o alias de recurso.
const MAX_NAME_LEN: usize = 100;

// ---------------------------------------------------------------------------------------------
// base64 estándar, con relleno
// ---------------------------------------------------------------------------------------------

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    let symbol = |n: u32| char::from(BASE64.get((n & 63) as usize).copied().unwrap_or(b'A'));
    for chunk in data.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        out.push(symbol(n >> 18));
        out.push(symbol(n >> 12));
        out.push(if chunk.len() > 1 { symbol(n >> 6) } else { '=' });
        out.push(if chunk.len() > 2 { symbol(n) } else { '=' });
    }
    out
}

fn base64_value(c: u8) -> Option<u32> {
    let v = match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    };
    Some(u32::from(v))
}

/// Decodifica base64 estándar con relleno. `None` si el texto no es base64 válido.
pub(crate) fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let (chunks, rest) = text.as_bytes().as_chunks::<4>();
    if !rest.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(chunks.len() * 3);
    let blocks = chunks.len();
    for (n, chunk) in chunks.iter().enumerate() {
        let pad = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && n + 1 != blocks) {
            return None;
        }
        let mut acc = 0u32;
        for &c in chunk.iter().take(4 - pad) {
            acc = (acc << 6) | base64_value(c)?;
        }
        acc <<= 6 * pad as u32;
        out.extend_from_slice(acc.to_be_bytes().get(1..4 - pad)?);
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Escáner mínimo de JS: cadenas, plantillas, comentarios, regex, llaves balanceadas
// ---------------------------------------------------------------------------------------------

/// Byte en `i`, o 0 pasado el final (0 no aparece en el código que se busca).
fn at(b: &[u8], i: usize) -> u8 {
    b.get(i).copied().unwrap_or(0)
}

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

/// `b[i]` abre una cadena. Devuelve el índice siguiente al cierre, o `None` si no cierra.
fn skip_quoted(b: &[u8], i: usize) -> Option<usize> {
    let q = at(b, i);
    let mut i = i + 1;
    while i < b.len() {
        match at(b, i) {
            b'\\' => i += 2,
            c if c == q => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn skip_template(b: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < b.len() {
        match at(b, i) {
            b'\\' => i += 2,
            b'`' => return i + 1,
            b'$' if at(b, i + 1) == b'{' => {
                i = match_close(b, i + 1).map_or(b.len(), |e| e + 1);
            }
            _ => i += 1,
        }
    }
    b.len()
}

fn skip_regex(b: &[u8], mut i: usize) -> usize {
    i += 1;
    let mut in_class = false;
    while i < b.len() {
        match at(b, i) {
            b'\\' => i += 2,
            b'[' => {
                in_class = true;
                i += 1;
            }
            b']' => {
                in_class = false;
                i += 1;
            }
            b'/' if !in_class => return i + 1,
            b'\n' => return i,
            _ => i += 1,
        }
    }
    b.len()
}

/// `b[open]` es `{`, `(` o `[`. Devuelve el índice del cierre correspondiente.
fn match_close(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = open;
    let mut prev_sig: u8 = b'(';
    // Palabra anterior, sin copiarla: decide si una `/` abre una expresión regular.
    let mut prev_word: &[u8] = b"";
    while i < b.len() {
        let c = at(b, i);
        match c {
            b'\'' | b'"' => {
                i = skip_quoted(b, i).unwrap_or(b.len());
                prev_sig = b'"';
                prev_word = b"";
                continue;
            }
            b'`' => {
                i = skip_template(b, i);
                prev_sig = b'"';
                prev_word = b"";
                continue;
            }
            b'/' => {
                match at(b, i + 1) {
                    b'/' => {
                        while i < b.len() && at(b, i) != b'\n' {
                            i += 1;
                        }
                        continue;
                    }
                    b'*' => {
                        i += 2;
                        while i + 1 < b.len() && !(at(b, i) == b'*' && at(b, i + 1) == b'/') {
                            i += 1;
                        }
                        i += 2;
                        continue;
                    }
                    _ => {}
                }
                let regex_ok =
                    matches!(
                        prev_sig,
                        b'(' | b','
                            | b'='
                            | b':'
                            | b'['
                            | b'!'
                            | b'&'
                            | b'|'
                            | b'?'
                            | b'{'
                            | b'}'
                            | b';'
                            | b'+'
                            | b'-'
                            | b'*'
                            | b'%'
                            | b'<'
                            | b'>'
                            | b'~'
                            | b'^'
                    ) || matches!(prev_word, b"return" | b"typeof" | b"case" | b"in" | b"of");
                if regex_ok {
                    i = skip_regex(b, i);
                    prev_sig = b'"';
                    prev_word = b"";
                    continue;
                }
                prev_sig = b'/';
                prev_word = b"";
                i += 1;
                continue;
            }
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        if is_ident_byte(c) {
            let s = i;
            while i < b.len() && is_ident_byte(at(b, i)) {
                i += 1;
            }
            prev_word = b.get(s..i).unwrap_or_default();
            prev_sig = b'a';
            continue;
        }
        if !c.is_ascii_whitespace() {
            prev_sig = c;
            prev_word = b"";
        }
        i += 1;
    }
    None
}

fn find_from(hay: &str, needle: &str, from: usize) -> Option<usize> {
    hay.get(from..)?.find(needle).map(|p| p + from)
}

fn line_end(src: &str, pos: usize) -> usize {
    find_from(src, "\n", pos).unwrap_or(src.len())
}

fn leading_ident(s: &str) -> String {
    s.bytes()
        .take_while(|c| is_ident_byte(*c))
        .map(char::from)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Extracción de declaraciones y detalles de registro
// ---------------------------------------------------------------------------------------------

/// Declaraciones de nivel superior (`function`/`class`, con o sin `export`/`async`).
fn find_decls(src: &str) -> Vec<(String, String)> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < src.len() {
        let end_of_line = line_end(src, pos);
        let line = src.get(pos..end_of_line).unwrap_or_default();
        let (rest, skip) = match line.strip_prefix("export ") {
            Some(r) => (r, 7),
            None => (line, 0),
        };
        let (is_fn, after) = if let Some(r) = rest
            .strip_prefix("function ")
            .or_else(|| rest.strip_prefix("async function "))
        {
            (true, r)
        } else if let Some(r) = rest.strip_prefix("class ") {
            (false, r)
        } else {
            pos = end_of_line + 1;
            continue;
        };
        let ident = leading_ident(after.trim_start());
        if ident.is_empty() {
            pos = end_of_line + 1;
            continue;
        }
        let start = pos + skip;
        let end = if is_fn {
            find_from(src, "(", start)
                .and_then(|p| match_close(b, p))
                .and_then(|pc| find_from(src, "{", pc))
                .and_then(|ob| match_close(b, ob))
        } else {
            find_from(src, "{", start).and_then(|ob| match_close(b, ob))
        };
        if let Some(e) = end
            && let Some(code) = src.get(start..=e)
        {
            out.push((ident, code.to_owned()));
            pos = e + 1;
            continue;
        }
        pos = end_of_line + 1;
    }
    out
}

#[derive(Debug, Default, Clone)]
struct Entry {
    /// Identificador JS de la función (para buscar su código).
    ident: String,
    name: String,
    aliases: Vec<String>,
    /// Dependencias: nombres ya canónicos (push) o identificadores (register).
    deps: Vec<String>,
    deps_are_idents: bool,
    requires_trust: bool,
    isolated: bool,
}

/// Posición justo después de `clave:` en un objeto de detalles.
fn key_pos(details: &str, key: &str) -> Option<usize> {
    let b = details.as_bytes();
    let mut from = 0;
    while let Some(p) = find_from(details, key, from) {
        let before_ok = p == 0 || !is_ident_byte(at(b, p - 1));
        let mut q = p + key.len();
        if before_ok && q < b.len() && !is_ident_byte(at(b, q)) {
            while at(b, q).is_ascii_whitespace() {
                q += 1;
            }
            if at(b, q) == b':' {
                return Some(q + 1);
            }
        }
        from = p + key.len();
    }
    None
}

/// Cadena entre comillas desde `from` (saltando espacios): (contenido, índice tras el cierre).
fn parse_quoted(s: &str, from: usize) -> Option<(String, usize)> {
    let b = s.as_bytes();
    let mut i = from;
    while at(b, i).is_ascii_whitespace() {
        i += 1;
    }
    if !matches!(at(b, i), b'\'' | b'"') {
        return None;
    }
    let end = skip_quoted(b, i)?;
    Some((s.get(i + 1..end - 1)?.to_owned(), end))
}

fn get_str(details: &str, key: &str) -> Option<String> {
    parse_quoted(details, key_pos(details, key)?).map(|x| x.0)
}

fn is_true(details: &str, key: &str) -> bool {
    key_pos(details, key)
        .and_then(|p| details.get(p..))
        .is_some_and(|rest| rest.trim_start().starts_with("true"))
}

/// Lista `[ a, 'b', ... ]` o una sola cadena. Devuelve (elementos, hay_identificadores).
fn get_list(details: &str, key: &str) -> (Vec<String>, bool) {
    let Some(mut i) = key_pos(details, key) else {
        return (vec![], false);
    };
    let b = details.as_bytes();
    while at(b, i).is_ascii_whitespace() {
        i += 1;
    }
    if let Some((s, _)) = parse_quoted(details, i) {
        return (vec![s], false);
    }
    if at(b, i) != b'[' {
        return (vec![], false);
    }
    let Some(inner) = match_close(b, i).and_then(|close| details.get(i + 1..close)) else {
        return (vec![], false);
    };
    let ib = inner.as_bytes();
    let (mut out, mut idents) = (Vec::new(), false);
    let mut j = 0;
    while j < ib.len() {
        let c = at(ib, j);
        if c == b'\'' || c == b'"' {
            let Some((s, e)) = parse_quoted(inner, j) else {
                break;
            };
            out.push(s);
            j = e;
        } else if c == b'/' && at(ib, j + 1) == b'*' {
            j = find_from(inner, "*/", j).map_or(ib.len(), |p| p + 2);
        } else if c == b'/' && at(ib, j + 1) == b'/' {
            j = find_from(inner, "\n", j).map_or(ib.len(), |p| p + 1);
        } else if is_ident_byte(c) {
            let s = j;
            while j < ib.len() && is_ident_byte(at(ib, j)) {
                j += 1;
            }
            out.push(inner.get(s..j).unwrap_or_default().to_owned());
            idents = true;
        } else {
            j += 1;
        }
    }
    (out, idents)
}

fn entry_from_details(details: &str, ident: String) -> Option<Entry> {
    let name = get_str(details, "name")?;
    let (aliases, _) = get_list(details, "aliases");
    let (deps, deps_are_idents) = get_list(details, "dependencies");
    Some(Entry {
        ident,
        name,
        aliases,
        deps,
        deps_are_idents,
        requires_trust: is_true(details, "requiresTrust"),
        isolated: get_str(details, "world").is_some_and(|w| w == "ISOLATED"),
    })
}

/// Entradas de un archivo: `registerScriptlet(fn, {..})` y `builtinScriptlets.push({..})`.
fn find_entries(src: &str) -> Vec<Entry> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < src.len() {
        let end_of_line = line_end(src, pos);
        let line = src.get(pos..end_of_line).unwrap_or_default();
        let found = if let Some(rest) = line.strip_prefix("registerScriptlet(") {
            let ident = leading_ident(rest);
            (!ident.is_empty()).then_some(ident)
        } else if line.starts_with("builtinScriptlets.push(") {
            Some(String::new())
        } else {
            None
        };
        if let Some(ident) = found
            && let Some(ob) = find_from(src, "{", pos)
            && let Some(cb) = match_close(b, ob)
            && let Some(details) = src.get(ob..=cb)
        {
            let ident = if ident.is_empty() {
                get_str_ident(details, "fn").unwrap_or_default()
            } else {
                ident
            };
            if let Some(e) = entry_from_details(details, ident) {
                out.push(e);
            }
            pos = cb + 1;
            continue;
        }
        pos = end_of_line + 1;
    }
    out
}

fn get_str_ident(details: &str, key: &str) -> Option<String> {
    let rest = details.get(key_pos(details, key)?..)?;
    let s = leading_ident(rest.trim_start());
    (!s.is_empty()).then_some(s)
}

/// Scriptlets que solo pueden usar las listas de confianza, por su nombre (`trusted-…`).
pub(crate) fn needs_trust(name: &str) -> bool {
    name.starts_with("trusted-") || name.starts_with("trusted_")
}

/// Nombre o alias aceptable: letras, cifras y `. - _ : /` (hay alias como
/// `abp-resource:blank-js` o `google-analytics.com/analytics.js`). Sin espacios, comas ni
/// tabuladores: el formato de la caché en disco no necesita escapes.
pub(crate) fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_' | b':' | b'/'))
}

// ---------------------------------------------------------------------------------------------
// Convertidor
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default)]
pub(crate) struct Report {
    pub scriptlets: usize,
    pub fns: usize,
    pub trusted: usize,
    pub isolated: usize,
    pub redirects: usize,
    pub script_bytes: usize,
    pub redirect_bytes: usize,
    /// Qué se omitió y por qué (solo nombres de recursos de uBlock Origin).
    pub failures: Vec<String>,
}

/// Recursos convertidos, separados: los guiones y funciones se inyectan en páginas; las
/// redirecciones son cuerpos que reemplazan una petición bloqueada.
#[derive(Clone, Default)]
pub(crate) struct UboResources {
    pub scriptlets: Vec<Resource>,
    pub redirects: Vec<Resource>,
}

pub(crate) struct Converted {
    pub resources: UboResources,
    pub report: Report,
}

/// `js_files`: (nombre, texto) de `src/js/resources/*.js`, más `arglist-parser.js` y
/// `jsonpath.js`. `redirect_map`: texto de `redirect-resources.js`. `assets`: (nombre, bytes) de
/// `web_accessible_resources/`.
pub(crate) fn from_ubo_files(
    js_files: &[(String, String)],
    redirect_map: &str,
    assets: &[(String, Vec<u8>)],
) -> Converted {
    let mut report = Report::default();
    let mut decls: HashMap<String, String> = HashMap::new();
    let mut entries: Vec<Entry> = Vec::new();
    for (_, src) in js_files {
        for (id, code) in find_decls(src) {
            decls.entry(id).or_insert(code);
        }
        entries.extend(find_entries(src));
    }
    let ident_to_name: HashMap<&str, &str> = entries
        .iter()
        .filter(|e| !e.ident.is_empty())
        .map(|e| (e.ident.as_str(), e.name.as_str()))
        .collect();

    let mut used: HashSet<String> = HashSet::new();
    let mut out = UboResources::default();
    let mut needs_globals = false;

    for e in &entries {
        if !is_safe_name(&e.name) {
            report.failures.push("nombre de scriptlet no válido".into());
            continue;
        }
        if used.contains(&e.name) {
            report
                .failures
                .push(format!("{}: nombre duplicado", e.name));
            continue;
        }
        let Some(code) = decls.get(&e.ident) else {
            report
                .failures
                .push(format!("{}: no se halló su función", e.name));
            continue;
        };
        let is_fn = e.name.ends_with(".fn");
        if !is_fn && !code.starts_with("function ") {
            report.failures.push(format!(
                "{}: no es 'function nombre(' (la inyección por plantilla no aplica)",
                e.name
            ));
            continue;
        }
        let mut deps = Vec::new();
        let mut bad_dep = false;
        for d in &e.deps {
            if e.deps_are_idents || !d.contains('.') {
                match ident_to_name.get(d.as_str()) {
                    Some(n) => deps.push((*n).to_owned()),
                    None => bad_dep = true,
                }
            } else if is_safe_name(d) {
                deps.push(d.clone());
            } else {
                bad_dep = true;
            }
        }
        if bad_dep {
            report
                .failures
                .push(format!("{}: dependencia sin registrar", e.name));
            continue;
        }
        if code.contains("scriptletGlobals") {
            needs_globals = true;
            deps.push("scriptlet-globals.fn".into());
        }
        let mut aliases = Vec::new();
        for a in &e.aliases {
            if !is_safe_name(a) || a == &e.name || used.contains(a) {
                report.failures.push(format!("{}: alias que choca", e.name));
            } else {
                aliases.push(a.clone());
            }
        }
        used.insert(e.name.clone());
        used.extend(aliases.iter().cloned());
        report.script_bytes += code.len();
        // El nombre también manda: si una versión futura de uBlock Origin cambia cómo marca
        // `requiresTrust`, un `trusted-*` no queda al alcance de las listas comunes.
        let permission = if e.requires_trust || needs_trust(&e.name) {
            report.trusted += 1;
            TRUSTED
        } else {
            PermissionMask::default()
        };
        if e.isolated {
            report.isolated += 1;
        }
        if is_fn {
            report.fns += 1;
        } else {
            report.scriptlets += 1;
        }
        out.scriptlets.push(Resource {
            name: e.name.clone(),
            aliases,
            kind: ResourceType::Mime(if is_fn {
                MimeType::FnJavascript
            } else {
                MimeType::ApplicationJavascript
            }),
            content: base64_encode(code.as_bytes()),
            dependencies: deps,
            permission,
        });
    }
    if needs_globals && !used.contains("scriptlet-globals.fn") {
        out.scriptlets.push(Resource {
            name: "scriptlet-globals.fn".into(),
            aliases: vec![],
            kind: ResourceType::Mime(MimeType::FnJavascript),
            content: base64_encode(b"var scriptletGlobals = {};"),
            dependencies: vec![],
            permission: PermissionMask::default(),
        });
        used.insert("scriptlet-globals.fn".into());
        report.fns += 1;
    }

    // Redirecciones: `redirect-resources.js` + archivos de web_accessible_resources.
    let asset_map: HashMap<&str, &Vec<u8>> = assets.iter().map(|(n, d)| (n.as_str(), d)).collect();
    let rb = redirect_map.as_bytes();
    let mut pos = 0;
    while let Some(p) = find_from(redirect_map, "\n    [ '", pos) {
        let Some((name, after)) = parse_quoted(redirect_map, p + 7) else {
            break;
        };
        let Some(ob) = find_from(redirect_map, "{", after) else {
            break;
        };
        let Some(cb) = match_close(rb, ob) else { break };
        pos = cb + 1;
        let d = redirect_map.get(ob..=cb).unwrap_or_default();
        if !is_safe_name(&name) {
            report
                .failures
                .push("redirección con nombre no válido".into());
            continue;
        }
        let Some(bytes) = asset_map.get(name.as_str()) else {
            report
                .failures
                .push(format!("redirección {name}: archivo ausente"));
            continue;
        };
        if key_pos(d, "params").is_some() || (name.ends_with(".html") && name != "noop.html") {
            report.failures.push(format!(
                "redirección {name}: pide parámetros o una página interactiva, omitida"
            ));
            continue;
        }
        if used.contains(&name) {
            report.failures.push(format!(
                "redirección {name}: choca con un scriptlet del mismo nombre"
            ));
            continue;
        }
        let mime = if name == "empty" {
            MimeType::TextPlain
        } else {
            MimeType::from_extension(&name)
        };
        let (aliases_raw, _) = get_list(d, "alias");
        let mut aliases = Vec::new();
        for a in aliases_raw {
            if !is_safe_name(&a) || used.contains(&a) || a == name {
                report
                    .failures
                    .push(format!("redirección {name}: alias que choca"));
            } else {
                aliases.push(a);
            }
        }
        used.insert(name.clone());
        used.extend(aliases.iter().cloned());
        report.redirects += 1;
        report.redirect_bytes += bytes.len();
        let trusted = is_true(d, "requiresTrust") || needs_trust(&name);
        out.redirects.push(Resource {
            name,
            aliases,
            kind: ResourceType::Mime(mime),
            content: base64_encode(bytes),
            dependencies: vec![],
            permission: if trusted {
                TRUSTED
            } else {
                PermissionMask::default()
            },
        });
    }
    Converted {
        resources: out,
        report,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn trusted_names_always_need_trust() {
        assert!(needs_trust("trusted-replace-xhr-response"));
        assert!(needs_trust("trusted-set-constant.js"));
        assert!(needs_trust("trusted_click"));
        assert!(!needs_trust("set-constant"));
        assert!(!needs_trust("json-prune"));
        assert!(!needs_trust("untrusted-x"));
    }
    use adblock::Engine;
    use adblock::FilterSet;
    use adblock::lists::ParseOptions;
    use adblock::request::Request;

    #[test]
    fn base64_rfc4648() {
        for (plain, coded) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64_encode(plain), coded);
            assert_eq!(base64_decode(coded).as_deref(), Some(plain));
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(base64_decode(&base64_encode(&all)), Some(all));
    }

    #[test]
    fn base64_rejects_broken_text() {
        for bad in ["Zg=", "Zg==Zg==", "Z===", "Zm9v!", "=Zg=", "Zm 9"] {
            assert_eq!(base64_decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn scanner_respects_strings_and_regex() {
        let src = "function f(a = '}') { const r = /[}]/; return `x${ {a:1}.a }}`; }\nrest";
        let d = find_decls(src);
        assert_eq!(d.len(), 1);
        assert!(d[0].1.ends_with("}`; }"), "{}", d[0].1);
    }

    /// Juego mínimo con la forma de los archivos de uBlock Origin (no es su código).
    /// (archivos JS, `redirect-resources.js`, archivos de redirección).
    pub(crate) type Sample = (Vec<(String, String)>, String, Vec<(String, Vec<u8>)>);

    pub(crate) fn sample() -> Sample {
        let base = "\
export const registeredScriptlets = [];
export const registerScriptlet = (fn, details) => { registeredScriptlets.push(fn); };
";
        let safe = "\
import { registerScriptlet } from './base.js';
export function safeSelf() {
    if ( scriptletGlobals.safeSelf ) { return scriptletGlobals.safeSelf; }
    const s = { log: '}', re: /[{]/ };
    scriptletGlobals.safeSelf = s;
    return s;
}
registerScriptlet(safeSelf, {
    name: 'safe-self.fn',
});
";
        let set = "\
import { registerScriptlet } from './base.js';
import { safeSelf } from './safe-self.js';
function setConstantFn(chain = '', value = '') {
    const safe = safeSelf();
    window.__tn = `${chain}=${value}`;
}
registerScriptlet(setConstantFn, {
    name: 'set-constant.fn',
    dependencies: [
        safeSelf,
    ],
});
function setConstant(...args) {
    setConstantFn(...args);
}
registerScriptlet(setConstant, {
    name: 'set-constant.js',
    aliases: [ 'set.js', 'set' ],
    dependencies: [ setConstantFn ],
});
function trustedSetConstant(...args) {
    setConstantFn(...args);
}
registerScriptlet(trustedSetConstant, {
    name: 'trusted-set-constant.js',
    requiresTrust: true,
    dependencies: [ setConstantFn ],
});
";
        let map = "\
export default new Map([
    [ 'noop.js', {
        alias: [ 'noopjs' ],
        data: 'text',
    } ],
    [ '1x1.gif', {
        alias: '1x1-transparent.gif',
    } ],
    [ 'click2load.html', {
        params: [ 'aliasURL', 'url' ],
    } ],
]);
";
        (
            vec![
                ("base.js".into(), base.into()),
                ("safe-self.js".into(), safe.into()),
                ("set-constant.js".into(), set.into()),
            ],
            map.into(),
            vec![
                ("noop.js".into(), b"(function(){})();".to_vec()),
                ("1x1.gif".into(), b"GIF89a\x01\x00\x01\x00".to_vec()),
                ("click2load.html".into(), b"<html></html>".to_vec()),
            ],
        )
    }

    #[test]
    fn converts_scriptlets_dependencies_and_redirects() {
        let (js, map, assets) = sample();
        let conv = from_ubo_files(&js, &map, &assets);
        let r = &conv.report;
        assert_eq!((r.scriptlets, r.fns, r.trusted, r.redirects), (2, 3, 1, 2));
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert!(r.failures[0].contains("click2load.html"));
        let names: Vec<&str> = conv
            .resources
            .scriptlets
            .iter()
            .map(|r| r.name.as_str())
            .collect();
        assert!(names.contains(&"scriptlet-globals.fn"), "{names:?}");
        let set = conv
            .resources
            .scriptlets
            .iter()
            .find(|r| r.name == "set-constant.js")
            .unwrap();
        assert_eq!(set.aliases, ["set.js", "set"]);
        assert_eq!(set.dependencies, ["set-constant.fn"]);
    }

    fn engine(rules: &str, trusted: bool, resources: &UboResources) -> Engine {
        let mut set = FilterSet::new(false);
        let options = ParseOptions {
            permissions: if trusted {
                TRUSTED
            } else {
                PermissionMask::default()
            },
            ..ParseOptions::default()
        };
        set.add_filter_list(rules.to_owned(), options);
        let mut engine = Engine::new_with_filter_set(set);
        engine.use_resources(
            resources
                .scriptlets
                .iter()
                .chain(&resources.redirects)
                .cloned(),
        );
        engine
    }

    #[test]
    fn the_engine_injects_scriptlets_and_respects_trust() {
        let (js, map, assets) = sample();
        let res = from_ubo_files(&js, &map, &assets).resources;
        let rules = "example.com##+js(set, a, 1)\nexample.com##+js(trusted-set-constant, b, 2)\n";
        let page = "https://www.example.com/";

        let plain = engine(rules, false, &res)
            .url_cosmetic_resources(page)
            .injected_script;
        assert!(plain.contains("setConstant("), "{plain}");
        assert!(plain.contains("safeSelf"), "falta la dependencia");
        assert!(plain.contains("scriptletGlobals"));
        assert!(
            !plain.contains("trustedSetConstant("),
            "trusted-* sin permiso"
        );

        let trusted = engine(rules, true, &res)
            .url_cosmetic_resources(page)
            .injected_script;
        assert!(trusted.contains("trustedSetConstant("), "{trusted}");
    }

    #[test]
    fn the_engine_redirects_to_a_converted_body() {
        let (js, map, assets) = sample();
        let res = from_ubo_files(&js, &map, &assets).resources;
        let e = engine("||ads.example^$script,redirect=noopjs\n", false, &res);
        let rq = Request::new(
            "https://ads.example/x.js",
            "https://site.example/",
            "script",
            "get",
        )
        .unwrap();
        let result = e.check_network_request(&rq);
        let url = result.redirect.unwrap();
        let body = url
            .strip_prefix("data:application/javascript;base64,")
            .unwrap();
        assert_eq!(base64_decode(body).unwrap(), b"(function(){})();".to_vec());
    }

    #[test]
    fn broken_input_never_panics() {
        let (js, map, assets) = sample();
        // Cada prefijo de cada archivo: comillas, plantillas, comentarios y llaves sin cerrar,
        // incluida la comilla abierta como último byte.
        for (i, (name, text)) in js.iter().enumerate() {
            for cut in (0..=text.len()).filter(|&c| text.is_char_boundary(c)) {
                let mut files = js.clone();
                files[i] = (name.clone(), text[..cut].to_owned());
                let _ = from_ubo_files(&files, &map, &assets);
            }
        }
        for cut in (0..=map.len()).filter(|&c| map.is_char_boundary(c)) {
            let _ = from_ubo_files(&js, &map[..cut], &assets);
        }
        for odd in [
            "'",
            "\"",
            "`",
            "`${",
            "/*",
            "/[",
            "\\",
            "registerScriptlet(",
            "registerScriptlet(a, {",
            "registerScriptlet(a, { name: '",
            "builtinScriptlets.push({ name: 'x', fn: ",
            "function f(",
            "function f() {",
            "export class C {",
            "\n    [ '",
            "\n    [ 'a', {",
            "\n    [ 'a', { alias: [ '",
        ] {
            let files = vec![("x.js".to_owned(), odd.to_owned())];
            let _ = from_ubo_files(&files, odd, &assets);
        }
    }

    #[test]
    fn unsafe_names_are_dropped() {
        assert!(is_safe_name("trusted-replace-xhr-response.js"));
        assert!(is_safe_name("noop-0.1s.mp3"));
        assert!(is_safe_name("abp-resource:blank-js"));
        assert!(is_safe_name("google-analytics.com/analytics.js"));
        for bad in ["", "a,b", "a\tb", "a b", "a\nb", "ñ.js", &"x".repeat(101)] {
            assert!(!is_safe_name(bad), "{bad:?}");
        }
    }
}

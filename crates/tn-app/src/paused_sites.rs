//! Sitios con el bloqueo de anuncios en pausa: reglas de validación y formato anterior.
//!
//! La lista vive en el `ajustes.json` de la persona (ver `settings`). El archivo viejo
//! (`escudo-pausa.txt`, un host por línea) solo se lee una vez, para pasarlo al JSON.
//! Solo se guardan nombres de host, nunca direcciones completas.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

const FILE_NAME: &str = "escudo-pausa.txt";
/// Más que esto no es una lista hecha a mano: se ignora.
const MAX_BYTES: u64 = 64 * 1024;
pub const MAX_HOSTS: usize = 1000;
/// Largo máximo de un nombre de dominio.
const MAX_HOST_LEN: usize = 253;

pub fn path_in(persona_dir: &Path) -> PathBuf {
    persona_dir.join(FILE_NAME)
}

/// Un host tal como lo entrega `address::site_host`: minúsculas, letras, cifras, puntos,
/// guiones y, para IPv6, corchetes y dos puntos.
pub fn is_valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= MAX_HOST_LEN
        && host.bytes().all(|b| {
            b.is_ascii_lowercase()
                || b.is_ascii_digit()
                || matches!(b, b'.' | b'-' | b'[' | b']' | b':')
        })
}

fn parse(text: &str) -> HashSet<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| is_valid_host(line))
        .take(MAX_HOSTS)
        .map(str::to_owned)
        .collect()
}

/// Sitios del archivo viejo. Sin archivo, o con uno dañado o demasiado grande, la lista está
/// vacía.
pub fn load(path: &Path) -> HashSet<String> {
    let Ok(meta) = fs::metadata(path) else {
        return HashSet::new();
    };
    if meta.len() > MAX_BYTES {
        log::warn!("lista vieja de sitios en pausa demasiado grande; se ignora");
        return HashSet::new();
    }
    match fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(err) => {
            log::warn!("no se pudo leer la lista vieja de sitios en pausa: {err}");
            HashSet::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_one_host_per_line() {
        let hosts = parse("noticias.example\n[::1]\r\na-b.example\n");
        assert_eq!(hosts.len(), 3);
        assert!(hosts.contains("[::1]"));
    }

    #[test]
    fn drops_anything_that_is_not_a_host() {
        let text = "ok.example\r\nhttps://x.example/ruta\nCon Mayúsculas.example\n\n  sp.example  \n<script>\n";
        let hosts = parse(text);
        assert_eq!(hosts.len(), 2);
        assert!(hosts.contains("ok.example"));
        assert!(hosts.contains("sp.example"));
    }

    #[test]
    fn caps_the_number_of_hosts() {
        let text: String = (0..MAX_HOSTS + 50)
            .map(|i| format!("s{i}.example\n"))
            .collect();
        assert_eq!(parse(&text).len(), MAX_HOSTS);
    }

    #[test]
    fn missing_file_means_empty_list() {
        assert!(load(Path::new("no-existe/escudo-pausa.txt")).is_empty());
    }
}

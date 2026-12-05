//! Recursos de uBlock Origin: se bajan, se comprueba la huella de cada archivo, se convierten y
//! se guardan ya convertidos para no repetir el trabajo en cada arranque.
//!
//! ```text
//! <carpeta>\recursos-<versión>.txt   recursos convertidos (formato propio `tn-recursos 1`)
//! ```
//!
//! Los archivos de uBlock Origin (GPL-3.0) solo pasan por memoria: en disco queda lo convertido.
//! La versión y las huellas vienen de `recursos_manifiesto.rs`; un archivo con otra huella o
//! con otro tamaño se rechaza y no se usa ninguno. Nada de lo que se lee aquí puede causar un
//! pánico: un archivo dañado se descarta y se vuelve a bajar.

use std::fs;
use std::path::{Path, PathBuf};

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};

use crate::cache::atomic_write;
use crate::lists::ListError;
use crate::recursos_manifiesto::{BASE_URL, FILES, VERSION};
use crate::resources::{Converted, UboResources, base64_decode, from_ubo_files, is_safe_name};
use crate::sha256;

const HEADER: &str = "tn-recursos 1";
const FILE_PREFIX: &str = "recursos-";
/// Tope al leer la caché: lo convertido mide unos 650 KB.
const MAX_CACHE_BYTES: u64 = 8 * 1024 * 1024;
const REDIRECT_PREFIX: &str = "web_accessible_resources/";
const REDIRECT_MAP: &str = "js/redirect-resources.js";

/// Cómo se baja un archivo: (dirección, tamaño exacto esperado). En las pruebas, una respuesta fija.
pub(crate) type FetchFile<'a> = dyn Fn(&str, u64) -> Result<Vec<u8>, ListError> + 'a;

fn cache_path(dir: &Path) -> PathBuf {
    dir.join(format!("{FILE_PREFIX}{VERSION}.txt"))
}

/// Lee los recursos convertidos de la versión fijada. `None` si faltan o están dañados.
pub(crate) fn load(dir: &Path) -> Option<UboResources> {
    let path = cache_path(dir);
    let len = fs::metadata(&path).ok()?.len();
    if len > MAX_CACHE_BYTES {
        return None;
    }
    let text = fs::read_to_string(&path).ok()?;
    let parsed = parse(&text);
    if parsed.is_none() {
        log::warn!("caché de recursos de uBlock Origin descartada");
        let _ = fs::remove_file(&path);
    }
    parsed
}

/// Baja los archivos del manifiesto, comprueba tamaño y huella, los convierte y guarda el
/// resultado. Cualquier archivo que no coincida descarta todo el lote.
pub(crate) fn fetch_and_store(dir: &Path, fetch: &FetchFile<'_>) -> Result<UboResources, String> {
    let Converted { resources, report } = fetch_and_convert(fetch)?;
    log::info!(
        "recursos de uBlock Origin {VERSION}: {} scriptlets, {} funciones, {} redirecciones, {} omitidos",
        report.scriptlets,
        report.fns,
        report.redirects,
        report.failures.len()
    );
    for failure in &report.failures {
        log::debug!("recurso omitido: {failure}");
    }
    if resources.scriptlets.is_empty() {
        return Err("la conversión no dejó scriptlets".to_owned());
    }
    let text = serialize(&resources);
    atomic_write(&cache_path(dir), text.as_bytes()).map_err(|e| format!("sin guardar: {e}"))?;
    remove_other_versions(dir);
    Ok(resources)
}

/// Baja y comprueba todos los archivos del manifiesto y los convierte.
fn fetch_and_convert(fetch: &FetchFile<'_>) -> Result<Converted, String> {
    let mut js = Vec::new();
    let mut map = None;
    let mut assets = Vec::new();
    for (path, hash, size) in FILES {
        let url = format!("{BASE_URL}{path}");
        let bytes = fetch(&url, *size).map_err(|e| format!("{path}: {e}"))?;
        if bytes.len() as u64 != *size || sha256::hex(&bytes) != *hash {
            return Err(format!(
                "{path}: la huella no coincide con la de la versión {VERSION}"
            ));
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        if let Some(asset) = path.strip_prefix(REDIRECT_PREFIX) {
            assets.push((asset.to_owned(), bytes));
        } else {
            let text = String::from_utf8(bytes).map_err(|_| format!("{path}: no es UTF-8"))?;
            if *path == REDIRECT_MAP {
                map = Some(text);
            } else {
                js.push((name, text));
            }
        }
    }
    let map = map.ok_or_else(|| "falta redirect-resources.js en el manifiesto".to_owned())?;
    Ok(from_ubo_files(&js, &map, &assets))
}

/// Borra la caché de versiones anteriores de los recursos.
fn remove_other_versions(dir: &Path) {
    let keep = format!("{FILE_PREFIX}{VERSION}.txt");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(FILE_PREFIX) && name.ends_with(".txt") && name != keep {
            let _ = fs::remove_file(entry.path());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Formato en disco
//
//   tn-recursos 1 <versión> <sha256 del cuerpo>
//   <s|r>\t<nombre>\t<alias,…>\t<tipo MIME>\t<permiso>\t<dependencias,…>\t<base64>
//
// `s` es un guion o función para inyectar; `r`, una redirección. Los nombres solo llevan
// letras, cifras, `.`, `-` y `_` (`is_safe_name`), así que no hacen falta escapes.
// ---------------------------------------------------------------------------------------------

fn serialize(resources: &UboResources) -> String {
    let mut body = String::new();
    let groups = [("s", &resources.scriptlets), ("r", &resources.redirects)];
    for (tag, list) in groups {
        for r in list {
            let ResourceType::Mime(mime) = &r.kind else {
                continue;
            };
            let mime: &str = mime.into();
            body.push_str(&format!(
                "{tag}\t{}\t{}\t{mime}\t{}\t{}\t{}\n",
                r.name,
                r.aliases.join(","),
                r.permission.to_bits(),
                r.dependencies.join(","),
                r.content
            ));
        }
    }
    format!(
        "{HEADER} {VERSION} {}\n{body}",
        sha256::hex(body.as_bytes())
    )
}

fn names(field: &str) -> Option<Vec<String>> {
    if field.is_empty() {
        return Some(Vec::new());
    }
    field
        .split(',')
        .map(|n| is_safe_name(n).then(|| n.to_owned()))
        .collect()
}

fn parse_mime(text: &str) -> Option<MimeType> {
    let mime = MimeType::from(text);
    // Un tipo desconocido no sale de `from_ubo_files`: la caché está dañada.
    (!matches!(mime, MimeType::Unknown)).then_some(mime)
}

fn parse(text: &str) -> Option<UboResources> {
    let (first, body) = text.split_once('\n')?;
    let mut head = first.split(' ');
    let (h1, h2, version, hash) = (head.next()?, head.next()?, head.next()?, head.next()?);
    if format!("{h1} {h2}") != HEADER
        || version != VERSION
        || head.next().is_some()
        || sha256::hex(body.as_bytes()) != hash
    {
        return None;
    }
    let mut out = UboResources::default();
    for line in body.lines() {
        let mut f = line.split('\t');
        let (tag, name, aliases, mime, permission, deps, content) = (
            f.next()?,
            f.next()?,
            f.next()?,
            f.next()?,
            f.next()?,
            f.next()?,
            f.next()?,
        );
        if f.next().is_some() || !is_safe_name(name) || base64_decode(content).is_none() {
            return None;
        }
        let resource = Resource {
            name: name.to_owned(),
            aliases: names(aliases)?,
            kind: ResourceType::Mime(parse_mime(mime)?),
            content: content.to_owned(),
            dependencies: names(deps)?,
            permission: PermissionMask::from_bits(permission.parse().ok()?),
        };
        // Una caché editada no puede abrir un `trusted-*` a las listas comunes.
        let resource = if crate::resources::needs_trust(&resource.name) {
            Resource {
                permission: crate::engines::TRUSTED,
                ..resource
            }
        } else {
            resource
        };
        match tag {
            "s" => out.scriptlets.push(resource),
            "r" => out.redirects.push(resource),
            _ => return None,
        }
    }
    (!out.scriptlets.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::testutil::TempDir;
    use crate::resources::tests::sample;

    fn converted() -> UboResources {
        let (js, map, assets) = sample();
        from_ubo_files(&js, &map, &assets).resources
    }

    #[test]
    fn the_cache_round_trips() {
        let res = converted();
        let back = parse(&serialize(&res)).unwrap();
        let key = |r: &Resource| {
            (
                r.name.clone(),
                r.aliases.clone(),
                r.dependencies.clone(),
                r.content.clone(),
                r.permission.to_bits(),
            )
        };
        let a: Vec<_> = res
            .scriptlets
            .iter()
            .chain(&res.redirects)
            .map(key)
            .collect();
        let b: Vec<_> = back
            .scriptlets
            .iter()
            .chain(&back.redirects)
            .map(key)
            .collect();
        assert_eq!(a, b);
        assert_eq!(back.redirects.len(), res.redirects.len());
    }

    #[test]
    fn a_damaged_cache_is_rejected() {
        let text = serialize(&converted());
        // Un byte cambiado en el cuerpo: la huella del encabezado ya no coincide.
        let flipped = text.replacen("set-constant.js", "set-constant.jz", 1);
        assert!(parse(&flipped).is_none());
        // Cortado a la mitad.
        assert!(parse(&text[..text.len() / 2]).is_none());
        // Otra versión de uBlock Origin.
        assert!(parse(&text.replacen(VERSION, "0.0.1", 1)).is_none());
        assert!(parse("").is_none());
        assert!(parse("tn-recursos 1\n").is_none());
    }

    #[test]
    fn load_discards_and_deletes_a_damaged_file() {
        let t = TempDir::new("ubo-dañado");
        fs::write(cache_path(t.path()), "basura").unwrap();
        assert!(load(t.path()).is_none());
        assert!(!cache_path(t.path()).exists());
    }

    #[test]
    fn a_wrong_hash_rejects_the_whole_batch() {
        let t = TempDir::new("ubo-huella");
        let fetch = |_: &str, size: u64| Ok(vec![b'a'; size as usize]);
        let Err(err) = fetch_and_store(t.path(), &fetch) else {
            panic!("una huella distinta debe rechazar el lote");
        };
        assert!(err.contains("huella"), "{err}");
        assert!(!cache_path(t.path()).exists());
    }

    #[test]
    fn a_network_error_stores_nothing() {
        let t = TempDir::new("ubo-red");
        let fetch = |_: &str, _: u64| Err(ListError::Network);
        assert!(fetch_and_store(t.path(), &fetch).is_err());
        assert!(load(t.path()).is_none());
    }

    #[test]
    fn the_manifest_is_https_and_has_the_redirect_map() {
        assert!(BASE_URL.starts_with("https://raw.githubusercontent.com/gorhill/uBlock/"));
        assert!(BASE_URL.contains(VERSION));
        assert!(FILES.iter().any(|(p, _, _)| *p == REDIRECT_MAP));
        for (path, hash, size) in FILES {
            assert!(!path.contains(".."), "{path}");
            assert_eq!(hash.len(), 64, "{path}");
            assert!(*size > 0 || path.ends_with("empty"), "{path}");
        }
    }

    /// De punta a punta con la red: baja la versión fijada, comprueba y convierte.
    #[test]
    #[ignore = "baja los recursos de uBlock Origin de GitHub"]
    fn real_download_converts_youtube_rules() {
        let t = TempDir::new("ubo-real");
        let agent = crate::fetch::agent();
        let fetch = |url: &str, size: u64| crate::fetch::download_exact(&agent, url, size);
        let report = fetch_and_convert(&fetch).unwrap().report;
        eprintln!("{report:#?}");
        let res = fetch_and_store(t.path(), &fetch).unwrap();
        let back = load(t.path()).unwrap();
        if let Some(out) = std::env::var_os("TN_UBO_RECURSOS") {
            fs::create_dir_all(&out).unwrap();
            fs::copy(cache_path(t.path()), cache_path(Path::new(&out))).unwrap();
        }
        assert_eq!(back.scriptlets.len(), res.scriptlets.len());
        eprintln!(
            "scriptlets {} redirecciones {} caché {} KiB",
            res.scriptlets.len(),
            res.redirects.len(),
            fs::metadata(cache_path(t.path())).unwrap().len() / 1024
        );
    }
}

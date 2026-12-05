//! Páginas internas del navegador y sus archivos.
//!
//! Las páginas viven dentro del ejecutable. Al arrancar se escriben en una carpeta de datos
//! ([`materialize`]) y el navegador las sirve desde un origen propio ([`INTERNAL_HOST`]), que
//! no sale a la red. Así cargan fuentes y logos reales, llevan su política de contenido y
//! siguen el tema del navegador.

#![forbid(unsafe_code)]

mod bridge;
mod vault;

pub use bridge::*;
pub use vault::*;

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Nombre del origen interno. Dominio reservado: nunca resuelve en internet.
pub const INTERNAL_HOST: &str = "interno.tecnonav.example";

/// Origen de las páginas internas, sin barra final. Es el único que puede usar el puente.
pub const INTERNAL_ORIGIN: &str = "https://interno.tecnonav.example";

const INTERNAL_PREFIX: &str = "https://interno.tecnonav.example/";

/// Dirección de la página de nueva pestaña.
pub const NEW_TAB_URL: &str = "https://interno.tecnonav.example/nueva-pestana.html";

/// Dirección de la página de aviso de sitio peligroso.
pub const WARNING_URL: &str = "https://interno.tecnonav.example/aviso.html";

/// Dirección de la página de aviso para un sitio detenido. La dirección detenida va en el
/// fragmento, codificada, para que la página muestre su host sin que viaje a ningún lado.
pub fn warning_url(blocked: &str) -> String {
    let mut url = String::with_capacity(WARNING_URL.len() + 1 + blocked.len() * 3);
    url.push_str(WARNING_URL);
    url.push('#');
    for byte in blocked.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            url.push(char::from(byte));
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// ¿La dirección es la página de aviso? Ignora consulta y fragmento.
pub fn is_warning(url: &str) -> bool {
    url.strip_prefix(WARNING_URL)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['?', '#']))
}

struct Asset {
    /// Ruta relativa dentro de la carpeta interna, con `/` como separador.
    path: &'static str,
    bytes: &'static [u8],
}

const ASSETS: &[Asset] = &[
    Asset {
        path: "nueva-pestana.html",
        bytes: include_bytes!("../assets/nueva-pestana.html"),
    },
    Asset {
        path: "nueva-pestana.js",
        bytes: include_bytes!("../assets/nueva-pestana.js"),
    },
    Asset {
        path: "aviso.html",
        bytes: include_bytes!("../assets/aviso.html"),
    },
    Asset {
        path: "aviso.js",
        bytes: include_bytes!("../assets/aviso.js"),
    },
    Asset {
        path: "consentimiento.html",
        bytes: include_bytes!("../assets/consentimiento.html"),
    },
    Asset {
        path: "consentimiento.js",
        bytes: include_bytes!("../assets/consentimiento.js"),
    },
    Asset {
        path: "historial.html",
        bytes: include_bytes!("../assets/historial.html"),
    },
    Asset {
        path: "historial.js",
        bytes: include_bytes!("../assets/historial.js"),
    },
    Asset {
        path: "marcadores.html",
        bytes: include_bytes!("../assets/marcadores.html"),
    },
    Asset {
        path: "marcadores.js",
        bytes: include_bytes!("../assets/marcadores.js"),
    },
    Asset {
        path: "importar.html",
        bytes: include_bytes!("../assets/importar.html"),
    },
    Asset {
        path: "importar.js",
        bytes: include_bytes!("../assets/importar.js"),
    },
    Asset {
        path: "descargas.html",
        bytes: include_bytes!("../assets/descargas.html"),
    },
    Asset {
        path: "descargas.js",
        bytes: include_bytes!("../assets/descargas.js"),
    },
    Asset {
        path: "ayuda.html",
        bytes: include_bytes!("../assets/ayuda.html"),
    },
    Asset {
        path: "perfiles.html",
        bytes: include_bytes!("../assets/perfiles.html"),
    },
    Asset {
        path: "perfiles.js",
        bytes: include_bytes!("../assets/perfiles.js"),
    },
    Asset {
        path: "ajustes.html",
        bytes: include_bytes!("../assets/ajustes.html"),
    },
    Asset {
        path: "ajustes.js",
        bytes: include_bytes!("../assets/ajustes.js"),
    },
    Asset {
        path: "contrasenas.html",
        bytes: include_bytes!("../assets/contrasenas.html"),
    },
    Asset {
        path: "contrasenas.js",
        bytes: include_bytes!("../assets/contrasenas.js"),
    },
    Asset {
        path: "estilo.css",
        bytes: include_bytes!("../assets/estilo.css"),
    },
    Asset {
        path: "simbolo-color.png",
        bytes: include_bytes!("../assets/simbolo-color.png"),
    },
    Asset {
        path: "simbolo-blanco.png",
        bytes: include_bytes!("../assets/simbolo-blanco.png"),
    },
    Asset {
        path: "fuentes/IBMPlexSans-SemiBold.ttf",
        bytes: include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    },
    Asset {
        path: "fuentes/IBMPlexMono-Medium.ttf",
        bytes: include_bytes!("../../../assets/fonts/IBMPlexMono-Medium.ttf"),
    },
];

/// ¿La dirección es la página de nueva pestaña? Ignora consulta y fragmento.
pub fn is_new_tab(url: &str) -> bool {
    url.strip_prefix(NEW_TAB_URL)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['?', '#']))
}

/// ¿La dirección pertenece al origen interno?
pub fn is_internal(url: &str) -> bool {
    url.starts_with(INTERNAL_PREFIX)
}

/// Huella de todas las páginas internas de este ejecutable (FNV-1a de 64 bits sobre ruta,
/// tamaño y contenido de cada archivo).
fn assets_stamp() -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for asset in ASSETS {
        feed(asset.path.as_bytes());
        feed(&(asset.bytes.len() as u64).to_le_bytes());
        feed(asset.bytes);
    }
    format!("{hash:016x}")
}

/// Archivo con la huella de lo escrito, al lado de `dir` y no dentro: dentro, las páginas
/// lo podrían pedir.
fn stamp_path(dir: &Path) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_owned();
    name.push(".sello");
    dir.with_file_name(name)
}

fn asset_path(dir: &Path, asset: &Asset) -> PathBuf {
    asset
        .path
        .split('/')
        .fold(dir.to_path_buf(), |path, part| path.join(part))
}

/// Deja en `dir` los archivos de las páginas internas. Solo escribe los que faltan o cambiaron,
/// para no tocar el disco en cada arranque.
///
/// Si la huella guardada es la de este ejecutable y cada archivo tiene su tamaño, no lee nada
/// más: antes se leían los 9 archivos (unos 400 KB) en cada arranque para compararlos.
pub fn materialize(dir: &Path) -> io::Result<()> {
    let stamp = assets_stamp();
    let stamp_file = stamp_path(dir);
    let intact = fs::read_to_string(&stamp_file).is_ok_and(|saved| saved.trim() == stamp)
        && ASSETS.iter().all(|asset| {
            fs::metadata(asset_path(dir, asset))
                .is_ok_and(|meta| meta.len() == asset.bytes.len() as u64)
        });
    if intact {
        return Ok(());
    }
    for asset in ASSETS {
        let target = asset_path(dir, asset);
        if fs::read(&target).is_ok_and(|current| current == asset.bytes) {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, asset.bytes)?;
    }
    // La huella va al final: si algo falló antes, el próximo arranque vuelve a comparar.
    fs::write(&stamp_file, stamp)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGES: [&str; 10] = [
        "perfiles.html",
        "descargas.html",
        "ayuda.html",
        "contrasenas.html",
        "ajustes.html",
        "nueva-pestana.html",
        "aviso.html",
        "consentimiento.html",
        "historial.html",
        "marcadores.html",
    ];

    fn text(path: &str) -> &'static str {
        let asset = ASSETS.iter().find(|asset| asset.path == path).unwrap();
        std::str::from_utf8(asset.bytes).unwrap()
    }

    fn has_asset(path: &str) -> bool {
        ASSETS.iter().any(|asset| asset.path == path)
    }

    /// Valores de un atributo o de `url("...")` dentro de un texto.
    fn quoted_after<'a>(source: &'a str, marker: &str) -> Vec<&'a str> {
        source
            .split(marker)
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect()
    }

    #[test]
    fn materialize_writes_once_and_repairs_what_changed() {
        let base = std::env::temp_dir().join(format!("tn-pages-sello-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dir = base.join("interno");
        materialize(&dir).unwrap();
        for asset in ASSETS {
            assert_eq!(fs::read(asset_path(&dir, asset)).unwrap(), asset.bytes);
        }
        let stamp = stamp_path(&dir);
        assert_eq!(stamp, base.join("interno.sello"));
        assert_eq!(fs::read_to_string(&stamp).unwrap(), assets_stamp());

        // Un archivo dañado con otro tamaño se repara aunque la huella esté bien.
        let first = asset_path(&dir, &ASSETS[0]);
        fs::write(&first, b"x").unwrap();
        materialize(&dir).unwrap();
        assert_eq!(fs::read(&first).unwrap(), ASSETS[0].bytes);

        // Con otra huella (otro ejecutable), se compara y se reescribe lo distinto.
        let mut same_size = ASSETS[0].bytes.to_vec();
        same_size[0] ^= 1;
        fs::write(&first, &same_size).unwrap();
        fs::write(&stamp, "0000").unwrap();
        materialize(&dir).unwrap();
        assert_eq!(fs::read(&first).unwrap(), ASSETS[0].bytes);
        assert_eq!(fs::read_to_string(&stamp).unwrap(), assets_stamp());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn recognizes_the_new_tab_address() {
        assert!(is_new_tab(NEW_TAB_URL));
        assert!(is_new_tab(
            "https://interno.tecnonav.example/nueva-pestana.html#arriba"
        ));
        assert!(is_new_tab(
            "https://interno.tecnonav.example/nueva-pestana.html?x=1"
        ));
        assert!(!is_new_tab(
            "https://interno.tecnonav.example/nueva-pestana.html.evil"
        ));
        assert!(!is_new_tab("https://interno.tecnonav.example/otra.html"));
        assert!(!is_new_tab("https://example.com/nueva-pestana.html"));
        assert!(!is_new_tab(""));
    }

    #[test]
    fn recognizes_the_internal_origin() {
        assert_eq!(INTERNAL_ORIGIN, format!("https://{INTERNAL_HOST}"));
        assert!(is_internal(&format!("{INTERNAL_ORIGIN}/")));
        assert!(is_internal(NEW_TAB_URL));
        assert!(!is_internal("https://interno.tecnonav.example.evil.com/"));
        assert!(!is_internal("http://interno.tecnonav.example/"));
    }

    #[test]
    fn new_tab_url_matches_host_and_file() {
        assert_eq!(
            NEW_TAB_URL,
            format!("https://{INTERNAL_HOST}/nueva-pestana.html")
        );
        assert!(has_asset("nueva-pestana.html"));
    }

    #[test]
    fn pages_only_reference_bundled_files() {
        for page in PAGES {
            let html = text(page);
            for local in quoted_after(html, "src=\"")
                .into_iter()
                .chain(quoted_after(html, "<link rel=\"stylesheet\" href=\""))
            {
                assert!(has_asset(local), "{page}: falta el archivo {local}");
            }
        }
        for font in quoted_after(text("estilo.css"), "url(\"") {
            assert!(has_asset(font), "falta la fuente {font}");
        }
    }

    #[test]
    fn new_tab_page_has_a_strict_content_policy() {
        let html = text("nueva-pestana.html");
        assert!(html.contains("default-src 'none'"));
        assert!(html.contains("script-src 'self'"));
        assert!(html.contains("form-action https://www.google.com"));
        // Sin código ni estilos en línea: la política los bloquearía.
        assert!(!html.contains("<style"));
        assert!(!html.contains("style=\""));
        assert!(!html.contains("onclick"));
    }

    #[test]
    fn data_pages_have_the_strict_content_policy() {
        let policy = "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'";
        for page in [
            "aviso.html",
            "consentimiento.html",
            "historial.html",
            "marcadores.html",
            "ajustes.html",
            "contrasenas.html",
            "descargas.html",
            "ayuda.html",
            "perfiles.html",
        ] {
            let html = text(page);
            assert!(html.contains(policy), "{page}: política distinta");
            assert!(has_asset(page));
        }
    }

    #[test]
    fn every_page_is_free_of_inline_code_and_remote_content() {
        for page in PAGES {
            let html = text(page);
            assert!(html.contains("default-src 'none'"), "{page}");
            assert!(!html.contains("<style"), "{page}");
            assert!(!html.contains("style=\""), "{page}");
            assert!(!html.contains("javascript:"), "{page}");
            for attr in [
                " onclick",
                " onload",
                " onerror",
                " onchange",
                " oninput",
                " onsubmit",
            ] {
                assert!(!html.contains(attr), "{page}: {attr}");
            }
            // Cada <script> es un archivo empaquetado, nunca código en línea.
            for tag in html.split("<script").skip(1) {
                let head = tag.split('>').next().unwrap();
                assert!(head.contains("src=\""), "{page}: script en línea");
            }
            // Ninguna dirección absoluta fuera de enlaces <a href> y del origen de la búsqueda.
            for tag in ["<img", "<link", "<script"] {
                for part in html.split(tag).skip(1) {
                    let head = part.split('>').next().unwrap();
                    assert!(!head.contains("http"), "{page}: recurso remoto en {tag}");
                }
            }
        }
    }

    #[test]
    fn admin_pages_share_the_same_navigation() {
        let pages = [
            "marcadores.html",
            "historial.html",
            "descargas.html",
            "contrasenas.html",
            "importar.html",
            "ajustes.html",
            "ayuda.html",
        ];
        let nav = |page: &str| {
            let html = text(page);
            let from = html.find("<aside class=\"nav\">").unwrap();
            let to = html.find("</aside>").unwrap();
            html[from..to].to_owned()
        };
        let current = " aria-current=\"page\"";
        let common = nav(pages[0]).replace(current, "");
        for page in pages {
            let own = nav(page);
            // Cada página se señala solo a sí misma; lo demás es igual en todas.
            assert_eq!(own.matches(current).count(), 1, "{page}");
            assert!(own.contains(&format!("href=\"{page}\"{current}")), "{page}");
            assert_eq!(own.replace(current, ""), common, "{page}");
            assert!(common.contains(&format!("href=\"{page}\"")), "{page}");
        }
    }

    #[test]
    fn page_scripts_only_look_for_ids_their_page_has() {
        for (page, script) in [
            ("ajustes.html", "ajustes.js"),
            ("historial.html", "historial.js"),
            ("importar.html", "importar.js"),
            ("marcadores.html", "marcadores.js"),
            ("contrasenas.html", "contrasenas.js"),
            ("descargas.html", "descargas.js"),
            ("nueva-pestana.html", "nueva-pestana.js"),
            ("perfiles.html", "perfiles.js"),
        ] {
            let html = text(page);
            let js = text(script);
            for marker in ["getElementById('", "$('"] {
                for rest in js.split(marker).skip(1) {
                    let (id, after) = rest.split_once('\'').unwrap();
                    // `$('ir-' + x)` arma el identificador: solo se mira el que va completo.
                    if after.starts_with(')') {
                        assert!(html.contains(&format!("id=\"{id}\"")), "{page}: {id}");
                    }
                }
            }
        }
    }

    #[test]
    fn page_scripts_never_use_innerhtml_or_eval() {
        for script in [
            "aviso.js",
            "consentimiento.js",
            "historial.js",
            "marcadores.js",
            "ajustes.js",
            "contrasenas.js",
            "descargas.js",
            "nueva-pestana.js",
            "perfiles.js",
        ] {
            let js = text(script);
            for banned in [
                "innerHTML",
                "outerHTML",
                "insertAdjacentHTML",
                "eval(",
                "document.write",
                "new Function",
            ] {
                assert!(!js.contains(banned), "{script}: {banned}");
            }
        }
    }

    #[test]
    fn page_addresses_resolve_to_bundled_pages() {
        for (url, file) in [
            (HISTORY_URL, "historial.html"),
            (BOOKMARKS_URL, "marcadores.html"),
            (SETTINGS_URL, "ajustes.html"),
            (PASSWORDS_URL, "contrasenas.html"),
            (CONSENT_URL, "consentimiento.html"),
            (WARNING_URL, "aviso.html"),
            (NEW_TAB_URL, "nueva-pestana.html"),
            (DOWNLOADS_URL, "descargas.html"),
            (HELP_URL, "ayuda.html"),
            (PROFILES_URL, "perfiles.html"),
        ] {
            assert!(url.ends_with(file) && has_asset(file), "{url}");
            assert!(is_internal(url));
            assert!(page_of(url).is_some());
        }
    }

    #[test]
    fn warning_page_is_strict_and_bundled() {
        assert_eq!(WARNING_URL, format!("https://{INTERNAL_HOST}/aviso.html"));
        assert!(has_asset("aviso.html"));
        let html = text("aviso.html");
        assert!(html.contains("default-src 'none'"));
        assert!(html.contains("form-action 'none'"));
        assert!(!html.contains("<style"));
        assert!(!html.contains("style=\""));
        assert!(!html.contains("onclick"));
    }

    #[test]
    fn warning_url_encodes_the_blocked_address() {
        let url = warning_url("https://malo.example/a b?x=1&y=<2>#f");
        assert!(is_warning(&url));
        assert!(is_internal(&url));
        let fragment = url.split_once('#').unwrap().1;
        assert_eq!(
            fragment,
            "https%3A%2F%2Fmalo.example%2Fa%20b%3Fx%3D1%26y%3D%3C2%3E%23f"
        );
        assert!(!is_warning("https://interno.tecnonav.example/aviso.html.x"));
        assert!(!is_warning(NEW_TAB_URL));
    }

    #[test]
    fn materialize_writes_everything_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("tn-pages-prueba-{}", std::process::id()));
        materialize(&dir).unwrap();
        for asset in ASSETS {
            let target = asset
                .path
                .split('/')
                .fold(dir.clone(), |path, part| path.join(part));
            assert_eq!(fs::read(&target).unwrap(), asset.bytes, "{}", asset.path);
        }

        // Un archivo dañado se repone; los demás no se reescriben.
        let page = dir.join("nueva-pestana.html");
        let untouched = dir.join("estilo.css");
        let before = fs::metadata(&untouched).unwrap().modified().unwrap();
        fs::write(&page, b"roto").unwrap();
        materialize(&dir).unwrap();
        assert_eq!(fs::read(&page).unwrap(), ASSETS[0].bytes);
        assert_eq!(
            fs::metadata(&untouched).unwrap().modified().unwrap(),
            before
        );

        fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod import_page_tests {
    use super::*;

    fn text(path: &str) -> &'static str {
        let asset = ASSETS.iter().find(|asset| asset.path == path).unwrap();
        std::str::from_utf8(asset.bytes).unwrap()
    }

    #[test]
    fn import_page_is_bundled_and_resolves() {
        assert!(ASSETS.iter().any(|asset| asset.path == "importar.html"));
        assert!(ASSETS.iter().any(|asset| asset.path == "importar.js"));
        assert!(IMPORT_URL.ends_with("importar.html"));
        assert!(is_internal(IMPORT_URL));
        assert_eq!(page_of(IMPORT_URL), Some(InternalPage::Import));
    }

    #[test]
    fn import_page_has_the_strict_policy_and_no_inline_code() {
        let html = text("importar.html");
        let policy = "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'";
        assert!(html.contains(policy));
        assert!(!html.contains("<style"));
        assert!(!html.contains("style=\""));
        assert!(!html.contains("javascript:"));
        for attr in [" onclick", " onload", " onerror", " onchange", " onsubmit"] {
            assert!(!html.contains(attr), "{attr}");
        }
        for tag in html.split("<script").skip(1) {
            let head = tag.split('>').next().unwrap();
            assert!(head.contains("src=\""), "script en línea");
        }
        for tag in ["<img", "<link", "<script"] {
            for part in html.split(tag).skip(1) {
                let head = part.split('>').next().unwrap();
                assert!(!head.contains("http"), "recurso remoto en {tag}");
            }
        }
        // Todo recurso local que pide existe en el paquete.
        for marker in ["src=\"", "<link rel=\"stylesheet\" href=\""] {
            for local in html
                .split(marker)
                .skip(1)
                .filter_map(|rest| rest.split('"').next())
            {
                assert!(
                    ASSETS.iter().any(|asset| asset.path == local),
                    "falta {local}"
                );
            }
        }
    }

    #[test]
    fn import_script_never_uses_innerhtml_or_eval_and_sends_only_its_messages() {
        let js = text("importar.js");
        for banned in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "eval(",
            "document.write",
            "new Function",
        ] {
            assert!(!js.contains(banned), "{banned}");
        }
        assert!(js.contains("'importar-fuentes'"));
        assert!(js.contains("'importar'"));
    }

    #[test]
    fn import_page_says_passwords_are_not_imported() {
        let html = text("importar.html");
        assert!(html.contains("contraseñas"));
    }
}

#[cfg(test)]
mod passwords_page_tests {
    use super::*;

    fn text(path: &str) -> &'static str {
        let asset = ASSETS.iter().find(|asset| asset.path == path).unwrap();
        std::str::from_utf8(asset.bytes).unwrap()
    }

    #[test]
    fn passwords_page_is_bundled_and_resolves() {
        assert_eq!(
            PASSWORDS_URL,
            format!("https://{INTERNAL_HOST}/contrasenas.html")
        );
        assert!(ASSETS.iter().any(|a| a.path == "contrasenas.html"));
        assert!(ASSETS.iter().any(|a| a.path == "contrasenas.js"));
        assert!(is_internal(PASSWORDS_URL));
        assert_eq!(page_of(PASSWORDS_URL), Some(InternalPage::Passwords));
        assert_eq!(
            page_of(&format!("{PASSWORDS_URL}#ajustes")),
            Some(InternalPage::Passwords)
        );
        assert_eq!(page_of(&format!("{PASSWORDS_URL}.evil")), None);
    }

    #[test]
    fn passwords_page_has_the_strict_policy_and_loads_nothing_remote() {
        let html = text("contrasenas.html");
        let policy = "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'";
        assert!(html.contains(policy));
        assert!(!html.contains("<style"));
        assert!(!html.contains("style=\""));
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("href=\"http") && !html.contains("src=\"http"));
        assert!(!html.contains("action="), "sin formularios que envíen");
        let js = text("contrasenas.js");
        for banned in [
            "fetch(",
            "XMLHttpRequest",
            "WebSocket",
            "sendBeacon",
            "http",
        ] {
            assert!(!js.contains(banned), "{banned}");
        }
        for banned in [
            "localStorage",
            "sessionStorage",
            "indexedDB",
            "document.cookie",
        ] {
            assert!(
                !js.contains(banned),
                "el gestor no guarda nada en la página: {banned}"
            );
        }
    }

    #[test]
    fn password_fields_are_masked_and_not_autocompleted() {
        let html = text("contrasenas.html");
        for part in html.split("<input").skip(1) {
            let tag = part.split('>').next().unwrap();
            for secret in [
                "crear-maestra",
                "desb-maestra",
                "desb-codigo",
                "rev-maestra",
                "e-contrasena\"",
                "e-totp\"",
                "x-maestra",
                "c-actual",
                "c-nueva",
                "h-maestra",
                "b-maestra",
            ] {
                if tag.contains(&format!("id=\"{secret}")) {
                    assert!(tag.contains("type=\"password\""), "{secret}");
                    assert!(tag.contains("autocomplete=\"off\""), "{secret}");
                }
            }
        }
    }

    #[test]
    fn passwords_script_only_sends_vault_messages() {
        let js = text("contrasenas.js");
        for tipo in [
            "boveda-estado",
            "boveda-crear",
            "boveda-desbloquear",
            "boveda-desbloquear-hoja",
            "boveda-bloquear",
            "boveda-listar",
            "boveda-ver",
            "boveda-revelar",
            "boveda-copiar",
            "boveda-elemento-crear",
            "boveda-elemento-editar",
            "boveda-elemento-borrar",
            "boveda-generar",
            "boveda-fortaleza",
            "boveda-totp",
            "boveda-importar-parte",
            "boveda-exportar",
            "boveda-cambiar-maestra",
            "boveda-hoja",
            "boveda-borrar",
            "boveda-plazo",
            "boveda-avisos",
            "motor-borrar-contrasenas",
        ] {
            assert!(js.contains(&format!("'{tipo}'")), "{tipo}");
        }
        // La copia la hace Rust: la página nunca copia al portapapeles por su cuenta.
        assert!(!js.contains("clipboard"));
    }

    #[test]
    fn passwords_page_warns_where_it_must() {
        let html = text("contrasenas.html");
        assert!(html.contains(
            "Entendí que si olvido la clave maestra pierdo mis contraseñas; nadie puede recuperarlas"
        ));
        assert!(html.contains("Esta acción no se puede deshacer"));
        assert!(html.contains("queda sin protección"));
        assert!(html.contains("Cerrar la bóveda"));
        assert!(html.contains("Usar hoja de recuperación"));
    }
}

//! Escudo dentro de las vistas web: qué petición se detiene, qué navegación muestra el aviso y
//! cómo se ocultan los huecos de anuncios.
//!
//! Lógica pura sobre [`tn_shield::Shield`]. Las excepciones de la persona (sitios abiertos pese
//! al aviso y sitios con el bloqueo en pausa) se aplican aquí, no en el motor.

use std::collections::HashSet;

use tn_shield::{Decision, RequestKind, Shield};
use tn_webview::{DocumentScript, ResourceKind, ResourceRequest};

use crate::address;

/// Lo que la persona decidió para algunos sitios.
pub struct Exceptions<'a> {
    /// Sitios abiertos pese al aviso de peligro: no se les detiene nada por amenaza.
    pub allowed: &'a HashSet<String>,
    /// Sitios con el bloqueo de anuncios en pausa: en sus páginas no se bloquea contenido.
    /// Las amenazas se siguen deteniendo.
    pub paused: &'a HashSet<String>,
}

/// ¿La dirección es de las páginas internas del navegador?
pub fn is_internal(url: &str) -> bool {
    address::host_is(url, tn_pages::INTERNAL_HOST)
}

/// Clave de `settings` con el total histórico de bloqueos de la persona.
pub const BLOCKED_TOTAL_KEY: &str = "escudo.bloqueados_total";

/// Bytes que se dejan de bajar por bloqueo, en promedio. Medido el 2026-11-27 en 15 sitios (230 bloqueos, 34,5 MB)
/// (`docs/mediciones/2026-11-27_ahorro-escudo.md`): lo que bajó cada página con el escudo
/// en pausa menos lo que bajó con el escudo activo, dividido entre los bloqueos.
pub const BYTES_PER_BLOCK: u64 = 153_515;
/// Milisegundos de carga ahorrados por bloqueo, en promedio, con la misma medición (fin de
/// carga de la página en pausa menos activa, entre los bloqueos).
pub const MS_PER_BLOCK: u64 = 140;

/// Ahorro estimado para `blocked` bloqueos: bytes y segundos.
pub fn savings(blocked: u64) -> (u64, u64) {
    (
        blocked.saturating_mul(BYTES_PER_BLOCK),
        blocked.saturating_mul(MS_PER_BLOCK) / 1000,
    )
}

/// Guion de documento (scriptlets) para una navegación del marco principal a `url`. La clave
/// cambia con el host y con `generation` (reglas nuevas o pausa del escudo); con la misma
/// clave, la vista conserva el guion que ya tiene. Páginas internas y sitios en pausa: ninguno.
pub fn document_script(
    engine: &Shield,
    paused: &HashSet<String>,
    generation: u64,
    url: &str,
) -> DocumentScript {
    let host = if is_internal(url) {
        None
    } else {
        address::site_host(url)
    };
    let Some(host) = host else {
        return DocumentScript {
            key: String::new(),
            js: None,
        };
    };
    let js = if paused.contains(&host) {
        None
    } else {
        engine.page_script(url)
    };
    DocumentScript {
        key: format!("{generation} {host}"),
        js,
    }
}

/// Tipo de petición para el motor. Un documento que no es la navegación principal es un marco.
fn request_kind(kind: ResourceKind, top_level: bool) -> RequestKind {
    match kind {
        ResourceKind::Document if top_level => RequestKind::Document,
        ResourceKind::Document => RequestKind::Subdocument,
        ResourceKind::Stylesheet => RequestKind::Stylesheet,
        ResourceKind::Image => RequestKind::Image,
        ResourceKind::Media => RequestKind::Media,
        ResourceKind::Font => RequestKind::Font,
        ResourceKind::Script => RequestKind::Script,
        ResourceKind::XmlHttpRequest => RequestKind::Xhr,
        ResourceKind::Fetch => RequestKind::Fetch,
        ResourceKind::WebSocket => RequestKind::WebSocket,
        ResourceKind::Ping => RequestKind::Ping,
        ResourceKind::Other => RequestKind::Other,
    }
}

/// Decisión para una petición de recurso.
///
/// `top_url` es la dirección de la navegación principal en curso: esa petición la revisa el
/// guardián de navegación (que muestra el aviso), no este filtro. Así un anuncio abierto en la
/// pestaña no queda como página en blanco.
pub fn decide(
    shield: &Shield,
    exceptions: &Exceptions<'_>,
    request: &ResourceRequest,
    top_url: &str,
) -> Decision {
    if is_internal(&request.url) || is_internal(&request.document_url) {
        return Decision::Allow;
    }
    let top_level = request.kind == ResourceKind::Document && request.url == top_url;
    if top_level {
        return Decision::Allow;
    }
    // Sin documento conocido (primera carga), la petición se juzga contra sí misma.
    let page = if request.document_url.is_empty() {
        request.url.as_str()
    } else {
        request.document_url.as_str()
    };
    match shield.check_request(&request.url, page, request_kind(request.kind, top_level)) {
        Decision::BlockThreat if host_in(&request.url, exceptions.allowed) => Decision::Allow,
        Decision::BlockContent | Decision::BlockOwnSite if host_in(page, exceptions.paused) => {
            Decision::Allow
        }
        decision => decision,
    }
}

/// ¿Se permite la navegación principal a `url`? `false` lleva al aviso de sitio peligroso.
pub fn allows_navigation(shield: &Shield, allowed: &HashSet<String>, url: &str) -> bool {
    let Some(host) = address::site_host(url) else {
        // `about:blank`, `file:` y la página de fallo no pasan por las listas.
        return true;
    };
    host == tn_pages::INTERNAL_HOST || allowed.contains(&host) || !shield.is_threat(url)
}

fn host_in(url: &str, hosts: &HashSet<String>) -> bool {
    !hosts.is_empty() && address::site_host(url).is_some_and(|host| hosts.contains(&host))
}

/// Guion que agrega la hoja de ocultamiento al documento. La hoja va como texto, nunca como
/// código: se escapa como cadena de JavaScript.
pub fn cosmetic_script(css: &str) -> String {
    let text = js_string(css);
    format!(
        "(function(c){{try{{var s=new CSSStyleSheet();s.replaceSync(c);\
         document.adoptedStyleSheets=document.adoptedStyleSheets.concat([s]);}}\
         catch(e){{var t=document.createElement('style');t.textContent=c;\
         (document.head||document.documentElement).appendChild(t);}}}})({text});"
    )
}

/// Cadena de JavaScript entre comillas dobles. Escapa todo lo que podría cerrarla o romper el
/// guion: comillas, barra invertida, controles, `<` y los separadores de línea U+2028 y U+2029.
fn js_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '<' | '>' | '\u{2028}' | '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tn_shield::Engines;

    #[test]
    fn savings_scale_and_saturate() {
        assert_eq!(savings(0), (0, 0));
        assert_eq!(savings(1000), (1000 * BYTES_PER_BLOCK, MS_PER_BLOCK));
        let (bytes, secs) = savings(u64::MAX);
        assert_eq!(bytes, u64::MAX);
        assert_eq!(secs, u64::MAX / 1000);
    }

    #[test]
    fn document_script_key_follows_host_and_generation() {
        let s = shield();
        let paused = HashSet::new();
        let a = document_script(&s, &paused, 1, "https://Noticias.example/a");
        let b = document_script(&s, &paused, 1, "https://noticias.example/b?x");
        assert_eq!(a.key, "1 noticias.example");
        assert_eq!(a.key, b.key);
        assert_ne!(
            a.key,
            document_script(&s, &paused, 2, "https://noticias.example/").key
        );
        // Sin scriptlets en estas listas: clave, pero sin guion.
        assert!(a.js.is_none());
        let internal = document_script(&s, &paused, 1, tn_pages::NEW_TAB_URL);
        assert!(internal.key.is_empty() && internal.js.is_none());
        let blank = document_script(&s, &paused, 1, "about:blank");
        assert!(blank.key.is_empty());
    }

    fn shield() -> Shield {
        let mut shield = Shield::empty();
        shield.install(Engines::from_lists(
            &["||anuncios.example^\nnoticias.example##.banner"],
            &["||malo.example^"],
        ));
        shield
    }

    fn request(url: &str, kind: ResourceKind, page: &str) -> ResourceRequest {
        ResourceRequest {
            url: url.to_owned(),
            kind,
            document_url: page.to_owned(),
        }
    }

    const PAGE: &str = "https://noticias.example/hoy";

    #[test]
    fn blocks_ads_and_threats_inside_pages() {
        let shield = shield();
        let none = HashSet::new();
        let ex = Exceptions {
            allowed: &none,
            paused: &none,
        };
        let ad = request("https://anuncios.example/a.js", ResourceKind::Script, PAGE);
        assert_eq!(decide(&shield, &ex, &ad, PAGE), Decision::BlockContent);
        let bad = request("https://malo.example/x.png", ResourceKind::Image, PAGE);
        assert_eq!(decide(&shield, &ex, &bad, PAGE), Decision::BlockThreat);
        let frame = request(
            "https://anuncios.example/marco",
            ResourceKind::Document,
            PAGE,
        );
        assert_eq!(decide(&shield, &ex, &frame, PAGE), Decision::BlockContent);
        let fine = request(
            "https://noticias.example/foto.jpg",
            ResourceKind::Image,
            PAGE,
        );
        assert_eq!(decide(&shield, &ex, &fine, PAGE), Decision::Allow);
    }

    #[test]
    fn leaves_the_main_navigation_to_the_guard() {
        let shield = shield();
        let none = HashSet::new();
        let ex = Exceptions {
            allowed: &none,
            paused: &none,
        };
        let top = "https://anuncios.example/oferta";
        let nav = request(top, ResourceKind::Document, PAGE);
        assert_eq!(decide(&shield, &ex, &nav, top), Decision::Allow);
    }

    #[test]
    fn never_filters_internal_pages() {
        let shield = shield();
        let none = HashSet::new();
        let ex = Exceptions {
            allowed: &none,
            paused: &none,
        };
        let asset = request(
            "https://interno.tecnonav.example/estilo.css",
            ResourceKind::Stylesheet,
            tn_pages::NEW_TAB_URL,
        );
        assert_eq!(decide(&shield, &ex, &asset, ""), Decision::Allow);
        assert!(is_internal(tn_pages::NEW_TAB_URL));
        assert!(is_internal("HTTPS://Interno.TecnoNav.Example:443/x"));
        assert!(!is_internal(""));
        assert!(!is_internal("about:blank"));
        assert!(!is_internal(
            "https://interno.tecnonav.example.malo.example/"
        ));
        assert!(!is_internal(
            "https://malo.example/?interno.tecnonav.example"
        ));
    }

    #[test]
    fn honors_the_person_s_exceptions() {
        let shield = shield();
        let allowed: HashSet<String> = ["malo.example".to_owned()].into();
        let paused: HashSet<String> = ["noticias.example".to_owned()].into();
        let ex = Exceptions {
            allowed: &allowed,
            paused: &paused,
        };
        let ad = request("https://anuncios.example/a.js", ResourceKind::Script, PAGE);
        assert_eq!(decide(&shield, &ex, &ad, PAGE), Decision::Allow);
        let bad = request("https://malo.example/x.png", ResourceKind::Image, PAGE);
        assert_eq!(decide(&shield, &ex, &bad, PAGE), Decision::Allow);

        // La pausa no apaga la protección contra amenazas.
        let only_paused = Exceptions {
            allowed: &HashSet::new(),
            paused: &paused,
        };
        assert_eq!(
            decide(&shield, &only_paused, &bad, PAGE),
            Decision::BlockThreat
        );
    }

    #[test]
    fn guard_stops_only_threats_not_yet_allowed() {
        let shield = shield();
        let mut allowed = HashSet::new();
        assert!(!allows_navigation(
            &shield,
            &allowed,
            "https://malo.example/login"
        ));
        assert!(allows_navigation(
            &shield,
            &allowed,
            "https://noticias.example/"
        ));
        assert!(allows_navigation(&shield, &allowed, "about:blank"));
        assert!(allows_navigation(&shield, &allowed, tn_pages::NEW_TAB_URL));
        allowed.insert("malo.example".to_owned());
        assert!(allows_navigation(
            &shield,
            &allowed,
            "https://malo.example/login"
        ));
    }

    #[test]
    fn empty_shield_allows_everything() {
        let shield = Shield::empty();
        assert!(allows_navigation(
            &shield,
            &HashSet::new(),
            "https://malo.example/"
        ));
    }

    #[test]
    fn cosmetic_css_travels_as_an_escaped_string() {
        let separator = char::from_u32(0x2028).unwrap_or_default();
        let css = format!("a[title=\"x\"]{{display:none!important}}\n</script>{separator}\\");
        let script = cosmetic_script(&css);
        let esc = |c: char| format!("\\u{:04x}", c as u32);
        let expected = format!(
            r#""a[title=\"x\"]{{display:none!important}}\n{}/script{}{}\\""#,
            esc('<'),
            esc('>'),
            esc(separator)
        );
        assert!(script.contains(&expected), "{script}");
        assert!(!script.contains("</script>"));
        assert!(!script.contains(separator));
        assert!(script.starts_with("(function(c){"));
    }
}

//! Contexto por documento para armar peticiones de `adblock` sin repetir trabajo.
//!
//! `Request::new` analiza las dos direcciones (petición y documento) y resuelve los dos
//! dominios registrables (lista de sufijos públicos) en cada petición. Una página hace de 2 a
//! 180 peticiones contra el mismo documento, así que aquí se calculan una vez por documento:
//! el nombre de host y el dominio del documento, y si cada host pedido es de terceros. Con eso
//! se arma la petición con `Request::preparsed`, que no analiza nada más.
//!
//! La memoria es pequeña y acotada: unos pocos documentos y unos cientos de hosts por
//! documento. Lo guardado es función pura de la dirección (el dominio de un host no cambia),
//! así que nunca queda desactualizado; navegar solo deja de usar la entrada y el tope la
//! expulsa.

use std::collections::HashMap;

use adblock::request::Request;
use adblock::url_parser::parse_url;

/// Documentos recordados a la vez (pestañas y marcos que piden recursos de forma alternada).
const MAX_DOCS: usize = 8;
/// Hosts de terceros recordados por documento. Pasado el tope se vacía y se vuelve a llenar.
const MAX_HOSTS: usize = 256;

/// Lo calculado una vez por documento.
struct DocContext {
    url: String,
    /// `adblock` entendió la dirección del documento. Si no, toda petición es de terceros y
    /// no lleva host de origen (igual que `Request::new`).
    parsed: bool,
    /// Nombre de host del documento, tal como lo entrega `adblock`.
    host: String,
    /// Dominio registrable del documento.
    domain: String,
    /// Host pedido -> ¿es de terceros respecto a este documento?
    third_party: HashMap<String, bool>,
}

impl DocContext {
    fn new(url: &str) -> Self {
        let (parsed, host, domain) = match parse_url(url) {
            Some(p) => (true, p.hostname().to_owned(), p.domain().to_owned()),
            None => (false, String::new(), String::new()),
        };
        Self {
            url: url.to_owned(),
            parsed,
            host,
            domain,
            third_party: HashMap::new(),
        }
    }

    /// ¿La petición a `host` (de la dirección `url`) es de terceros? Misma regla que
    /// `Request::new`: el dominio registrable difiere. `None` si `adblock` no entiende `url`.
    fn is_third_party(&mut self, url: &str, host: &str) -> Option<bool> {
        if !self.parsed {
            return Some(true);
        }
        if let Some(known) = self.third_party.get(host) {
            return Some(*known);
        }
        let third = parse_url(url)?.domain() != self.domain;
        if self.third_party.len() >= MAX_HOSTS {
            self.third_party.clear();
        }
        self.third_party.insert(host.to_owned(), third);
        Some(third)
    }
}

/// Memoria de contextos, del más reciente al más antiguo.
#[derive(Default)]
pub(crate) struct DocCache {
    docs: Vec<DocContext>,
}

impl DocCache {
    /// Petición equivalente a `Request::new(url, document_url, kind, "get")`. `host` es el que
    /// entregó [`simple_host`] para `url`. `None` solo si `adblock` rechaza la dirección; quien
    /// llama usa entonces `Request::new`.
    pub(crate) fn request(
        &mut self,
        url: &str,
        host: &str,
        document_url: &str,
        kind: &str,
    ) -> Option<Request> {
        let at = match self.docs.iter().position(|d| d.url == document_url) {
            Some(at) => at,
            None => {
                if self.docs.len() >= MAX_DOCS {
                    self.docs.pop();
                }
                self.docs.insert(0, DocContext::new(document_url));
                0
            }
        };
        if at != 0 {
            self.docs[..=at].rotate_right(1);
        }
        let doc = &mut self.docs[0];
        let third_party = doc.is_third_party(url, host)?;
        Some(Request::preparsed(
            url,
            host,
            &doc.host,
            kind,
            third_party,
            "get",
        ))
    }
}

/// Host de una dirección `http`/`https` ya canónica (como la entrega el motor web): esquema en
/// minúsculas, dos barras, sin datos de usuario, sin IPv6, solo ASCII visible y sin barras
/// invertidas. En ese caso `adblock` no cambia ni un byte de la dirección y su host es este
/// tramo. Cualquier otra forma: `None`.
pub(crate) fn simple_host(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    if !url.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
        return None;
    }
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if authority.contains(['@', '[', ']']) {
        return None;
    }
    let host = authority.split(':').next().unwrap_or(authority);
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_host_accepts_only_canonical_addresses() {
        assert_eq!(
            simple_host("https://a.b.example/x?y=1#z"),
            Some("a.b.example")
        );
        assert_eq!(simple_host("http://a.example:8080/x"), Some("a.example"));
        assert_eq!(simple_host("https://a.example"), Some("a.example"));
        assert_eq!(simple_host("https://a.example?q=1"), Some("a.example"));
        for raro in [
            "HTTPS://a.example/",
            "https:///a.example/",
            "https://u:p@a.example/",
            "https://[::1]/",
            "https://a.example\\x",
            "https://a.example/ruta con espacio",
            "https://a.example/ñ",
            "https://a.example/\t",
            "https://:80/",
            "https:///",
            "ws://a.example/",
            "data:text/plain,hola",
            "",
        ] {
            assert_eq!(simple_host(raro), None, "{raro:?}");
        }
    }

    #[test]
    fn context_is_reused_and_bounded() {
        let mut cache = DocCache::default();
        for i in 0..20 {
            let doc = format!("https://doc{i}.example/");
            assert!(
                cache
                    .request("https://x.example/a.js", "x.example", &doc, "script")
                    .is_some()
            );
        }
        assert_eq!(cache.docs.len(), MAX_DOCS);
        // Lo más reciente va primero y no se duplica.
        let doc = "https://doc19.example/";
        assert!(
            cache
                .request("https://y.example/b.js", "y.example", doc, "image")
                .is_some()
        );
        assert_eq!(cache.docs[0].url, doc);
        assert_eq!(cache.docs.len(), MAX_DOCS);
        for i in 0..(MAX_HOSTS * 2) {
            let url = format!("https://h{i}.example/p.js");
            assert!(
                cache
                    .request(&url, &format!("h{i}.example"), doc, "script")
                    .is_some()
            );
        }
        assert!(cache.docs[0].third_party.len() <= MAX_HOSTS);
    }

    #[test]
    fn unparseable_document_makes_everything_third_party() {
        let mut ctx = DocContext::new("about:blank");
        assert!(!ctx.parsed);
        assert_eq!(
            ctx.is_third_party("https://a.example/x", "a.example"),
            Some(true)
        );
    }
}

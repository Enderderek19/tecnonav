//! Íconos de sitio que TECNO NAV ya vio en esta sesión, por servidor, para las sugerencias de
//! la barra de dirección. Solo en memoria: no toca el esquema ni el disco.
//!
//! Peor caso de memoria: [`MAX_HOSTS`] servidores por [`MAX_FAVICON_BYTES`] cada uno, es decir
//! 128 x 64 KiB = 8 MiB. Un ícono real pesa de 1 a 5 KiB, así que lo normal es menos de 1 MiB.
//! Los bytes se comparten (`Arc`) con las filas de la lista, no se copian.

use std::sync::Arc;

use tn_shell::{Suggestion, SuggestionKind};
use tn_store::MAX_FAVICON_BYTES;

/// Servidores que se recuerdan; al pasar el tope se descarta el más viejo.
pub const MAX_HOSTS: usize = 128;

/// Servidor de una dirección web, en minúsculas y sin puerto ni datos de acceso. `None` si no
/// es una dirección `http` o `https` con servidor.
pub fn host_of(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url
        .get(..8)
        .filter(|p| p.eq_ignore_ascii_case("https://"))
        .map(|_| &url[8..])
        .or_else(|| {
            url.get(..7)
                .filter(|p| p.eq_ignore_ascii_case("http://"))
                .map(|_| &url[7..])
        })?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let host = if let Some(inner) = authority.strip_prefix('[') {
        // Dirección IPv6 entre corchetes: el puerto va después del corchete de cierre.
        inner.split(']').next()?
    } else {
        authority.split(':').next()?
    };
    let host = host.trim_end_matches('.');
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Caché de íconos por servidor, del más viejo al más nuevo.
#[derive(Default)]
pub struct FaviconCache {
    entries: Vec<(String, Arc<[u8]>)>,
}

impl FaviconCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Recuerda el ícono de `url`. Se ignora si la dirección no es web o el ícono está vacío o
    /// pasa del tope. Un servidor que ya estaba se reemplaza y pasa a ser el más nuevo.
    pub fn insert(&mut self, url: &str, bytes: Arc<[u8]>) {
        if let Some(host) = host_of(url) {
            self.insert_host(host, bytes);
        }
    }

    /// Como [`FaviconCache::insert`], con el servidor ya calculado (íconos leídos de la base).
    pub fn insert_host(&mut self, host: String, bytes: Arc<[u8]>) {
        if bytes.is_empty() || bytes.len() > MAX_FAVICON_BYTES || host.is_empty() {
            return;
        }
        self.entries.retain(|(known, _)| *known != host);
        if self.entries.len() >= MAX_HOSTS {
            self.entries.remove(0);
        }
        self.entries.push((host, bytes));
    }

    pub fn get(&self, url: &str) -> Option<&Arc<[u8]>> {
        let host = host_of(url)?;
        self.entries
            .iter()
            .find(|(known, _)| *known == host)
            .map(|(_, bytes)| bytes)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    /// Aprende los íconos de los marcadores de `items` y completa con el caché las filas de
    /// marcador o historial que no traen ícono. Las filas de lo escrito no llevan ícono.
    pub fn fill(&mut self, items: &mut [Suggestion]) {
        for item in items.iter() {
            if item.kind == SuggestionKind::Bookmark
                && let Some(bytes) = &item.favicon
            {
                self.insert(&item.url, Arc::clone(bytes));
            }
        }
        for item in items.iter_mut() {
            let wants = matches!(
                item.kind,
                SuggestionKind::Bookmark | SuggestionKind::History
            );
            if wants && item.favicon.is_none() {
                item.favicon = self.get(&item.url).cloned();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(tag: u8) -> Arc<[u8]> {
        Arc::from(vec![tag; 8])
    }

    fn row(kind: SuggestionKind, url: &str, favicon: Option<Arc<[u8]>>) -> Suggestion {
        Suggestion {
            url: url.into(),
            title: String::new(),
            kind,
            favicon,
        }
    }

    #[test]
    fn host_ignores_case_port_path_and_credentials() {
        assert_eq!(
            host_of("https://Ejemplo.COM/a?b#c").as_deref(),
            Some("ejemplo.com")
        );
        assert_eq!(host_of("HTTP://a.test:8080/x").as_deref(), Some("a.test"));
        assert_eq!(
            host_of("https://user:pw@a.test:443").as_deref(),
            Some("a.test")
        );
        assert_eq!(host_of("http://[::1]:3000/").as_deref(), Some("::1"));
        assert_eq!(host_of("https://a.test.").as_deref(), Some("a.test"));
        assert_eq!(host_of("https://a.test?x=1").as_deref(), Some("a.test"));
    }

    #[test]
    fn host_rejects_non_web_addresses() {
        assert_eq!(host_of("about:blank"), None);
        assert_eq!(host_of("file:///C:/x.html"), None);
        assert_eq!(host_of("https://"), None);
        assert_eq!(host_of("https:///ruta"), None);
        assert_eq!(host_of("texto suelto"), None);
        assert_eq!(host_of(""), None);
    }

    #[test]
    fn same_host_with_other_case_or_port_shares_the_icon() {
        let mut cache = FaviconCache::new();
        cache.insert("https://A.test/uno", icon(1));
        assert_eq!(cache.get("http://a.TEST:81/dos").map(|b| b[0]), Some(1));
        assert!(cache.get("https://www.a.test/").is_none());
        assert!(cache.get("https://b.test/").is_none());
    }

    #[test]
    fn replacing_a_host_keeps_one_entry_and_makes_it_newest() {
        let mut cache = FaviconCache::new();
        cache.insert("https://a.test/", icon(1));
        cache.insert("https://b.test/", icon(2));
        cache.insert("https://A.test:99/", icon(3));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get("https://a.test/").map(|b| b[0]), Some(3));
        // Con el tope lleno, el que se descarta es el más viejo: ahora `b`.
        for i in 0..MAX_HOSTS - 1 {
            cache.insert(&format!("https://h{i}.test/"), icon(9));
        }
        assert_eq!(cache.len(), MAX_HOSTS);
        assert!(cache.get("https://b.test/").is_none());
        assert!(cache.get("https://a.test/").is_some());
    }

    #[test]
    fn cache_never_passes_the_host_cap() {
        let mut cache = FaviconCache::new();
        for i in 0..MAX_HOSTS + 50 {
            cache.insert(&format!("https://h{i}.test/"), icon(1));
        }
        assert_eq!(cache.len(), MAX_HOSTS);
        assert!(cache.get("https://h0.test/").is_none());
        assert!(cache.get("https://h49.test/").is_none());
        assert!(cache.get("https://h50.test/").is_some());
        assert!(
            cache
                .get(&format!("https://h{}.test/", MAX_HOSTS + 49))
                .is_some()
        );
    }

    #[test]
    fn rejects_empty_oversized_and_non_web_icons() {
        let mut cache = FaviconCache::new();
        cache.insert("https://a.test/", Arc::from(Vec::new()));
        cache.insert(
            "https://b.test/",
            Arc::from(vec![0u8; MAX_FAVICON_BYTES + 1]),
        );
        cache.insert("about:blank", icon(1));
        assert_eq!(cache.len(), 0);
        cache.insert("https://c.test/", Arc::from(vec![0u8; MAX_FAVICON_BYTES]));
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn fill_completes_history_and_bookmarks_without_icon() {
        let mut cache = FaviconCache::new();
        cache.insert("https://a.test/", icon(1));
        let mut items = vec![
            row(SuggestionKind::History, "https://a.test/pagina", None),
            row(SuggestionKind::Bookmark, "https://A.test:8443/otra", None),
            row(SuggestionKind::History, "https://z.test/", None),
            row(SuggestionKind::History, "https://a.test/x", Some(icon(7))),
        ];
        cache.fill(&mut items);
        assert_eq!(items[0].favicon.as_ref().map(|b| b[0]), Some(1));
        assert_eq!(items[1].favicon.as_ref().map(|b| b[0]), Some(1));
        assert!(items[2].favicon.is_none());
        // Lo que ya traía ícono no se toca.
        assert_eq!(items[3].favicon.as_ref().map(|b| b[0]), Some(7));
    }

    #[test]
    fn fill_learns_from_bookmark_icons() {
        let mut cache = FaviconCache::new();
        let mut items = vec![
            row(SuggestionKind::History, "https://m.test/historial", None),
            row(SuggestionKind::Bookmark, "https://m.test/", Some(icon(5))),
        ];
        cache.fill(&mut items);
        assert_eq!(items[0].favicon.as_ref().map(|b| b[0]), Some(5));
        assert_eq!(cache.get("https://m.test/otra").map(|b| b[0]), Some(5));
    }

    #[test]
    fn typed_rows_never_get_an_icon() {
        let mut cache = FaviconCache::new();
        cache.insert("https://a.test/", icon(1));
        let mut items = vec![
            row(SuggestionKind::Address, "https://a.test/", None),
            row(SuggestionKind::Search, "a.test", None),
            // Aunque llegara con ícono, no se aprende de una fila escrita.
            row(SuggestionKind::Address, "https://q.test/", Some(icon(4))),
        ];
        cache.fill(&mut items);
        assert!(items[0].favicon.is_none());
        assert!(items[1].favicon.is_none());
        assert!(cache.get("https://q.test/").is_none());
    }
}

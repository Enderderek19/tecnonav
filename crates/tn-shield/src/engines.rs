//! Motores del escudo y la decisión por petición: `adblock` para anuncios y rastreadores,
//! [`ThreatSet`] para malware y phishing.

use adblock::lists::ParseOptions;
use adblock::request::Request;
use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use adblock::{Engine, FilterSet};

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::contexto::{DocCache, simple_host};
use crate::resources::{UboResources, base64_decode, base64_encode};
use crate::threats::{ThreatSet, ThreatSetBuilder};

#[cfg(test)]
mod medicion;

/// Permiso de las reglas «de confianza» (`trusted-*`) de uBlock Origin. Es el mismo bit que
/// llevan sus recursos al convertirlos (5.2).
pub(crate) const TRUSTED: PermissionMask = PermissionMask::from_bits(1);

/// Prefijo de la dirección que `adblock` arma para una redirección. El motor no recibe el cuerpo
/// real de cada redirección sino su nombre: así no codifica en base64 decenas de KB en cada
/// petición redirigida (en el hilo de interfaz). El cuerpo ya decodificado vive en
/// [`Engines::redirect_body`].
const REDIRECT_HANDLE: &str = "data:text/plain;base64,";

/// Cuerpo de una redirección de uBlock Origin, listo para responder una petición bloqueada.
#[derive(Debug, Clone)]
pub struct RedirectBody {
    pub mime: &'static str,
    pub bytes: Arc<[u8]>,
}

/// Hosts recordados con sus recursos cosméticos ya armados (hoja de estilos y guion).
const PAGE_CACHE: usize = 64;

/// Recursos cosméticos de un host. Armarlos cuesta medio milisegundo en YouTube (87 KB de
/// guion); se guardan para no repetirlo en cada navegación ni en cada `DOMContentLoaded`.
struct PageEntry {
    host: String,
    css: Option<Rc<str>>,
    script: Option<Rc<str>>,
}

/// Los usados hace menos tiempo, al final.
#[derive(Default)]
struct PageCache(Vec<PageEntry>);

/// Máximo de selectores que se devuelven por página.
const MAX_SELECTORS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Document,
    Subdocument,
    Stylesheet,
    Image,
    Media,
    Font,
    Script,
    Xhr,
    Fetch,
    WebSocket,
    Ping,
    Other,
}

impl RequestKind {
    /// Nombre del tipo de petición tal como lo entiende `adblock`.
    fn as_adblock(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Subdocument => "subdocument",
            Self::Stylesheet => "stylesheet",
            Self::Image => "image",
            Self::Media => "media",
            Self::Font => "font",
            Self::Script => "script",
            // `adblock` no distingue `fetch`; las listas lo tratan como `$xhr`.
            Self::Xhr | Self::Fetch => "xhr",
            Self::WebSocket => "websocket",
            Self::Ping => "ping",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Anuncio o rastreador de otro sitio. Se bloquea y se cuenta.
    BlockContent,
    /// Anuncio o medición del mismo sitio que la página (los `gen_204` y `log` de Google, por
    /// ejemplo). Se bloquea igual, pero no se cuenta: se repite en cada clic y un contador
    /// inflado parece un fallo. Brave en modo estándar ni siquiera los bloquea.
    BlockOwnSite,
    BlockThreat,
}

impl Decision {
    /// ¿La petición se detiene?
    pub fn blocks(self) -> bool {
        self != Self::Allow
    }

    /// ¿Suma al contador de bloqueos que ve la persona?
    pub fn counts(self) -> bool {
        matches!(self, Self::BlockContent | Self::BlockThreat)
    }
}

/// Arma los motores lista por lista. Quien lo usa puede soltar cada texto apenas lo entrega:
/// el de contenido pasa por valor (sin copia) y el de amenazas deja solo sus huellas (N4).
pub(crate) struct EnginesBuilder {
    content: FilterSet,
    threats: ThreatSetBuilder,
    content_lists: usize,
    threat_lists: usize,
}

impl EnginesBuilder {
    pub(crate) fn new() -> Self {
        Self {
            content: FilterSet::new(false),
            threats: ThreatSetBuilder::default(),
            content_lists: 0,
            threat_lists: 0,
        }
    }

    /// Agrega una lista de contenido. Los bloques `!#if` de otros entornos se quitan antes;
    /// `trusted` le permite reglas «de confianza» (solo las listas de uBlock Origin).
    pub(crate) fn add_content(&mut self, text: String, trusted: bool) {
        let options = ParseOptions {
            permissions: if trusted {
                TRUSTED
            } else {
                PermissionMask::default()
            },
            ..ParseOptions::default()
        };
        self.content
            .add_filter_list(crate::preproceso::preprocess(text), options);
        self.content_lists += 1;
    }

    /// Las listas de amenazas solo aportan reglas de sitio y ruta: nunca ocultan ni inyectan
    /// nada en las páginas.
    pub(crate) fn add_threats(&mut self, text: &str) {
        self.threats.add_list(text);
        self.threat_lists += 1;
    }

    pub(crate) fn build(self) -> Engines {
        Engines {
            content: Engine::new_with_filter_set(self.content),
            threats: self.threats.finish(),
            content_lists: self.content_lists,
            threat_lists: self.threat_lists,
            scriptlets: 0,
            redirects: Arc::default(),
        }
    }
}

/// Motores listos para instalar en un [`Shield`]. Es `Send`: se arma en un hilo de trabajo.
pub struct Engines {
    content: Engine,
    threats: ThreatSet,
    content_lists: usize,
    threat_lists: usize,
    /// Guiones y funciones de uBlock Origin cargados en `content`.
    scriptlets: usize,
    /// Cuerpos de las redirecciones, por nombre de recurso.
    redirects: Arc<HashMap<String, RedirectBody>>,
}

/// Peticiones de calentamiento: tipos y sitios de terceros frecuentes. Solo tocan el motor
/// antes de entregarlo; no se guardan ni salen del equipo.
const WARM_UP: [(&str, RequestKind); 16] = [
    (
        "https://www.googletagmanager.com/gtm.js?id=GTM-X",
        RequestKind::Script,
    ),
    (
        "https://www.google-analytics.com/g/collect?v=2",
        RequestKind::Ping,
    ),
    (
        "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
        RequestKind::Script,
    ),
    (
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
        RequestKind::Script,
    ),
    (
        "https://connect.facebook.net/es_LA/fbevents.js",
        RequestKind::Script,
    ),
    (
        "https://www.facebook.com/tr/?id=1&ev=PageView",
        RequestKind::Image,
    ),
    (
        "https://cdn.example.com/static/app.min.js",
        RequestKind::Script,
    ),
    (
        "https://cdn.example.com/static/estilo.css",
        RequestKind::Stylesheet,
    ),
    (
        "https://img.example.com/fotos/portada-1280.jpg",
        RequestKind::Image,
    ),
    (
        "https://fonts.gstatic.com/s/inter/v1/inter.woff2",
        RequestKind::Font,
    ),
    (
        "https://api.example.com/v1/datos?pagina=1",
        RequestKind::Fetch,
    ),
    ("https://api.example.com/v1/cuenta", RequestKind::Xhr),
    (
        "https://www.youtube.com/embed/abc",
        RequestKind::Subdocument,
    ),
    (
        "https://video.example.com/media/clip.mp4",
        RequestKind::Media,
    ),
    ("wss://chat.example.com/socket", RequestKind::WebSocket),
    (
        "https://ads.example.net/banner?zone=1&slot=top",
        RequestKind::Other,
    ),
];

impl Engines {
    /// Recorre el motor con unas peticiones típicas para que las tablas que carga a pedido ya
    /// estén listas. Se llama en el hilo de listas antes de entregar: sin esto, las primeras
    /// peticiones de la primera página pagaban de 1 a 2 ms cada una en el hilo de interfaz.
    pub(crate) fn warm_up(&self) {
        for (url, kind) in WARM_UP {
            for source in ["https://www.example.com/", "https://noticias.example.co/"] {
                if let Ok(request) = Request::new(url, source, kind.as_adblock(), "get") {
                    std::hint::black_box(self.content.check_network_request(&request));
                }
                std::hint::black_box(self.threats.matches(url));
            }
        }
    }

    /// Carga los recursos de uBlock Origin: guiones para inyectar y redirecciones. Reemplaza
    /// los que hubiera.
    pub(crate) fn use_ubo(&mut self, resources: UboResources) {
        let mut bodies = HashMap::with_capacity(resources.redirects.len());
        let mut handles = Vec::with_capacity(resources.redirects.len());
        for r in resources.redirects {
            let ResourceType::Mime(mime) = &r.kind else {
                continue;
            };
            let Some(bytes) = base64_decode(&r.content) else {
                continue;
            };
            let mime: &'static str = mime.into();
            bodies.insert(
                r.name.clone(),
                RedirectBody {
                    mime,
                    bytes: Arc::from(bytes),
                },
            );
            // `text/plain` no se puede inyectar como guion aunque una regla lo pida.
            handles.push(Resource {
                content: base64_encode(r.name.as_bytes()),
                kind: ResourceType::Mime(MimeType::TextPlain),
                ..r
            });
        }
        self.scriptlets = resources.scriptlets.len();
        self.redirects = Arc::new(bodies);
        self.content
            .use_resources(resources.scriptlets.into_iter().chain(handles));
    }

    /// Guiones y funciones de uBlock Origin cargados.
    pub fn scriptlet_count(&self) -> usize {
        self.scriptlets
    }

    /// Redirecciones de uBlock Origin cargadas.
    pub fn redirect_count(&self) -> usize {
        self.redirects.len()
    }

    /// Cuerpo de la redirección que devolvió el motor (`BlockerResult::redirect`).
    pub fn redirect_body(&self, redirect: &str) -> Option<RedirectBody> {
        let handle = redirect.strip_prefix(REDIRECT_HANDLE)?;
        let name = String::from_utf8(base64_decode(handle)?).ok()?;
        self.redirects.get(&name).cloned()
    }

    /// Arma los motores desde textos de listas ya en memoria. Para pruebas y para el actualizador.
    pub fn from_lists(content: &[&str], threats: &[&str]) -> Self {
        let mut builder = EnginesBuilder::new();
        for text in threats {
            builder.add_threats(text);
        }
        for text in content {
            builder.add_content((*text).to_owned(), false);
        }
        builder.build()
    }

    /// Número de listas de contenido con las que se armó.
    pub fn content_lists(&self) -> usize {
        self.content_lists
    }

    /// Número de listas de amenazas con las que se armó.
    pub fn threat_lists(&self) -> usize {
        self.threat_lists
    }

    /// Reglas de amenazas en uso y reglas descartadas por no tener la forma `||sitio[/ruta]^`.
    pub fn threat_rules(&self) -> (usize, usize) {
        (self.threats.len(), self.threats.skipped())
    }

    /// Motores serializados: (contenido con el formato de `adblock`, huellas de amenazas).
    pub(crate) fn serialize(&self) -> (Vec<u8>, Vec<u8>) {
        (self.content.serialize(), self.threats.serialize())
    }

    /// Reconstruye los motores desde su forma serializada. `None` si algún archivo no sirve
    /// (versión vieja, truncado, dañado).
    pub(crate) fn from_serialized(
        content: &[u8],
        threats: &[u8],
        content_lists: usize,
        threat_lists: usize,
    ) -> Option<Self> {
        let mut content_engine = Engine::default();
        content_engine.deserialize(content).ok()?;
        let threat_engine = ThreatSet::from_serialized(threats)?;
        Some(Self {
            content: content_engine,
            threats: threat_engine,
            content_lists,
            threat_lists,
            scriptlets: 0,
            redirects: Arc::default(),
        })
    }
}

/// Decisión del motor de contenido para una petición ya armada.
fn content_decision(engines: &Engines, request: &Request) -> Decision {
    if engines
        .content
        .check_network_request(request)
        .should_block()
    {
        if request.is_third_party {
            Decision::BlockContent
        } else {
            Decision::BlockOwnSite
        }
    } else {
        Decision::Allow
    }
}

/// El escudo. Vive en el hilo de interfaz.
pub struct Shield {
    engines: Option<Engines>,
    /// Lo calculado por documento para armar peticiones (ver [`crate::contexto`]).
    docs: RefCell<DocCache>,
    /// Hoja de estilos y guion por host (ver [`PageEntry`]).
    pages: RefCell<PageCache>,
}

impl Shield {
    /// Escudo sin reglas: lo permite todo. Estado inicial hasta que llegan los motores.
    pub fn empty() -> Self {
        Self {
            engines: None,
            docs: RefCell::default(),
            pages: RefCell::default(),
        }
    }

    pub fn install(&mut self, engines: Engines) {
        self.engines = Some(engines);
        // Un motor nuevo no cambia lo calculado por documento, pero se parte de cero.
        self.docs = RefCell::default();
        // Las hojas y guiones sí cambian con las reglas y los recursos.
        self.pages = RefCell::default();
    }

    /// ¿Ya tiene motores instalados?
    pub fn is_ready(&self) -> bool {
        self.engines.is_some()
    }

    /// Decisión para una petición de recurso. `document_url` es la página que la origina.
    /// Las amenazas mandan sobre el contenido. Direcciones que no se pueden interpretar: `Allow`.
    pub fn check_request(&self, url: &str, document_url: &str, kind: RequestKind) -> Decision {
        let Some(engines) = &self.engines else {
            return Decision::Allow;
        };
        // Camino rápido: dirección canónica. `adblock` la aceptaría siempre, así que primero
        // se miran las amenazas (mandan) y la petición se arma con lo ya calculado del
        // documento, sin analizar ninguna de las dos direcciones otra vez.
        if let Some(host) = simple_host(url) {
            if engines.threats.matches(url) {
                return Decision::BlockThreat;
            }
            let fast = self
                .docs
                .borrow_mut()
                .request(url, host, document_url, kind.as_adblock());
            if let Some(request) = fast {
                return content_decision(engines, &request);
            }
        }
        let Ok(request) = Request::new(url, document_url, kind.as_adblock(), "get") else {
            return Decision::Allow;
        };
        if engines.threats.matches(url) {
            Decision::BlockThreat
        } else {
            content_decision(engines, &request)
        }
    }

    /// La decisión de antes de tener contexto por documento (`Request::new` y la consulta de
    /// amenazas original). Solo para comprobar en pruebas que `check_request` decide igual.
    #[cfg(test)]
    pub(crate) fn check_request_reference(
        &self,
        url: &str,
        document_url: &str,
        kind: RequestKind,
    ) -> Decision {
        let Some(engines) = &self.engines else {
            return Decision::Allow;
        };
        let Ok(request) = Request::new(url, document_url, kind.as_adblock(), "get") else {
            return Decision::Allow;
        };
        if engines.threats.matches_reference(url) {
            Decision::BlockThreat
        } else {
            content_decision(engines, &request)
        }
    }

    /// ¿La dirección de una navegación principal está en las listas de amenazas?
    pub fn is_threat(&self, url: &str) -> bool {
        let Some(engines) = &self.engines else {
            return false;
        };
        engines.threats.matches(url)
    }

    /// Hoja de estilos que oculta los huecos de anuncios en esa página (`selector{display:none!important}`),
    /// o `None` si no hay nada que ocultar.
    ///
    /// Solo salen los selectores que `adblock` asocia a la dirección (reglas de dominio y
    /// reglas genéricas que no son de clase o identificador). Sin scriptlets ni JavaScript.
    pub fn cosmetic_css(&self, page_url: &str) -> Option<String> {
        self.page_entry(page_url, |e| e.css.as_deref().map(str::to_owned))
            .flatten()
    }

    /// Guion de scriptlets de uBlock Origin para la página, listo para registrar antes de que
    /// se cree el documento. Solo corre en documentos de ese mismo host (los marcos de otros
    /// sitios lo reciben también y no hacen nada). `None` si el sitio no tiene scriptlets.
    pub fn page_script(&self, page_url: &str) -> Option<Rc<str>> {
        self.page_entry(page_url, |e| e.script.clone()).flatten()
    }

    /// Recursos cosméticos del host de `page_url`, desde la caché o recién armados.
    fn page_entry<R>(&self, page_url: &str, f: impl FnOnce(&PageEntry) -> R) -> Option<R> {
        let engines = self.engines.as_ref()?;
        let parsed = adblock::url_parser::parse_url(page_url)?;
        let host = parsed.hostname();
        let mut cache = self.pages.borrow_mut();
        if let Some(pos) = cache.0.iter().position(|e| e.host == host) {
            let entry = cache.0.remove(pos);
            cache.0.push(entry);
        } else {
            let resources = engines.content.url_cosmetic_resources(page_url);
            if cache.0.len() >= PAGE_CACHE {
                cache.0.remove(0);
            }
            cache.0.push(PageEntry {
                host: host.to_owned(),
                css: build_css(&resources.hide_selectors),
                script: wrap_script(host, &resources.injected_script),
            });
        }
        cache.0.last().map(f)
    }
}

/// Hoja que oculta los selectores seguros, en orden fijo (el mismo sitio produce siempre la
/// misma hoja).
fn build_css(hide_selectors: &std::collections::HashSet<String>) -> Option<Rc<str>> {
    let mut selectors: Vec<&str> = hide_selectors
        .iter()
        .map(String::as_str)
        .filter(|s| is_safe_selector(s))
        .collect();
    if selectors.is_empty() {
        return None;
    }
    selectors.sort_unstable();
    selectors.truncate(MAX_SELECTORS);
    let mut css = String::with_capacity(selectors.len() * 40);
    for selector in selectors {
        css.push_str(selector);
        css.push_str("{display:none!important}\n");
    }
    Some(Rc::from(css))
}

/// Envuelve el guion de `adblock` para que solo corra en documentos de `host`. El guion se
/// registra para toda la vista y WebView2 lo corre también en cada marco, de cualquier sitio.
/// `adblock` ya pone cada scriptlet dentro de su propio `try`.
fn wrap_script(host: &str, script: &str) -> Option<Rc<str>> {
    let host_ok = !host.is_empty()
        && host.bytes().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_' | b':' | b'[' | b']')
        });
    if script.trim().is_empty() || !host_ok {
        return None;
    }
    Some(Rc::from(format!(
        "(function(){{\nif(location.hostname!=='{host}')return;\n{script}\n}})();\n"
    )))
}

/// Pseudoclases de filtros procedurales: no son CSS y las resuelve un script, no una hoja.
const PROCEDURAL: [&str; 12] = [
    ":has-text(",
    ":-abp-",
    ":xpath(",
    ":matches-",
    ":min-text-length(",
    ":upward(",
    ":nth-ancestor(",
    ":contains(",
    ":watch-attr(",
    ":others(",
    ":remove(",
    ":style(",
];

/// El resultado se inyecta en páginas: un selector no puede cerrar la regla, abrir otra,
/// abrir un comentario ni salirse de la hoja.
fn is_safe_selector(selector: &str) -> bool {
    !selector.trim().is_empty()
        && !selector.contains(['{', '}', '<', '@', ';'])
        && !selector.contains("/*")
        && !PROCEDURAL.iter().any(|p| selector.contains(p))
        && !selector.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://news.example/article";

    fn with_scriptlets(rules: &str) -> Shield {
        let (js, map, assets) = crate::resources::tests::sample();
        let resources = crate::resources::from_ubo_files(&js, &map, &assets).resources;
        let mut builder = EnginesBuilder::new();
        builder.add_content(rules.to_owned(), true);
        let mut engines = builder.build();
        engines.use_ubo(resources);
        let mut s = Shield::empty();
        s.install(engines);
        s
    }

    #[test]
    fn page_script_runs_only_on_its_host() {
        let s = with_scriptlets("video.example##+js(set, a, 1)\n");
        let js = s.page_script("https://video.example/watch?v=1").unwrap();
        assert!(js.starts_with("(function(){\nif(location.hostname!=='video.example')return;"));
        assert!(js.contains("setConstant("), "{js}");
        assert!(s.page_script("https://other.example/").is_none());
        assert!(s.page_script("tecnonav://nueva").is_none());
        assert!(s.page_script("").is_none());
    }

    #[test]
    fn page_cache_reuses_and_is_cleared_on_install() {
        let s = with_scriptlets("video.example##+js(set, a, 1)\nvideo.example##.ad\n");
        let first = s.page_script("https://video.example/a").unwrap();
        let again = s.page_script("https://video.example/b?x=1").unwrap();
        assert!(Rc::ptr_eq(&first, &again), "mismo host: misma copia");
        assert!(s.cosmetic_css("https://video.example/c").is_some());
        for i in 0..PAGE_CACHE + 5 {
            let _ = s.page_script(&format!("https://h{i}.example/"));
        }
        assert_eq!(s.pages.borrow().0.len(), PAGE_CACHE);
        let mut s = s;
        s.install(Engines::from_lists(&[], &[]));
        assert!(s.pages.borrow().0.is_empty());
        assert!(s.page_script("https://video.example/a").is_none());
    }

    #[test]
    fn wrap_script_refuses_odd_hosts() {
        assert!(wrap_script("a.example", "x();").is_some());
        assert!(wrap_script("[::1]", "x();").is_some());
        assert!(wrap_script("a.example", "  \n").is_none());
        for bad in ["", "a'b.example", "a\\b", "a b"] {
            assert!(wrap_script(bad, "x();").is_none(), "{bad}");
        }
    }

    fn shield(content: &[&str], threats: &[&str]) -> Shield {
        let mut s = Shield::empty();
        s.install(Engines::from_lists(content, threats));
        s
    }

    #[test]
    fn engines_are_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Engines>();
    }

    #[test]
    fn empty_shield_allows_everything() {
        let s = Shield::empty();
        assert!(!s.is_ready());
        assert_eq!(
            s.check_request("https://ads.example/x.js", PAGE, RequestKind::Script),
            Decision::Allow
        );
        assert!(!s.is_threat("https://evil.example/"));
        assert_eq!(s.cosmetic_css(PAGE), None);
    }

    #[test]
    fn install_makes_it_ready_and_counts_lists() {
        let engines = Engines::from_lists(&["||a.example^", "||b.example^"], &["||c.example^"]);
        assert_eq!(engines.content_lists(), 2);
        assert_eq!(engines.threat_lists(), 1);
        let mut s = Shield::empty();
        s.install(engines);
        assert!(s.is_ready());
    }

    #[test]
    fn blocks_by_domain_and_by_path() {
        let s = shield(&["||ads.example^\n/banners/*.gif\n"], &[]);
        for url in [
            "https://ads.example/x.js",
            "https://sub.ads.example/y",
            "https://cdn.example/banners/uno.gif",
        ] {
            assert_eq!(
                s.check_request(url, PAGE, RequestKind::Image),
                Decision::BlockContent,
                "{url}"
            );
        }
    }

    #[test]
    fn allows_what_is_not_listed() {
        let s = shield(&["||ads.example^\n/banners/*.gif\n"], &[]);
        for url in [
            "https://news.example/app.js",
            "https://notads.example/x",
            "https://cdn.example/imagenes/uno.gif",
        ] {
            assert_eq!(
                s.check_request(url, PAGE, RequestKind::Image),
                Decision::Allow,
                "{url}"
            );
        }
    }

    #[test]
    fn exception_rules_win() {
        let s = shield(&["||ads.example^\n@@||ads.example/permitido/\n"], &[]);
        assert_eq!(
            s.check_request("https://ads.example/otro.js", PAGE, RequestKind::Script),
            Decision::BlockContent
        );
        assert_eq!(
            s.check_request(
                "https://ads.example/permitido/a.js",
                PAGE,
                RequestKind::Script
            ),
            Decision::Allow
        );
    }

    #[test]
    fn third_party_rule_depends_on_document() {
        let s = shield(&["||tracker.example^$third-party\n"], &[]);
        let url = "https://tracker.example/pixel.gif";
        assert_eq!(
            s.check_request(url, "https://news.example/", RequestKind::Image),
            Decision::BlockContent
        );
        assert_eq!(
            s.check_request(url, "https://tracker.example/home", RequestKind::Image),
            Decision::Allow
        );
        assert_eq!(
            s.check_request(url, "https://www.tracker.example/home", RequestKind::Image),
            Decision::Allow
        );
    }

    #[test]
    fn rule_by_request_type() {
        let s = shield(&["||cdn.example^$script\n||img.example^$image\n"], &[]);
        assert_eq!(
            s.check_request("https://cdn.example/a.js", PAGE, RequestKind::Script),
            Decision::BlockContent
        );
        assert_eq!(
            s.check_request("https://cdn.example/a.png", PAGE, RequestKind::Image),
            Decision::Allow
        );
        assert_eq!(
            s.check_request("https://img.example/a.png", PAGE, RequestKind::Image),
            Decision::BlockContent
        );
        assert_eq!(
            s.check_request("https://img.example/a.js", PAGE, RequestKind::Script),
            Decision::Allow
        );
    }

    #[test]
    fn fetch_counts_as_xhr() {
        let s = shield(&["||api.example^$xhr\n"], &[]);
        for kind in [RequestKind::Xhr, RequestKind::Fetch] {
            assert_eq!(
                s.check_request("https://api.example/v1", PAGE, kind),
                Decision::BlockContent
            );
        }
    }

    #[test]
    fn own_site_requests_are_blocked_but_not_counted() {
        let s = shield(
            &["/gen_204?
"],
            &["||evil.example^
"],
        );
        let google = "https://www.google.com/search?q=clima";
        for url in [
            "https://www.google.com/gen_204?s=web",
            "https://play.google.com/gen_204?x=1",
        ] {
            let d = s.check_request(url, google, RequestKind::Ping);
            assert_eq!(d, Decision::BlockOwnSite, "{url}");
            assert!(d.blocks() && !d.counts());
        }
        // La misma regla desde otro sitio se bloquea y se cuenta.
        let d = s.check_request(
            "https://www.google.com/gen_204?s=web",
            PAGE,
            RequestKind::Ping,
        );
        assert_eq!(d, Decision::BlockContent);
        assert!(d.counts());
        // Una amenaza del mismo sitio se cuenta siempre.
        let d = s.check_request(
            "https://evil.example/a.js",
            "https://evil.example/",
            RequestKind::Script,
        );
        assert_eq!(d, Decision::BlockThreat);
        assert!(d.counts());
    }

    #[test]
    fn threat_wins_over_content() {
        let s = shield(&["||evil.example^\n"], &["||evil.example^\n"]);
        assert_eq!(
            s.check_request("https://evil.example/a.js", PAGE, RequestKind::Script),
            Decision::BlockThreat
        );
        // Una excepción en contenido no levanta una amenaza.
        let s = shield(&["@@||evil.example^\n"], &["||evil.example^\n"]);
        assert_eq!(
            s.check_request("https://evil.example/a.js", PAGE, RequestKind::Script),
            Decision::BlockThreat
        );
    }

    #[test]
    fn is_threat_checks_main_navigation() {
        let s = shield(
            &["||ads.example^\n"],
            &["||malware.example^$all\n||phish.example/login^$all\n"],
        );
        assert!(s.is_threat("https://malware.example/"));
        assert!(s.is_threat("https://www.malware.example/x?y=1"));
        assert!(s.is_threat("https://phish.example/login"));
        assert!(!s.is_threat("https://phish.example/otra"));
        assert!(!s.is_threat("https://news.example/"));
        // Solo las listas de amenazas cuentan.
        assert!(!s.is_threat("https://ads.example/"));
    }

    #[test]
    fn invalid_addresses_are_allowed() {
        let s = shield(&["||ads.example^\n"], &["||malware.example^\n"]);
        for bad in ["", "no es una direccion", "://", "https://", "about:blank"] {
            assert_eq!(
                s.check_request(bad, PAGE, RequestKind::Script),
                Decision::Allow,
                "{bad:?}"
            );
            assert!(!s.is_threat(bad), "{bad:?}");
        }
        // Documento inválido: la petición se evalúa como de tercero, sin fallar.
        assert_eq!(
            s.check_request("https://ads.example/x.js", "", RequestKind::Script),
            Decision::BlockContent
        );
        assert_eq!(s.cosmetic_css(""), None);
    }

    #[test]
    fn cosmetic_css_respects_rule_domain() {
        let s = shield(
            &["news.example##div[data-ad=\"top\"]\nother.example##.solo-otro\n"],
            &[],
        );
        let css = s.cosmetic_css("https://news.example/x").unwrap_or_default();
        assert!(
            css.contains("div[data-ad=\"top\"]{display:none!important}"),
            "{css}"
        );
        assert!(!css.contains("solo-otro"));
        assert_eq!(s.cosmetic_css("https://third.example/"), None);
    }

    #[test]
    fn cosmetic_css_includes_generic_attribute_rules() {
        let s = shield(&["##[data-ad-module]\n##.clase-generica\n"], &[]);
        let css = s
            .cosmetic_css("https://noticias.example/x")
            .unwrap_or_default();
        assert!(
            css.contains("[data-ad-module]{display:none!important}"),
            "{css:?}"
        );

        // Igual después de pasar por la caché en disco.
        let built = Engines::from_lists(&["##[data-ad-module]\n##.clase-generica\n"], &[]);
        let (content, threats) = built.serialize();
        let mut cached = Shield::empty();
        cached.install(Engines::from_serialized(&content, &threats, 1, 0).unwrap());
        let css = cached
            .cosmetic_css("https://noticias.example/x")
            .unwrap_or_default();
        assert!(
            css.contains("[data-ad-module]{display:none!important}"),
            "caché: {css:?}"
        );
    }

    #[test]
    #[ignore = "usa las listas reales bajadas en TECNONAV_LISTAS"]
    fn cosmetic_css_with_real_lists() {
        let dir = std::env::var("TECNONAV_LISTAS").unwrap_or_default();
        let read = |name: &str| std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
        let lists = [
            read("easylist.txt"),
            read("easyprivacy.txt"),
            read("easylist-spanish.txt"),
        ];
        let refs: Vec<&str> = lists.iter().map(String::as_str).collect();
        let mut s = Shield::empty();
        s.install(Engines::from_lists(&refs, &[]));
        let css = s
            .cosmetic_css("https://noticias.example/x")
            .unwrap_or_default();
        println!("bytes {} lineas {}", css.len(), css.lines().count());
        assert!(css.contains("[data-ad-module]"), "sin [data-ad-module]");
    }

    #[test]
    fn cosmetic_css_excludes_exceptions() {
        let s = shield(
            &["news.example##div[data-ad=\"top\"]\nnews.example#@#div[data-ad=\"top\"]\n"],
            &[],
        );
        assert_eq!(s.cosmetic_css("https://news.example/x"), None);
    }

    #[test]
    fn cosmetic_css_has_no_script_or_procedural_output() {
        let s = shield(
            &["news.example##+js(abort-on-property-read, x)\nnews.example##div:has-text(oferta)\n"],
            &[],
        );
        assert_eq!(s.cosmetic_css("https://news.example/"), None);
    }

    #[test]
    fn dangerous_selectors_are_dropped() {
        for bad in [
            "a{color:red}",
            "a}b{x:y",
            "</style><script>x</script>",
            "@import url(x)",
            "a;b",
            "a/*",
            "a\nb",
            "  ",
            "",
        ] {
            assert!(!is_safe_selector(bad), "{bad:?}");
        }
        for good in [
            ".ad",
            "#banner",
            "div[data-ad=\"top\"]",
            "a[href*=\"ads\"]",
            "div > .x",
        ] {
            assert!(is_safe_selector(good), "{good:?}");
        }
    }

    #[test]
    fn cosmetic_css_is_stable_and_one_rule_per_selector() {
        let s = shield(&["news.example##.b\nnews.example##.a\n"], &[]);
        assert_eq!(
            s.cosmetic_css("https://news.example/"),
            Some(".a{display:none!important}\n.b{display:none!important}\n".to_owned())
        );
    }

    #[test]
    fn cosmetic_css_is_limited() {
        let list: String = (0..MAX_SELECTORS + 500)
            .map(|i| format!("news.example##.ad{i}\n"))
            .collect();
        let s = shield(&[&list], &[]);
        let css = s.cosmetic_css("https://news.example/").unwrap_or_default();
        assert_eq!(css.lines().count(), MAX_SELECTORS);
    }

    #[test]
    fn threat_lists_cannot_hide_elements() {
        let s = shield(&[], &["news.example##.ad\n||m.example^\n"]);
        assert_eq!(s.cosmetic_css("https://news.example/"), None);
    }

    #[test]
    fn serialization_round_trip_keeps_decisions() {
        let engines = Engines::from_lists(&["||ads.example^\n"], &["||evil.example^\n"]);
        let (c, t) = engines.serialize();
        let Some(restored) = Engines::from_serialized(&c, &t, 1, 1) else {
            panic!("la caché recién escrita debe poder leerse");
        };
        let mut s = Shield::empty();
        s.install(restored);
        assert_eq!(
            s.check_request("https://ads.example/a", PAGE, RequestKind::Script),
            Decision::BlockContent
        );
        assert!(s.is_threat("https://evil.example/"));
    }

    #[test]
    fn damaged_serialization_is_rejected() {
        let engines = Engines::from_lists(&["||ads.example^\n"], &["||evil.example^\n"]);
        let (c, t) = engines.serialize();
        assert!(Engines::from_serialized(b"basura", &t, 1, 1).is_none());
        assert!(Engines::from_serialized(&c, &[], 1, 1).is_none());
        assert!(Engines::from_serialized(&c[..c.len() / 2], &t, 1, 1).is_none());
        let mut flipped = c.clone();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 0xff;
        assert!(Engines::from_serialized(&flipped, &t, 1, 1).is_none());
    }
}

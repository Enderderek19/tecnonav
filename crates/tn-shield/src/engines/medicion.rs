//! Medición del filtro con los motores reales (solo pruebas, marcadas `#[ignore]`).
//!
//! Carga los motores ya compilados de una carpeta de datos (`TECNONAV_ESCUDO`, por omisión la
//! del lote 1) y mide `check_request` sobre un lote sintético de peticiones, separando el costo
//! de `Request::new`, del motor de anuncios y del conjunto de amenazas.
//!
//! `cargo test -p tn-shield --release -- --ignored --nocapture medir_filtro`
//! `cargo test -p tn-shield --release -- --ignored --nocapture equivalencia_real`

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use adblock::request::Request;

use super::{Decision, Engines, RequestKind, Shield};

const DEFAULT_DIR: &str = r"D:\TECNONAV-BUILD\datos-lote1-172557\escudo";

fn dir() -> PathBuf {
    std::env::var_os("TECNONAV_ESCUDO").map_or_else(|| PathBuf::from(DEFAULT_DIR), PathBuf::from)
}

/// Motores reales desde la caché compilada (`estado.txt` dice cuántas listas hay).
fn load_real() -> Option<Engines> {
    let dir = dir();
    let content = fs::read(dir.join("motor-contenido.dat")).ok()?;
    let threats = fs::read(dir.join("motor-amenazas.dat")).ok()?;
    Engines::from_serialized(&content, &threats, 3, 2)
}

/// Generador pseudoaleatorio fijo (xorshift) para que cada corrida mida lo mismo.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Dominios de reglas `||dominio^` de una lista, para que parte del lote sí se bloquee.
fn rule_hosts(path: &str, max: usize) -> Vec<String> {
    let Ok(text) = fs::read_to_string(dir().join("listas").join(path)) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| l.strip_prefix("||"))
        .filter_map(|l| l.split(['^', '/', '$', '*']).next())
        .filter(|h| h.contains('.') && !h.contains(':') && h.is_ascii())
        .map(str::to_owned)
        .take(max)
        .collect()
}

const DOCS: [&str; 6] = [
    "https://www.eltiempo.com/mundo/noticia-larga-2026",
    "https://www.elespectador.com/",
    "https://es.wikipedia.org/wiki/Navegador_web",
    "https://github.com/rust-lang/rust/issues/1",
    "https://www.youtube.com/watch?v=abcdefghijk",
    "https://tienda.example.com.co/producto/zapatos?ref=home",
];

const BENIGN: [&str; 12] = [
    "www.googletagmanager.com",
    "cdn.jsdelivr.net",
    "fonts.gstatic.com",
    "static.cloudflareinsights.com",
    "i.ytimg.com",
    "platform.twitter.com",
    "connect.facebook.net",
    "www.google-analytics.com",
    "pagead2.googlesyndication.com",
    "s.w.org",
    "cdnjs.cloudflare.com",
    "images.unsplash.com",
];

fn query(rng: &mut Rng, long: bool) -> String {
    let pairs = if long {
        12 + rng.below(20)
    } else {
        rng.below(4)
    };
    let mut q = String::new();
    for i in 0..pairs {
        q.push(if i == 0 { '?' } else { '&' });
        q.push_str(&format!("p{}={:x}", i, rng.next() % 0xfff_ffff));
    }
    q
}

type Item = (String, RequestKind, &'static str);

/// (dirección, tipo, documento) sintéticos con la mezcla de una página de noticias.
fn batch(n: usize) -> Vec<Item> {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut bad = rule_hosts("easylist.txt", 600);
    bad.extend(rule_hosts("easyprivacy.txt", 600));
    bad.extend(rule_hosts("urlhaus.txt", 200));
    if bad.is_empty() {
        bad.push("ads.example".to_owned());
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let doc = DOCS[rng.below(DOCS.len())];
        let site = doc.split('/').nth(2).unwrap_or("example.com");
        let roll = rng.below(100);
        let (url, kind) = if roll < 30 {
            // Propias: estáticos y api del mismo sitio.
            let (ext, kind) = match rng.below(5) {
                0 => ("js", RequestKind::Script),
                1 => ("css", RequestKind::Stylesheet),
                2 => ("woff2", RequestKind::Font),
                3 => ("webp", RequestKind::Image),
                _ => ("json", RequestKind::Xhr),
            };
            let host = if rng.below(2) == 0 {
                site.to_owned()
            } else {
                format!("static.{site}")
            };
            let q = query(&mut rng, false);
            (
                format!("https://{host}/assets/{:x}/app.{ext}{q}", rng.next() % 9999),
                kind,
            )
        } else if roll < 55 {
            // Terceros sin reglas: bibliotecas, fuentes, redes sociales.
            let host = BENIGN[rng.below(BENIGN.len())];
            let (ext, kind) = match rng.below(3) {
                0 => ("js", RequestKind::Script),
                1 => ("png", RequestKind::Image),
                _ => ("gif", RequestKind::Image),
            };
            let long = rng.below(3) == 0;
            let q = query(&mut rng, long);
            (
                format!(
                    "https://{host}/v1/lib/{:x}/main.{ext}{q}",
                    rng.next() % 99_999
                ),
                kind,
            )
        } else {
            // Rastreadores y anuncios: hosts de las listas, guiones, píxeles y xhr largos.
            let host = &bad[rng.below(bad.len())];
            let (path, kind) = match rng.below(4) {
                0 => ("collect/track.js", RequestKind::Script),
                1 => ("pixel.gif", RequestKind::Image),
                2 => ("beacon/v2/event", RequestKind::Xhr),
                _ => ("adserver/banner/300x250.js", RequestKind::Script),
            };
            let q = query(&mut rng, true);
            (format!("https://{host}/{path}{q}"), kind)
        };
        out.push((url, kind, doc));
    }
    out
}

/// (mediana, p99, media) en microsegundos.
fn percentiles(mut us: Vec<f64>) -> (f64, f64, f64) {
    us.sort_by(f64::total_cmp);
    let mean = us.iter().sum::<f64>() / us.len() as f64;
    (us[us.len() / 2], us[us.len() * 99 / 100], mean)
}

/// Mide `f` por petición en tres pasadas; devuelve las cifras de la última.
fn time_each<T>(
    items: &[Item],
    mut f: impl FnMut(&str, &str, RequestKind) -> T,
) -> (f64, f64, f64) {
    let mut last = Vec::new();
    for _ in 0..3 {
        last = items
            .iter()
            .map(|(u, k, d)| {
                let t = Instant::now();
                std::hint::black_box(f(u, d, *k));
                t.elapsed().as_secs_f64() * 1e6
            })
            .collect();
    }
    percentiles(last)
}

fn show(name: &str, (med, p99, mean): (f64, f64, f64)) {
    println!("{name:<34} mediana {med:7.2} us   p99 {p99:8.2} us   media {mean:7.2} us");
}

#[test]
#[ignore = "mide con los motores reales; correr en release"]
fn medir_filtro() {
    let Some(engines) = load_real() else {
        println!("sin motores reales en {}", dir().display());
        return;
    };
    let items = batch(2000);

    show(
        "Request::new (solo)",
        time_each(&items, |u, d, k| {
            Request::new(u, d, k.as_adblock(), "get").is_ok()
        }),
    );
    show(
        "amenazas.matches (solo)",
        time_each(&items, |u, _, _| engines.threats.matches(u)),
    );
    // Direcciones de unos 2 KB (consultas de seguimiento largas): el recorrido de la ruta
    // crece con su largo por cada etiqueta del sitio (R7).
    let long: Vec<Item> = items
        .iter()
        .map(|(u, k, d)| {
            let sep = if u.contains('?') { '&' } else { '?' };
            (format!("{u}{sep}d={}", "a1/b2-".repeat(340)), *k, *d)
        })
        .collect();
    show(
        "amenazas.matches (2 KB)",
        time_each(&long, |u, _, _| engines.threats.matches(u)),
    );
    let reqs: Vec<Request> = items
        .iter()
        .filter_map(|(u, k, d)| Request::new(u, d, k.as_adblock(), "get").ok())
        .collect();
    let mut times = Vec::new();
    for _ in 0..3 {
        times.clear();
        for r in &reqs {
            let t = Instant::now();
            std::hint::black_box(engines.content.check_network_request(r).should_block());
            times.push(t.elapsed().as_secs_f64() * 1e6);
        }
    }
    show("motor contenido (solo)", percentiles(times));

    let mut shield = Shield::empty();
    shield.install(engines);
    show(
        "referencia: antes (total)",
        time_each(&items, |u, d, k| shield.check_request_reference(u, d, k)),
    );
    show(
        "check_request (total)",
        time_each(&items, |u, d, k| shield.check_request(u, d, k)),
    );
    let blocked = items
        .iter()
        .filter(|(u, k, d)| shield.check_request(u, d, *k) != Decision::Allow)
        .count();
    println!("bloqueadas: {blocked} de {}", items.len());
}

/// Direcciones de forma rara que deben dar la misma decisión por el camino rápido y por el de
/// referencia (`Request::new`).
const RARAS: [&str; 22] = [
    "HTTPS://WWW.Googletagmanager.COM/gtm.js?id=GTM-1",
    "https://user:clave@www.googletagmanager.com/gtm.js",
    "https://www.googletagmanager.com:8443/gtm.js",
    "https://www.googletagmanager.com./gtm.js",
    "https://[2001:db8::1]/x.js",
    "https://127.0.0.1:8080/x.js",
    "https://a.example/ñandú.js",
    "https://münchen.example/x.js",
    "https://a.example/ruta con espacio.js",
    "https://a.example\\x.js",
    "https:////a.example/x.js",
    "https://a.example/x.js#fragmento",
    "https://a.example?solo=consulta",
    "http://a.example",
    "wss://a.example/socket",
    "ws://a.example/socket",
    "data:text/plain,hola",
    "blob:https://a.example/uuid",
    "about:blank",
    "file:///C:/x.js",
    "https://",
    "",
];

const KINDS: [RequestKind; 12] = [
    RequestKind::Document,
    RequestKind::Subdocument,
    RequestKind::Stylesheet,
    RequestKind::Image,
    RequestKind::Media,
    RequestKind::Font,
    RequestKind::Script,
    RequestKind::Xhr,
    RequestKind::Fetch,
    RequestKind::WebSocket,
    RequestKind::Ping,
    RequestKind::Other,
];

/// Decisión nueva e idéntica a la de referencia sobre todo el lote, con todos los tipos y con
/// documentos raros. Devuelve cuántas peticiones se compararon y cuántas no eran `Allow`.
fn comparar(shield: &Shield, items: &[Item]) -> (usize, usize) {
    let docs = [
        "",
        "about:blank",
        "https://a.example/",
        "https://WWW.Example.com/Pagina",
        "https://www.googletagmanager.com/",
        "http://localhost:3000/",
        "https://[::1]/x",
        "https://münchen.example/",
    ];
    let mut total = 0;
    let mut blocked = 0;
    let mut check = |url: &str, doc: &str, kind: RequestKind| {
        let want = shield.check_request_reference(url, doc, kind);
        // Dos veces: la segunda sale de lo recordado por documento.
        for _ in 0..2 {
            assert_eq!(
                shield.check_request(url, doc, kind),
                want,
                "{url:?} en {doc:?} ({kind:?})"
            );
        }
        total += 1;
        blocked += usize::from(want != Decision::Allow);
    };
    for (url, kind, doc) in items {
        check(url, doc, *kind);
        for extra in &docs {
            check(url, extra, *kind);
        }
    }
    for url in RARAS {
        for kind in KINDS {
            for doc in DOCS.iter().chain(&docs) {
                check(url, doc, kind);
            }
        }
    }
    (total, blocked)
}

#[test]
#[ignore = "usa los motores reales; correr en release"]
fn equivalencia_real() {
    let Some(engines) = load_real() else {
        println!("sin motores reales en {}", dir().display());
        return;
    };
    let mut shield = Shield::empty();
    shield.install(engines);
    let (total, blocked) = comparar(&shield, &batch(2000));
    println!("equivalencia real: {total} comparaciones iguales, {blocked} no permitidas");
}

#[test]
fn equivalencia_con_reglas_de_prueba() {
    let mut shield = Shield::empty();
    shield.install(Engines::from_lists(
        &["||googletagmanager.com^$third-party
||a.example^$script
@@||a.example/ok^
             ||tracker.example^$third-party,image
/adserver/*
||127.0.0.1^
||xn--mnchen-3ya.example^
             ||example.com^$domain=www.example.com
||localhost^$third-party
"],
        &["||malo.example^
||phish.example/login^
||a.example/ñandú.js^
||localhost^"],
    ));
    let mut items: Vec<Item> = Vec::new();
    for url in [
        "https://www.googletagmanager.com/gtm.js?id=1",
        "https://a.example/app.js",
        "https://a.example/ok/app.js",
        "https://tracker.example/p.gif",
        "https://cdn.tracker.example/adserver/x.js",
        "https://malo.example/x",
        "https://phish.example/login?a=1",
        "https://Malo.Example/X",
        "http://localhost:3000/api",
        "https://www.example.com/app.js",
        "https://CDN.EXAMPLE.COM/app.js",
    ] {
        for kind in KINDS {
            items.push((url.to_owned(), kind, "https://www.example.com/pagina"));
        }
    }
    let (total, blocked) = comparar(&shield, &items);
    assert!(total > 1000);
    assert!(blocked > 20, "el lote debe incluir bloqueos: {blocked}");
}

/// Páginas de `Get-SitiosPrueba` (`scripts\desglose.ps1`).
const PAGINAS: [&str; 15] = [
    "https://www.google.com/search?q=barranquilla",
    "https://es.wikipedia.org/wiki/Barranquilla",
    "https://www.youtube.com/",
    "https://github.com/rust-lang/rust",
    "https://www.mercadolibre.com.co/",
    "https://www.eltiempo.com/",
    "https://es.wikipedia.org/wiki/Colombia",
    "https://www.bbc.com/mundo",
    "https://stackoverflow.com/questions",
    "https://www.reddit.com/",
    "https://www.amazon.com/",
    "https://www.nytimes.com/",
    "https://edition.cnn.com/",
    "https://www.elespectador.com/",
    "https://docs.rs/",
];

/// Costo de armar la hoja del filtro cosmético, que hoy se calcula en cada `DOMContentLoaded`
/// del marco principal. Decide si vale la pena guardarla por sitio (E7 de la auditoría).
///
/// `cargo test -p tn-shield --release -- --ignored --nocapture medir_cosmetico`
#[test]
#[ignore = "mide con los motores reales; correr en release"]
fn medir_cosmetico() {
    let Some(engines) = load_real() else {
        println!("sin motores reales en {}", dir().display());
        return;
    };
    let mut shield = Shield::empty();
    shield.install(engines);
    let mut total = Vec::new();
    for page in PAGINAS {
        let mut us = Vec::new();
        let mut size = (0, 0);
        for _ in 0..30 {
            let t = Instant::now();
            let css = std::hint::black_box(shield.cosmetic_css(page));
            us.push(t.elapsed().as_secs_f64() * 1e6);
            size = css.map_or((0, 0), |c| (c.lines().count(), c.len()));
        }
        let (med, p99, _) = percentiles(us.clone());
        total.extend(us);
        println!(
            "{page:<46} mediana {med:8.1} us   max {p99:8.1} us   reglas {:5}   bytes {:6}",
            size.0, size.1
        );
    }
    show("todas las páginas", percentiles(total));
}

// ---------------------------------------------------------------------------------------------
// S3 (prueba de laboratorio, `#[ignore]`): costo de armar y cargar el motor con listas uBO/Brave.
// Se controla por variables de entorno; una configuración por proceso, para que la memoria
// privada del proceso (PowerShell `Get-Process`) no se contamine entre configuraciones.
//
//   S3_MODE=build|load   S3_LISTAS=ruta1;ruta2;...   S3_DAT=archivo serializado de salida/entrada
//   TECNONAV_ESCUDO=carpeta con `listas\` (lote sintético)
// ---------------------------------------------------------------------------------------------

/// (memoria privada, conjunto de trabajo) del proceso en bytes, vía PowerShell.
fn s3_mem() -> (u64, u64) {
    let pid = std::process::id();
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("$p=Get-Process -Id {pid}; \"$($p.PrivateMemorySize64) $($p.WorkingSet64)\""),
        ])
        .output()
        .expect("powershell");
    let s = String::from_utf8_lossy(&out.stdout);
    let mut it = s.split_whitespace().filter_map(|x| x.parse::<u64>().ok());
    (it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn mb(b: u64) -> f64 {
    b as f64 / 1_048_576.0
}

const S3_SITIOS: [&str; 6] = [
    "https://www.youtube.com/watch?v=abcdefghijk",
    "https://open.spotify.com/",
    "https://www.twitch.tv/directory",
    "https://www.eltiempo.com/",
    "https://www.elespectador.com/",
    "https://es.wikipedia.org/wiki/Navegador_web",
];

#[test]
#[ignore = "S3: laboratorio de listas; ver cabecera del bloque"]
fn s3_medir() {
    use adblock::lists::ParseOptions;
    use adblock::{Engine, FilterSet};

    let mode = std::env::var("S3_MODE").unwrap_or_else(|_| "build".into());
    let dat = PathBuf::from(std::env::var("S3_DAT").expect("S3_DAT"));
    let (p0, w0) = s3_mem();
    let engine = if mode == "build" {
        let paths = std::env::var("S3_LISTAS").expect("S3_LISTAS");
        let texts: Vec<String> = paths
            .split(';')
            .filter(|p| !p.is_empty())
            .map(|p| fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}")))
            .collect();
        let bytes: usize = texts.iter().map(String::len).sum();
        let t = Instant::now();
        let mut set = FilterSet::new(false);
        for text in &texts {
            set.add_filter_list(text.clone(), ParseOptions::default());
        }
        let t_parse = t.elapsed();
        let t2 = Instant::now();
        let engine = Engine::new_with_filter_set(set);
        let t_build = t2.elapsed();
        let t3 = Instant::now();
        let ser = engine.serialize();
        let t_ser = t3.elapsed();
        fs::write(&dat, &ser).expect("escribir dat");
        drop(texts);
        let (p1, w1) = s3_mem();
        println!(
            "BUILD listas={} texto={:.2}MB parse={:?} new_engine={:?} serialize={:?} serializado={:.2}MB mem_privada_delta={:.1}MB ws_delta={:.1}MB",
            paths.split(';').filter(|p| !p.is_empty()).count(),
            bytes as f64 / 1_048_576.0,
            t_parse,
            t_build,
            t_ser,
            ser.len() as f64 / 1_048_576.0,
            mb(p1) - mb(p0),
            mb(w1) - mb(w0)
        );
        return;
    } else {
        let bytes = fs::read(&dat).expect("leer dat");
        let t = Instant::now();
        let mut e = Engine::default();
        e.deserialize(&bytes).expect("deserialize");
        let t_de = t.elapsed();
        let len = bytes.len();
        drop(bytes);
        let (p1, w1) = s3_mem();
        println!(
            "LOAD serializado={:.2}MB deserialize={:?} mem_privada_delta={:.1}MB ws_delta={:.1}MB (abs priv={:.1}MB ws={:.1}MB)",
            len as f64 / 1_048_576.0,
            t_de,
            mb(p1) - mb(p0),
            mb(w1) - mb(w0),
            mb(p1),
            mb(w1)
        );
        e
    };

    // Latencia por petición sobre el lote sintético (solo motor de contenido).
    let items = batch(5000);
    let reqs: Vec<Request> = items
        .iter()
        .filter_map(|(u, k, d)| Request::new(u, d, k.as_adblock(), "get").ok())
        .collect();
    let mut times = Vec::new();
    let mut blocked = 0;
    for pass in 0..4 {
        for r in &reqs {
            let t = Instant::now();
            let res = engine.check_network_request(r);
            let us = t.elapsed().as_secs_f64() * 1e6;
            if pass > 0 {
                times.push(us);
            } else {
                blocked += usize::from(res.should_block());
            }
        }
    }
    show("check_network_request", percentiles(times));
    println!("lote={} bloqueadas~{blocked}", reqs.len());

    // Cosmético por sitio (sin recursos cargados: no hay `injected_script`; solo selectores y
    // procedurales que el motor asocia al sitio).
    for page in S3_SITIOS {
        let mut us = Vec::new();
        let mut r = None;
        for _ in 0..20 {
            let t = Instant::now();
            r = Some(engine.url_cosmetic_resources(page));
            us.push(t.elapsed().as_secs_f64() * 1e6);
        }
        let r = r.unwrap();
        println!(
            "COSM {page:<46} mediana {:7.1}us ocultar={} procedurales={} excepciones={} script_bytes={}",
            percentiles(us).0,
            r.hide_selectors.len(),
            r.procedural_actions.len(),
            r.exceptions.len(),
            r.injected_script.len()
        );
    }
    let (p2, w2) = s3_mem();
    println!("FIN mem_privada={:.1}MB ws={:.1}MB", mb(p2), mb(w2));
}

// 5.1 (laboratorio, `#[ignore]`): las cuatro listas de uBlock Origin bajadas a mano en
// `TN_UBO_DIR` (filters.min.txt, privacy.txt, quick-fixes.txt, unbreak.txt) compilan con el
// preproceso y el permiso de confianza; mide el armado y el tamaño serializado.
#[test]
#[ignore = "5.1: usa las listas reales de uBlock Origin; correr en release"]
fn ubo_listas_reales() {
    let Some(dir) = std::env::var_os("TN_UBO_DIR").map(PathBuf::from) else {
        eprintln!("sin TN_UBO_DIR: nada que medir");
        return;
    };
    let mut builder = super::EnginesBuilder::new();
    let mut lines_in = 0;
    let mut lines_out = 0;
    let started = Instant::now();
    for name in [
        "filters.min.txt",
        "privacy.txt",
        "quick-fixes.txt",
        "unbreak.txt",
    ] {
        let text = fs::read_to_string(dir.join(name)).expect("lista");
        lines_in += text.lines().count();
        let kept = crate::preproceso::preprocess(text.clone());
        lines_out += kept.lines().count();
        assert!(
            !kept.lines().any(|l| l.trim_start().starts_with("!#if")),
            "{name}: quedó una directiva"
        );
        builder.add_content(text, true);
    }
    let mut engines = builder.build();
    let built = started.elapsed();
    let (content, _) = engines.serialize();
    eprintln!(
        "líneas {lines_in} -> {lines_out} tras !#if; armado {built:?}; motor {} KiB",
        content.len() / 1024
    );
    // 5.2: con los recursos convertidos (`TN_UBO_RECURSOS`, carpeta con `recursos-*.txt`),
    // YouTube recibe sus scriptlets, incluidos los «de confianza».
    if let Some(dir) = std::env::var_os("TN_UBO_RECURSOS") {
        let started = Instant::now();
        let resources = crate::ubo::load(&PathBuf::from(dir)).expect("recursos en caché");
        let loaded = started.elapsed();
        engines.use_ubo(resources);
        eprintln!(
            "recursos: leídos en {loaded:?}; {} guiones, {} redirecciones",
            engines.scriptlet_count(),
            engines.redirect_count()
        );
        for page in [
            "https://www.youtube.com/watch?v=abc",
            "https://www.eltiempo.com/",
            "https://example.com/",
        ] {
            let started = Instant::now();
            let res = engines.content.url_cosmetic_resources(page);
            eprintln!(
                "{page}: guion {} bytes en {:?}",
                res.injected_script.len(),
                started.elapsed()
            );
        }
        let yt = engines
            .content
            .url_cosmetic_resources("https://www.youtube.com/watch?v=abc")
            .injected_script;
        assert!(
            yt.contains("trustedReplaceXhrResponse("),
            "falta la regla de confianza"
        );
        assert!(yt.contains("jsonPrune"), "falta json-prune");
        let mut redirected = 0;
        for url in [
            "https://imasdk.googleapis.com/js/sdkloader/ima3.js",
            "https://www.googletagservices.com/tag/js/gpt.js",
            "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://www.google-analytics.com/analytics.js",
            "https://www.googletagmanager.com/gtm.js?id=GTM-X",
        ] {
            let rq =
                Request::new(url, "https://www.example.com/", "script", "get").expect("petición");
            let result = engines.content.check_network_request(&rq);
            let body = result
                .redirect
                .as_deref()
                .and_then(|r| engines.redirect_body(r));
            redirected += usize::from(body.is_some());
            eprintln!(
                "{url}: bloqueo {} redirección {:?}",
                result.should_block(),
                body.map(|b| (b.mime, b.bytes.len()))
            );
        }
        assert!(redirected > 0, "ninguna redirección resuelta");
    }
    let mut shield = Shield::empty();
    shield.install(engines);
    let page = "https://www.youtube.com/watch?v=abc";
    let css = shield.cosmetic_css(page).unwrap_or_default();
    eprintln!("youtube: {} selectores", css.lines().count());
    assert!(
        shield.check_request(
            "https://googleads.g.doubleclick.net/pagead/id",
            page,
            RequestKind::Xhr
        ) != Decision::Allow
    );
}

// 5.5 (laboratorio, `#[ignore]`): las peticiones reales de un sitio, en orden, por un escudo
// recién cargado (en frío) y otra vez (en caliente). `TN_PETICIONES` es un archivo con
// `tipo<TAB>dirección` por línea (tipos del protocolo de depuración); `TN_DOCUMENTO`, la
// dirección de la página. Muestra solo hosts, nunca rutas.
#[test]
#[ignore = "5.5: peticiones reales de un sitio; correr en release"]
fn medir_sitio_real() {
    let Some(path) = std::env::var_os("TN_PETICIONES").map(PathBuf::from) else {
        println!("sin TN_PETICIONES: nada que medir");
        return;
    };
    let document =
        std::env::var("TN_DOCUMENTO").unwrap_or_else(|_| "https://www.eltiempo.com/".into());
    let text = fs::read_to_string(path).expect("peticiones");
    let items: Vec<(RequestKind, String)> = text
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(kind, url)| {
            let kind = match kind {
                "Document" => RequestKind::Subdocument,
                "Stylesheet" => RequestKind::Stylesheet,
                "Image" => RequestKind::Image,
                "Media" => RequestKind::Media,
                "Font" => RequestKind::Font,
                "Script" => RequestKind::Script,
                "XHR" => RequestKind::Xhr,
                "Fetch" => RequestKind::Fetch,
                "WebSocket" => RequestKind::WebSocket,
                "Ping" => RequestKind::Ping,
                _ => RequestKind::Other,
            };
            (kind, url.to_owned())
        })
        .collect();
    let started = Instant::now();
    let Some(engines) = load_real() else {
        println!("sin motores reales en {}", dir().display());
        return;
    };
    println!("motores cargados en {:?}", started.elapsed());
    if std::env::var_os("TN_CALENTAR").is_some() {
        let started = Instant::now();
        engines.warm_up();
        println!("calentados en {:?}", started.elapsed());
    }
    let mut shield = Shield::empty();
    shield.install(engines);
    let host = |u: &str| u.split('/').nth(2).unwrap_or("").to_owned();
    for pass in ["frío", "caliente"] {
        let mut times: Vec<(f64, usize)> = Vec::with_capacity(items.len());
        let mut blocked = 0;
        for (i, (kind, url)) in items.iter().enumerate() {
            let t = Instant::now();
            let d = std::hint::black_box(shield.check_request(url, &document, *kind));
            times.push((t.elapsed().as_secs_f64() * 1e6, i));
            blocked += usize::from(d != Decision::Allow);
        }
        let total: f64 = times.iter().map(|t| t.0).sum();
        let (med, p99, _) = percentiles(times.iter().map(|t| t.0).collect());
        times.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!(
            "{pass}: {} peticiones, {blocked} bloqueadas, total {:.0} us, mediana {med:.1} us, p99 {p99:.1} us",
            items.len(),
            total
        );
        for (us, i) in times.iter().take(6) {
            let (kind, url) = &items[*i];
            println!("   {us:8.1} us  #{i:<3} {kind:?} {}", host(url));
        }
    }
}

// 6.9 (laboratorio, `#[ignore]`): cuánta memoria del proceso ocupan los motores del escudo.
// Lee la carpeta `TECNONAV_ESCUDO` (la misma de `estado.txt`, `motor-*.dat` y `recursos-*.txt`),
// carga los motores como lo hace el hilo de listas y apunta memoria privada y conjunto de
// trabajo (PowerShell `Get-Process`) tras cada paso. Un proceso por corrida, en modo de prueba
// (sin optimizar): la cifra de datos es la misma que la de release salvo por la pila.
#[test]
#[ignore = "6.9: memoria de los motores; correr con --nocapture"]
fn medir_memoria_motores() {
    let dir = dir();
    let step = |label: &str, base: (u64, u64)| {
        let (p, w) = s3_mem();
        println!(
            "{label:<44} privada {:7.1} MB (+{:6.1})   trabajo {:7.1} MB (+{:6.1})",
            mb(p),
            mb(p.saturating_sub(base.0)),
            mb(w),
            mb(w.saturating_sub(base.1)),
        );
        (p, w)
    };
    let base = step("proceso de prueba al inicio", (0, 0));

    let content = fs::read(dir.join("motor-contenido.dat")).expect("motor-contenido.dat");
    let threats = fs::read(dir.join("motor-amenazas.dat")).expect("motor-amenazas.dat");
    println!(
        "archivos: contenido {:.2} MB, amenazas {:.2} MB",
        mb(content.len() as u64),
        mb(threats.len() as u64)
    );
    step("tras leer los dos .dat al búfer", base);

    let mut engines = Engines::from_serialized(&content, &threats, 7, 2).expect("motores");
    step("tras deserializar (búferes aún vivos)", base);
    drop(content);
    drop(threats);
    let after_engines = step("tras soltar los búferes (solo motores)", base);

    if let Some(resources) = crate::ubo::load(&dir) {
        let scriptlets = resources.scriptlets.len();
        let redirects = resources.redirects.len();
        let kept = resources.clone();
        engines.use_ubo(resources);
        println!("recursos uBO: {scriptlets} guiones, {redirects} redirecciones");
        let after_ubo = step("tras use_ubo (copia de la caché aún viva)", after_engines);
        drop(kept);
        step(
            "tras soltar la copia de la caché de recursos",
            after_engines,
        );
        println!(
            "recursos de uBO retenidos por el motor: ~{:.1} MB privados",
            mb(after_ubo.0.saturating_sub(after_engines.0))
        );
    } else {
        println!("sin recursos de uBO en {}", dir.display());
    }

    let before_warm = step("antes de calentar", base);
    engines.warm_up();
    step("tras warm_up (tablas a pedido)", before_warm);

    let mut shield = Shield::empty();
    shield.install(engines);
    let paginas = [
        "https://www.eltiempo.com/",
        "https://www.elespectador.com/",
        "https://www.youtube.com/watch?v=abc",
        "https://www.semana.com/",
        "https://www.infobae.com/",
        "https://www.marca.com/",
    ];
    for page in paginas {
        // Primera vez (arma hoja y guion del host) y segunda (sale de la caché por host).
        let t = Instant::now();
        std::hint::black_box(shield.cosmetic_css(page));
        std::hint::black_box(shield.page_script(page));
        let first = t.elapsed();
        let t = Instant::now();
        std::hint::black_box(shield.cosmetic_css(page));
        std::hint::black_box(shield.page_script(page));
        let again = t.elapsed();
        let host = page.split('/').nth(2).unwrap_or("");
        println!("hoja y guion de {host:<24} primera {first:>10.1?}   repetida {again:>10.1?}");
    }
    step("tras 6 hojas cosméticas y guiones", before_warm);
    let items = batch(2000);
    for (url, kind, doc) in &items {
        std::hint::black_box(shield.check_request(url, doc, *kind));
    }
    step("tras 2000 peticiones de lote sintético", before_warm);
}

/// (pico de memoria privada, pico del conjunto de trabajo) del proceso en bytes.
fn peaks() -> (u64, u64) {
    let pid = std::process::id();
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "$p=Get-Process -Id {pid}; \"$($p.PeakPagedMemorySize64) $($p.PeakWorkingSet64)\""
            ),
        ])
        .output()
        .expect("powershell");
    let s = String::from_utf8_lossy(&out.stdout);
    let mut it = s.split_whitespace().filter_map(|x| x.parse::<u64>().ok());
    (it.next().unwrap_or(0), it.next().unwrap_or(0))
}

// 6.9 (laboratorio, `#[ignore]`): el pico de memoria al rearmar los motores desde las listas
// de texto (lo que hace el hilo de listas cuando alguna lista cambia o la caché falta), y
// cuánto cuesta soltar los motores viejos al instalar los nuevos (se hace en el hilo de
// interfaz). Mismo `TECNONAV_ESCUDO`; usa los archivos de `listas\` según `estado.txt`.
#[test]
#[ignore = "6.9: pico al reconstruir; correr con --nocapture, un proceso por corrida"]
fn medir_pico_reconstruccion() {
    let dir = dir();
    let base = s3_mem();
    let content_ids = [
        "easylist",
        "easylist-spanish",
        "easyprivacy",
        "ubo-filters",
        "ubo-privacy",
        "ubo-quick-fixes",
        "ubo-unbreak",
    ];
    let threat_ids = ["urlhaus", "phishing"];
    let read = |id: &str| fs::read_to_string(dir.join("listas").join(format!("{id}.txt"))).ok();
    let content: Vec<String> = content_ids.iter().filter_map(|i| read(i)).collect();
    let threats: Vec<String> = threat_ids.iter().filter_map(|i| read(i)).collect();
    let bytes: usize = content.iter().chain(&threats).map(String::len).sum();
    println!(
        "listas: {} de contenido y {} de amenazas, {:.1} MB de texto",
        content.len(),
        threats.len(),
        bytes as f64 / 1_048_576.0
    );
    let started = Instant::now();
    let content_refs: Vec<&str> = content.iter().map(String::as_str).collect();
    let threat_refs: Vec<&str> = threats.iter().map(String::as_str).collect();
    let engines = Engines::from_lists(&content_refs, &threat_refs);
    println!("armado: {:?}", started.elapsed());
    let (peak_private, peak_ws) = peaks();
    println!(
        "pico durante el armado (textos vivos): privada {:.1} MB, trabajo {:.1} MB",
        mb(peak_private),
        mb(peak_ws)
    );
    let (c, t) = engines.serialize();
    println!(
        "serializado: contenido {:.2} MB, amenazas {:.2} MB",
        mb(c.len() as u64),
        mb(t.len() as u64)
    );
    drop((content, threats, c, t));
    let now = s3_mem();
    println!(
        "tras soltar textos y serializados: privada {:.1} MB (+{:.1}), trabajo {:.1} MB (+{:.1})",
        mb(now.0),
        mb(now.0.saturating_sub(base.0)),
        mb(now.1),
        mb(now.1.saturating_sub(base.1))
    );
    let mut shield = Shield::empty();
    shield.install(engines);
    // Soltar el juego viejo al instalar el nuevo corre en el hilo de interfaz.
    let second = Engines::from_lists(&["||a.example^"], &["||b.example^"]);
    let t = Instant::now();
    shield.install(second);
    println!(
        "instalar un juego nuevo (suelta el viejo): {:?}",
        t.elapsed()
    );
}

// Gmail con las listas reales: qué decide el escudo para las direcciones que Gmail necesita.
// `TECNONAV_ESCUDO` apunta a una carpeta con `listas\`.
#[test]
#[ignore = "revisión de Gmail; correr con --nocapture"]
fn revisar_gmail() {
    let dir = dir();
    let content_ids = [
        "easylist",
        "easylist-spanish",
        "easyprivacy",
        "ubo-filters",
        "ubo-privacy",
        "ubo-quick-fixes",
        "ubo-unbreak",
    ];
    let threat_ids = ["urlhaus", "phishing"];
    let read = |id: &str| fs::read_to_string(dir.join("listas").join(format!("{id}.txt"))).ok();
    let content: Vec<String> = content_ids.iter().filter_map(|i| read(i)).collect();
    let threats: Vec<String> = threat_ids.iter().filter_map(|i| read(i)).collect();
    println!("listas: {} + {}", content.len(), threats.len());
    let content_refs: Vec<&str> = content.iter().map(String::as_str).collect();
    let threat_refs: Vec<&str> = threats.iter().map(String::as_str).collect();
    let mut shield = Shield::empty();
    shield.install(Engines::from_lists(&content_refs, &threat_refs));
    let doc = "https://mail.google.com/mail/u/0/#inbox";
    let cases = [
        ("https://mail.google.com/mail/u/0/", RequestKind::Document),
        (
            "https://mail.google.com/sync/u/0/i/bv?hl=es&c=1&rt=r&pt=ji",
            RequestKind::Fetch,
        ),
        (
            "https://mail.google.com/sync/u/0/i/s?hl=es&c=2&rt=r&pt=ji",
            RequestKind::Fetch,
        ),
        (
            "https://mail.google.com/sync/u/0/i/fd?hl=es&c=3&rt=r&pt=ji",
            RequestKind::Fetch,
        ),
        (
            "https://mail.google.com/mail/u/0/channel/bind?VER=8&RID=1&CVER=5&zx=a&t=1",
            RequestKind::Xhr,
        ),
        (
            "https://mail.google.com/mail/u/0/?ui=2&ik=abc&jsver=x&rid=y&view=cv",
            RequestKind::Xhr,
        ),
        (
            "https://mail.google.com/mail/u/0/logstreamz",
            RequestKind::Xhr,
        ),
        (
            "https://mail.google.com/mail/u/0/s/?view=snatch&at=x",
            RequestKind::Xhr,
        ),
        (
            "https://mail.google.com/_/scs/mail-static/_/js/k=gmail.main.es.abc/am=x/rs=y/m=b",
            RequestKind::Script,
        ),
        (
            "https://mail.google.com/mail/u/0/?ui=2&view=bsp&ver=x",
            RequestKind::Subdocument,
        ),
        (
            "https://www.gstatic.com/_/mss/boq-identity/_/js/k=boq-identity.x/m=b",
            RequestKind::Script,
        ),
        (
            "https://fonts.googleapis.com/css2?family=Google+Symbols:opsz,wght,FILL,GRAD@20..48,100..700,0..1,-50..200",
            RequestKind::Stylesheet,
        ),
        (
            "https://fonts.googleapis.com/css?family=Google+Sans:400,500,700|Google+Sans+Text:400,500,700&lang=es",
            RequestKind::Stylesheet,
        ),
        (
            "https://fonts.gstatic.com/s/googlesymbols/v300/HhzMU5Ak9u-oMExPeInvcuEmPosC9zyteYEFU68cPrjdKM1XLPTxlGmzczpgWvF1d8Yp7AudBnt3CPar1JFWjoLAUv3G-tSNljixIIGUsC62cYrKiAw.woff2",
            RequestKind::Font,
        ),
        (
            "https://fonts.gstatic.com/s/googlesans/v58/4UaGrENHsxJlGDuGo1OIlL3Owp4.woff2",
            RequestKind::Font,
        ),
        (
            "https://ssl.gstatic.com/ui/v1/icons/mail/rfr/logo_gmail_lockup_default_1x_r5.png",
            RequestKind::Image,
        ),
        (
            "https://www.gstatic.com/images/icons/material/system_gm/1x/inbox_black_20dp.png",
            RequestKind::Image,
        ),
        (
            "https://lh3.googleusercontent.com/a/ACg8ocJabc=s64-c",
            RequestKind::Image,
        ),
        (
            "https://lh3.googleusercontent.com/ogw/AF2bZyiabc=s32-c-mo",
            RequestKind::Image,
        ),
        (
            "https://accounts.google.com/RotateCookiesPage?og_pid=23&rot=3&origin=https%3A%2F%2Fmail.google.com&exp_id=0",
            RequestKind::Subdocument,
        ),
        (
            "https://accounts.google.com/RotateCookies",
            RequestKind::Xhr,
        ),
        (
            "https://accounts.google.com/ListAccounts?gpsia=1&source=ogb&atic=1&mo=1&mn=1&hl=es&ts=1",
            RequestKind::Subdocument,
        ),
        (
            "https://accounts.google.com/CheckCookie?continue=https://mail.google.com/mail/",
            RequestKind::Document,
        ),
        (
            "https://apis.google.com/_/scs/abc-static/_/js/k=gapi.gapi.en.abc/m=gapi_iframes/rt=j/sv=1",
            RequestKind::Script,
        ),
        ("https://apis.google.com/js/api.js", RequestKind::Script),
        // Barra de cuenta de Google (Gbar, «OneGoogle»): la consola de Gmail decía
        // «Exceeded max retries while waiting for Gbar to load» (2026-11-27).
        (
            "https://www.gstatic.com/og/_/js/k=og.qtm.es_419.abc.O/rt=j/m=qabr,q_dnp,qcwid,qapid,qald,q_dg/exm=qaaw,qadd,qaid,qein,qhaw,qhba,qhbr,qhch,qhga,qhid,qhin/d=1/ed=1/rs=AA2YrTt",
            RequestKind::Script,
        ),
        (
            "https://www.gstatic.com/og/_/ss/k=og.qtm.abc.L.W.O/m=qcwid,d_b_gm3,d_wi_gm3,d_lo_gm3/excm=qaaw,qadd,qaid,qein,qhaw,qhba,qhbr,qhch,qhga,qhid,qhin/d=1/ed=1/ct=zgms/rs=AA2YrTs",
            RequestKind::Stylesheet,
        ),
        (
            "https://ogs.google.com/u/0/widget/account?amb=1&bc=1&origin=https%3A%2F%2Fmail.google.com&cn=account&pid=23&spid=23&hl=es",
            RequestKind::Subdocument,
        ),
        (
            "https://ogs.google.com/u/0/_/OneGoogleWidgetUi/data/batchexecute?rpcids=abc&source-path=%2Fu%2F0%2Fwidget%2Faccount",
            RequestKind::Xhr,
        ),
        (
            "https://www.gstatic.com/_/mss/boq-one-google/_/js/k=boq-one-google.OneGoogleWidgetUi.es_419.abc.es5.O/am=x/d=1/rs=y/m=_b,_tp",
            RequestKind::Script,
        ),
        (
            "https://signaler-pa.clients6.google.com/punctual/v1/chooseServer?key=AIzaSyabc",
            RequestKind::Xhr,
        ),
        (
            "https://mail.google.com/mail/u/0/data?token=abc&dbv=112&isils=0",
            RequestKind::Subdocument,
        ),
        (
            "https://ogs.google.com/u/0/widget/app?bc=1&origin=https%3A%2F%2Fmail.google.com&cn=app&pid=23&spid=23&hl=es",
            RequestKind::Subdocument,
        ),
        (
            "https://peoplestack-pa.clients6.google.com/$rpc/peoplestack.PeopleStackAutocompleteService/Autocomplete",
            RequestKind::Fetch,
        ),
        (
            "https://signaler-pa.clients6.google.com/punctual/multi-watch/channel?VER=8&gsessionid=x&key=y&RID=rpc&SID=z&AID=0&CI=0&TYPE=xmlhttp&zx=a&t=1",
            RequestKind::Xhr,
        ),
        (
            "https://chat.google.com/u/0/frame?shell=9&hl=es&origin=https%3A%2F%2Fmail.google.com",
            RequestKind::Subdocument,
        ),
        (
            "https://clients6.google.com/static/proxy.html?usegapi=1",
            RequestKind::Subdocument,
        ),
        ("https://www.google.com/js/bg/abc.js", RequestKind::Script),
        (
            "https://waa-pa.clients6.google.com/$rpc/google.internal.waa.v1.Waa/Create",
            RequestKind::Fetch,
        ),
        (
            "https://play.google.com/log?format=json&hasfast=true&authuser=0",
            RequestKind::Xhr,
        ),
        (
            "https://mail.google.com/mail/u/0/?ui=2&ik=abc&attid=0.1&permmsgid=msg-f:1&th=1&view=att&disp=thd",
            RequestKind::Image,
        ),
        (
            "https://mail-attachment.googleusercontent.com/attachment/u/0/?ui=2&ik=abc&attid=0.1",
            RequestKind::Image,
        ),
        (
            "https://contacts.google.com/widget/hovercard/v/2?origin=https%3A%2F%2Fmail.google.com",
            RequestKind::Subdocument,
        ),
        (
            "https://addons-pa.clients6.google.com/$rpc/google.internal.apps.addons.v1.AddOnService/ListInstallations",
            RequestKind::Fetch,
        ),
        (
            "https://www.google.com/images/cleardot.gif",
            RequestKind::Image,
        ),
        (
            "https://mail.google.com/mail/u/0/images/cleardot.gif?zx=abc",
            RequestKind::Image,
        ),
    ];
    for (url, kind) in cases {
        let decision = shield.check_request(url, doc, kind);
        let mark = if decision == Decision::Allow {
            "ok    "
        } else {
            "BLOQUEA"
        };
        println!("{mark} {decision:?} {kind:?} {url}");
    }
}

//! Actualización real del escudo, sin ventanas. Baja las listas por defecto a una carpeta
//! de pruebas, arma los motores y mide el costo por consulta.
//!
//! Uso: `cargo run -p tn-shield --example actualizar --release [carpeta]`
//! Córralo dos veces: la segunda debe salir de la caché y ser mucho más rápida.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use tn_shield::{Decision, Engines, LoadSource, RequestKind, Shield, default_lists, start_loading};

const DEFAULT_DIR: &str = r"D:\TECNONAV-BUILD\shield-prueba";
const QUERIES: usize = 100_000;

fn size_of(path: &Path) -> String {
    match fs::metadata(path) {
        Ok(m) => format!("{:.2} MiB", m.len() as f64 / (1024.0 * 1024.0)),
        Err(_) => "no existe".to_owned(),
    }
}

fn main() {
    let dir: PathBuf = std::env::args_os()
        .nth(1)
        .map_or_else(|| PathBuf::from(DEFAULT_DIR), PathBuf::from);
    let lists = default_lists();
    println!("Carpeta: {}", dir.display());

    let started = Instant::now();
    let rx = start_loading(
        dir.clone(),
        lists.clone(),
        Duration::from_secs(12 * 3600),
        || {},
    );
    let mut shield = Shield::empty();
    let mut results = 0;
    loop {
        match rx.recv_timeout(Duration::from_secs(300)) {
            Ok(loaded) => {
                results += 1;
                let source = match loaded.source {
                    LoadSource::Cache => "caché",
                    LoadSource::Download => "descarga",
                };
                println!(
                    "[{:>7.2?}] resultado {results}: {source}; listas de contenido {}, de amenazas {}; fallaron: {:?}",
                    started.elapsed(),
                    loaded.engines.content_lists(),
                    loaded.engines.threat_lists(),
                    loaded.failed
                );
                shield.install(loaded.engines);
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                println!("tiempo agotado esperando al hilo de trabajo");
                break;
            }
        }
    }
    println!(
        "[{:>7.2?}] canal cerrado; resultados: {results}; escudo listo: {}",
        started.elapsed(),
        shield.is_ready()
    );

    println!("\nListas en disco:");
    for l in &lists {
        println!(
            "  {:<18} {:>10}  {}",
            l.id,
            size_of(&dir.join("listas").join(format!("{}.txt", l.id))),
            l.name
        );
    }
    println!("Cachés:");
    for name in ["motor-contenido.dat", "motor-amenazas.dat", "estado.txt"] {
        println!("  {name:<20} {:>10}", size_of(&dir.join(name)));
    }

    // Tiempo de armado de cada motor desde las listas guardadas.
    let read = |id: &str| fs::read_to_string(dir.join("listas").join(format!("{id}.txt"))).ok();
    let content: Vec<String> = lists
        .iter()
        .filter(|l| l.kind == tn_shield::ListKind::Content)
        .filter_map(|l| read(l.id))
        .collect();
    let threats: Vec<String> = lists
        .iter()
        .filter(|l| l.kind == tn_shield::ListKind::Threats)
        .filter_map(|l| read(l.id))
        .collect();
    let content_refs: Vec<&str> = content.iter().map(String::as_str).collect();
    let threat_refs: Vec<&str> = threats.iter().map(String::as_str).collect();
    println!("\nArmado desde texto (para comparar con la caché):");
    let t = Instant::now();
    let _content_only = Engines::from_lists(&content_refs, &[]);
    println!("  motor de contenido: {:.2?}", t.elapsed());
    let t = Instant::now();
    let _threats_only = Engines::from_lists(&[], &threat_refs);
    println!("  motor de amenazas:  {:.2?}", t.elapsed());

    if !shield.is_ready() {
        println!("\nSin motores: no hay nada que medir.");
        return;
    }

    // Amenaza real: la primera regla `||host...` de la lista de URLhaus.
    if let Some(text) = read("urlhaus")
        && let Some(rule) = text.lines().find(|l| l.starts_with("||"))
    {
        let target = rule
            .trim_start_matches("||")
            .split(['^', '$'])
            .next()
            .unwrap_or("");
        let url = format!("https://{target}");
        println!(
            "\nPrueba con una amenaza real de URLhaus: is_threat = {}, subrecurso = {:?}",
            shield.is_threat(&url),
            shield.check_request(&url, "https://example.com/", RequestKind::Script)
        );
    }

    // Consultas mezcladas: anuncios, rastreadores, sitios normales, de varios tipos.
    let pool: [(&str, &str, RequestKind); 12] = [
        (
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://www.elmundo.es/",
            RequestKind::Script,
        ),
        (
            "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
            "https://www.marca.com/",
            RequestKind::Script,
        ),
        (
            "https://www.google-analytics.com/analytics.js",
            "https://www.bbc.com/news",
            RequestKind::Script,
        ),
        (
            "https://connect.facebook.net/en_US/fbevents.js",
            "https://www.example.com/",
            RequestKind::Script,
        ),
        (
            "https://www.elmundo.es/assets/css/main.css",
            "https://www.elmundo.es/",
            RequestKind::Stylesheet,
        ),
        (
            "https://fonts.gstatic.com/s/roboto/v30/font.woff2",
            "https://www.example.com/",
            RequestKind::Font,
        ),
        (
            "https://www.example.com/img/foto-portada.jpg",
            "https://www.example.com/",
            RequestKind::Image,
        ),
        (
            "https://api.example.com/v1/articulos?page=2",
            "https://www.example.com/",
            RequestKind::Fetch,
        ),
        (
            "https://cdn.jsdelivr.net/npm/vue@3/dist/vue.global.js",
            "https://www.example.com/",
            RequestKind::Script,
        ),
        (
            "https://www.youtube.com/embed/abc123",
            "https://www.example.com/",
            RequestKind::Subdocument,
        ),
        (
            "https://www.example.com/",
            "https://www.example.com/",
            RequestKind::Document,
        ),
        (
            "wss://stream.example.com/socket",
            "https://www.example.com/",
            RequestKind::WebSocket,
        ),
    ];
    let urls: Vec<String> = (0..QUERIES)
        .map(|i| {
            let (url, _, _) = pool[i % pool.len()];
            format!("{url}{}{i}", if url.contains('?') { "&n=" } else { "?n=" })
        })
        .collect();
    let (mut allow, mut content_blocks, mut threat_blocks) = (0usize, 0usize, 0usize);
    let t = Instant::now();
    for (i, url) in urls.iter().enumerate() {
        let (_, doc, kind) = pool[i % pool.len()];
        match shield.check_request(url, doc, kind) {
            Decision::Allow => allow += 1,
            Decision::BlockContent | Decision::BlockOwnSite => content_blocks += 1,
            Decision::BlockThreat => threat_blocks += 1,
        }
    }
    let total = t.elapsed();
    println!(
        "\ncheck_request: {QUERIES} consultas en {total:.2?}; media {:.2} us por consulta",
        total.as_secs_f64() * 1e6 / QUERIES as f64
    );
    println!(
        "  permitidas {allow}, contenido bloqueado {content_blocks}, amenazas bloqueadas {threat_blocks}"
    );

    let t = Instant::now();
    for url in &urls[..10_000] {
        let _ = shield.is_threat(url);
    }
    println!(
        "is_threat: media {:.2} us por consulta",
        t.elapsed().as_secs_f64() * 1e6 / 10_000.0
    );

    println!("\ncosmetic_css:");
    for page in [
        "https://www.elmundo.es/",
        "https://www.marca.com/",
        "https://www.example.com/",
    ] {
        let t = Instant::now();
        let mut css = None;
        for _ in 0..200 {
            css = shield.cosmetic_css(page);
        }
        let per = t.elapsed().as_secs_f64() * 1e3 / 200.0;
        let (rules, bytes) = css
            .as_deref()
            .map_or((0, 0), |c| (c.lines().count(), c.len()));
        println!("  {page:<28} {rules:>5} reglas, {bytes:>7} bytes, {per:.3} ms por llamada");
    }
}

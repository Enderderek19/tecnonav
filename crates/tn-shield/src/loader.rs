//! Carga y actualización de las listas en un hilo de trabajo.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use crate::cache::{self, State, Stored};
use crate::engines::Engines;
use crate::fetch::{self, Fetched, Validators};
use crate::lists::{ListError, ListSource, is_safe_id};
use crate::resources::UboResources;
use crate::ubo;

/// De dónde salieron los motores de un [`Loaded`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadSource {
    /// De la caché en disco (motores compilados, o rearmados con las listas guardadas).
    Cache,
    /// Con listas recién bajadas.
    Download,
}

/// Resultado de una carga o actualización hecha en el hilo de trabajo.
pub struct Loaded {
    pub engines: Engines,
    /// De dónde salieron: de la caché en disco, o recién bajadas.
    pub source: LoadSource,
    /// Listas que no se pudieron bajar o validar esta vez (se siguió con la copia anterior, si había).
    pub failed: Vec<&'static str>,
}

/// Lanza el trabajo en un hilo propio y devuelve de inmediato:
/// 1. Si hay motores compilados en caché, los entrega primero (`LoadSource::Cache`), rápido.
/// 2. Si las listas tienen más de `max_age` o faltan, las baja, las valida, arma los motores,
///    guarda la caché y entrega otro resultado (`LoadSource::Download`).
///
/// `notify` se llama desde el hilo de trabajo cada vez que deja un resultado en el canal
/// (sirve para despertar al hilo de interfaz). Si no hay nada que entregar, el canal se cierra.
///
/// Si ninguna lista se pudo bajar y ya se entregaron motores desde la caché, no se entrega
/// nada más: se sigue con lo que hay (el aviso queda en el registro, solo con identificadores
/// de lista).
pub fn start_loading(
    dir: PathBuf,
    lists: Vec<ListSource>,
    max_age: Duration,
    notify: impl Fn() + Send + 'static,
) -> mpsc::Receiver<Loaded> {
    spawn(dir, lists, max_age, notify, Mode::Start)
}

/// Solo lo que hay en disco, sin salir a la red (ventanas privadas: lo único que sale de ellas
/// son las páginas, y en la de Tor, por Tor). Sin listas en disco no entrega nada.
pub fn start_loading_offline(
    dir: PathBuf,
    lists: Vec<ListSource>,
    notify: impl Fn() + Send + 'static,
) -> mpsc::Receiver<Loaded> {
    spawn(dir, lists, Duration::MAX, notify, Mode::Offline)
}

/// Revisión periódica con el navegador abierto: no vuelve a entregar lo que hay en disco
/// (los motores ya están instalados). Solo baja las listas vencidas y entrega motores nuevos
/// (`LoadSource::Download`) si alguna cambió de verdad; si no, el canal se cierra sin nada.
pub fn start_refresh(
    dir: PathBuf,
    lists: Vec<ListSource>,
    max_age: Duration,
    notify: impl Fn() + Send + 'static,
) -> mpsc::Receiver<Loaded> {
    spawn(dir, lists, max_age, notify, Mode::Refresh)
}

/// Qué hace el hilo de listas.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Arranque: lo de disco y luego lo vencido de la red.
    Start,
    /// Revisión periódica: solo lo vencido de la red.
    Refresh,
    /// Solo lo de disco.
    Offline,
}

fn spawn(
    dir: PathBuf,
    lists: Vec<ListSource>,
    max_age: Duration,
    notify: impl Fn() + Send + 'static,
    mode: Mode,
) -> mpsc::Receiver<Loaded> {
    let (tx, rx) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("tn-shield-listas".to_owned())
        .spawn(move || run(&dir, &lists, max_age, &notify, &tx, mode));
    if spawned.is_err() {
        // El cierre del hilo fallido suelta `tx`: el canal queda cerrado, sin resultados.
        log::warn!("no se pudo lanzar el hilo del escudo");
    }
    rx
}

/// Entrega un resultado. `false` si ya nadie escucha.
fn deliver(
    tx: &Sender<Loaded>,
    notify: &dyn Fn(),
    engines: Engines,
    source: LoadSource,
    failed: Vec<&'static str>,
) -> bool {
    let started = std::time::Instant::now();
    engines.warm_up();
    log::debug!("escudo calentado en {} ms", started.elapsed().as_millis());
    let sent = tx
        .send(Loaded {
            engines,
            source,
            failed,
        })
        .is_ok();
    if sent {
        notify();
    }
    sent
}

fn run(
    dir: &Path,
    lists: &[ListSource],
    max_age: Duration,
    notify: &dyn Fn(),
    tx: &Sender<Loaded>,
    mode: Mode,
) {
    let from_disk = mode != Mode::Refresh;
    let lists: Vec<ListSource> = lists.iter().filter(|l| is_safe_id(l.id)).cloned().collect();
    let mut state = State::read(dir);
    // Recursos de uBlock Origin: solo sirven a sus listas (las únicas «de confianza»).
    let wants_ubo = lists.iter().any(|l| l.trusted);
    let mut ubo_resources = if wants_ubo { ubo::load(dir) } else { None };
    let attach = |mut engines: Engines, resources: &Option<UboResources>| {
        if let Some(r) = resources {
            engines.use_ubo(r.clone());
        }
        engines
    };

    // 1. Lo que ya hay en disco, para arrancar rápido. En la revisión periódica ya está
    //    instalado: se toma nota de con qué listas se armó y no se entrega de nuevo.
    let mut delivered = !from_disk;
    let mut in_use: Vec<String> = state.engine_ids().to_vec();
    if from_disk {
        if let Some(engines) = cache::load_engines(dir, &state, &lists) {
            let engines = attach(engines, &ubo_resources);
            if !deliver(tx, notify, engines, LoadSource::Cache, Vec::new()) {
                return;
            }
            delivered = true;
        } else if let Some((engines, ids)) = cache::build_from_disk(dir, &lists) {
            in_use.clone_from(&ids);
            if let Err(e) = cache::store_engines(dir, &mut state, &engines, ids) {
                log::warn!("no se pudo guardar la caché de motores: {e}");
            }
            let engines = attach(engines, &ubo_resources);
            if !deliver(tx, notify, engines, LoadSource::Cache, Vec::new()) {
                return;
            }
            delivered = true;
        } else {
            in_use.clear();
        }
    }

    if mode == Mode::Offline {
        return;
    }

    // 2 y 3. Listas vencidas y, si alguna cambió, motores nuevos.
    let agent = OnceCell::new();
    let download = |list: &ListSource, previous: Option<&Validators>| {
        fetch::download(agent.get_or_init(fetch::agent), list.url, previous)
    };
    let updated = update(
        dir, &lists, max_age, &mut state, &in_use, delivered, &download,
    );

    // 4. Recursos de uBlock Origin que faltan (primera vez, versión nueva o caché dañada).
    let mut fresh_resources = false;
    if wants_ubo && ubo_resources.is_none() {
        let agent = agent.get_or_init(fetch::agent);
        let fetch_file = |url: &str, size: u64| fetch::download_exact(agent, url, size);
        match ubo::fetch_and_store(dir, &fetch_file) {
            Ok(r) => {
                ubo_resources = Some(r);
                fresh_resources = true;
            }
            Err(e) => log::warn!("recursos de uBlock Origin sin bajar: {e}"),
        }
    }

    if let Some((engines, failed)) = updated {
        let engines = attach(engines, &ubo_resources);
        deliver(tx, notify, engines, LoadSource::Download, failed);
    } else if fresh_resources && delivered {
        // Las listas no cambiaron: los motores en uso se rearman con los recursos nuevos.
        if let Some(engines) = cache::load_engines(dir, &state, &lists) {
            let engines = attach(engines, &ubo_resources);
            deliver(tx, notify, engines, LoadSource::Download, Vec::new());
        }
    }
}

/// Cómo se baja una lista: la red de verdad o, en las pruebas, una respuesta fija.
type Download<'a> = dyn Fn(&ListSource, Option<&Validators>) -> Result<Fetched, ListError> + 'a;

/// Baja las listas que faltan o están vencidas y arma motores nuevos solo si alguna cambió.
///
/// Por una lista cuya copia está en uso (`in_use`) se pregunta primero si cambió (R5): un
/// 304 o un texto idéntico renuevan la fecha sin reescribir ni recompilar nada.
fn update(
    dir: &Path,
    lists: &[ListSource],
    max_age: Duration,
    state: &mut State,
    in_use: &[String],
    delivered: bool,
    download: &Download<'_>,
) -> Option<(Engines, Vec<&'static str>)> {
    let now = cache::now_secs();
    let stale: Vec<&ListSource> = lists
        .iter()
        .filter(|l| !state.is_fresh(l.id, now, max_age) || !cache::list_path(dir, l.id).is_file())
        .collect();
    if stale.is_empty() {
        return None;
    }
    let mut failed = Vec::new();
    let (mut changed, mut not_modified, mut same) = (0usize, 0usize, 0usize);
    for list in stale {
        let previous = in_use
            .iter()
            .any(|id| id == list.id)
            .then(|| state.validators(list.id))
            .flatten();
        match download(list, previous) {
            Ok(Fetched::NotModified) => {
                state.mark_fetched(list.id, cache::now_secs());
                not_modified += 1;
            }
            Ok(Fetched::New { text, validators }) => match cache::store_list(dir, list.id, &text) {
                Ok(stored) => {
                    state.mark_fetched(list.id, cache::now_secs());
                    state.set_validators(list.id, validators);
                    match stored {
                        Stored::Changed => changed += 1,
                        Stored::Same => same += 1,
                    }
                }
                Err(e) => {
                    log::warn!("lista {} sin guardar: {e}", list.id);
                    failed.push(list.id);
                }
            },
            Err(e) => {
                log::warn!("lista {} rechazada: {e}", list.id);
                failed.push(list.id);
            }
        }
    }
    log::info!(
        "listas revisadas: {changed} cambiaron, {not_modified} sin cambios según el servidor, {same} iguales tras bajarlas, {} fallaron",
        failed.len()
    );
    // Sin motores entregados todavía (otra ventana bajó las mismas listas un momento antes, por
    // ejemplo), lo que está en disco al día se compila aunque no haya cambiado.
    if changed == 0 && (delivered || not_modified + same == 0) {
        if not_modified + same > 0 {
            // Solo fechas y versiones: los motores en uso siguen sirviendo.
            if let Err(e) = state.write(dir) {
                log::warn!("no se pudo guardar el estado de las listas: {e}");
            }
        } else if delivered {
            log::warn!("ninguna lista se pudo actualizar: se sigue con la caché");
        }
        return None;
    }

    // Motores nuevos con las listas al día (y las copias anteriores de las que fallaron).
    let Some((engines, ids)) = cache::build_from_disk(dir, lists) else {
        let _ = state.write(dir);
        return None;
    };
    if let Err(e) = cache::store_engines(dir, state, &engines, ids) {
        log::warn!("no se pudo guardar la caché de motores: {e}");
        // Al menos las fechas, para no volver a bajar todo.
        let _ = state.write(dir);
    }
    Some((engines, failed))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::cache::testutil::TempDir;
    use crate::lists::ListKind;
    use crate::{Decision, RequestKind, Shield};

    const TIMEOUT: Duration = Duration::from_secs(30);
    const DAY: Duration = Duration::from_secs(86_400);

    fn lists(url: &'static str) -> Vec<ListSource> {
        vec![
            ListSource {
                id: "uno",
                name: "Uno",
                url,
                kind: ListKind::Content,
                trusted: false,
            },
            ListSource {
                id: "dos",
                name: "Dos",
                url,
                kind: ListKind::Threats,
                trusted: false,
            },
        ]
    }

    fn list_text(host: &str) -> String {
        let mut t = format!("||{host}^\n");
        t.extend((0..12).map(|i| format!("||relleno{i}.example^\n")));
        t
    }

    /// Deja listas válidas y recién bajadas, como si ya se hubiera actualizado.
    fn seed(dir: &Path) {
        cache::store_list(dir, "uno", &list_text("ads.example")).unwrap();
        cache::store_list(dir, "dos", &list_text("evil.example")).unwrap();
        let mut state = State::default();
        state.mark_fetched("uno", cache::now_secs());
        state.mark_fetched("dos", cache::now_secs());
        state.write(dir).unwrap();
    }

    fn shield_from(loaded: Loaded) -> Shield {
        let mut s = Shield::empty();
        s.install(loaded.engines);
        s
    }

    #[test]
    fn rebuilds_from_saved_lists_then_uses_compiled_cache() {
        let t = TempDir::new("loader-cache");
        seed(t.path());
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);

        // Primera vez: hay listas pero no motores compilados. Sin red (listas frescas).
        let rx = start_loading(
            t.path().to_path_buf(),
            lists("https://example.invalid/x.txt"),
            DAY,
            move || {
                counter.fetch_add(1, Ordering::SeqCst);
            },
        );
        let first = rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(first.source, LoadSource::Cache);
        assert!(first.failed.is_empty());
        assert!(
            rx.recv_timeout(TIMEOUT).is_err(),
            "no debe haber más resultados"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let s = shield_from(first);
        assert!(s.is_threat("https://evil.example/"));
        assert_eq!(
            s.check_request(
                "https://ads.example/a.js",
                "https://p.example/",
                RequestKind::Script
            ),
            Decision::BlockContent
        );
        assert!(t.path().join("motor-contenido.dat").is_file());
        assert!(t.path().join("motor-amenazas.dat").is_file());

        // Segunda vez: sale de los motores compilados.
        let rx = start_loading(
            t.path().to_path_buf(),
            lists("https://example.invalid/x.txt"),
            DAY,
            || {},
        );
        let second = rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(second.source, LoadSource::Cache);
        assert!(shield_from(second).is_threat("https://evil.example/"));
    }

    #[test]
    fn damaged_cache_falls_back_to_saved_lists() {
        let t = TempDir::new("loader-damaged");
        seed(t.path());
        let rx = start_loading(
            t.path().to_path_buf(),
            lists("https://example.invalid/x.txt"),
            DAY,
            || {},
        );
        rx.recv_timeout(TIMEOUT).unwrap();
        assert!(rx.recv_timeout(TIMEOUT).is_err());

        std::fs::write(t.path().join("motor-amenazas.dat"), b"danado").unwrap();
        std::fs::write(t.path().join("estado.txt"), b"\xff\xfe").unwrap_or_default();
        let rx = start_loading(
            t.path().to_path_buf(),
            lists("http://example.invalid/x.txt"),
            DAY,
            || {},
        );
        let loaded = rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(loaded.source, LoadSource::Cache);
        assert!(shield_from(loaded).is_threat("https://evil.example/"));
    }

    #[test]
    fn offline_keeps_the_last_valid_copy() {
        let t = TempDir::new("loader-offline");
        seed(t.path());
        // Vencidas (max_age cero) y con una dirección que se rechaza antes de conectar.
        let rx = start_loading(
            t.path().to_path_buf(),
            lists("http://example.invalid/x.txt"),
            Duration::ZERO,
            || {},
        );
        let first = rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(first.source, LoadSource::Cache);
        assert!(shield_from(first).is_threat("https://evil.example/"));
        assert!(
            rx.recv_timeout(TIMEOUT).is_err(),
            "sin bajadas no hay segundo resultado"
        );
        // Las copias siguen intactas.
        assert!(cache::list_path(t.path(), "uno").is_file());
        assert!(cache::list_path(t.path(), "dos").is_file());
    }

    #[test]
    fn offline_only_reads_the_disk() {
        let t = TempDir::new("loader-sin-red");
        seed_stale(t.path());
        // Vencidas y con un servidor local de verdad: si el hilo saliera a la red, se conectaría.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "https://127.0.0.1:{}/x.txt",
            listener.local_addr().unwrap().port()
        );
        let rx = start_loading_offline(
            t.path().to_path_buf(),
            lists(Box::leak(url.into_boxed_str())),
            || {},
        );
        let first = rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(first.source, LoadSource::Cache);
        assert!(shield_from(first).is_threat("https://evil.example/"));
        assert!(rx.recv_timeout(TIMEOUT).is_err(), "solo lo de disco");
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err(), "no salió a la red");
    }

    /// Listas guardadas con fecha vieja y versión conocida: todas vencidas.
    fn seed_stale(dir: &Path) -> State {
        seed(dir);
        let mut state = State::read(dir);
        for id in ["uno", "dos"] {
            state.mark_fetched(id, 0);
            state.set_validators(
                id,
                Validators {
                    etag: Some(format!("\"{id}-1\"")),
                    last_modified: None,
                },
            );
        }
        state.write(dir).unwrap();
        state
    }

    const IN_USE: [&str; 2] = ["dos", "uno"];

    fn in_use() -> Vec<String> {
        IN_USE.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn not_modified_renews_dates_without_rebuilding() {
        let t = TempDir::new("loader-304");
        let mut state = seed_stale(t.path());
        let asked = AtomicUsize::new(0);
        let fake = |list: &ListSource, previous: Option<&Validators>| {
            asked.fetch_add(1, Ordering::SeqCst);
            assert_eq!(
                previous.and_then(|v| v.etag.clone()),
                Some(format!("\"{}-1\"", list.id))
            );
            Ok(Fetched::NotModified)
        };
        let lists = lists("https://example.invalid/x.txt");
        let out = update(t.path(), &lists, DAY, &mut state, &in_use(), true, &fake);
        assert!(out.is_none(), "sin cambios no se recompila");
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert!(!t.path().join("motor-contenido.dat").exists());
        let saved = State::read(t.path());
        assert!(saved.is_fresh("uno", cache::now_secs(), DAY));
        assert!(saved.is_fresh("dos", cache::now_secs(), DAY));
        // Ya al día: no se vuelve a preguntar.
        let out = update(t.path(), &lists, DAY, &mut state, &in_use(), true, &fake);
        assert!(out.is_none());
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn identical_text_keeps_the_engines_and_saves_the_new_version() {
        let t = TempDir::new("loader-igual");
        let mut state = seed_stale(t.path());
        let fake = |list: &ListSource, _: Option<&Validators>| {
            let host = if list.id == "uno" {
                "ads.example"
            } else {
                "evil.example"
            };
            Ok(Fetched::New {
                text: list_text(host),
                validators: Validators {
                    etag: Some("\"nueva\"".to_owned()),
                    last_modified: None,
                },
            })
        };
        let lists = lists("https://example.invalid/x.txt");
        let out = update(t.path(), &lists, DAY, &mut state, &in_use(), true, &fake);
        assert!(out.is_none());
        assert_eq!(
            State::read(t.path())
                .validators("uno")
                .and_then(|v| v.etag.as_deref()),
            Some("\"nueva\"")
        );
    }

    #[test]
    fn identical_text_still_builds_when_nothing_was_delivered() {
        let t = TempDir::new("loader-igual-sin-motores");
        let mut state = seed_stale(t.path());
        let fake = |list: &ListSource, _: Option<&Validators>| {
            let host = if list.id == "uno" {
                "ads.example"
            } else {
                "evil.example"
            };
            Ok(Fetched::New {
                text: list_text(host),
                validators: Validators::default(),
            })
        };
        let lists = lists("https://example.invalid/x.txt");
        let out = update(t.path(), &lists, DAY, &mut state, &[], false, &fake);
        assert!(
            out.is_some(),
            "sin motores en uso, las listas al día se compilan"
        );
    }

    #[test]
    fn a_changed_list_rebuilds_with_the_new_rules() {
        let t = TempDir::new("loader-cambio");
        let mut state = seed_stale(t.path());
        let fake = |list: &ListSource, _: Option<&Validators>| {
            if list.id == "uno" {
                Ok(Fetched::New {
                    text: list_text("nuevo-anuncio.example"),
                    validators: Validators::default(),
                })
            } else {
                Ok(Fetched::NotModified)
            }
        };
        let lists = lists("https://example.invalid/x.txt");
        let (engines, failed) =
            update(t.path(), &lists, DAY, &mut state, &in_use(), true, &fake).unwrap();
        assert!(failed.is_empty());
        let s = shield_from(Loaded {
            engines,
            source: LoadSource::Download,
            failed,
        });
        assert_eq!(
            s.check_request(
                "https://nuevo-anuncio.example/a.js",
                "https://p.example/",
                RequestKind::Script
            ),
            Decision::BlockContent
        );
        assert!(s.is_threat("https://evil.example/"));
        // Sin validadores en la respuesta, se borra la versión vieja.
        assert_eq!(State::read(t.path()).validators("uno"), None);
    }

    #[test]
    fn copies_not_in_use_are_downloaded_whole() {
        let t = TempDir::new("loader-sin-uso");
        let mut state = seed_stale(t.path());
        let fake = |_: &ListSource, previous: Option<&Validators>| {
            assert!(
                previous.is_none(),
                "sin copia en uso no se pregunta si cambió"
            );
            Err(ListError::Network)
        };
        let lists = lists("https://example.invalid/x.txt");
        let out = update(t.path(), &lists, DAY, &mut state, &[], true, &fake);
        assert!(out.is_none());
    }

    #[test]
    fn refresh_with_fresh_lists_delivers_nothing() {
        let t = TempDir::new("loader-revision");
        seed(t.path());
        let rx = start_refresh(
            t.path().to_path_buf(),
            lists("https://example.invalid/x.txt"),
            DAY,
            || panic!("no hay nada que avisar"),
        );
        assert!(rx.recv_timeout(TIMEOUT).is_err());
        assert!(!t.path().join("motor-contenido.dat").exists());
    }

    #[test]
    fn nothing_to_deliver_closes_the_channel() {
        let t = TempDir::new("loader-nothing");
        let rx = start_loading(
            t.path().to_path_buf(),
            lists("http://example.invalid/x.txt"),
            DAY,
            || panic!("no hay nada que avisar"),
        );
        assert!(rx.recv_timeout(TIMEOUT).is_err());
        assert!(!cache::list_path(t.path(), "uno").exists());
    }
}

//! Importación de marcadores e historial desde Brave y Chrome.
//!
//! Detectar perfiles y leer sus archivos es trabajo de disco: corre en un hilo de un disparo
//! (`importar`) que nace cuando la persona lo pide y termina al entregar su resultado. Nunca
//! corre en el hilo de interfaz. Lo leído vuelve por un canal y el hilo de interfaz lo entrega
//! a la base (`store_worker`), que lo guarda en su propio hilo. Los registros no llevan rutas,
//! direcciones ni títulos.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc::{self, Receiver, Sender},
};

use tn_import::{ImportError, SourceProfile};
use tn_pages::{ImportSourceRow, PageReply};
use tn_shell::Waker;
use tn_store::{ImportBookmark, ImportUrl, ImportVisit, Store};

use crate::store_worker::{PageTicket, now_ms};

/// Lo que se leyó de un perfil de origen, listo para guardar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportData {
    /// Navegador de origen («Brave» o «Chrome»).
    pub source: &'static str,
    pub bookmarks: Vec<ImportBookmark>,
    pub urls: Vec<ImportUrl>,
    pub visits: Vec<ImportVisit>,
    /// Elementos que la lectura descartó por no ser páginas web válidas.
    pub skipped: usize,
}

/// Qué dejó un hilo de importación.
pub enum Outcome {
    /// Respuesta lista para la página que pidió.
    Reply(PageTicket, PageReply),
    /// Lo leído, para entregar a la base.
    Save(PageTicket, ImportData),
}

/// Resta uno al contador de hilos en marcha al soltarse, también si el hilo falla.
struct RunningGuard(Arc<AtomicUsize>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Lanza los hilos de importación y recoge sus resultados. Vive en el hilo de interfaz.
pub struct Importer {
    tx: Sender<Outcome>,
    rx: Receiver<Outcome>,
    waker: Waker,
    /// Hilos en marcha. Solo se permite uno a la vez.
    running: Arc<AtomicUsize>,
    /// Perfiles de la última lista enviada a la página: el índice que elige la persona se
    /// resuelve contra esta lista, no contra una detección nueva.
    listed: Arc<Mutex<Vec<SourceProfile>>>,
}

impl Importer {
    pub fn new(waker: Waker) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            waker,
            running: Arc::new(AtomicUsize::new(0)),
            listed: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// La página pide la lista de perfiles de Brave y Chrome.
    pub fn sources(&mut self, ticket: PageTicket) {
        let listed = Arc::clone(&self.listed);
        self.spawn(ticket, move || {
            let profiles = detect();
            let rows = profiles.iter().map(source_row).collect();
            *listed
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = profiles;
            Outcome::Reply(ticket, PageReply::ImportSources { fuentes: rows })
        });
    }

    /// La página pide traer marcadores y/o historial del perfil `index` de la última lista.
    pub fn import(&mut self, ticket: PageTicket, index: usize, bookmarks: bool, history: bool) {
        let chosen = self
            .listed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(index)
            .cloned();
        self.spawn(ticket, move || {
            let Some(profile) = chosen else {
                return failed(
                    ticket,
                    "Ese perfil ya no está disponible. Vuelva a abrir esta página.",
                );
            };
            match read_selected(&profile, bookmarks, history, now_ms()) {
                Ok(data) => Outcome::Save(ticket, data),
                Err(message) => failed(ticket, &message),
            }
        });
    }

    /// Lo que terminó desde la última vez.
    pub fn poll(&mut self) -> Vec<Outcome> {
        let mut done = Vec::new();
        while let Ok(outcome) = self.rx.try_recv() {
            done.push(outcome);
        }
        done
    }

    /// Corre `work` en un hilo de un disparo y deja su resultado en el canal.
    fn spawn(&self, ticket: PageTicket, work: impl FnOnce() -> Outcome + Send + 'static) {
        if self.running.load(Ordering::Acquire) > 0 {
            let _ = self.tx.send(failed(
                ticket,
                "Ya hay una importación en curso. Espere a que termine.",
            ));
            self.waker.wake();
            return;
        }
        self.running.fetch_add(1, Ordering::AcqRel);
        let guard = RunningGuard(Arc::clone(&self.running));
        let tx = self.tx.clone();
        let waker = self.waker;
        let spawned = std::thread::Builder::new()
            .name("importar".into())
            .spawn(move || {
                let outcome = work();
                // El hilo ya no cuenta como en marcha cuando su resultado está en el canal.
                drop(guard);
                // Si la aplicación ya se fue, nadie lo recoge: no importa.
                let _ = tx.send(outcome);
                waker.wake();
            });
        if let Err(err) = spawned {
            // El cierre que no corrió ya soltó el `guard`: el contador volvió a su valor.
            log::warn!("no se pudo crear el hilo de importación: {err}");
            let _ = self.tx.send(failed(
                ticket,
                "No se pudo empezar la importación. Intente de nuevo.",
            ));
            self.waker.wake();
        }
    }
}

fn failed(ticket: PageTicket, message: &str) -> Outcome {
    Outcome::Reply(
        ticket,
        PageReply::Failed {
            mensaje: message.to_owned(),
        },
    )
}

/// Perfiles de Brave y Chrome en este equipo.
fn detect() -> Vec<SourceProfile> {
    tn_import::local_app_data()
        .map(|local| tn_import::detect(&local))
        .unwrap_or_default()
}

/// Fila para la página: nunca lleva la ruta de la carpeta.
fn source_row(profile: &SourceProfile) -> ImportSourceRow {
    ImportSourceRow {
        navegador: profile.browser.label().to_owned(),
        perfil: profile.name.clone(),
        marcadores: profile.has_bookmarks(),
        historial: profile.has_history(),
    }
}

/// Texto para la persona cuando no se pudo leer una parte. Sin rutas ni datos.
fn read_error_message(label: &str, what: &str, err: &ImportError) -> String {
    match err {
        ImportError::Io(_) | ImportError::Database(_) => {
            format!("No se pudo leer {what} de {label}. Cierre {label} y vuelva a intentarlo.")
        }
        ImportError::TooLarge(_) | ImportError::Format(_) => format!(
            "No se pudo leer {what} de {label}: el archivo no es válido o es demasiado grande."
        ),
    }
}

/// Ícono de sitio de cada marcador de `items`, en el mismo orden (`None` en carpetas y en los
/// que no tienen). Sin base de íconos, o si no se puede leer, se importa igual sin ellos.
fn favicons_of(
    profile: &SourceProfile,
    items: &[tn_import::ImportedBookmark],
) -> Vec<Option<Vec<u8>>> {
    let none = || vec![None; items.len()];
    if !profile.has_favicons() {
        return none();
    }
    let links: Vec<&str> = items
        .iter()
        .filter_map(|item| item.url.as_deref())
        .collect();
    let icons = match tn_import::read_favicons(profile, &links) {
        Ok(icons) => icons,
        Err(err) => {
            log::warn!("importar: no se pudieron leer los íconos de sitio: {err}");
            return none();
        }
    };
    let mut icons = icons.into_iter();
    items
        .iter()
        .map(|item| item.url.as_ref().and_then(|_| icons.next().flatten()))
        .collect()
}

/// Lee de `profile` lo que se pidió. Si falla una parte pedida, falla todo con un texto para la
/// persona: así sabe qué desmarcar para reintentar.
fn read_selected(
    profile: &SourceProfile,
    bookmarks: bool,
    history: bool,
    now: i64,
) -> Result<ImportData, String> {
    let label = profile.browser.label();
    let mut data = ImportData {
        source: label,
        bookmarks: Vec::new(),
        urls: Vec::new(),
        visits: Vec::new(),
        skipped: 0,
    };
    if bookmarks {
        let read = tn_import::read_bookmarks(profile).map_err(|err| {
            log::warn!("importar: no se pudieron leer los marcadores: {err}");
            read_error_message(label, "los marcadores", &err)
        })?;
        data.skipped += read.skipped;
        let icons = favicons_of(profile, &read.items);
        data.bookmarks = read
            .items
            .into_iter()
            .zip(icons)
            .map(|(item, favicon)| ImportBookmark {
                parent: item.parent,
                folder: item.folder,
                title: item.title,
                url: item.url,
                favicon,
            })
            .collect();
    }
    if history {
        let read = tn_import::read_history(profile, now).map_err(|err| {
            log::warn!("importar: no se pudo leer el historial: {err}");
            read_error_message(label, "el historial", &err)
        })?;
        data.skipped += read.skipped;
        data.urls = read
            .urls
            .into_iter()
            .map(|item| ImportUrl {
                url: item.url,
                title: item.title,
                visit_count: item.visit_count,
                last_visit: item.last_visit_ms,
            })
            .collect();
        data.visits = read
            .visits
            .into_iter()
            .map(|visit| ImportVisit {
                url: visit.url,
                at: visit.at_ms,
            })
            .collect();
    }
    Ok(data)
}

/// Guarda lo leído en la base de la persona y arma la respuesta con lo que quedó. Corre en el
/// hilo de la base.
pub fn store_import(store: &mut Store, data: ImportData, now: i64) -> tn_store::Result<PageReply> {
    if !data.bookmarks.is_empty() {
        // Lo que trajo una versión anterior queda en la barra antes de unirlo con lo nuevo.
        store.unwrap_legacy_import(&format!("Importado de {}", data.source))?;
    }
    let marks = store.import_bookmarks(&data.bookmarks, now)?;
    let history = store.import_history(&data.urls, &data.visits)?;
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    log::info!(
        "importación guardada: {} marcadores, {} direcciones, {} visitas",
        marks.links,
        history.urls_added + history.urls_merged,
        history.visits
    );
    Ok(PageReply::Imported {
        marcadores: count(marks.links),
        historial: count(history.urls_added + history.urls_merged),
        visitas: count(history.visits),
        omitidos: count(data.skipped + marks.skipped + marks.duplicates + history.skipped),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tn_import::Browser;
    use tn_pages::InternalPage;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("tn-app-importar-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const BOOKMARKS: &str = r#"{"roots":{
        "bookmark_bar":{"type":"folder","name":"x","children":[
            {"type":"url","name":"Uno","url":"https://uno.test/"},
            {"type":"url","name":"Malo","url":"javascript:alert(1)"}]},
        "other":{"type":"folder","name":"y","children":[]}}}"#;

    fn profile(dir: &TempDir) -> SourceProfile {
        SourceProfile {
            browser: Browser::Brave,
            dir: dir.0.clone(),
            name: "Default".into(),
        }
    }

    #[test]
    fn reads_the_selected_parts_and_converts_them() {
        let dir = TempDir::new("leer");
        std::fs::write(dir.0.join("Bookmarks"), BOOKMARKS).unwrap();
        let data = read_selected(&profile(&dir), true, false, 0).unwrap();
        assert_eq!(data.source, "Brave");
        // Lo de la barra de Brave queda en el primer nivel, sin carpeta.
        assert_eq!(data.bookmarks.len(), 1);
        assert!(!data.bookmarks[0].folder);
        assert_eq!(data.bookmarks[0].url.as_deref(), Some("https://uno.test/"));
        assert_eq!(data.bookmarks[0].parent, None);
        assert_eq!(data.skipped, 1);
        assert!(data.urls.is_empty() && data.visits.is_empty());
    }

    #[test]
    fn a_failed_part_fails_the_whole_import_with_a_plain_message() {
        let dir = TempDir::new("falla");
        std::fs::write(dir.0.join("Bookmarks"), BOOKMARKS).unwrap();
        // Sin archivo de historial.
        let message = read_selected(&profile(&dir), true, true, 0).unwrap_err();
        assert_eq!(
            message,
            "No se pudo leer el historial de Brave. Cierre Brave y vuelva a intentarlo."
        );
        std::fs::write(dir.0.join("Bookmarks"), "no es json").unwrap();
        let message = read_selected(&profile(&dir), true, false, 0).unwrap_err();
        assert!(message.contains("no es válido"));
        assert!(!message.contains(&*dir.0.to_string_lossy()));
    }

    #[test]
    fn stores_what_was_read_and_counts_what_stayed() {
        let dir = TempDir::new("guardar");
        std::fs::write(dir.0.join("Bookmarks"), BOOKMARKS).unwrap();
        let data = read_selected(&profile(&dir), true, false, 0).unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let reply = store_import(&mut store, data.clone(), 1000).unwrap();
        assert_eq!(
            reply,
            PageReply::Imported {
                marcadores: 1,
                historial: 0,
                visitas: 0,
                omitidos: 1,
            }
        );
        let root = store.bookmark_children(None).unwrap();
        assert_eq!(root.len(), 1);
        assert_eq!(root[0].url.as_deref(), Some("https://uno.test/"));
        // Importar de nuevo no duplica: el enlace repetido cuenta como omitido.
        let again = store_import(&mut store, data, 2000).unwrap();
        assert_eq!(
            again,
            PageReply::Imported {
                marcadores: 0,
                historial: 0,
                visitas: 0,
                omitidos: 2,
            }
        );
        assert_eq!(
            store.bookmarks_for_url("https://uno.test/").unwrap().len(),
            1
        );
    }

    #[test]
    fn imports_history_into_the_store() {
        let mut store = Store::open_in_memory().unwrap();
        let data = ImportData {
            source: "Chrome",
            bookmarks: Vec::new(),
            urls: vec![ImportUrl {
                url: "https://a.test/".into(),
                title: "A".into(),
                visit_count: 3,
                last_visit: 500,
            }],
            visits: vec![ImportVisit { url: 0, at: 500 }],
            skipped: 2,
        };
        let reply = store_import(&mut store, data, 1000).unwrap();
        assert_eq!(
            reply,
            PageReply::Imported {
                marcadores: 0,
                historial: 1,
                visitas: 1,
                omitidos: 2,
            }
        );
        assert!(store.bookmark_children(None).unwrap().is_empty());
        assert_eq!(
            store
                .history_entry("https://a.test/")
                .unwrap()
                .unwrap()
                .visit_count,
            3
        );
    }

    #[test]
    fn source_rows_never_carry_the_folder_path() {
        let dir = TempDir::new("fila");
        std::fs::write(dir.0.join("History"), b"x").unwrap();
        let row = source_row(&profile(&dir));
        assert_eq!(row.navegador, "Brave");
        assert_eq!(row.perfil, "Default");
        assert!(!row.marcadores && row.historial);
        let json = PageReply::ImportSources { fuentes: vec![row] }.to_json();
        assert!(!json.contains("tn-app-importar"));
    }

    #[test]
    fn the_running_guard_releases_the_slot_even_when_dropped_early() {
        let counter = Arc::new(AtomicUsize::new(1));
        let guard = RunningGuard(Arc::clone(&counter));
        assert_eq!(counter.load(Ordering::Acquire), 1);
        drop(guard);
        assert_eq!(counter.load(Ordering::Acquire), 0);
    }

    #[test]
    fn ticket_type_is_copy_so_closures_can_carry_it() {
        fn needs_copy<T: Copy + Send>(_: T) {}
        needs_copy(PageTicket {
            tab: 1,
            page: InternalPage::Import,
        });
    }
}

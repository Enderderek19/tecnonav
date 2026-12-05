//! Base de la persona (`tn-store`) fuera del hilo de interfaz.
//!
//! Nada de hilos permanentes: cada lote de trabajo (anotar visitas, cambiar títulos, buscar
//! sugerencias, atender las páginas de historial, marcadores y descargas) corre en un hilo de un
//! disparo que se lleva la conexión, la devuelve por un
//! canal al terminar y despierta la ventana. Mientras un lote corre, lo nuevo se acumula; de
//! las búsquedas solo vale la última. La base se abre en el primer lote, no al arrancar.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use tn_pages::{
    BookmarkRow, ClearRange, DownloadOutcome, DownloadRow, FolderCrumb, FolderOption,
    FoundBookmark, HISTORY_PAGE_SIZE, HOME_SITES, HistoryRow, HomeSite, InternalPage,
    MAX_BOOKMARK_RESULTS, PageMessage, PageReply,
};
use tn_shell::{BookmarkBarItem, Suggestion, SuggestionKind};
use tn_store::{BookmarkKind, DownloadRecord, DownloadState, NewDownload, Store, Transition};

use crate::importer::{self, ImportData};
use crate::{favicon_cache, shield};

/// Nombre del archivo de la base dentro de la carpeta de la persona.
const FILE_NAME: &str = "tecnonav.db";
/// Filas de la lista de sugerencias: la misma cifra que muestra la interfaz.
const MAX_SUGGESTIONS: usize = 6;
/// De esas filas, cuántas pueden ser marcadores (van primero).
const MAX_BOOKMARK_SUGGESTIONS: usize = 3;
/// Descargas por página en `tecnonav://descargas`.
const DOWNLOADS_PAGE_SIZE: usize = 100;
/// Pedidos de páginas internas en espera como máximo.
const MAX_PENDING_JOBS: usize = 64;
/// Servidores por pedido de íconos guardados (una ventana con muchas pestañas restauradas).
const MAX_FAVICON_REQUEST: usize = 256;
/// Al cerrar, cuánto se espera al lote en curso antes de seguir sin él.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// Ruta especial de la base de la ventana privada: vive en memoria y se pierde al cerrar.
pub const IN_MEMORY: &str = ":memoria:";

/// Ruta de la base del perfil principal de la persona (el nombre de siempre).
pub fn path_in(persona_dir: &Path) -> PathBuf {
    persona_dir.join(FILE_NAME)
}

/// Ruta de la base de un perfil: cada uno tiene su historial, sus marcadores y sus íconos. El
/// principal conserva `tecnonav.db`; los demás, `tecnonav-N.db`.
pub fn path_for(persona_dir: &Path, context: u32, main_context: u32) -> PathBuf {
    if context == main_context {
        path_in(persona_dir)
    } else {
        persona_dir.join(format!("tecnonav-{context}.db"))
    }
}

/// Milisegundos desde 1970 (UTC), la unidad de fechas de la base.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// La dirección se guarda en el historial: solo páginas web (`http` y `https`).
pub fn is_recordable(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

enum Write {
    Visit {
        url: String,
        /// Contexto de la pestaña; el historial lo guarda en `history_visits.context_id`.
        context: u32,
        typed: bool,
        at: i64,
    },
    Title {
        url: String,
        title: String,
    },
    /// Ícono de una página visitada: queda como el ícono de su servidor y llena los marcadores
    /// de esa dirección que no lo tienen.
    Favicon {
        url: String,
        bytes: Vec<u8>,
    },
    /// Quita la visita más reciente de `url` hecha desde `context` (deshacer una apertura).
    UndoVisit {
        url: String,
        context: u32,
    },
    /// Descarga que llegó a su estado final.
    Download(NewDownload),
}

/// Aviso del almacén que no es una respuesta para una página.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreEvent {
    /// Ruta de una descarga guardada, pedida por la página de descargas para abrirla
    /// (`show` falso) o mostrarla en su carpeta (`show` verdadero). `None`: la descarga ya no
    /// está en la lista o su archivo ya no existe.
    DownloadPath {
        ticket: PageTicket,
        id: i64,
        path: Option<PathBuf>,
        show: bool,
    },
    /// Dirección de un marcador que se abre en otra pestaña sin salir de la página que lo pidió.
    /// `None`: ya no existe o es una carpeta.
    Bookmark {
        ticket: PageTicket,
        url: Option<String>,
    },
    /// Si hay descargas guardadas (al arrancar y después de cada cambio de la lista).
    HasDownloads(bool),
}

/// Perfil de la ventana, para la nueva pestaña.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileLabel {
    /// Nombre del perfil de la ventana.
    pub name: String,
    /// Nombre del perfil principal.
    pub main: String,
    /// La ventana es del perfil principal.
    pub is_main: bool,
    /// La ventana es privada: la nueva pestaña lo dice.
    pub private: bool,
    /// La ventana privada va por Tor: la nueva pestaña lo dice.
    pub tor: bool,
}

/// Trabajo pedido por una página interna (o por un atajo) sobre la base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageJob {
    /// Mensaje ya validado de la página de historial o de marcadores.
    Page(PageMessage),
    /// Nueva pestaña: las cifras ya vienen del hilo de interfaz; la base agrega los sitios
    /// más visitados.
    Home {
        blocked: u64,
        idle: u32,
        profile: ProfileLabel,
    },
    /// Importación: lo que el hilo "importar" ya leyó de Brave o Chrome, listo para guardar.
    Import(ImportData),
    /// Cambio hecho desde la barra de marcadores. Sin respuesta: la barra se relee.
    Bar(BarEdit),
}

/// Cambio de marcadores pedido desde la barra (arrastrar, menú de clic derecho). Los datos ya
/// vienen revisados por el controlador (direcciones con las reglas de la barra de direcciones).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BarEdit {
    Move {
        id: i64,
        parent: Option<i64>,
        index: usize,
    },
    Edit {
        id: i64,
        title: String,
        /// `None` en una carpeta.
        url: Option<String>,
    },
    CreateFolder {
        parent: Option<i64>,
        index: usize,
        title: String,
    },
    AddLink {
        parent: Option<i64>,
        index: usize,
        title: String,
        url: String,
        favicon: Option<Vec<u8>>,
    },
    Remove {
        id: i64,
    },
    Sort {
        parent: Option<i64>,
    },
    /// Carpeta nueva `title` al final de `parent` con un enlace por pestaña: título y
    /// dirección.
    SaveTabs {
        parent: Option<i64>,
        title: String,
        links: Vec<(String, String)>,
    },
}

/// Aplica un cambio de la barra.
fn run_bar_edit(store: &mut Store, edit: BarEdit, now: i64) -> tn_store::Result<()> {
    match edit {
        BarEdit::Move { id, parent, index } => store.move_bookmark(id, parent, index),
        BarEdit::Edit { id, title, url } => store.update_bookmark(id, &title, url.as_deref()),
        BarEdit::CreateFolder {
            parent,
            index,
            title,
        } => {
            let id = store.add_bookmark_folder(parent, &title, now)?;
            store.move_bookmark(id, parent, index)
        }
        BarEdit::AddLink {
            parent,
            index,
            title,
            url,
            favicon,
        } => {
            let favicon = favicon.filter(|f| f.len() <= tn_store::MAX_FAVICON_BYTES);
            let id = store.add_bookmark_link(parent, &title, &url, favicon.as_deref(), now)?;
            store.move_bookmark(id, parent, index)
        }
        BarEdit::Remove { id } => store.remove_bookmark(id),
        BarEdit::Sort { parent } => store.sort_bookmarks(parent),
        BarEdit::SaveTabs {
            parent,
            title,
            links,
        } => {
            let folder = store.add_bookmark_folder(parent, &title, now)?;
            for (name, url) in &links {
                store.add_bookmark_link(Some(folder), name, url, None, now)?;
            }
            Ok(())
        }
    }
}

/// Quién pidió un trabajo de página: la pestaña y la página interna que mostraba.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageTicket {
    pub tab: u64,
    pub page: InternalPage,
}

/// Lo que devuelve [`StoreWorker::poll`].
#[derive(Default)]
pub struct Polled {
    /// Las últimas sugerencias que llegaron, si hay.
    pub suggestions: Option<SuggestResult>,
    /// Respuestas para las páginas internas, con quién las pidió.
    pub replies: Vec<(PageTicket, PageReply)>,
    /// Marcadores de la barra, si se pidieron y ya se leyeron.
    pub bar: Option<Vec<BookmarkBarItem>>,
    /// Íconos guardados que se pidieron con [`StoreWorker::load_favicons`], por servidor.
    pub favicons: Vec<(String, Arc<[u8]>)>,
    /// Avisos que no son respuestas de página (rutas de descargas, si hay descargas).
    pub events: Vec<StoreEvent>,
}

/// Sugerencias listas para la lista de la barra.
pub struct SuggestResult {
    /// Lo escrito que las pidió.
    pub query: String,
    pub items: Vec<Suggestion>,
}

/// Lo que [`StoreWorker::finish`] recoge de un lote: sugerencias, respuestas de páginas y, si
/// se pidieron, los marcadores de la barra.
type Finished = (
    Option<SuggestResult>,
    Vec<(PageTicket, PageReply)>,
    Option<Vec<BookmarkBarItem>>,
    Vec<(String, Arc<[u8]>)>,
    Vec<StoreEvent>,
);

struct Done {
    store: Option<Store>,
    /// No se pudo abrir la base: no se reintenta en esta sesión.
    unavailable: bool,
    suggestions: Option<SuggestResult>,
    replies: Vec<(PageTicket, PageReply)>,
    bar: Option<Vec<BookmarkBarItem>>,
    favicons: Vec<(String, Arc<[u8]>)>,
    events: Vec<StoreEvent>,
}

pub struct StoreWorker {
    path: PathBuf,
    /// Conexión libre; `None` antes del primer lote, mientras corre uno o si no abrió.
    store: Option<Store>,
    running: Option<JoinHandle<()>>,
    unavailable: bool,
    writes: Vec<Write>,
    suggest: Option<String>,
    jobs: Vec<(PageTicket, PageJob)>,
    /// Se pidió releer los marcadores de la barra.
    want_bar: bool,
    /// Servidores cuyo ícono guardado se pidió y aún no se leyó.
    want_favicons: Vec<String>,
    /// Se pidió saber si hay descargas guardadas.
    want_has_downloads: bool,
    /// Bloqueos del escudo aún sin sumar al total de la persona. Viajan con el próximo lote
    /// que la base corra por otro motivo (o al cerrar): no abren un lote por sí solos.
    blocked_pending: u64,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl StoreWorker {
    pub fn new(path: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            path,
            store: None,
            running: None,
            unavailable: false,
            writes: Vec::new(),
            suggest: None,
            jobs: Vec::new(),
            want_bar: false,
            want_favicons: Vec::new(),
            want_has_downloads: false,
            blocked_pending: 0,
            tx,
            rx,
            wake: Arc::new(wake),
        }
    }

    /// Anota una visita a `url` (ya filtrada con [`is_recordable`]) desde el contexto `context`.
    pub fn record_visit(&mut self, url: String, context: u32, typed: bool) {
        self.writes.push(Write::Visit {
            url,
            context,
            typed,
            at: now_ms(),
        });
        self.pump();
    }

    /// Cambia el título guardado de `url`.
    pub fn set_title(&mut self, url: String, title: String) {
        self.writes.push(Write::Title { url, title });
        self.pump();
    }

    /// Ícono que mostró la página `url` (ya filtrada con [`is_recordable`]): se guarda en los
    /// marcadores de esa dirección que no tienen. Si alguno cambió, la barra se vuelve a leer.
    pub fn fill_bookmark_favicon(&mut self, url: String, bytes: Vec<u8>) {
        if bytes.is_empty() || bytes.len() > tn_store::MAX_FAVICON_BYTES {
            return;
        }
        self.writes.push(Write::Favicon { url, bytes });
        self.pump();
    }

    /// Quita la visita más reciente de `url` hecha desde el contexto `context` (ya filtrada
    /// con [`is_recordable`]): la de una pestaña que se abrió por error y se deshizo.
    pub fn undo_visit(&mut self, url: String, context: u32) {
        self.writes.push(Write::UndoVisit { url, context });
        self.pump();
    }

    /// Guarda una descarga que llegó a su estado final. Nada de esto va al registro de texto.
    pub fn add_download(&mut self, download: NewDownload) {
        self.writes.push(Write::Download(download));
        self.pump();
    }

    /// Pide saber si hay descargas guardadas; la respuesta llega como
    /// [`StoreEvent::HasDownloads`] en [`Polled::events`].
    pub fn request_has_downloads(&mut self) {
        self.want_has_downloads = true;
        self.pump();
    }

    /// Suma `count` bloqueos del escudo al total de la persona en el próximo lote.
    pub fn add_blocked(&mut self, count: u64) {
        self.blocked_pending = self.blocked_pending.saturating_add(count);
    }

    /// Pide sugerencias para `query`; reemplaza cualquier búsqueda que aún no empezó.
    pub fn suggest(&mut self, query: String) {
        self.suggest = Some(query);
        self.pump();
    }

    /// Pide releer los marcadores de la raíz para la barra de marcadores.
    pub fn request_bookmarks_bar(&mut self) {
        self.want_bar = true;
        self.pump();
    }

    /// Pide los íconos guardados de `hosts` (servidores en minúsculas). Llegan en
    /// [`Polled::favicons`]; los que no tienen ícono guardado no vuelven.
    pub fn load_favicons(&mut self, hosts: Vec<String>) {
        for host in hosts {
            if self.want_favicons.len() >= MAX_FAVICON_REQUEST {
                break;
            }
            if !self.want_favicons.contains(&host) {
                self.want_favicons.push(host);
            }
        }
        self.pump();
    }

    /// Encola un trabajo pedido por `ticket`.
    pub fn page_job(&mut self, ticket: PageTicket, job: PageJob) {
        // Una página que pide muchas veces seguidas no llena la memoria: con 64 en espera,
        // lo nuevo se descarta (la página vuelve a pedir al recargar).
        if self.jobs.len() >= MAX_PENDING_JOBS {
            log::warn!("demasiados pedidos de páginas internas en espera: descartado");
            return;
        }
        self.jobs.push((ticket, job));
        self.pump();
    }

    /// Recoge lo que terminó y arranca lo pendiente.
    pub fn poll(&mut self) -> Polled {
        let mut polled = Polled::default();
        while let Ok(done) = self.rx.try_recv() {
            let (suggestions, replies, bar, favicons, events) = self.finish(done);
            polled.suggestions = suggestions.or(polled.suggestions);
            polled.replies.extend(replies);
            polled.bar = bar.or(polled.bar.take());
            polled.favicons.extend(favicons);
            polled.events.extend(events);
            if let Some(handle) = self.running.take() {
                let _ = handle.join();
            }
        }
        self.pump();
        polled
    }

    /// Al cerrar: espera un poco al lote en curso y escribe aquí lo que quede. No busca.
    pub fn shutdown(&mut self) {
        self.suggest = None;
        self.want_favicons.clear();
        self.want_has_downloads = false;
        // Los pedidos de las páginas no se atienden al cerrar: nadie leería la respuesta. Los
        // borrados pendientes se pierden, igual que si la persona cerrara antes de pedirlos.
        self.jobs.clear();
        if self.running.is_some() {
            match self.rx.recv_timeout(SHUTDOWN_WAIT) {
                Ok(done) => {
                    let _ = self.finish(done);
                    if let Some(handle) = self.running.take() {
                        let _ = handle.join();
                    }
                }
                Err(_) => {
                    log::warn!("cierre: la base seguía ocupada; lo pendiente no se guarda");
                    return;
                }
            }
        }
        if (self.writes.is_empty() && self.blocked_pending == 0) || self.unavailable {
            return;
        }
        let started = Instant::now();
        let writes = std::mem::take(&mut self.writes);
        let blocked = std::mem::take(&mut self.blocked_pending);
        if let Some(mut store) = self.store.take().or_else(|| open(&self.path)) {
            add_blocked_total(&store, blocked);
            run_writes(&mut store, writes);
        }
        log::info!(
            "cierre: historial pendiente guardado en {} ms",
            started.elapsed().as_millis()
        );
    }

    /// Recupera la conexión del lote que terminó y devuelve sus sugerencias y respuestas.
    fn finish(&mut self, done: Done) -> Finished {
        self.store = done.store;
        let mut replies = done.replies;
        if done.unavailable {
            self.unavailable = true;
            self.writes.clear();
            self.blocked_pending = 0;
            self.suggest = None;
            self.want_favicons.clear();
            self.want_has_downloads = false;
            // Sin base, la página recibe un error en vez de quedarse esperando.
            for (tab, job) in self.jobs.drain(..) {
                if let Some(reply) = unavailable_for(&job) {
                    replies.push((tab, reply));
                }
            }
        }
        (
            done.suggestions,
            replies,
            done.bar,
            done.favicons,
            done.events,
        )
    }

    fn pump(&mut self) {
        if self.unavailable {
            // La base no abrió en esta sesión: cada pedido de página recibe el error ya.
            self.want_bar = false;
            self.want_favicons.clear();
            self.want_has_downloads = false;
            let replies: Vec<(PageTicket, PageReply)> = self
                .jobs
                .drain(..)
                .filter_map(|(tab, job)| unavailable_for(&job).map(|reply| (tab, reply)))
                .collect();
            if !replies.is_empty() {
                let _ = self.tx.send(Done {
                    store: None,
                    unavailable: true,
                    suggestions: None,
                    replies,
                    bar: None,
                    favicons: Vec::new(),
                    events: Vec::new(),
                });
                (self.wake)();
            }
            return;
        }
        if self.running.is_some()
            || (self.writes.is_empty()
                && self.suggest.is_none()
                && self.jobs.is_empty()
                && !self.want_bar
                && !self.want_has_downloads
                && self.want_favicons.is_empty())
        {
            return;
        }
        let store = self.store.take();
        let path = self.path.clone();
        let writes = std::mem::take(&mut self.writes);
        let query = self.suggest.take();
        let jobs = std::mem::take(&mut self.jobs);
        let want_bar = std::mem::take(&mut self.want_bar);
        let want_favicons = std::mem::take(&mut self.want_favicons);
        let want_has_downloads = std::mem::take(&mut self.want_has_downloads);
        let blocked = std::mem::take(&mut self.blocked_pending);
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        let spawned = std::thread::Builder::new()
            .name("almacen".into())
            .spawn(move || {
                let mut done = Done {
                    store: None,
                    unavailable: false,
                    suggestions: None,
                    replies: Vec::new(),
                    bar: None,
                    favicons: Vec::new(),
                    events: Vec::new(),
                };
                match store.or_else(|| open(&path)) {
                    Some(mut store) => {
                        // Primero la búsqueda: es lo que la persona está esperando.
                        done.suggestions = query.map(|query| SuggestResult {
                            items: suggestions(&store, &query),
                            query,
                        });
                        add_blocked_total(&store, blocked);
                        let added_download = writes.iter().any(|w| matches!(w, Write::Download(_)));
                        let mut bar_changed = run_writes(&mut store, writes);
                        // Lo que cambia marcadores relee la barra en el mismo viaje.
                        bar_changed |= jobs
                            .iter()
                            .any(|(_, job)| matches!(job, PageJob::Bar(_) | PageJob::Import(_)));
                        // Lo que cambia la lista de descargas vuelve a preguntar si hay alguna.
                        let downloads_changed =
                            added_download || jobs.iter().any(|(_, job)| changes_downloads(job));
                        // Después de anotar: la página de historial ve también lo último.
                        let now = now_ms();
                        for (tab, job) in jobs {
                            if let Some(reply) =
                                run_job(&mut store, tab, job, now, &mut done.events)
                            {
                                done.replies.push((tab, reply));
                            }
                        }
                        if want_has_downloads || downloads_changed {
                            match store.has_downloads() {
                                Ok(has) => done.events.push(StoreEvent::HasDownloads(has)),
                                Err(err) => {
                                    log::warn!("no se pudo leer si hay descargas: {err}");
                                }
                            }
                        }
                        if want_bar || bar_changed {
                            done.bar = Some(read_bar(&store, None, 0));
                        }
                        if !want_favicons.is_empty() {
                            done.favicons = saved_favicons(&store, &want_favicons);
                        }
                        done.store = Some(store);
                    }
                    None => {
                        done.unavailable = true;
                        done.replies = jobs
                            .into_iter()
                            .filter_map(|(tab, job)| {
                                unavailable_for(&job).map(|reply| (tab, reply))
                            })
                            .collect();
                    }
                }
                // Si la aplicación ya se fue, nadie recoge el resultado: no importa.
                let _ = tx.send(done);
                wake();
            });
        match spawned {
            Ok(handle) => self.running = Some(handle),
            // La conexión y el lote se perdieron con el hilo: el próximo lote reabre la base.
            Err(err) => log::warn!("no se pudo crear el hilo de la base: {err}"),
        }
    }
}

/// Suma los bloqueos de la sesión al total de la persona. Si falla, se pierden (es una cifra
/// estimada; no vale reintentar ni guardar aparte).
fn add_blocked_total(store: &Store, blocked: u64) {
    if blocked == 0 {
        return;
    }
    if let Err(err) = store.add_to_counter(shield::BLOCKED_TOTAL_KEY, blocked) {
        log::warn!("no se pudo sumar al total del escudo: {err}");
    }
}

fn open(path: &Path) -> Option<Store> {
    let started = Instant::now();
    let opened = if path == Path::new(IN_MEMORY) {
        Store::open_in_memory()
    } else {
        Store::open(path)
    };
    match opened {
        Ok(store) => {
            log::info!(
                "base de la persona abierta en {} ms",
                started.elapsed().as_millis()
            );
            Some(store)
        }
        Err(err) => {
            log::error!("no se pudo abrir la base de la persona: {err}");
            None
        }
    }
}

/// Anota `writes`. Devuelve si cambió algún marcador (la barra hay que releerla).
fn run_writes(store: &mut Store, writes: Vec<Write>) -> bool {
    let mut bar_changed = false;
    for write in writes {
        let result = match write {
            Write::Visit {
                url,
                context,
                typed,
                at,
            } => {
                let transition = if typed {
                    Transition::Typed
                } else {
                    Transition::Link
                };
                store
                    .record_visit(&url, None, i64::from(context), transition, at)
                    .map(drop)
            }
            Write::Title { url, title } => store.set_history_title(&url, &title),
            Write::UndoVisit { url, context } => {
                store.undo_visit(&url, i64::from(context)).map(drop)
            }
            Write::Download(download) => store.add_download(&download).map(drop),
            Write::Favicon { url, bytes } => {
                if let Some(host) = favicon_cache::host_of(&url)
                    && let Err(err) = store.save_favicon(&host, &bytes, now_ms())
                {
                    log::warn!("no se pudo guardar el ícono del sitio: {err}");
                }
                store.fill_bookmark_favicon(&url, &bytes).map(|changed| {
                    bar_changed |= changed > 0;
                })
            }
        };
        // El error del almacén no lleva direcciones ni títulos.
        if let Err(err) = result {
            log::warn!("no se pudo anotar en el historial: {err}");
        }
    }
    bar_changed
}

/// Cifras de la nueva pestaña. El histórico nunca es menor que la sesión (base vacía, o
/// bloqueos que aún no se anotaron).
fn home_reply(
    session: u64,
    total: u64,
    idle: u32,
    profile: ProfileLabel,
    sites: Vec<HomeSite>,
) -> PageReply {
    let historic = total.max(session);
    let (bytes, secs) = shield::savings(historic);
    PageReply::Home {
        bloqueos: session,
        historico: historic,
        bytes_ahorrados: bytes,
        segundos_ahorrados: secs,
        en_reposo: idle,
        perfil: profile.name,
        principal: profile.main,
        es_principal: profile.is_main,
        privada: profile.private,
        tor: profile.tor,
        sitios: sites,
    }
}

fn unavailable_reply() -> PageReply {
    PageReply::Failed {
        mensaje: "No se pudieron abrir sus datos. Cierre TECNO NAV y ábralo de nuevo.".into(),
    }
}

/// Respuesta para un pedido cuando la base no abrió, o `None` si el pedido no lleva respuesta.
/// La nueva pestaña conserva sus cifras y se queda sin sitios frecuentes.
fn unavailable_for(job: &PageJob) -> Option<PageReply> {
    match job {
        PageJob::Page(_) => Some(unavailable_reply()),
        PageJob::Home {
            blocked,
            idle,
            profile,
        } => Some(home_reply(
            *blocked,
            *blocked,
            *idle,
            profile.clone(),
            Vec::new(),
        )),
        PageJob::Import(_) => Some(unavailable_reply()),
        PageJob::Bar(_) => None,
    }
}

/// Niveles de carpetas anidadas que lee la barra de marcadores.
const MAX_BAR_DEPTH: u32 = 4;
/// Niveles de carpetas que se ofrecen en "Mover a" del administrador.
const MAX_FOLDER_DEPTH: u32 = 16;

/// Lee los marcadores para la barra: los hijos de `parent` (o de la raíz) en su orden guardado,
/// con el contenido de cada carpeta hasta [`MAX_BAR_DEPTH`] niveles. Un error de lectura deja
/// esa rama vacía en vez de tumbar toda la barra.
fn read_bar(store: &Store, parent: Option<i64>, depth: u32) -> Vec<BookmarkBarItem> {
    let Ok(children) = store.bookmark_children(parent) else {
        return Vec::new();
    };
    children
        .into_iter()
        .map(|b| {
            let is_folder = b.kind == BookmarkKind::Folder;
            let grandchildren = if is_folder && depth < MAX_BAR_DEPTH {
                read_bar(store, Some(b.id), depth + 1)
            } else {
                Vec::new()
            };
            BookmarkBarItem {
                id: b.id,
                title: b.title,
                url: b.url,
                favicon: b.favicon,
                children: grandchildren,
            }
        })
        .collect()
}

/// Sitios más visitados para la nueva pestaña.
fn home_sites(store: &Store) -> tn_store::Result<Vec<HomeSite>> {
    Ok(store
        .top_sites(HOME_SITES)?
        .into_iter()
        .map(|entry| HomeSite {
            url: entry.url,
            titulo: entry.title,
        })
        .collect())
}

const HOUR_MS: i64 = 60 * 60 * 1000;

/// Cuánto hacia atrás llega un rango de borrado; `None`: todo.
fn range_span(rango: ClearRange) -> Option<i64> {
    match rango {
        ClearRange::Hour => Some(HOUR_MS),
        ClearRange::Day => Some(24 * HOUR_MS),
        ClearRange::Week => Some(7 * 24 * HOUR_MS),
        ClearRange::All => None,
    }
}

/// El pedido cambia la lista de descargas (borrar historial, quitar o vaciar descargas).
fn changes_downloads(job: &PageJob) -> bool {
    matches!(
        job,
        PageJob::Page(
            PageMessage::DataClear { .. }
                | PageMessage::DownloadsDelete { .. }
                | PageMessage::DownloadsClear
        )
    )
}

/// Ruta guardada de la descarga `id`, solo si su archivo todavía existe. El almacén no lleva
/// rutas en sus errores y aquí tampoco se registra ninguna.
fn download_path_event(store: &Store, ticket: PageTicket, id: i64, show: bool) -> StoreEvent {
    let path = store
        .download(id)
        .ok()
        .flatten()
        .map(|record| PathBuf::from(record.path))
        .filter(|path| path.exists());
    StoreEvent::DownloadPath {
        ticket,
        id,
        path,
        show,
    }
}

/// Como [`run_page_job`], pero los pedidos de abrir o mostrar una descarga no llevan respuesta
/// para la página: devuelven la ruta al hilo de interfaz como [`StoreEvent::DownloadPath`].
fn run_job(
    store: &mut Store,
    ticket: PageTicket,
    job: PageJob,
    now: i64,
    events: &mut Vec<StoreEvent>,
) -> Option<PageReply> {
    let (id, show) = match &job {
        PageJob::Page(PageMessage::DownloadOpen { id }) => (*id, false),
        PageJob::Page(PageMessage::DownloadShow { id }) => (*id, true),
        PageJob::Page(PageMessage::BookmarkOpenBackground { id }) => {
            // El error del almacén no lleva direcciones ni títulos.
            let url = store.bookmark(*id).ok().flatten().and_then(|mark| mark.url);
            events.push(StoreEvent::Bookmark { ticket, url });
            return None;
        }
        _ => return run_page_job(store, job, now),
    };
    events.push(download_path_event(store, ticket, id, show));
    None
}

/// Atiende un pedido de página. Devuelve la respuesta para la página, si lleva.
fn run_page_job(store: &mut Store, job: PageJob, now: i64) -> Option<PageReply> {
    let message = match job {
        PageJob::Bar(edit) => {
            // El error del almacén no lleva direcciones ni títulos.
            if let Err(err) = run_bar_edit(store, edit, now) {
                log::warn!("no se pudo cambiar el marcador: {err}");
            }
            return None;
        }
        PageJob::Home {
            blocked,
            idle,
            profile,
        } => {
            // Sin base de datos que falle la página: sin sitios se ve igual la cifra.
            let sites = home_sites(store).unwrap_or_else(|err| {
                log::warn!("no se pudieron leer los sitios frecuentes: {err}");
                Vec::new()
            });
            // El total ya trae los bloqueos de la sesión que se anotaron en este mismo lote.
            let total = store
                .counter(shield::BLOCKED_TOTAL_KEY)
                .unwrap_or_else(|err| {
                    log::warn!("no se pudo leer el total del escudo: {err}");
                    0
                });
            return Some(home_reply(blocked, total, idle, profile, sites));
        }
        PageJob::Import(data) => {
            return Some(
                importer::store_import(store, data, now).unwrap_or_else(|err| {
                    // El error del almacén no lleva direcciones ni títulos.
                    log::warn!("no se pudo guardar lo importado: {err}");
                    PageReply::Failed {
                        mensaje: "No se pudo guardar lo importado. Intente de nuevo.".into(),
                    }
                }),
            );
        }
        PageJob::Page(message) => message,
    };
    let result = match message {
        PageMessage::HistoryQuery { texto, desde } => history_page(store, texto, desde),
        PageMessage::HistoryDelete { ids } => {
            store.delete_history_entries(&ids).map(|_| PageReply::Done)
        }
        // El caché y las cookies los borra el motor (`app.rs`); aquí solo el historial, que se
        // lleva también las descargas del mismo período. Sin la casilla de historial no hay
        // nada que hacer en la base y se responde igual.
        PageMessage::DataClear {
            rango, historial, ..
        } => {
            if historial {
                match range_span(rango) {
                    Some(span) => store.clear_history_since(now - span),
                    None => store.clear_history(),
                }
                .map(|()| PageReply::Done)
            } else {
                Ok(PageReply::Done)
            }
        }
        PageMessage::DownloadsQuery { texto, desde } => downloads_page(store, texto, desde),
        PageMessage::DownloadsDelete { ids } => {
            store.delete_downloads(&ids).map(|_| PageReply::Done)
        }
        PageMessage::DownloadsClear => store.clear_downloads(None).map(|_| PageReply::Done),
        PageMessage::BookmarksQuery { carpeta } => bookmarks_page(store, carpeta),
        PageMessage::BookmarkRename { id, titulo } => {
            store.rename_bookmark(id, &titulo).map(|()| PageReply::Done)
        }
        PageMessage::BookmarkDelete { id } => store.remove_bookmark(id).map(|()| PageReply::Done),
        PageMessage::FolderCreate { padre, titulo } => store
            .add_bookmark_folder(padre, &titulo, now)
            .map(|_| PageReply::Done),
        // La dirección ya viene revisada por el controlador (`App::on_page_message`).
        PageMessage::BookmarkEdit { id, titulo, url } => store
            .update_bookmark(id, &titulo, Some(&url))
            .map(|()| PageReply::Done),
        PageMessage::BookmarkMove { id, padre, posicion } => store
            .move_bookmark(id, padre, posicion as usize)
            .map(|()| PageReply::Done),
        PageMessage::BookmarksSearch { texto } => store
            .suggest_bookmarks(&texto, MAX_BOOKMARK_RESULTS)
            .map(|found| PageReply::BookmarksFound {
                texto,
                items: found
                    .into_iter()
                    .filter_map(|b| {
                        Some(FoundBookmark {
                            id: b.id,
                            titulo: b.title,
                            url: b.url?,
                            carpeta: b.parent_id,
                        })
                    })
                    .collect(),
            }),
        // El aviso y el consentimiento no tocan la base; no llegan aquí. El pedido de la nueva
        // pestaña se vuelve `PageJob::Home` antes de llegar.
        PageMessage::WarningGoBack
        | PageMessage::WarningProceed
        | PageMessage::Consent { .. }
        | PageMessage::HomeQuery
        // Los ajustes no tocan la base: los atiende `app/ajustes_flow.rs`.
        | PageMessage::SettingsQuery
        | PageMessage::SettingTheme { .. }
        | PageMessage::SettingNight { .. }
        | PageMessage::SettingBookmarksBar { .. }
        | PageMessage::SiteNight { .. }
        | PageMessage::SettingPrivacy { .. }
        | PageMessage::SettingDownloadsAsk { .. }
        | PageMessage::DownloadsFolder
        | PageMessage::DownloadsFolderPick
        | PageMessage::DownloadsFolderReset
        | PageMessage::DefaultBrowserOpen
        | PageMessage::PermissionsQuery
        | PageMessage::PermissionSet { .. }
        | PageMessage::SettingDev { .. }
        | PageMessage::DevSiteAdd { .. }
        | PageMessage::DevSiteRemove { .. }
        | PageMessage::DevRelaunch
        | PageMessage::BookmarkOpenBackground { .. }
        // Abrir y mostrar una descarga las atiende `run_job` (devuelven la ruta al hilo de
        // interfaz); no llegan aquí.
        | PageMessage::DownloadOpen { .. }
        | PageMessage::DownloadShow { .. }
        | PageMessage::SettingMemory { .. }
        | PageMessage::SiteResume { .. }
        | PageMessage::ContextCreate { .. }
        | PageMessage::ContextRename { .. }
        | PageMessage::ContextDelete { .. }
        | PageMessage::PersonaRename { .. }
        // «¿Qué perfil quiere abrir?» no toca la base: la atiende `app/perfiles_flow.rs`.
        | PageMessage::ProfilesQuery
        | PageMessage::ProfileOpen { .. }
        // La importación la lee un hilo propio (`importer.rs`) y llega aquí ya leída como
        // `PageJob::Import`; los mensajes de la página no llegan a la base.
        | PageMessage::ImportSources
        | PageMessage::Import { .. }
        // El gestor de contraseñas tiene su propio controlador y su propia conexión a la base
        // (`vault_flow.rs`); estos mensajes tampoco llegan aquí.
        | PageMessage::VaultStatus
        | PageMessage::VaultCreate { .. }
        | PageMessage::VaultUnlock { .. }
        | PageMessage::VaultUnlockPin { .. }
        | PageMessage::VaultPinSet { .. }
        | PageMessage::VaultPinClear
        | PageMessage::VaultRevealPin { .. }
        | PageMessage::VaultClose
        | PageMessage::VaultUnlockSheet { .. }
        | PageMessage::VaultLock
        | PageMessage::VaultList
        | PageMessage::VaultView { .. }
        | PageMessage::VaultReveal { .. }
        | PageMessage::VaultCopy { .. }
        | PageMessage::VaultItemCreate { .. }
        | PageMessage::VaultItemEdit { .. }
        | PageMessage::VaultItemDelete { .. }
        | PageMessage::VaultGenerate { .. }
        | PageMessage::VaultStrength { .. }
        | PageMessage::VaultTotp { .. }
        | PageMessage::VaultImportChunk { .. }
        | PageMessage::VaultExport { .. }
        | PageMessage::VaultChangeMaster { .. }
        | PageMessage::VaultRecoverySheet { .. }
        | PageMessage::VaultDestroy { .. }
        | PageMessage::VaultIdle { .. }
        | PageMessage::VaultPrompts { .. }
        | PageMessage::EngineClearPasswords { .. } => {
            return None;
        }
    };
    Some(result.unwrap_or_else(|err| {
        // El error del almacén no lleva direcciones ni títulos.
        log::warn!("pedido de página interna fallido: {err}");
        PageReply::Failed {
            mensaje: "No se pudo completar. Intente de nuevo.".into(),
        }
    }))
}

fn downloads_page(store: &Store, texto: String, desde: u32) -> tn_store::Result<PageReply> {
    let mut found = store.downloads(&texto, desde as usize, DOWNLOADS_PAGE_SIZE + 1)?;
    let mas = found.len() > DOWNLOADS_PAGE_SIZE;
    found.truncate(DOWNLOADS_PAGE_SIZE);
    Ok(PageReply::Downloads {
        texto,
        desde,
        mas,
        entradas: found.into_iter().map(download_row).collect(),
    })
}

/// Fila de la página de descargas. `existe` se mira aquí, en el hilo de la base, nunca en el
/// de interfaz: solo cuenta para lo terminado.
fn download_row(record: DownloadRecord) -> DownloadRow {
    let completed = record.state == DownloadState::Completed;
    DownloadRow {
        id: record.id,
        tipo: tn_shell::file_kind(&record.file_name),
        archivo: record.file_name,
        sitio: record.host,
        bytes: record.bytes,
        estado: match record.state {
            DownloadState::Completed => DownloadOutcome::Done,
            DownloadState::Canceled => DownloadOutcome::Cancelled,
            DownloadState::Failed => DownloadOutcome::Failed,
        },
        fecha: record.at,
        existe: completed && is_there(Path::new(&record.path)),
    }
}

/// ¿Sigue el archivo en su carpeta? En una unidad de red no se mira (una caída detiene este hilo
/// varios segundos): se da por presente. Una ruta de servidor (`\\\\…`) no se abre desde aquí.
fn is_there(path: &Path) -> bool {
    if tn_shell::is_network_path(path) {
        !path.to_string_lossy().starts_with(r"\\")
    } else {
        path.exists()
    }
}

fn history_page(store: &Store, texto: String, desde: u32) -> tn_store::Result<PageReply> {
    let mut found = store.search_history(&texto, desde as usize, HISTORY_PAGE_SIZE + 1)?;
    let mas = found.len() > HISTORY_PAGE_SIZE;
    found.truncate(HISTORY_PAGE_SIZE);
    Ok(PageReply::History {
        texto,
        desde,
        entradas: found
            .into_iter()
            .map(|entry| HistoryRow {
                id: entry.id,
                url: entry.url,
                titulo: entry.title,
                fecha: entry.last_visit,
            })
            .collect(),
        mas,
    })
}

fn bookmarks_page(store: &Store, carpeta: Option<i64>) -> tn_store::Result<PageReply> {
    let ruta = match carpeta {
        Some(id) => {
            let path = store.bookmark_path(id)?;
            // Una carpeta que ya no existe (o un enlace) vuelve a la raíz.
            if path
                .last()
                .is_none_or(|b| b.id != id || b.kind != BookmarkKind::Folder)
            {
                return bookmarks_page(store, None);
            }
            path.into_iter()
                .map(|b| FolderCrumb {
                    id: b.id,
                    titulo: b.title,
                })
                .collect()
        }
        None => Vec::new(),
    };
    // El orden guardado: la persona lo decide arrastrando en la barra.
    let children = store.bookmark_children(carpeta)?;
    let root = store.bookmark_children(None)?;
    let raiz = u32::try_from(root.len()).unwrap_or(u32::MAX);
    let mut carpetas = Vec::new();
    let mut enlaces = 0;
    folder_tree(store, root, 1, &mut carpetas, &mut enlaces)?;
    Ok(PageReply::Bookmarks {
        carpeta,
        carpetas,
        raiz,
        enlaces,
        ruta,
        items: children
            .into_iter()
            .map(|b| BookmarkRow {
                id: b.id,
                carpeta: b.kind == BookmarkKind::Folder,
                titulo: b.title,
                url: b.url,
            })
            .collect(),
    })
}

/// Todas las carpetas bajo `parent`, en orden de árbol y con su nivel, hasta
/// [`MAX_FOLDER_DEPTH`] niveles.
/// Cuenta también los enlaces que encuentra en `links`.
fn folder_tree(
    store: &Store,
    children: Vec<tn_store::Bookmark>,
    depth: u32,
    out: &mut Vec<FolderOption>,
    links: &mut u32,
) -> tn_store::Result<()> {
    for item in children {
        if item.kind != BookmarkKind::Folder {
            *links += 1;
            continue;
        }
        let inner = store.bookmark_children(Some(item.id))?;
        out.push(FolderOption {
            id: item.id,
            titulo: item.title,
            nivel: depth,
            cantidad: u32::try_from(inner.len()).unwrap_or(u32::MAX),
        });
        if depth < MAX_FOLDER_DEPTH {
            folder_tree(store, inner, depth + 1, out, links)?;
        }
    }
    Ok(())
}

/// Íconos guardados de `hosts`, listos para compartir. Si la lectura falla, ninguno.
fn saved_favicons(store: &Store, hosts: &[String]) -> Vec<(String, Arc<[u8]>)> {
    match store.favicons_for(hosts) {
        Ok(found) => found
            .into_iter()
            .map(|(host, icon)| (host, Arc::from(icon)))
            .collect(),
        Err(err) => {
            log::warn!("no se pudieron leer los íconos guardados: {err}");
            Vec::new()
        }
    }
}

/// Ícono guardado del servidor de `url`, si hay.
fn saved_favicon(store: &Store, url: &str) -> Option<Arc<[u8]>> {
    let host = favicon_cache::host_of(url)?;
    store.favicon(&host).ok().flatten().map(Arc::from)
}

/// Marcadores primero, luego historial, sin repetir direcciones. Una fila sin ícono propio
/// toma el guardado de su servidor.
fn suggestions(store: &Store, query: &str) -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = Vec::with_capacity(MAX_SUGGESTIONS);
    match store.suggest_bookmarks(query, MAX_BOOKMARK_SUGGESTIONS) {
        Ok(found) => out.extend(found.into_iter().filter_map(|b| {
            b.url.map(|url| Suggestion {
                title: b.title,
                kind: SuggestionKind::Bookmark,
                favicon: b
                    .favicon
                    .filter(|f| !f.is_empty() && f.len() <= tn_store::MAX_FAVICON_BYTES)
                    .map(Arc::from)
                    .or_else(|| saved_favicon(store, &url)),
                url,
            })
        })),
        Err(err) => log::warn!("no se pudieron buscar marcadores: {err}"),
    }
    match store.suggest_history(query, MAX_SUGGESTIONS) {
        Ok(found) => {
            for entry in found {
                if out.len() >= MAX_SUGGESTIONS {
                    break;
                }
                if !out.iter().any(|s| s.url == entry.url) {
                    out.push(Suggestion {
                        favicon: saved_favicon(store, &entry.url),
                        url: entry.url,
                        title: entry.title,
                        kind: SuggestionKind::History,
                    });
                }
            }
        }
        Err(err) => log::warn!("no se pudo buscar en el historial: {err}"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_only_web_pages() {
        assert!(is_recordable("https://a.test/"));
        assert!(is_recordable("HTTP://a.test/"));
        assert!(!is_recordable("about:blank"));
        assert!(!is_recordable("file:///C:/x.html"));
        assert!(!is_recordable("data:text/html,hola"));
        assert!(!is_recordable("http"));
    }

    #[test]
    fn suggestions_put_bookmarks_first_without_repeats() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .record_visit(
                "https://banco.test/",
                Some("Banco"),
                0,
                Transition::Typed,
                1,
            )
            .unwrap();
        store
            .record_visit("https://banca.test/", Some("Banca"), 0, Transition::Link, 2)
            .unwrap();
        store
            .add_bookmark_link(None, "Mi banco", "https://banco.test/", None, 3)
            .unwrap();
        let got = suggestions(&store, "banc");
        let urls: Vec<&str> = got.iter().map(|s| s.url.as_str()).collect();
        assert_eq!(urls, ["https://banco.test/", "https://banca.test/"]);
        assert_eq!(got[0].title, "Mi banco");
    }

    #[test]
    fn rows_without_their_own_icon_take_the_saved_one_of_their_host() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .record_visit("https://hist.test/a", Some("Hist"), 0, Transition::Link, 1)
            .unwrap();
        store
            .add_bookmark_link(None, "Marca", "https://marca.test/", None, 2)
            .unwrap();
        store.save_favicon("hist.test", b"H", 3).unwrap();
        store.save_favicon("marca.test", b"M", 4).unwrap();
        let got = suggestions(&store, ".test");
        let icon = |url: &str| {
            got.iter()
                .find(|s| s.url == url)
                .and_then(|s| s.favicon.as_deref().map(<[u8]>::to_vec))
        };
        assert_eq!(icon("https://hist.test/a"), Some(b"H".to_vec()));
        assert_eq!(icon("https://marca.test/"), Some(b"M".to_vec()));
    }

    #[test]
    fn page_favicon_is_saved_for_its_host() {
        let mut store = Store::open_in_memory().unwrap();
        run_writes(
            &mut store,
            vec![Write::Favicon {
                url: "https://Correo.Test:8443/bandeja".into(),
                bytes: b"PNG".to_vec(),
            }],
        );
        assert_eq!(store.favicon("correo.test").unwrap(), Some(b"PNG".to_vec()));
        let got = saved_favicons(&store, &["correo.test".into(), "otro.test".into()]);
        assert_eq!(got.len(), 1);
        assert_eq!(&*got[0].1, b"PNG");
    }

    #[test]
    fn bookmark_suggestions_carry_their_favicon_and_history_does_not() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .add_bookmark_link(None, "Con", "https://con.test/", Some(b"PNG con"), 1)
            .unwrap();
        store
            .add_bookmark_link(None, "Sin", "https://sin.test/", None, 2)
            .unwrap();
        store
            .record_visit("https://hist.test/", Some("Hist"), 0, Transition::Link, 3)
            .unwrap();
        let got = suggestions(&store, ".test");
        let icon = |url: &str| {
            got.iter()
                .find(|s| s.url == url)
                .and_then(|s| s.favicon.as_deref().map(<[u8]>::to_vec))
        };
        assert_eq!(icon("https://con.test/"), Some(b"PNG con".to_vec()));
        assert_eq!(icon("https://sin.test/"), None);
        assert_eq!(icon("https://hist.test/"), None);
    }

    #[test]
    fn home_job_adds_top_sites_to_the_figures() {
        let mut store = Store::open_in_memory().unwrap();
        for at in 1..=3 {
            store
                .record_visit(
                    "https://mucha.test/",
                    Some("Mucha"),
                    0,
                    Transition::Link,
                    at,
                )
                .unwrap();
        }
        store
            .record_visit("https://poca.test/", None, 0, Transition::Link, 9)
            .unwrap();
        store
            .add_to_counter(shield::BLOCKED_TOTAL_KEY, 5000)
            .unwrap();
        let job = PageJob::Home {
            blocked: 1234,
            idle: 2,
            profile: ProfileLabel {
                name: "Trabajo".into(),
                main: "Principal".into(),
                is_main: false,
                private: false,
                tor: false,
            },
        };
        let reply = run_page_job(&mut store, job.clone(), 100).unwrap();
        let (bytes, secs) = shield::savings(5000);
        assert_eq!(
            reply,
            PageReply::Home {
                bloqueos: 1234,
                historico: 5000,
                bytes_ahorrados: bytes,
                segundos_ahorrados: secs,
                en_reposo: 2,
                perfil: "Trabajo".into(),
                principal: "Principal".into(),
                es_principal: false,
                privada: false,
                tor: false,
                sitios: vec![
                    HomeSite {
                        url: "https://mucha.test/".into(),
                        titulo: "Mucha".into(),
                    },
                    HomeSite {
                        url: "https://poca.test/".into(),
                        titulo: String::new(),
                    },
                ],
            }
        );
        // Sin base, la nueva pestaña conserva las cifras (el histórico es la sesión) y se
        // queda sin sitios.
        let (bytes, secs) = shield::savings(1234);
        assert_eq!(
            unavailable_for(&job),
            Some(PageReply::Home {
                bloqueos: 1234,
                historico: 1234,
                bytes_ahorrados: bytes,
                segundos_ahorrados: secs,
                en_reposo: 2,
                perfil: "Trabajo".into(),
                principal: "Principal".into(),
                es_principal: false,
                privada: false,
                tor: false,
                sitios: Vec::new(),
            })
        );
    }

    fn history_ids(reply: &PageReply) -> Vec<i64> {
        match reply {
            PageReply::History { entradas, .. } => entradas.iter().map(|e| e.id).collect(),
            other => panic!("se esperaba historial: {other:?}"),
        }
    }

    #[test]
    fn history_page_lists_searches_and_deletes_in_the_base() {
        let mut store = Store::open_in_memory().unwrap();
        for (i, url) in [
            "https://uno.test/",
            "https://dos.test/",
            "https://tres.test/",
        ]
        .iter()
        .enumerate()
        {
            store
                .record_visit(url, Some("Página"), 1, Transition::Link, 1000 + i as i64)
                .unwrap();
        }
        let query = |store: &mut Store, texto: &str| {
            run_page_job(
                store,
                PageJob::Page(PageMessage::HistoryQuery {
                    texto: texto.into(),
                    desde: 0,
                }),
                5000,
            )
            .unwrap()
        };
        let all = history_ids(&query(&mut store, ""));
        assert_eq!(all.len(), 3);
        assert_eq!(history_ids(&query(&mut store, "dos")).len(), 1);
        let reply = run_page_job(
            &mut store,
            PageJob::Page(PageMessage::HistoryDelete { ids: vec![all[0]] }),
            5000,
        );
        assert_eq!(reply, Some(PageReply::Done));
        assert_eq!(history_ids(&query(&mut store, "")).len(), 2);
        let reply = run_page_job(
            &mut store,
            PageJob::Page(PageMessage::DataClear {
                rango: ClearRange::All,
                historial: true,
                cache: false,
                cookies: false,
            }),
            5000,
        );
        assert_eq!(reply, Some(PageReply::Done));
        assert!(history_ids(&query(&mut store, "")).is_empty());
        assert!(store.history_entry("https://dos.test/").unwrap().is_none());
    }

    fn new_download(name: &str, path: &Path, state: DownloadState, at: i64) -> NewDownload {
        NewDownload {
            file_name: name.into(),
            path: path.to_string_lossy().into_owned(),
            host: "origen.test".into(),
            bytes: 2048,
            state,
            at,
        }
    }

    fn downloads_reply(reply: PageReply) -> Vec<DownloadRow> {
        match reply {
            PageReply::Downloads { entradas, .. } => entradas,
            other => panic!("se esperaba la lista de descargas: {other:?}"),
        }
    }

    fn page_job(store: &mut Store, message: PageMessage, now: i64) -> Option<PageReply> {
        run_page_job(store, PageJob::Page(message), now)
    }

    #[test]
    fn undo_and_download_writes_reach_the_base() {
        let mut store = Store::open_in_memory().unwrap();
        run_writes(
            &mut store,
            vec![
                Write::Visit {
                    url: "https://a.test/".into(),
                    context: 3,
                    typed: true,
                    at: 10,
                },
                Write::Visit {
                    url: "https://b.test/".into(),
                    context: 3,
                    typed: false,
                    at: 20,
                },
                Write::UndoVisit {
                    url: "https://b.test/".into(),
                    context: 3,
                },
                Write::Download(new_download(
                    "informe.pdf",
                    Path::new(r"C:\no\existe\informe.pdf"),
                    DownloadState::Failed,
                    30,
                )),
            ],
        );
        assert!(store.history_entry("https://b.test/").unwrap().is_none());
        assert!(store.history_entry("https://a.test/").unwrap().is_some());
        assert_eq!(store.downloads("", 0, 10).unwrap().len(), 1);
    }

    #[test]
    fn downloads_page_lists_marks_existing_files_and_deletes() {
        let file = std::env::temp_dir().join(format!("tn-app-descarga-{}.bin", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let mut store = Store::open_in_memory().unwrap();
        store
            .add_download(&new_download(
                "hay.bin",
                &file,
                DownloadState::Completed,
                10,
            ))
            .unwrap();
        store
            .add_download(&new_download(
                "falta.bin",
                Path::new(r"C:\no\existe\falta.bin"),
                DownloadState::Completed,
                20,
            ))
            .unwrap();
        store
            .add_download(&new_download(
                "corta.bin",
                &file,
                DownloadState::Canceled,
                30,
            ))
            .unwrap();
        let query = |store: &mut Store, texto: &str| {
            downloads_reply(
                page_job(
                    store,
                    PageMessage::DownloadsQuery {
                        texto: texto.into(),
                        desde: 0,
                    },
                    100,
                )
                .unwrap(),
            )
        };
        let all = query(&mut store, "");
        assert_eq!(
            all.iter().map(|r| r.archivo.as_str()).collect::<Vec<_>>(),
            ["corta.bin", "falta.bin", "hay.bin"]
        );
        assert_eq!(
            all.iter().map(|r| r.existe).collect::<Vec<_>>(),
            [false, false, true],
            "solo lo terminado cuenta como existente"
        );
        assert_eq!(all[0].estado, DownloadOutcome::Cancelled);
        assert_eq!(all[2].estado, DownloadOutcome::Done);
        assert_eq!(all[2].sitio, "origen.test");
        assert_eq!(query(&mut store, "falta").len(), 1);
        let reply = page_job(
            &mut store,
            PageMessage::DownloadsDelete {
                ids: vec![all[0].id],
            },
            100,
        );
        assert_eq!(reply, Some(PageReply::Done));
        assert_eq!(query(&mut store, "").len(), 2);
        assert!(file.exists(), "quitar de la lista no borra el archivo");
        let reply = page_job(&mut store, PageMessage::DownloadsClear, 100);
        assert_eq!(reply, Some(PageReply::Done));
        assert!(query(&mut store, "").is_empty());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn downloads_page_has_pages_of_a_hundred() {
        let mut store = Store::open_in_memory().unwrap();
        for i in 0..(DOWNLOADS_PAGE_SIZE as i64 + 5) {
            store
                .add_download(&new_download(
                    &format!("f{i}"),
                    Path::new(r"C:\no\existe"),
                    DownloadState::Completed,
                    i,
                ))
                .unwrap();
        }
        let first = page_job(
            &mut store,
            PageMessage::DownloadsQuery {
                texto: String::new(),
                desde: 0,
            },
            0,
        )
        .unwrap();
        match first {
            PageReply::Downloads { entradas, mas, .. } => {
                assert_eq!(entradas.len(), DOWNLOADS_PAGE_SIZE);
                assert!(mas);
            }
            other => panic!("{other:?}"),
        }
        let second = page_job(
            &mut store,
            PageMessage::DownloadsQuery {
                texto: String::new(),
                desde: DOWNLOADS_PAGE_SIZE as u32,
            },
            0,
        )
        .unwrap();
        match second {
            PageReply::Downloads { entradas, mas, .. } => {
                assert_eq!(entradas.len(), 5);
                assert!(!mas);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn data_clear_takes_history_and_downloads_of_the_period_only_with_the_history_box() {
        let mut store = Store::open_in_memory().unwrap();
        let now = 10 * HOUR_MS;
        store
            .record_visit("https://viejo.test/", None, 0, Transition::Link, 1)
            .unwrap();
        store
            .record_visit("https://nuevo.test/", None, 0, Transition::Link, now - 1000)
            .unwrap();
        store
            .add_download(&new_download(
                "viejo",
                Path::new(r"C:\x"),
                DownloadState::Completed,
                1,
            ))
            .unwrap();
        store
            .add_download(&new_download(
                "nuevo",
                Path::new(r"C:\y"),
                DownloadState::Completed,
                now - 1000,
            ))
            .unwrap();
        let clear = |store: &mut Store, historial: bool| {
            page_job(
                store,
                PageMessage::DataClear {
                    rango: ClearRange::Hour,
                    historial,
                    cache: true,
                    cookies: true,
                },
                now,
            )
        };
        // Sin la casilla de historial no se toca la base, pero se responde.
        assert_eq!(clear(&mut store, false), Some(PageReply::Done));
        assert_eq!(store.downloads("", 0, 10).unwrap().len(), 2);
        assert!(
            store
                .history_entry("https://nuevo.test/")
                .unwrap()
                .is_some()
        );
        assert_eq!(clear(&mut store, true), Some(PageReply::Done));
        assert!(
            store
                .history_entry("https://nuevo.test/")
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .history_entry("https://viejo.test/")
                .unwrap()
                .is_some()
        );
        let left = store.downloads("", 0, 10).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].file_name, "viejo");
    }

    #[test]
    fn open_and_show_return_the_path_only_while_the_file_exists() {
        let file = std::env::temp_dir().join(format!("tn-app-abrir-{}.bin", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let there = store
            .add_download(&new_download("a", &file, DownloadState::Completed, 1))
            .unwrap();
        let gone = store
            .add_download(&new_download(
                "b",
                Path::new(r"C:\no\existe\b"),
                DownloadState::Completed,
                2,
            ))
            .unwrap();
        let ticket = PageTicket {
            tab: 7,
            page: InternalPage::Downloads,
        };
        let mut events = Vec::new();
        for (id, message, expected_path, show) in [
            (
                there,
                PageMessage::DownloadOpen { id: there },
                Some(file.clone()),
                false,
            ),
            (
                there,
                PageMessage::DownloadShow { id: there },
                Some(file.clone()),
                true,
            ),
            (gone, PageMessage::DownloadOpen { id: gone }, None, false),
            (9999, PageMessage::DownloadShow { id: 9999 }, None, true),
        ] {
            let reply = run_job(&mut store, ticket, PageJob::Page(message), 0, &mut events);
            assert_eq!(reply, None, "abrir o mostrar no responde a la página");
            assert_eq!(
                events.pop(),
                Some(StoreEvent::DownloadPath {
                    ticket,
                    id,
                    path: expected_path,
                    show,
                })
            );
        }
        // Un pedido cualquiera sigue su camino normal.
        let reply = run_job(
            &mut store,
            ticket,
            PageJob::Page(PageMessage::DownloadsClear),
            0,
            &mut events,
        );
        assert_eq!(reply, Some(PageReply::Done));
        assert!(events.is_empty());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_bookmark_opens_by_its_id_and_never_by_what_the_page_says() {
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.add_bookmark_folder(None, "Carpeta", 1).unwrap();
        let link = store
            .add_bookmark_link(None, "Enlace", "https://enlace.test/", None, 2)
            .unwrap();
        let ticket = PageTicket {
            tab: 7,
            page: InternalPage::Bookmarks,
        };
        for (id, expected) in [
            (link, Some("https://enlace.test/")),
            (folder, None),
            (9999, None),
        ] {
            let mut events = Vec::new();
            let reply = run_job(
                &mut store,
                ticket,
                PageJob::Page(PageMessage::BookmarkOpenBackground { id }),
                0,
                &mut events,
            );
            assert_eq!(reply, None);
            assert_eq!(
                events,
                [StoreEvent::Bookmark {
                    ticket,
                    url: expected.map(str::to_owned),
                }]
            );
        }
    }

    #[test]
    fn only_changes_to_the_list_ask_again_whether_there_are_downloads() {
        assert!(changes_downloads(&PageJob::Page(
            PageMessage::DownloadsClear
        )));
        assert!(changes_downloads(&PageJob::Page(
            PageMessage::DownloadsDelete { ids: vec![1] }
        )));
        assert!(changes_downloads(&PageJob::Page(PageMessage::DataClear {
            rango: ClearRange::All,
            historial: true,
            cache: false,
            cookies: false,
        })));
        assert!(!changes_downloads(&PageJob::Page(
            PageMessage::HistoryQuery {
                texto: String::new(),
                desde: 0,
            }
        )));
    }

    #[test]
    fn worker_saves_downloads_and_reports_whether_there_are_any() {
        let dir = std::env::temp_dir().join(format!("tn-app-descargas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (wake_tx, wake_rx) = mpsc::channel::<()>();
        let wake_tx = std::sync::Mutex::new(wake_tx);
        let mut worker = StoreWorker::new(path_in(&dir), move || {
            let _ = wake_tx.lock().unwrap().send(());
        });
        // Base nueva: no hay descargas.
        worker.request_has_downloads();
        wake_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(worker.poll().events, [StoreEvent::HasDownloads(false)]);
        // Al guardar una, el mismo lote avisa que ya hay.
        worker.add_download(new_download(
            "a.zip",
            &dir.join("a.zip"),
            DownloadState::Completed,
            5,
        ));
        wake_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(worker.poll().events, [StoreEvent::HasDownloads(true)]);
        // Pedir abrir una descarga cuyo archivo no está devuelve la ruta vacía.
        let ticket = PageTicket {
            tab: 1,
            page: InternalPage::Downloads,
        };
        worker.page_job(ticket, PageJob::Page(PageMessage::DownloadOpen { id: 1 }));
        wake_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let polled = worker.poll();
        assert!(polled.replies.is_empty());
        assert_eq!(
            polled.events,
            [StoreEvent::DownloadPath {
                ticket,
                id: 1,
                path: None,
                show: false,
            }]
        );
        // Vaciar la lista vuelve a preguntar.
        worker.page_job(ticket, PageJob::Page(PageMessage::DownloadsClear));
        wake_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let polled = worker.poll();
        assert_eq!(polled.replies.len(), 1);
        assert_eq!(polled.events, [StoreEvent::HasDownloads(false)]);
        // Una descarga pendiente al cerrar se escribe en el mismo hilo.
        worker.add_download(new_download(
            "b.zip",
            &dir.join("b.zip"),
            DownloadState::Failed,
            6,
        ));
        worker.shutdown();
        let store = Store::open(&path_in(&dir)).unwrap();
        assert!(store.has_downloads().unwrap());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bookmarks_page_keeps_saved_order() {
        let mut store = Store::open_in_memory().unwrap();
        let reply = run_page_job(
            &mut store,
            PageJob::Bar(BarEdit::AddLink {
                parent: None,
                index: usize::MAX,
                title: "A".into(),
                url: "https://a.test/".into(),
                favicon: None,
            }),
            10,
        );
        assert_eq!(reply, None);
        let folder = store.add_bookmark_folder(None, "Trabajo", 11).unwrap();
        let reply = run_page_job(
            &mut store,
            PageJob::Page(PageMessage::BookmarksQuery { carpeta: None }),
            12,
        )
        .unwrap();
        let PageReply::Bookmarks { items, ruta, .. } = reply else {
            panic!("se esperaban marcadores");
        };
        assert!(ruta.is_empty());
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].url.as_deref(), Some("https://a.test/"));
        assert!(items[1].carpeta);
        let reply = run_page_job(
            &mut store,
            PageJob::Page(PageMessage::BookmarksQuery {
                carpeta: Some(folder),
            }),
            13,
        )
        .unwrap();
        let PageReply::Bookmarks { ruta, items, .. } = reply else {
            panic!("se esperaban marcadores");
        };
        assert_eq!(ruta.len(), 1);
        assert_eq!(ruta[0].titulo, "Trabajo");
        assert!(items.is_empty());
        // Una carpeta que no existe vuelve a la raíz.
        let reply = run_page_job(
            &mut store,
            PageJob::Page(PageMessage::BookmarksQuery {
                carpeta: Some(9999),
            }),
            14,
        )
        .unwrap();
        assert!(matches!(reply, PageReply::Bookmarks { carpeta: None, .. }));
    }

    #[test]
    fn save_tabs_creates_one_folder_with_a_link_per_tab() {
        let mut store = Store::open_in_memory().unwrap();
        let reply = run_page_job(
            &mut store,
            PageJob::Bar(BarEdit::SaveTabs {
                parent: None,
                title: "Pestañas guardadas".into(),
                links: vec![
                    ("Uno".into(), "https://uno.test/".into()),
                    ("Dos".into(), "https://dos.test/".into()),
                ],
            }),
            10,
        );
        assert_eq!(reply, None);
        let root = store.bookmark_children(None).unwrap();
        assert_eq!(root.len(), 1);
        assert_eq!(root[0].title, "Pestañas guardadas");
        let inside = store.bookmark_children(Some(root[0].id)).unwrap();
        let urls: Vec<_> = inside.iter().filter_map(|b| b.url.as_deref()).collect();
        assert_eq!(urls, ["https://uno.test/", "https://dos.test/"]);
    }

    #[test]
    fn worker_writes_then_suggests_and_shuts_down() {
        let dir = std::env::temp_dir().join(format!("tn-app-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (wake_tx, wake_rx) = mpsc::channel::<()>();
        let wake_tx = std::sync::Mutex::new(wake_tx);
        let mut worker = StoreWorker::new(path_in(&dir), move || {
            let _ = wake_tx.lock().unwrap().send(());
        });
        worker.record_visit("https://ejemplo.test/".into(), 2, true);
        wake_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(worker.poll().suggestions.is_none());
        worker.suggest("ejem".into());
        wake_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let result = worker.poll().suggestions.unwrap();
        assert_eq!(result.query, "ejem");
        assert_eq!(result.items.len(), 1);
        // Lo que queda pendiente al cerrar se escribe en el mismo hilo.
        worker.set_title("https://ejemplo.test/".into(), "Ejemplo".into());
        worker.shutdown();
        let store = Store::open(&path_in(&dir)).unwrap();
        let entry = store
            .history_entry("https://ejemplo.test/")
            .unwrap()
            .unwrap();
        assert_eq!(entry.typed_count, 1);
        assert_eq!(entry.title, "Ejemplo");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

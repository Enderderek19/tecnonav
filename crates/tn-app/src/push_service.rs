//! Servicio de avisos push de la persona (1.15.0): lo que corre fuera del hilo de interfaz.
//!
//! El servicio de push es el de Mozilla (el que usa Firefox, protocolo abierto y sin cuenta; ver
//! `tn_push::relay`): nadie tiene que desplegar ni configurar nada.
//!
//! - Pedidos de las páginas (`subscribe`, `getSubscription`, `unsubscribe`): un hilo corto por
//!   pedido; abre su propia conexión con el servicio para registrar o borrar y escribe
//!   `push.json`. Son raros (una vez por sitio).
//! - Escucha: un hilo que vive solo mientras haya suscripciones. Duerme en la lectura del
//!   WebSocket y despierta cuando llega un mensaje o cada [`tn_push::relay::KEEPALIVE`] para el
//!   `{}`. Sin conexión reintenta con espera creciente (de 5 s a 5 min).
//!
//! Lo que llega se descifra aquí y pasa al hilo de interfaz por un canal y el despertador de la
//! ventana. Nada del contenido va al registro.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};

use tn_push::{
    crypto::Keys,
    relay::{self, Handled, Incoming},
    store::{MAX_SUBSCRIPTIONS, PushFile, Subscription},
};
use tn_shell::Waker;
use tn_tabs::TabId;

/// Primera espera tras una conexión caída; se duplica hasta [`MAX_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(300);

/// Qué pide la página.
#[derive(Debug, Clone)]
pub enum PushJob {
    Subscribe { server_key: String },
    Get,
    Unsubscribe,
}

/// Error para la página: nombre del `DOMException` y mensaje.
pub type PageError = (&'static str, String);

/// Lo que el servicio le cuenta al hilo de interfaz.
pub enum PushNews {
    /// Respuesta a un pedido de una página: JSON de la suscripción (o `None`).
    Reply {
        tab: TabId,
        id: u32,
        result: Result<Option<String>, PageError>,
    },
    /// Llegó un push: hay que entregarlo al trabajador de servicio de `scope`.
    Message {
        origin: String,
        scope: String,
        data: String,
    },
    /// La persona hizo clic en un aviso: abrir esta dirección.
    Clicked(String),
}

/// Ruta de `push.json` del contexto (el principal usa el nombre corto).
pub fn path_for(persona_dir: &Path, context: u32, main_context: u32) -> PathBuf {
    if context == main_context {
        tn_push::store::path_in(persona_dir)
    } else {
        persona_dir.join(format!("push-{context}.json"))
    }
}

struct State {
    path: PathBuf,
    file: Option<PushFile>,
}

impl State {
    /// El archivo, leído la primera vez que hace falta (siempre fuera del hilo de interfaz).
    fn file(&mut self) -> &mut PushFile {
        let path = &self.path;
        self.file.get_or_insert_with(|| PushFile::load(path))
    }
}

struct Shared {
    state: Mutex<State>,
    /// Orígenes con suscripción guardada, para el hilo de interfaz: este candado nunca se toma
    /// con disco o red de por medio (el de `state` sí).
    origins: Mutex<Vec<String>>,
    listening: AtomicBool,
    news: Mutex<Sender<PushNews>>,
    waker: Waker,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, news: PushNews) {
        let sent = self
            .news
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(news);
        if sent.is_ok() {
            self.waker.wake();
        }
    }
}

/// Servicio push de un contexto de la persona.
pub struct PushService {
    shared: Arc<Shared>,
    news: Receiver<PushNews>,
}

impl PushService {
    /// Crea el servicio y, si ya hay suscripciones, empieza a escuchar (la lectura del archivo
    /// va en ese hilo, no en el de interfaz).
    pub fn start(path: PathBuf, waker: Waker) -> Self {
        let (tx, rx) = channel();
        let service = Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State { path, file: None }),
                origins: Mutex::new(Vec::new()),
                listening: AtomicBool::new(false),
                news: Mutex::new(tx),
                waker,
            }),
            news: rx,
        };
        ensure_listening(&service.shared);
        service
    }

    /// Lo que llegó desde el último repaso.
    pub fn poll(&self) -> Vec<PushNews> {
        self.news.try_iter().collect()
    }

    /// Para las vistas: ¿el origen tiene suscripción guardada? Mientras `push.json` no se haya
    /// leído responde que no (la vista pone igual el gancho al cargar cada página).
    pub fn early_origins(&self) -> impl Fn(&str) -> bool + 'static {
        let shared = Arc::clone(&self.shared);
        move |origin| {
            shared
                .origins
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .any(|known| known == origin)
        }
    }

    /// Para los avisos de Windows: manda el clic al hilo de interfaz.
    pub fn click_sender(&self) -> impl Fn(String) + Send + Sync + 'static {
        let shared = Arc::clone(&self.shared);
        move |url| shared.send(PushNews::Clicked(url))
    }

    /// Atiende un pedido de una página en un hilo corto. `origin` y `scope` ya vienen
    /// validados por la vista (documento seguro y alcance del mismo origen).
    pub fn request(&self, tab: TabId, id: u32, origin: String, scope: String, job: PushJob) {
        let shared = Arc::clone(&self.shared);
        let spawned = std::thread::Builder::new()
            .name("tecnonav-push-pedido".to_owned())
            .spawn(move || {
                let result = handle(&shared, &origin, &scope, job);
                shared.send(PushNews::Reply { tab, id, result });
                ensure_listening(&shared);
            });
        if spawned.is_err() {
            log::warn!("push: no se pudo crear el hilo del pedido");
        }
    }

    /// Borra las suscripciones de un origen (se borraron sus datos o se quitó el permiso).
    pub fn forget_origin(&self, origin: String) {
        let shared = Arc::clone(&self.shared);
        let _ = std::thread::Builder::new()
            .name("tecnonav-push-borrar".to_owned())
            .spawn(move || {
                let gone = {
                    let mut state = shared.lock();
                    let path = state.path.clone();
                    let file = state.file();
                    let gone = file.remove_origin(&origin);
                    if !gone.is_empty() && file.save(&path).is_err() {
                        log::warn!("push: no se pudo guardar push.json");
                    }
                    publish_origins(&shared, file);
                    gone
                };
                let ids: Vec<String> = gone.iter().map(|sub| sub.id.clone()).collect();
                unregister_all(&shared, &ids);
            });
    }
}

/// Copia los orígenes con suscripción al candado que lee el hilo de interfaz.
fn publish_origins(shared: &Shared, file: &PushFile) {
    let mut origins: Vec<String> = file
        .subscriptions
        .iter()
        .map(|s| s.origin.clone())
        .collect();
    origins.sort_unstable();
    origins.dedup();
    *shared
        .origins
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = origins;
}

fn page_json(sub: &Subscription) -> Result<Option<String>, PageError> {
    sub.page_json()
        .map(|json| Some(json.to_string()))
        .map_err(|_| {
            (
                "AbortError",
                "Registration failed - storage error".to_owned(),
            )
        })
}

fn handle(
    shared: &Shared,
    origin: &str,
    scope: &str,
    job: PushJob,
) -> Result<Option<String>, PageError> {
    match job {
        PushJob::Get => {
            let mut state = shared.lock();
            match state.file().find(origin, scope) {
                Some(sub) => page_json(sub),
                None => Ok(None),
            }
        }
        PushJob::Unsubscribe => {
            let removed = {
                let mut state = shared.lock();
                let path = state.path.clone();
                let file = state.file();
                let removed = file.remove(origin, scope);
                if removed.is_some() && file.save(&path).is_err() {
                    log::warn!("push: no se pudo guardar push.json");
                }
                publish_origins(shared, file);
                removed
            };
            if let Some(sub) = removed {
                unregister_all(shared, std::slice::from_ref(&sub.id));
            }
            Ok(None)
        }
        PushJob::Subscribe { server_key } => subscribe(shared, origin, scope, &server_key),
    }
}

/// `uaid` y canales vivos, para saludar al servicio.
fn hello_data(shared: &Shared) -> (String, Vec<String>) {
    let mut state = shared.lock();
    let file = state.file();
    let channels = file.subscriptions.iter().map(|s| s.id.clone()).collect();
    (file.token.clone(), channels)
}

/// Anota el `uaid` que dio el servicio. Si es otro que el guardado, el servicio olvidó este
/// equipo y las suscripciones anteriores ya no valen (las páginas se vuelven a suscribir).
fn adopt_uaid(shared: &Shared, uaid: &str) {
    let mut state = shared.lock();
    let path = state.path.clone();
    let file = state.file();
    if file.token == uaid {
        return;
    }
    if !file.token.is_empty() {
        log::warn!(
            "push: el servicio de push dio otro id de equipo; se descartan {} suscripciones",
            file.subscriptions.len()
        );
        file.subscriptions.clear();
        publish_origins(shared, file);
    }
    file.token = uaid.to_owned();
    if file.save(&path).is_err() {
        log::warn!("push: no se pudo guardar push.json");
    }
}

/// Borra canales del servicio en una conexión corta. Si falla, quedan huérfanos allá: lo que
/// llegue para ellos se descarta.
fn unregister_all(shared: &Shared, ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    let (uaid, channels) = hello_data(shared);
    if uaid.is_empty() {
        return;
    }
    let mut all = channels;
    all.extend(ids.iter().cloned());
    match relay::connect(&relay::service(), &uaid, &all) {
        Ok(mut session) => {
            for id in ids {
                if let Err(err) = session.unregister(id, &mut |m| on_incoming(shared, &m)) {
                    log::warn!("push: no se pudo borrar la suscripción en el servicio: {err}");
                }
            }
            session.close();
        }
        Err(err) => log::warn!("push: sin conexión para borrar la suscripción: {err}"),
    }
}

fn subscribe(
    shared: &Shared,
    origin: &str,
    scope: &str,
    server_key: &str,
) -> Result<Option<String>, PageError> {
    let service_error = || {
        (
            "AbortError",
            "Registration failed - push service error".to_owned(),
        )
    };
    {
        let mut state = shared.lock();
        let file = state.file();
        if let Some(sub) = file.find(origin, scope) {
            // El estándar: con otra clave del servidor, la página debe darse de baja antes.
            if sub.server_key != server_key {
                return Err((
                    "InvalidStateError",
                    "A subscription with a different applicationServerKey already exists."
                        .to_owned(),
                ));
            }
            return page_json(sub);
        }
        if file.subscriptions.len() >= MAX_SUBSCRIPTIONS {
            return Err((
                "AbortError",
                "Registration failed - too many subscriptions".to_owned(),
            ));
        }
    }
    let random_error = || {
        (
            "AbortError",
            "Registration failed - no randomness".to_owned(),
        )
    };
    let keys = Keys::generate().map_err(|_| random_error())?;
    let channel = relay::new_channel_id().map_err(|_| random_error())?;
    let (uaid, channels) = hello_data(shared);
    let mut session = relay::connect(&relay::service(), &uaid, &channels).map_err(|err| {
        log::warn!("push: sin conexión con el servicio de push: {err}");
        service_error()
    })?;
    adopt_uaid(shared, &session.uaid);
    let endpoint = session
        .register(&channel, server_key, &mut |m| on_incoming(shared, &m))
        .map_err(|err| {
            log::warn!("push: el servicio de push no registró la suscripción: {err}");
            service_error()
        });
    session.close();
    let endpoint = endpoint?;
    let sub = Subscription {
        id: channel,
        endpoint,
        origin: origin.to_owned(),
        scope: scope.to_owned(),
        server_key: server_key.to_owned(),
        private: keys.private_b64().to_string(),
        auth: keys.auth_b64(),
    };
    let reply = page_json(&sub);
    let mut state = shared.lock();
    let path = state.path.clone();
    let file = state.file();
    file.subscriptions.push(sub);
    if file.save(&path).is_err() {
        file.subscriptions.pop();
        return Err((
            "AbortError",
            "Registration failed - storage error".to_owned(),
        ));
    }
    publish_origins(shared, file);
    log::info!("push: suscripción creada");
    reply
}

/// Arranca el hilo de escucha si hay suscripciones y no hay otro.
fn ensure_listening(shared: &Arc<Shared>) {
    if shared.listening.swap(true, Ordering::AcqRel) {
        return;
    }
    let me = Arc::clone(shared);
    let spawned = std::thread::Builder::new()
        .name("tecnonav-push-escucha".to_owned())
        .spawn(move || listen_loop(&me));
    if spawned.is_err() {
        shared.listening.store(false, Ordering::Release);
        log::warn!("push: no se pudo crear el hilo de escucha");
    }
}

fn listen_loop(shared: &Shared) {
    let mut wait = FIRST_RETRY;
    loop {
        let (uaid, channels) = {
            let mut state = shared.lock();
            let file = state.file();
            publish_origins(shared, file);
            if file.subscriptions.is_empty() || file.token.is_empty() {
                // Se apaga con el candado tomado: una suscripción nueva lo vuelve a encender.
                shared.listening.store(false, Ordering::Release);
                return;
            }
            let channels: Vec<String> = file.subscriptions.iter().map(|s| s.id.clone()).collect();
            (file.token.clone(), channels)
        };
        let mut got_any = false;
        let result = relay::connect(&relay::service(), &uaid, &channels).and_then(|mut session| {
            adopt_uaid(shared, &session.uaid);
            log::info!("push: conectado al servicio de push");
            // Sin suscripciones (se borró la última) la escucha se cierra en el siguiente latido.
            let keep = || !shared.lock().file().subscriptions.is_empty();
            session.listen(&keep, &mut |m| {
                got_any = true;
                on_incoming(shared, &m)
            })
        });
        match result {
            Ok(()) => wait = FIRST_RETRY,
            Err(err) => {
                log::warn!("push: se cayó la conexión con el servicio de push: {err}");
                if got_any {
                    wait = FIRST_RETRY;
                }
            }
        }
        // Si ya no queda nada que escuchar, se vuelve arriba sin esperar: allí se apaga.
        if shared.lock().file().subscriptions.is_empty() {
            continue;
        }
        std::thread::sleep(wait);
        wait = (wait * 2).min(MAX_RETRY);
    }
}

fn on_incoming(shared: &Shared, incoming: &Incoming) -> Handled {
    let found = {
        let mut state = shared.lock();
        state
            .file()
            .by_id(&incoming.subscription)
            .map(|sub| (sub.keys(), sub.origin.clone(), sub.scope.clone()))
    };
    let Some((Ok(keys), origin, scope)) = found else {
        // Suscripción borrada aquí y no en el servicio: se descarta.
        return Handled::Other;
    };
    let data = if incoming.body.is_empty() {
        String::new()
    } else {
        match keys.decrypt(&incoming.body) {
            Ok(plain) => String::from_utf8_lossy(&plain).into_owned(),
            Err(_) => {
                log::warn!("push: llegó un mensaje que no se pudo descifrar");
                return Handled::DecryptFailed;
            }
        }
    };
    shared.send(PushNews::Message {
        origin,
        scope,
        data,
    });
    Handled::Ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_files_are_separate() {
        let dir = Path::new("C:/datos/persona");
        assert_eq!(path_for(dir, 0, 0), dir.join("push.json"));
        assert_eq!(path_for(dir, 3, 0), dir.join("push-3.json"));
    }
}

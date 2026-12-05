//! Controlador del gestor de contraseñas dentro de la aplicación (Etapa 8, lote B).
//! Diseño: `docs/contrasenas.md`.
//!
//! Une el servicio puro (`vault_service`) con el hilo de interfaz sin esperarle al disco ni a
//! argon2id:
//!
//! - El interruptor [`vault_enabled`] es una sola función. Todo el código se compila siempre;
//!   con ella en `false` la página no se sirve, los mensajes del puente se rechazan con
//!   "no disponible" y no hay entrada de menú ni atajo hacia el gestor.
//! - El servicio vive en el hilo de interfaz mientras está libre. Para cada pedido que toca
//!   disco o deriva claves, el servicio se lleva a un hilo de un disparo (`boveda`), que abre su
//!   propia conexión `tn_store::Store` la primera vez (WAL permite varias), corre el pedido
//!   completo (incluidos los trabajos de argon2id) y devuelve el servicio y la respuesta por un
//!   canal, despertando la ventana. Mientras corre uno, los pedidos nuevos esperan en una cola
//!   corta y se atienden de a uno.
//! - Los bloqueos que llegan con el servicio ocupado (sesión de Windows, ventana cerrada)
//!   quedan anotados y se aplican apenas el hilo lo devuelve.
//! - Sin temporizadores propios: [`VaultFlow::wait`] dice cuánto falta para el bloqueo por
//!   inactividad y [`ClipboardGuard::remaining`] cuánto para vaciar el portapapeles; la
//!   aplicación los suma al temporizador de un disparo de la política de memoria.
//! - Los registros solo llevan el hecho y el motivo; nunca direcciones, usuarios, títulos ni
//!   claves. Todo secreto viaja en `SecretText` o `Zeroizing`.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use tn_pages::{
    CopyField, MAX_CSV_BYTES, MAX_CSV_CHUNK_CHARS, MAX_CSV_CHUNKS, PageMessage, PageReply,
    SecretText, VaultErrorCode, VaultItemView, VaultPasskeySite, VaultSkipCount, VaultSkipReason,
    VaultState, VaultStrengthLevel, VaultSummary,
};
use tn_store::Store;
use tn_vault::{
    ConfigTotp, Credencial, ErrorBoveda, Proveedor,
    csv::{self, MotivoOmision},
    generator::{self, Nivel, Opciones},
    hay_celdas_de_formula, origen_escrito, pgp,
};
use zeroize::Zeroizing;

use crate::{
    proton_import,
    store_worker::PageTicket,
    vault_gesture::{self, GestureDone, GestureFail, GestureWork},
    vault_service::{
        Avisos, ClaveReauth, ErrorServicio, Estado, EstadoPin, Momento, MotivoBloqueo,
        ServicioBoveda,
    },
};

/// Interruptor del gestor de contraseñas: la función de cargo `boveda`, apagada por omisión.
/// Todo lo demás se compila siempre; solo esta función decide si el gestor está a la vista.
pub const fn vault_enabled() -> bool {
    cfg!(feature = "boveda")
}

/// Segundos tras los cuales se vacía el portapapeles si sigue ahí lo copiado.
pub const CLIPBOARD_CLEAR_SECS: u32 = 30;
/// Pedidos en cola como máximo; lo que sobre se rechaza con un error.
const MAX_QUEUE: usize = 16;

/// ¿La dirección es la página del gestor y el gestor está apagado? Entonces no se muestra: la
/// pestaña cae a la página de nueva pestaña.
pub fn is_hidden_page(url: &str, enabled: bool) -> bool {
    !enabled && tn_pages::page_of(url) == Some(tn_pages::InternalPage::Passwords)
}

/// Texto para la página cuando el gestor está apagado.
pub fn unavailable_reply() -> PageReply {
    PageReply::Failed {
        mensaje: "El gestor de contraseñas no está disponible en esta versión.".to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// Enrutado de mensajes
// ---------------------------------------------------------------------------------------------

/// Adónde va un mensaje de la página de contraseñas.
#[derive(Debug)]
pub enum Routed {
    /// El gestor está apagado: se responde "no disponible".
    Unavailable,
    /// Mensaje de la bóveda (`boveda-*`): lo atiende [`VaultFlow`].
    Vault(PageMessage),
    /// Borrar las contraseñas del motor (ya confirmado por el puente).
    ClearEngine,
    /// No es de este gestor.
    Other,
}

fn is_vault_message(message: &PageMessage) -> bool {
    matches!(
        message,
        PageMessage::VaultStatus
            | PageMessage::VaultCreate { .. }
            | PageMessage::VaultUnlock { .. }
            | PageMessage::VaultUnlockSheet { .. }
            | PageMessage::VaultUnlockPin { .. }
            | PageMessage::VaultLock
            | PageMessage::VaultClose
            | PageMessage::VaultList
            | PageMessage::VaultView { .. }
            | PageMessage::VaultReveal { .. }
            | PageMessage::VaultRevealPin { .. }
            | PageMessage::VaultPinSet { .. }
            | PageMessage::VaultPinClear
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
    )
}

/// Decide adónde va `message`. El puente ya ató cada mensaje a la página de contraseñas
/// (`PageMessage::allowed_from`); aquí solo se reparte y se aplica el interruptor.
pub fn route(message: PageMessage, enabled: bool) -> Routed {
    let mine =
        is_vault_message(&message) || matches!(message, PageMessage::EngineClearPasswords { .. });
    if !mine {
        return Routed::Other;
    }
    if !enabled {
        return Routed::Unavailable;
    }
    match message {
        PageMessage::EngineClearPasswords { .. } => Routed::ClearEngine,
        other => Routed::Vault(other),
    }
}

// ---------------------------------------------------------------------------------------------
// Importación por partes
// ---------------------------------------------------------------------------------------------

/// Resultado de recibir una parte del CSV.
pub enum Chunk {
    /// Falta más; sin respuesta (solo la última parte la recibe).
    Pending,
    /// Llegó la última parte: el archivo completo, listo para importar.
    Complete(Zeroizing<Vec<u8>>),
    /// La última parte llegó con el archivo roto o demasiado grande: se responde un error.
    Rejected,
}

impl std::fmt::Debug for Chunk {
    /// Sin el contenido del archivo: solo qué variante es.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Pending => "Chunk::Pending",
            Self::Complete(_) => "Chunk::Complete(***)",
            Self::Rejected => "Chunk::Rejected",
        })
    }
}

/// Junta las partes del CSV en un solo `Zeroizing<Vec<u8>>` de capacidad fija (nunca se
/// reasigna, así no quedan copias sueltas del archivo). Tope: [`MAX_CSV_BYTES`].
#[derive(Default)]
pub struct CsvAccumulator {
    next: u32,
    buffer: Option<Zeroizing<Vec<u8>>>,
    /// Una parte anterior falló: se ignora todo hasta la parte 0 o hasta la última.
    poisoned: bool,
}

impl CsvAccumulator {
    fn reset(&mut self) {
        self.next = 0;
        self.buffer = None;
        self.poisoned = false;
    }

    /// Bytes juntados hasta ahora.
    pub fn len(&self) -> usize {
        self.buffer.as_ref().map_or(0, |b| b.len())
    }

    /// Recibe la parte `part` (la 0 empieza de nuevo; las demás deben venir sin saltos).
    pub fn push(&mut self, part: u32, last: bool, text: &str) -> Chunk {
        if part == 0 {
            self.reset();
        }
        let bad = self.poisoned
            || part != self.next
            || part > MAX_CSV_CHUNKS
            || text.chars().count() > MAX_CSV_CHUNK_CHARS
            || self.len().saturating_add(text.len()) > MAX_CSV_BYTES;
        if bad {
            self.reset();
            if last {
                return Chunk::Rejected;
            }
            self.poisoned = true;
            return Chunk::Pending;
        }
        let buffer = self
            .buffer
            .get_or_insert_with(|| Zeroizing::new(Vec::with_capacity(MAX_CSV_BYTES)));
        buffer.extend_from_slice(text.as_bytes());
        self.next += 1;
        if last {
            let done = self.buffer.take();
            self.reset();
            return done.map_or(Chunk::Rejected, Chunk::Complete);
        }
        Chunk::Pending
    }
}

// ---------------------------------------------------------------------------------------------
// Portapapeles
// ---------------------------------------------------------------------------------------------

/// Qué copió el gestor y cuándo hay que vaciarlo. Lógica pura: el reloj y el número de
/// secuencia del portapapeles llegan de afuera.
#[derive(Debug, Default)]
pub struct ClipboardGuard {
    armed: Option<(u32, Instant)>,
    /// Reintentos gastados con la copia anotada (otro programa tenía el portapapeles abierto).
    retries: u8,
}

/// Cuánto se espera para reintentar un vaciado que no se pudo hacer.
const CLIPBOARD_RETRY_DELAY: Duration = Duration::from_secs(2);
/// Reintentos de un vaciado antes de rendirse.
const CLIPBOARD_MAX_RETRIES: u8 = 15;

impl ClipboardGuard {
    /// Anota que se copió algo (con su número de secuencia) que se vaciará a las `due`.
    /// Una copia nueva reemplaza a la anterior.
    pub fn arm(&mut self, sequence: u32, due: Instant) {
        self.armed = Some((sequence, due));
        self.retries = 0;
    }

    /// El vaciado de `sequence` no se pudo hacer (el portapapeles estaba ocupado): vuelve a
    /// anotarlo para dentro de unos segundos, hasta [`CLIPBOARD_MAX_RETRIES`] veces. Devuelve
    /// `false` si ya no se reintenta. No pisa una copia más nueva que se haya anotado.
    pub fn retry(&mut self, sequence: u32, now: Instant) -> bool {
        if self.armed.is_some() || self.retries >= CLIPBOARD_MAX_RETRIES {
            return false;
        }
        self.retries += 1;
        self.armed = Some((sequence, now + CLIPBOARD_RETRY_DELAY));
        true
    }

    /// ¿Se gastaron todos los reintentos sin vaciar y no hay otra copia anotada? Es el momento
    /// de avisar a la persona (G11B-16).
    pub fn gave_up(&self) -> bool {
        self.armed.is_none() && self.retries >= CLIPBOARD_MAX_RETRIES
    }

    /// Cuánto falta para vaciar; `None` si no hay nada anotado.
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.armed
            .map(|(_, due)| due.saturating_duration_since(now))
    }

    /// Si ya venció, suelta la anotación y devuelve el número de secuencia a vaciar.
    pub fn take_if_due(&mut self, now: Instant) -> Option<u32> {
        match self.armed {
            Some((sequence, due)) if now >= due => {
                self.armed = None;
                Some(sequence)
            }
            _ => None,
        }
    }

    /// Suelta la anotación sin esperar al plazo (al bloquear) y devuelve la secuencia.
    pub fn take(&mut self) -> Option<u32> {
        self.armed.take().map(|(sequence, _)| sequence)
    }
}

/// El portapapeles solo se vacía si nadie copió otra cosa desde entonces.
pub fn clipboard_still_ours(saved: u32, current: u32) -> bool {
    saved == current
}

// ---------------------------------------------------------------------------------------------
// Errores hacia la página
// ---------------------------------------------------------------------------------------------

/// Fallo de un pedido: del servicio o de una regla propia de este módulo.
#[derive(Debug)]
enum Failure {
    Service(ErrorServicio),
    Code(VaultErrorCode),
}

impl From<ErrorServicio> for Failure {
    fn from(e: ErrorServicio) -> Self {
        Self::Service(e)
    }
}

impl From<ErrorBoveda> for Failure {
    fn from(e: ErrorBoveda) -> Self {
        Self::Service(e.into())
    }
}

/// Segundos enteros hacia arriba, nunca menos de 1.
fn ceil_secs(d: Duration) -> u32 {
    let secs = d.as_secs() + u64::from(d.subsec_nanos() > 0);
    u32::try_from(secs.max(1)).unwrap_or(u32::MAX)
}

/// Código y espera que ve la página para un error del servicio.
pub fn code_of(error: &ErrorServicio) -> (VaultErrorCode, Option<u32>) {
    use ErrorServicio as E;
    match error {
        E::SinBoveda => (VaultErrorCode::NoVault, None),
        E::YaExiste => (VaultErrorCode::AlreadyExists, None),
        E::Bloqueada | E::Cancelado => (VaultErrorCode::Locked, None),
        E::Espera(d) => (VaultErrorCode::Wait, Some(ceil_secs(*d))),
        E::NoEncontrado => (VaultErrorCode::NotFound, None),
        E::OrigenInvalido => (VaultErrorCode::InvalidOrigin, None),
        E::PlazoInvalido => (VaultErrorCode::InvalidData, None),
        E::ReautenticacionInvalida => (VaultErrorCode::WrongKey, None),
        E::PinIncorrecto(left) => (VaultErrorCode::WrongPin, Some(*left)),
        E::PinNoDisponible => (VaultErrorCode::PinGone, None),
        E::YaAbierta | E::Ocupado | E::SinTrabajo | E::Almacen => (VaultErrorCode::Internal, None),
        E::Boveda(e) => match e {
            ErrorBoveda::ClaveIncorrecta
            | ErrorBoveda::CodigoInvalido
            | ErrorBoveda::SinRecuperacion => (VaultErrorCode::WrongKey, None),
            ErrorBoveda::MaestraCorta { .. } => (VaultErrorCode::MasterTooShort, None),
            ErrorBoveda::PinInvalido => (VaultErrorCode::WeakPin, None),
            ErrorBoveda::TotpInvalido => (VaultErrorCode::InvalidTotp, None),
            ErrorBoveda::CredencialInvalida => (VaultErrorCode::InvalidData, None),
            ErrorBoveda::CsvInvalido
            | ErrorBoveda::CsvDemasiadoGrande
            | ErrorBoveda::CsvDemasiadasFilas
            | ErrorBoveda::PgpInvalido => (VaultErrorCode::InvalidFile, None),
            ErrorBoveda::PgpFrase => (VaultErrorCode::WrongPassphrase, None),
            _ => (VaultErrorCode::Internal, None),
        },
    }
}

fn failure_reply(failure: &Failure) -> PageReply {
    match failure {
        Failure::Service(e) => {
            let (code, wait) = code_of(e);
            PageReply::vault_error(code, wait)
        }
        Failure::Code(code) => PageReply::vault_error(*code, None),
    }
}

// ---------------------------------------------------------------------------------------------
// Trabajo en el hilo de un disparo
// ---------------------------------------------------------------------------------------------

type Svc = ServicioBoveda<Store>;

/// Qué se le pide al hilo.
enum Work {
    Message(PageMessage),
    /// CSV completo ya juntado.
    Import(Zeroizing<Vec<u8>>),
    /// `data.pgp` completo de Proton Pass y la frase que lo abre.
    ImportProton(Zeroizing<Vec<u8>>, SecretText),
    /// Gesto nativo de la llave de la barra de dirección (G8c): no tiene página que responda.
    Gesture(GestureWork),
}

struct Job {
    ticket: PageTicket,
    work: Work,
}

impl Job {
    /// Respuesta si el pedido no puede ni empezar: del tipo que espera quien lo pidió. Lo que la
    /// persona no pidió (mirar un inicio de sesión, el estado) falla en silencio.
    fn failed_resp(&self) -> Resp {
        match &self.work {
            Work::Gesture(work) => Resp::Gesture(
                vault_gesture::quiet_outcome(work)
                    .unwrap_or(GestureDone::Failed(GestureFail::Internal)),
            ),
            Work::Message(_) | Work::Import(_) | Work::ImportProton(..) => {
                Resp::Reply(PageReply::vault_error(VaultErrorCode::Internal, None))
            }
        }
    }
}

/// Lo que produce un pedido.
enum Resp {
    Reply(PageReply),
    /// El estado de la bóveda (lo arma quien conoce el gestor elegido).
    Status,
    /// Algo para copiar al portapapeles: lo hace el hilo de interfaz.
    Copy(CopyField, Zeroizing<String>),
    /// Resultado de un gesto nativo (ver `vault_gesture.rs`).
    Gesture(GestureDone),
}

/// Lo que el hilo sabe de la bóveda al terminar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub state: Estado,
    /// Cuándo vence la inactividad (solo con la bóveda abierta).
    pub deadline: Option<Instant>,
    pub idle_minutes: u32,
    /// Avisos encendidos: ofrecer guardar y sugerir cuentas.
    pub prompts: Avisos,
    /// Hasta cuándo hay que esperar para volver a probar una clave.
    pub wait_until: Option<Instant>,
    pub pin: EstadoPin,
}

fn snapshot_of(svc: &Svc, now: Momento) -> Snapshot {
    let wait = svc.espera_restante(now);
    Snapshot {
        state: svc.estado(),
        deadline: svc.deadline(),
        idle_minutes: svc.inactividad_min(),
        prompts: svc.avisos(),
        wait_until: (!wait.is_zero()).then(|| now.instante + wait),
        pin: svc.estado_pin(),
    }
}

struct Done {
    /// El servicio, de vuelta (`None` si no se pudo abrir la base o el hilo no arrancó).
    svc: Option<Svc>,
    ticket: PageTicket,
    resp: Resp,
    snapshot: Option<Snapshot>,
}

fn z(secret: &SecretText) -> Zeroizing<String> {
    Zeroizing::new(secret.expose().to_owned())
}

fn open_service(path: &std::path::Path) -> Option<Svc> {
    let store = match Store::open(path) {
        Ok(store) => store,
        Err(_) => {
            // El error del almacén puede nombrar tablas: solo se deja el hecho.
            log::error!("boveda: no se pudo abrir la base de la persona");
            return None;
        }
    };
    match ServicioBoveda::nuevo(store) {
        Ok(svc) => Some(svc),
        Err(_) => {
            log::error!("boveda: no se pudo leer la cabecera");
            None
        }
    }
}

fn run_job(path: &std::path::Path, svc: Option<Svc>, job: Job) -> Done {
    let ticket = job.ticket;
    let failed = job.failed_resp();
    let Some(mut svc) = svc.or_else(|| open_service(path)) else {
        return Done {
            svc: None,
            ticket,
            resp: failed,
            snapshot: None,
        };
    };
    let resp = match execute(&mut svc, job.work) {
        Ok(resp) => resp,
        Err(failure) => Resp::Reply(failure_reply(&failure)),
    };
    let snapshot = Some(snapshot_of(&svc, Momento::ahora()));
    Done {
        svc: Some(svc),
        ticket,
        resp,
        snapshot,
    }
}

/// Verifica la clave (maestra o PIN) con el trabajo lento del servicio y gasta el token enseguida.
fn reauthenticate(svc: &mut Svc, key: ClaveReauth) -> Result<(), Failure> {
    let needs_master = matches!(key, ClaveReauth::Maestra(_));
    let job = svc.reauth_job(key, Momento::ahora())?;
    let result = job();
    let now = Momento::ahora();
    let token = svc.finish_reauth(result, now)?;
    svc.consume_reauth(token, needs_master, now)?;
    Ok(())
}

fn master_key(master: &SecretText) -> ClaveReauth {
    ClaveReauth::Maestra(z(master))
}

/// La contraseña de un elemento, con la clave o el PIN recién verificados.
fn reveal(svc: &mut Svc, id: u64, key: ClaveReauth) -> Result<Resp, Failure> {
    reauthenticate(svc, key)?;
    let c = svc.get(id, Momento::ahora())?;
    Ok(Resp::Reply(PageReply::VaultRevealed {
        id,
        contrasena: SecretText::new(c.contrasena.as_str()),
    }))
}

fn totp_present(totp: &Option<Zeroizing<String>>) -> bool {
    totp.as_ref().is_some_and(|t| !t.trim().is_empty())
}

fn build_credential(
    title: &SecretText,
    origin: &SecretText,
    user: &SecretText,
    password: Zeroizing<String>,
    notes: &SecretText,
    totp: Option<Zeroizing<String>>,
) -> Result<Credencial, Failure> {
    let totp = totp.filter(|t| !t.trim().is_empty());
    if let Some(text) = &totp {
        ConfigTotp::desde_texto(text.as_str())?;
    }
    // Lo que no se entienda queda como se escribió: el servicio lo rechaza al guardar.
    let origin = match origen_escrito(origin.expose()) {
        Some(site) => Zeroizing::new(site),
        None => z(origin),
    };
    Ok(Credencial {
        origen: origin,
        usuario: z(user),
        contrasena: password,
        titulo: z(title),
        notas: z(notes),
        totp,
        proveedor: None,
        passkey: None,
    })
}

fn skip_reason(reason: MotivoOmision) -> VaultSkipReason {
    match reason {
        MotivoOmision::SinUrl => VaultSkipReason::NoUrl,
        MotivoOmision::SinContrasena => VaultSkipReason::NoPassword,
        MotivoOmision::OrigenInvalido => VaultSkipReason::InvalidOrigin,
        MotivoOmision::CampoDemasiado => VaultSkipReason::FieldTooLong,
        MotivoOmision::TextoInvalido => VaultSkipReason::InvalidText,
    }
}

/// Junta las filas omitidas por motivo, en el orden en que aparece cada motivo.
fn group_skips(skipped: &[(usize, MotivoOmision)]) -> Vec<VaultSkipCount> {
    let mut counts: Vec<VaultSkipCount> = Vec::new();
    for (_, reason) in skipped {
        count_skip(&mut counts, skip_reason(*reason));
    }
    counts
}

/// Suma una omisión a su motivo.
pub fn count_skip(counts: &mut Vec<VaultSkipCount>, reason: VaultSkipReason) {
    match counts.iter_mut().find(|c| c.motivo == reason) {
        Some(count) => count.cantidad = count.cantidad.saturating_add(1),
        None => counts.push(VaultSkipCount {
            motivo: reason,
            cantidad: 1,
        }),
    }
}

fn import_csv(svc: &mut Svc, bytes: &[u8]) -> Result<Resp, Failure> {
    let imported = csv::importar_csv(bytes)?;
    let skipped = group_skips(&imported.omitidas);
    add_new(svc, imported.filas, skipped, &HashSet::new())
}

/// Exportación cifrada de Proton Pass. La bóveda tiene que estar abierta antes de derivar la frase.
fn import_proton(
    svc: &mut Svc,
    bytes: Zeroizing<Vec<u8>>,
    phrase: &SecretText,
) -> Result<Resp, Failure> {
    // Falla aquí si está bloqueada.
    svc.list(Momento::ahora())?;
    let clear = pgp::descifrar_con_frase(&bytes, phrase.expose())?;
    drop(bytes);
    let imported = proton_import::read(&clear).ok_or(Failure::Code(VaultErrorCode::InvalidFile))?;
    drop(clear);
    let foreign = imported.foreign;
    add_new(svc, imported.credentials, imported.skipped, &foreign)
}

/// Sitios que muestra el resumen de una importación.
const MAX_PASSKEY_SITES: usize = 100;

/// Passkeys por sitio, primero las que no van con su acceso.
fn passkey_sites(counts: HashMap<String, u32>, foreign: &HashSet<String>) -> Vec<VaultPasskeySite> {
    let mut sites: Vec<VaultPasskeySite> = counts
        .into_iter()
        .map(|(sitio, cantidad)| VaultPasskeySite {
            ajena: foreign.contains(&sitio),
            sitio,
            cantidad,
        })
        .collect();
    sites.sort_by(|a, b| (!a.ajena, &a.sitio).cmp(&(!b.ajena, &b.sitio)));
    sites.truncate(MAX_PASSKEY_SITES);
    sites
}

/// Guarda las credenciales que la bóveda no tiene y arma el resumen.
fn add_new(
    svc: &mut Svc,
    credentials: Vec<Credencial>,
    skipped: Vec<VaultSkipCount>,
    foreign: &HashSet<String>,
) -> Result<Resp, Failure> {
    let now = Momento::ahora();
    let existing: HashSet<(String, String)> = svc
        .list(now)?
        .elementos
        .into_iter()
        .map(|r| {
            let account = csv::clave_de_cuenta(&r.usuario, r.passkey.as_deref());
            (r.origen.to_string(), account)
        })
        .collect();
    let split = csv::separar_duplicados(credentials, &existing);
    csv::borrar_claves(existing);
    let (mut added, mut passkeys) = (0u32, 0u32);
    let mut sites: HashMap<String, u32> = HashMap::new();
    for credential in split.nuevas {
        let site = credential.passkey.as_ref().map(|p| p.rp_id().to_owned());
        svc.add(credential, Momento::ahora())?;
        added = added.saturating_add(1);
        if let Some(site) = site {
            passkeys = passkeys.saturating_add(1);
            let count = sites.entry(site).or_insert(0);
            *count = count.saturating_add(1);
        }
    }
    Ok(Resp::Reply(PageReply::VaultImported {
        nuevas: added,
        repetidas: u32::try_from(split.repetidas.len()).unwrap_or(u32::MAX),
        omitidas: skipped,
        passkeys,
        sitios: passkey_sites(sites, foreign),
    }))
}

fn export_csv(svc: &mut Svc, master: &SecretText) -> Result<Resp, Failure> {
    reauthenticate(svc, master_key(master))?;
    let now = Momento::ahora();
    let ids: Vec<u64> = svc.list(now)?.elementos.iter().map(|r| r.id).collect();
    let mut items = Vec::with_capacity(ids.len());
    for id in ids {
        items.push(svc.get(id, Momento::ahora())?);
    }
    let formulas = hay_celdas_de_formula(&items);
    let bytes = csv::exportar_csv(&items);
    let rows = u32::try_from(items.len()).unwrap_or(u32::MAX);
    // El CSV que exporta `tn-vault` siempre es UTF-8 (sus campos son `String`).
    let text =
        String::from_utf8(bytes.to_vec()).map_err(|_| Failure::Code(VaultErrorCode::Internal))?;
    Ok(Resp::Reply(PageReply::VaultExported {
        csv: SecretText::new(text),
        filas: rows,
        formulas,
    }))
}

fn totp_of(credential: &Credencial) -> Result<ConfigTotp, Failure> {
    let text = credential
        .totp
        .as_ref()
        .filter(|t| !t.trim().is_empty())
        .ok_or(Failure::Code(VaultErrorCode::NoTotp))?;
    Ok(ConfigTotp::desde_texto(text.as_str())?)
}

fn unix_secs(now: Momento) -> u64 {
    u64::try_from(now.unix_ms / 1000).unwrap_or(0)
}

/// Corre un pedido de principio a fin contra el servicio.
fn execute(svc: &mut Svc, work: Work) -> Result<Resp, Failure> {
    let message = match work {
        Work::Import(bytes) => return import_csv(svc, &bytes),
        Work::ImportProton(bytes, phrase) => return import_proton(svc, bytes, &phrase),
        // Cada llamada al servicio cuenta como actividad para el plazo de inactividad.
        Work::Gesture(work) => {
            return Ok(Resp::Gesture(crate::vault_gesture::run(
                svc,
                work,
                Momento::ahora(),
            )));
        }
        Work::Message(message) => message,
    };
    let done = Ok(Resp::Reply(PageReply::Done));
    match message {
        PageMessage::VaultStatus => Ok(Resp::Status),
        PageMessage::VaultCreate { maestra, con_hoja } => {
            let job = svc.create_job(z(&maestra), con_hoja)?;
            let result = job();
            let sheet = svc.finish_create(result, Momento::ahora())?;
            Ok(Resp::Reply(match sheet {
                Some(sheet) => PageReply::VaultRecoverySheet {
                    hoja: SecretText::new(sheet.texto().as_str()),
                },
                None => PageReply::Done,
            }))
        }
        PageMessage::VaultUnlock { maestra } => {
            let job = match svc.unlock_job(z(&maestra), Momento::ahora()) {
                Ok(job) => job,
                // Ya estaba abierta: la página solo quiere ver el estado.
                Err(ErrorServicio::YaAbierta) => return done,
                Err(e) => return Err(e.into()),
            };
            let result = job();
            svc.finish_unlock(result, Momento::ahora())?;
            done
        }
        PageMessage::VaultUnlockSheet { codigo } => {
            let job = match svc.unlock_with_recovery_job(z(&codigo), Momento::ahora()) {
                Ok(job) => job,
                Err(ErrorServicio::YaAbierta) => return done,
                Err(e) => return Err(e.into()),
            };
            let result = job();
            svc.finish_unlock(result, Momento::ahora())?;
            done
        }
        PageMessage::VaultList => {
            let list = svc.list(Momento::ahora())?;
            let items = list
                .elementos
                .into_iter()
                .map(|r| VaultSummary {
                    id: r.id,
                    titulo: SecretText::new(r.titulo.as_str()),
                    usuario: SecretText::new(r.usuario.as_str()),
                    origen: SecretText::new(r.origen.as_str()),
                    proveedor: r.proveedor.map(Proveedor::codigo),
                    passkey: r.passkey.is_some(),
                })
                .collect();
            Ok(Resp::Reply(PageReply::VaultList { items }))
        }
        PageMessage::VaultView { id } => {
            let c = svc.get(id, Momento::ahora())?;
            Ok(Resp::Reply(PageReply::VaultItem(VaultItemView {
                id,
                titulo: SecretText::new(c.titulo.as_str()),
                origen: SecretText::new(c.origen.as_str()),
                usuario: SecretText::new(c.usuario.as_str()),
                notas: SecretText::new(c.notas.as_str()),
                tiene_totp: totp_present(&c.totp),
                proveedor: c.proveedor.map(Proveedor::codigo),
                tiene_contrasena: !c.contrasena.is_empty(),
                tiene_passkey: c.passkey.is_some(),
            })))
        }
        PageMessage::VaultUnlockPin { pin } => {
            let job = match svc.unlock_with_pin_job(z(&pin), Momento::ahora()) {
                Ok(job) => job,
                Err(ErrorServicio::YaAbierta) => return done,
                Err(e) => return Err(e.into()),
            };
            let result = job();
            svc.finish_unlock_with_pin(result, Momento::ahora())?;
            done
        }
        PageMessage::VaultPinSet { maestra, pin } => {
            let job = svc.set_pin_job(z(&maestra), z(&pin), Momento::ahora())?;
            let result = job();
            svc.finish_set_pin(result, Momento::ahora())?;
            done
        }
        PageMessage::VaultPinClear => {
            svc.clear_pin(Momento::ahora())?;
            done
        }
        PageMessage::VaultReveal { id, maestra } => reveal(svc, id, master_key(&maestra)),
        PageMessage::VaultRevealPin { id, pin } => reveal(svc, id, ClaveReauth::Pin(z(&pin))),
        PageMessage::VaultCopy { id, campo } => {
            let now = Momento::ahora();
            let c = svc.get(id, now)?;
            let text = match campo {
                CopyField::User => Zeroizing::new(c.usuario.as_str().to_owned()),
                CopyField::Password => Zeroizing::new(c.contrasena.as_str().to_owned()),
                CopyField::Totp => totp_of(&c)?.codigo(unix_secs(now)),
            };
            Ok(Resp::Copy(campo, text))
        }
        PageMessage::VaultItemCreate {
            titulo,
            origen,
            usuario,
            contrasena,
            notas,
            totp,
        } => {
            let credential = build_credential(
                &titulo,
                &origen,
                &usuario,
                z(&contrasena),
                &notas,
                Some(z(&totp)),
            )?;
            svc.add(credential, Momento::ahora())?;
            done
        }
        PageMessage::VaultItemEdit {
            id,
            titulo,
            origen,
            usuario,
            contrasena,
            notas,
            totp,
        } => {
            let current = svc.get(id, Momento::ahora())?;
            // Cambiar el sitio dejando la contraseña guardada permitiría abrir ese otro sitio
            // y rellenar sin haber pedido nunca la clave maestra: se exige escribir otra vez
            // la contraseña (G11-13). El sitio de una passkey no cambia nunca: es parte de ella.
            if contrasena.is_none() || current.passkey.is_some() {
                let new_origin = origen_escrito(origen.expose())
                    .ok_or(Failure::Service(ErrorServicio::OrigenInvalido))?;
                if new_origin != current.origen.as_str() {
                    return Err(Failure::Code(VaultErrorCode::InvalidData));
                }
            }
            let password = match &contrasena {
                Some(new) => z(new),
                None => current.contrasena.clone(),
            };
            let totp = match &totp {
                None => current.totp.clone(),
                Some(new) => Some(z(new)),
            };
            let mut credential =
                build_credential(&titulo, &origen, &usuario, password, &notas, totp)?;
            // Ni el proveedor ni la passkey se editan en el formulario: se conservan.
            credential.proveedor = current.proveedor;
            credential.passkey = current.passkey;
            svc.update(id, credential, Momento::ahora())?;
            done
        }
        PageMessage::VaultItemDelete { id } => {
            svc.delete(id, Momento::ahora())?;
            done
        }
        PageMessage::VaultTotp { id } => {
            let now = Momento::ahora();
            // El refresco lo pide la página sola cada vez que vence el código: no cuenta como
            // actividad de la persona (G11B-02).
            let c = svc.get_sin_actividad(id, now)?;
            let config = totp_of(&c)?;
            let secs = unix_secs(now);
            Ok(Resp::Reply(PageReply::VaultTotpCode {
                id,
                codigo: SecretText::new(config.codigo(secs).as_str()),
                restantes: u32::try_from(config.segundos_restantes(secs)).unwrap_or(0),
                periodo: config.periodo_s(),
            }))
        }
        PageMessage::VaultExport { maestra } => export_csv(svc, &maestra),
        PageMessage::VaultChangeMaster {
            actual,
            nueva,
            rotar,
        } => {
            let job = svc.change_master_job(z(&actual), z(&nueva), rotar, Momento::ahora())?;
            let result = job();
            svc.finish_change_master(result, Momento::ahora())?;
            done
        }
        PageMessage::VaultRecoverySheet { maestra } => {
            reauthenticate(svc, master_key(&maestra))?;
            let sheet = svc.add_recovery_sheet(Momento::ahora())?;
            Ok(Resp::Reply(PageReply::VaultRecoverySheet {
                hoja: SecretText::new(sheet.texto().as_str()),
            }))
        }
        PageMessage::VaultDestroy { maestra } => {
            let job = svc.reauth_job(master_key(&maestra), Momento::ahora())?;
            let result = job();
            let now = Momento::ahora();
            let token = svc.finish_reauth(result, now)?;
            svc.delete_vault(token, now)?;
            done
        }
        PageMessage::VaultIdle { minutos } => {
            svc.set_inactividad_min(minutos, Momento::ahora())?;
            done
        }
        PageMessage::VaultPrompts {
            ofrecer,
            sugerir,
            passkeys,
        } => {
            svc.set_avisos(Avisos {
                ofrecer,
                sugerir,
                passkeys,
            })?;
            done
        }
        // Lo demás se atiende en el hilo de interfaz o en otro lugar y no llega aquí.
        _ => Err(Failure::Code(VaultErrorCode::Internal)),
    }
}

// ---------------------------------------------------------------------------------------------
// Pedidos que no necesitan el servicio
// ---------------------------------------------------------------------------------------------

fn strength_level(level: Nivel) -> VaultStrengthLevel {
    match level {
        Nivel::Debil => VaultStrengthLevel::Weak,
        Nivel::Aceptable => VaultStrengthLevel::Fair,
        Nivel::Fuerte => VaultStrengthLevel::Strong,
        Nivel::MuyFuerte => VaultStrengthLevel::VeryStrong,
    }
}

/// Bits enteros, hacia abajo, sin pasar de lo que cabe.
fn whole_bits(bits: f64) -> u32 {
    if bits.is_finite() && bits > 0.0 {
        bits.floor().min(f64::from(u32::MAX)) as u32
    } else {
        0
    }
}

/// Generar y medir contraseñas no tocan la bóveda: se responden sin cola ni hilo.
fn immediate_reply(message: &PageMessage) -> Option<PageReply> {
    match message {
        PageMessage::VaultGenerate {
            largo,
            mayusculas,
            minusculas,
            digitos,
            simbolos,
            excluir_confusos,
        } => {
            let options = Opciones {
                largo: *largo as usize,
                mayusculas: *mayusculas,
                minusculas: *minusculas,
                digitos: *digitos,
                simbolos: *simbolos,
                excluir_confusos: *excluir_confusos,
            };
            let code = |e: generator::ErrorGenerador| match e {
                generator::ErrorGenerador::SinClases => VaultErrorCode::NoClasses,
                generator::ErrorGenerador::LargoFueraDeRango
                | generator::ErrorGenerador::LargoInsuficiente => VaultErrorCode::InvalidLength,
                generator::ErrorGenerador::Azar => VaultErrorCode::Internal,
            };
            Some(match generator::generar(&options) {
                Ok(password) => match options.entropia_bits() {
                    Ok(bits) => PageReply::VaultGenerated {
                        contrasena: SecretText::new(password.expose()),
                        bits: whole_bits(bits),
                    },
                    Err(e) => PageReply::vault_error(code(e), None),
                },
                Err(e) => PageReply::vault_error(code(e), None),
            })
        }
        PageMessage::VaultStrength { contrasena } => {
            let strength = generator::medir(contrasena.expose());
            Some(PageReply::VaultStrength {
                bits: whole_bits(strength.bits),
                nivel: strength_level(strength.nivel),
            })
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Controlador
// ---------------------------------------------------------------------------------------------

enum Slot {
    /// Todavía no se abrió la base de la bóveda en esta sesión.
    Cold,
    /// Servicio libre, en el hilo de interfaz.
    Idle(Box<Svc>),
    /// El servicio está en un hilo de un disparo.
    Running,
}

/// Lo que devuelve [`VaultFlow::poll`].
#[derive(Default)]
pub struct Polled {
    /// Respuestas para las páginas.
    pub replies: Vec<(PageTicket, PageReply)>,
    /// Textos a copiar al portapapeles (los copia el hilo de interfaz).
    pub copies: Vec<(PageTicket, CopyField, Zeroizing<String>)>,
    /// La bóveda pasó de abierta a bloqueada.
    pub locked: bool,
    /// Resultados de gestos nativos: pestaña que los pidió y lo que salió.
    pub gestures: Vec<(u64, GestureDone)>,
}

/// Lo que devuelve [`VaultFlow::handle`] sin esperar a ningún hilo.
#[derive(Default)]
pub struct Handled {
    pub reply: Option<PageReply>,
    /// La bóveda pasó de abierta a bloqueada.
    pub locked: bool,
}

pub struct VaultFlow {
    path: PathBuf,
    slot: Slot,
    queue: VecDeque<Job>,
    running: Option<JoinHandle<()>>,
    snapshot: Option<Snapshot>,
    /// Bloqueo que llegó con el servicio ocupado: se aplica al volver.
    pending_lock: Option<MotivoBloqueo>,
    csv: CsvAccumulator,
    /// Pestaña que está enviando el CSV por partes.
    csv_tab: Option<u64>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl VaultFlow {
    /// `path` es la base de la persona (la misma de siempre; la bóveda abre su propia
    /// conexión). Nada se abre hasta el primer pedido.
    pub fn new(path: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            path,
            slot: Slot::Cold,
            queue: VecDeque::new(),
            running: None,
            snapshot: None,
            pending_lock: None,
            csv: CsvAccumulator::default(),
            csv_tab: None,
            tx,
            rx,
            wake: Arc::new(wake),
        }
    }

    /// ¿Hay un pedido corriendo o esperando? (Lo usan las pruebas.)
    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        self.running.is_some() || !self.queue.is_empty()
    }

    /// Recibe un mensaje de la bóveda. Responde al momento lo que no necesita disco; lo demás
    /// queda en cola y su respuesta llega por [`VaultFlow::poll`].
    pub fn handle(&mut self, ticket: PageTicket, message: PageMessage) -> Handled {
        if let Some(reply) = immediate_reply(&message) {
            return Handled {
                reply: Some(reply),
                locked: false,
            };
        }
        match message {
            PageMessage::VaultLock | PageMessage::VaultClose => {
                let reason = if matches!(message, PageMessage::VaultClose) {
                    MotivoBloqueo::Cierre
                } else {
                    MotivoBloqueo::Manual
                };
                let locked = self.lock(reason);
                Handled {
                    reply: Some(PageReply::Done),
                    locked,
                }
            }
            PageMessage::VaultImportChunk {
                parte,
                ultima,
                texto,
                frase,
            } => match self.csv_push(ticket.tab, parte, ultima, texto.expose()) {
                Chunk::Pending => Handled::default(),
                Chunk::Rejected => Handled {
                    reply: Some(PageReply::vault_error(VaultErrorCode::InvalidFile, None)),
                    locked: false,
                },
                Chunk::Complete(bytes) => self.enqueue(
                    ticket,
                    match frase {
                        Some(phrase) => Work::ImportProton(bytes, phrase),
                        None => Work::Import(bytes),
                    },
                ),
            },
            other => self.enqueue(ticket, Work::Message(other)),
        }
    }

    fn csv_push(&mut self, tab: u64, part: u32, last: bool, text: &str) -> Chunk {
        self.csv_tab = Some(tab);
        let chunk = self.csv.push(part, last, text);
        if !matches!(chunk, Chunk::Pending) {
            self.csv_tab = None;
        }
        chunk
    }

    /// Descarta lo que haya del CSV a medio enviar: son contraseñas en claro que no deben
    /// quedar en memoria con la bóveda bloqueada.
    fn drop_partial_import(&mut self) {
        self.csv.reset();
        self.csv_tab = None;
    }

    /// Se cerró una pestaña: si enviaba un CSV a medias, se descarta (G11-11).
    pub fn tab_closed(&mut self, tab: u64) {
        if self.csv_tab == Some(tab) {
            self.drop_partial_import();
        }
    }

    /// Pide un gesto nativo para la pestaña `tab`; su resultado llega en `Polled::gestures`.
    /// `false` si la cola está llena (no se encoló nada).
    pub fn gesture(&mut self, tab: u64, work: GestureWork) -> bool {
        if self.queue.len() >= MAX_QUEUE {
            log::warn!("boveda: demasiados pedidos en espera; gesto descartado");
            return false;
        }
        let ticket = PageTicket {
            tab,
            // El gesto no tiene página que responda; la pestaña solo identifica de dónde vino.
            page: tn_pages::InternalPage::Passwords,
        };
        self.enqueue(ticket, Work::Gesture(work));
        true
    }

    fn enqueue(&mut self, ticket: PageTicket, work: Work) -> Handled {
        if self.queue.len() >= MAX_QUEUE {
            log::warn!("boveda: demasiados pedidos en espera; descartado");
            return Handled {
                reply: Some(PageReply::vault_error(VaultErrorCode::Internal, None)),
                locked: false,
            };
        }
        self.queue.push_back(Job { ticket, work });
        self.pump();
        Handled::default()
    }

    /// Lanza el próximo pedido si el servicio está libre.
    fn pump(&mut self) {
        if self.running.is_some() || self.queue.is_empty() {
            return;
        }
        let svc = match std::mem::replace(&mut self.slot, Slot::Running) {
            Slot::Idle(svc) => Some(*svc),
            Slot::Cold | Slot::Running => None,
        };
        let Some(job) = self.queue.pop_front() else {
            return;
        };
        let ticket = job.ticket;
        let failed = job.failed_resp();
        let path = self.path.clone();
        let tx = self.tx.clone();
        let wake = Arc::clone(&self.wake);
        let spawned = std::thread::Builder::new()
            .name("boveda".into())
            .spawn(move || {
                let done = run_job(&path, svc, job);
                // Si la aplicación ya se fue, nadie recoge el resultado: no importa.
                let _ = tx.send(done);
                wake();
            });
        match spawned {
            Ok(handle) => self.running = Some(handle),
            Err(_) => {
                // El servicio se perdió con el hilo que no arrancó: el próximo pedido reabre.
                log::warn!("boveda: no se pudo crear el hilo");
                let _ = self.tx.send(Done {
                    svc: None,
                    ticket,
                    resp: failed,
                    snapshot: None,
                });
                (self.wake)();
                self.running = None;
            }
        }
    }

    /// Recoge lo que terminó, aplica los bloqueos que esperaban y arranca lo que sigue.
    pub fn poll(&mut self) -> Polled {
        let mut polled = Polled::default();
        while let Ok(done) = self.rx.try_recv() {
            if let Some(handle) = self.running.take() {
                let _ = handle.join();
            }
            let was_open = self.snapshot.is_some_and(|s| s.state == Estado::Abierta);
            let mut snapshot = done.snapshot;
            self.slot = match done.svc {
                Some(svc) => Slot::Idle(Box::new(svc)),
                None => Slot::Cold,
            };
            // ¿Quedó abierta por el propio pedido (crear o desbloquear) justo antes del bloqueo?
            let opened_by_job = snapshot.is_some_and(|s| s.state == Estado::Abierta);
            let lock_waiting = self.pending_lock.take();
            if lock_waiting.is_some() {
                self.drop_partial_import();
            }
            if let (Some(motivo), Slot::Idle(svc)) = (lock_waiting, &mut self.slot) {
                lock_service(svc, motivo);
                snapshot = Some(snapshot_of(svc, Momento::ahora()));
            }
            // Un bloqueo que llegó mientras corría el pedido no deja salir secretos.
            let blocked_meanwhile = lock_waiting.is_some();
            if snapshot.is_some() {
                self.snapshot = snapshot;
            }
            let now_open = self.snapshot.is_some_and(|s| s.state == Estado::Abierta);
            polled.locked |= (was_open || (blocked_meanwhile && opened_by_job)) && !now_open;
            let done_ticket_tab = done.ticket.tab;
            match done.resp {
                Resp::Status => {
                    if let Some(reply) = self.status_reply() {
                        polled.replies.push((done.ticket, reply));
                    }
                }
                Resp::Copy(field, text) => {
                    if blocked_meanwhile {
                        polled.replies.push((
                            done.ticket,
                            PageReply::vault_error(VaultErrorCode::Locked, None),
                        ));
                    } else {
                        polled.copies.push((done.ticket, field, text));
                    }
                }
                Resp::Gesture(done) => {
                    // Un bloqueo que llegó mientras corría el pedido no deja salir secretos.
                    let done = if blocked_meanwhile {
                        done.after_lock()
                    } else {
                        done
                    };
                    polled.gestures.push((done_ticket_tab, done));
                }
                Resp::Reply(reply) => {
                    let reply = if blocked_meanwhile && carries_secret(&reply) {
                        PageReply::vault_error(VaultErrorCode::Locked, None)
                    } else {
                        reply
                    };
                    polled.replies.push((done.ticket, reply));
                }
            }
        }
        self.pump();
        polled
    }

    /// Estado de la bóveda para la página. `None` si todavía no se leyó.
    pub fn status_reply(&self) -> Option<PageReply> {
        let snapshot = self.snapshot?;
        let state = match snapshot.state {
            Estado::SinBoveda => VaultState::NoVault,
            Estado::Bloqueada | Estado::Desbloqueando => VaultState::Locked,
            Estado::Abierta => VaultState::Open,
        };
        let now = Instant::now();
        let wait = snapshot.wait_until.map_or(0, |t| {
            let left = t.saturating_duration_since(now);
            if left.is_zero() { 0 } else { ceil_secs(left) }
        });
        Some(PageReply::VaultStatus {
            estado: state,
            espera_s: wait,
            plazo_min: snapshot.idle_minutes,
            ofrecer: snapshot.prompts.ofrecer,
            sugerir: snapshot.prompts.sugerir,
            passkeys: snapshot.prompts.passkeys,
            pin_puesto: snapshot.pin.puesto,
            pin_listo: snapshot.pin.listo && self.pending_lock.is_none(),
        })
    }

    /// ¿Se puede volver a abrir con el PIN, según lo último que se supo?
    pub fn pin_ready(&self) -> bool {
        self.pending_lock.is_none() && self.snapshot.is_some_and(|s| s.pin.listo)
    }

    /// ¿Vale la pena vigilar los accesos de las páginas? No, si no hay bóveda o los dos avisos
    /// están apagados. `None`: nada ha abierto la base todavía (se pregunta con
    /// `GestureWork::State`).
    pub fn wants_watch(&self) -> Option<bool> {
        self.snapshot
            .map(|s| s.state != Estado::SinBoveda && (s.prompts.ofrecer || s.prompts.sugerir))
    }

    /// ¿Se usan las passkeys de la bóveda en las páginas? `None`: nada ha abierto la base todavía.
    pub fn wants_passkeys(&self) -> Option<bool> {
        self.snapshot
            .map(|s| s.state != Estado::SinBoveda && s.prompts.passkeys)
    }

    /// ¿Hay una bóveda creada, según lo último que se supo?
    pub fn has_vault(&self) -> bool {
        self.snapshot.is_some_and(|s| s.state != Estado::SinBoveda)
    }

    /// ¿La bóveda está abierta ahora, según lo último que se supo y sin un bloqueo pendiente?
    pub fn is_open(&self) -> bool {
        self.pending_lock.is_none()
            && self
                .snapshot
                .is_some_and(|snapshot| snapshot.state == Estado::Abierta)
    }

    /// Bloquea la bóveda. Con el servicio ocupado, queda anotado y se aplica al volver.
    /// Devuelve si pasó de abierta a bloqueada ahora mismo.
    pub fn lock(&mut self, reason: MotivoBloqueo) -> bool {
        self.drop_partial_import();
        match &mut self.slot {
            Slot::Idle(svc) => {
                let was_open = svc.estado() == Estado::Abierta;
                lock_service(svc, reason);
                self.snapshot = Some(snapshot_of(svc, Momento::ahora()));
                was_open
            }
            Slot::Running => {
                // Un cierre completo que ya esperaba no se ablanda con una pausa.
                if self.pending_lock != Some(MotivoBloqueo::Cierre) {
                    self.pending_lock = Some(reason);
                }
                false
            }
            Slot::Cold => false,
        }
    }

    /// Bloquea por inactividad si ya venció el plazo. Devuelve si bloqueó.
    pub fn on_tick(&mut self) -> bool {
        let Slot::Idle(svc) = &mut self.slot else {
            return false;
        };
        let locked = svc.on_tick(Momento::ahora());
        if locked {
            self.csv.reset();
            self.csv_tab = None;
            self.snapshot = Some(snapshot_of(svc, Momento::ahora()));
        }
        locked
    }

    /// Cuánto falta para el bloqueo por inactividad; `None` con la bóveda bloqueada.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let snapshot = self.snapshot?;
        if snapshot.state != Estado::Abierta {
            return None;
        }
        snapshot
            .deadline
            .map(|deadline| deadline.saturating_duration_since(now))
    }
}

fn lock_service(svc: &mut Svc, reason: MotivoBloqueo) {
    match reason {
        MotivoBloqueo::Manual | MotivoBloqueo::Inactividad => svc.lock_now(),
        MotivoBloqueo::SesionDeWindows => svc.on_windows_session_locked(),
        // Solo lo dispara el propio servicio al ver un cambio de otra ventana.
        MotivoBloqueo::OtraVentana => svc.lock_now(),
        MotivoBloqueo::PersonaCerrada => svc.on_persona_closed(),
        MotivoBloqueo::Cierre => svc.close(),
    }
}

/// ¿La respuesta lleva algún secreto que no debe salir tras un bloqueo?
fn carries_secret(reply: &PageReply) -> bool {
    matches!(
        reply,
        PageReply::VaultRevealed { .. }
            | PageReply::VaultExported { .. }
            | PageReply::VaultItem(_)
            | PageReply::VaultList { .. }
            | PageReply::VaultTotpCode { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tn_pages::InternalPage;

    fn ticket() -> PageTicket {
        PageTicket {
            tab: 1,
            page: InternalPage::Passwords,
        }
    }

    fn secret(text: &str) -> SecretText {
        SecretText::new(text)
    }

    // --- el interruptor -----------------------------------------------------------------

    #[test]
    fn the_switch_is_off_by_default_and_follows_the_cargo_feature() {
        assert_eq!(vault_enabled(), cfg!(feature = "boveda"));
        #[cfg(not(feature = "boveda"))]
        assert!(!vault_enabled());
    }

    #[test]
    fn every_vault_message_is_refused_when_the_switch_is_off() {
        let messages = vec![
            PageMessage::VaultStatus,
            PageMessage::VaultCreate {
                maestra: secret("x"),
                con_hoja: false,
            },
            PageMessage::VaultUnlock {
                maestra: secret("x"),
            },
            PageMessage::VaultLock,
            PageMessage::VaultList,
            PageMessage::VaultView { id: 1 },
            PageMessage::VaultCopy {
                id: 1,
                campo: CopyField::Password,
            },
            PageMessage::VaultItemDelete { id: 1 },
            PageMessage::VaultTotp { id: 1 },
            PageMessage::VaultExport {
                maestra: secret("x"),
            },
            PageMessage::VaultIdle { minutos: 5 },
            PageMessage::VaultImportChunk {
                parte: 0,
                ultima: true,
                texto: secret(""),
                frase: None,
            },
            PageMessage::EngineClearPasswords { confirmado: true },
        ];
        for message in messages {
            assert!(
                matches!(route(message, false), Routed::Unavailable),
                "debe rechazarse con el interruptor apagado"
            );
        }
        let reply = unavailable_reply().to_json();
        assert!(reply.contains("no está disponible"));
        assert!(reply.contains("\"tipo\":\"error\""));
    }

    #[test]
    fn messages_are_routed_when_the_switch_is_on() {
        assert!(matches!(
            route(PageMessage::VaultList, true),
            Routed::Vault(PageMessage::VaultList)
        ));
        assert!(matches!(
            route(PageMessage::EngineClearPasswords { confirmado: true }, true),
            Routed::ClearEngine
        ));
    }

    #[test]
    fn messages_of_other_pages_are_not_taken_by_the_vault() {
        for enabled in [false, true] {
            assert!(matches!(
                route(PageMessage::HomeQuery, enabled),
                Routed::Other
            ));
            assert!(matches!(
                route(PageMessage::SettingsQuery, enabled),
                Routed::Other
            ));
        }
    }

    #[test]
    fn the_passwords_page_is_hidden_only_with_the_switch_off() {
        let url = tn_pages::PASSWORDS_URL;
        assert!(is_hidden_page(url, false));
        assert!(is_hidden_page(&format!("{url}#ajustes"), false));
        assert!(!is_hidden_page(url, true));
        // Las demás páginas internas y las de la web no se tocan.
        assert!(!is_hidden_page(tn_pages::SETTINGS_URL, false));
        assert!(!is_hidden_page("https://ejemplo.com/", false));
        assert!(!is_hidden_page(&format!("{url}.evil"), false));
    }

    // --- importación por partes ---------------------------------------------------------

    fn complete(chunk: Chunk) -> Vec<u8> {
        match chunk {
            Chunk::Complete(bytes) => bytes.to_vec(),
            other => panic!("se esperaba el archivo completo: {other:?}"),
        }
    }

    #[test]
    fn csv_parts_are_joined_and_only_the_last_completes() {
        let mut csv = CsvAccumulator::default();
        assert!(matches!(csv.push(0, false, "name,url\n"), Chunk::Pending));
        assert!(matches!(csv.push(1, false, "a,b\n"), Chunk::Pending));
        assert_eq!(csv.len(), 13);
        assert_eq!(
            complete(csv.push(2, true, "c,d\n")),
            b"name,url\na,b\nc,d\n"
        );
        // Quedó vacío: otra importación empieza de cero.
        assert_eq!(csv.len(), 0);
        assert_eq!(complete(csv.push(0, true, "x")), b"x");
    }

    #[test]
    fn a_new_part_zero_restarts_the_file() {
        let mut csv = CsvAccumulator::default();
        assert!(matches!(csv.push(0, false, "viejo"), Chunk::Pending));
        assert_eq!(complete(csv.push(0, true, "nuevo")), b"nuevo");
    }

    #[test]
    fn a_skipped_part_is_rejected_only_on_the_last() {
        let mut csv = CsvAccumulator::default();
        assert!(matches!(csv.push(0, false, "a"), Chunk::Pending));
        // Salta la parte 1: se descarta en silencio y se ignora lo que siga...
        assert!(matches!(csv.push(2, false, "c"), Chunk::Pending));
        assert!(matches!(csv.push(3, false, "d"), Chunk::Pending));
        // ...hasta la última, que recibe el error.
        assert!(matches!(csv.push(4, true, "e"), Chunk::Rejected));
        // Y queda limpio para una importación nueva.
        assert_eq!(complete(csv.push(0, true, "ok")), b"ok");
    }

    #[test]
    fn an_oversized_part_is_rejected() {
        let mut csv = CsvAccumulator::default();
        let big = "a".repeat(MAX_CSV_CHUNK_CHARS + 1);
        assert!(matches!(csv.push(0, true, &big), Chunk::Rejected));
        let ok = "a".repeat(MAX_CSV_CHUNK_CHARS);
        assert!(matches!(csv.push(0, false, &ok), Chunk::Pending));
    }

    #[test]
    fn the_csv_total_is_capped_at_the_bridge_limit() {
        let mut csv = CsvAccumulator::default();
        let part = "a".repeat(MAX_CSV_CHUNK_CHARS);
        let fits = MAX_CSV_BYTES / MAX_CSV_CHUNK_CHARS;
        for n in 0..fits {
            assert!(
                matches!(csv.push(n as u32, false, &part), Chunk::Pending),
                "la parte {n} cabe"
            );
        }
        assert!(csv.len() <= MAX_CSV_BYTES);
        // La siguiente pasaría el tope de 16 MiB.
        assert!(matches!(
            csv.push(fits as u32, true, &part),
            Chunk::Rejected
        ));
        assert_eq!(csv.len(), 0);
    }

    #[test]
    fn a_part_number_past_the_limit_is_rejected() {
        let mut csv = CsvAccumulator {
            next: MAX_CSV_CHUNKS + 1,
            ..CsvAccumulator::default()
        };
        assert!(matches!(
            csv.push(MAX_CSV_CHUNKS + 1, true, "a"),
            Chunk::Rejected
        ));
    }

    // --- portapapeles -------------------------------------------------------------------

    #[test]
    fn the_clipboard_is_cleared_only_after_the_deadline() {
        let t0 = Instant::now();
        let mut guard = ClipboardGuard::default();
        assert_eq!(guard.remaining(t0), None);
        assert_eq!(guard.take_if_due(t0), None);
        guard.arm(7, t0 + Duration::from_secs(30));
        assert_eq!(guard.remaining(t0), Some(Duration::from_secs(30)));
        assert_eq!(guard.take_if_due(t0 + Duration::from_secs(29)), None);
        assert_eq!(guard.take_if_due(t0 + Duration::from_secs(30)), Some(7));
        // Se vació una sola vez.
        assert_eq!(guard.remaining(t0), None);
        assert_eq!(guard.take_if_due(t0 + Duration::from_secs(60)), None);
    }

    #[test]
    fn a_newer_copy_replaces_the_older_one() {
        let t0 = Instant::now();
        let mut guard = ClipboardGuard::default();
        guard.arm(1, t0 + Duration::from_secs(30));
        guard.arm(2, t0 + Duration::from_secs(40));
        assert_eq!(guard.take_if_due(t0 + Duration::from_secs(35)), None);
        assert_eq!(guard.take(), Some(2));
        assert_eq!(guard.take(), None);
    }

    #[test]
    fn the_clipboard_sequence_must_match_to_clear() {
        assert!(clipboard_still_ours(41, 41));
        // Alguien copió otra cosa desde entonces.
        assert!(!clipboard_still_ours(41, 42));
    }

    // --- errores ------------------------------------------------------------------------

    #[test]
    fn service_errors_map_to_the_page_codes() {
        use ErrorServicio as E;
        assert_eq!(code_of(&E::SinBoveda).0, VaultErrorCode::NoVault);
        assert_eq!(code_of(&E::Bloqueada).0, VaultErrorCode::Locked);
        assert_eq!(code_of(&E::Cancelado).0, VaultErrorCode::Locked);
        assert_eq!(code_of(&E::NoEncontrado).0, VaultErrorCode::NotFound);
        assert_eq!(
            code_of(&E::ReautenticacionInvalida).0,
            VaultErrorCode::WrongKey
        );
        assert_eq!(
            code_of(&E::Boveda(ErrorBoveda::ClaveIncorrecta)).0,
            VaultErrorCode::WrongKey
        );
        assert_eq!(
            code_of(&E::Boveda(ErrorBoveda::CsvInvalido)).0,
            VaultErrorCode::InvalidFile
        );
        assert_eq!(code_of(&E::Almacen).0, VaultErrorCode::Internal);
    }

    #[test]
    fn the_wait_is_rounded_up_and_never_zero() {
        let (code, wait) = code_of(&ErrorServicio::Espera(Duration::from_millis(1200)));
        assert_eq!(code, VaultErrorCode::Wait);
        assert_eq!(wait, Some(2));
        assert_eq!(ceil_secs(Duration::from_millis(1)), 1);
        assert_eq!(ceil_secs(Duration::from_secs(3)), 3);
    }

    #[test]
    fn errors_never_carry_data() {
        let reply = failure_reply(&Failure::Service(ErrorServicio::NoEncontrado)).to_json();
        assert!(reply.contains("boveda-error"));
        assert!(reply.contains("No se encontró"));
    }

    // --- pedidos sin servicio -----------------------------------------------------------

    #[test]
    fn generating_and_measuring_need_no_vault() {
        let generate = PageMessage::VaultGenerate {
            largo: 20,
            mayusculas: true,
            minusculas: true,
            digitos: true,
            simbolos: false,
            excluir_confusos: false,
        };
        match immediate_reply(&generate) {
            Some(PageReply::VaultGenerated { contrasena, bits }) => {
                assert_eq!(contrasena.len(), 20);
                assert!(bits > 100);
            }
            other => panic!("respuesta inesperada: {other:?}"),
        }
        let none = PageMessage::VaultGenerate {
            largo: 20,
            mayusculas: false,
            minusculas: false,
            digitos: false,
            simbolos: false,
            excluir_confusos: false,
        };
        assert!(matches!(
            immediate_reply(&none),
            Some(PageReply::VaultError {
                codigo: VaultErrorCode::NoClasses,
                ..
            })
        ));
        let weak = PageMessage::VaultStrength {
            contrasena: secret("123"),
        };
        assert!(matches!(
            immediate_reply(&weak),
            Some(PageReply::VaultStrength {
                nivel: VaultStrengthLevel::Weak,
                ..
            })
        ));
        assert!(immediate_reply(&PageMessage::VaultList).is_none());
    }

    #[test]
    fn skipped_rows_are_grouped_by_reason() {
        let skipped = [
            (1, MotivoOmision::SinUrl),
            (2, MotivoOmision::SinContrasena),
            (5, MotivoOmision::SinUrl),
        ];
        let grouped = group_skips(&skipped);
        assert_eq!(
            grouped,
            vec![
                VaultSkipCount {
                    motivo: VaultSkipReason::NoUrl,
                    cantidad: 2
                },
                VaultSkipCount {
                    motivo: VaultSkipReason::NoPassword,
                    cantidad: 1
                },
            ]
        );
    }

    // --- el controlador con una base de verdad ------------------------------------------

    use std::sync::{Mutex, MutexGuard};

    /// Las pruebas que derivan con argon2id real van de una en una.
    static TURNO: Mutex<()> = Mutex::new(());

    fn turno() -> MutexGuard<'static, ()> {
        TURNO.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tn-vault-flow-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("tecnonav.db")
    }

    /// Espera lo que el hilo de un disparo deja en el canal y lo recoge como lo haría la app.
    fn wait_poll(flow: &mut VaultFlow) -> Polled {
        let done = flow
            .rx
            .recv_timeout(Duration::from_secs(60))
            .expect("el hilo de la bóveda no respondió");
        flow.tx.send(done).unwrap();
        flow.poll()
    }

    fn only_reply(polled: Polled) -> PageReply {
        assert_eq!(polled.replies.len(), 1);
        polled.replies.into_iter().next().unwrap().1
    }

    #[test]
    fn the_flow_creates_unlocks_and_locks_a_real_vault_in_one_shot_threads() {
        let _turno = turno();
        let path = temp_db("completo");
        let mut flow = VaultFlow::new(path, || {});

        // Primer pedido: abre la base dentro del hilo y responde el estado.
        assert!(
            flow.handle(ticket(), PageMessage::VaultStatus)
                .reply
                .is_none()
        );
        match only_reply(wait_poll(&mut flow)) {
            PageReply::VaultStatus { estado, .. } => assert_eq!(estado, VaultState::NoVault),
            other => panic!("respuesta inesperada: {other:?}"),
        }

        // Crear sin hoja: queda abierta.
        flow.handle(
            ticket(),
            PageMessage::VaultCreate {
                maestra: secret("frase maestra de prueba"),
                con_hoja: false,
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        assert_eq!(flow.snapshot.unwrap().state, Estado::Abierta);
        // Con la bóveda abierta hay plazo; bloqueada no lo hay.
        assert!(flow.wait(Instant::now()).is_some());

        // Guardar un elemento y listarlo.
        flow.handle(
            ticket(),
            PageMessage::VaultItemCreate {
                titulo: secret("Correo"),
                origen: secret("https://ejemplo.com"),
                usuario: secret("ana"),
                contrasena: secret("clave-de-ana"),
                notas: secret(""),
                totp: secret(""),
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        flow.handle(ticket(), PageMessage::VaultList);
        let id = match only_reply(wait_poll(&mut flow)) {
            PageReply::VaultList { items } => {
                assert_eq!(items.len(), 1);
                items[0].id
            }
            other => panic!("respuesta inesperada: {other:?}"),
        };

        // Copiar la contraseña: el texto sale para el hilo de interfaz, no para la página.
        flow.handle(
            ticket(),
            PageMessage::VaultCopy {
                id,
                campo: CopyField::Password,
            },
        );
        let polled = wait_poll(&mut flow);
        assert!(polled.replies.is_empty());
        assert_eq!(polled.copies.len(), 1);
        assert_eq!(polled.copies[0].2.as_str(), "clave-de-ana");

        // Bloquear ahora: queda bloqueada y avisa el cambio.
        let handled = flow.handle(ticket(), PageMessage::VaultLock);
        assert!(matches!(handled.reply, Some(PageReply::Done)));
        assert!(handled.locked);
        assert_eq!(flow.snapshot.unwrap().state, Estado::Bloqueada);
        assert!(flow.wait(Instant::now()).is_none());

        // Bloqueada: la lista se niega.
        flow.handle(ticket(), PageMessage::VaultList);
        assert!(matches!(
            only_reply(wait_poll(&mut flow)),
            PageReply::VaultError {
                codigo: VaultErrorCode::Locked,
                ..
            }
        ));

        // Una clave equivocada no abre.
        flow.handle(
            ticket(),
            PageMessage::VaultUnlock {
                maestra: secret("no es esa"),
            },
        );
        assert!(matches!(
            only_reply(wait_poll(&mut flow)),
            PageReply::VaultError {
                codigo: VaultErrorCode::WrongKey,
                ..
            }
        ));
        // La buena abre.
        flow.handle(
            ticket(),
            PageMessage::VaultUnlock {
                maestra: secret("frase maestra de prueba"),
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        assert_eq!(flow.snapshot.unwrap().state, Estado::Abierta);
        assert!(!flow.is_busy());
    }

    #[test]
    fn the_pin_opens_after_a_lock_and_not_after_closing() {
        let _turno = turno();
        let mut flow = VaultFlow::new(temp_db("pin"), || {});
        let ask = |flow: &mut VaultFlow, message| {
            flow.handle(ticket(), message);
            only_reply(wait_poll(flow))
        };
        let master = "frase maestra de prueba";
        ask(
            &mut flow,
            PageMessage::VaultCreate {
                maestra: secret(master),
                con_hoja: false,
            },
        );
        let set = ask(
            &mut flow,
            PageMessage::VaultPinSet {
                maestra: secret(master),
                pin: secret("482913"),
            },
        );
        assert!(matches!(set, PageReply::Done));
        assert!(flow.pin_ready());
        assert!(flow.handle(ticket(), PageMessage::VaultLock).locked);
        assert!(flow.pin_ready());
        let wrong = ask(
            &mut flow,
            PageMessage::VaultUnlockPin {
                pin: secret("482914"),
            },
        );
        match wrong {
            PageReply::VaultError {
                codigo, mensaje, ..
            } => {
                assert_eq!(codigo, VaultErrorCode::WrongPin);
                assert!(mensaje.contains("Quedan 4"));
            }
            other => panic!("respuesta inesperada: {other:?}"),
        }
        let right = ask(
            &mut flow,
            PageMessage::VaultUnlockPin {
                pin: secret("482913"),
            },
        );
        assert!(matches!(right, PageReply::Done));
        // Cerrada del todo, el PIN no sirve hasta abrir con la maestra.
        assert!(flow.handle(ticket(), PageMessage::VaultClose).locked);
        assert!(!flow.pin_ready());
        let gone = ask(
            &mut flow,
            PageMessage::VaultUnlockPin {
                pin: secret("482913"),
            },
        );
        assert!(matches!(
            gone,
            PageReply::VaultError {
                codigo: VaultErrorCode::PinGone,
                ..
            }
        ));
        match ask(&mut flow, PageMessage::VaultStatus) {
            PageReply::VaultStatus {
                pin_puesto,
                pin_listo,
                ..
            } => assert!(pin_puesto && !pin_listo),
            other => panic!("respuesta inesperada: {other:?}"),
        }
    }

    #[test]
    fn a_lock_that_arrives_while_a_job_runs_is_applied_when_it_returns() {
        let _turno = turno();
        let path = temp_db("bloqueo-pendiente");
        let mut flow = VaultFlow::new(path, || {});
        flow.handle(
            ticket(),
            PageMessage::VaultCreate {
                maestra: secret("frase maestra de prueba"),
                con_hoja: false,
            },
        );
        // Con el servicio en el hilo, el bloqueo queda anotado.
        assert!(!flow.lock(MotivoBloqueo::SesionDeWindows));
        let polled = wait_poll(&mut flow);
        // La bóveda se creó y se abrió, y el bloqueo pendiente la cerró enseguida.
        assert!(polled.locked);
        assert_eq!(flow.snapshot.unwrap().state, Estado::Bloqueada);
        assert!(flow.wait(Instant::now()).is_none());
    }

    #[test]
    fn only_the_last_csv_part_gets_a_reply_and_imports_into_the_vault() {
        let _turno = turno();
        let path = temp_db("importar");
        let mut flow = VaultFlow::new(path, || {});
        flow.handle(
            ticket(),
            PageMessage::VaultCreate {
                maestra: secret("frase maestra de prueba"),
                con_hoja: false,
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));

        let csv = "name,url,username,password\r\nCorreo,https://a.com,ana,pw1\r\nSin,,bob,pw2\r\n";
        let (first, second) = csv.split_at(30);
        let handled = flow.handle(
            ticket(),
            PageMessage::VaultImportChunk {
                parte: 0,
                ultima: false,
                texto: secret(first),
                frase: None,
            },
        );
        assert!(handled.reply.is_none() && !flow.is_busy());
        flow.handle(
            ticket(),
            PageMessage::VaultImportChunk {
                parte: 1,
                ultima: true,
                texto: secret(second),
                frase: None,
            },
        );
        match only_reply(wait_poll(&mut flow)) {
            PageReply::VaultImported {
                nuevas,
                repetidas,
                omitidas,
                passkeys,
                sitios,
            } => {
                assert!(passkeys == 0 && sitios.is_empty());
                assert_eq!(nuevas, 1);
                assert_eq!(repetidas, 0);
                assert_eq!(omitidas.len(), 1);
            }
            other => panic!("respuesta inesperada: {other:?}"),
        }
    }

    #[test]
    fn requests_beyond_the_queue_limit_are_refused() {
        let path = temp_db("cola");
        let mut flow = VaultFlow::new(path, || {});
        // Finge un hilo en marcha para que nada salga de la cola.
        flow.running = Some(std::thread::spawn(|| {}));
        for _ in 0..MAX_QUEUE {
            let handled = flow.handle(ticket(), PageMessage::VaultList);
            assert!(handled.reply.is_none());
        }
        let handled = flow.handle(ticket(), PageMessage::VaultList);
        assert!(matches!(
            handled.reply,
            Some(PageReply::VaultError {
                codigo: VaultErrorCode::Internal,
                ..
            })
        ));
        // Apagar el hilo de mentira para soltar la cola sin lanzar nada.
        flow.queue.clear();
        if let Some(handle) = flow.running.take() {
            let _ = handle.join();
        }
    }

    #[test]
    fn a_failed_clipboard_clear_is_retried_a_few_times() {
        let t0 = Instant::now();
        let mut guard = ClipboardGuard::default();
        guard.arm(9, t0 + Duration::from_secs(30));
        let due = t0 + Duration::from_secs(30);
        assert_eq!(guard.take_if_due(due), Some(9));
        // No se pudo vaciar: queda anotado de nuevo para unos segundos después.
        assert!(guard.retry(9, due));
        assert_eq!(guard.remaining(due), Some(CLIPBOARD_RETRY_DELAY));
        // Una copia nueva reinicia la cuenta y no la pisa un reintento viejo.
        guard.arm(10, due + Duration::from_secs(30));
        assert!(!guard.retry(9, due));
        assert_eq!(guard.take(), Some(10));
        // Hay un tope de reintentos.
        let mut guard = ClipboardGuard::default();
        for _ in 0..CLIPBOARD_MAX_RETRIES {
            assert!(guard.retry(1, due));
            assert_eq!(guard.take(), Some(1));
        }
        assert!(!guard.retry(1, due));
        // Solo entonces se avisa a la persona (G11B-16); con una copia nueva anotada, no.
        assert!(guard.gave_up());
        guard.arm(2, due);
        assert!(!guard.gave_up());
    }

    #[test]
    fn a_cold_vault_is_not_open() {
        let flow = VaultFlow::new(temp_db("is-open-frio"), || {});
        assert!(!flow.is_open());
    }

    /// Archivo ficticio con los parámetros de Proton Pass (`pgp_vectores.py`), por el camino entero.
    #[test]
    fn a_proton_export_is_imported_with_its_phrase_and_only_with_it() {
        const FILE: &str = include_str!("../../tn-vault/tests/datos/pgp_exportacion.pgp");
        let _turno = turno();
        let path = temp_db("proton");
        let mut flow = VaultFlow::new(path, || {});
        let send = |flow: &mut VaultFlow, phrase: &str| {
            let handled = flow.handle(
                ticket(),
                PageMessage::VaultImportChunk {
                    parte: 0,
                    ultima: true,
                    texto: secret(FILE),
                    frase: Some(secret(phrase)),
                },
            );
            assert!(handled.reply.is_none());
            only_reply(wait_poll(flow))
        };
        let code = |reply: PageReply| match reply {
            PageReply::VaultError { codigo, .. } => codigo,
            other => panic!("se esperaba un error: {other:?}"),
        };
        // Sin bóveda no se llega a mirar la frase.
        assert_eq!(
            code(send(&mut flow, "frase-ficticia-larga")),
            VaultErrorCode::NoVault
        );
        flow.handle(
            ticket(),
            PageMessage::VaultCreate {
                maestra: secret("frase maestra de prueba"),
                con_hoja: false,
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        assert_eq!(
            code(send(&mut flow, "otra frase")),
            VaultErrorCode::WrongPassphrase
        );
        for (nuevas_esperadas, repetidas_esperadas) in [(6, 0), (0, 6)] {
            match send(&mut flow, "frase-ficticia-larga") {
                PageReply::VaultImported {
                    nuevas,
                    repetidas,
                    omitidas,
                    passkeys,
                    sitios,
                } => {
                    assert_eq!((nuevas, repetidas), (nuevas_esperadas, repetidas_esperadas));
                    let total: u32 = sitios.iter().map(|s| s.cantidad).sum();
                    assert!(passkeys <= nuevas && total == passkeys);
                    use VaultSkipReason as R;
                    let mut motivos: Vec<_> =
                        omitidas.iter().map(|o| (o.motivo, o.cantidad)).collect();
                    motivos.sort_by_key(|(m, _)| format!("{m:?}"));
                    assert_eq!(
                        motivos,
                        [
                            (R::HiddenField, 1),
                            (R::InvalidTotp, 1),
                            (R::OtherKind, 1),
                            (R::Passkey, 1),
                            (R::Trashed, 1),
                        ]
                    );
                }
                other => panic!("{other:?}"),
            }
        }
        flow.lock(MotivoBloqueo::Manual);
        assert_eq!(
            code(send(&mut flow, "frase-ficticia-larga")),
            VaultErrorCode::Locked
        );
    }

    #[test]
    fn the_import_summary_names_first_the_passkeys_that_do_not_belong() {
        let counts = HashMap::from([("a.test".to_owned(), 2), ("z.test".to_owned(), 1)]);
        let foreign = HashSet::from(["z.test".to_owned(), "nadie.test".to_owned()]);
        let sites = passkey_sites(counts, &foreign);
        let seen: Vec<_> = sites
            .iter()
            .map(|s| (s.sitio.as_str(), s.cantidad, s.ajena))
            .collect();
        assert_eq!(seen, [("z.test", 1, true), ("a.test", 2, false)]);
        let many = (0..300).map(|i| (format!("{i}.test"), 1)).collect();
        let sites = passkey_sites(many, &HashSet::from(["299.test".to_owned()]));
        assert_eq!(sites.len(), MAX_PASSKEY_SITES);
        assert!(sites[0].ajena && sites[0].sitio == "299.test");
    }

    #[test]
    fn a_half_sent_csv_is_dropped_on_lock_and_when_its_tab_closes() {
        let path = temp_db("csv-a-medias");
        let mut flow = VaultFlow::new(path, || {});
        let send = |flow: &mut VaultFlow, tab: u64| {
            flow.handle(
                PageTicket {
                    tab,
                    page: tn_pages::InternalPage::Passwords,
                },
                PageMessage::VaultImportChunk {
                    parte: 0,
                    ultima: false,
                    texto: secret("name,url,username,password\r\nA,https://a.com,u,clave"),
                    frase: None,
                },
            );
        };
        send(&mut flow, 4);
        assert!(flow.csv.len() > 0);
        flow.lock(MotivoBloqueo::Manual);
        assert_eq!(flow.csv.len(), 0);
        send(&mut flow, 4);
        // Cerrar otra pestaña no toca lo que está enviando la 4.
        flow.tab_closed(5);
        assert!(flow.csv.len() > 0);
        flow.tab_closed(4);
        assert_eq!(flow.csv.len(), 0);
    }

    #[test]
    fn the_watcher_waits_until_the_vault_state_is_known() {
        let _turno = turno();
        let path = temp_db("vigilar-estado");
        let mut flow = VaultFlow::new(path, || {});
        // Nada ha abierto la base: no se sabe, y no se vigila a ciegas.
        assert_eq!(flow.wants_watch(), None);
        let known = |flow: &mut VaultFlow| {
            assert!(flow.gesture(4, GestureWork::State));
            let polled = wait_poll(flow);
            assert!(matches!(
                polled.gestures.as_slice(),
                [(4, GestureDone::Known)]
            ));
            flow.wants_watch()
        };
        assert_eq!(known(&mut flow), Some(false), "sin bóveda no se vigila");
        assert_eq!(flow.wants_passkeys(), Some(false));
        flow.handle(
            ticket(),
            PageMessage::VaultCreate {
                maestra: secret("frase maestra de prueba"),
                con_hoja: false,
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        assert_eq!(flow.wants_watch(), Some(true));
        assert_eq!(flow.wants_passkeys(), Some(true));
        for (ofrecer, sugerir, passkeys, vigila) in [
            (false, true, true, true),
            (false, false, true, false),
            (true, false, false, true),
        ] {
            flow.handle(
                ticket(),
                PageMessage::VaultPrompts {
                    ofrecer,
                    sugerir,
                    passkeys,
                },
            );
            let _ = wait_poll(&mut flow);
            assert_eq!(flow.wants_watch(), Some(vigila), "{ofrecer} {sugerir}");
            assert_eq!(flow.wants_passkeys(), Some(passkeys));
        }
    }

    #[test]
    fn what_nobody_asked_for_fails_in_silence() {
        let job = |work| Job {
            ticket: ticket(),
            work: Work::Gesture(work),
        };
        assert!(matches!(
            job(GestureWork::State).failed_resp(),
            Resp::Gesture(GestureDone::Known)
        ));
        assert!(matches!(
            job(GestureWork::Suggest {
                origin: "https://a.com".into(),
                passkey: None,
            })
            .failed_resp(),
            Resp::Gesture(GestureDone::Suggestions { .. })
        ));
        // Lo que sí pidió la persona se avisa.
        assert!(matches!(
            job(GestureWork::Never {
                origin: "https://a.com".into()
            })
            .failed_resp(),
            Resp::Gesture(GestureDone::Failed(GestureFail::Internal))
        ));
    }

    #[test]
    fn exporting_neutralizes_formulas_warns_and_round_trips() {
        let _turno = turno();
        let path = temp_db("exportar-formulas");
        let mut flow = VaultFlow::new(path, || {});
        flow.handle(
            ticket(),
            PageMessage::VaultCreate {
                maestra: secret("frase maestra de prueba"),
                con_hoja: false,
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        flow.handle(
            ticket(),
            PageMessage::VaultItemCreate {
                titulo: secret("Trampa"),
                origen: secret("https://ejemplo.com"),
                usuario: secret("=1+1"),
                contrasena: secret("clave-uno"),
                notas: secret(""),
                totp: secret(""),
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        flow.handle(
            ticket(),
            PageMessage::VaultExport {
                maestra: secret("frase maestra de prueba"),
            },
        );
        match only_reply(wait_poll(&mut flow)) {
            PageReply::VaultExported {
                csv,
                filas,
                formulas,
            } => {
                assert_eq!((filas, formulas), (1, true));
                assert!(csv.expose().contains("'=1+1"), "{}", csv.expose());
                assert!(csv.expose().contains("clave-uno"));
            }
            other => panic!("respuesta inesperada: {other:?}"),
        }
    }

    #[test]
    fn changing_the_site_without_retyping_the_password_is_refused() {
        let _turno = turno();
        let path = temp_db("editar-sitio");
        let mut flow = VaultFlow::new(path, || {});
        flow.handle(
            ticket(),
            PageMessage::VaultCreate {
                maestra: secret("frase maestra de prueba"),
                con_hoja: false,
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        flow.handle(
            ticket(),
            PageMessage::VaultItemCreate {
                titulo: secret("Banco"),
                origen: secret("https://banco.com"),
                usuario: secret("ana"),
                contrasena: secret("clave-banco"),
                notas: secret(""),
                totp: secret(""),
            },
        );
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        flow.handle(ticket(), PageMessage::VaultList);
        let id = match only_reply(wait_poll(&mut flow)) {
            PageReply::VaultList { items } => items[0].id,
            other => panic!("respuesta inesperada: {other:?}"),
        };
        let edit = |origen: &str, contrasena: Option<&str>| PageMessage::VaultItemEdit {
            id,
            titulo: secret("Banco"),
            origen: secret(origen),
            usuario: secret("ana"),
            contrasena: contrasena.map(secret),
            notas: secret(""),
            totp: None,
        };
        // Otro sitio y la misma contraseña guardada: se rechaza.
        flow.handle(ticket(), edit("https://otro.example", None));
        assert!(matches!(
            only_reply(wait_poll(&mut flow)),
            PageReply::VaultError {
                codigo: VaultErrorCode::InvalidData,
                ..
            }
        ));
        // El mismo sitio (aunque venga escrito distinto) y otros datos: sigue valiendo.
        flow.handle(ticket(), edit("HTTPS://Banco.com/inicio", None));
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
        // Otro sitio escribiendo de nuevo la contraseña: vale.
        flow.handle(ticket(), edit("https://otro.example", Some("clave-nueva")));
        assert!(matches!(only_reply(wait_poll(&mut flow)), PageReply::Done));
    }
}

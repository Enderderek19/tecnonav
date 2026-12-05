//! Passkeys de la bóveda en las páginas (G14).
//!
//! Quién hace qué:
//!
//! - La bóveda solo guarda claves. Firmar, comprobar que el sitio puede usar ese `rpId` y armar las
//!   respuestas lo hace el motor, con su autenticador virtual (dominio `WebAuthn` de CDP). Aquí no
//!   hay criptografía ni se decide qué sitio es cuál.
//! - El autenticador está puesto solo mientras dura un pedido que la persona aceptó en la interfaz
//!   nativa, con UNA clave dentro para entrar. Para crear, las del mismo sitio van con una clave de
//!   relleno: el motor solo mira sus identificadores (lista de excluidas). Al usarse se vacía; al
//!   terminar, al cambiar de documento o al llegar otro pedido se quita, y la aplicación lo quita si
//!   la página no lo usa. Sin pedido aceptado, el motor se porta como siempre (Windows Hello, llave
//!   física).
//! - `passkeys.js` envuelve `navigator.credentials` en el documento principal de las páginas
//!   seguras y pregunta por `chrome.webview.postMessage`. Corre en el mundo de la página, así que
//!   la página puede fingir esos mensajes: lo más que logra es que salga la pregunta nativa, lo
//!   mismo que logra llamando a `navigator.credentials`.
//! - El origen sale de `Source` del aviso del motor, nunca del mensaje. Los mensajes se analizan con
//!   claves exactas y topes, y no pasan por el puente de las páginas internas.
//! - A todo pedido se le responde, aunque las passkeys estén apagadas: el gancho de un documento ya
//!   cargado sigue vivo y sin respuesta la página quedaría esperando.
//! - Las claves privadas viajan en `Zeroizing`. Límite conocido: las cadenas COM y las del motor no
//!   se pueden borrar desde aquí, y mientras el autenticador está puesto los marcos de la pestaña
//!   que el motor deje usar ese `rpId` también podrían usarlo. Es una firma, salvo que dos marcos
//!   la pidan a la vez: el vaciado sale después del aviso del motor.

use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
    time::{Duration, Instant},
};

use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::ICoreWebView2,
};
use windows::core::HSTRING;
use zeroize::{Zeroize, Zeroizing};

use super::{DevToolsSubscription, Result, Shared, devtools_call, devtools_subscribe};
use crate::fill::{Json, is_secure_origin, parse_json, push_json_string};

// ---------------------------------------------------------------------------------------------
// Tipos públicos
// ---------------------------------------------------------------------------------------------

/// Una passkey para el motor. Los identificadores y la clave van en base64 estándar. `Debug` no
/// muestra nada.
pub struct PasskeyKey {
    pub id: String,
    pub rp_id: String,
    /// Clave privada PKCS#8.
    pub key: Zeroizing<String>,
    /// Identificador de la cuenta en el sitio; vacío si no tiene.
    pub user_id: String,
    pub user: String,
    /// Nombre para mostrar (solo al crear).
    pub name: String,
    /// Contador con el que se carga; -1 pide cero siempre.
    pub counter: i64,
}

impl fmt::Debug for PasskeyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PasskeyKey(..)")
    }
}

/// Lo que piden las páginas. `Debug` no muestra contenido.
pub enum PasskeyEvent {
    /// La página quiere entrar con una passkey.
    Use {
        id: u32,
        /// Origen del documento, según el motor.
        origin: String,
        rp_id: String,
        /// Passkeys que el sitio acepta, en base64; vacía: cualquiera del sitio.
        allow: Vec<String>,
        /// Espera en el campo de acceso, sin diálogo (autocompletado).
        conditional: bool,
    },
    /// La página quiere crear una passkey.
    Create {
        id: u32,
        origin: String,
        rp_id: String,
        user: String,
    },
    /// El motor creó la passkey del pedido: falta guardarla y responder con
    /// [`crate::WebView::passkey_saved`].
    Created { id: u32, key: PasskeyKey },
    /// La página se arrepintió de ese pedido, o ya terminó.
    Ended { id: u32 },
    /// Documento nuevo: ningún pedido anterior sigue vivo.
    Gone,
}

impl fmt::Debug for PasskeyEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Use { .. } => "PasskeyEvent::Use",
            Self::Create { .. } => "PasskeyEvent::Create",
            Self::Created { .. } => "PasskeyEvent::Created",
            Self::Ended { .. } => "PasskeyEvent::Ended",
            Self::Gone => "PasskeyEvent::Gone",
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Constantes
// ---------------------------------------------------------------------------------------------

const SCRIPT: &str = include_str!("passkeys.js");
const INTERNAL_MARK: &str = "@INTERNO@";

/// Mensaje de la página: 64 identificadores de 1023 bytes en base64 caben de sobra.
const MAX_MESSAGE_BYTES: usize = 128 * 1024;
const MAX_ALLOW: usize = 64;
/// Base64 de 1023 bytes.
const MAX_ID_CHARS: usize = 1364;
const MAX_USER_BYTES: usize = 512;
const MAX_RP_BYTES: usize = 253;
/// Aviso del motor con una passkey creada.
const MAX_EVENT_BYTES: usize = 32 * 1024;
/// Pedidos abiertos a la vez en un documento; a los demás se les deja pasar.
const MAX_OPEN: usize = 8;
/// Pedidos por segundo de una vista; a los demás se les deja pasar sin preguntar.
const MAX_ASKS_PER_SECOND: u32 = 10;
/// Mensajes por segundo de una vista; los demás ni se leen. Solo llega ahí una página que inunda.
const MAX_MESSAGES_PER_SECOND: u32 = 60;

/// Plataforma, con verificación de la persona (la hizo la bóveda al abrirse o al aceptar) y marcada
/// como copiada: la bóveda se respalda.
const AUTHENTICATOR: &str = r#"{"options":{"protocol":"ctap2","ctap2Version":"ctap2_1","transport":"internal","hasResidentKey":true,"hasUserVerification":true,"isUserVerified":true,"automaticPresenceSimulation":true,"defaultBackupEligibility":true,"defaultBackupState":true}}"#;

/// Clave (PKCS#8, Ed25519) con la que se le muestran al motor las passkeys que el sitio ya tiene
/// cuando crea otra. No protege nada: ningún sitio la conoce, así que su firma no vale en ninguno.
const FILLER_KEY: &str = "MC4CAQAwBQYDK2VwBCIEIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcH";

// ---------------------------------------------------------------------------------------------
// Análisis (lógica pura)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
enum Message {
    Use {
        id: u32,
        rp_id: String,
        allow: Vec<String>,
        conditional: bool,
    },
    Create {
        id: u32,
        rp_id: String,
        user: String,
    },
    End {
        id: u32,
    },
}

/// Exactamente estas claves, sin repetir.
fn exact_keys(json: &Json, wanted: &[&str]) -> bool {
    match json {
        Json::Obj(fields) => {
            fields.len() == wanted.len()
                && wanted
                    .iter()
                    .all(|key| fields.iter().any(|(name, _)| name == key))
        }
        _ => false,
    }
}

fn valid_rp(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_RP_BYTES
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}

fn valid_base64(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

fn message_id(json: &Json) -> Option<u32> {
    let id = u32::try_from(json.get("i")?.as_i64()?).ok()?;
    (id != 0 && json.get("tnpk")?.as_i64()? == 1).then_some(id)
}

/// Analiza un mensaje del gancho. `None` si no lo es o trae algo raro.
fn parse_message(text: &str) -> Option<Message> {
    if text.len() > MAX_MESSAGE_BYTES || !text.contains("\"tnpk\"") {
        return None;
    }
    let json = parse_json(text)?;
    let id = message_id(&json)?;
    match json.get("t")?.as_str()? {
        "g" if exact_keys(&json, &["tnpk", "t", "i", "rp", "ids", "c"]) => {
            let Json::Arr(ids) = json.get("ids")? else {
                return None;
            };
            if ids.len() > MAX_ALLOW {
                return None;
            }
            let allow: Option<Vec<String>> = ids
                .iter()
                .map(|id| {
                    id.as_str()
                        .filter(|id| valid_base64(id, MAX_ID_CHARS))
                        .map(str::to_owned)
                })
                .collect();
            Some(Message::Use {
                id,
                rp_id: rp_of(&json)?,
                allow: allow?,
                conditional: json.get("c")?.as_bool()?,
            })
        }
        "c" if exact_keys(&json, &["tnpk", "t", "i", "rp", "u"]) => {
            let user = json.get("u")?.as_str()?;
            (user.len() <= MAX_USER_BYTES && !user.chars().any(char::is_control)).then_some(())?;
            Some(Message::Create {
                id,
                rp_id: rp_of(&json)?,
                user: user.to_owned(),
            })
        }
        "x" if exact_keys(&json, &["tnpk", "t", "i"]) => Some(Message::End { id }),
        _ => None,
    }
}

fn rp_of(json: &Json) -> Option<String> {
    let rp = json.get("rp")?.as_str()?;
    valid_rp(rp).then(|| rp.to_owned())
}

/// Número de un mensaje que no se entendió, para poder responder que siga sin la bóveda.
fn id_of_unknown(text: &str) -> Option<u32> {
    if text.len() > MAX_MESSAGE_BYTES || !text.contains("\"tnpk\"") {
        return None;
    }
    message_id(&parse_json(text)?)
}

/// Origen de una dirección completa (`Source`), solo `https` o `http://localhost`: lo que el motor
/// deja usar con WebAuthn.
fn origin_of(source: &str) -> Option<String> {
    let start = source.find("://")? + 3;
    let rest = source.get(start..)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = source.get(..start + end)?.to_ascii_lowercase();
    let host = origin.get(start..)?.split(':').next()?;
    let https = origin.starts_with("https://");
    (is_secure_origin(&origin) && (https || host == "localhost")).then_some(origin)
}

/// Identificador del autenticador: lo da el motor y vuelve dentro de un JSON.
fn authenticator_id(response: &str) -> Option<String> {
    let json = parse_json(response)?;
    let id = json.get("authenticatorId")?.as_str()?;
    let good = !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    good.then(|| id.to_owned())
}

/// La passkey `id` para que el motor la reconozca, sin poder firmar por ella. Sin cuenta: no se
/// puede descubrir.
fn filler(id: String, rp_id: &str) -> PasskeyKey {
    PasskeyKey {
        id,
        rp_id: rp_id.to_owned(),
        key: Zeroizing::new(FILLER_KEY.to_owned()),
        user_id: String::new(),
        user: String::new(),
        name: String::new(),
        counter: 0,
    }
}

fn add_credential_params(authenticator: &str, key: &PasskeyKey) -> Zeroizing<String> {
    // Capacidad de sobra: sin reasignaciones que dejen copias de la clave.
    let room = key.id.len() + key.key.len() + key.user_id.len() + 6 * key.user.len();
    let mut out = Zeroizing::new(String::with_capacity(room + key.rp_id.len() + 512));
    out.push_str("{\"authenticatorId\":");
    push_json_string(&mut out, authenticator);
    out.push_str(",\"credential\":{\"credentialId\":");
    push_json_string(&mut out, &key.id);
    // El motor exige cuenta para una clave descubrible.
    let resident = !key.user_id.is_empty();
    out.push_str(if resident {
        ",\"isResidentCredential\":true,\"rpId\":"
    } else {
        ",\"isResidentCredential\":false,\"rpId\":"
    });
    push_json_string(&mut out, &key.rp_id);
    out.push_str(",\"privateKey\":");
    push_json_string(&mut out, &key.key);
    if resident {
        out.push_str(",\"userHandle\":");
        push_json_string(&mut out, &key.user_id);
    }
    out.push_str(",\"userName\":");
    push_json_string(&mut out, &key.user);
    out.push_str(&format!(",\"signCount\":{}", key.counter));
    out.push_str(",\"backupEligibility\":true,\"backupState\":true}}");
    out
}

/// Passkey de un aviso `WebAuthn.credentialAdded` del autenticador `authenticator`.
fn parse_created(json: &Json, authenticator: &str) -> Option<PasskeyKey> {
    if json.get("authenticatorId")?.as_str()? != authenticator {
        return None;
    }
    let credential = json.get("credential")?;
    let text = |key: &str| credential.get(key).and_then(Json::as_str).unwrap_or("");
    let base64 = |key: &str, max: usize| {
        let value = text(key);
        valid_base64(value, max).then(|| value.to_owned())
    };
    let short = |key: &str| text(key).chars().take(256).collect::<String>();
    Some(PasskeyKey {
        id: base64("credentialId", MAX_ID_CHARS)?,
        rp_id: Some(text("rpId")).filter(|rp| valid_rp(rp))?.to_owned(),
        key: Zeroizing::new(base64("privateKey", 8192)?),
        user_id: base64("userHandle", 128).unwrap_or_default(),
        user: short("userName"),
        name: short("userDisplayName"),
        counter: credential
            .get("signCount")
            .and_then(Json::as_i64)
            .unwrap_or(0),
    })
}

// ---------------------------------------------------------------------------------------------
// Estado
// ---------------------------------------------------------------------------------------------

type Handler = Rc<RefCell<dyn FnMut(PasskeyEvent)>>;

/// Qué se armó para un pedido.
struct Armed {
    id: u32,
    create: bool,
    /// Identificador del autenticador, cuando el motor ya lo dio.
    authenticator: Option<String>,
    /// La página ya recibió el «siga».
    told: bool,
    /// Ya se usó o ya creó: no vale para nada más.
    spent: bool,
}

impl Armed {
    /// ¿Es de este autenticador el aviso del motor?
    fn is_of(&self, json: &Json) -> bool {
        self.authenticator.is_some()
            && json.get("authenticatorId").and_then(Json::as_str) == self.authenticator.as_deref()
    }

    /// Lo que hay que decirle a la página si se le quita ahora, para que no quede esperando. No es
    /// «siga sin la bóveda»: ese pedido podría caer en el autenticador de otro.
    fn farewell(&self) -> Option<&'static str> {
        if !self.told {
            Some("no")
        } else if self.create && !self.spent {
            Some("lost")
        } else {
            None
        }
    }
}

/// Un pedido abierto.
struct Open {
    id: u32,
    rp_id: String,
    create: bool,
}

/// Estado de las passkeys de una vista (dentro de `Shared`).
#[derive(Default)]
pub(crate) struct Passkeys {
    handler: RefCell<Option<Handler>>,
    /// Identificador del guion registrado.
    script: RefCell<Option<String>>,
    /// Sube al encender o apagar: un registro que termina tarde se retira.
    generation: Cell<u64>,
    subs: RefCell<Vec<DevToolsSubscription>>,
    /// Pedidos del documento actual sin terminar.
    open: RefCell<Vec<Open>>,
    armed: RefCell<Option<Armed>>,
    /// Sube al armar y al desarmar: una respuesta vieja del motor se abandona.
    turn: Cell<u64>,
    second: Cell<Option<Instant>>,
    messages: Cell<u32>,
    asks: Cell<u32>,
}

impl Passkeys {
    /// Suelta todo sin tocar el motor (cierre de la vista).
    pub(crate) fn clear(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.turn.set(self.turn.get().wrapping_add(1));
        self.handler.borrow_mut().take();
        self.script.borrow_mut().take();
        self.open.borrow_mut().clear();
        self.armed.borrow_mut().take();
        let subs = std::mem::take(&mut *self.subs.borrow_mut());
        drop(subs);
    }

    /// ¿Se lee otro mensaje en este segundo?
    fn admits_message(&self, now: Instant) -> bool {
        let same = self
            .second
            .get()
            .is_some_and(|start| now.saturating_duration_since(start) < Duration::from_secs(1));
        if !same {
            self.second.set(Some(now));
            self.messages.set(0);
            self.asks.set(0);
        }
        let messages = self.messages.get().saturating_add(1);
        self.messages.set(messages);
        messages <= MAX_MESSAGES_PER_SECOND
    }

    /// ¿Cabe otro pedido en este segundo?
    fn admits_ask(&self) -> bool {
        let asks = self.asks.get().saturating_add(1);
        self.asks.set(asks);
        asks <= MAX_ASKS_PER_SECOND
    }

    fn is_open(&self, id: u32) -> bool {
        self.open.borrow().iter().any(|open| open.id == id)
    }

    fn close(&self, id: u32) -> bool {
        let mut open = self.open.borrow_mut();
        let before = open.len();
        open.retain(|known| known.id != id);
        open.len() != before
    }

    /// ¿Van estas claves con lo que pidió ese pedido? El número lo pone la página: si otro
    /// documento lo repite, lo que la persona aceptó para el anterior no le sirve.
    fn matches(&self, id: u32, create: bool, rp_id: &str) -> bool {
        self.open
            .borrow()
            .iter()
            .any(|open| open.id == id && open.create == create && open.rp_id == rp_id)
    }

    /// ¿Sigue armado para el mismo pedido y turno?
    fn is_turn(&self, turn: u64) -> bool {
        self.turn.get() == turn && self.armed.borrow().is_some()
    }

    fn emit(&self, event: PasskeyEvent) {
        let handler = self.handler.borrow().clone();
        if let Some(handler) = handler
            && let Ok(mut handler) = handler.try_borrow_mut()
        {
            handler(event);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Encender y apagar
// ---------------------------------------------------------------------------------------------

/// Enciende el gancho: en cada documento nuevo y en el que ya está cargado. Repetirlo solo cambia
/// el manejador.
pub(crate) fn enable(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    handler: impl FnMut(PasskeyEvent) + 'static,
) -> Result<()> {
    let passkeys = &shared.passkeys;
    let was_on = passkeys
        .handler
        .borrow_mut()
        .replace(Rc::new(RefCell::new(handler)))
        .is_some();
    if was_on {
        return Ok(());
    }
    let generation = passkeys.generation.get().wrapping_add(1);
    passkeys.generation.set(generation);
    let internal = shared.internal_origin.borrow().clone().unwrap_or_default();
    let script = HSTRING::from(SCRIPT.replace(INTERNAL_MARK, internal.trim_end_matches('/')));
    let weak = Rc::downgrade(shared);
    let c = core.clone();
    let added =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id| {
            if result.is_err() {
                log::warn!("passkeys: el motor no registró el gancho");
                return Ok(());
            }
            match weak.upgrade() {
                Some(shared) if shared.passkeys.generation.get() == generation => {
                    *shared.passkeys.script.borrow_mut() = Some(id);
                }
                // Se apagó mientras tanto.
                _ => remove_script(&c, &id),
            }
            Ok(())
        }));
    // SAFETY: interfaz COM y manejador válidos en su hilo; la cadena vive durante la llamada.
    unsafe { core.AddScriptToExecuteOnDocumentCreated(&script, &added) }?;
    let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
    // SAFETY: igual que arriba.
    unsafe { core.ExecuteScript(&script, &done) }?;
    Ok(())
}

fn remove_script(core: &ICoreWebView2, id: &str) {
    // SAFETY: interfaz COM válida en su hilo; la cadena vive durante la llamada.
    let _ = unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id)) };
}

/// Apaga el gancho. A los pedidos abiertos se les deja pasar; el gancho de un documento ya cargado
/// sigue y recibe la misma respuesta.
pub(crate) fn disable(core: &ICoreWebView2, shared: &Rc<Shared>) {
    let passkeys = &shared.passkeys;
    if passkeys.handler.borrow_mut().take().is_none() {
        return;
    }
    passkeys
        .generation
        .set(passkeys.generation.get().wrapping_add(1));
    let script = passkeys.script.borrow_mut().take();
    if let Some(id) = script {
        remove_script(core, &id);
    }
    release(core, shared);
    let subs = std::mem::take(&mut *passkeys.subs.borrow_mut());
    drop(subs);
    let open = std::mem::take(&mut *passkeys.open.borrow_mut());
    for ask in open {
        reply(core, ask.id, "pass");
    }
}

// ---------------------------------------------------------------------------------------------
// Mensajes de la página
// ---------------------------------------------------------------------------------------------

/// ¿Puede ser para aquí un mensaje de `source`? Se pregunta antes de leerlo.
pub(crate) fn wants(shared: &Shared, source: &str) -> bool {
    origin_of(source).is_some_and(|origin| !crate::cert::blocked(shared, &origin))
        && shared.passkeys.admits_message(Instant::now())
}

/// Atiende un mensaje de una página. `false` si no es del gancho.
pub(crate) fn on_message(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    source: &str,
    text: &str,
) -> bool {
    let Some(message) = parse_message(text) else {
        return match id_of_unknown(text) {
            Some(id) => {
                reply(core, id, "pass");
                true
            }
            None => false,
        };
    };
    let passkeys = &shared.passkeys;
    let Some(origin) = origin_of(source) else {
        return true;
    };
    let id = match &message {
        Message::Use { id, .. } | Message::Create { id, .. } => *id,
        Message::End { id } => {
            let known = passkeys.close(*id);
            let armed = passkeys
                .armed
                .borrow()
                .as_ref()
                .is_some_and(|armed| armed.id == *id);
            if armed {
                disarm(core, shared);
            }
            if known {
                passkeys.emit(PasskeyEvent::Ended { id: *id });
            }
            return true;
        }
    };
    let off = passkeys.handler.borrow().is_none();
    let full = passkeys.open.borrow().len() >= MAX_OPEN;
    // Lo armado para otro pedido ya no va: si no, el «siga sin la bóveda» caería en el
    // autenticador virtual y no en Windows.
    disarm(core, shared);
    if off || full || passkeys.is_open(id) || !passkeys.admits_ask() {
        reply(core, id, "pass");
        return true;
    }
    let (rp_id, create) = match &message {
        Message::Use { rp_id, .. } => (rp_id.clone(), false),
        Message::Create { rp_id, .. } => (rp_id.clone(), true),
        Message::End { .. } => return true,
    };
    passkeys.open.borrow_mut().push(Open { id, rp_id, create });
    passkeys.emit(match message {
        Message::Use {
            rp_id,
            allow,
            conditional,
            ..
        } => PasskeyEvent::Use {
            id,
            origin,
            rp_id,
            allow,
            conditional,
        },
        Message::Create { rp_id, user, .. } => PasskeyEvent::Create {
            id,
            origin,
            rp_id,
            user,
        },
        Message::End { .. } => return true,
    });
    true
}

fn reply(core: &ICoreWebView2, id: u32, word: &str) {
    let json = format!("{{\"tnpk\":{id},\"r\":\"{word}\"}}");
    // Nada secreto: si el documento cambió, al nuevo le llega un número que no conoce.
    // SAFETY: interfaz COM válida usada en su hilo; la cadena vive durante la llamada.
    let sent = unsafe { core.PostWebMessageAsJson(&HSTRING::from(json)) };
    if sent.is_err() {
        log::warn!("passkeys: no se pudo responder a la página");
    }
}

/// Hay documento nuevo: nada de lo anterior vale.
pub(crate) fn new_document(core: &ICoreWebView2, shared: &Rc<Shared>) {
    let passkeys = &shared.passkeys;
    let had = !std::mem::take(&mut *passkeys.open.borrow_mut()).is_empty();
    disarm(core, shared);
    if had {
        passkeys.emit(PasskeyEvent::Gone);
    }
}

// ---------------------------------------------------------------------------------------------
// Respuestas de la aplicación
// ---------------------------------------------------------------------------------------------

/// Deja seguir a la página sin la bóveda (`allow`) o le dice que la persona no quiso.
pub(crate) fn answer(core: &ICoreWebView2, shared: &Shared, id: u32, allow: bool) {
    if shared.passkeys.close(id) {
        reply(core, id, if allow { "pass" } else { "no" });
    }
}

/// La passkey creada quedó guardada (o no).
pub(crate) fn saved(core: &ICoreWebView2, shared: &Shared, id: u32, ok: bool) {
    if shared.passkeys.is_open(id) {
        reply(core, id, if ok { "saved" } else { "lost" });
    }
}

/// Entra con `key`.
pub(crate) fn arm_use(core: &ICoreWebView2, shared: &Rc<Shared>, id: u32, key: PasskeyKey) {
    let rp_id = key.rp_id.clone();
    arm(core, shared, id, false, &rp_id, vec![key]);
}

/// Crea una passkey de `rp_id`. `known`: identificadores de las que ya hay.
pub(crate) fn arm_create(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    id: u32,
    rp_id: &str,
    known: Vec<String>,
) {
    let keys = known.into_iter().map(|id| filler(id, rp_id)).collect();
    arm(core, shared, id, true, rp_id, keys);
}

/// Arma el autenticador con `keys` para el pedido `id` y le dice a la página que siga. Si el motor
/// falla, la página sigue sin la bóveda.
fn arm(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    id: u32,
    create: bool,
    rp_id: &str,
    keys: Vec<PasskeyKey>,
) {
    let passkeys = &shared.passkeys;
    if !passkeys.is_open(id) {
        return;
    }
    disarm(core, shared);
    if !passkeys.matches(id, create, rp_id) {
        log::warn!("passkeys: la clave no es de lo que pidió la página");
        return give_up(core, shared, id);
    }
    if let Err(err) = subscribe(core, shared) {
        log::warn!("passkeys: sin avisos del motor: {err}");
        return give_up(core, shared, id);
    }
    let turn = passkeys.turn.get().wrapping_add(1);
    passkeys.turn.set(turn);
    *passkeys.armed.borrow_mut() = Some(Armed {
        id,
        create,
        authenticator: None,
        told: false,
        spent: false,
    });
    let weak = Rc::downgrade(shared);
    let c = core.clone();
    // Los pedidos al motor se atienden en orden: no hace falta esperar al primero.
    let sent = devtools_call(core, "WebAuthn.enable", "{}", |_| {}).and_then(|()| {
        devtools_call(
            core,
            "WebAuthn.addVirtualAuthenticator",
            AUTHENTICATOR,
            move |response| {
                let Some(shared) = weak.upgrade() else { return };
                if !shared.passkeys.is_turn(turn) {
                    return;
                }
                let Some(authenticator) = response.ok().and_then(|text| authenticator_id(&text))
                else {
                    return give_up(&c, &shared, id);
                };
                if let Some(armed) = shared.passkeys.armed.borrow_mut().as_mut() {
                    armed.authenticator = Some(authenticator.clone());
                }
                load(&c, &shared, id, turn, &authenticator, keys);
            },
        )
    });
    if sent.is_err() {
        give_up(core, shared, id);
    }
}

/// Carga las claves y, con la última, le dice a la página que siga.
fn load(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    id: u32,
    turn: u64,
    authenticator: &str,
    keys: Vec<PasskeyKey>,
) {
    let total = keys.len();
    if total == 0 {
        return tell(core, shared, id);
    }
    // Para entrar, la clave elegida tiene que cargar; para crear, las del sitio solo sirven para
    // reconocer las excluidas y una dañada no impide seguir.
    let loaded = Rc::new(Cell::new(0usize));
    let failed = Rc::new(Cell::new(false));
    for key in keys {
        let params = add_credential_params(authenticator, &key);
        drop(key);
        let weak = Rc::downgrade(shared);
        let c = core.clone();
        let (count, bad) = (loaded.clone(), failed.clone());
        let sent = devtools_call(core, "WebAuthn.addCredential", &params, move |result| {
            let Some(shared) = weak.upgrade() else { return };
            if !shared.passkeys.is_turn(turn) {
                return;
            }
            count.set(count.get() + 1);
            bad.set(bad.get() | result.is_err());
            if count.get() < total {
                return;
            }
            let create = shared
                .passkeys
                .armed
                .borrow()
                .as_ref()
                .is_some_and(|armed| armed.create);
            if bad.get() && !create {
                log::warn!("passkeys: el motor no aceptó la clave");
                give_up(&c, &shared, id);
            } else {
                tell(&c, &shared, id);
            }
        });
        if sent.is_err() {
            return give_up(core, shared, id);
        }
    }
}

/// Ya está todo puesto: la página sigue.
fn tell(core: &ICoreWebView2, shared: &Shared, id: u32) {
    if let Some(armed) = shared.passkeys.armed.borrow_mut().as_mut() {
        armed.told = true;
    }
    reply(core, id, "go");
}

/// No se pudo: la página sigue sin la bóveda.
fn give_up(core: &ICoreWebView2, shared: &Shared, id: u32) {
    release(core, shared);
    dismiss(core, shared, id, "pass");
}

/// Cierra un pedido con una última palabra.
fn dismiss(core: &ICoreWebView2, shared: &Shared, id: u32, word: &str) {
    if shared.passkeys.close(id) {
        reply(core, id, word);
        shared.passkeys.emit(PasskeyEvent::Ended { id });
    }
}

/// Quita el autenticador, si está puesto, y dice qué había. No le responde a nadie.
fn release(core: &ICoreWebView2, shared: &Shared) -> Option<Armed> {
    let passkeys = &shared.passkeys;
    let armed = passkeys.armed.borrow_mut().take()?;
    passkeys.turn.set(passkeys.turn.get().wrapping_add(1));
    if devtools_call(core, "WebAuthn.disable", "{}", |_| {}).is_err() {
        log::warn!("passkeys: no se pudo quitar el autenticador");
    }
    Some(armed)
}

/// Quita el autenticador, si está puesto. El pedido que se queda sin él recibe su respuesta.
pub(crate) fn disarm(core: &ICoreWebView2, shared: &Shared) {
    if let Some(armed) = release(core, shared)
        && let Some(word) = armed.farewell()
    {
        dismiss(core, shared, armed.id, word);
    }
}

/// Lo mismo, solo si la página todavía no lo usó: lo usado se quita cuando ella termina.
pub(crate) fn disarm_unused(core: &ICoreWebView2, shared: &Shared) {
    let unused = (shared.passkeys.armed.borrow().as_ref()).is_some_and(|armed| !armed.spent);
    if unused {
        disarm(core, shared);
    }
}

/// Las dos suscripciones, una sola vez. Ganchos débiles: no sostienen la vista.
fn subscribe(core: &ICoreWebView2, shared: &Rc<Shared>) -> Result<()> {
    if !shared.passkeys.subs.borrow().is_empty() {
        return Ok(());
    }
    let mut subs = Vec::with_capacity(2);
    for (event, created) in [
        ("WebAuthn.credentialAdded", true),
        ("WebAuthn.credentialAsserted", false),
    ] {
        let weak = Rc::downgrade(shared);
        let c = core.clone();
        subs.push(devtools_subscribe(core, event, move |mut text| {
            let parsed = weak
                .upgrade()
                .filter(|_| text.len() <= MAX_EVENT_BYTES)
                .and_then(|shared| Some((shared, parse_json(&text)?)));
            text.zeroize();
            if let Some((shared, mut json)) = parsed {
                on_engine(&c, &shared, &json, created);
                json.zeroize_strings();
            }
        })?);
    }
    *shared.passkeys.subs.borrow_mut() = subs;
    Ok(())
}

/// El autenticador firmó o creó. Se vacía de una vez: la respuesta ya está en camino y no necesita
/// la clave. Quitarlo del todo espera a que la página termine, para no cortar esa respuesta.
fn on_engine(core: &ICoreWebView2, shared: &Rc<Shared>, json: &Json, created: bool) {
    // Firmar con lo que se armó para crear, o al revés, no es lo que la persona aceptó.
    let other_use = (shared.passkeys.armed.borrow().as_ref())
        .is_some_and(|armed| armed.create != created && armed.is_of(json));
    if other_use {
        log::warn!("passkeys: la página hizo otra cosa con lo aceptado; se quita");
        if let Some(armed) = release(core, shared) {
            dismiss(core, shared, armed.id, "lost");
        }
        return;
    }
    let (id, key, params) = {
        let mut slot = shared.passkeys.armed.borrow_mut();
        let Some(armed) = slot.as_mut().filter(|armed| !armed.spent) else {
            return;
        };
        if !armed.is_of(json) {
            return;
        }
        let Some(authenticator) = armed.authenticator.as_deref() else {
            return;
        };
        let key = if created {
            match parse_created(json, authenticator) {
                Some(key) => Some(key),
                None => return,
            }
        } else {
            None
        };
        let params = format!("{{\"authenticatorId\":\"{authenticator}\"}}");
        armed.spent = true;
        (armed.id, key, params)
    };
    if devtools_call(core, "WebAuthn.clearCredentials", &params, |_| {}).is_err() {
        disarm(core, shared);
    }
    if let Some(key) = key {
        shared.passkeys.emit(PasskeyEvent::Created { id, key });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_messages_of_the_hook_are_read() {
        assert_eq!(
            parse_message(
                r#"{"t":"g","rp":"a.test","c":false,"ids":["AAEC","//+="],"tnpk":1,"i":7}"#
            ),
            Some(Message::Use {
                id: 7,
                rp_id: "a.test".to_owned(),
                allow: vec!["AAEC".to_owned(), "//+=".to_owned()],
                conditional: false,
            })
        );
        assert_eq!(
            parse_message(r#"{"t":"c","rp":"a.test","u":"ana","tnpk":1,"i":4294967295}"#),
            Some(Message::Create {
                id: u32::MAX,
                rp_id: "a.test".to_owned(),
                user: "ana".to_owned(),
            })
        );
        assert_eq!(
            parse_message(r#"{"tnpk":1,"t":"x","i":3}"#),
            Some(Message::End { id: 3 })
        );
    }

    #[test]
    fn anything_else_is_not_a_message() {
        let big = format!(
            r#"{{"t":"c","rp":"a.test","u":"{}","tnpk":1,"i":1}}"#,
            "x".repeat(MAX_USER_BYTES + 1)
        );
        let many = format!(
            r#"{{"t":"g","rp":"a.test","c":false,"ids":[{}],"tnpk":1,"i":1}}"#,
            vec!["\"AA==\""; MAX_ALLOW + 1].join(",")
        );
        for text in [
            "",
            "null",
            "\"tnpk\"",
            r#"{"tipo":"boveda-estado"}"#,
            // Sin número, con cero, con otro tipo.
            r#"{"tnpk":1,"t":"x"}"#,
            r#"{"tnpk":1,"t":"x","i":0}"#,
            r#"{"tnpk":1,"t":"x","i":-1}"#,
            r#"{"tnpk":1,"t":"x","i":"1"}"#,
            r#"{"tnpk":2,"t":"x","i":1}"#,
            // Claves de más, de menos o repetidas.
            r#"{"tnpk":1,"t":"x","i":1,"u":"a"}"#,
            r#"{"tnpk":1,"t":"c","i":1,"rp":"a.test"}"#,
            r#"{"tnpk":1,"t":"x","i":1,"i":2}"#,
            // Sitios que no lo son.
            r#"{"tnpk":1,"t":"c","i":1,"rp":"","u":"a"}"#,
            r#"{"tnpk":1,"t":"c","i":1,"rp":"A.test","u":"a"}"#,
            r#"{"tnpk":1,"t":"c","i":1,"rp":"a.test/x","u":"a"}"#,
            // Identificadores que no son base64, vacíos o de otro tipo.
            r#"{"t":"g","rp":"a.test","c":false,"ids":[""],"tnpk":1,"i":1}"#,
            r#"{"t":"g","rp":"a.test","c":false,"ids":["a\"b"],"tnpk":1,"i":1}"#,
            r#"{"t":"g","rp":"a.test","c":false,"ids":[1],"tnpk":1,"i":1}"#,
            r#"{"t":"g","rp":"a.test","c":"no","ids":[],"tnpk":1,"i":1}"#,
            r#"{"t":"g","rp":"a.test","c":false,"ids":{},"tnpk":1,"i":1}"#,
            &big,
            &many,
        ] {
            assert_eq!(parse_message(text), None, "{}", &text[..text.len().min(80)]);
        }
        // De lo que tiene número se sabe a quién responderle.
        assert_eq!(id_of_unknown(&big), Some(1));
        assert_eq!(id_of_unknown(r#"{"i":1}"#), None);
        assert_eq!(id_of_unknown(r#"{"tnpk":1,"i":0}"#), None);
    }

    #[test]
    fn only_https_and_localhost_documents_count() {
        assert_eq!(
            origin_of("https://a.test/x?y#z").as_deref(),
            Some("https://a.test")
        );
        assert_eq!(
            origin_of("https://a.test:8443").as_deref(),
            Some("https://a.test:8443")
        );
        assert_eq!(
            origin_of("http://localhost:8123/").as_deref(),
            Some("http://localhost:8123")
        );
        for source in [
            "",
            "about:blank",
            "http://a.test/",
            "http://192.168.1.4/",
            "http://equipo.local/",
            "file:///C:/a.html",
            "https://u@a.test/",
            "data:text/html,https://a.test/",
            "blob:https://a.test/1",
        ] {
            assert_eq!(origin_of(source), None, "{source}");
        }
    }

    fn key() -> PasskeyKey {
        PasskeyKey {
            id: "AAEC".to_owned(),
            rp_id: "a.test".to_owned(),
            key: Zeroizing::new("MEEC".to_owned()),
            user_id: "AQ==".to_owned(),
            user: "ana \"x\"".to_owned(),
            name: String::new(),
            counter: -1,
        }
    }

    #[test]
    fn the_key_goes_to_the_engine_as_json() {
        assert_eq!(
            add_credential_params("ab-1", &key()).as_str(),
            r#"{"authenticatorId":"ab-1","credential":{"credentialId":"AAEC","isResidentCredential":true,"rpId":"a.test","privateKey":"MEEC","userHandle":"AQ==","userName":"ana \"x\"","signCount":-1,"backupEligibility":true,"backupState":true}}"#
        );
        let without = PasskeyKey {
            user_id: String::new(),
            ..key()
        };
        let params = add_credential_params("ab-1", &without);
        assert!(params.contains("\"isResidentCredential\":false"));
        assert!(!params.contains("userHandle"));
        assert!(parse_json(&params).is_some());
        assert_eq!(params.capacity(), {
            let room = without.id.len() + without.key.len() + 6 * without.user.len();
            room + without.rp_id.len() + 512
        });
    }

    #[test]
    fn a_created_key_is_read_only_from_its_authenticator() {
        let json = parse_json(
            r#"{"authenticatorId":"ab-1","credential":{"backupEligibility":true,"credentialId":"AAEC","isResidentCredential":true,"privateKey":"MEEC","rpId":"a.test","signCount":1,"userDisplayName":"Ana","userHandle":"AQ==","userName":"ana"}}"#,
        )
        .unwrap();
        let found = parse_created(&json, "ab-1").unwrap();
        assert_eq!((found.id.as_str(), found.key.as_str()), ("AAEC", "MEEC"));
        assert_eq!((found.user.as_str(), found.name.as_str()), ("ana", "Ana"));
        assert_eq!((found.user_id.as_str(), found.counter), ("AQ==", 1));
        assert!(parse_created(&json, "ab-2").is_none());
        assert_eq!(format!("{found:?}"), "PasskeyKey(..)");
        for text in [
            r#"{"authenticatorId":"ab-1"}"#,
            r#"{"authenticatorId":"ab-1","credential":{"credentialId":"AAEC","rpId":"a.test"}}"#,
            r#"{"authenticatorId":"ab-1","credential":{"credentialId":"AAEC","privateKey":"MEEC","rpId":"A B"}}"#,
        ] {
            assert!(parse_created(&parse_json(text).unwrap(), "ab-1").is_none());
        }
        assert_eq!(
            authenticator_id(r#"{"authenticatorId":"0c-9A"}"#).as_deref(),
            Some("0c-9A")
        );
        assert!(authenticator_id(r#"{"authenticatorId":"a\"b"}"#).is_none());
    }

    #[test]
    fn a_key_only_goes_to_the_ask_it_was_accepted_for() {
        let passkeys = Passkeys::default();
        passkeys.open.borrow_mut().push(Open {
            id: 4,
            rp_id: key().rp_id,
            create: false,
        });
        assert!(passkeys.matches(4, false, "a.test"));
        assert!(!passkeys.matches(4, true, "a.test"));
        assert!(!passkeys.matches(5, false, "a.test"));
        assert!(!passkeys.matches(4, false, "otro.com"));
        assert!(passkeys.close(4) && !passkeys.matches(4, false, "a.test"));
    }

    #[test]
    fn creating_never_carries_a_real_key() {
        let params = add_credential_params("ab-1", &filler("AAEC".to_owned(), "a.test"));
        assert!(params.contains(r#""credentialId":"AAEC","isResidentCredential":false"#));
        assert!(params.contains(FILLER_KEY));
        assert!(!params.contains("userHandle"));
    }

    #[test]
    fn whoever_loses_the_key_is_told() {
        let armed = |create, told, spent| Armed {
            id: 1,
            create,
            authenticator: Some("ab-1".to_owned()),
            told,
            spent,
        };
        // Todavía no seguía: no. Creando dentro del motor: se perdió.
        assert_eq!(armed(false, false, false).farewell(), Some("no"));
        assert_eq!(armed(true, false, false).farewell(), Some("no"));
        assert_eq!(armed(true, true, false).farewell(), Some("lost"));
        // Entrando, o ya creada y guardándose: la respuesta sale por otro lado.
        assert_eq!(armed(false, true, false).farewell(), None);
        assert_eq!(armed(true, true, true).farewell(), None);

        let json = |id: &str| parse_json(&format!(r#"{{"authenticatorId":"{id}"}}"#)).unwrap();
        assert!(armed(true, true, false).is_of(&json("ab-1")));
        assert!(!armed(true, true, false).is_of(&json("ab-2")));
        let pending = Armed {
            authenticator: None,
            ..armed(true, false, false)
        };
        assert!(!pending.is_of(&json("ab-1")) && !pending.is_of(&parse_json("{}").unwrap()));
    }

    #[test]
    fn there_is_a_cap_of_messages_per_second() {
        let passkeys = Passkeys::default();
        let start = Instant::now();
        for _ in 0..MAX_MESSAGES_PER_SECOND {
            assert!(passkeys.admits_message(start));
        }
        assert!(!passkeys.admits_message(start));
        for _ in 0..MAX_ASKS_PER_SECOND {
            assert!(passkeys.admits_ask());
        }
        assert!(!passkeys.admits_ask());
        assert!(passkeys.admits_message(start + Duration::from_secs(1)));
        assert!(passkeys.admits_ask());
    }

    #[test]
    fn the_hook_has_one_mark_for_the_internal_pages() {
        assert_eq!(SCRIPT.matches(INTERNAL_MARK).count(), 1);
        for forbidden in ["setInterval", "setTimeout", "innerHTML", "fetch(", "eval("] {
            assert!(!SCRIPT.contains(forbidden), "{forbidden}");
        }
    }
}

//! Vigilante de acceso (G12): ofrecer guardar al iniciar sesión y sugerir cuentas al entrar a un
//! campo, como el gestor de Edge o Chrome pero con las reglas de la bóveda.
//!
//! Cómo funciona, y por qué es seguro:
//!
//! - Todo corre en un mundo aislado propio (`tn-vigilante`) del marco principal. La página no ve
//!   ni el guion ni el enlace: `Runtime.addBinding` se limita a ese mundo con
//!   `executionContextName`, y el nombre del enlace es aleatorio por vista. Nada va por el
//!   puente de las páginas internas.
//! - El guion solo escucha eventos de confianza (`event.isTrusted`) sobre campos visibles. Son
//!   escuchas, no sondeos: costo cero en reposo, sin `MutationObserver` ni temporizadores.
//! - El ORIGEN nunca viene en la carga útil: queda atado al contexto al INSTALAR el guion. Se toma
//!   el del marco principal que informa el navegador (`Page.getFrameTree`: seguro y sin error de
//!   certificado), se crea el mundo en ese marco y el guion solo se instala si el origen real del
//!   documento (`self.origin`) es ese (nada de `sandbox` opaco). Un contexto es de un solo
//!   documento y muere con él, así que un aviso de ESE contexto es de ESE origen aunque la página
//!   ya esté navegando (lo normal justo después de enviar un acceso). Un aviso de cualquier otro
//!   contexto se descarta. Para abrir el panel de cuentas, además, el marco principal debe seguir
//!   en el mismo documento (`loaderId`) en ese momento.
//! - El origen que `Runtime.executionContextCreated` da a un mundo aislado NO sirve para comparar:
//!   el motor guarda los mundos por nombre mientras viva el marco y les deja el origen del primer
//!   documento (ver `docs/soluciones/mundo-aislado-origen-viejo.md`).
//! - Lo que llega de la página es dato, no orden: topes de largo, análisis propio de JSON con
//!   claves exactas, y como mucho abre un menú o ofrece guardar lo que la página puso en sus
//!   propios campos (nada se rellena ni se guarda sin un clic de la persona en la interfaz nativa).
//! - Contraseñas y usuarios viven en `Zeroizing`/`ZeroizeOnDrop`; el `Debug` no muestra contenido.
//!   Límite conocido: las cadenas de JavaScript del motor y la copia COM del aviso no se pueden
//!   borrar desde aquí.
//!
//! Esta parte es lógica pura (guion, análisis de cargas útiles, verificación de origen) más el
//! encadenado de llamadas al protocolo de depuración.

use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
    time::{Duration, Instant},
};

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use zeroize::{Zeroize, Zeroizing};

use super::{DevToolsSubscription, Result, Shared, devtools_call, devtools_subscribe};
use crate::fill::{
    CapturedLogin, Json, MainFrame, context_id, eval_value, evaluate_params, id_js,
    is_secure_origin, main_frame, origins_match, otp_js, parse_json, push_json_string, valid_token,
    vis_js,
};

// ---------------------------------------------------------------------------------------------
// Tipos públicos
// ---------------------------------------------------------------------------------------------

/// Clase de campo que recibió el foco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginFieldKind {
    /// Usuario o correo.
    Username,
    /// Contraseña.
    Password,
    /// Código de un solo uso (segundo paso).
    OneTimeCode,
}

/// Lo que informa el vigilante. Ningún `Debug` muestra contenido.
pub enum LoginWatchEvent {
    /// La persona envió un formulario con contraseña (`submit` de confianza, clic de confianza en
    /// el botón o Enter). El origen sale del navegador; el usuario puede venir vacío.
    Submitted(CapturedLogin),
    /// Primer paso de un acceso en dos pasos: se envió un formulario con usuario y SIN
    /// contraseña. Origen del navegador y usuario en `Zeroizing`.
    Identifier {
        /// Origen exacto del marco principal.
        origin: String,
        /// Usuario o correo escrito.
        username: Zeroizing<String>,
    },
    /// La persona hizo clic (evento de confianza) en un campo de acceso visible. El foco por
    /// programa no avisa: una página no puede abrir el panel sola. `rect` está en píxeles de
    /// cliente de la vista de la página (x, y, ancho, alto), con el zoom
    /// (`devicePixelRatio`) aplicado y relativo a la esquina de la vista, sin sumar su posición
    /// en la ventana.
    Focused {
        /// Origen exacto del marco principal.
        origin: String,
        /// Qué clase de campo es.
        kind: LoginFieldKind,
        /// `(x, y, ancho, alto)`.
        rect: (i32, i32, i32, i32),
    },
    /// Después de un `Focused`: la persona escribió, salió del campo, pulsó en otra parte, o la
    /// página se desplazó. El panel de cuentas, si está abierto, ya no va.
    Left,
}

impl fmt::Debug for LoginWatchEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Submitted(_) => f.write_str("LoginWatchEvent::Submitted(..)"),
            Self::Identifier { .. } => f.write_str("LoginWatchEvent::Identifier { .. }"),
            Self::Focused { kind, .. } => {
                write!(f, "LoginWatchEvent::Focused {{ kind: {kind:?}, .. }}")
            }
            Self::Left => f.write_str("LoginWatchEvent::Left"),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Constantes y guion
// ---------------------------------------------------------------------------------------------

/// Mundo aislado del vigilante (distinto del de `fill.rs`, que se crea y se suelta por operación).
const WATCH_WORLD: &str = "tn-vigilante";

/// Topes de lo que llega (los mismos de `tn-pages`): usuario y contraseña, en bytes.
const MAX_USER_BYTES: usize = 1024;
const MAX_PASSWORD_BYTES: usize = 1024;
/// Carga útil del enlace (un mensaje) y aviso de CDP que la envuelve (con una capa más de
/// escapes): lo que pase de aquí se descarta sin analizar.
const MAX_PAYLOAD_BYTES: usize = 16 * 1024;
const MAX_EVENT_BYTES: usize = 64 * 1024;
/// Contextos aislados recordados a la vez y verificaciones de origen en vuelo.
const MAX_CONTEXTS: usize = 8;
const MAX_INFLIGHT: u8 = 4;

/// Ritmo por vista (G12-01): avisos del enlace por segundo, antes de analizarlos, y separación
/// mínima entre dos envíos (y entre dos primeros pasos). Una persona no llega a ninguno.
const MAX_CALLS_PER_SECOND: u32 = 12;
const MIN_SUBMIT_GAP: Duration = Duration::from_secs(1);

/// Guion del vigilante: `function(B)` con el nombre del enlace. Devuelve 1 si se instaló, 2 si
/// ya estaba con ese enlace (idempotente por documento; con otro enlace, que es el caso de un
/// documento que vuelve de la caché de atrás y adelante, se quita y se pone de nuevo) y 0 si no
/// hay enlace o no es el marco principal.
/// Sin `fetch`, sin cookies, sin `MutationObserver`, sin temporizadores. Los mensajes llevan
/// solo `t` (tipo), `u`, `p`, `k`, `r`; nunca un origen. Un campo de código de un solo uso no
/// cuenta como contraseña aunque sea de ese tipo. `gone` avisa una sola vez por panel.
///
/// `form.requestSubmit()` llamado por la página produce un `submit` de confianza, así que eso no
/// prueba nada (G12-01): un envío vale solo si hubo antes un clic de confianza en algo con forma
/// de botón, o un Enter de confianza en un campo, del mismo formulario y hace menos de 3 s, y
/// cada gesto sirve para un solo envío. El panel sale solo si el puntero se apretó sobre el
/// propio campo: el clic que llega por su etiqueta no cuenta (G12-07).
const WATCH_SCRIPT: &str = concat!(
    "function(B){\
if(globalThis.__tnVig===B)return 2;\
var send=globalThis[B];\
if(typeof send!=='function'||window.top!==window)return 0;\
if(globalThis.__tnVig)globalThis.__tnVigOff();\
globalThis.__tnVig=B;",
    vis_js!(),
    id_js!(),
    otp_js!(),
    "var MU=1024,MP=1024,seen=new WeakSet();\
function isPw(e){var t=(e.getAttribute('type')||'text').toLowerCase();\
if(t==='password'){seen.add(e);return true;}\
return t==='text'&&seen.has(e);}\
function mark(){[].forEach.call(document.querySelectorAll('input[type=password]'),function(e){seen.add(e)});}\
function pwList(s){return [].filter.call(s.querySelectorAll('input'),function(e){return isPw(e)&&!isOtp(e)&&vis(e)});}\
function kind(e){\
if(!e||e.tagName!=='INPUT')return '';\
if(isOtp(e))return 'c';\
var t=(e.getAttribute('type')||'text').toLowerCase();\
if(isPw(e))return 'p';\
if(['text','email','tel'].indexOf(t)<0)return '';\
if(isId(e))return 'u';\
var pw=pwList(e.form||document)[0];\
return pw&&(e.compareDocumentPosition(pw)&4)?'u':'';}\
function rect(e){var r=e.getBoundingClientRect(),d=window.devicePixelRatio||1;\
return [Math.round(r.left*d),Math.round(r.top*d),Math.round(r.width*d),Math.round(r.height*d)];}\
var open=null;\
function foc(ev){\
var e=ev.target,k=kind(e);\
if(!k||md!==e||!vis(e))return;\
open=e;\
send(JSON.stringify({t:'f',k:k,r:rect(e)}));}\
function gone(){if(!open)return;open=null;send(JSON.stringify({t:'x'}));}\
function userFor(s,pw){var l=s.querySelectorAll('input'),u=null;\
for(var i=0;i<l.length;i++){var e=l[i];if(e===pw)break;\
if(['text','email','tel'].indexOf((e.getAttribute('type')||'text').toLowerCase())>=0&&!isPw(e)&&vis(e))u=e;}\
return u;}\
var gT=-1e9,gF=null,md=null;\
function gest(f){gT=performance.now();gF=f||null;}\
function took(s){\
if(performance.now()-gT>3000||(gF&&s!==document&&gF!==s))return false;\
gT=-1e9;gF=null;return true;}\
function hash(s){var h=5381;for(var i=0;i<s.length;i++)h=((h*33)^s.charCodeAt(i))|0;return h;}\
var sig=0,sigT=0;\
function sub(s){\
if(!took(s))return;\
var pws=pwList(s),m;\
if(pws.length){\
var pw=pws.length>=3?pws[1]:pws[0],p=pw.value;\
if(!p||p.length>MP)return;\
var u=userFor(s,pw),uv=u?u.value:'';\
if(uv.length>MU)return;\
m={t:'s',u:uv,p:p};\
}else{\
var f=[].filter.call(s.querySelectorAll('input'),function(e){return isId(e)&&vis(e)&&e.value})[0];\
if(!f||f.value.length>MU)return;\
m={t:'i',u:f.value};}\
var j=JSON.stringify(m),h=hash(j),n=performance.now();\
if(h===sig&&n-sigT<1500)return;\
sig=h;sigT=n;send(j);}\
var BT=/sign.?in|log.?in|login|iniciar|entrar|acceder|ingresar|continu|siguiente|next|verif|enviar|submit/i;\
function clk(ev){\
var t=ev.target,b=t&&t.closest?t.closest('button,input[type=submit],input[type=image],input[type=button],[role=button],a'):null;\
if(!b)return;\
var ty=(b.getAttribute('type')||'').toLowerCase(),f=b.form;\
gest(f);\
if(b.tagName==='A'||(f&&(ty==='submit'||ty==='image'||(ty===''&&b.tagName==='BUTTON'))))return;\
var txt=(b.textContent||'')+' '+(b.getAttribute('aria-label')||'')+' '+(b.getAttribute('value')||'')+' '+(b.id||'');\
if(ty==='submit'||BT.test(txt))sub(f||document);}\
var hs=[];\
function on(t,f){addEventListener(t,f,true);hs.push([t,f]);}\
on('click',function(ev){if(!ev.isTrusted)return;mark();foc(ev);clk(ev)});\
on('pointerdown',function(ev){if(ev.isTrusted)md=ev.target});\
on('mousedown',function(ev){if(ev.isTrusted)md=ev.target;if(ev.target!==open)gone()});\
on('focusout',gone);on('input',gone);on('scroll',gone);on('resize',gone);\
on('submit',function(ev){if(!ev.isTrusted)return;var f=ev.target;if(f&&f.tagName==='FORM')sub(f);});\
on('keydown',function(ev){gone();mark();if(!ev.isTrusted||ev.key!=='Enter'||ev.isComposing)return;\
var e=ev.target;if(!e||e.tagName!=='INPUT')return;\
gest(e.form);if(e.form||!kind(e))return;sub(document);});\
globalThis.__tnVigOff=function(){hs.forEach(function(h){removeEventListener(h[0],h[1],true)});globalThis.__tnVig=0;};\
return 1;}"
);

/// Quita las escuchas del documento actual (la parada ordenada).
const STOP_SCRIPT: &str = "globalThis.__tnVigOff&&globalThis.__tnVigOff()";

/// Expresión que instala el vigilante con el enlace `name` (solo letras y cifras), solo si el
/// origen REAL del documento (`self.origin`, que la página no puede cambiar en el mundo aislado)
/// es `origin`, el del árbol de marcos: un documento apartado con `sandbox` tiene origen opaco
/// aunque su dirección sea la del sitio (G11B-01).
fn watch_expression(name: &str, origin: &str) -> String {
    let mut out = String::from("self.origin!==");
    push_json_string(&mut out, origin);
    out.push_str("?0:(");
    out.push_str(WATCH_SCRIPT);
    out.push_str(")(\"");
    out.push_str(name);
    out.push_str("\")");
    out
}

/// Nombre de enlace aleatorio por vista: `tn` y 32 cifras hexadecimales. El azar sale de las
/// claves aleatorias de `RandomState` (generador del sistema) mezcladas con la hora; no hace
/// falta una dependencia nueva porque el nombre solo evita que una página lo adivine y el
/// enlace ya está limitado al mundo aislado.
fn random_name() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut out = String::from("tn");
    for round in 0u8..2 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(nanos);
        hasher.write_u8(round);
        out.push_str(&format!("{:016x}", hasher.finish()));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Análisis de cargas útiles y avisos (lógica pura)
// ---------------------------------------------------------------------------------------------

/// Mensaje del guion ya validado.
pub(crate) enum Message {
    Submitted {
        username: Zeroizing<String>,
        password: Zeroizing<String>,
    },
    Identifier {
        username: Zeroizing<String>,
    },
    Focused {
        kind: LoginFieldKind,
        rect: (i32, i32, i32, i32),
    },
    Left,
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Submitted { .. } => "Message::Submitted(..)",
            Self::Identifier { .. } => "Message::Identifier(..)",
            Self::Focused { .. } => "Message::Focused(..)",
            Self::Left => "Message::Left",
        })
    }
}

/// ¿El objeto trae solo claves de `allowed`? (rechazo de claves desconocidas).
fn only_keys(json: &Json, allowed: &[&str]) -> bool {
    match json {
        Json::Obj(fields) => fields.iter().all(|(k, _)| allowed.contains(&k.as_str())),
        _ => false,
    }
}

/// Usuario válido: dentro del tope y sin caracteres de control.
fn valid_user(text: &str) -> bool {
    text.len() <= MAX_USER_BYTES && !text.chars().any(char::is_control)
}

/// Contraseña válida: dentro del tope y sin NUL.
fn valid_password(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_PASSWORD_BYTES && !text.contains('\0')
}

/// `[x, y, ancho, alto]` dentro de límites razonables.
fn parse_rect(json: &Json) -> Option<(i32, i32, i32, i32)> {
    const LIMIT: i64 = 1_000_000;
    let Json::Arr(items) = json else {
        return None;
    };
    let [x, y, w, h] = items.as_slice() else {
        return None;
    };
    let (x, y, w, h) = (x.as_i64()?, y.as_i64()?, w.as_i64()?, h.as_i64()?);
    let pos = -LIMIT..=LIMIT;
    let size = 0..=LIMIT;
    if !(pos.contains(&x) && pos.contains(&y) && size.contains(&w) && size.contains(&h)) {
        return None;
    }
    Some((
        i32::try_from(x).ok()?,
        i32::try_from(y).ok()?,
        i32::try_from(w).ok()?,
        i32::try_from(h).ok()?,
    ))
}

fn message_from_json(json: &Json) -> Option<Message> {
    let kind = json.get("t")?.as_str()?;
    match kind {
        "s" if only_keys(json, &["t", "u", "p"]) => {
            let user = json.get("u")?.as_str()?;
            let pass = json.get("p")?.as_str()?;
            (valid_user(user) && valid_password(pass)).then(|| Message::Submitted {
                username: Zeroizing::new(user.to_owned()),
                password: Zeroizing::new(pass.to_owned()),
            })
        }
        "i" if only_keys(json, &["t", "u"]) => {
            let user = json.get("u")?.as_str()?;
            (!user.is_empty() && valid_user(user)).then(|| Message::Identifier {
                username: Zeroizing::new(user.to_owned()),
            })
        }
        "f" if only_keys(json, &["t", "k", "r"]) => {
            let kind = match json.get("k")?.as_str()? {
                "u" => LoginFieldKind::Username,
                "p" => LoginFieldKind::Password,
                "c" => LoginFieldKind::OneTimeCode,
                _ => return None,
            };
            Some(Message::Focused {
                kind,
                rect: parse_rect(json.get("r")?)?,
            })
        }
        "x" if only_keys(json, &["t"]) => Some(Message::Left),
        _ => None,
    }
}

/// Analiza la carga útil de un mensaje. Cualquier cosa rara es `None`. Las cadenas del árbol se
/// borran antes de volver.
pub(crate) fn parse_message(payload: &str) -> Option<Message> {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return None;
    }
    let mut json = parse_json(payload)?;
    let message = message_from_json(&json);
    json.zeroize_strings();
    message
}

/// Aviso `Runtime.bindingCalled` ya analizado: contexto de origen y mensaje. El nombre del
/// enlace debe ser el de esta vista. El llamador borra las cadenas de `json`.
pub(crate) fn parse_binding_call(json: &Json, expected_name: &str) -> Option<(i64, Message)> {
    if json.get("name")?.as_str()? != expected_name {
        return None;
    }
    let context = json
        .get("executionContextId")?
        .as_i64()
        .filter(|id| *id > 0)?;
    let payload = json.get("payload")?.as_str()?;
    Some((context, parse_message(payload)?))
}

/// `Runtime.executionContextCreated`: contexto y marco, solo si es del mundo del vigilante.
pub(crate) fn parse_context_created(json: &Json) -> Option<(i64, String)> {
    let context = json.get("context")?;
    if context.get("name")?.as_str()? != WATCH_WORLD {
        return None;
    }
    let id = context.get("id")?.as_i64().filter(|id| *id > 0)?;
    let frame = context.path(&["auxData", "frameId"])?.as_str()?;
    valid_token(frame).then(|| (id, frame.to_owned()))
}

/// `Runtime.executionContextDestroyed`.
pub(crate) fn parse_context_destroyed(json: &Json) -> Option<i64> {
    json.get("executionContextId")?
        .as_i64()
        .filter(|id| *id > 0)
}

/// Ritmo de lo que llega del enlace de una vista.
#[derive(Debug, Default)]
pub(crate) struct Rate {
    second: Cell<Option<Instant>>,
    calls: Cell<u32>,
    submitted: Cell<Option<Instant>>,
    identified: Cell<Option<Instant>>,
}

impl Rate {
    /// ¿Cabe otro aviso en este segundo?
    fn admits_call(&self, now: Instant) -> bool {
        let same = self
            .second
            .get()
            .is_some_and(|start| now.saturating_duration_since(start) < Duration::from_secs(1));
        if !same {
            self.second.set(Some(now));
            self.calls.set(0);
        }
        let calls = self.calls.get().saturating_add(1);
        self.calls.set(calls);
        calls <= MAX_CALLS_PER_SECOND
    }

    /// ¿Pasó lo suficiente desde el envío (o el primer paso) anterior?
    fn admits_message(&self, message: &Message, now: Instant) -> bool {
        let last = match message {
            Message::Submitted { .. } => &self.submitted,
            Message::Identifier { .. } => &self.identified,
            Message::Focused { .. } | Message::Left => return true,
        };
        if last
            .get()
            .is_some_and(|at| now.saturating_duration_since(at) < MIN_SUBMIT_GAP)
        {
            return false;
        }
        last.set(Some(now));
        true
    }
}

/// Documento donde está instalado el guion. El origen se verificó al instalarlo y el contexto no
/// sobrevive al documento.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Installed {
    pub(crate) loader_id: String,
    pub(crate) context: i64,
    pub(crate) frame_id: String,
    pub(crate) origin: String,
}

impl Installed {
    /// ¿Se puede creer el origen AHORA? Seguro y sin error de certificado en la vista.
    pub(crate) fn origin_ok(&self, cert_blocked: impl Fn(&str) -> bool) -> bool {
        is_secure_origin(&self.origin) && !cert_blocked(&self.origin)
    }

    /// ¿El marco principal sigue en este documento?
    pub(crate) fn is_current(&self, main: &MainFrame) -> bool {
        self.frame_id == main.id
            && self.loader_id == main.loader_id
            && origins_match(&self.origin, &main.origin)
    }
}

fn into_event(origin: String, message: Message) -> LoginWatchEvent {
    match message {
        Message::Submitted { username, password } => LoginWatchEvent::Submitted(
            CapturedLogin::new(origin, username.to_string(), password.to_string()),
        ),
        Message::Identifier { username } => LoginWatchEvent::Identifier { origin, username },
        Message::Focused { kind, rect } => LoginWatchEvent::Focused { origin, kind, rect },
        Message::Left => LoginWatchEvent::Left,
    }
}

// ---------------------------------------------------------------------------------------------
// Estado y encadenado de llamadas
// ---------------------------------------------------------------------------------------------

pub(crate) type Handler = Rc<RefCell<dyn FnMut(LoginWatchEvent)>>;

/// Estado del vigilante de una vista (dentro de `Shared`).
#[derive(Default)]
pub(crate) struct Watch {
    on_event: RefCell<Option<Handler>>,
    /// Suscripciones a los avisos de `Runtime`; viven mientras se vigila.
    subs: RefCell<Vec<DevToolsSubscription>>,
    /// Nombre del enlace, una vez agregado y con `Runtime` activo.
    binding: RefCell<Option<String>>,
    /// Contextos del mundo del vigilante (id, marco), con tope.
    contexts: RefCell<Vec<(i64, String)>>,
    /// Documento vigilado.
    doc: RefCell<Option<Installed>>,
    /// Hay una instalación en curso; `again` pide repetirla al terminar (documento nuevo).
    busy: Cell<bool>,
    again: Cell<bool>,
    /// Sube con cada parada: una instalación vieja que despierta después se abandona.
    generation: Cell<u64>,
    /// Verificaciones de origen en vuelo (tope contra una página que inunde).
    inflight: Cell<u8>,
    /// Ritmo de los avisos. No se reinicia con la parada.
    rate: Rate,
}

impl Watch {
    /// Suelta suscripciones y manejador sin tocar el motor (cierre de la vista).
    pub(crate) fn clear(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.on_event.borrow_mut().take();
        self.binding.borrow_mut().take();
        self.contexts.borrow_mut().clear();
        self.doc.borrow_mut().take();
        self.busy.set(false);
        self.again.set(false);
        let subs = std::mem::take(&mut *self.subs.borrow_mut());
        drop(subs);
    }

    /// ¿El contexto `id` es del mundo del vigilante en el marco `frame` y sigue vivo?
    fn is_alive(&self, id: i64, frame: &str) -> bool {
        self.contexts
            .borrow()
            .iter()
            .any(|(known, at)| *known == id && at == frame)
    }

    /// El documento vigilado, solo si `id` es el contexto donde está el guion y sigue vivo en su
    /// marco.
    fn installed_in(&self, id: i64) -> Option<Installed> {
        let doc = self.doc.borrow();
        let doc = doc.as_ref().filter(|doc| doc.context == id)?;
        self.is_alive(id, &doc.frame_id).then(|| doc.clone())
    }
}

/// Llama un método de CDP y entrega la respuesta analizada; un fallo llega como `Err(code)`.
fn call(
    core: &ICoreWebView2,
    method: &str,
    params: &str,
    code: &'static str,
    next: impl FnOnce(std::result::Result<Json, &'static str>) + 'static,
) {
    let slot = Rc::new(RefCell::new(Some(next)));
    let slot_in = slot.clone();
    let started = devtools_call(core, method, params, move |response| {
        let taken = slot_in.borrow_mut().take();
        let Some(next) = taken else { return };
        next(match response {
            Ok(text) => parse_json(&text).ok_or("respuesta"),
            Err(_) => Err(code),
        });
    });
    if started.is_err() {
        let taken = slot.borrow_mut().take();
        if let Some(next) = taken {
            next(Err(code));
        }
    }
}

/// Pone el vigilante en el documento actual del marco principal (idempotente por documento).
pub(crate) fn start(core: &ICoreWebView2, shared: &Rc<Shared>, on_event: Handler) -> Result<()> {
    *shared.watch.on_event.borrow_mut() = Some(on_event);
    install(core, shared)
}

fn install(core: &ICoreWebView2, shared: &Rc<Shared>) -> Result<()> {
    let watch = &shared.watch;
    if watch.busy.replace(true) {
        // Ya hay una instalación: al terminar se revisa de nuevo (puede ser otro documento).
        watch.again.set(true);
        return Ok(());
    }
    let generation = watch.generation.get();
    let (core_in, shared_in) = (core.clone(), shared.clone());
    let started = devtools_call(core, "Page.getFrameTree", "{}", move |response| {
        let tree = response.ok().and_then(|text| parse_json(&text));
        step_inspected(&core_in, &shared_in, generation, tree);
    });
    if started.is_err() {
        watch.busy.set(false);
    }
    started
}

/// Fin de una instalación: libera y, si llegó otro pedido mientras tanto, la repite.
fn finish(core: &ICoreWebView2, shared: &Rc<Shared>, why: Option<&'static str>) {
    if let Some(why) = why {
        log::info!("vigilante de acceso sin instalar ({why})");
    }
    shared.watch.busy.set(false);
    if shared.watch.again.replace(false) {
        let _ = install(core, shared);
    }
}

/// ¿Una parada pasó mientras esperaba? Entonces esta cadena se abandona sin tocar nada.
fn stale(shared: &Shared, generation: u64) -> bool {
    shared.watch.generation.get() != generation
}

fn step_inspected(core: &ICoreWebView2, shared: &Rc<Shared>, generation: u64, tree: Option<Json>) {
    if stale(shared, generation) {
        return;
    }
    let Some(main) = tree.as_ref().and_then(main_frame) else {
        return finish(core, shared, Some("arbol"));
    };
    let eligible = is_secure_origin(&main.origin) && !crate::cert::blocked(shared, &main.origin);
    if !eligible {
        shared.watch.doc.borrow_mut().take();
        return finish(core, shared, None);
    }
    // Idempotente: mismo documento y su contexto sigue vivo.
    let already =
        shared.watch.doc.borrow().as_ref().is_some_and(|doc| {
            doc.is_current(&main) && shared.watch.is_alive(doc.context, &main.id)
        });
    if already {
        return finish(core, shared, None);
    }
    // Documento nuevo: hasta que su guion esté puesto no se acepta ningún aviso.
    shared.watch.doc.borrow_mut().take();
    if shared.watch.binding.borrow().is_some() {
        return step_world(core, shared, generation, main);
    }
    // Primera vez: suscripciones, enlace limitado al mundo y `Runtime` activo.
    let subs = match subscribe_all(core, shared) {
        Ok(subs) => subs,
        Err(_) => return finish(core, shared, Some("suscripcion")),
    };
    *shared.watch.subs.borrow_mut() = subs;
    let name = random_name();
    let params = format!("{{\"name\":\"{name}\",\"executionContextName\":\"{WATCH_WORLD}\"}}");
    let (core_in, shared_in) = (core.clone(), shared.clone());
    call(
        core,
        "Runtime.addBinding",
        &params,
        "enlace",
        move |added| {
            if stale(&shared_in, generation) {
                return;
            }
            if added.is_err() {
                drop_subscriptions(&shared_in);
                return finish(&core_in, &shared_in, Some("enlace"));
            }
            let (core_next, shared_next) = (core_in.clone(), shared_in.clone());
            call(
                &core_in,
                "Runtime.enable",
                "{}",
                "runtime",
                move |enabled| {
                    if stale(&shared_next, generation) {
                        return;
                    }
                    if enabled.is_err() {
                        let params = format!("{{\"name\":\"{name}\"}}");
                        let _ = devtools_call(&core_next, "Runtime.removeBinding", &params, |_| {});
                        drop_subscriptions(&shared_next);
                        return finish(&core_next, &shared_next, Some("runtime"));
                    }
                    *shared_next.watch.binding.borrow_mut() = Some(name);
                    step_world(&core_next, &shared_next, generation, main);
                },
            );
        },
    );
}

fn drop_subscriptions(shared: &Shared) {
    let subs = std::mem::take(&mut *shared.watch.subs.borrow_mut());
    drop(subs);
}

/// Mundo aislado en el marco principal y guion dentro.
fn step_world(core: &ICoreWebView2, shared: &Rc<Shared>, generation: u64, main: MainFrame) {
    let Some(name) = shared.watch.binding.borrow().clone() else {
        return finish(core, shared, Some("sin enlace"));
    };
    let params = format!(
        "{{\"frameId\":\"{}\",\"worldName\":\"{WATCH_WORLD}\",\"grantUniveralAccess\":false}}",
        main.id
    );
    let (core_in, shared_in) = (core.clone(), shared.clone());
    call(
        core,
        "Page.createIsolatedWorld",
        &params,
        "mundo",
        move |world| {
            if stale(&shared_in, generation) {
                return;
            }
            let Some(context) = world.ok().as_ref().and_then(context_id) else {
                return finish(&core_in, &shared_in, Some("mundo"));
            };
            let expression = evaluate_params(&watch_expression(&name, &main.origin), context, true);
            let (core_next, shared_next) = (core_in.clone(), shared_in.clone());
            call(
                &core_in,
                "Runtime.evaluate",
                &expression,
                "guion",
                move |result| {
                    if stale(&shared_next, generation) {
                        return;
                    }
                    let installed = result
                        .ok()
                        .as_ref()
                        .and_then(eval_value)
                        .and_then(Json::as_i64)
                        .is_some_and(|code| code == 1 || code == 2);
                    if installed {
                        *shared_next.watch.doc.borrow_mut() = Some(Installed {
                            loader_id: main.loader_id,
                            context,
                            frame_id: main.id,
                            origin: main.origin,
                        });
                        finish(&core_next, &shared_next, None);
                    } else {
                        finish(&core_next, &shared_next, Some("guion"));
                    }
                },
            );
        },
    );
}

/// Las cuatro suscripciones a `Runtime`. Ganchos débiles: no sostienen la vista.
fn subscribe_all(core: &ICoreWebView2, shared: &Rc<Shared>) -> Result<Vec<DevToolsSubscription>> {
    let weak = Rc::downgrade(shared);
    let mut subs = Vec::with_capacity(4);

    let w = weak.clone();
    subs.push(devtools_subscribe(
        core,
        "Runtime.executionContextCreated",
        move |text| {
            let Some(shared) = w.upgrade() else { return };
            let created = parse_json(&text).and_then(|json| parse_context_created(&json));
            if let Some((id, frame)) = created {
                let mut contexts = shared.watch.contexts.borrow_mut();
                contexts.retain(|(known, _)| *known != id);
                if contexts.len() >= MAX_CONTEXTS {
                    contexts.remove(0);
                }
                contexts.push((id, frame));
            }
        },
    )?);

    let w = weak.clone();
    subs.push(devtools_subscribe(
        core,
        "Runtime.executionContextDestroyed",
        move |text| {
            let Some(shared) = w.upgrade() else { return };
            let Some(id) = parse_json(&text).and_then(|json| parse_context_destroyed(&json)) else {
                return;
            };
            shared
                .watch
                .contexts
                .borrow_mut()
                .retain(|(known, _)| *known != id);
            let mut doc = shared.watch.doc.borrow_mut();
            if doc.as_ref().is_some_and(|doc| doc.context == id) {
                *doc = None;
            }
        },
    )?);

    let w = weak.clone();
    subs.push(devtools_subscribe(
        core,
        "Runtime.executionContextsCleared",
        move |_| {
            let Some(shared) = w.upgrade() else { return };
            shared.watch.contexts.borrow_mut().clear();
            shared.watch.doc.borrow_mut().take();
        },
    )?);

    let w = weak;
    let core_in = core.clone();
    subs.push(devtools_subscribe(
        core,
        "Runtime.bindingCalled",
        move |text| {
            let Some(shared) = w.upgrade() else {
                let mut text = text;
                text.zeroize();
                return;
            };
            on_binding(&core_in, &shared, text);
        },
    )?);
    Ok(subs)
}

/// Aviso del enlace: se analiza, se exige que venga del contexto del guion instalado (su origen se
/// verificó al instalarlo) y, si abre un panel, que el marco principal siga en ese documento.
fn on_binding(core: &ICoreWebView2, shared: &Rc<Shared>, mut text: String) {
    let now = Instant::now();
    let parsed = if text.len() <= MAX_EVENT_BYTES && shared.watch.rate.admits_call(now) {
        parse_json(&text)
    } else {
        None
    };
    text.zeroize();
    let Some(mut json) = parsed else { return };
    let name = shared.watch.binding.borrow().clone();
    let call_info = name.and_then(|name| parse_binding_call(&json, &name));
    json.zeroize_strings();
    let Some((context, message)) = call_info else {
        return;
    };
    let Some(doc) = shared.watch.installed_in(context) else {
        log::info!("vigilante de acceso: aviso descartado (otro contexto)");
        return;
    };
    if !doc.origin_ok(|origin| crate::cert::blocked(shared, origin))
        || !shared.watch.rate.admits_message(&message, now)
    {
        return;
    }
    // Lo enviado es del documento del contexto aunque ya se esté navegando; cerrar el panel no
    // daña. Solo abrirlo exige que la página siga ahí.
    if !matches!(message, Message::Focused { .. }) {
        return deliver(shared, doc.origin, message);
    }
    if shared.watch.inflight.get() >= MAX_INFLIGHT {
        return;
    }
    shared.watch.inflight.set(shared.watch.inflight.get() + 1);
    let shared_in = shared.clone();
    let started = devtools_call(core, "Page.getFrameTree", "{}", move |response| {
        let watch = &shared_in.watch;
        watch.inflight.set(watch.inflight.get().saturating_sub(1));
        let main = response
            .ok()
            .and_then(|text| parse_json(&text))
            .as_ref()
            .and_then(main_frame);
        if main.is_some_and(|main| doc.is_current(&main)) {
            deliver(&shared_in, doc.origin, message);
        } else {
            log::info!("vigilante de acceso: aviso descartado (otro documento)");
        }
    });
    if started.is_err() {
        let watch = &shared.watch;
        watch.inflight.set(watch.inflight.get().saturating_sub(1));
    }
}

fn deliver(shared: &Shared, origin: String, message: Message) {
    let handler = shared.watch.on_event.borrow().clone();
    if let Some(handler) = handler
        && let Ok(mut handler) = handler.try_borrow_mut()
    {
        handler(into_event(origin, message));
    }
}

/// Quita el vigilante: escuchas del documento actual, enlace, avisos y manejador.
pub(crate) fn stop(core: &ICoreWebView2, shared: &Rc<Shared>) {
    let watch = &shared.watch;
    let name = watch.binding.borrow().clone();
    let doc = watch.doc.borrow().clone();
    watch.clear();
    if let Some(doc) = doc {
        let params = evaluate_params(STOP_SCRIPT, doc.context, true);
        let _ = devtools_call(core, "Runtime.evaluate", &params, |_| {});
    }
    if let Some(name) = name {
        let params = format!("{{\"name\":\"{name}\"}}");
        let _ = devtools_call(core, "Runtime.removeBinding", &params, |_| {});
        let _ = devtools_call(core, "Runtime.disable", "{}", |_| {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://acceso.ejemplo.com";

    fn json(text: &str) -> Json {
        parse_json(text).expect("json válido")
    }

    fn main_frame_of(origin: &str, loader: &str) -> MainFrame {
        MainFrame {
            id: FRAME.to_owned(),
            loader_id: loader.to_owned(),
            origin: origin.to_owned(),
        }
    }

    const FRAME: &str = "MARCO1";

    #[test]
    fn parses_a_submission_with_exact_keys() {
        let Some(Message::Submitted { username, password }) =
            parse_message(r#"{"t":"s","u":"ana@ejemplo.test","p":"cl\"aveñ"}"#)
        else {
            panic!("debía ser un envío");
        };
        assert_eq!(username.as_str(), "ana@ejemplo.test");
        assert_eq!(password.as_str(), "cl\"aveñ");
        // Usuario vacío permitido (página sin campo de usuario).
        assert!(matches!(
            parse_message(r#"{"t":"s","u":"","p":"x"}"#),
            Some(Message::Submitted { .. })
        ));
    }

    #[test]
    fn rejects_unknown_keys_missing_parts_and_odd_types() {
        for bad in [
            r#"{"t":"s","u":"a","p":"b","origin":"https://otro.test"}"#,
            r#"{"t":"s","u":"a"}"#,
            r#"{"t":"s","u":"a","p":""}"#,
            r#"{"t":"s","u":1,"p":"x"}"#,
            r#"{"t":"s","u":"a","p":null}"#,
            r#"{"t":"s","u":"a\u0000b","p":"x"}"#,
            r#"{"t":"s","u":"a","p":"x\u0000y"}"#,
            r#"{"t":"i","u":""}"#,
            r#"{"t":"i","u":"a","p":"x"}"#,
            r#"{"t":"x","u":"a"}"#,
            r#"{"t":"y"}"#,
            r#"{"u":"a"}"#,
            r#"{"t":"f","k":"z","r":[1,2,3,4]}"#,
            r#"{"t":"f","k":"u"}"#,
            r#"{"t":"f","k":"u","r":[1,2,3]}"#,
            r#"{"t":"f","k":"u","r":[1,2,3,4,5]}"#,
            r#"{"t":"f","k":"u","r":[1,2,"3",4]}"#,
            r#"{"t":"f","k":"u","r":[1.5,2,3,4]}"#,
            r#"{"t":"f","k":"u","r":[0,0,-1,4]}"#,
            r#"{"t":"f","k":"u","r":[0,0,9999999,4]}"#,
            r#"{"t":"f","k":"u","r":[99999999999,0,3,4]}"#,
            r#"["s"]"#,
            r#""s""#,
            "no es json",
            "",
        ] {
            assert!(parse_message(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn enforces_the_size_caps() {
        let at_cap = "a".repeat(MAX_PASSWORD_BYTES);
        let over = "a".repeat(MAX_PASSWORD_BYTES + 1);
        assert!(parse_message(&format!(r#"{{"t":"s","u":"a","p":"{at_cap}"}}"#)).is_some());
        assert!(parse_message(&format!(r#"{{"t":"s","u":"a","p":"{over}"}}"#)).is_none());
        let user_cap = "u".repeat(MAX_USER_BYTES);
        let user_over = "u".repeat(MAX_USER_BYTES + 1);
        assert!(parse_message(&format!(r#"{{"t":"s","u":"{user_cap}","p":"x"}}"#)).is_some());
        assert!(parse_message(&format!(r#"{{"t":"s","u":"{user_over}","p":"x"}}"#)).is_none());
        assert!(parse_message(&format!(r#"{{"t":"i","u":"{user_over}"}}"#)).is_none());
        // El tope es en bytes: 600 letras de dos bytes pasan de 1024.
        let wide = "ñ".repeat(600);
        assert!(parse_message(&format!(r#"{{"t":"s","u":"a","p":"{wide}"}}"#)).is_none());
        // Carga útil enorme: ni se analiza.
        let huge = format!(
            r#"{{"t":"s","u":"a","p":"{}"}}"#,
            "x".repeat(MAX_PAYLOAD_BYTES)
        );
        assert!(parse_message(&huge).is_none());
    }

    #[test]
    fn parses_identifier_and_focus_messages() {
        assert!(matches!(
            parse_message(r#"{"t":"i","u":"ana@ejemplo.test"}"#),
            Some(Message::Identifier { username }) if username.as_str() == "ana@ejemplo.test"
        ));
        for (code, expected) in [
            ("u", LoginFieldKind::Username),
            ("p", LoginFieldKind::Password),
            ("c", LoginFieldKind::OneTimeCode),
        ] {
            let text = format!(r#"{{"t":"f","k":"{code}","r":[10,-20,300,40]}}"#);
            assert!(matches!(
                parse_message(&text),
                Some(Message::Focused { kind, rect: (10, -20, 300, 40) }) if kind == expected
            ));
        }
    }

    #[test]
    fn parses_the_left_message_only_without_extras() {
        assert!(matches!(parse_message(r#"{"t":"x"}"#), Some(Message::Left)));
        assert!(parse_message(r#"{"t":"x","k":"u"}"#).is_none());
    }

    #[test]
    fn binding_call_needs_the_right_name_and_a_context() {
        let payload = r#"{\"t\":\"i\",\"u\":\"ana\"}"#;
        let ok = json(&format!(
            r#"{{"name":"tn0123","payload":"{payload}","executionContextId":7}}"#
        ));
        let (context, message) = parse_binding_call(&ok, "tn0123").expect("aviso válido");
        assert_eq!(context, 7);
        assert!(matches!(message, Message::Identifier { .. }));
        // Otro nombre de enlace: se ignora.
        assert!(parse_binding_call(&ok, "tn9999").is_none());
        // Sin contexto o con contexto inválido.
        for bad in [
            format!(r#"{{"name":"tn0123","payload":"{payload}"}}"#),
            format!(r#"{{"name":"tn0123","payload":"{payload}","executionContextId":0}}"#),
            format!(r#"{{"name":"tn0123","payload":"{payload}","executionContextId":"7"}}"#),
            r#"{"name":"tn0123","payload":5,"executionContextId":7}"#.to_owned(),
        ] {
            assert!(parse_binding_call(&json(&bad), "tn0123").is_none(), "{bad}");
        }
    }

    fn installed(origin: &str) -> Installed {
        Installed {
            loader_id: "DOC1".to_owned(),
            context: 5,
            frame_id: FRAME.to_owned(),
            origin: origin.to_owned(),
        }
    }

    #[test]
    fn only_the_context_with_the_installed_script_is_trusted() {
        let watch = Watch::default();
        watch.contexts.borrow_mut().push((4, FRAME.to_owned()));
        watch.contexts.borrow_mut().push((5, FRAME.to_owned()));
        // Sin documento vigilado no se acepta ningún contexto, aunque sea del mundo.
        assert_eq!(watch.installed_in(5), None);
        *watch.doc.borrow_mut() = Some(installed(ORIGIN));
        assert_eq!(watch.installed_in(5), Some(installed(ORIGIN)));
        // El mismo mundo en otro documento del marco (otro contexto): no.
        assert_eq!(watch.installed_in(4), None);
        assert_eq!(watch.installed_in(6), None);
        // El contexto es de otro marco, o ya murió: tampoco.
        *watch.contexts.borrow_mut() = vec![(5, "HIJO9".to_owned())];
        assert_eq!(watch.installed_in(5), None);
        watch.contexts.borrow_mut().clear();
        assert_eq!(watch.installed_in(5), None);
        watch.contexts.borrow_mut().push((5, FRAME.to_owned()));
        assert!(watch.installed_in(5).is_some());
        watch.clear();
        assert_eq!(watch.installed_in(5), None);
    }

    #[test]
    fn parses_context_events() {
        let created = json(
            r#"{"context":{"id":5,"origin":"https://acceso.ejemplo.com","name":"tn-vigilante","uniqueId":"x","auxData":{"frameId":"MARCO1","isDefault":false,"type":"isolated"}}}"#,
        );
        let (id, frame) = parse_context_created(&created).expect("contexto");
        assert_eq!(id, 5);
        assert_eq!(frame, FRAME);
        // Otro mundo (el de fill.rs o la página): no interesa.
        let other = json(
            r#"{"context":{"id":6,"origin":"https://a.test","name":"tn-gestor","auxData":{"frameId":"MARCO1"}}}"#,
        );
        assert!(parse_context_created(&other).is_none());
        for bad in [
            r#"{"context":{"id":0,"origin":"https://a.test","name":"tn-vigilante","auxData":{"frameId":"M"}}}"#,
            r#"{"context":{"id":5,"origin":"https://a.test","name":"tn-vigilante"}}"#,
            r#"{"context":{"id":5,"origin":"https://a.test","name":"tn-vigilante-1","auxData":{"frameId":"M"}}}"#,
            r#"{"context":{"id":5,"origin":"https://a.test","name":"tn-vigilant","auxData":{"frameId":"M"}}}"#,
            r#"{"context":{"id":5,"origin":"https://a.test","name":"","auxData":{"frameId":"M"}}}"#,
            r#"{"context":{"id":5,"origin":"https://a.test","name":"tn-vigilante","auxData":{"frameId":"a b"}}}"#,
            r#"{}"#,
        ] {
            assert!(parse_context_created(&json(bad)).is_none(), "{bad}");
        }
        assert_eq!(
            parse_context_destroyed(&json(
                r#"{"executionContextId":5,"executionContextUniqueId":"x"}"#
            )),
            Some(5)
        );
        assert_eq!(
            parse_context_destroyed(&json(r#"{"executionContextId":-1}"#)),
            None
        );
        assert_eq!(parse_context_destroyed(&json("{}")), None);
    }

    #[test]
    fn a_flood_of_calls_and_submissions_is_dropped() {
        let rate = Rate::default();
        let start = Instant::now();
        for _ in 0..MAX_CALLS_PER_SECOND {
            assert!(rate.admits_call(start));
        }
        assert!(!rate.admits_call(start));
        assert!(!rate.admits_call(start + Duration::from_millis(900)));
        assert!(rate.admits_call(start + Duration::from_millis(1000)));

        let submit = || Message::Submitted {
            username: Zeroizing::new("ana".to_owned()),
            password: Zeroizing::new("x".to_owned()),
        };
        let first = || Message::Identifier {
            username: Zeroizing::new("ana".to_owned()),
        };
        assert!(rate.admits_message(&submit(), start));
        assert!(!rate.admits_message(&submit(), start + Duration::from_millis(999)));
        // El primer paso lleva su propia cuenta, y los avisos del panel no se frenan aquí.
        assert!(rate.admits_message(&first(), start));
        assert!(!rate.admits_message(&first(), start));
        assert!(rate.admits_message(&Message::Left, start));
        assert!(rate.admits_message(&submit(), start + MIN_SUBMIT_GAP));
    }

    #[test]
    fn the_panel_needs_the_same_document_still_there() {
        let doc = installed(ORIGIN);
        assert!(doc.is_current(&main_frame_of(ORIGIN, "DOC1")));
        // Se navegó entre medio: otro documento, del mismo sitio o de otro.
        assert!(!doc.is_current(&main_frame_of(ORIGIN, "DOC2")));
        assert!(!doc.is_current(&main_frame_of("https://otro.ejemplo.com", "DOC2")));
        assert!(!doc.is_current(&main_frame_of("https://otro.ejemplo.com", "DOC1")));
        // Otro marco principal.
        let mut otro = main_frame_of(ORIGIN, "DOC1");
        otro.id = "MARCO2".to_owned();
        assert!(!doc.is_current(&otro));
    }

    #[test]
    fn only_secure_origins_without_certificate_errors() {
        assert!(installed(ORIGIN).origin_ok(|_| false));
        for bad in ["null", "", "http://acceso.ejemplo.com", "file://", "://"] {
            assert!(!installed(bad).origin_ok(|_| false), "{bad}");
        }
        // Laboratorio local permitido.
        assert!(installed("http://127.0.0.1:18461").origin_ok(|_| false));
        // Error de certificado registrado para el host.
        assert!(!installed(ORIGIN).origin_ok(|origin| origin == ORIGIN));
    }

    #[test]
    fn binding_names_are_random_and_safe_to_embed() {
        let (a, b) = (random_name(), random_name());
        assert_ne!(a, b);
        for name in [&a, &b] {
            assert_eq!(name.len(), 34);
            assert!(name.starts_with("tn"));
            assert!(name.bytes().all(|c| c.is_ascii_alphanumeric()));
        }
        let expression = watch_expression(&a, ORIGIN);
        assert!(expression.ends_with(&format!("(\"{a}\")")));
        // Solo se instala en el documento con ese origen real; va como cadena JSON.
        assert!(expression.starts_with(&format!("self.origin!==\"{ORIGIN}\"?0:(function(B){{")));
        let odd = watch_expression(&a, "https://x\"+1");
        assert!(odd.starts_with(r#"self.origin!=="https://x\"+1"?0:("#));
    }

    #[test]
    fn script_listens_only_to_trusted_events_and_never_persists_or_polls() {
        for needed in [
            "isTrusted",
            "took(s)",
            "md!==e",
            "pointerdown",
            "window.top!==window",
            "'click'",
            "'submit'",
            "keydown",
            "vis(e)",
            "isOtp",
            "isId",
            // Un campo que la página pasa a texto con «mostrar» sigue siendo de contraseña.
            "seen.has(e)",
            "mark();foc(ev)",
        ] {
            assert!(WATCH_SCRIPT.contains(needed), "{needed}");
        }
        for banned in [
            "fetch(",
            "XMLHttpRequest",
            "sendBeacon",
            "WebSocket",
            "MutationObserver",
            "setInterval",
            "setTimeout",
            "requestAnimationFrame",
            "cookie",
            "localStorage",
            "focusin",
            "eval(",
            "location",
            ".origin",
        ] {
            assert!(!WATCH_SCRIPT.contains(banned), "{banned}");
        }
        // Cada escucha que manda datos o anota un gesto pasa por el chequeo de confianza (click,
        // submit, keydown y las dos del puntero); las demás solo cierran el panel.
        assert_eq!(WATCH_SCRIPT.matches("isTrusted").count(), 5);
        assert!(WATCH_SCRIPT.contains("!isOtp(e)&&vis(e)"));
        // El guion no manda un origen: solo tipo, usuario, contraseña, clase y rectángulo.
        assert!(WATCH_SCRIPT.contains("{t:'f',k:k,r:rect(e)}"));
        assert!(WATCH_SCRIPT.contains("m={t:'s',u:uv,p:p}"));
        assert!(WATCH_SCRIPT.contains("m={t:'i',u:f.value}"));
        // Los topes del guion son los de Rust.
        assert!(WATCH_SCRIPT.contains(&format!("MU={MAX_USER_BYTES},MP={MAX_PASSWORD_BYTES}")));
    }

    #[test]
    fn evaluate_params_carry_the_script_for_the_isolated_context() {
        let params = evaluate_params(&watch_expression("tnabc", ORIGIN), 9, true);
        let parsed = json(&params);
        assert_eq!(parsed.get("contextId").and_then(Json::as_i64), Some(9));
        assert_eq!(
            parsed.get("expression").and_then(Json::as_str),
            Some(watch_expression("tnabc", ORIGIN).as_str())
        );
    }

    #[test]
    fn debug_output_never_shows_content() {
        let events = [
            LoginWatchEvent::Submitted(CapturedLogin::new(
                ORIGIN.to_owned(),
                "ana@ejemplo.test".to_owned(),
                "clave-secreta".to_owned(),
            )),
            LoginWatchEvent::Identifier {
                origin: ORIGIN.to_owned(),
                username: Zeroizing::new("ana@ejemplo.test".to_owned()),
            },
            LoginWatchEvent::Focused {
                origin: ORIGIN.to_owned(),
                kind: LoginFieldKind::Password,
                rect: (1, 2, 3, 4),
            },
        ];
        for event in &events {
            let shown = format!("{event:?}");
            for secret in ["clave", "ana@", "ejemplo", "acceso"] {
                assert!(!shown.contains(secret), "{shown}");
            }
        }
        let message = parse_message(r#"{"t":"s","u":"ana@ejemplo.test","p":"clave-secreta"}"#);
        let shown = format!("{message:?}");
        assert!(
            !shown.contains("clave") && !shown.contains("ana@"),
            "{shown}"
        );
    }

    #[test]
    fn into_event_keeps_the_browser_origin() {
        let event = into_event(
            ORIGIN.to_owned(),
            Message::Submitted {
                username: Zeroizing::new("ana".to_owned()),
                password: Zeroizing::new("clave".to_owned()),
            },
        );
        let LoginWatchEvent::Submitted(captured) = event else {
            panic!("debía ser un envío");
        };
        assert_eq!(captured.origin(), ORIGIN);
        assert_eq!(captured.username(), "ana");
        assert_eq!(captured.password(), "clave");
    }
}

//! Avisos push sin el servicio de push del motor (1.15.0).
//!
//! WebView2 no trae servicio de push: `pushManager.subscribe()` falla con «AbortError:
//! Registration failed - push service error» (WebView2Feedback #5051). Dos piezas:
//!
//! - Gancho de página (`push.js`): `PushManager` le pide la suscripción a TECNO NAV por el canal
//!   de mensajes de la vista. Solo documentos principales y seguros; el origen sale de `Source`
//!   del evento, nunca del mensaje. Formato cerrado y tope de mensajes por segundo.
//! - Entrega ([`deliver`]): por el protocolo de depuración, como el botón «Push» de las
//!   herramientas de desarrollo. `ServiceWorker.enable` da el `registrationId` del alcance; el
//!   trabajador se busca entre los destinos (`Target.getTargets`) o se arranca
//!   (`ServiceWorker.startWorker`). Un trabajador arrancado así queda en pausa esperando al
//!   depurador: se engancha (`Target.attachToTarget`) y se suelta
//!   (`Runtime.runIfWaitingForDebugger`). En esa sesión se pone un gancho en `showNotification`
//!   (el motor no muestra los avisos de un trabajador ni dispara `NotificationReceived`), se
//!   entrega el push con `ServiceWorker.deliverPushMessage` (un `PushEvent` de verdad: corre el
//!   código de la página sin cambios) y se leen los avisos que pidió. Medido en laboratorio el
//!   2026-12-03 con el motor 158 (`examples/spike_push.rs`).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::ICoreWebView2,
};
use windows::core::HSTRING;

use crate::fill::{Json, is_secure_origin, parse_json, push_json_string};

use super::{
    DevToolsSubscription, Result, Shared, detach_session, devtools_call, devtools_call_for_session,
    devtools_subscribe,
};

const SCRIPT: &str = include_str!("push.js");
const INTERNAL_MARK: &str = "@INTERNO@";
const MAX_MESSAGE_BYTES: usize = 4 * 1024;
const MAX_SCOPE: usize = 2048;
const MAX_KEY: usize = 200;
const MAX_MESSAGES_PER_SECOND: u32 = 20;
/// Avisos que se leen por cada push.
const MAX_NOTICES: usize = 5;
/// Intentos de `Runtime.evaluate` mientras el trabajador termina de arrancar.
const MAX_EVALUATE_TRIES: u32 = 50;
/// Intentos de encontrar el trabajador recién arrancado entre los destinos.
const MAX_TARGET_TRIES: u32 = 50;

/// Qué pide la página.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushAsk {
    /// `subscribe()` con la clave del servidor de la página (base64url).
    Subscribe { server_key: String },
    /// `getSubscription()`.
    Get,
    /// `unsubscribe()`.
    Unsubscribe,
}

/// Pedido de una página.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushRequest {
    /// Número del pedido en el documento (para responder).
    pub id: u32,
    /// Origen de la página.
    pub origin: String,
    /// Alcance del trabajador de servicio (`registration.scope`), dentro del origen.
    pub scope: String,
    pub ask: PushAsk,
}

/// Aviso que pidió el trabajador de la página con `showNotification`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PushNotice {
    pub title: String,
    pub body: String,
    pub tag: String,
    /// Dirección que trae `data` (`url`, `link`, `click_action`...), tal cual; puede ser relativa.
    pub url: String,
    pub icon: String,
}

type Handler = Rc<RefCell<dyn FnMut(PushRequest)>>;
type Early = Rc<dyn Fn(&str) -> bool>;

/// Cómo llega el gancho a cada documento (1.15.1). Registrado por documento (`AddScript...`),
/// el motor lo entrega a cada marco de la página y retrasa `DOMContentLoaded` (+37 % con 25
/// marcos, auditoría del 2026-12-03). Por eso solo se registra mientras la vista navega en un
/// origen con suscripción guardada (`early`): ahí la página puede pedir su suscripción apenas
/// arranca. En el resto de páginas seguras se pone con `ExecuteScript` en el documento
/// principal al llegar `ContentLoading`, antes de que la página termine de registrar su
/// trabajador y pueda suscribirse.
#[derive(Default)]
pub(crate) struct PushHook {
    handler: RefCell<Option<Handler>>,
    early: RefCell<Option<Early>>,
    text: RefCell<Option<HSTRING>>,
    /// Se pidió registrar el gancho por documento (origen con suscripción).
    early_on: Cell<bool>,
    /// Identificador del registro, cuando el motor lo confirmó.
    script: RefCell<Option<String>>,
    generation: Cell<u64>,
    second: Cell<Option<Instant>>,
    messages: Cell<u32>,
    delivery: RefCell<Option<Rc<RefCell<Delivery>>>>,
}

impl PushHook {
    /// Suelta todo sin tocar el motor (cierre de la vista).
    pub(crate) fn clear(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.handler.borrow_mut().take();
        self.early.borrow_mut().take();
        self.text.borrow_mut().take();
        self.early_on.set(false);
        self.script.borrow_mut().take();
        let delivery = self.delivery.borrow_mut().take();
        if let Some(delivery) = delivery
            && let Ok(mut d) = delivery.try_borrow_mut()
            && let Some(done) = d.done.take()
        {
            d.subs.clear();
            done(Err("la vista se cerró".to_owned()));
        }
    }

    fn admits_message(&self, now: Instant) -> bool {
        let same = self
            .second
            .get()
            .is_some_and(|start| now.saturating_duration_since(start) < Duration::from_secs(1));
        if !same {
            self.second.set(Some(now));
            self.messages.set(0);
        }
        let messages = self.messages.get().saturating_add(1);
        self.messages.set(messages);
        messages <= MAX_MESSAGES_PER_SECOND
    }
}

// ---------------------------------------------------------------------------------------------
// Gancho de página
// ---------------------------------------------------------------------------------------------

/// Enciende el gancho: en el documento actual ya, y en los siguientes según [`PushHook`].
/// `early` dice si un origen tiene suscripción guardada. Repetirlo solo cambia el manejador.
pub(crate) fn enable(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    handler: impl FnMut(PushRequest) + 'static,
    early: impl Fn(&str) -> bool + 'static,
) -> Result<()> {
    let hook = &shared.push;
    *hook.early.borrow_mut() = Some(Rc::new(early));
    let was_on = hook
        .handler
        .borrow_mut()
        .replace(Rc::new(RefCell::new(handler)))
        .is_some();
    if was_on {
        return Ok(());
    }
    let internal = shared.internal_origin.borrow().clone().unwrap_or_default();
    let script = HSTRING::from(SCRIPT.replace(INTERNAL_MARK, internal.trim_end_matches('/')));
    *hook.text.borrow_mut() = Some(script.clone());
    let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
    // SAFETY: interfaz COM y manejador válidos en su hilo; la cadena vive durante la llamada.
    unsafe { core.ExecuteScript(&script, &done) }?;
    Ok(())
}

/// Navegación nueva del marco principal hacia `url`: registra el gancho por documento si el
/// origen tiene suscripción guardada, o lo quita si no.
pub(crate) fn navigation_starting(core: &ICoreWebView2, shared: &Rc<Shared>, url: &str) {
    let hook = &shared.push;
    if hook.handler.borrow().is_none() {
        return;
    }
    let early = hook.early.borrow().clone();
    let want = origin_of(url).is_some_and(|origin| early.is_some_and(|early| early(&origin)));
    if want == hook.early_on.get() {
        return;
    }
    hook.early_on.set(want);
    let generation = hook.generation.get().wrapping_add(1);
    hook.generation.set(generation);
    let old = hook.script.borrow_mut().take();
    if let Some(id) = old {
        remove_script(core, &id);
    }
    if !want {
        return;
    }
    let Some(script) = hook.text.borrow().clone() else {
        return;
    };
    let weak = Rc::downgrade(shared);
    let c = core.clone();
    let added =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id| {
            if result.is_err() {
                log::warn!("push: el motor no registró el gancho");
                return Ok(());
            }
            match weak.upgrade() {
                Some(shared) if shared.push.generation.get() == generation => {
                    *shared.push.script.borrow_mut() = Some(id);
                }
                _ => remove_script(&c, &id),
            }
            Ok(())
        }));
    // SAFETY: interfaz COM y manejador válidos en su hilo; la cadena vive durante la llamada.
    if unsafe { core.AddScriptToExecuteOnDocumentCreated(&script, &added) }.is_err() {
        log::warn!("push: el motor no registró el gancho");
    }
}

/// El documento nuevo empezó a cargar: si el gancho no está registrado por documento (o el
/// registro aún no se confirmó), se pone en el documento principal. El guion se ignora a sí
/// mismo si ya está puesto, si el documento no es seguro o si es una página interna.
pub(crate) fn content_loading(core: &ICoreWebView2, shared: &Shared) {
    let hook = &shared.push;
    if hook.handler.borrow().is_none() || hook.script.borrow().is_some() {
        return;
    }
    let Some(script) = hook.text.borrow().clone() else {
        return;
    };
    let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
    // SAFETY: interfaz COM y manejador válidos en su hilo; la cadena vive durante la llamada.
    if unsafe { core.ExecuteScript(&script, &done) }.is_err() {
        log::warn!("push: no se pudo poner el gancho en la página");
    }
}

fn remove_script(core: &ICoreWebView2, id: &str) {
    // SAFETY: interfaz COM válida en su hilo; la cadena vive durante la llamada.
    let _ = unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id)) };
}

/// Apaga el gancho de los documentos nuevos.
pub(crate) fn disable(core: &ICoreWebView2, shared: &Rc<Shared>) {
    let hook = &shared.push;
    if hook.handler.borrow_mut().take().is_none() {
        return;
    }
    hook.early.borrow_mut().take();
    hook.text.borrow_mut().take();
    hook.early_on.set(false);
    hook.generation.set(hook.generation.get().wrapping_add(1));
    let script = hook.script.borrow_mut().take();
    if let Some(id) = script {
        remove_script(core, &id);
    }
}

/// Origen de un documento seguro (`https`, o `http://localhost`).
fn origin_of(source: &str) -> Option<String> {
    let start = source.find("://")? + 3;
    let rest = source.get(start..)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = source.get(..start + end)?.to_ascii_lowercase();
    let host = origin.get(start..)?.split(':').next()?;
    let https = origin.starts_with("https://");
    (is_secure_origin(&origin) && (https || host == "localhost")).then_some(origin)
}

/// ¿Puede ser para aquí un mensaje de `source`? Se pregunta antes de leerlo.
pub(crate) fn wants(shared: &Shared, source: &str) -> bool {
    shared.push.handler.borrow().is_some()
        && origin_of(source).is_some_and(|origin| !crate::cert::blocked(shared, &origin))
        && shared.push.admits_message(Instant::now())
}

fn valid_key(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_KEY
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Analiza un mensaje del gancho: `(id, alcance, pedido)`.
fn parse(text: &str) -> Option<(u32, String, PushAsk)> {
    if text.len() > MAX_MESSAGE_BYTES || !text.contains("\"tnpu\"") {
        return None;
    }
    let json = parse_json(text)?;
    let Json::Obj(fields) = &json else {
        return None;
    };
    let id = u32::try_from(json.get("tnpu")?.as_i64()?).ok()?;
    let scope = json.get("sc")?.as_str()?.to_owned();
    let kind = json.get("t")?.as_str()?;
    let ask = match kind {
        "s" => {
            let key = json.get("k")?.as_str()?;
            if fields.len() != 4 || !valid_key(key) {
                return None;
            }
            PushAsk::Subscribe {
                server_key: key.to_owned(),
            }
        }
        "g" | "d" if fields.len() == 3 => {
            if kind == "g" {
                PushAsk::Get
            } else {
                PushAsk::Unsubscribe
            }
        }
        _ => return None,
    };
    (id != 0 && scope.len() <= MAX_SCOPE).then_some((id, scope, ask))
}

/// Atiende un mensaje de una página. `false` si no es del gancho.
pub(crate) fn on_message(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    source: &str,
    text: &str,
) -> bool {
    let Some((id, scope, ask)) = parse(text) else {
        return false;
    };
    let Some(origin) = origin_of(source) else {
        return true;
    };
    // El alcance tiene que ser del mismo origen que el documento.
    if !scope
        .to_ascii_lowercase()
        .starts_with(&format!("{origin}/"))
    {
        reply(core, id, None, Some(("SecurityError", "scope")));
        return true;
    }
    let handler = shared.push.handler.borrow().clone();
    match handler {
        Some(handler) => {
            if let Ok(mut handler) = handler.try_borrow_mut() {
                handler(PushRequest {
                    id,
                    origin,
                    scope,
                    ask,
                });
            }
        }
        None => reply(core, id, None, Some(("AbortError", "Registration failed"))),
    }
    true
}

/// Responde a un pedido de la página: `result` es el JSON de la suscripción (o `null`); `error`,
/// el nombre del `DOMException` y su mensaje.
pub(crate) fn reply(
    core: &ICoreWebView2,
    id: u32,
    result: Option<&str>,
    error: Option<(&str, &str)>,
) {
    let mut json = format!("{{\"tnpu\":{id},\"r\":");
    match result {
        Some(result) if parse_json(result).is_some() => json.push_str(result),
        _ => json.push_str("null"),
    }
    if let Some((name, message)) = error {
        json.push_str(",\"e\":");
        push_json_string(&mut json, name);
        json.push_str(",\"m\":");
        push_json_string(&mut json, message);
    }
    json.push('}');
    // SAFETY: interfaz COM válida usada en su hilo; la cadena vive durante la llamada.
    if unsafe { core.PostWebMessageAsJson(&HSTRING::from(json)) }.is_err() {
        log::warn!("push: no se pudo responder a la página");
    }
}

// ---------------------------------------------------------------------------------------------
// Entrega
// ---------------------------------------------------------------------------------------------

/// Gancho en el trabajador: guarda lo que pida `showNotification` y lo deja seguir.
const HOOK: &str = r#"(function(){var g=self;if(g.__tnAvisos)return 'ya';g.__tnAvisos=[];var R=ServiceWorkerRegistration.prototype,show=R.showNotification;R.showNotification=function(title,o){try{o=o||{};var d=o.data,u='',n=d&&d.notification,f=d&&d.FCM_MSG&&d.FCM_MSG.notification;if(d&&typeof d==='object'){u=d.url||d.link||d.href||d.click_action||d.clickAction||(n&&(n.click_action||n.url))||(f&&f.click_action)||'';}else if(typeof d==='string'&&/^https?:\/\//.test(d)){u=d;}var s=function(v,m){return String(v==null?'':v).slice(0,m);};g.__tnAvisos.push({t:s(title,300),b:s(o.body,1000),g:s(o.tag,200),u:s(u,2048),i:s(o.icon,2048)});if(g.__tnListo){g.__tnListo();}}catch(e){}return Reflect.apply(show,this,arguments);};return 'ok';})()"#;

/// Espera el primer aviso (hasta 8 s) y devuelve los guardados como texto JSON.
const COLLECT: &str = r#"new Promise(function(r){var g=self;if(g.__tnAvisos&&g.__tnAvisos.length){r();return;}g.__tnListo=r;setTimeout(r,8000);}).then(function(){return new Promise(function(r){setTimeout(r,300);});}).then(function(){var a=self.__tnAvisos||[];self.__tnAvisos=[];self.__tnListo=null;return JSON.stringify(a.slice(0,5));})"#;

type Done = Box<dyn FnOnce(std::result::Result<Vec<PushNotice>, String>)>;

pub(crate) struct Delivery {
    core: ICoreWebView2,
    scope: String,
    origin: String,
    data: String,
    registration: Option<String>,
    started: bool,
    attaching: bool,
    session: Option<String>,
    subs: Vec<DevToolsSubscription>,
    done: Option<Done>,
}

fn json_string(text: &str) -> String {
    let mut out = String::new();
    push_json_string(&mut out, text);
    out
}

/// Entrega `data` (el contenido ya descifrado) al trabajador del alcance `scope`. `done` recibe
/// los avisos que pidió la página. Una entrega a la vez por vista.
pub(crate) fn deliver(
    core: &ICoreWebView2,
    shared: &Rc<Shared>,
    scope: &str,
    data: &str,
    done: impl FnOnce(std::result::Result<Vec<PushNotice>, String>) + 'static,
) {
    if shared.push.delivery.borrow().is_some() {
        done(Err("ya hay una entrega en curso".to_owned()));
        return;
    }
    let Some(origin) = crate::worker::origin(scope).map(str::to_owned) else {
        done(Err("alcance no válido".to_owned()));
        return;
    };
    let delivery = Rc::new(RefCell::new(Delivery {
        core: core.clone(),
        scope: scope.to_owned(),
        origin,
        data: data.to_owned(),
        registration: None,
        started: false,
        attaching: false,
        session: None,
        subs: Vec::new(),
        done: Some(Box::new(done)),
    }));
    *shared.push.delivery.borrow_mut() = Some(delivery.clone());
    let weak = Rc::downgrade(shared);
    let d = delivery.clone();
    let sub = devtools_subscribe(
        core,
        "ServiceWorker.workerRegistrationUpdated",
        move |json| {
            on_registrations(&d, &weak, &json);
        },
    );
    match sub {
        Ok(sub) => delivery.borrow_mut().subs.push(sub),
        Err(_) => {
            finish(shared, Err("sin protocolo de depuración".to_owned()));
            return;
        }
    }
    let weak = Rc::downgrade(shared);
    let sent = devtools_call(core, "ServiceWorker.enable", "{}", move |result| {
        if result.is_err()
            && let Some(shared) = weak.upgrade()
        {
            finish(&shared, Err("ServiceWorker.enable".to_owned()));
        }
    });
    if sent.is_err() {
        finish(shared, Err("ServiceWorker.enable".to_owned()));
    }
}

/// Corta la entrega en curso (se pasó el plazo).
pub(crate) fn cancel(shared: &Rc<Shared>) {
    finish(shared, Err("se pasó el plazo".to_owned()));
}

fn finish(shared: &Rc<Shared>, result: std::result::Result<Vec<PushNotice>, String>) {
    let delivery = shared.push.delivery.borrow_mut().take();
    let Some(delivery) = delivery else {
        return;
    };
    let (core, session, done, subs) = {
        let mut d = delivery.borrow_mut();
        (
            d.core.clone(),
            d.session.take(),
            d.done.take(),
            std::mem::take(&mut d.subs),
        )
    };
    drop(subs);
    if let Some(session) = session {
        detach_session(&core, &session);
    }
    let _ = devtools_call(&core, "ServiceWorker.disable", "{}", |_| {});
    if let Some(done) = done {
        done(result);
    }
}

fn on_registrations(delivery: &Rc<RefCell<Delivery>>, weak: &std::rc::Weak<Shared>, json: &str) {
    let Some(shared) = weak.upgrade() else {
        return;
    };
    if delivery.borrow().registration.is_some() {
        return;
    }
    let scope = delivery.borrow().scope.clone();
    let found = parse_json(json).and_then(|json| {
        let Json::Arr(list) = json.get("registrations")? else {
            return None;
        };
        list.iter().find_map(|reg| {
            let same = reg.get("scopeURL")?.as_str()? == scope;
            let alive = reg.get("isDeleted").and_then(Json::as_bool) != Some(true);
            (same && alive).then(|| reg.get("registrationId")?.as_str().map(str::to_owned))?
        })
    });
    match found {
        Some(id) => {
            delivery.borrow_mut().registration = Some(id);
            find_target(delivery, &shared, 0);
        }
        // El primer aviso trae todos los registros; si no está, la página ya no tiene trabajador.
        None => finish(
            &shared,
            Err("la página no tiene trabajador de servicio".to_owned()),
        ),
    }
}

/// Busca el trabajador del origen entre los destinos; si no está, lo arranca y vuelve a buscar.
fn find_target(delivery: &Rc<RefCell<Delivery>>, shared: &Rc<Shared>, tries: u32) {
    let (core, origin) = {
        let d = delivery.borrow();
        (d.core.clone(), d.origin.clone())
    };
    let weak = Rc::downgrade(shared);
    let d = delivery.clone();
    let sent = devtools_call(&core, "Target.getTargets", "{}", move |result| {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        let prefix = format!("{origin}/");
        let target = result.ok().and_then(|json| {
            let json = parse_json(&json)?;
            let Json::Arr(list) = json.get("targetInfos")? else {
                return None;
            };
            list.iter().find_map(|t| {
                let worker = t.get("type")?.as_str()? == "service_worker";
                let url = t.get("url")?.as_str()?;
                (worker && url.starts_with(&prefix))
                    .then(|| t.get("targetId")?.as_str().map(str::to_owned))?
            })
        });
        if let Some(target) = target {
            attach(&d, &shared, &target);
            return;
        }
        if tries >= MAX_TARGET_TRIES {
            finish(&shared, Err("el trabajador no arrancó".to_owned()));
            return;
        }
        let start = !d.borrow().started;
        if start {
            d.borrow_mut().started = true;
            let scope = d.borrow().scope.clone();
            let params = format!("{{\"scopeURL\":{}}}", json_string(&scope));
            let weak = Rc::downgrade(&shared);
            let d2 = d.clone();
            let core = d.borrow().core.clone();
            let sent = devtools_call(&core, "ServiceWorker.startWorker", &params, move |_| {
                if let Some(shared) = weak.upgrade() {
                    find_target(&d2, &shared, tries + 1);
                }
            });
            if sent.is_err() {
                finish(&shared, Err("ServiceWorker.startWorker".to_owned()));
            }
        } else {
            find_target(&d, &shared, tries + 1);
        }
    });
    if sent.is_err() {
        finish(shared, Err("Target.getTargets".to_owned()));
    }
}

fn attach(delivery: &Rc<RefCell<Delivery>>, shared: &Rc<Shared>, target: &str) {
    if std::mem::replace(&mut delivery.borrow_mut().attaching, true) {
        return;
    }
    let core = delivery.borrow().core.clone();
    let params = format!("{{\"targetId\":{},\"flatten\":true}}", json_string(target));
    let weak = Rc::downgrade(shared);
    let d = delivery.clone();
    let sent = devtools_call(&core, "Target.attachToTarget", &params, move |result| {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        let session = result
            .ok()
            .and_then(|json| crate::worker::token_field(&json, "sessionId"));
        let Some(session) = session else {
            finish(&shared, Err("Target.attachToTarget".to_owned()));
            return;
        };
        d.borrow_mut().session = Some(session.clone());
        let weak = Rc::downgrade(&shared);
        let d2 = d.clone();
        let core = d.borrow().core.clone();
        // Si el trabajador espera al depurador, sigue; si ya corría, no pasa nada.
        let sent = devtools_call_for_session(
            &core,
            &session,
            "Runtime.runIfWaitingForDebugger",
            "{}",
            move |_| {
                if let Some(shared) = weak.upgrade() {
                    hook(&d2, &shared, 0);
                }
            },
        );
        if sent.is_err() {
            finish(&shared, Err("Runtime.runIfWaitingForDebugger".to_owned()));
        }
    });
    if sent.is_err() {
        finish(shared, Err("Target.attachToTarget".to_owned()));
    }
}

fn evaluate(
    delivery: &Rc<RefCell<Delivery>>,
    expression: &str,
    wait: bool,
    done: impl FnOnce(Option<String>) + 'static,
) -> bool {
    let (core, session) = {
        let d = delivery.borrow();
        (d.core.clone(), d.session.clone())
    };
    let Some(session) = session else {
        return false;
    };
    let params = format!(
        "{{\"expression\":{},\"awaitPromise\":{wait},\"returnByValue\":true}}",
        json_string(expression)
    );
    devtools_call_for_session(
        &core,
        &session,
        "Runtime.evaluate",
        &params,
        move |result| {
            let value = result.ok().and_then(|json| {
                let json = parse_json(&json)?;
                if json.get("exceptionDetails").is_some() {
                    return None;
                }
                json.path(&["result", "value"])?.as_str().map(str::to_owned)
            });
            done(value);
        },
    )
    .is_ok()
}

/// Pone el gancho de avisos; mientras el trabajador termina de arrancar, se reintenta.
fn hook(delivery: &Rc<RefCell<Delivery>>, shared: &Rc<Shared>, tries: u32) {
    let weak = Rc::downgrade(shared);
    let d = delivery.clone();
    let sent = evaluate(delivery, HOOK, false, move |value| {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        match value {
            Some(_) => push(&d, &shared),
            None if tries < MAX_EVALUATE_TRIES => hook(&d, &shared, tries + 1),
            None => finish(&shared, Err("no se pudo preparar el trabajador".to_owned())),
        }
    });
    if !sent {
        finish(shared, Err("Runtime.evaluate".to_owned()));
    }
}

fn push(delivery: &Rc<RefCell<Delivery>>, shared: &Rc<Shared>) {
    let (core, params) = {
        let d = delivery.borrow();
        let Some(registration) = d.registration.as_deref() else {
            return;
        };
        (
            d.core.clone(),
            format!(
                "{{\"origin\":{},\"registrationId\":{},\"data\":{}}}",
                json_string(&format!("{}/", d.origin)),
                json_string(registration),
                json_string(&d.data)
            ),
        )
    };
    let weak = Rc::downgrade(shared);
    let d = delivery.clone();
    let sent = devtools_call(
        &core,
        "ServiceWorker.deliverPushMessage",
        &params,
        move |result| {
            let Some(shared) = weak.upgrade() else {
                return;
            };
            if result.is_err() {
                finish(&shared, Err("ServiceWorker.deliverPushMessage".to_owned()));
                return;
            }
            collect(&d, &shared);
        },
    );
    if sent.is_err() {
        finish(shared, Err("ServiceWorker.deliverPushMessage".to_owned()));
    }
}

fn collect(delivery: &Rc<RefCell<Delivery>>, shared: &Rc<Shared>) {
    let weak = Rc::downgrade(shared);
    let sent = evaluate(delivery, COLLECT, true, move |value| {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        let notices = value.map(|text| parse_notices(&text)).unwrap_or_default();
        finish(&shared, Ok(notices));
    });
    if !sent {
        finish(shared, Err("Runtime.evaluate".to_owned()));
    }
}

fn parse_notices(text: &str) -> Vec<PushNotice> {
    let Some(Json::Arr(list)) = parse_json(text) else {
        return Vec::new();
    };
    let field = |item: &Json, key: &str| {
        item.get(key)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    list.iter()
        .take(MAX_NOTICES)
        .map(|item| PushNotice {
            title: field(item, "t"),
            body: field(item, "b"),
            tag: field(item, "g"),
            url: field(item, "u"),
            icon: field(item, "i"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_page_messages() {
        assert_eq!(
            parse(r#"{"tnpu":3,"t":"s","sc":"https://a.ejemplo/","k":"BEl6-_"}"#),
            Some((
                3,
                "https://a.ejemplo/".to_owned(),
                PushAsk::Subscribe {
                    server_key: "BEl6-_".to_owned()
                }
            ))
        );
        assert_eq!(
            parse(r#"{"tnpu":4,"t":"g","sc":"https://a.ejemplo/"}"#).map(|m| m.2),
            Some(PushAsk::Get)
        );
        assert_eq!(
            parse(r#"{"tnpu":4,"t":"d","sc":"https://a.ejemplo/"}"#).map(|m| m.2),
            Some(PushAsk::Unsubscribe)
        );
        // Campos de más, clave rara, id cero o tipo desconocido: no es del gancho.
        assert!(parse(r#"{"tnpu":4,"t":"g","sc":"x","otro":1}"#).is_none());
        assert!(parse(r#"{"tnpu":4,"t":"s","sc":"x","k":"a b"}"#).is_none());
        assert!(parse(r#"{"tnpu":0,"t":"g","sc":"x"}"#).is_none());
        assert!(parse(r#"{"tnpu":1,"t":"z","sc":"x"}"#).is_none());
        assert!(parse(r#"{"tnpk":1}"#).is_none());
    }

    #[test]
    fn origins_are_secure_only() {
        assert_eq!(
            origin_of("https://Intranet.Ejemplo.com/inicio?x=1").as_deref(),
            Some("https://intranet.ejemplo.com")
        );
        assert_eq!(
            origin_of("http://localhost:8080/").as_deref(),
            Some("http://localhost:8080")
        );
        assert_eq!(origin_of("http://sitio.ejemplo/"), None);
    }

    #[test]
    fn parses_notices() {
        let notices = parse_notices(
            r#"[{"t":"Hola","b":"Texto","g":"x","u":"/bandeja","i":""},{"t":"Dos"}]"#,
        );
        assert_eq!(notices.len(), 2);
        assert_eq!(notices[0].title, "Hola");
        assert_eq!(notices[0].url, "/bandeja");
        assert_eq!(notices[1].body, "");
        assert!(parse_notices("nada").is_empty());
    }
}

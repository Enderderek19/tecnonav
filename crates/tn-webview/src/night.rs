//! Modo nocturno de las páginas: el oscurecido propio del motor, encendido por vista.
//!
//! Chromium ya sabe oscurecer lo que no trae modo nocturno (`Emulation.setAutoDarkModeOverride`)
//! y respeta las páginas que sí lo traen. Se pone y se quita sin recargar.
//!
//! El motor deja claras tres clases de página: las que dicen traer modo nocturno y no lo traen, las
//! que piden «solo claro» y los fondos con imagen. Y oscurece de más una cuarta: la que ya es oscura
//! sin declararlo (WhatsApp con su tema oscuro), a la que le invierte fotos e íconos claros; a esa
//! se la declara oscura y la deja como está. Para todas corre `night.js` en el documento
//! principal, solo con el modo puesto: suma una hoja de estilo propia y una marca en cada elemento
//! que oscurece. La página puede verlo, y lo más que consigue es quitárselo a sí misma. En las
//! páginas internas no corre: solo se les pide su modo nocturno.
//!
//! Los marcos de otro sitio viven en otro proceso y no reciben el ajuste de la página. Para
//! ellos se abre una sesión hija sobre la propia página (como en `worker.rs`) que se adjunta
//! sola a esos marcos, y solo a esos: ni trabajadores ni otras pestañas. La sesión vive mientras
//! el modo esté puesto en esta vista; al quitarlo se suelta y con ella se sueltan los marcos.
//! No hay temporizadores ni sondeos: todo lo mueven los avisos del motor.
//!
//! Trampa del motor: cuando una sesión de depuración se suelta (un marco que desaparece, la
//! herramienta F12 que se cierra), borra el ajuste de todo su proceso de página, aunque otra
//! sesión lo tenga puesto. Por eso se vuelve a poner cuando se va un marco y al llegar cada
//! documento ([`refresh`]).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use webview2_com::{ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2};
use windows::core::HSTRING;

use super::{
    DevToolsSubscription, Result, Shared, accept_message, detach_session, devtools_call,
    devtools_call_for_session, devtools_subscribe_in, read_string, worker::token_field,
};

/// Función del ajuste de página; recibe si se pone o se quita.
const PAGE_SCRIPT: &str = include_str!("night.js");

const DARK: &str = "Emulation.setAutoDarkModeOverride";
const MEDIA: &str = "Emulation.setEmulatedMedia";
const AUTO_ATTACH: &str = "Target.setAutoAttach";

const DARK_ON: &str = r#"{"enabled":true}"#;
/// Sin el campo, el motor vuelve a su valor de siempre.
const DARK_OFF: &str = "{}";
const MEDIA_ON: &str = r#"{"features":[{"name":"prefers-color-scheme","value":"dark"}]}"#;
const MEDIA_OFF: &str = r#"{"features":[{"name":"prefers-color-scheme","value":""}]}"#;
/// Solo marcos, sin detenerlos.
const ATTACH_FRAMES: &str = r#"{"autoAttach":true,"waitForDebuggerOnStart":false,"flatten":true,"filter":[{"type":"iframe","exclude":false}]}"#;

/// Marcos de otro sitio que se siguen a la vez en una vista. Pasado el tope, los demás quedan
/// como los pinte su página.
const MAX_FRAMES: usize = 64;

/// Estado del modo nocturno de una vista.
#[derive(Default)]
pub(crate) struct Night {
    on: Cell<bool>,
    /// Sube en cada cambio: una respuesta de un encendido anterior se descarta.
    turn: Cell<u32>,
    /// Sesión hija sobre la página, dueña de las de los marcos.
    session: RefCell<Option<String>>,
    /// Sesiones de los marcos adjuntados.
    frames: RefCell<Vec<String>>,
    subscriptions: RefCell<Vec<DevToolsSubscription>>,
    /// Se está volviendo a poner el ajuste.
    refreshing: Cell<bool>,
    /// Se fue otro marco mientras tanto: hay que repetir.
    again: Cell<bool>,
}

impl Night {
    /// ¿El aviso salió de una sesión nuestra (la de la página o la de un marco)?
    fn owns(&self, session: &str) -> bool {
        self.session.borrow().as_deref() == Some(session)
            || self.frames.borrow().iter().any(|frame| frame == session)
    }
}

/// Pone o quita el modo nocturno. Repetir el mismo valor no hace nada y devuelve `false`.
pub(crate) fn set(core: &ICoreWebView2, shared: &Rc<Shared>, on: bool) -> Result<bool> {
    let night = &shared.night;
    if night.on.get() == on {
        return Ok(false);
    }
    night.turn.set(night.turn.get().wrapping_add(1));
    if on {
        devtools_call(core, DARK, DARK_ON, warn_if_failed)?;
        devtools_call(core, MEDIA, MEDIA_ON, warn_if_failed)?;
        night.on.set(true);
        follow_frames(core, shared);
        tune_page(core, shared, true);
        return Ok(true);
    }
    tune_page(core, shared, false);
    night.on.set(false);
    night.frames.borrow_mut().clear();
    let subscriptions = std::mem::take(&mut *night.subscriptions.borrow_mut());
    drop(subscriptions);
    let session = night.session.borrow_mut().take();
    if let Some(session) = session {
        detach_session(core, &session);
    }
    devtools_call(core, DARK, DARK_OFF, warn_if_failed)?;
    devtools_call(core, MEDIA, MEDIA_OFF, warn_if_failed)?;
    Ok(true)
}

/// Terminó de armarse o de cargar el documento principal: ajusta lo que el motor no oscurece.
pub(crate) fn page_ready(core: &ICoreWebView2, shared: &Shared) {
    if shared.night.on.get() {
        tune_page(core, shared, true);
    }
}

/// Corre `night.js` en el documento actual. Las páginas internas no llevan nada.
fn tune_page(core: &ICoreWebView2, shared: &Shared, on: bool) {
    // SAFETY: interfaz COM válida en su hilo; el puntero es de la función de lectura.
    let source = read_string(|out| unsafe { core.Source(out) }).unwrap_or_default();
    if accept_message(&source, shared.internal_origin.borrow().as_deref(), 0) {
        return;
    }
    let script = HSTRING::from(format!("{}({on})", PAGE_SCRIPT.trim_end()));
    let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
    // SAFETY: interfaz COM y manejador válidos en su hilo; la cadena vive durante la llamada.
    if unsafe { core.ExecuteScript(&script, &done) }.is_err() {
        log::warn!("modo nocturno: no se pudo ajustar la página");
    }
}

/// Vuelve a poner el ajuste en la página y en sus marcos, si el modo está puesto. Los pedidos
/// que llegan mientras el motor responde se juntan en uno solo.
pub(crate) fn refresh(core: &ICoreWebView2, shared: &Rc<Shared>) {
    let night = &shared.night;
    if !night.on.get() {
        return;
    }
    if night.refreshing.replace(true) {
        night.again.set(true);
        return;
    }
    let weak = Rc::downgrade(shared);
    let c = core.clone();
    let sent = devtools_call(core, MEDIA, MEDIA_ON, |_| {}).and_then(|()| {
        devtools_call(core, DARK, DARK_ON, move |_| {
            let Some(shared) = weak.upgrade() else {
                return;
            };
            let night = &shared.night;
            night.refreshing.set(false);
            if night.again.replace(false) {
                refresh(&c, &shared);
            } else if night.on.get() {
                for session in night.frames.borrow().iter() {
                    for (method, params) in [(MEDIA, MEDIA_ON), (DARK, DARK_ON)] {
                        let _ = devtools_call_for_session(&c, session, method, params, |_| {});
                    }
                }
            }
        })
    });
    if sent.is_err() {
        night.refreshing.set(false);
    }
}

fn warn_if_failed(result: std::result::Result<String, String>) {
    if let Err(err) = result {
        log::warn!("modo nocturno: el motor no aceptó el cambio: {err}");
    }
}

/// Abre la sesión que alcanza los marcos de otro sitio. Si algo falla, la página queda
/// oscurecida y esos marcos no.
fn follow_frames(core: &ICoreWebView2, shared: &Rc<Shared>) {
    let turn = shared.night.turn.get();
    if let Err(err) = subscribe(core, shared) {
        log::warn!("modo nocturno: sin avisos de marcos: {err}");
        return;
    }
    // Débil: la respuesta puede llegar con la vista ya cerrada.
    let weak = Rc::downgrade(shared);
    let c = core.clone();
    let asked = devtools_call(core, "Target.getTargetInfo", "{}", move |info| {
        let target = info.ok().and_then(|json| token_field(&json, "targetId"));
        let (Some(shared), Some(target)) = (weak.upgrade(), target) else {
            return;
        };
        if shared.night.turn.get() != turn {
            return;
        }
        let params = format!(r#"{{"targetId":"{target}","flatten":true}}"#);
        let weak = Rc::downgrade(&shared);
        let attach_core = c.clone();
        let _ = devtools_call(&c, "Target.attachToTarget", &params, move |attached| {
            let session = attached
                .ok()
                .and_then(|json| token_field(&json, "sessionId"));
            let (Some(shared), Some(session)) = (weak.upgrade(), session) else {
                return;
            };
            // Se quitó mientras tanto.
            if shared.night.turn.get() != turn {
                detach_session(&attach_core, &session);
                return;
            }
            *shared.night.session.borrow_mut() = Some(session.clone());
            let _ = devtools_call_for_session(
                &attach_core,
                &session,
                AUTO_ATTACH,
                ATTACH_FRAMES,
                warn_if_failed,
            );
        });
    });
    if asked.is_err() {
        log::warn!("modo nocturno: no se pudo preguntar por la página");
    }
}

fn subscribe(core: &ICoreWebView2, shared: &Rc<Shared>) -> Result<()> {
    // Débil: las suscripciones viven dentro de `Shared` y no deben sostenerlo.
    let weak = Rc::downgrade(shared);
    let c = core.clone();
    let attached = devtools_subscribe_in(core, "Target.attachedToTarget", move |parent, json| {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        // Otros avisos (la ventana de video flotante también se adjunta) no son de aquí.
        if !shared.night.owns(&parent) {
            return;
        }
        let Some(session) = token_field(&json, "sessionId") else {
            return;
        };
        {
            let mut frames = shared.night.frames.borrow_mut();
            if frames.len() >= MAX_FRAMES {
                return;
            }
            frames.push(session.clone());
        }
        // El ajuste del marco y los marcos de otro sitio que haya dentro de él.
        for (method, params) in [
            (DARK, DARK_ON),
            (MEDIA, MEDIA_ON),
            (AUTO_ATTACH, ATTACH_FRAMES),
        ] {
            // El marco puede haberse ido ya: no es una falla.
            let _ = devtools_call_for_session(&c, &session, method, params, |_| {});
        }
    })?;
    let weak = Rc::downgrade(shared);
    let c = core.clone();
    let detached = devtools_subscribe_in(core, "Target.detachedFromTarget", move |_, json| {
        let (Some(shared), Some(session)) = (weak.upgrade(), token_field(&json, "sessionId"))
        else {
            return;
        };
        let was_ours = {
            let mut frames = shared.night.frames.borrow_mut();
            let before = frames.len();
            frames.retain(|frame| *frame != session);
            frames.len() != before
        };
        if was_ours {
            refresh(&c, &shared);
        }
    })?;
    *shared.night.subscriptions.borrow_mut() = vec![attached, detached];
    Ok(())
}

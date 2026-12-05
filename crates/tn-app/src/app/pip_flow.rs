//! Video flotante dentro de la aplicación: el clic del botón y la pregunta que la política de
//! memoria le hace a la página antes de suspenderla o descargarla.
//!
//! El clic va primero al documento principal ([`Mode::Main`]). Si ahí no hay un video que se
//! reproduzca, se revisan los marcos de otro origen: el anfitrión se adjunta a ellos
//! (`Target.setAutoAttach` en modo plano), les pregunta ([`Mode::Probe`]), abre el mejor
//! ([`Mode::Open`]) y se suelta. Una sola revisión a la vez; nada de esto corre en reposo.

use std::time::{Duration, Instant};

use tn_tabs::{MemoryAction, TabId};
use tn_webview::DevToolsSubscription;

use super::{App, AppEvent, Slot};
use crate::pip::{self, Mode, Next, Outcome, Probe};

/// Una pestaña oculta con un video flotante abierto queda protegida de la política de memoria
/// durante este plazo; al vencer se vuelve a preguntar a la página. Es el único despertar que
/// agrega el video flotante, y solo existe mientras una pestaña oculta tiene uno abierto.
pub(super) const PIP_RECHECK: Duration = Duration::from_secs(5 * 60);

/// Una pregunta por el video flotante que no responde en este plazo deja de proteger la
/// pestaña (una página colgada no responde nunca).
const PIP_CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// Una revisión de marcos que lleva más que esto se abandona en el siguiente pedido.
const PIP_SWEEP_TIMEOUT: Duration = Duration::from_secs(3);

type Answer = std::result::Result<String, String>;

/// Paso del video flotante que llega por la cola de eventos.
pub enum PipStep {
    /// Respondió el documento principal al clic.
    MainAnswered(TabId, Answer),
    /// Respondió el documento principal a la pregunta de la política.
    Checked(TabId, MemoryAction, bool),
    /// Se adjuntó un destino durante la revisión (JSON de `Target.attachedToTarget`).
    FrameAttached(TabId, String),
    /// Terminó `Target.setAutoAttach`: ya llegaron los marcos existentes.
    AutoAttached(TabId),
    /// Respondió el marco de esa posición a [`Mode::Probe`].
    Probed(TabId, usize, Answer),
    /// Respondió la orden de abrir o devolver; `true` si fue en un marco de otro origen.
    Opened(TabId, bool, Answer),
}

impl PipStep {
    /// La pestaña a la que se refiere el paso.
    pub(super) fn tab(&self) -> TabId {
        match self {
            Self::MainAnswered(id, _)
            | Self::Checked(id, ..)
            | Self::FrameAttached(id, _)
            | Self::AutoAttached(id)
            | Self::Probed(id, ..)
            | Self::Opened(id, ..) => *id,
        }
    }
}

/// Para qué se revisan los marcos.
#[derive(Clone, Copy)]
enum Purpose {
    /// Clic en el botón; trae lo que respondió el documento principal.
    Button(Outcome),
    /// Pregunta de la política antes de esta orden.
    Check(MemoryAction),
}

/// Revisión en curso de los marcos de otro origen de una pestaña.
pub struct FrameSweep {
    tab: TabId,
    purpose: Purpose,
    started: Instant,
    /// Aún se reciben marcos (antes de que termine `Target.setAutoAttach`).
    collecting: bool,
    sessions: Vec<String>,
    probes: Vec<Option<Probe>>,
    /// Aviso de marcos adjuntados; se da de baja al soltar la revisión.
    _subscription: DevToolsSubscription,
}

impl App {
    /// Clic en el botón de video flotante.
    pub(super) fn on_pip_requested(&mut self) {
        let Some(id) = self.strip.active_id() else {
            return;
        };
        if self.pip_sweep_busy() {
            log::info!("video flotante: aún se revisan los marcos de la página");
            return;
        }
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return;
        };
        let mailbox = self.mailbox.clone();
        let sent = view.call_devtools_method(pip::METHOD, &pip::params(Mode::Main), move |r| {
            mailbox.post(AppEvent::Pip(PipStep::MainAnswered(id, r)));
        });
        if let Err(err) = sent {
            log::warn!("video flotante: el motor no aceptó la orden: {err}");
        }
    }

    pub(super) fn on_pip_step(&mut self, step: PipStep) {
        match step {
            PipStep::MainAnswered(id, answer) => {
                let outcome = match answer {
                    Ok(json) => Outcome::from_response(&json),
                    Err(err) => {
                        log::warn!("video flotante: el motor no respondió: {err}");
                        return;
                    }
                };
                if outcome.is_final() {
                    log::info!("video flotante: {}", outcome.label());
                } else if !self.start_sweep(id, Purpose::Button(outcome)) {
                    log::info!("video flotante: {}", Outcome::NoVideo.label());
                    self.say_no_video(id);
                }
            }
            PipStep::Checked(id, action, open) => self.on_pip_checked(id, action, open, false),
            PipStep::FrameAttached(id, json) => self.on_frame_attached(id, &json),
            PipStep::AutoAttached(id) => self.on_auto_attached(id),
            PipStep::Probed(id, index, answer) => {
                let Some(sweep) = self.pip_sweep.as_mut().filter(|s| s.tab == id) else {
                    return;
                };
                if let Some(slot) = sweep.probes.get_mut(index) {
                    *slot = Some(answer.map_or(Probe::Nothing, |json| Probe::from_response(&json)));
                }
                if sweep.probes.iter().all(Option::is_some) {
                    self.conclude_sweep();
                }
            }
            PipStep::Opened(id, in_frame, answer) => {
                let outcome = answer.map_or(Outcome::Failed, |json| Outcome::from_response(&json));
                let place = if in_frame {
                    " (en un marco de otro sitio)"
                } else {
                    ""
                };
                log::info!("video flotante: {}{place}", outcome.label());
                match outcome {
                    Outcome::Opened if in_frame => {
                        self.pip_in_frame.insert(id);
                    }
                    Outcome::Returned => {
                        self.pip_in_frame.remove(&id);
                    }
                    _ => {}
                }
                if self.pip_sweep.as_ref().is_some_and(|s| s.tab == id) {
                    self.finish_sweep();
                }
            }
        }
    }

    /// El botón no encontró un video: se dice en la ventana de esa pestaña.
    fn say_no_video(&self, id: TabId) {
        self.window_for_tab(id)
            .flash("No hay un video reproduciéndose en esta página.");
    }

    /// Hay una revisión en curso que aún no vence. Una vencida se abandona aquí; si era la
    /// pregunta de la política, la orden sigue como si no hubiera video flotante.
    fn pip_sweep_busy(&mut self) -> bool {
        let Some(sweep) = &self.pip_sweep else {
            return false;
        };
        if sweep.started.elapsed() < PIP_SWEEP_TIMEOUT {
            return true;
        }
        log::warn!("video flotante: los marcos no respondieron a tiempo; se deja la revisión");
        let (id, purpose) = (sweep.tab, sweep.purpose);
        self.finish_sweep();
        if let Purpose::Check(action) = purpose {
            self.on_pip_checked(id, action, false, true);
        }
        false
    }

    /// Empieza a revisar los marcos de otro origen de la pestaña. `false` si no se pudo.
    fn start_sweep(&mut self, id: TabId, purpose: Purpose) -> bool {
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            return false;
        };
        let mailbox = self.mailbox.clone();
        let subscription =
            match view.subscribe_devtools_event("Target.attachedToTarget", move |json| {
                mailbox.post(AppEvent::Pip(PipStep::FrameAttached(id, json)));
            }) {
                Ok(subscription) => subscription,
                Err(err) => {
                    log::warn!(
                        "video flotante: no se pudo escuchar los marcos de la página: {err}"
                    );
                    return false;
                }
            };
        let mailbox = self.mailbox.clone();
        let sent = view.call_devtools_method(
            "Target.setAutoAttach",
            &pip::auto_attach_params(true),
            move |_| mailbox.post(AppEvent::Pip(PipStep::AutoAttached(id))),
        );
        if let Err(err) = sent {
            log::warn!("video flotante: no se pudo revisar los marcos de la página: {err}");
            return false;
        }
        self.pip_sweep = Some(FrameSweep {
            tab: id,
            purpose,
            started: Instant::now(),
            collecting: true,
            sessions: Vec::new(),
            probes: Vec::new(),
            _subscription: subscription,
        });
        true
    }

    fn on_frame_attached(&mut self, id: TabId, json: &str) {
        let Some(session) = pip::attached_frame_session(json) else {
            return;
        };
        match self.pip_sweep.as_mut() {
            Some(sweep)
                if sweep.tab == id
                    && sweep.collecting
                    && sweep.sessions.len() < pip::MAX_FRAMES =>
            {
                sweep.sessions.push(session);
                sweep.probes.push(None);
            }
            // Tardío o de más: se suelta ya.
            _ => self.detach_frame(id, &session),
        }
    }

    /// Ya están los marcos que había: se les pregunta a todos a la vez.
    fn on_auto_attached(&mut self, id: TabId) {
        let Some(sweep) = self.pip_sweep.as_mut().filter(|s| s.tab == id) else {
            return;
        };
        sweep.collecting = false;
        let sessions = sweep.sessions.clone();
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            self.pip_sweep = None;
            return;
        };
        let mut failed = Vec::new();
        for (index, session) in sessions.iter().enumerate() {
            let mailbox = self.mailbox.clone();
            let sent = view.call_devtools_method_for_session(
                session,
                pip::METHOD,
                &pip::params(Mode::Probe),
                move |answer| mailbox.post(AppEvent::Pip(PipStep::Probed(id, index, answer))),
            );
            if sent.is_err() {
                failed.push(index);
            }
        }
        let Some(sweep) = self.pip_sweep.as_mut() else {
            return;
        };
        for index in failed {
            sweep.probes[index] = Some(Probe::Nothing);
        }
        if sweep.probes.iter().all(Option::is_some) {
            self.conclude_sweep();
        }
    }

    /// Respondieron todos los marcos: se decide y se actúa.
    fn conclude_sweep(&mut self) {
        let Some(sweep) = self.pip_sweep.as_ref() else {
            return;
        };
        let id = sweep.tab;
        let probes: Vec<Probe> = sweep
            .probes
            .iter()
            .map(|p| p.unwrap_or(Probe::Nothing))
            .collect();
        log::info!(
            "video flotante: {} marco(s) de otro origen revisados",
            probes.len()
        );
        let main = match sweep.purpose {
            Purpose::Check(action) => {
                let open = probes.contains(&Probe::Pip);
                self.finish_sweep();
                self.on_pip_checked(id, action, open, true);
                return;
            }
            Purpose::Button(main) => main,
        };
        let (session, in_frame) = match pip::decide(main, &probes) {
            Next::Done(outcome) => {
                log::info!("video flotante: {}", outcome.label());
                self.finish_sweep();
                if outcome == Outcome::NoVideo {
                    self.say_no_video(id);
                }
                return;
            }
            Next::OpenMain => (None, false),
            Next::OpenFrame(index) => (sweep.sessions.get(index).cloned(), true),
        };
        let Some(Slot::Ready(view)) = self.slots.get(&id) else {
            self.pip_sweep = None;
            return;
        };
        let mailbox = self.mailbox.clone();
        let done = move |answer| mailbox.post(AppEvent::Pip(PipStep::Opened(id, in_frame, answer)));
        let params = pip::params(Mode::Open);
        let sent = match &session {
            Some(session) => {
                view.call_devtools_method_for_session(session, pip::METHOD, &params, done)
            }
            None => view.call_devtools_method(pip::METHOD, &params, done),
        };
        if let Err(err) = sent {
            log::warn!("video flotante: el motor no aceptó la orden: {err}");
            self.finish_sweep();
        }
    }

    /// Se suelta de los marcos y da de baja el aviso.
    fn finish_sweep(&mut self) {
        let Some(sweep) = self.pip_sweep.take() else {
            return;
        };
        let Some(Slot::Ready(view)) = self.slots.get(&sweep.tab) else {
            return;
        };
        let off = view.call_devtools_method(
            "Target.setAutoAttach",
            &pip::auto_attach_params(false),
            |_| {},
        );
        if let Err(err) = off {
            log::warn!("video flotante: no se pudo dejar de seguir los marcos: {err}");
        }
        for session in &sweep.sessions {
            self.detach_frame(sweep.tab, session);
        }
    }

    fn detach_frame(&self, id: TabId, session: &str) {
        if let Some(Slot::Ready(view)) = self.slots.get(&id) {
            let _ = view.call_devtools_method(
                "Target.detachFromTarget",
                &pip::detach_params(session),
                |_| {},
            );
        }
    }

    // ---- Política de memoria -------------------------------------------------------------

    /// La pestaña no se toca por el video flotante: tiene uno abierto según la última
    /// respuesta, o su página aún no contesta la pregunta.
    pub(super) fn pip_protects(&self, id: TabId, now: Instant) -> bool {
        self.pip_until.get(&id).is_some_and(|until| now < *until)
            || self
                .pip_checking
                .get(&id)
                .is_some_and(|since| now.duration_since(*since) < PIP_CHECK_TIMEOUT)
    }

    /// Lo que falta para que venza la protección más cercana por video flotante (respuesta
    /// vigente o pregunta sin contestar). Usa el temporizador de la política.
    pub(super) fn next_pip_release(&self) -> Option<Duration> {
        let now = Instant::now();
        let checks = self
            .pip_checking
            .values()
            .map(|since| *since + PIP_CHECK_TIMEOUT);
        self.pip_until
            .values()
            .copied()
            .chain(checks)
            .map(|until| until.saturating_duration_since(now) + Duration::from_millis(100))
            .min()
    }

    /// La pestaña se cerró o se descargó.
    pub(super) fn forget_pip(&mut self, id: TabId) {
        self.pip_until.remove(&id);
        self.pip_checking.remove(&id);
        self.pip_in_frame.remove(&id);
        if self.pip_sweep.as_ref().is_some_and(|s| s.tab == id) {
            self.pip_sweep = None;
        }
    }

    /// Ejecuta una orden de la política de memoria. Antes de suspender o descargar una vista
    /// viva le pregunta a la página si tiene un video flotante abierto: suspenderla lo
    /// congelaría y descargarla lo cerraría. La orden sigue cuando llega la respuesta
    /// ([`App::on_pip_checked`]). Una vista suspendida no se despierta para preguntar: la
    /// política nunca suspende una con video flotante.
    pub(super) fn act_on_memory(&mut self, action: MemoryAction) {
        let id = match action {
            MemoryAction::Suspend(id) | MemoryAction::Discard(id) => id,
        };
        if self.pip_checking.remove(&id).is_some() {
            // La pregunta anterior venció sin respuesta: la página no contesta.
            log::warn!("la página oculta no respondió por el video flotante; la política sigue");
            if self.pip_sweep.as_ref().is_some_and(|s| s.tab == id) {
                self.finish_sweep();
            }
            return self.execute_memory(action);
        }
        let view = match self.slots.get(&id) {
            Some(Slot::Ready(view)) if !self.suspended.contains(&id) => view,
            _ => return self.execute_memory(action),
        };
        let mailbox = self.mailbox.clone();
        let asked = view.call_devtools_method(pip::METHOD, &pip::params(Mode::Check), move |r| {
            let open = r.is_ok_and(|json| pip::is_open(&json));
            mailbox.post(AppEvent::Pip(PipStep::Checked(id, action, open)));
        });
        match asked {
            Ok(()) => {
                self.pip_checking.insert(id, Instant::now());
            }
            Err(err) => {
                log::warn!("no se pudo preguntar a la página por el video flotante: {err}");
                self.execute_memory(action);
            }
        }
    }

    pub(super) fn execute_memory(&mut self, action: MemoryAction) {
        match action {
            MemoryAction::Suspend(id) => self.suspend_tab(id),
            MemoryAction::Discard(id) => self.discard_tab(id),
        }
    }

    /// Llegó la respuesta de la página. Con video flotante, la pestaña queda protegida hasta
    /// [`PIP_RECHECK`]; sin él, la orden sigue si la pestaña aún está oculta y nada más la
    /// protege (pudo activarse, sonar o cargar mientras la página respondía). Si el botón
    /// abrió el video en un marco de otro origen, antes se revisan los marcos.
    fn on_pip_checked(&mut self, id: TabId, action: MemoryAction, open: bool, frames: bool) {
        self.memory_dirty = true;
        if self.pip_checking.remove(&id).is_none() || self.strip.get(id).is_none() {
            // Respuesta tardía (la orden ya siguió) o pestaña cerrada: solo se anota.
            if open && self.strip.get(id).is_some() {
                self.pip_until.insert(id, Instant::now() + PIP_RECHECK);
            }
            return;
        }
        let mut open = open;
        if !open && !frames && self.pip_in_frame.contains(&id) {
            if self.pip_sweep.is_some() {
                // Otra revisión ocupa los marcos: ante la duda se protege.
                open = true;
            } else if self.start_sweep(id, Purpose::Check(action)) {
                self.pip_checking.insert(id, Instant::now());
                return;
            }
        }
        if open {
            let known = self
                .pip_until
                .insert(id, Instant::now() + PIP_RECHECK)
                .is_some();
            if !known {
                log::info!("pestaña oculta con video flotante: no se suspende ni se descarga");
            }
            return;
        }
        if frames {
            self.pip_in_frame.remove(&id);
        }
        if self.pip_until.remove(&id).is_some() {
            log::info!("la pestaña oculta ya no tiene video flotante");
        }
        let hidden = self.strip.active_id() != Some(id) || self.minimized_since.is_some();
        let protected = self
            .memory_infos()
            .iter()
            .any(|info| info.id == id && info.protected);
        if hidden && !protected {
            self.execute_memory(action);
        }
    }
}

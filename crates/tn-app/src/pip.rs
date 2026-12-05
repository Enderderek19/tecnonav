//! Video flotante (imagen en imagen) a pedido de la persona.
//!
//! El botón de la barra le pide al motor, por el protocolo de depuración que WebView2 da al
//! propio anfitrión (sin puerto abierto), que lleve a una ventana flotante el video principal
//! de la pestaña activa. La orden va marcada como gesto de usuario: Chromium solo abre la
//! ventana flotante en respuesta a un clic, y el clic fue en nuestra barra, no en la página.
//! Funciona aunque la página no ofrezca el botón o lo haya desactivado con
//! `disablePictureInPicture` (videollamadas, reproductores propios). Si ya hay un video
//! flotando, la misma orden lo devuelve a la página.
//!
//! Qué video: el que se está reproduciendo y, entre ellos, el de mayor área visible. Se busca
//! primero en el documento, en sus marcos del mismo origen y en las raíces de sombra abiertas.
//! Si ahí no hay uno reproduciéndose, se revisan los marcos de otro origen (un reproductor
//! incrustado de otro sitio): el anfitrión se adjunta a ellos con `Target.setAutoAttach`, les
//! pregunta con [`Mode::Probe`], abre el mejor y se suelta. Todo eso pasa solo tras el clic.
//!
//! Mientras el video flota, la pestaña puede quedar oculta o la ventana minimizada: la política
//! de memoria le pregunta a la página con [`Mode::Check`] antes de suspenderla o descargarla.
//!
//! El guion corre en el mundo de la página: la página podría cambiar lo que devuelve, pero solo
//! se afecta a sí misma. De las respuestas solo se leen palabras fijas, números y el
//! identificador de sesión de cada marco.

use serde_json::Value;

/// Método del protocolo de depuración que evalúa el guion.
pub const METHOD: &str = "Runtime.evaluate";

/// Máximo de marcos de otro origen que se revisan por clic.
pub const MAX_FRAMES: usize = 32;

/// Qué hace el guion en un documento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Solo pregunta si hay un video flotante abierto. Devuelve verdadero o falso.
    Check,
    /// Clic en el documento principal: devuelve el video flotante si lo hay; si no, abre el
    /// mejor video solo si se está reproduciendo.
    Main,
    /// Marco de otro origen: no cambia nada. Devuelve `'pip'` o el puntaje del mejor video
    /// (-1 sin video).
    Probe,
    /// Devuelve el video flotante si lo hay; si no, abre el mejor video aunque esté en pausa.
    Open,
}

impl Mode {
    fn word(self) -> &'static str {
        match self {
            Mode::Check => "check",
            Mode::Main => "main",
            Mode::Probe => "probe",
            Mode::Open => "open",
        }
    }

    /// Abrir la ventana flotante pide gesto de usuario; preguntar no.
    fn user_gesture(self) -> bool {
        matches!(self, Mode::Main | Mode::Open)
    }
}

/// Puntaje que suma un video que se está reproduciendo, por encima de cualquier área.
const PLAYING: f64 = 1e9;

/// Cuerpo del guion; recibe el modo. Sin comillas dobles ni barras invertidas: va tal cual
/// dentro del JSON.
const SCRIPT: &str = concat!(
    "(async(mode)=>{",
    "const docs=[document];",
    "for(const f of document.querySelectorAll('iframe')){",
    "try{if(f.contentDocument){docs.push(f.contentDocument)}}catch(e){}}",
    "const inPip=docs.find(d=>d.pictureInPictureElement);",
    "const dp=window.documentPictureInPicture;",
    "const docPip=!!(dp&&dp.window);",
    "if(mode==='check'){return !!inPip||docPip}",
    "if(inPip||docPip){if(mode==='probe'){return 'pip'}",
    "if(inPip){await inPip.exitPictureInPicture()}else{dp.window.close()}",
    "return 'devuelto'}",
    "const roots=docs.slice();",
    "for(let i=0;i<roots.length;i++){for(const el of roots[i].querySelectorAll('*')){",
    "if(el.shadowRoot){roots.push(el.shadowRoot)}}}",
    "let best=null,score=-1;",
    "for(const root of roots){for(const v of root.querySelectorAll('video')){",
    "if(v.readyState<1){continue}",
    "const r=v.getBoundingClientRect();const area=r.width*r.height;",
    "if(area<=0){continue}",
    "const s=(v.paused?0:1e9)+area;",
    "if(s>score){score=s;best=v}}}",
    "if(mode==='probe'){return score}",
    "if(!best){return 'sin-video'}",
    "if(mode==='main'&&best.paused){return 'pausado'}",
    "best.disablePictureInPicture=false;",
    "best.removeAttribute('disablepictureinpicture');",
    "await best.requestPictureInPicture();",
    "return 'abierto'})",
);

/// Parámetros JSON de [`METHOD`] para el guion en el modo dado.
pub fn params(mode: Mode) -> String {
    format!(
        r#"{{"expression":"{SCRIPT}('{}')","awaitPromise":true,"returnByValue":true,"userGesture":{}}}"#,
        mode.word(),
        mode.user_gesture()
    )
}

/// Parámetros de `Target.setAutoAttach`: adjuntarse (o soltarse) a los marcos de otro origen
/// en modo plano, sin detenerlos.
pub fn auto_attach_params(on: bool) -> String {
    format!(r#"{{"autoAttach":{on},"waitForDebuggerOnStart":false,"flatten":true}}"#)
}

/// Parámetros de `Target.detachFromTarget` para una sesión.
pub fn detach_params(session_id: &str) -> String {
    serde_json::json!({ "sessionId": session_id }).to_string()
}

/// El valor que devolvió el guion, o `None` si lanzó un error o la respuesta es rara.
fn value(json: &str) -> Option<Value> {
    let parsed: Value = serde_json::from_str(json).ok()?;
    if parsed.get("exceptionDetails").is_some() {
        return None;
    }
    parsed.get("result")?.get("value").cloned()
}

/// Lee la respuesta de [`Mode::Check`]. Ante un error o una respuesta rara, `false`: la
/// política sigue como siempre.
pub fn is_open(json: &str) -> bool {
    value(json).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Sesión de un marco de otro origen recién adjuntado, leída del aviso
/// `Target.attachedToTarget`. Solo marcos: otros destinos (trabajadores) no tienen video.
pub fn attached_frame_session(json: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(json).ok()?;
    let kind = parsed.get("targetInfo")?.get("type")?.as_str()?;
    if kind != "iframe" {
        return None;
    }
    let session = parsed.get("sessionId")?.as_str()?;
    (!session.is_empty()).then(|| session.to_owned())
}

/// Qué pasó, leído de la respuesta del motor a [`Mode::Main`] o [`Mode::Open`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Opened,
    Returned,
    NoVideo,
    /// Solo [`Mode::Main`]: hay video, pero en pausa. Antes de abrirlo se buscan videos que se
    /// reproduzcan en los marcos de otro origen.
    Paused,
    /// La página lanzó un error (por ejemplo, la política de permisos del sitio lo prohíbe).
    Failed,
}

impl Outcome {
    pub fn from_response(json: &str) -> Self {
        match value(json).as_ref().and_then(Value::as_str) {
            Some("abierto") => Outcome::Opened,
            Some("devuelto") => Outcome::Returned,
            Some("sin-video") => Outcome::NoVideo,
            Some("pausado") => Outcome::Paused,
            _ => Outcome::Failed,
        }
    }

    /// Ya no hace falta mirar los marcos de otro origen.
    pub fn is_final(self) -> bool {
        matches!(self, Outcome::Opened | Outcome::Returned)
    }

    /// Texto para el registro (sin dirección ni título).
    pub fn label(self) -> &'static str {
        match self {
            Outcome::Opened => "abierto",
            Outcome::Returned => "devuelto a la página",
            Outcome::NoVideo => "la pestaña no tiene un video listo",
            Outcome::Paused => "abierto con el video en pausa",
            Outcome::Failed => "la página no lo permitió",
        }
    }
}

/// Respuesta de un marco de otro origen a [`Mode::Probe`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Probe {
    /// Ese marco tiene el video flotante abierto.
    Pip,
    /// Puntaje del mejor video del marco.
    Score(f64),
    /// Sin video, sin respuesta o con error.
    Nothing,
}

impl Probe {
    pub fn from_response(json: &str) -> Self {
        match value(json) {
            Some(Value::String(word)) if word == "pip" => Probe::Pip,
            Some(Value::Number(n)) => match n.as_f64() {
                Some(score) if score >= 0.0 => Probe::Score(score),
                _ => Probe::Nothing,
            },
            _ => Probe::Nothing,
        }
    }
}

/// Qué hacer cuando respondieron todos los marcos de otro origen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Nada que abrir: se informa esto.
    Done(Outcome),
    /// Abrir en el documento principal ([`Mode::Open`]): su video en pausa es lo mejor que hay.
    OpenMain,
    /// Abrir (o devolver) en el marco de esa posición, con [`Mode::Open`].
    OpenFrame(usize),
}

/// Elige dónde actuar. Orden: un marco con el video flotante abierto (se devuelve), el marco
/// con el mejor video que se reproduce, el video en pausa del documento principal y, por
/// último, el mejor video en pausa de un marco.
pub fn decide(main: Outcome, probes: &[Probe]) -> Next {
    if let Some(i) = probes.iter().position(|p| *p == Probe::Pip) {
        return Next::OpenFrame(i);
    }
    let best = probes
        .iter()
        .enumerate()
        .filter_map(|(i, p)| match p {
            Probe::Score(score) => Some((i, *score)),
            _ => None,
        })
        .max_by(|a, b| a.1.total_cmp(&b.1));
    match best {
        Some((i, score)) if score >= PLAYING => Next::OpenFrame(i),
        _ if main == Outcome::Paused => Next::OpenMain,
        Some((i, _)) => Next::OpenFrame(i),
        None if main == Outcome::Failed => Next::Done(Outcome::Failed),
        None => Next::Done(Outcome::NoVideo),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_fits_inside_a_json_string() {
        assert!(!SCRIPT.contains('"'));
        assert!(!SCRIPT.contains('\\'));
        assert!(!SCRIPT.contains('\n'));
        for mode in [Mode::Check, Mode::Main, Mode::Probe, Mode::Open] {
            let p = params(mode);
            let parsed: Value = serde_json::from_str(&p).expect("JSON válido");
            let expression = parsed["expression"].as_str().unwrap();
            assert!(expression.ends_with(&format!("('{}')", mode.word())));
            assert_eq!(parsed["userGesture"].as_bool(), Some(mode.user_gesture()));
        }
        assert!(params(Mode::Open).contains(r#""userGesture":true"#));
        assert!(params(Mode::Check).contains(r#""userGesture":false"#));
    }

    #[test]
    fn responses_are_read_by_fixed_words() {
        let r = |v: &str| format!(r#"{{"result":{{"type":"string","value":"{v}"}}}}"#);
        assert_eq!(Outcome::from_response(&r("abierto")), Outcome::Opened);
        assert_eq!(Outcome::from_response(&r("devuelto")), Outcome::Returned);
        assert_eq!(Outcome::from_response(&r("sin-video")), Outcome::NoVideo);
        assert_eq!(Outcome::from_response(&r("pausado")), Outcome::Paused);
        assert_eq!(Outcome::from_response(&r("otra")), Outcome::Failed);
        let thrown = r#"{"result":{"type":"object"},"exceptionDetails":{"text":"Uncaught"}}"#;
        assert_eq!(Outcome::from_response(thrown), Outcome::Failed);
        assert_eq!(Outcome::from_response("{}"), Outcome::Failed);
        assert_eq!(Outcome::from_response("no es json"), Outcome::Failed);
    }

    #[test]
    fn check_reads_only_a_true_value() {
        assert!(is_open(r#"{"result":{"type":"boolean","value":true}}"#));
        assert!(!is_open(r#"{"result":{"type":"boolean","value":false}}"#));
        assert!(!is_open(
            r#"{"result":{"type":"boolean","value":true},"exceptionDetails":{}}"#
        ));
        assert!(!is_open(r#"{"result":{"type":"string","value":"true"}}"#));
        assert!(!is_open("{}"));
    }

    #[test]
    fn probes_read_pip_scores_and_nothing() {
        assert_eq!(
            Probe::from_response(r#"{"result":{"type":"string","value":"pip"}}"#),
            Probe::Pip
        );
        assert_eq!(
            Probe::from_response(r#"{"result":{"type":"number","value":1000230400}}"#),
            Probe::Score(1_000_230_400.0)
        );
        assert_eq!(
            Probe::from_response(r#"{"result":{"type":"number","value":-1}}"#),
            Probe::Nothing
        );
        assert_eq!(Probe::from_response("{}"), Probe::Nothing);
    }

    #[test]
    fn only_iframe_targets_give_a_session() {
        let frame = r#"{"sessionId":"AB12","targetInfo":{"targetId":"T","type":"iframe"},"waitingForDebugger":false}"#;
        assert_eq!(attached_frame_session(frame).as_deref(), Some("AB12"));
        let worker = r#"{"sessionId":"CD34","targetInfo":{"targetId":"W","type":"worker"}}"#;
        assert_eq!(attached_frame_session(worker), None);
        assert_eq!(attached_frame_session("{}"), None);
        assert_eq!(detach_params("AB12"), r#"{"sessionId":"AB12"}"#);
        assert_eq!(
            auto_attach_params(false),
            r#"{"autoAttach":false,"waitForDebuggerOnStart":false,"flatten":true}"#
        );
    }

    #[test]
    fn decide_prefers_open_pip_then_playing_frames_then_paused_main() {
        let playing = Probe::Score(PLAYING + 100.0);
        let paused = Probe::Score(5000.0);
        assert_eq!(
            decide(Outcome::NoVideo, &[paused, Probe::Pip]),
            Next::OpenFrame(1)
        );
        assert_eq!(
            decide(Outcome::Paused, &[paused, playing]),
            Next::OpenFrame(1)
        );
        assert_eq!(decide(Outcome::Paused, &[paused]), Next::OpenMain);
        assert_eq!(
            decide(Outcome::NoVideo, &[Probe::Nothing, paused]),
            Next::OpenFrame(1)
        );
        assert_eq!(
            decide(Outcome::NoVideo, &[Probe::Nothing]),
            Next::Done(Outcome::NoVideo)
        );
        assert_eq!(decide(Outcome::Failed, &[]), Next::Done(Outcome::Failed));
        assert_eq!(decide(Outcome::Paused, &[]), Next::OpenMain);
    }
}

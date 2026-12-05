//! Cliente del servicio de push de Mozilla (autopush, el que usa Firefox), por su protocolo
//! abierto de WebSocket: <https://autopush.readthedocs.io/en/latest/architecture.html>.
//!
//! No pide cuenta ni llaves propias. El equipo tiene un `uaid` que da el servicio en el primer
//! `hello`; cada suscripción es un `channelID` (UUID) registrado con la clave del servidor de la
//! página (`key`, como `applicationServerKey`), y el servicio devuelve su `pushEndpoint`. Los
//! mensajes llegan cifrados de extremo a extremo (RFC 8291): el servicio no puede leerlos.
//!
//! - `hello` `{uaid, channelIDs, use_webpush}` y su respuesta con el `uaid` vigente. Si el
//!   servicio da otro `uaid`, las suscripciones anteriores ya no valen.
//! - `register` / `unregister` por `channelID`.
//! - `notification` `{channelID, version, data, headers}`; se confirma con `ack`.
//! - Con la conexión quieta se manda `{}` cada [`KEEPALIVE`]; el servicio contesta `{}`.

use std::{
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};

use serde::Deserialize;
use serde_json::json;
use tungstenite::{
    Message, WebSocket, client::IntoClientRequest, http::HeaderValue, stream::MaybeTlsStream,
};

use crate::{Error, Result};

/// Servicio de push de Mozilla. `TECNONAV_PUSH_URL` lo cambia (pruebas en el equipo).
pub const DEFAULT_SERVICE: &str = "wss://push.services.mozilla.com/";

/// Cada cuánto se manda `{}` con la conexión quieta.
pub const KEEPALIVE: Duration = Duration::from_secs(240);

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Un mensaje: 4096 bytes en base64 y el resto del JSON.
const MAX_FRAME: usize = 8 * 1024;
/// Mensajes que se leen esperando una respuesta antes de rendirse.
const MAX_WAIT_FRAMES: u32 = 64;

/// Dirección del servicio en uso.
#[must_use]
pub fn service() -> String {
    match std::env::var("TECNONAV_PUSH_URL") {
        Ok(url) if valid_service(&url) => url,
        _ => DEFAULT_SERVICE.to_owned(),
    }
}

/// WSS, o WS solo hacia el propio equipo (pruebas).
fn valid_service(url: &str) -> bool {
    url.starts_with("wss://")
        || url.starts_with("ws://127.0.0.1:")
        || url.starts_with("ws://localhost:")
}

fn net<E: std::fmt::Display>(err: E) -> Error {
    Error::Network(err.to_string())
}

/// `channelID` nuevo: UUID v4.
pub fn new_channel_id() -> Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|_| Error::Random)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

/// `uaid` y `channelID` aceptables (lo que llega del disco o del servicio).
fn valid_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Un mensaje push que llegó, todavía cifrado.
pub struct Incoming {
    /// `channelID` de la suscripción.
    pub subscription: String,
    /// Cuerpo `aes128gcm` (vacío si el push no trae datos).
    pub body: Vec<u8>,
}

/// Qué hizo quien recibió el mensaje (código del `ack`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handled {
    /// Entregado.
    Ok,
    /// No se pudo descifrar.
    DecryptFailed,
    /// Otro problema (suscripción desconocida, formato).
    Other,
}

#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "messageType", default)]
    kind: String,
    #[serde(default)]
    uaid: Option<String>,
    #[serde(default)]
    status: Option<u16>,
    #[serde(rename = "channelID", default)]
    channel: Option<String>,
    #[serde(rename = "pushEndpoint", default)]
    endpoint: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    data: Option<String>,
    #[serde(default)]
    headers: Option<serde_json::Value>,
}

/// Una conexión con el servicio, ya saludada.
pub struct Session {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    /// `uaid` vigente del equipo (si cambió, las suscripciones anteriores no valen).
    pub uaid: String,
}

/// Se conecta y saluda con el `uaid` guardado (vacío la primera vez) y los `channelID` vivos.
pub fn connect(service: &str, uaid: &str, channels: &[String]) -> Result<Session> {
    if !valid_service(service) {
        return Err(Error::Format("dirección"));
    }
    let mut request = service.into_client_request().map_err(net)?;
    request
        .headers_mut()
        .insert("User-Agent", HeaderValue::from_static("TECNO NAV"));
    let host = request
        .uri()
        .host()
        .ok_or(Error::Format("dirección"))?
        .to_owned();
    let port = request
        .uri()
        .port_u16()
        .unwrap_or(if service.starts_with("wss://") {
            443
        } else {
            80
        });
    let address = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(net)?
        .next()
        .ok_or_else(|| Error::Network("sin dirección".to_owned()))?;
    let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(net)?;
    stream
        .set_read_timeout(Some(CONNECT_TIMEOUT))
        .map_err(net)?;
    stream
        .set_write_timeout(Some(CONNECT_TIMEOUT))
        .map_err(net)?;
    let (socket, _) = tungstenite::client_tls(request, stream).map_err(net)?;
    let mut session = Session {
        socket,
        uaid: String::new(),
    };
    let mut hello = json!({ "messageType": "hello", "use_webpush": true });
    if valid_id(uaid) {
        hello["uaid"] = json!(uaid);
        let live: Vec<&String> = channels.iter().filter(|c| valid_id(c)).collect();
        hello["channelIDs"] = json!(live);
    }
    session.send(&hello)?;
    let reply = session.wait("hello", None, &mut |_| Handled::Other)?;
    let given = reply.uaid.unwrap_or_default();
    if reply.status != Some(200) || !valid_id(&given) {
        return Err(Error::Network("hello rechazado".to_owned()));
    }
    session.uaid = given;
    Ok(session)
}

impl Session {
    fn send(&mut self, value: &serde_json::Value) -> Result<()> {
        self.socket
            .send(Message::text(value.to_string()))
            .map_err(net)
    }

    fn tcp(&self) -> Option<&TcpStream> {
        match self.socket.get_ref() {
            MaybeTlsStream::Plain(tcp) => Some(tcp),
            MaybeTlsStream::NativeTls(tls) => Some(tls.get_ref()),
            _ => None,
        }
    }

    /// Atiende un mensaje del servicio. Devuelve el marco si no era una notificación.
    fn handle(
        &mut self,
        text: &str,
        on_message: &mut dyn FnMut(Incoming) -> Handled,
    ) -> Result<Option<Frame>> {
        if text.len() > MAX_FRAME {
            return Ok(None);
        }
        let Ok(frame) = serde_json::from_str::<Frame>(text) else {
            return Ok(None);
        };
        if frame.kind != "notification" {
            return Ok(Some(frame));
        }
        let (Some(channel), Some(version)) = (frame.channel.clone(), frame.version.clone()) else {
            return Ok(None);
        };
        let encoding = frame
            .headers
            .as_ref()
            .and_then(|h| h.get("encoding"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let handled = match frame.data.as_deref() {
            None => on_message(Incoming {
                subscription: channel.clone(),
                body: Vec::new(),
            }),
            Some(data) if encoding.eq_ignore_ascii_case("aes128gcm") => {
                match crate::b64::decode(data) {
                    Some(body) => on_message(Incoming {
                        subscription: channel.clone(),
                        body,
                    }),
                    None => Handled::Other,
                }
            }
            // `aesgcm` (borrador viejo del estándar): no se descifra.
            Some(_) => {
                log::warn!("push: llegó un mensaje con codificación no admitida");
                Handled::Other
            }
        };
        let code = match handled {
            Handled::Ok => 100,
            Handled::DecryptFailed => 101,
            Handled::Other => 102,
        };
        self.send(&json!({
            "messageType": "ack",
            "updates": [{ "channelID": channel, "version": version, "code": code }],
        }))?;
        Ok(None)
    }

    /// Lee hasta la respuesta `kind` (del `channel`, si se da); atiende las notificaciones que
    /// lleguen en el camino.
    fn wait(
        &mut self,
        kind: &str,
        channel: Option<&str>,
        on_message: &mut dyn FnMut(Incoming) -> Handled,
    ) -> Result<Frame> {
        for _ in 0..MAX_WAIT_FRAMES {
            match self.socket.read().map_err(net)? {
                Message::Text(text) => {
                    if let Some(frame) = self.handle(text.as_str(), on_message)?
                        && frame.kind == kind
                        && channel.is_none_or(|c| frame.channel.as_deref() == Some(c))
                    {
                        return Ok(frame);
                    }
                }
                Message::Close(_) => return Err(Error::Network("conexión cerrada".to_owned())),
                _ => {}
            }
        }
        Err(Error::Network("sin respuesta".to_owned()))
    }

    /// Registra un `channelID` con la clave del servidor de la página; devuelve su dirección.
    pub fn register(
        &mut self,
        channel: &str,
        server_key: &str,
        on_message: &mut dyn FnMut(Incoming) -> Handled,
    ) -> Result<String> {
        if !valid_id(channel) {
            return Err(Error::Format("canal"));
        }
        self.send(&json!({ "messageType": "register", "channelID": channel, "key": server_key }))?;
        let reply = self.wait("register", Some(channel), on_message)?;
        let endpoint = reply.endpoint.unwrap_or_default();
        match reply.status {
            Some(200) if endpoint.starts_with("https://") && endpoint.len() <= 2048 => Ok(endpoint),
            status => Err(Error::Network(format!(
                "registro rechazado: {}",
                status.unwrap_or(0)
            ))),
        }
    }

    /// Borra un `channelID` del servicio.
    pub fn unregister(
        &mut self,
        channel: &str,
        on_message: &mut dyn FnMut(Incoming) -> Handled,
    ) -> Result<()> {
        if !valid_id(channel) {
            return Err(Error::Format("canal"));
        }
        self.send(&json!({ "messageType": "unregister", "channelID": channel }))?;
        self.wait("unregister", Some(channel), on_message)
            .map(|_| ())
    }

    /// Escucha hasta que la conexión se caiga, el servicio la cierre o `keep` diga que ya no hace
    /// falta (quien llama decide cuándo reintentar). Quieto, el hilo duerme en la lectura; despierta
    /// solo para el `{}`, y antes de mandarlo pregunta a `keep`: sin nada que escuchar, cierra.
    pub fn listen(
        &mut self,
        keep: &dyn Fn() -> bool,
        on_message: &mut dyn FnMut(Incoming) -> Handled,
    ) -> Result<()> {
        if let Some(tcp) = self.tcp() {
            tcp.set_read_timeout(Some(KEEPALIVE)).map_err(net)?;
        }
        loop {
            match self.socket.read() {
                Ok(Message::Text(text)) => {
                    self.handle(text.as_str(), on_message)?;
                }
                Ok(Message::Close(_)) => return Ok(()),
                Ok(_) => {}
                Err(tungstenite::Error::Io(err))
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    if !keep() {
                        let _ = self.socket.close(None);
                        let _ = self.socket.flush();
                        return Ok(());
                    }
                    self.send(&json!({}))?;
                }
                Err(err) => return Err(net(err)),
            }
        }
    }

    /// Cierra la conexión con cortesía.
    pub fn close(mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_accepts_only_wss_or_loopback() {
        assert!(valid_service("wss://push.services.mozilla.com/"));
        assert!(valid_service("ws://127.0.0.1:8787/"));
        assert!(!valid_service("ws://push.ejemplo/"));
        assert!(!valid_service("https://push.ejemplo/"));
    }

    #[test]
    fn channel_ids_are_uuid_v4() {
        let id = new_channel_id().expect("azar");
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert!(valid_id(&id));
        assert_ne!(id, new_channel_id().expect("azar"));
        assert!(!valid_id("../x"));
        assert!(!valid_id(""));
    }
}

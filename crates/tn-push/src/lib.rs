//! Avisos push para TECNO NAV (1.15.0).
//!
//! El motor (WebView2) no trae servicio de push: `pushManager.subscribe()` falla con
//! «AbortError: Registration failed - push service error» (WebView2Feedback #5051). TECNO NAV
//! hace ese papel:
//!
//! - [`crypto`]: llaves de cada suscripción (P-256 y secreto de 16 bytes) y descifrado del
//!   mensaje del estándar (RFC 8291, `aes128gcm`).
//! - [`relay`]: el servicio de push de Mozilla (el de Firefox, protocolo abierto, sin cuenta):
//!   registrar y borrar suscripciones y escuchar los mensajes por un WebSocket.
//! - [`store`]: `push.json` en la carpeta de la persona, con el `uaid` del equipo y las
//!   suscripciones.
//!
//! Nada de lo que llega va al registro: puede llevar datos de la página.

#![forbid(unsafe_code)]

pub mod b64;
pub mod crypto;
pub mod relay;
pub mod store;

/// Errores de los avisos push.
#[derive(Debug)]
pub enum Error {
    /// Mensaje o dato con formato que no se entiende.
    Format(&'static str),
    /// No se pudo descifrar: llaves que no corresponden o mensaje alterado.
    Decrypt,
    /// Sin azar del sistema.
    Random,
    /// Red o servicio de push.
    Network(String),
    /// Disco.
    Io(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Format(what) => write!(f, "formato no válido: {what}"),
            Self::Decrypt => f.write_str("no se pudo descifrar el aviso"),
            Self::Random => f.write_str("sin azar del sistema"),
            Self::Network(what) => write!(f, "servicio de push: {what}"),
            Self::Io(err) => write!(f, "disco: {err}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// Resultado de los avisos push.
pub type Result<T> = std::result::Result<T, Error>;

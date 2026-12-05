//! Descarga de listas. La respuesta es entrada no confiable: solo HTTPS, tiempo total
//! generoso más límite por inactividad, tamaño limitado leyendo con tope y validación antes de aceptarla.

use std::io::Read;
use std::time::Duration;

use crate::lists::{ListError, MAX_LIST_BYTES, validate_list};

/// Tope total generoso: una lista grande en conexión lenta debe poder bajar.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(600);
/// Inactividad máxima: sin recibir datos durante este tiempo se aborta.
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REDIRECTS: u32 = 5;
/// Agente genérico: sin versión ni identificadores del equipo.
const USER_AGENT: &str = "TecnoNav";

/// Rechaza cualquier dirección que no sea `https://`, antes de conectar.
pub(crate) fn require_https(url: &str) -> Result<(), ListError> {
    match url.get(..8) {
        Some(head) if head.eq_ignore_ascii_case("https://") && url.len() > 8 => Ok(()),
        _ => Err(ListError::NotHttps),
    }
}

pub(crate) fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(MAX_REDIRECTS)
        .timeout_global(Some(TOTAL_TIMEOUT))
        .timeout_per_read(Some(IDLE_TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .user_agent(USER_AGENT)
        .tls_config(tls)
        .build();
    ureq::Agent::new_with_config(config)
}

/// Tope de un validador guardado (`ETag` o `Last-Modified`).
const MAX_VALIDATOR_LEN: usize = 200;

/// Con qué versión de una lista quedó la copia en disco, según el servidor. Sirve para
/// preguntar "¿cambió?" en vez de bajarla entera otra vez (R5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Validators {
    pub(crate) etag: Option<String>,
    pub(crate) last_modified: Option<String>,
}

impl Validators {
    pub(crate) fn is_empty(&self) -> bool {
        self.etag.is_none() && self.last_modified.is_none()
    }
}

/// Un validador es texto del servidor que vuelve a salir en una cabecera y se guarda en una
/// línea de `estado.txt`: solo ASCII visible y espacios, y con tope.
pub(crate) fn clean_validator(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()
        && value.len() <= MAX_VALIDATOR_LEN
        && value.bytes().all(|b| (0x20..0x7f).contains(&b)))
    .then(|| value.to_owned())
}

/// Resultado de una descarga.
#[derive(Debug)]
pub(crate) enum Fetched {
    /// El servidor confirmó que la copia guardada sigue al día (304).
    NotModified,
    /// Texto nuevo ya validado, con sus validadores para la próxima vez.
    New {
        text: String,
        validators: Validators,
    },
}

/// Baja una lista. Con `previous`, pregunta primero si cambió desde esa versión.
pub(crate) fn download(
    agent: &ureq::Agent,
    url: &str,
    previous: Option<&Validators>,
) -> Result<Fetched, ListError> {
    require_https(url)?;
    let mut request = agent.get(url);
    let conditional = previous.is_some_and(|v| !v.is_empty());
    if let Some(previous) = previous {
        if let Some(etag) = &previous.etag {
            request = request.header("If-None-Match", etag);
        }
        if let Some(date) = &previous.last_modified {
            request = request.header("If-Modified-Since", date);
        }
    }
    let mut response = request.call().map_err(|_| ListError::Network)?;
    match response.status().as_u16() {
        304 if conditional => return Ok(Fetched::NotModified),
        200 => {}
        _ => return Err(ListError::Network),
    }
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .and_then(clean_validator)
    };
    let validators = Validators {
        etag: header("etag"),
        last_modified: header("last-modified"),
    };
    let cap = MAX_LIST_BYTES as u64 + 1;
    // El tope se aplica al leer, sin confiar en `Content-Length`.
    let reader = response.body_mut().with_config().limit(cap).reader();
    let mut bytes = Vec::new();
    if reader.take(cap).read_to_end(&mut bytes).is_err() {
        return Err(if bytes.len() >= MAX_LIST_BYTES {
            ListError::TooLarge
        } else {
            ListError::Network
        });
    }
    validate_list(bytes).map(|text| Fetched::New { text, validators })
}

/// Baja un archivo de tamaño conocido (recursos de uBlock Origin). Más bytes o menos que
/// `expected` es un error; la huella la comprueba quien llama.
pub(crate) fn download_exact(
    agent: &ureq::Agent,
    url: &str,
    expected: u64,
) -> Result<Vec<u8>, ListError> {
    require_https(url)?;
    let mut response = agent.get(url).call().map_err(|_| ListError::Network)?;
    if response.status().as_u16() != 200 {
        return Err(ListError::Network);
    }
    let cap = expected + 1;
    let reader = response.body_mut().with_config().limit(cap).reader();
    let mut bytes = Vec::new();
    if reader.take(cap).read_to_end(&mut bytes).is_err() {
        return Err(if bytes.len() as u64 > expected {
            ListError::TooLarge
        } else {
            ListError::Network
        });
    }
    match (bytes.len() as u64).cmp(&expected) {
        std::cmp::Ordering::Equal => Ok(bytes),
        std::cmp::Ordering::Greater => Err(ListError::TooLarge),
        std::cmp::Ordering::Less => Err(ListError::Network),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validators_are_visible_ascii_with_a_cap() {
        assert_eq!(
            clean_validator(" W/\"6b05-1f7e\" "),
            Some("W/\"6b05-1f7e\"".to_owned())
        );
        assert_eq!(
            clean_validator("Tue, 24 Nov 2026 19:56:28 GMT").as_deref(),
            Some("Tue, 24 Nov 2026 19:56:28 GMT")
        );
        for bad in ["", "   ", "a\nb", "a\rb", "ñandú", "a\u{7f}"] {
            assert_eq!(clean_validator(bad), None, "{bad:?}");
        }
        assert_eq!(clean_validator(&"a".repeat(MAX_VALIDATOR_LEN + 1)), None);
        assert!(clean_validator(&"a".repeat(MAX_VALIDATOR_LEN)).is_some());
    }

    #[test]
    fn only_https_is_accepted() {
        assert_eq!(require_https("https://example.com/a.txt"), Ok(()));
        assert_eq!(require_https("HTTPS://example.com/a.txt"), Ok(()));
        for bad in [
            "http://example.com/a.txt",
            "ftp://example.com/a.txt",
            "file:///C:/a.txt",
            "//example.com/a.txt",
            "example.com",
            "https://",
            "",
        ] {
            assert_eq!(require_https(bad), Err(ListError::NotHttps), "{bad}");
        }
    }

    #[test]
    fn idle_timeout_is_shorter_than_total() {
        assert!(IDLE_TIMEOUT < TOTAL_TIMEOUT);
        assert!(TOTAL_TIMEOUT >= Duration::from_secs(300));
    }

    #[test]
    fn download_refuses_http_without_connecting() {
        let agent = agent();
        assert!(matches!(
            download(&agent, "http://127.0.0.1:1/lista.txt", None),
            Err(ListError::NotHttps)
        ));
    }
}

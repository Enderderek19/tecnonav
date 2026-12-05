//! Navegación fallida del marco principal, con el motivo traducido a un tipo propio.
//!
//! Con la página de error del motor apagada ([`crate::WebView::set_builtin_error_page`]), quien
//! decide qué ver cuando una dirección no carga es la aplicación. Aquí solo se traduce el
//! `COREWEBVIEW2_WEB_ERROR_STATUS` de `NavigationCompleted`. Un certificado inválido es un fallo;
//! la salida para la red local está en `cert.rs`.

/// Por qué no cargó una dirección.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavFailureKind {
    /// Sin conexión de red en el equipo.
    Offline,
    /// El nombre del servidor no existe o no se pudo resolver (DNS).
    NameNotResolved,
    /// Certificado del sitio inválido: vencido, revocado, de otro nombre o no confiable.
    Certificate,
    /// El servidor rechazó la conexión o no se pudo alcanzar.
    Refused,
    /// El servidor tardó demasiado en responder.
    TimedOut,
    /// La conexión se cortó o la respuesta no fue válida.
    Interrupted,
    /// Cualquier otro motivo.
    Other,
}

/// Navegación fallida del marco principal ([`crate::WebViewEvent::NavigationFailed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationFailure {
    pub kind: NavFailureKind,
    /// Valor crudo de `COREWEBVIEW2_WEB_ERROR_STATUS`, para el diagnóstico.
    pub status: i32,
    /// Dirección que falló. Solo para la aplicación: no va al registro.
    pub url: String,
}

// Valores de `COREWEBVIEW2_WEB_ERROR_STATUS` (documentación de Microsoft).
const CERT_COMMON_NAME_INCORRECT: i32 = 1;
const CERT_EXPIRED: i32 = 2;
const CLIENT_CERT_CONTAINS_ERRORS: i32 = 3;
const CERT_REVOKED: i32 = 4;
const CERT_INVALID: i32 = 5;
const SERVER_UNREACHABLE: i32 = 6;
const TIMEOUT: i32 = 7;
const INVALID_SERVER_RESPONSE: i32 = 8;
const CONNECTION_ABORTED: i32 = 9;
const CONNECTION_RESET: i32 = 10;
const DISCONNECTED: i32 = 11;
const CANNOT_CONNECT: i32 = 12;
const HOST_NAME_NOT_RESOLVED: i32 = 13;
const OPERATION_CANCELED: i32 = 14;

/// Traduce el estado de error del motor. `None` si no es un fallo que mostrar: la navegación
/// la canceló la persona o el guardián, o la respuesta no era una página (una descarga, un 204).
/// Ahí el motor «corta» la navegación sin poner documento nuevo (`committed` es falso): la página
/// anterior sigue a la vista y así debe quedar. Un corte de verdad sí pone un documento de error.
///
/// `http_status` es el código HTTP de la respuesta (0 si no llegó ninguna). Si el servidor
/// respondió, aunque sea con un código de error (el 403 del reto de Cloudflare, un 404, un 500),
/// lo que se ve es su propia página, como en Chrome: no es un fallo de red y no se tapa.
pub(crate) fn classify(status: i32, committed: bool, http_status: i32) -> Option<NavFailureKind> {
    if http_status > 0 {
        return None;
    }
    Some(match status {
        OPERATION_CANCELED => return None,
        CONNECTION_ABORTED if !committed => return None,
        DISCONNECTED => NavFailureKind::Offline,
        HOST_NAME_NOT_RESOLVED => NavFailureKind::NameNotResolved,
        CERT_COMMON_NAME_INCORRECT
        | CERT_EXPIRED
        | CLIENT_CERT_CONTAINS_ERRORS
        | CERT_REVOKED
        | CERT_INVALID => NavFailureKind::Certificate,
        CANNOT_CONNECT | SERVER_UNREACHABLE => NavFailureKind::Refused,
        TIMEOUT => NavFailureKind::TimedOut,
        CONNECTION_ABORTED | CONNECTION_RESET | INVALID_SERVER_RESPONSE => {
            NavFailureKind::Interrupted
        }
        _ => NavFailureKind::Other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_each_status_to_its_kind() {
        assert_eq!(
            classify(DISCONNECTED, true, 0),
            Some(NavFailureKind::Offline)
        );
        assert_eq!(
            classify(HOST_NAME_NOT_RESOLVED, true, 0),
            Some(NavFailureKind::NameNotResolved)
        );
        for status in 1..=5 {
            assert_eq!(classify(status, true, 0), Some(NavFailureKind::Certificate));
        }
        assert_eq!(
            classify(CANNOT_CONNECT, true, 0),
            Some(NavFailureKind::Refused)
        );
        assert_eq!(classify(TIMEOUT, true, 0), Some(NavFailureKind::TimedOut));
        assert_eq!(
            classify(CONNECTION_RESET, true, 0),
            Some(NavFailureKind::Interrupted)
        );
        assert_eq!(classify(0, true, 0), Some(NavFailureKind::Other));
        assert_eq!(classify(99, true, 0), Some(NavFailureKind::Other));
    }

    #[test]
    fn a_server_answer_is_not_a_failure_even_with_an_error_code() {
        // El reto de Cloudflare llega con 403 y estado desconocido: es la página del servidor.
        assert_eq!(classify(0, true, 403), None);
        assert_eq!(classify(0, true, 404), None);
        assert_eq!(classify(0, true, 500), None);
        // Sin respuesta del servidor sigue siendo un fallo.
        assert_eq!(classify(0, true, 0), Some(NavFailureKind::Other));
        assert_eq!(
            classify(CANNOT_CONNECT, true, 0),
            Some(NavFailureKind::Refused)
        );
    }

    #[test]
    fn a_canceled_navigation_is_not_a_failure() {
        assert_eq!(classify(OPERATION_CANCELED, true, 0), None);
    }

    #[test]
    fn a_download_or_an_empty_answer_is_not_a_failure() {
        assert_eq!(classify(CONNECTION_ABORTED, false, 0), None);
        // Con documento de error sí se cortó.
        assert_eq!(
            classify(CONNECTION_ABORTED, true, 0),
            Some(NavFailureKind::Interrupted)
        );
    }
}

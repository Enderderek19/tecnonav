//! Certificados no válidos: qué servidores los presentan y cuáles aceptó la persona.
//!
//! Por omisión el motor no carga un sitio con certificado no válido y aquí no se cambia. La única
//! salida es [`crate::WebView::accept_certificate`], que la aplicación llama después de preguntar
//! en la interfaz propia, y solo vale para un equipo de la red local ([`is_local_network_host`])
//! o un servidor que se abre por su dirección IPv4 (1.12.3, [`accepts_invalid_certificate`]).
//!
//! Lo aceptado es **ese** certificado en **ese** servidor y puerto, hasta que se cierre TECNO NAV:
//! si el servidor presenta otro, vuelve a fallar. Un sitio aceptado sigue contando como inseguro
//! para la bóveda en todas las vistas, porque el motor ya no vuelve a avisar en las demás
//! (G11B-06).

use std::cell::RefCell;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW,
    ICoreWebView2ServerCertificateErrorDetectedEventArgs,
};

use super::{
    Shared,
    fill::{cert_blocked, host_of_uri, is_local_network_host},
    note_cert_error_host, read_string,
};

/// Máximo de certificados que esperan respuesta en una vista y de los aceptados.
const MAX_CERTS: usize = 32;

/// Un certificado no válido y el servidor que lo presentó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Certificate {
    /// `host:puerto`, en minúsculas.
    site: String,
    host: String,
    pem: String,
}

thread_local! {
    /// Lo que aceptó la persona en esta ejecución. Todas las vistas viven en el hilo de interfaz.
    static ACCEPTED: RefCell<Vec<Certificate>> = const { RefCell::new(Vec::new()) };
}

/// Servidores a los que la persona puede seguir con un certificado no válido: los de la red local
/// y los que se abren por su dirección IPv4 (un servidor propio: un VPS, una central, un panel).
/// Un nombre de internet no: ahí viven bancos y correos, y es donde un intermediario se hace pasar
/// por ellos. Una dirección IP no tiene listas HSTS y casi nunca un certificado público.
fn accepts_invalid_certificate(host: &str) -> bool {
    is_local_network_host(host) || is_public_ipv4(host)
}

/// IPv4 escrita en su forma canónica (`203.0.113.10`, sin ceros a la izquierda) que no es del
/// propio equipo, ni reservada, ni de difusión.
fn is_public_ipv4(host: &str) -> bool {
    let Ok(ip) = host.parse::<std::net::Ipv4Addr>() else {
        return false;
    };
    let first = ip.octets()[0];
    ip.to_string() == host
        && !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_broadcast()
        && !ip.is_multicast()
        && first != 0
        && first < 240
}

/// `host:puerto` y host de una dirección `https` a la que se puede seguir con un certificado no
/// válido ([`accepts_invalid_certificate`]). `None` para cualquier otra.
fn local_site(url: &str) -> Option<(String, String)> {
    let host = host_of_uri(url)?;
    let rest = url.strip_prefix("https://")?;
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let port = match host_port.split_once(':') {
        Some((_, port)) => port.parse::<u16>().ok()?,
        None => 443,
    };
    accepts_invalid_certificate(&host).then(|| (format!("{host}:{port}"), host))
}

/// ¿Se le puede ofrecer a la persona seguir a `url` con un certificado no válido?
pub fn can_accept_certificate(url: &str) -> bool {
    local_site(url).is_some()
}

/// Anota `cert` sin repetir el servidor; con el tope lleno sale el más viejo.
fn remember(list: &mut Vec<Certificate>, cert: Certificate) {
    list.retain(|known| known.site != cert.site);
    if list.len() >= MAX_CERTS {
        list.remove(0);
    }
    list.push(cert);
}

/// El motor recibió un certificado no válido: se anota el servidor y, si la persona ya aceptó ese
/// mismo certificado, se deja pasar. Si no, la carga falla como siempre.
pub(crate) fn on_error(
    shared: &Shared,
    args: &ICoreWebView2ServerCertificateErrorDetectedEventArgs,
) {
    // SAFETY: `args` válido en su hilo.
    let Ok(url) = read_string(|out| unsafe { args.RequestUri(out) }) else {
        return;
    };
    let Some(host) = host_of_uri(&url) else {
        return;
    };
    note_cert_error_host(shared, host);
    let Some((site, host)) = local_site(&url) else {
        return;
    };
    // SAFETY: `args` y el certificado son válidos en su hilo durante el aviso.
    let pem = unsafe { args.ServerCertificate() }
        .and_then(|cert| read_string(|out| unsafe { cert.ToPemEncoding(out) }))
        .unwrap_or_default();
    if pem.is_empty() {
        return;
    }
    let cert = Certificate { site, host, pem };
    if ACCEPTED.with_borrow(|list| list.contains(&cert)) {
        // SAFETY: como arriba. El motor recuerda la respuesta para ese servidor y certificado.
        let _ =
            unsafe { args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW) };
    } else {
        remember(&mut shared.cert_pending.borrow_mut(), cert);
    }
}

/// La persona aceptó seguir a `url`: vale el último certificado que esa vista recibió de ese
/// servidor. `false` si no hay ninguno o el servidor no es de los que se pueden aceptar.
pub(crate) fn accept(shared: &Shared, url: &str) -> bool {
    let Some((site, _)) = local_site(url) else {
        return false;
    };
    let found = (shared.cert_pending.borrow().iter())
        .find(|cert| cert.site == site)
        .cloned();
    let Some(cert) = found else {
        return false;
    };
    ACCEPTED.with_borrow_mut(|list| remember(list, cert));
    true
}

/// ¿Hay un certificado no válido, aceptado o no, en el servidor de `origin`? La bóveda no actúa ahí
/// (G11-04).
pub(crate) fn blocked(shared: &Shared, origin: &str) -> bool {
    cert_blocked(&shared.cert_error_hosts.borrow(), origin)
        || host_of_uri(origin)
            .is_some_and(|host| ACCEPTED.with_borrow(|list| list.iter().any(|c| c.host == host)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_machines_of_the_local_network() {
        assert_eq!(
            local_site("https://192.168.0.5:444/index.php?menu=x"),
            Some(("192.168.0.5:444".into(), "192.168.0.5".into()))
        );
        assert_eq!(
            local_site("https://Servidor/"),
            Some(("servidor:443".into(), "servidor".into()))
        );
        for url in [
            "http://192.168.0.5/",
            "https://banco.com/",
            "https://203.0.113.10.nip.io/",
            "https://0203.0.113.10/",
            "https://127.0.0.1/",
            "https://0.0.0.0/",
            "https://255.255.255.255/",
            "https://224.0.0.1/",
            "https://240.0.0.1/",
            "https://[2001:db8::1]/",
            "https://192.168.0.5.malo.com/",
            "https://192.168.0.5@malo.com/",
            "https://localhost/",
            "https://192.168.0.5:puerto/",
            "https://192.168.0.5:99999/",
            "javascript:alert(1)",
            "",
        ] {
            assert_eq!(local_site(url), None, "{url}");
            assert!(!can_accept_certificate(url), "{url}");
        }
    }

    #[test]
    fn a_server_opened_by_its_ip_address_can_be_accepted() {
        assert_eq!(
            local_site("https://203.0.113.10:8443/"),
            Some(("203.0.113.10:8443".into(), "203.0.113.10".into()))
        );
        assert!(can_accept_certificate("https://203.0.113.10/panel"));
        assert!(can_accept_certificate("https://8.8.8.8/"));
        // Un nombre de internet sigue sin salida, aunque apunte a esa dirección.
        assert!(!can_accept_certificate(
            "https://servidor.example.com:8443/"
        ));
    }

    #[test]
    fn a_new_certificate_replaces_the_one_of_its_server() {
        let cert = |site: &str, pem: &str| Certificate {
            site: site.into(),
            host: site.split(':').next().unwrap_or_default().into(),
            pem: pem.into(),
        };
        let mut list = Vec::new();
        remember(&mut list, cert("a:443", "1"));
        remember(&mut list, cert("a:444", "2"));
        remember(&mut list, cert("a:443", "3"));
        assert_eq!(list, [cert("a:444", "2"), cert("a:443", "3")]);
        // El mismo servidor con otro certificado no es lo aceptado.
        assert!(!list.contains(&cert("a:443", "1")));
        for i in 0..2 * MAX_CERTS {
            remember(&mut list, cert(&format!("b{i}:443"), "x"));
        }
        assert_eq!(list.len(), MAX_CERTS);
    }
}

//! Opciones de desarrollo de Ajustes › Desarrollo: banderas del motor que en Chrome están
//! escondidas en `chrome://flags` o en la línea de órdenes, aquí a la vista.
//!
//! Lógica pura. Solo se ofrecen banderas de la tabla de Microsoft para WebView2
//! (<https://learn.microsoft.com/microsoft-edge/webview2/concepts/webview-features-flags>) que no
//! debilitan el aislamiento ni la seguridad de las demás páginas (regla 4). Todas vienen
//! apagadas: sin ninguna encendida, el motor arranca sin argumentos, igual que siempre. El motor
//! lee las banderas al arrancar, así que un cambio se aplica al reiniciar TECNO NAV.

use std::net::Ipv4Addr;

/// Sitios `http` de la red que se pueden tratar como seguros, como máximo.
pub const MAX_SECURE_SITES: usize = 20;
/// Sitios sugeridos (abiertos en una pestaña), como máximo.
pub const MAX_SUGGESTED: usize = 8;

/// Bandera de Chromium para tratar orígenes `http` como seguros (lista separada por comas).
pub const FLAG_SECURE_SITES: &str = "unsafely-treat-insecure-origin-as-secure";
/// Acepta certificados no válidos solo en `localhost`.
pub const FLAG_LOCALHOST: &str = "allow-insecure-localhost";
/// Funciones de la plataforma web que Chromium todavía está probando.
pub const FLAG_EXPERIMENTAL: &str = "enable-experimental-web-platform-features";
/// Cámara y micrófono de prueba (imagen y tono generados por el motor).
pub const FLAG_FAKE_MEDIA: &str = "use-fake-device-for-media-stream";

/// Terminaciones de nombres que solo existen dentro de una red.
const LOCAL_SUFFIXES: [&str; 5] = [".local", ".lan", ".internal", ".home.arpa", ".localdomain"];
/// Largo máximo de lo que se acepta escribir como sitio, en caracteres.
pub const MAX_SITE_CHARS: usize = 300;
/// Largo máximo de un nombre de host.
const MAX_HOST_CHARS: usize = 253;

/// Opciones de desarrollo guardadas en el `ajustes.json` del equipo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DevSettings {
    /// Orígenes `http` de la red tratados como seguros (`http://192.168.1.20:8080`). Ordenados,
    /// sin repetir, cada uno validado con [`local_origin`].
    pub secure_sites: Vec<String>,
    /// Aceptar certificados no válidos en `localhost`.
    pub localhost_certificates: bool,
    /// Funciones web experimentales.
    pub experimental_web: bool,
    /// Cámara y micrófono de prueba.
    pub fake_media: bool,
}

impl DevSettings {
    /// Argumentos del motor para estas opciones; vacío si no hay ninguna encendida. Cada sitio
    /// se vuelve a validar aquí: un archivo editado a mano no mete nada en la línea de órdenes.
    pub fn engine_arguments(&self) -> String {
        let mut args: Vec<String> = Vec::new();
        let sites = clean_sites(self.secure_sites.iter().map(String::as_str));
        if !sites.is_empty() {
            args.push(format!("--{FLAG_SECURE_SITES}={}", sites.join(",")));
        }
        if self.localhost_certificates {
            args.push(format!("--{FLAG_LOCALHOST}"));
        }
        if self.experimental_web {
            args.push(format!("--{FLAG_EXPERIMENTAL}"));
        }
        if self.fake_media {
            args.push(format!("--{FLAG_FAKE_MEDIA}"));
        }
        args.join(" ")
    }

    /// Agrega un sitio escrito por la persona. Devuelve el texto del error, en español, si no
    /// se puede. Agregar uno que ya está no cambia nada.
    pub fn add_site(&mut self, text: &str) -> Result<(), &'static str> {
        let origin = local_origin(text)?;
        if self.secure_sites.contains(&origin) {
            return Ok(());
        }
        if self.secure_sites.len() >= MAX_SECURE_SITES {
            return Err("Ya hay 20 sitios en la lista. Quite uno para agregar otro.");
        }
        self.secure_sites.push(origin);
        self.secure_sites.sort();
        Ok(())
    }

    /// Quita un sitio de la lista; `false` si no estaba.
    pub fn remove_site(&mut self, origin: &str) -> bool {
        let before = self.secure_sites.len();
        self.secure_sites.retain(|site| site != origin);
        self.secure_sites.len() != before
    }
}

/// Sitios válidos, ordenados y sin repetir, como máximo [`MAX_SECURE_SITES`].
pub fn clean_sites<'a>(sites: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut clean: Vec<String> = sites
        .into_iter()
        .filter_map(|site| local_origin(site).ok())
        .collect();
    clean.sort();
    clean.dedup();
    clean.truncate(MAX_SECURE_SITES);
    clean
}

/// Sitios `http` de la red abiertos en pestañas que todavía no están en `listed`, para
/// agregarlos sin escribir. En el orden de las pestañas, sin repetir.
pub fn suggestions<'a>(urls: impl IntoIterator<Item = &'a str>, listed: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for url in urls {
        if !url
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
        {
            continue;
        }
        if let Ok(origin) = local_origin(url)
            && !listed.contains(&origin)
            && !found.contains(&origin)
        {
            found.push(origin);
            if found.len() == MAX_SUGGESTED {
                break;
            }
        }
    }
    found
}

/// Origen `http` de la red local, normalizado (`http://servidor:8080`), a partir de lo que la
/// persona escribió o de la dirección de una pestaña. Sin esquema se entiende `http`. El
/// camino, la consulta y el fragmento se descartan. Error: el texto para la persona.
pub fn local_origin(text: &str) -> Result<String, &'static str> {
    const INVALID: &str = "Escriba la dirección del sitio, por ejemplo http://192.168.1.20:8080.";
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_SITE_CHARS {
        return Err(INVALID);
    }
    let lower = text.to_ascii_lowercase();
    let rest = if let Some(rest) = lower.strip_prefix("http://") {
        rest
    } else if lower.starts_with("https://") {
        return Err("Ese sitio ya es seguro (https). Esta lista es solo para sitios http.");
    } else if lower.contains("://") {
        return Err(INVALID);
    } else {
        lower.as_str()
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return Err(INVALID);
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => {
            let ok = !port.is_empty()
                && port.len() <= 5
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u32>().is_ok_and(|p| (1..=65_535).contains(&p));
            if !ok {
                return Err(INVALID);
            }
            (host, Some(port.trim_start_matches('0')))
        }
        None => (authority, None),
    };
    if !valid_host(host) {
        return Err(INVALID);
    }
    if host == "localhost" || host.ends_with(".localhost") || is_loopback(host) {
        return Err("localhost ya se trata como seguro: no hace falta agregarlo.");
    }
    if !is_local_host(host) {
        return Err(
            "Solo se aceptan sitios de su red: 192.168.x.x, 10.x.x.x, 172.16 a 172.31, nombres sin punto o terminados en .local, .lan o .internal.",
        );
    }
    Ok(match port {
        // `http://x:80` es el mismo origen que `http://x`.
        Some("80") | None => format!("http://{host}"),
        Some(port) => format!("http://{host}:{port}"),
    })
}

/// Nombre de host o IPv4 bien formado: letras, cifras, puntos y guiones, sin etiquetas vacías.
fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= MAX_HOST_CHARS
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && host
            .split('.')
            .all(|label| !label.is_empty() && label.len() <= 63 && !label.starts_with('-'))
}

fn is_loopback(host: &str) -> bool {
    host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
}

/// ¿El host solo existe dentro de la red? IPv4 privada, de enlace local o compartida
/// (100.64/10, la de las redes privadas virtuales como Tailscale); un nombre sin punto (como
/// los de una red de Windows) o con una terminación local.
fn is_local_host(host: &str) -> bool {
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        let [a, b, ..] = ip.octets();
        return ip.is_private() || ip.is_link_local() || (a == 100 && (64..128).contains(&b));
    }
    // Un número suelto con puntos que no es IPv4 válida no es un nombre.
    if host
        .split('.')
        .all(|label| label.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    !host.contains('.') || LOCAL_SUFFIXES.iter().any(|suffix| host.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_on_means_no_engine_arguments() {
        assert_eq!(DevSettings::default().engine_arguments(), "");
    }

    #[test]
    fn every_option_maps_to_its_flag() {
        let dev = DevSettings {
            secure_sites: vec!["http://192.168.1.20:8080".into(), "http://central".into()],
            localhost_certificates: true,
            experimental_web: true,
            fake_media: true,
        };
        assert_eq!(
            dev.engine_arguments(),
            "--unsafely-treat-insecure-origin-as-secure=http://192.168.1.20:8080,http://central \
             --allow-insecure-localhost --enable-experimental-web-platform-features \
             --use-fake-device-for-media-stream"
        );
    }

    #[test]
    fn a_hand_edited_site_never_reaches_the_command_line() {
        let dev = DevSettings {
            secure_sites: vec![
                "http://10.0.0.5 --disable-web-security".into(),
                "http://example.com".into(),
                "http://10.0.0.5".into(),
            ],
            ..DevSettings::default()
        };
        assert_eq!(
            dev.engine_arguments(),
            "--unsafely-treat-insecure-origin-as-secure=http://10.0.0.5"
        );
    }

    #[test]
    fn local_sites_are_normalized() {
        for (text, origin) in [
            ("192.168.1.20", "http://192.168.1.20"),
            (
                "HTTP://192.168.1.20:8080/panel?x=1#y",
                "http://192.168.1.20:8080",
            ),
            ("http://10.1.2.3:80/", "http://10.1.2.3"),
            ("172.16.0.9:3000", "http://172.16.0.9:3000"),
            ("172.31.255.1", "http://172.31.255.1"),
            ("169.254.10.10", "http://169.254.10.10"),
            ("100.101.102.103:8000", "http://100.101.102.103:8000"),
            ("central", "http://central"),
            ("http://servidor-01:0081", "http://servidor-01:81"),
            ("impresora.local", "http://impresora.local"),
            ("nas.lan:5000", "http://nas.lan:5000"),
            ("app.internal", "http://app.internal"),
            ("router.home.arpa", "http://router.home.arpa"),
        ] {
            assert_eq!(local_origin(text).as_deref(), Ok(origin), "{text}");
        }
    }

    #[test]
    fn public_secure_or_odd_sites_are_refused() {
        for text in [
            "",
            "   ",
            "https://192.168.1.20",
            "ftp://192.168.1.20",
            "http://example.com",
            "8.8.8.8",
            "172.32.0.1",
            "100.128.0.1",
            "localhost:3000",
            "http://127.0.0.1:8080",
            "app.localhost",
            "http://user:clave@192.168.1.1",
            "http://192.168.1.20:99999",
            "http://192.168.1.20:",
            "http://192.168.1.20:8o",
            "http://192.168.1",
            "999.1.1.1",
            "http://servidor..local",
            "http://-malo.local",
            "http://[fd00::1]",
            "http://sitio_raro.local",
            "http://a b.local",
        ] {
            assert!(local_origin(text).is_err(), "{text}");
        }
        let long = format!("http://{}.local", "a".repeat(MAX_SITE_CHARS));
        assert!(local_origin(&long).is_err());
    }

    #[test]
    fn adding_and_removing_sites_keeps_the_list_tidy() {
        let mut dev = DevSettings::default();
        assert_eq!(dev.add_site("192.168.1.30"), Ok(()));
        assert_eq!(dev.add_site("http://10.0.0.2/x"), Ok(()));
        assert_eq!(dev.add_site("192.168.1.30:80"), Ok(()));
        assert_eq!(dev.secure_sites, ["http://10.0.0.2", "http://192.168.1.30"]);
        assert!(dev.add_site("example.com").is_err());
        assert!(dev.remove_site("http://10.0.0.2"));
        assert!(!dev.remove_site("http://10.0.0.2"));
        assert_eq!(dev.secure_sites, ["http://192.168.1.30"]);
    }

    #[test]
    fn the_list_has_a_ceiling() {
        let mut dev = DevSettings::default();
        for n in 0..MAX_SECURE_SITES {
            assert_eq!(dev.add_site(&format!("10.0.0.{n}")), Ok(()));
        }
        assert!(dev.add_site("10.0.1.1").is_err());
        assert_eq!(dev.add_site("10.0.0.3"), Ok(()));
        assert_eq!(dev.secure_sites.len(), MAX_SECURE_SITES);
    }

    #[test]
    fn open_local_http_tabs_are_suggested_once() {
        let urls = [
            "http://192.168.1.20:8080/panel",
            "https://192.168.1.21/",
            "https://interno.tecnonav.example/ajustes.html",
            "http://example.com/",
            "http://192.168.1.20:8080/otra",
            "http://central/",
            "http://10.0.0.9/",
        ];
        let listed = vec!["http://10.0.0.9".to_owned()];
        assert_eq!(
            suggestions(urls, &listed),
            ["http://192.168.1.20:8080", "http://central"]
        );
    }

    #[test]
    fn no_offered_flag_is_forbidden_by_rule_4() {
        let forbidden = [
            "disable-web-security",
            "disable-site-isolation-trials",
            "no-sandbox",
            "ignore-certificate-errors",
            "remote-debugging",
            "allow-file-access-from-files",
        ];
        let all = DevSettings {
            secure_sites: vec!["http://10.0.0.1".into()],
            localhost_certificates: true,
            experimental_web: true,
            fake_media: true,
        }
        .engine_arguments();
        for flag in forbidden {
            assert!(!all.contains(flag), "{flag}");
        }
    }
}

//! Del texto que el usuario escribe en la barra de direcciones a una dirección navegable.
//!
//! Lógica pura. El texto es entrada del usuario: solo salen de aquí direcciones `http`,
//! `https`, `file` o `about:blank`. Cualquier otro esquema (`javascript:`, `data:`) se
//! trata como búsqueda, para que pegar un texto así no ejecute nada.

use std::borrow::Cow;

const SEARCH_URL: &str = "https://www.google.com/search?q=";

/// Dirección a la que se navega para el texto escrito. `None` si el texto está vacío.
pub fn resolve(input: &str) -> Option<String> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if text.eq_ignore_ascii_case("about:blank") {
        return Some(String::from("about:blank"));
    }
    if let Some(page) = tn_pages::page_of_alias(text) {
        return Some(page.to_owned());
    }
    if let Some(page) = browser_page(text) {
        return Some(page);
    }
    if has_allowed_scheme(text) {
        // Un `file://` hacia un equipo de internet haría que Windows se conecte por SMB o
        // WebDAV y le entregue la identidad de la persona (hash NTLM). Solo se abren archivos
        // del propio equipo o de la red local; lo demás va al buscador.
        if file_host(text).is_some_and(|host| !is_lan_file_host(host)) {
            return Some(format!("{SEARCH_URL}{}", encode_query(text)));
        }
        return Some(text.to_owned());
    }
    // Una ruta de Windows (`C:\carpeta\archivo.html`, `\\servidor\recurso`) se abre como
    // archivo local. Nunca se manda al buscador: es un dato del equipo.
    if let Some(url) = local_path_url(text) {
        return Some(url);
    }
    if looks_like_host(text) {
        let scheme = if is_local_host(text) { "http" } else { "https" };
        return Some(format!("{scheme}://{text}"));
    }
    Some(format!("{SEARCH_URL}{}", encode_query(text)))
}

/// Dirección de la búsqueda de `text` en el buscador de la barra de direcciones, sin importar
/// cómo se vea el texto (una dirección o un host también se busca). Para «Buscar en la web»
/// del menú de la página. Vacío no busca nada.
pub fn search_url(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some(format!("{SEARCH_URL}{}", encode_query(text)))
}

/// ¿La dirección resuelta por [`resolve`] es una búsqueda (y no una página)?
pub fn is_search(url: &str) -> bool {
    url.starts_with(SEARCH_URL)
}

/// Texto que se muestra en la barra para la dirección de una pestaña.
pub fn display(url: &str) -> &str {
    if url.eq_ignore_ascii_case("about:blank") {
        ""
    } else {
        url
    }
}

/// Dirección como la ve la persona: las páginas internas con su nombre (`tecnonav://ajustes`),
/// lo demás tal cual.
pub fn shown(url: &str) -> Cow<'_, str> {
    tn_pages::alias_of(url).map_or(Cow::Borrowed(url), Cow::Owned)
}

/// Host en minúsculas de una dirección `http` o `https`, sin usuario ni puerto. Sirve para
/// recordar los sitios que la persona decidió abrir pese al aviso del escudo.
pub fn site_host(url: &str) -> Option<String> {
    site_host_raw(url).map(str::to_ascii_lowercase)
}

/// ¿El host de `url` (como en [`site_host`]) es `host`, sin distinguir mayúsculas? No reserva
/// memoria: sirve para el camino caliente de cada petición.
pub fn host_is(url: &str, host: &str) -> bool {
    site_host_raw(url).is_some_and(|found| found.eq_ignore_ascii_case(host))
}

/// Host de la dirección tal como está escrito (sin pasar a minúsculas), sin reservar memoria.
fn site_host_raw(url: &str) -> Option<&str> {
    let rest = strip_prefix_ignore_case(url, "https://")
        .or_else(|| strip_prefix_ignore_case(url, "http://"))?;
    let authority = authority(rest);
    let after_user = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if after_user.starts_with('[') {
        // IPv6: el puerto va después del corchete de cierre.
        after_user.split_inclusive(']').next().unwrap_or(after_user)
    } else {
        after_user.split(':').next().unwrap_or(after_user)
    };
    (!host.is_empty()).then_some(host)
}

/// Quita `prefix` (solo ASCII) del inicio de `text` sin distinguir mayúsculas.
fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Largo máximo del nombre de una bandera de `chrome://flags/#nombre`.
const MAX_FLAG_CHARS: usize = 100;

/// Páginas propias de Chrome, Edge o Brave (`chrome://flags/#bandera`, `edge://settings`,
/// `about:flags`) que se pegan en la barra: van a su equivalente de TECNO NAV, a la vista. Una
/// bandera lleva a Ajustes › Desarrollo, que la señala o dice que no está. `None`: sin
/// equivalente (sigue el camino de siempre).
fn browser_page(text: &str) -> Option<String> {
    use tn_pages::{
        BOOKMARKS_URL, DOWNLOADS_URL, HISTORY_URL, NEW_TAB_URL, PASSWORDS_URL, SETTINGS_URL,
    };
    let lower = text.to_ascii_lowercase();
    let rest = ["chrome://", "edge://", "brave://", "about:"]
        .iter()
        .find_map(|scheme| lower.strip_prefix(scheme))?;
    let (path, fragment) = match rest.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment)),
        None => (rest, None),
    };
    let path = path.split('?').next().unwrap_or_default().trim_matches('/');
    let (name, sub) = path.split_once('/').unwrap_or((path, ""));
    let sub = sub.split('/').next().unwrap_or_default();
    let section = |part: &str| format!("{SETTINGS_URL}#{part}");
    Some(match name {
        "flags" => {
            let flag = fragment
                .and_then(|f| f.split(['@', '/', '?']).next())
                .filter(|f| {
                    !f.is_empty()
                        && f.len() <= MAX_FLAG_CHARS
                        && f.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                });
            match flag {
                Some(flag) => section(&format!("desarrollo/{flag}")),
                None => section("desarrollo"),
            }
        }
        "settings" => match sub {
            "content" | "privacy" | "security" | "cookies" | "clearbrowserdata" | "sitedata" => {
                section("privacidad")
            }
            "passwords" | "autofill" => PASSWORDS_URL.to_owned(),
            "performance" | "system" => section("rendimiento"),
            "people" | "profiles" | "manageprofile" => section("perfiles"),
            "help" => section("acerca"),
            _ => SETTINGS_URL.to_owned(),
        },
        "history" => HISTORY_URL.to_owned(),
        "downloads" => DOWNLOADS_URL.to_owned(),
        "bookmarks" | "favorites" => BOOKMARKS_URL.to_owned(),
        "password-manager" | "wallet" => PASSWORDS_URL.to_owned(),
        "newtab" | "new-tab-page" => NEW_TAB_URL.to_owned(),
        "version" | "help" => section("acerca"),
        _ => return None,
    })
}

fn has_allowed_scheme(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["http://", "https://", "file://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme) && lower.len() > scheme.len())
        && !text.contains(char::is_whitespace)
}

/// Host de una dirección `file://` (vacío en `file:///C:/...`). `None` si no es `file://`.
fn file_host(url: &str) -> Option<&str> {
    let rest = strip_prefix_ignore_case(url, "file://")?;
    Some(authority(rest))
}

/// Equipos de los que se abren archivos: el propio (`file:///`, `localhost`), un nombre de red
/// local de una sola parte (`\\servidor`) o una IPv4 privada. Nunca un dominio de internet.
fn is_lan_file_host(host: &str) -> bool {
    host.is_empty()
        || host.eq_ignore_ascii_case("localhost")
        || is_private_ipv4(host)
        || (host.len() <= 63
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

/// Parte de host y puerto: lo que va antes de la primera `/`, `?` o `#`.
fn authority(text: &str) -> &str {
    let end = text.find(['/', '?', '#']).unwrap_or(text.len());
    &text[..end]
}

fn host_and_port(text: &str) -> (&str, Option<&str>) {
    let authority = authority(text);
    match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    }
}

/// Hosts que se abren por `http`: `localhost` y las IPv4 de la red local o del propio
/// equipo (routers, impresoras, servidores de desarrollo). Una IPv4 pública va por `https`.
fn is_local_host(text: &str) -> bool {
    let (host, _) = host_and_port(text);
    host.eq_ignore_ascii_case("localhost") || is_private_ipv4(host)
}

fn is_private_ipv4(host: &str) -> bool {
    if !is_ipv4(host) {
        return false;
    }
    let octets: Vec<u8> = host.split('.').filter_map(|p| p.parse().ok()).collect();
    match octets.as_slice() {
        [10, ..] | [127, ..] | [192, 168, ..] | [169, 254, ..] => true,
        [172, second, ..] => (16..=31).contains(second),
        _ => false,
    }
}

/// Dirección `file:` para una ruta de Windows escrita o pasada como argumento. Acepta la ruta
/// entre comillas, como la copia el Explorador con "Copiar como ruta de acceso".
fn local_path_url(text: &str) -> Option<String> {
    let path = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(text);
    let bytes = path.as_bytes();
    let (prefix, rest) = if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        // `C:\ es la unidad` es una frase, no una ruta: ningún nombre empieza con espacio.
        if path[3..].starts_with(char::is_whitespace) {
            return None;
        }
        ("file:///", path)
    } else {
        // Ruta de red: `\\servidor\recurso\archivo`. El equipo tiene que ser de la red local
        // (ver `is_lan_file_host`); `\\.\` y `\\?\` son nombres de dispositivo, no equipos.
        let rest = path
            .strip_prefix(r"\\")
            .filter(|rest| !rest.is_empty() && !rest.starts_with(['\\', '/']))?;
        let host = rest.split(['\\', '/']).next().unwrap_or(rest);
        if !is_lan_file_host(host) || host.is_empty() {
            return None;
        }
        ("file://", rest)
    };
    let mut url = String::with_capacity(prefix.len() + rest.len() * 3);
    url.push_str(prefix);
    for byte in rest.bytes() {
        match byte {
            b'\\' => url.push('/'),
            b if b.is_ascii_alphanumeric() || b"-._~/:!$&'()*+,;=@".contains(&b) => {
                url.push(char::from(b));
            }
            b => url.push_str(&format!("%{b:02X}")),
        }
    }
    Some(url)
}

fn is_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            // Sin ceros a la izquierda: el motor lee `010` como octal (8), así que `010.8.8.8`
            // parecería privada y sería pública.
            .all(|part| {
                !part.is_empty()
                    && part.len() <= 3
                    && !(part.len() > 1 && part.starts_with('0'))
                    && part.parse::<u8>().is_ok()
            })
}

/// ¿El texto parece un sitio (`ejemplo.com`, `localhost:3000/ruta`, `192.168.0.1`)?
fn looks_like_host(text: &str) -> bool {
    if text.contains(char::is_whitespace) {
        return false;
    }
    let (host, port) = host_and_port(text);
    if let Some(port) = port
        && (port.is_empty() || port.len() > 5 || !port.chars().all(|c| c.is_ascii_digit()))
    {
        return false;
    }
    if host.eq_ignore_ascii_case("localhost") || is_ipv4(host) {
        return true;
    }

    let labels: Vec<&str> = host.split('.').collect();
    let valid_label = |label: &&str| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_alphanumeric() || c == '-')
    };
    // Un dominio tiene al menos dos partes y su última parte es de letras: `ejemplo.com` sí,
    // `3.14` o `archivo.` no.
    labels.len() >= 2
        && labels.iter().all(valid_label)
        && labels
            .last()
            .is_some_and(|tld| tld.len() >= 2 && tld.chars().all(char::is_alphabetic))
}

/// Codifica el texto para el parámetro de búsqueda: deja letras ASCII, dígitos y `-._~`;
/// el resto va como `%XX` sobre sus bytes UTF-8.
fn encode_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_and_edge_pages_open_their_tecno_nav_equivalent() {
        use tn_pages::{DOWNLOADS_URL, HISTORY_URL, PASSWORDS_URL, SETTINGS_URL};
        let s = |part: &str| Some(format!("{SETTINGS_URL}#{part}"));
        for (text, want) in [
            (
                "chrome://flags/#unsafely-treat-insecure-origin-as-secure",
                s("desarrollo/unsafely-treat-insecure-origin-as-secure"),
            ),
            (
                "  CHROME://FLAGS/#Allow-Insecure-Localhost ",
                s("desarrollo/allow-insecure-localhost"),
            ),
            (
                "edge://flags/#edge-something@2",
                s("desarrollo/edge-something"),
            ),
            ("chrome://flags", s("desarrollo")),
            ("about:flags", s("desarrollo")),
            ("chrome://flags/#<script>", s("desarrollo")),
            ("brave://flags/#", s("desarrollo")),
            (
                "chrome://settings/content/siteDetails?site=x",
                s("privacidad"),
            ),
            ("edge://settings/privacy", s("privacidad")),
            (
                "chrome://settings/passwords",
                Some(PASSWORDS_URL.to_owned()),
            ),
            (
                "chrome://password-manager/passwords",
                Some(PASSWORDS_URL.to_owned()),
            ),
            ("chrome://settings", Some(SETTINGS_URL.to_owned())),
            ("chrome://settings/help", s("acerca")),
            ("chrome://version", s("acerca")),
            ("chrome://history", Some(HISTORY_URL.to_owned())),
            ("edge://downloads/all", Some(DOWNLOADS_URL.to_owned())),
        ] {
            assert_eq!(resolve(text), want, "{text}");
        }
    }

    #[test]
    fn unknown_browser_pages_keep_the_old_path() {
        // Sin equivalente: igual que antes (se busca), nunca se navega a un esquema raro.
        for text in ["chrome://inspect", "edge://gpu", "about:config"] {
            let url = resolve(text).unwrap_or_default();
            assert!(is_search(&url), "{text} -> {url}");
        }
        assert_eq!(resolve("about:blank").as_deref(), Some("about:blank"));
    }

    fn search(query: &str) -> Option<String> {
        Some(format!("{SEARCH_URL}{query}"))
    }

    #[test]
    fn ignores_empty_input() {
        assert_eq!(resolve(""), None);
        assert_eq!(resolve("   "), None);
    }

    #[test]
    fn keeps_full_addresses() {
        assert_eq!(
            resolve("  https://tecnosoftt.com/productos?x=1#y  ").as_deref(),
            Some("https://tecnosoftt.com/productos?x=1#y")
        );
        assert_eq!(
            resolve("HTTP://example.com").as_deref(),
            Some("HTTP://example.com")
        );
        assert_eq!(
            resolve("file:///C:/notas/a.html").as_deref(),
            Some("file:///C:/notas/a.html")
        );
        assert_eq!(resolve("about:blank").as_deref(), Some("about:blank"));
    }

    #[test]
    fn adds_https_to_bare_sites() {
        assert_eq!(
            resolve("tecnosoftt.com").as_deref(),
            Some("https://tecnosoftt.com")
        );
        assert_eq!(
            resolve("docs.rs/windows/latest?search=hwnd").as_deref(),
            Some("https://docs.rs/windows/latest?search=hwnd")
        );
        assert_eq!(
            resolve("ejemplo.com.co:8443/panel").as_deref(),
            Some("https://ejemplo.com.co:8443/panel")
        );
        assert_eq!(
            resolve("año.example").as_deref(),
            Some("https://año.example")
        );
    }

    #[test]
    fn uses_http_for_local_addresses() {
        assert_eq!(
            resolve("localhost:3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            resolve("192.168.1.10/admin").as_deref(),
            Some("http://192.168.1.10/admin")
        );
        assert_eq!(
            resolve("127.0.0.1:8765/a.html").as_deref(),
            Some("http://127.0.0.1:8765/a.html")
        );
        assert_eq!(resolve("172.20.0.5").as_deref(), Some("http://172.20.0.5"));
    }

    #[test]
    fn uses_https_for_public_ipv4() {
        assert_eq!(resolve("8.8.8.8").as_deref(), Some("https://8.8.8.8"));
        assert_eq!(
            resolve("172.32.0.1/x").as_deref(),
            Some("https://172.32.0.1/x")
        );
    }

    #[test]
    fn opens_windows_paths_as_files_and_never_searches_them() {
        assert_eq!(
            resolve(r"C:\Users\ana\nota.html").as_deref(),
            Some("file:///C:/Users/ana/nota.html")
        );
        assert_eq!(
            resolve(r#""D:\Mis documentos\año 2026\a#b.pdf""#).as_deref(),
            Some("file:///D:/Mis%20documentos/a%C3%B1o%202026/a%23b.pdf")
        );
        assert_eq!(
            resolve("c:/datos/x.html").as_deref(),
            Some("file:///c:/datos/x.html")
        );
        assert_eq!(
            resolve(r"\\servidor\compartido\informe.pdf").as_deref(),
            Some("file://servidor/compartido/informe.pdf")
        );
        assert_eq!(
            resolve(r"\\10.0.0.5\compartido\a.pdf").as_deref(),
            Some("file://10.0.0.5/compartido/a.pdf")
        );
        // Lo que no es ruta sigue su camino normal.
        assert_eq!(resolve(r"\\").as_deref(), search("%5C%5C").as_deref());
        assert_eq!(resolve("C:").as_deref(), search("C%3A").as_deref());
    }

    #[test]
    fn never_opens_files_from_internet_hosts() {
        // Windows se conectaría por SMB o WebDAV y entregaría el hash NTLM de la persona.
        for text in [
            r"\\atacante.com\x\a.html",
            r"\\8.8.8.8\x",
            "file://atacante.com/x/a.html",
            "FILE://8.8.8.8/x",
        ] {
            let url = resolve(text).unwrap();
            assert!(url.starts_with(SEARCH_URL), "{text} dio {url}");
        }
        assert_eq!(
            resolve("file:///C:/datos/a.html").as_deref(),
            Some("file:///C:/datos/a.html")
        );
        assert_eq!(
            resolve("file://servidor/a.html").as_deref(),
            Some("file://servidor/a.html")
        );
    }

    #[test]
    fn phrases_and_device_names_are_not_paths() {
        for text in [
            r"C:\ es la unidad",
            r"\\n en regex",
            r"\\.\pipe\x",
            r"\\?\C:\a.txt",
        ] {
            let url = resolve(text).unwrap();
            assert!(url.starts_with(SEARCH_URL), "{text} dio {url}");
        }
    }

    #[test]
    fn leading_zeros_are_not_ipv4() {
        // El motor leería `010` como 8 (octal): no puede pasar por privada.
        assert!(!is_ipv4("010.8.8.8"));
        assert!(!is_private_ipv4("172.016.0.1"));
        assert!(resolve("010.8.8.8").unwrap().starts_with(SEARCH_URL));
        assert!(is_ipv4("10.0.0.0"));
    }

    #[test]
    fn searches_plain_text() {
        assert_eq!(
            resolve("clima barranquilla"),
            search("clima%20barranquilla")
        );
        assert_eq!(resolve("rust"), search("rust"));
        assert_eq!(resolve("3.14"), search("3.14"));
        assert_eq!(
            resolve("¿qué es DRM?"),
            search("%C2%BFqu%C3%A9%20es%20DRM%3F")
        );
        assert_eq!(resolve("a+b&c=d"), search("a%2Bb%26c%3Dd"));
    }

    #[test]
    fn searches_instead_of_running_other_schemes() {
        assert_eq!(
            resolve("javascript:alert(1)"),
            search("javascript%3Aalert%281%29")
        );
        assert_eq!(
            resolve("data:text/html,<b>x</b>"),
            search("data%3Atext%2Fhtml%2C%3Cb%3Ex%3C%2Fb%3E")
        );
        assert_eq!(resolve("https://"), search("https%3A%2F%2F"));
        assert_eq!(
            resolve("https://a.example con espacio"),
            search("https%3A%2F%2Fa.example%20con%20espacio")
        );
    }

    #[test]
    fn rejects_odd_ports_as_sites() {
        assert_eq!(resolve("ejemplo.com:abc"), search("ejemplo.com%3Aabc"));
        assert_eq!(resolve("hora:12"), search("hora%3A12"));
    }

    #[test]
    fn extracts_the_site_host() {
        let host = |url| site_host(url);
        assert_eq!(
            host("https://Malo.Example/a?b#c").as_deref(),
            Some("malo.example")
        );
        assert_eq!(
            host("http://malo.example:8080").as_deref(),
            Some("malo.example")
        );
        assert_eq!(
            host("https://bueno.example@malo.example/").as_deref(),
            Some("malo.example")
        );
        assert_eq!(host("https://[::1]:8443/").as_deref(), Some("[::1]"));
        assert_eq!(host("file:///C:/a.html"), None);
        assert_eq!(host("https://"), None);
        assert_eq!(host("about:blank"), None);
    }

    #[test]
    fn host_is_matches_site_host_without_case() {
        let urls = [
            "https://Interno.TecnoNav.Example/a?b#c",
            "HTTP://interno.tecnonav.example:8080",
            "https://bueno.example@interno.tecnonav.example/",
            "https://interno.tecnonav.example.malo.example/",
            "https://malo.example/?interno.tecnonav.example",
            "https://interno.tecnonav.example@malo.example/",
            "https://[::1]:8443/",
            "https://é.example/",
            "é://x",
            "https://",
            "http",
            "file:///C:/a.html",
            "about:blank",
            "",
        ];
        for url in urls {
            for host in ["interno.tecnonav.example", "malo.example", "[::1]", "x"] {
                assert_eq!(
                    host_is(url, host),
                    site_host(url).as_deref() == Some(host),
                    "{url} {host}"
                );
            }
        }
        assert!(host_is(
            "HTTPS://INTERNO.tecnonav.example/x",
            "interno.tecnonav.example"
        ));
        assert!(!host_is(
            "https://interno.tecnonav.example.malo.example/",
            "interno.tecnonav.example"
        ));
    }

    #[test]
    fn internal_pages_have_a_name_of_their_own() {
        for url in [
            tn_pages::SETTINGS_URL,
            tn_pages::PASSWORDS_URL,
            tn_pages::HISTORY_URL,
            tn_pages::BOOKMARKS_URL,
            tn_pages::IMPORT_URL,
        ] {
            let name = shown(url);
            assert!(name.starts_with("tecnonav://"), "{name}");
            assert_eq!(resolve(&name).as_deref(), Some(url));
            // La dirección de antes (sesiones guardadas) sigue abriendo lo mismo.
            assert_eq!(resolve(url).as_deref(), Some(url));
        }
        assert_eq!(shown("https://example.com/"), "https://example.com/");
        // Un aviso no se abre escribiéndolo.
        assert_eq!(
            resolve("tecnonav://aviso").as_deref(),
            Some(tn_pages::NEW_TAB_URL)
        );
    }

    #[test]
    fn hides_the_blank_page_address() {
        assert_eq!(display("about:blank"), "");
        assert_eq!(display("https://example.com/"), "https://example.com/");
    }
}

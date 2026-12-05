//! Inicio de sesión con un proveedor (OAuth), como en Proton y 1Password (Etapa G12).
//!
//! Lógica pura: reconoce la dirección de autorización de los proveedores conocidos y saca de
//! `redirect_uri` el sitio que pidió el acceso. No guarda tokens ni cookies: solo permite recordar
//! «en ejemplo.com usted entra con Google». Nada de lo que llega de la red se registra.

use crate::credencial::origen_normalizado;

/// Proveedor de identidad que la bóveda sabe recordar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proveedor {
    Google,
    Microsoft,
    Apple,
    Facebook,
    GitHub,
}

impl Proveedor {
    /// Todos los proveedores, en orden estable.
    pub const TODOS: [Proveedor; 5] = [
        Proveedor::Google,
        Proveedor::Microsoft,
        Proveedor::Apple,
        Proveedor::Facebook,
        Proveedor::GitHub,
    ];

    /// Nombre para mostrar: «Google», «Microsoft», «Apple», «Facebook», «GitHub».
    pub fn nombre(self) -> &'static str {
        match self {
            Proveedor::Google => "Google",
            Proveedor::Microsoft => "Microsoft",
            Proveedor::Apple => "Apple",
            Proveedor::Facebook => "Facebook",
            Proveedor::GitHub => "GitHub",
        }
    }

    /// Código estable de texto (formato binario y páginas internas): no cambia nunca.
    pub fn codigo(self) -> &'static str {
        match self {
            Proveedor::Google => "google",
            Proveedor::Microsoft => "microsoft",
            Proveedor::Apple => "apple",
            Proveedor::Facebook => "facebook",
            Proveedor::GitHub => "github",
        }
    }

    /// Inversa de [`Proveedor::codigo`]. Distingue mayúsculas: lo que no sea exacto es `None`.
    pub fn desde_codigo(codigo: &str) -> Option<Proveedor> {
        Self::TODOS.into_iter().find(|p| p.codigo() == codigo)
    }

    /// Dominios del propio proveedor: un sitio cliente dentro de ellos no cuenta.
    fn dominios_propios(self) -> &'static [&'static str] {
        match self {
            Proveedor::Google => &["google.com"],
            Proveedor::Microsoft => &["microsoftonline.com", "live.com", "microsoft.com"],
            Proveedor::Apple => &["apple.com"],
            Proveedor::Facebook => &["facebook.com"],
            Proveedor::GitHub => &["github.com"],
        }
    }
}

/// Un acceso con proveedor reconocido en una dirección de autorización.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InicioConProveedor {
    pub proveedor: Proveedor,
    /// Origen normalizado (`https://host[:puerto]`) del sitio que pidió el acceso.
    pub origen_cliente: String,
}

/// Tope del largo de la dirección que se analiza (las de OAuth son largas, pero no infinitas).
const TOPE_URL: usize = 8192;
/// Tope del valor de `redirect_uri` ya decodificado (igual que el origen de una credencial).
const TOPE_REDIRECT: usize = 2048;

/// Reconoce una dirección de autorización de un proveedor y devuelve el sitio cliente.
///
/// Solo `https` (puerto 443 o sin puerto), sin usuario en la dirección. Devuelve `None` si la
/// dirección no es de autorización, si falta un `redirect_uri` válido (`https`) o si el cliente es
/// del propio proveedor.
pub fn detectar_autorizacion(url: &str) -> Option<InicioConProveedor> {
    let (host, ruta, consulta) = partes(url)?;
    let proveedor = proveedor_en(&host, ruta)?;
    let redirect = valor_de(consulta, "redirect_uri")?;
    let origen = origen_normalizado(&redirect)?;
    if es_sitio_del_proveedor(proveedor, &origen) {
        return None;
    }
    Some(InicioConProveedor {
        proveedor,
        origen_cliente: origen,
    })
}

/// Proveedor cuya página de autorización es `url`, sin mirar `redirect_uri` (un sitio que delega
/// en otro servicio, o la ventana emergente de Google, no traen uno propio). `None` si no es una
/// página de autorización conocida.
pub fn proveedor_de_autorizacion(url: &str) -> Option<Proveedor> {
    let (host, ruta, _) = partes(url)?;
    proveedor_en(&host, ruta)
}

fn proveedor_en(host: &str, ruta: &str) -> Option<Proveedor> {
    match host {
        "accounts.google.com"
            if ruta.starts_with("/o/oauth2/")
                || ruta.starts_with("/signin/oauth")
                || ruta == "/gsi/select" =>
        {
            Some(Proveedor::Google)
        }
        "login.microsoftonline.com" if ruta_microsoft(ruta) => Some(Proveedor::Microsoft),
        "login.live.com" if ruta == "/oauth20_authorize.srf" => Some(Proveedor::Microsoft),
        "appleid.apple.com" if ruta == "/auth/authorize" => Some(Proveedor::Apple),
        "www.facebook.com" if ruta_facebook(ruta) => Some(Proveedor::Facebook),
        "github.com" if ruta == "/login/oauth/authorize" => Some(Proveedor::GitHub),
        _ => None,
    }
}

/// Separa host (minúsculas), ruta y consulta. Exige `https`, sin usuario, puerto 443 o ninguno.
fn partes(url: &str) -> Option<(String, &str, &str)> {
    if url.len() > TOPE_URL
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    if !url.get(..8)?.eq_ignore_ascii_case("https://") {
        return None;
    }
    let resto = &url[8..];
    let sin_ancla = resto.split('#').next().unwrap_or(resto);
    let fin = sin_ancla.find(['/', '?']).unwrap_or(sin_ancla.len());
    let autoridad = &sin_ancla[..fin];
    if autoridad.contains('@') {
        return None;
    }
    let host = match autoridad.split_once(':') {
        Some((h, "443")) => h,
        Some(_) => return None,
        None => autoridad,
    };
    let tras = &sin_ancla[fin..];
    let (ruta, consulta) = tras.split_once('?').unwrap_or((tras, ""));
    Some((host.to_ascii_lowercase(), ruta, consulta))
}

fn ruta_microsoft(ruta: &str) -> bool {
    let segmentos: Vec<&str> = ruta.trim_start_matches('/').split('/').collect();
    match segmentos.as_slice() {
        [inquilino, "oauth2", "authorize"] | [inquilino, "oauth2", "v2.0", "authorize"] => {
            !inquilino.is_empty()
        }
        _ => false,
    }
}

fn ruta_facebook(ruta: &str) -> bool {
    let ruta = ruta.strip_suffix('/').unwrap_or(ruta);
    if ruta == "/dialog/oauth" {
        return true;
    }
    // `/v18.0/dialog/oauth`: «v» y un número de versión con dígitos y puntos.
    ruta.strip_suffix("/dialog/oauth")
        .and_then(|v| v.strip_prefix("/v"))
        .is_some_and(|n| {
            n.as_bytes().first().is_some_and(u8::is_ascii_digit)
                && n.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        })
}

/// Valor decodificado del primer parámetro `nombre` de la consulta (clave exacta).
fn valor_de(consulta: &str, nombre: &str) -> Option<String> {
    let crudo = consulta.split('&').find_map(|par| {
        let (k, v) = par.split_once('=')?;
        (k == nombre).then_some(v)
    })?;
    if crudo.len() > TOPE_REDIRECT * 3 {
        return None;
    }
    let decodificado = decodificar_porcentaje(crudo)?;
    (decodificado.len() <= TOPE_REDIRECT).then_some(decodificado)
}

fn decodificar_porcentaje(texto: &str) -> Option<String> {
    let b = texto.as_bytes();
    let mut salida = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let alto = hex(*b.get(i + 1)?)?;
            let bajo = hex(*b.get(i + 2)?)?;
            salida.push(alto * 16 + bajo);
            i += 3;
        } else {
            salida.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(salida).ok()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// `true` si el origen (`https://host[:puerto]`) es un dominio del propio proveedor.
pub fn es_sitio_del_proveedor(proveedor: Proveedor, origen: &str) -> bool {
    let host = origen.strip_prefix("https://").unwrap_or(origen);
    let host = host.split(':').next().unwrap_or(host);
    proveedor
        .dominios_propios()
        .iter()
        .any(|d| host == *d || host.strip_suffix(d).is_some_and(|p| p.ends_with('.')))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn cliente(url: &str) -> Option<(Proveedor, String)> {
        detectar_autorizacion(url).map(|i| (i.proveedor, i.origen_cliente))
    }

    #[test]
    fn codigos_y_nombres() {
        for p in Proveedor::TODOS {
            assert_eq!(Proveedor::desde_codigo(p.codigo()), Some(p));
        }
        assert_eq!(Proveedor::Google.nombre(), "Google");
        assert_eq!(Proveedor::GitHub.nombre(), "GitHub");
        assert_eq!(Proveedor::GitHub.codigo(), "github");
        assert_eq!(Proveedor::desde_codigo("Google"), None);
        assert_eq!(Proveedor::desde_codigo(""), None);
        assert_eq!(Proveedor::desde_codigo("twitter"), None);
    }

    #[test]
    fn google() {
        let u = "https://accounts.google.com/o/oauth2/v2/auth?client_id=123.apps.googleusercontent.com&redirect_uri=https%3A%2F%2Fapp.ejemplo.com%2Fauth%2Fcallback&response_type=code&scope=openid%20email";
        assert_eq!(
            cliente(u),
            Some((Proveedor::Google, "https://app.ejemplo.com".into()))
        );
        let u = "https://accounts.google.com/signin/oauth/id?authuser=0&redirect_uri=https%3A%2F%2Fapp.ejemplo.com%3A8443%2Fcb";
        assert_eq!(
            cliente(u),
            Some((Proveedor::Google, "https://app.ejemplo.com:8443".into()))
        );
        let u =
            "https://ACCOUNTS.google.com:443/o/oauth2/auth?redirect_uri=https://app.ejemplo.com/x";
        assert!(cliente(u).is_some());
    }

    #[test]
    fn reconoce_al_proveedor_sin_mirar_el_destino() {
        for (url, esperado) in [
            (
                "https://accounts.google.com/gsi/select?client_id=1&ux_mode=popup",
                Some(Proveedor::Google),
            ),
            (
                "https://accounts.google.com/o/oauth2/v2/auth?redirect_uri=storagerelay%3A%2F%2Fhttps%2Fapp.ejemplo.com",
                Some(Proveedor::Google),
            ),
            (
                "https://github.com/login/oauth/authorize?client_id=1",
                Some(Proveedor::GitHub),
            ),
            ("https://github.com/login", None),
            ("https://accounts.google.com/v3/signin/identifier", None),
            ("https://accounts.google.com.malo.test/o/oauth2/auth", None),
            ("http://accounts.google.com/o/oauth2/auth", None),
            ("https://usuario@github.com/login/oauth/authorize", None),
        ] {
            assert_eq!(proveedor_de_autorizacion(url), esperado, "{url}");
        }
        assert!(es_sitio_del_proveedor(
            Proveedor::Google,
            "https://mail.google.com"
        ));
        assert!(!es_sitio_del_proveedor(
            Proveedor::Google,
            "https://migoogle.com"
        ));
    }

    #[test]
    fn microsoft() {
        let u = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id=abc&redirect_uri=https%3A%2F%2Fportal.ejemplo.com%2Fsignin-oidc";
        assert_eq!(
            cliente(u),
            Some((Proveedor::Microsoft, "https://portal.ejemplo.com".into()))
        );
        let u = "https://login.microsoftonline.com/11111111-2222-3333-4444-555555555555/oauth2/authorize?redirect_uri=https%3A%2F%2Fportal.ejemplo.com%2F";
        assert!(cliente(u).is_some());
        let u = "https://login.live.com/oauth20_authorize.srf?redirect_uri=https%3A%2F%2Ftienda.ejemplo.com%2Fms";
        assert_eq!(
            cliente(u),
            Some((Proveedor::Microsoft, "https://tienda.ejemplo.com".into()))
        );
        // Sin inquilino o con ruta distinta.
        let sin_inquilino =
            "https://login.microsoftonline.com//oauth2/authorize?redirect_uri=https%3A%2F%2Fa.com";
        assert!(cliente(sin_inquilino).is_none());
        let otra = "https://login.microsoftonline.com/common/oauth2/token?redirect_uri=https%3A%2F%2Fa.com";
        assert!(cliente(otra).is_none());
    }

    #[test]
    fn apple_facebook_github() {
        let u = "https://appleid.apple.com/auth/authorize?client_id=com.ejemplo&redirect_uri=https%3A%2F%2Fapp.ejemplo.com%2Fapple";
        assert_eq!(
            cliente(u),
            Some((Proveedor::Apple, "https://app.ejemplo.com".into()))
        );
        for ruta in ["/dialog/oauth", "/v18.0/dialog/oauth", "/v2/dialog/oauth/"] {
            let u = format!(
                "https://www.facebook.com{ruta}?client_id=1&redirect_uri=https%3A%2F%2Ftienda.ejemplo.com%2Ffb"
            );
            assert_eq!(
                cliente(&u),
                Some((Proveedor::Facebook, "https://tienda.ejemplo.com".into())),
                "{ruta}"
            );
        }
        for ruta in ["/vx/dialog/oauth", "/v/dialog/oauth", "/dialog/share"] {
            let u = format!("https://www.facebook.com{ruta}?redirect_uri=https%3A%2F%2Fa.com");
            assert!(cliente(&u).is_none(), "{ruta}");
        }
        let u = "https://github.com/login/oauth/authorize?client_id=x&redirect_uri=https%3A%2F%2Fci.ejemplo.com%2Fcallback&state=1";
        assert_eq!(
            cliente(u),
            Some((Proveedor::GitHub, "https://ci.ejemplo.com".into()))
        );
    }

    #[test]
    fn rechazos_de_esquema_y_host() {
        let q = "?redirect_uri=https%3A%2F%2Fapp.ejemplo.com%2Fcb";
        for malo in [
            format!("http://accounts.google.com/o/oauth2/v2/auth{q}"),
            format!("https://accounts.google.com.malo.com/o/oauth2/v2/auth{q}"),
            format!("https://malo.com/accounts.google.com/o/oauth2/v2/auth{q}"),
            format!("https://accounts.google.com@malo.com/o/oauth2/v2/auth{q}"),
            format!("https://accounts.google.com:8443/o/oauth2/v2/auth{q}"),
            format!("https://accounts.google.com\\@malo.com/o/oauth2/v2/auth{q}"),
            format!("https://accounts.google.com/o/oauth2x/v2/auth{q}"),
            format!("https://accounts.google.com/ServiceLogin{q}"),
            format!("https://github.com/login/oauth/authorize/extra{q}"),
            format!("https://gist.github.com/login/oauth/authorize{q}"),
            String::new(),
            "no es una url".into(),
        ] {
            assert_eq!(detectar_autorizacion(&malo), None, "{malo}");
        }
    }

    #[test]
    fn redirect_uri_invalido_o_ausente() {
        let base = "https://accounts.google.com/o/oauth2/v2/auth";
        for malo in [
            base.to_owned(),
            format!("{base}?client_id=1"),
            format!("{base}?redirect_uri="),
            // Solo https: ni http, ni esquemas propios de aplicación.
            format!("{base}?redirect_uri=http%3A%2F%2Fapp.ejemplo.com%2Fcb"),
            format!("{base}?redirect_uri=http%3A%2F%2Flocalhost%3A3000%2Fcb"),
            format!("{base}?redirect_uri=com.ejemplo.app%3A%2Foauth"),
            format!("{base}?redirect_uri=urn%3Aietf%3Awg%3Aoauth%3A2.0%3Aoob"),
            // Porcentaje roto, UTF-8 inválido, control codificado.
            format!("{base}?redirect_uri=https%3A%2F%2Fa.com%2"),
            format!("{base}?redirect_uri=https%3A%2F%2Fa.com%FF"),
            format!("{base}?redirect_uri=https%3A%2F%2Fa.com%0A.malo.com"),
            // Clave que solo se parece.
            format!("{base}?xredirect_uri=https%3A%2F%2Fa.com"),
            format!("{base}?Redirect_Uri=https%3A%2F%2Fa.com"),
        ] {
            assert_eq!(detectar_autorizacion(&malo), None, "{malo}");
        }
        // Se usa el primero cuando se repite.
        let u = format!(
            "{base}?redirect_uri=https%3A%2F%2Funo.ejemplo.com&redirect_uri=https%3A%2F%2Fdos.ejemplo.com"
        );
        assert_eq!(cliente(&u).unwrap().1, "https://uno.ejemplo.com");
        // Valor demasiado largo.
        let largo = format!("{base}?redirect_uri=https%3A%2F%2F{}.com", "a".repeat(2100));
        assert_eq!(detectar_autorizacion(&largo), None);
    }

    #[test]
    fn cliente_del_mismo_proveedor_no_cuenta() {
        let base = "https://accounts.google.com/o/oauth2/v2/auth";
        for propio in [
            "https%3A%2F%2Faccounts.google.com%2Fcb",
            "https%3A%2F%2Fmail.google.com%2Fcb",
            "https%3A%2F%2Fgoogle.com%2Fcb",
        ] {
            assert_eq!(
                detectar_autorizacion(&format!("{base}?redirect_uri={propio}")),
                None
            );
        }
        // Un dominio que solo termina parecido sí es un sitio distinto.
        let u = format!("{base}?redirect_uri=https%3A%2F%2Fnotgoogle.com%2Fcb");
        assert!(detectar_autorizacion(&u).is_some());
        // Otro proveedor como cliente de este sí cuenta (un sitio de github.com entra con Google).
        let u = format!("{base}?redirect_uri=https%3A%2F%2Fgithub.com%2Fcb");
        assert!(detectar_autorizacion(&u).is_some());
        let u = "https://github.com/login/oauth/authorize?redirect_uri=https%3A%2F%2Fgist.github.com%2F";
        assert!(detectar_autorizacion(u).is_none());
    }

    #[test]
    fn el_ancla_no_se_toma_como_consulta() {
        let u = "https://accounts.google.com/o/oauth2/v2/auth#?redirect_uri=https%3A%2F%2Fa.com";
        assert_eq!(detectar_autorizacion(u), None);
    }
}

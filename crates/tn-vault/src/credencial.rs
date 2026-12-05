//! Contenido en claro de un elemento de la bóveda (el que `Boveda::cifrar_elemento` cifra).
//!
//! Formato binario propio y versionado, sin `serde`: un byte de versión (1) y luego campos, cada
//! uno con etiqueta de 1 byte y largo `u32` little-endian. Etiquetas desconocidas o repetidas,
//! largos que no cuadran, UTF-8 inválido y bytes sobrantes se rechazan. Los campos faltantes se
//! leen como vacíos; al escribir se omiten los vacíos. Las etiquetas 7 (proveedor) y 8 (passkey) son
//! posteriores: el contenido anterior, que no las trae, se lee sin ellas. La 8 es binaria, no texto.
//!
//! También normaliza el origen (`https://host[:puerto]`) con el que se empareja la credencial con
//! la página: sin ruta, sin usuario, host en minúsculas y solo ASCII.

use std::fmt;

use zeroize::Zeroizing;

use crate::error::{ErrorBoveda, Resultado};
use crate::passkey::{Passkey, TOPE_PASSKEY};
use crate::proveedor::Proveedor;
use crate::secret::SecretoBytes;

/// Versión del formato del contenido.
pub const VERSION_CONTENIDO: u8 = 1;
/// Tamaño total máximo del contenido serializado.
pub const TOTAL_MAXIMO: usize = 64 * 1024;

const T_ORIGEN: u8 = 1;
const T_USUARIO: u8 = 2;
const T_CONTRASENA: u8 = 3;
const T_TITULO: u8 = 4;
const T_NOTAS: u8 = 5;
const T_TOTP: u8 = 6;
const T_PROVEEDOR: u8 = 7;
const T_PASSKEY: u8 = 8;

const TOPE_ORIGEN: usize = 2048;
const TOPE_USUARIO: usize = 1024;
const TOPE_CONTRASENA: usize = 1024;
const TOPE_TITULO: usize = 512;
const TOPE_NOTAS: usize = 16384;
const TOPE_TOTP: usize = 2048;
const TOPE_PROVEEDOR: usize = 16;

fn tope(etiqueta: u8) -> Option<usize> {
    Some(match etiqueta {
        T_ORIGEN => TOPE_ORIGEN,
        T_USUARIO => TOPE_USUARIO,
        T_CONTRASENA => TOPE_CONTRASENA,
        T_TITULO => TOPE_TITULO,
        T_NOTAS => TOPE_NOTAS,
        T_TOTP => TOPE_TOTP,
        T_PROVEEDOR => TOPE_PROVEEDOR,
        T_PASSKEY => TOPE_PASSKEY,
        _ => return None,
    })
}

fn corrupta() -> ErrorBoveda {
    ErrorBoveda::CredencialInvalida
}

/// Una credencial guardada. Todos los campos se borran de la memoria al soltarse y `Debug` no
/// muestra nada de su contenido.
#[derive(Default)]
pub struct Credencial {
    /// Origen exacto (`https://host[:puerto]`), ver [`origen_normalizado`].
    pub origen: Zeroizing<String>,
    pub usuario: Zeroizing<String>,
    pub contrasena: Zeroizing<String>,
    pub titulo: Zeroizing<String>,
    pub notas: Zeroizing<String>,
    /// Dirección `otpauth://` o secreto base32 del segundo factor.
    pub totp: Option<Zeroizing<String>>,
    /// «Entra con» un proveedor (Google, Microsoft...): el elemento puede no tener contraseña.
    /// Solo recuerda la forma de entrar; no guarda tokens ni cookies.
    pub proveedor: Option<Proveedor>,
    /// Passkey del sitio. El elemento que la lleva no tiene contraseña.
    pub passkey: Option<Passkey>,
}

impl fmt::Debug for Credencial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credencial(***)")
    }
}

impl Credencial {
    fn campos<'a>(&'a self, passkey: &'a [u8]) -> [(u8, &'a [u8]); 8] {
        let totp = self.totp.as_ref().map_or("", |t| t.as_str());
        [
            (T_ORIGEN, self.origen.as_bytes()),
            (T_USUARIO, self.usuario.as_bytes()),
            (T_CONTRASENA, self.contrasena.as_bytes()),
            (T_TITULO, self.titulo.as_bytes()),
            (T_NOTAS, self.notas.as_bytes()),
            (T_TOTP, totp.as_bytes()),
            (
                T_PROVEEDOR,
                self.proveedor.map_or("", Proveedor::codigo).as_bytes(),
            ),
            (T_PASSKEY, passkey),
        ]
    }

    /// Serializa. Falla si algún campo pasa su tope o el total pasa de 64 KiB.
    pub fn a_bytes(&self) -> Resultado<SecretoBytes> {
        let passkey = self.passkey.as_ref().map(Passkey::a_bytes);
        let campos = self.campos(passkey.as_ref().map_or(&[], SecretoBytes::como_bytes));
        let mut total = 1usize;
        for (etiqueta, valor) in campos {
            let maximo = tope(etiqueta).ok_or_else(corrupta)?;
            if valor.len() > maximo {
                return Err(corrupta());
            }
            if !valor.is_empty() {
                total += 5 + valor.len();
            }
        }
        if total > TOTAL_MAXIMO {
            return Err(corrupta());
        }
        // Capacidad exacta: sin reasignaciones que dejen copias sueltas en memoria.
        let mut v = Vec::with_capacity(total);
        v.push(VERSION_CONTENIDO);
        for (etiqueta, valor) in campos {
            if valor.is_empty() {
                continue;
            }
            v.push(etiqueta);
            v.extend_from_slice(&(valor.len() as u32).to_le_bytes());
            v.extend_from_slice(valor);
        }
        Ok(SecretoBytes::nuevo(v))
    }

    /// Lee el contenido descifrado. Cualquier irregularidad devuelve error sin detalle.
    pub fn desde_bytes(bytes: &[u8]) -> Resultado<Self> {
        if bytes.len() > TOTAL_MAXIMO {
            return Err(corrupta());
        }
        let (&version, mut resto) = bytes.split_first().ok_or_else(corrupta)?;
        if version != VERSION_CONTENIDO {
            return Err(ErrorBoveda::FormatoNoSoportado(version));
        }
        let mut c = Self::default();
        let mut vistos = [false; 9];
        while !resto.is_empty() {
            if resto.len() < 5 {
                return Err(corrupta());
            }
            let etiqueta = resto[0];
            let largo = u32::from_le_bytes([resto[1], resto[2], resto[3], resto[4]]) as usize;
            let maximo = tope(etiqueta).ok_or_else(corrupta)?;
            if vistos[usize::from(etiqueta)] || largo > maximo || largo > resto.len() - 5 {
                return Err(corrupta());
            }
            vistos[usize::from(etiqueta)] = true;
            let bytes = &resto[5..5 + largo];
            resto = &resto[5 + largo..];
            if etiqueta == T_PASSKEY {
                c.passkey = Some(Passkey::desde_bytes(bytes)?);
                continue;
            }
            let texto = std::str::from_utf8(bytes).map_err(|_| corrupta())?;
            let valor = Zeroizing::new(texto.to_owned());
            match etiqueta {
                T_ORIGEN => c.origen = valor,
                T_USUARIO => c.usuario = valor,
                T_CONTRASENA => c.contrasena = valor,
                T_TITULO => c.titulo = valor,
                T_NOTAS => c.notas = valor,
                T_TOTP => c.totp = Some(valor),
                T_PROVEEDOR => {
                    c.proveedor = Some(Proveedor::desde_codigo(&valor).ok_or_else(corrupta)?);
                }
                _ => return Err(corrupta()),
            }
        }
        Ok(c)
    }
}

/// Origen exacto para emparejar una credencial con una página.
///
/// Acepta `https` y, por decisión del dueño (2026-12-01), `http` solo en equipos de la red local
/// ([`es_red_local`]); quien lo muestre debe decir que va sin cifrar. `http` se sigue rechazando en
/// internet y en `localhost` y `127.0.0.1` (G11-16): cualquier programa local que escuche en ese
/// puerto recibiría lo que se rellene. Devuelve `esquema://host` con el host en minúsculas, sin
/// usuario ni clave, sin ruta ni consulta y con el puerto solo si no es el de omisión. Rechaza
/// (`None`) otros esquemas, hosts vacíos, con caracteres no válidos o no ASCII (el navegador ya
/// entrega el punycode) y las direcciones IPv6.
pub fn origen_normalizado(url: &str) -> Option<String> {
    if url.len() > TOPE_ORIGEN
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let (https, resto) = if let Some(r) = quitar_prefijo_ci(url, "https://") {
        (true, r)
    } else {
        (false, quitar_prefijo_ci(url, "http://")?)
    };
    let fin = resto.find(['/', '?', '#']).unwrap_or(resto.len());
    let autoridad = &resto[..fin];
    let host_puerto = match autoridad.rfind('@') {
        Some(i) => &autoridad[i + 1..],
        None => autoridad,
    };
    let (host, puerto) = match host_puerto.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (host_puerto, None),
    };
    let host = host.to_ascii_lowercase();
    if !host_valido(&host) {
        return None;
    }
    let puerto: Option<u16> = match puerto {
        None => None,
        Some(p) => {
            if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            match p.parse::<u16>() {
                Ok(0) | Err(_) => return None,
                Ok(n) => Some(n),
            }
        }
    };
    let (esquema, omision) = if https {
        ("https", 443)
    } else if es_red_local(&host) {
        ("http", 80)
    } else {
        return None;
    };
    Some(match puerto {
        Some(p) if p != omision => format!("{esquema}://{host}:{p}"),
        _ => format!("{esquema}://{host}"),
    })
}

/// Origen para un sitio escrito a mano en la bóveda. Sin esquema (`ejemplo.com`,
/// `192.168.0.6:8092`) se toma `https`, y `http` en la red local, que es como suelen servir esos
/// equipos. Sin esquema se exige un punto: una palabra suelta o un correo no son un sitio. Con
/// esquema, como [`origen_normalizado`].
pub fn origen_escrito(texto: &str) -> Option<String> {
    let texto = texto.trim();
    if texto.contains("://") {
        return origen_normalizado(texto);
    }
    let fin = texto.find(['/', '?', '#']).unwrap_or(texto.len());
    let autoridad = &texto[..fin];
    let host = autoridad.split(':').next().unwrap_or(autoridad);
    if autoridad.contains('@') || !host.contains('.') {
        return None;
    }
    let esquema = if es_red_local(&host.to_ascii_lowercase()) {
        "http"
    } else {
        "https"
    };
    origen_normalizado(&format!("{esquema}://{texto}"))
}

/// Origen para una dirección que viene de otro gestor. Un `http` de internet sin puerto propio se
/// guarda como `https` del mismo host, que es adonde llevan hoy esos sitios: la clave nunca se
/// ofrecerá sin cifrar. Lo demás, como [`origen_normalizado`].
pub fn origen_importado(url: &str) -> Option<String> {
    origen_normalizado(url).or_else(|| {
        let resto = quitar_prefijo_ci(url, "http://")?;
        let fin = resto.find(['/', '?', '#']).unwrap_or(resto.len());
        let autoridad = &resto[..fin];
        let autoridad = autoridad.strip_suffix(":80").unwrap_or(autoridad);
        let host = autoridad.rsplit_once('@').map_or(autoridad, |(_, h)| h);
        // Un dominio de internet: con punto y que no sea una dirección numérica.
        let dominio = host.contains('.')
            && !host.contains(':')
            && host
                .rsplit('.')
                .next()
                .is_some_and(|fin| fin.bytes().any(|b| b.is_ascii_alphabetic()))
            && !host.to_ascii_lowercase().ends_with(".localhost");
        dominio
            .then(|| origen_normalizado(&format!("https://{host}")))
            .flatten()
    })
}

/// ¿El origen (ya normalizado) va sin cifrar? Solo los de la red local.
pub fn origen_sin_cifrar(origen: &str) -> bool {
    origen.starts_with("http://")
}

/// ¿`host` (en minúsculas y válido) es un equipo de la red local? Una IPv4 privada (10/8,
/// 172.16/12, 192.168/16) escrita como cuatro decimales, un nombre de una sola etiqueta que
/// empieza por letra (`servidor`, nunca `localhost` ni un número escrito raro como `0x7f…`) o un
/// nombre de los dominios reservados para redes propias.
pub fn es_red_local(host: &str) -> bool {
    if !host_valido(host) {
        return false;
    }
    let partes: Vec<&str> = host.split('.').collect();
    if let [a, b, c, d] = partes.as_slice() {
        let octeto = |t: &str| {
            let corto = t.len() <= 3 && t.bytes().all(|x| x.is_ascii_digit());
            let canonico = t == "0" || !t.starts_with('0');
            (corto && canonico).then(|| t.parse::<u8>().ok()).flatten()
        };
        if let (Some(a), Some(b), Some(_), Some(_)) = (octeto(a), octeto(b), octeto(c), octeto(d)) {
            return matches!((a, b), (10, _) | (172, 16..=31) | (192, 168));
        }
    }
    if let [solo] = partes.as_slice() {
        return *solo != "localhost" && solo.starts_with(|c: char| c.is_ascii_lowercase());
    }
    [".local", ".lan", ".internal", ".home.arpa"]
        .iter()
        .any(|fin| host.ends_with(fin))
}

fn quitar_prefijo_ci<'a>(texto: &'a str, prefijo: &str) -> Option<&'a str> {
    let cabeza = texto.get(..prefijo.len())?;
    cabeza
        .eq_ignore_ascii_case(prefijo)
        .then(|| &texto[prefijo.len()..])
}

pub(crate) fn host_valido(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || !host.is_ascii() {
        return false;
    }
    host.split('.').all(|etiqueta| {
        !etiqueta.is_empty()
            && etiqueta.len() <= 63
            && !etiqueta.starts_with('-')
            && !etiqueta.ends_with('-')
            && etiqueta
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::passkey::pruebas::una;

    fn completa() -> Credencial {
        Credencial {
            origen: Zeroizing::new("https://banco.ejemplo.com".into()),
            usuario: Zeroizing::new("ana@ejemplo.com".into()),
            contrasena: Zeroizing::new("c0ntr@seña-ñ-\u{1F512}".into()),
            titulo: Zeroizing::new("Banco".into()),
            notas: Zeroizing::new("línea 1\nlínea 2".into()),
            totp: Some(Zeroizing::new("GEZDGNBVGY3TQOJQ".into())),
            proveedor: Some(Proveedor::Microsoft),
            passkey: Some(una("banco.ejemplo.com", "ana@ejemplo.com")),
        }
    }

    fn iguales(a: &Credencial, b: &Credencial) -> bool {
        a.origen == b.origen
            && a.usuario == b.usuario
            && a.contrasena == b.contrasena
            && a.titulo == b.titulo
            && a.notas == b.notas
            && a.totp == b.totp
            && a.proveedor == b.proveedor
            && a.passkey.as_ref().map(|p| p.clave().to_vec())
                == b.passkey.as_ref().map(|p| p.clave().to_vec())
    }

    #[test]
    fn un_sitio_escrito_sin_esquema_se_entiende() {
        for (texto, origen) in [
            (" Ejemplo.com ", Some("https://ejemplo.com")),
            ("ejemplo.com/entrar?x=1", Some("https://ejemplo.com")),
            ("ejemplo.com:8443", Some("https://ejemplo.com:8443")),
            ("192.168.0.6:8092", Some("http://192.168.0.6:8092")),
            ("caja.local", Some("http://caja.local")),
            ("https://192.168.0.6", Some("https://192.168.0.6")),
            ("http://servidor", Some("http://servidor")),
            ("http://ejemplo.com", None),
            ("ejemplo", None),
            ("localhost", None),
            ("persona@ejemplo.com", None),
            ("", None),
        ] {
            assert_eq!(origen_escrito(texto).as_deref(), origen, "{texto}");
        }
    }

    #[test]
    fn ida_y_vuelta_completa() {
        let c = completa();
        let b = c.a_bytes().unwrap();
        assert_eq!(b.como_bytes()[0], VERSION_CONTENIDO);
        assert!(iguales(
            &c,
            &Credencial::desde_bytes(b.como_bytes()).unwrap()
        ));
    }

    #[test]
    fn ida_y_vuelta_con_opcionales_vacios() {
        let c = Credencial {
            origen: Zeroizing::new("https://a.com".into()),
            contrasena: Zeroizing::new("x".into()),
            ..Credencial::default()
        };
        let b = c.a_bytes().unwrap();
        let d = Credencial::desde_bytes(b.como_bytes()).unwrap();
        assert!(iguales(&c, &d));
        assert!(
            d.totp.is_none() && d.proveedor.is_none() && d.usuario.is_empty() && d.notas.is_empty()
        );
        // Todo vacío: solo el byte de versión.
        let v = Credencial::default().a_bytes().unwrap();
        assert_eq!(v.como_bytes(), &[1]);
        assert!(Credencial::desde_bytes(&[1]).is_ok());
    }

    #[test]
    fn proveedor_ida_y_vuelta_sin_contrasena() {
        for p in Proveedor::TODOS {
            let c = Credencial {
                origen: Zeroizing::new("https://app.ejemplo.com".into()),
                proveedor: Some(p),
                ..Credencial::default()
            };
            let b = c.a_bytes().unwrap();
            let d = Credencial::desde_bytes(b.como_bytes()).unwrap();
            assert!(iguales(&c, &d));
            assert!(d.contrasena.is_empty());
            assert_eq!(d.proveedor, Some(p));
        }
    }

    #[test]
    fn contenido_anterior_sin_la_etiqueta_se_lee_sin_proveedor() {
        let mut v = vec![1];
        v.extend(campo(T_ORIGEN, b"https://a.com"));
        v.extend(campo(T_CONTRASENA, b"x"));
        v.extend(campo(T_TOTP, b"GEZDGNBVGY3TQOJQ"));
        let c = Credencial::desde_bytes(&v).unwrap();
        assert!(c.proveedor.is_none() && c.totp.is_some());
        // Sin proveedor no se escribe la etiqueta 7: el contenido vuelve idéntico.
        let b = c.a_bytes().unwrap();
        assert_eq!(b.como_bytes(), &v[..]);
    }

    #[test]
    fn proveedor_corrupto_se_rechaza() {
        for valor in [&b""[..], b"twitter", b"Google", b"google ", &[0xFF][..]] {
            let mut v = vec![1];
            v.extend(campo(T_PROVEEDOR, valor));
            assert!(Credencial::desde_bytes(&v).is_err(), "{valor:?}");
        }
        // Repetida.
        let mut v = vec![1];
        v.extend(campo(T_PROVEEDOR, b"google"));
        v.extend(campo(T_PROVEEDOR, b"apple"));
        assert!(Credencial::desde_bytes(&v).is_err());
        // Pasa del tope.
        let mut v = vec![1];
        v.extend(campo(T_PROVEEDOR, &[b'a'; TOPE_PROVEEDOR + 1]));
        assert!(Credencial::desde_bytes(&v).is_err());
    }

    #[test]
    fn debug_no_muestra_nada() {
        let t = format!("{:?} {:#?}", completa(), completa());
        assert!(t.contains("***"));
        assert!(!t.contains("banco") && !t.contains("ana@") && !t.contains("c0ntr"));
    }

    fn campo(etiqueta: u8, valor: &[u8]) -> Vec<u8> {
        let mut v = vec![etiqueta];
        v.extend_from_slice(&(valor.len() as u32).to_le_bytes());
        v.extend_from_slice(valor);
        v
    }

    #[test]
    fn entradas_corruptas() {
        let buena = completa().a_bytes().unwrap().como_bytes().to_vec();
        // Vacío y versión desconocida.
        assert!(Credencial::desde_bytes(&[]).is_err());
        assert_eq!(
            Credencial::desde_bytes(&[2]).unwrap_err(),
            ErrorBoveda::FormatoNoSoportado(2)
        );
        // Truncada en cada punto.
        for n in 1..buena.len() {
            assert!(
                Credencial::desde_bytes(&buena[..n]).is_err()
                    || n == 1
                    || prefijo_en_limite(&buena, n),
                "truncada en {n}"
            );
        }
        // Bytes sobrantes (menos de una cabecera y una cabecera inválida).
        let mut sobra = buena.clone();
        sobra.push(0);
        assert!(Credencial::desde_bytes(&sobra).is_err());
        let mut sobra = buena.clone();
        sobra.extend_from_slice(&[9, 0, 0, 0, 0]);
        assert!(Credencial::desde_bytes(&sobra).is_err());
        // Etiqueta desconocida (0 y 8).
        for t in [0u8, 8, 255] {
            let mut v = vec![1];
            v.extend(campo(t, b"x"));
            assert!(Credencial::desde_bytes(&v).is_err());
        }
        // Etiqueta repetida.
        let mut v = vec![1];
        v.extend(campo(T_USUARIO, b"a"));
        v.extend(campo(T_USUARIO, b"b"));
        assert!(Credencial::desde_bytes(&v).is_err());
        // Largo mayor que lo que queda.
        let mut v = vec![1, T_USUARIO];
        v.extend_from_slice(&10u32.to_le_bytes());
        v.extend_from_slice(b"abc");
        assert!(Credencial::desde_bytes(&v).is_err());
        // Largo enorme (u32::MAX).
        let mut v = vec![1, T_NOTAS];
        v.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(Credencial::desde_bytes(&v).is_err());
        // UTF-8 inválido.
        let mut v = vec![1];
        v.extend(campo(T_CONTRASENA, &[0xFF, 0xFE]));
        assert!(Credencial::desde_bytes(&v).is_err());
        // Total mayor a 64 KiB.
        assert!(Credencial::desde_bytes(&vec![1; TOTAL_MAXIMO + 1]).is_err());
    }

    /// Un prefijo que cae justo entre dos campos completos es una credencial válida más corta.
    fn prefijo_en_limite(buena: &[u8], n: usize) -> bool {
        let mut i = 1;
        while i < buena.len() {
            if i == n {
                return true;
            }
            let largo =
                u32::from_le_bytes([buena[i + 1], buena[i + 2], buena[i + 3], buena[i + 4]]);
            i += 5 + largo as usize;
        }
        false
    }

    #[test]
    fn topes_por_campo() {
        let mut v = vec![1];
        v.extend(campo(T_USUARIO, &vec![b'a'; TOPE_USUARIO]));
        assert!(Credencial::desde_bytes(&v).is_ok());
        let mut v = vec![1];
        v.extend(campo(T_USUARIO, &vec![b'a'; TOPE_USUARIO + 1]));
        assert!(Credencial::desde_bytes(&v).is_err());

        let mut v = vec![1];
        v.extend(campo(T_NOTAS, &vec![b'a'; TOPE_NOTAS]));
        assert!(Credencial::desde_bytes(&v).is_ok());
        let mut v = vec![1];
        v.extend(campo(T_NOTAS, &vec![b'a'; TOPE_NOTAS + 1]));
        assert!(Credencial::desde_bytes(&v).is_err());

        // Al escribir también se respetan.
        let con_titulo = |n: usize| Credencial {
            titulo: Zeroizing::new("t".repeat(n)),
            ..Credencial::default()
        };
        assert!(con_titulo(TOPE_TITULO).a_bytes().is_ok());
        assert!(con_titulo(TOPE_TITULO + 1).a_bytes().is_err());
        let c = Credencial {
            contrasena: Zeroizing::new("p".repeat(TOPE_CONTRASENA + 1)),
            ..Credencial::default()
        };
        assert!(c.a_bytes().is_err());
    }

    #[test]
    fn el_maximo_de_todos_los_campos_cabe_en_el_total() {
        let c = Credencial {
            origen: Zeroizing::new("o".repeat(TOPE_ORIGEN)),
            usuario: Zeroizing::new("u".repeat(TOPE_USUARIO)),
            contrasena: Zeroizing::new("c".repeat(TOPE_CONTRASENA)),
            titulo: Zeroizing::new("t".repeat(TOPE_TITULO)),
            notas: Zeroizing::new("n".repeat(TOPE_NOTAS)),
            totp: Some(Zeroizing::new("x".repeat(TOPE_TOTP))),
            proveedor: Some(Proveedor::GitHub),
            passkey: Some(crate::passkey::pruebas::la_mas_grande()),
        };
        let b = c.a_bytes().unwrap();
        assert!(b.len() <= TOTAL_MAXIMO);
        assert!(iguales(
            &c,
            &Credencial::desde_bytes(b.como_bytes()).unwrap()
        ));
    }

    #[test]
    fn origen_casos_normales() {
        let ok = |u: &str, e: &str| assert_eq!(origen_normalizado(u).as_deref(), Some(e), "{u}");
        ok(
            "https://Banco.Ejemplo.com:443/login",
            "https://banco.ejemplo.com",
        );
        ok(
            "HTTPS://banco.ejemplo.com/a/b?x=1#y",
            "https://banco.ejemplo.com",
        );
        ok(
            "https://usuario@banco.ejemplo.com/",
            "https://banco.ejemplo.com",
        );
        ok(
            "https://usuario:clave@banco.ejemplo.com:8443/x",
            "https://banco.ejemplo.com:8443",
        );
        ok(
            "https://banco.ejemplo.com:8443",
            "https://banco.ejemplo.com:8443",
        );
        ok(
            "https://xn--bcher-kva.example",
            "https://xn--bcher-kva.example",
        );
        ok("https://192.168.0.1:443", "https://192.168.0.1");
        ok("https://localhost:3000/app", "https://localhost:3000");
    }

    #[test]
    fn origen_dominios_parecidos_no_se_confunden() {
        // El '@' engaña a la vista, no al analizador: el host real es el último.
        assert_eq!(
            origen_normalizado("https://banco.ejemplo.com@malo.com/").as_deref(),
            Some("https://malo.com")
        );
        assert_ne!(
            origen_normalizado("https://banco.ejemplo.com.malo.com"),
            origen_normalizado("https://banco.ejemplo.com")
        );
        assert_ne!(
            origen_normalizado("https://banco.ejemplo.com:8443"),
            origen_normalizado("https://banco.ejemplo.com")
        );
    }

    #[test]
    fn origen_rechazos() {
        for malo in [
            "",
            "http://banco.ejemplo.com",
            // G11-16: `http` ni siquiera en el propio equipo.
            "http://localhost",
            "http://localhost:3000/app",
            "http://LOCALHOST/",
            "http://127.0.0.1/",
            "http://127.0.0.1:8080",
            "http://localhost.malo.com",
            // Parecidos a una dirección de la red local, pero de internet.
            "http://192.168.0.6.malo.com",
            "http://192.168.0.6@malo.com/",
            "http://172.32.0.1",
            "http://172.15.0.1",
            "http://11.0.0.1",
            "http://169.254.1.1",
            "http://192.168.0.256",
            "http://192.168.00.6",
            "http://192.168.6",
            "http://3232235526",
            "http://0xc0a80006",
            "http://servidor.local.malo.com",
            "ftp://banco.ejemplo.com",
            "javascript:alert(1)",
            "data:text/html,hola",
            "about:blank",
            "banco.ejemplo.com",
            "//banco.ejemplo.com",
            "https://",
            "https:///ruta",
            "https://@/",
            "https://:443",
            "https://banco.ejemplo.com:",
            "https://banco.ejemplo.com:0",
            "https://banco.ejemplo.com:65536",
            "https://banco.ejemplo.com:44a",
            "https://banco.ejemplo.com.",
            "https://banco..ejemplo.com",
            "https://-banco.com",
            "https://banco_.com",
            "https://ban co.com",
            "https://[::1]/",
            "https://bañco.com",
            "https://банк.рф",
            "https://banco.com\\@malo.com",
            "https://banco.com\n.malo.com",
        ] {
            assert_eq!(origen_normalizado(malo), None, "debió rechazar {malo:?}");
        }
    }

    #[test]
    fn la_red_local_va_por_http_y_lo_dice() {
        for (url, espera) in [
            (
                "http://192.168.0.6:8092/saludsystem.html#/Home",
                "http://192.168.0.6:8092",
            ),
            ("HTTP://10.1.2.3:80/x", "http://10.1.2.3"),
            ("http://172.16.0.1", "http://172.16.0.1"),
            ("http://SERVIDOR/app", "http://servidor"),
            ("http://impresora.local:8080", "http://impresora.local:8080"),
            ("http://nas.lan", "http://nas.lan"),
        ] {
            let o = origen_normalizado(url);
            assert_eq!(o.as_deref(), Some(espera), "{url}");
            assert_eq!(
                origen_normalizado(espera).as_deref(),
                Some(espera),
                "estable"
            );
            assert!(origen_sin_cifrar(espera));
        }
        assert!(!origen_sin_cifrar("https://192.168.0.6"));
        // Cifrado y sin cifrar nunca son el mismo origen.
        assert_ne!(
            origen_normalizado("http://192.168.0.6"),
            origen_normalizado("https://192.168.0.6")
        );
    }

    #[test]
    fn lo_importado_de_internet_sube_a_https() {
        let i = |u: &str| origen_importado(u);
        assert_eq!(
            i("http://www.ejemplo.com/login").as_deref(),
            Some("https://www.ejemplo.com")
        );
        assert_eq!(
            i("http://ejemplo.com:80").as_deref(),
            Some("https://ejemplo.com")
        );
        assert_eq!(
            i("http://ana@ejemplo.com/").as_deref(),
            Some("https://ejemplo.com")
        );
        assert_eq!(
            i("http://192.168.0.6:8092/x").as_deref(),
            Some("http://192.168.0.6:8092")
        );
        assert_eq!(
            i("https://a.com:8443").as_deref(),
            Some("https://a.com:8443")
        );
        for malo in [
            "http://ejemplo.com:8080",
            "http://localhost",
            "http://127.0.0.1",
            "http://app.localhost",
            "http://8.8.8.8",
            "http://127.1",
            "http://[::1]/",
            "ejemplo.com",
            "androidapp://com.ejemplo",
            "",
        ] {
            assert_eq!(i(malo), None, "{malo:?}");
        }
    }

    #[test]
    fn origen_topes() {
        let largo = format!("https://{}.com", "a".repeat(2100));
        assert_eq!(origen_normalizado(&largo), None);
        let label = format!("https://{}.com", "a".repeat(64));
        assert_eq!(origen_normalizado(&label), None);
    }
}

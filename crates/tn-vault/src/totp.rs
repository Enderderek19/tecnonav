//! Códigos de un solo uso por tiempo (TOTP, RFC 6238 sobre HOTP, RFC 4226).
//!
//! Implementación propia sobre `hmac` y los resúmenes de RustCrypto. Incluye el decodificador
//! base32 (RFC 4648) y el analizador de la dirección `otpauth://totp/...` que usan las
//! aplicaciones de autenticación. El secreto vive en memoria que se borra al soltarla y nunca
//! aparece en `Debug`; el emisor y la etiqueta no son secretos, pero tampoco van a registros.

use std::fmt;

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

use crate::error::{ErrorBoveda, Resultado};
use crate::secret::SecretoBytes;

/// Tope de largo de una dirección `otpauth://`.
pub const URI_MAXIMO: usize = 2048;
/// Menor largo aceptado del secreto ya decodificado, en bytes.
pub const SECRETO_MINIMO: usize = 10;
/// Mayor largo aceptado del secreto ya decodificado, en bytes.
pub const SECRETO_MAXIMO: usize = 128;
/// Periodo por omisión, en segundos.
pub const PERIODO_OMISION: u32 = 30;
/// Dígitos por omisión.
pub const DIGITOS_OMISION: u32 = 6;

const PERIODO_MIN: u32 = 15;
const PERIODO_MAX: u32 = 120;

/// Función de resumen del HMAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algoritmo {
    Sha1,
    Sha256,
    Sha512,
}

/// Configuración de un generador TOTP. El secreto se borra al soltarse.
pub struct ConfigTotp {
    secreto: SecretoBytes,
    algoritmo: Algoritmo,
    digitos: u32,
    periodo_s: u32,
}

/// Resultado de analizar una dirección `otpauth://`.
#[derive(Debug)]
pub struct TotpAnalizado {
    pub config: ConfigTotp,
    /// Emisor (parámetro `issuer` o prefijo de la etiqueta). No es secreto, pero no va a registros.
    pub emisor: Option<String>,
    /// Etiqueta de la cuenta, sin el prefijo del emisor. No va a registros.
    pub etiqueta: String,
}

impl fmt::Debug for ConfigTotp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigTotp")
            .field("secreto", &"***")
            .field("algoritmo", &self.algoritmo)
            .field("digitos", &self.digitos)
            .field("periodo_s", &self.periodo_s)
            .finish()
    }
}

fn invalido() -> ErrorBoveda {
    ErrorBoveda::TotpInvalido
}

impl ConfigTotp {
    /// Arma la configuración validando los topes: secreto de 10 a 128 bytes, 6 u 8 dígitos y
    /// periodo de 15 a 120 segundos.
    pub fn nuevo(
        secreto: &[u8],
        algoritmo: Algoritmo,
        digitos: u32,
        periodo_s: u32,
    ) -> Resultado<Self> {
        if !(SECRETO_MINIMO..=SECRETO_MAXIMO).contains(&secreto.len())
            || !(digitos == 6 || digitos == 8)
            || !(PERIODO_MIN..=PERIODO_MAX).contains(&periodo_s)
        {
            return Err(invalido());
        }
        Ok(Self {
            secreto: SecretoBytes::nuevo(secreto.to_vec()),
            algoritmo,
            digitos,
            periodo_s,
        })
    }

    /// Configuración con SHA-1, 6 dígitos y 30 segundos (lo que usa casi todo el mundo).
    pub fn desde_secreto_base32(texto: &str) -> Resultado<Self> {
        let bytes = decodificar_base32(texto)?;
        Self::nuevo(&bytes, Algoritmo::Sha1, DIGITOS_OMISION, PERIODO_OMISION)
    }

    /// Acepta una dirección `otpauth://totp/...` o un secreto base32 suelto.
    pub fn desde_texto(texto: &str) -> Resultado<Self> {
        if texto.trim_start().starts_with("otpauth:") {
            Ok(analizar_otpauth(texto.trim())?.config)
        } else {
            Self::desde_secreto_base32(texto)
        }
    }

    pub fn algoritmo(&self) -> Algoritmo {
        self.algoritmo
    }

    pub fn digitos(&self) -> u32 {
        self.digitos
    }

    pub fn periodo_s(&self) -> u32 {
        self.periodo_s
    }

    /// Código vigente en el instante `unix_s` (segundos desde 1970).
    pub fn codigo(&self, unix_s: u64) -> Zeroizing<String> {
        let contador = unix_s / u64::from(self.periodo_s);
        hotp(
            self.secreto.como_bytes(),
            self.algoritmo,
            contador,
            self.digitos,
        )
    }

    /// Segundos que le quedan al código vigente (entre 1 y el periodo).
    pub fn segundos_restantes(&self, unix_s: u64) -> u64 {
        let p = u64::from(self.periodo_s);
        p - unix_s % p
    }
}

fn hmac_de<M: Mac + KeyInit>(clave: &[u8], mensaje: &[u8]) -> Zeroizing<Vec<u8>> {
    // HMAC acepta claves de cualquier largo: `new_from_slice` no falla.
    let mut mac = <M as KeyInit>::new_from_slice(clave).expect("HMAC acepta cualquier largo");
    mac.update(mensaje);
    Zeroizing::new(mac.finalize().into_bytes().to_vec())
}

/// HOTP (RFC 4226) con truncado dinámico, rellenado con ceros a la izquierda.
pub(crate) fn hotp(
    secreto: &[u8],
    algoritmo: Algoritmo,
    contador: u64,
    digitos: u32,
) -> Zeroizing<String> {
    let msg = contador.to_be_bytes();
    let h = match algoritmo {
        Algoritmo::Sha1 => hmac_de::<Hmac<Sha1>>(secreto, &msg),
        Algoritmo::Sha256 => hmac_de::<Hmac<Sha256>>(secreto, &msg),
        Algoritmo::Sha512 => hmac_de::<Hmac<Sha512>>(secreto, &msg),
    };
    let desp = usize::from(h[h.len() - 1] & 0x0f);
    let bin = u32::from_be_bytes([h[desp] & 0x7f, h[desp + 1], h[desp + 2], h[desp + 3]]);
    let modulo = 10u32.pow(digitos);
    let num = bin % modulo;
    Zeroizing::new(format!("{num:0ancho$}", ancho = digitos as usize))
}

/// Decodifica base32 (RFC 4648). Tolera minúsculas, espacios y el relleno `=` al final; rechaza
/// cualquier otro carácter y los largos imposibles.
pub fn decodificar_base32(texto: &str) -> Resultado<Zeroizing<Vec<u8>>> {
    if texto.len() > URI_MAXIMO {
        return Err(invalido());
    }
    let mut simbolos = Zeroizing::new(Vec::with_capacity(texto.len()));
    let mut relleno = 0usize;
    for c in texto.chars() {
        if c.is_ascii_whitespace() {
            continue;
        }
        if c == '=' {
            relleno += 1;
            continue;
        }
        if relleno > 0 {
            // Un símbolo después del relleno.
            return Err(invalido());
        }
        let v = match c.to_ascii_uppercase() {
            m @ 'A'..='Z' => m as u8 - b'A',
            d @ '2'..='7' => d as u8 - b'2' + 26,
            _ => return Err(invalido()),
        };
        simbolos.push(v);
    }
    if simbolos.is_empty() {
        return Err(invalido());
    }
    // Con relleno, el total debe ser múltiplo de 8; el resto de símbolos solo puede ser 0,2,4,5,7.
    if relleno > 0 && !(simbolos.len() + relleno).is_multiple_of(8) {
        return Err(invalido());
    }
    if !matches!(simbolos.len() % 8, 0 | 2 | 4 | 5 | 7) {
        return Err(invalido());
    }
    let mut salida = Zeroizing::new(Vec::with_capacity(simbolos.len() * 5 / 8 + 1));
    let mut acum: u32 = 0;
    let mut bits = 0u32;
    for &s in simbolos.iter() {
        acum = (acum << 5) | u32::from(s);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            salida.push((acum >> bits) as u8);
            acum &= (1 << bits) - 1;
        }
    }
    Ok(salida)
}

/// Decodificación por ciento (`%XX`) a texto UTF-8. `+` se deja tal cual.
fn decodificar_porciento(texto: &str) -> Resultado<Zeroizing<String>> {
    let b = texto.as_bytes();
    let mut fuera = Zeroizing::new(Vec::with_capacity(b.len()));
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b.get(i + 1..i + 3).ok_or_else(invalido)?;
            let hi = (hex[0] as char).to_digit(16).ok_or_else(invalido)?;
            let lo = (hex[1] as char).to_digit(16).ok_or_else(invalido)?;
            fuera.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            fuera.push(b[i]);
            i += 1;
        }
    }
    let s = std::str::from_utf8(&fuera).map_err(|_| invalido())?;
    Ok(Zeroizing::new(s.to_owned()))
}

/// Analiza `otpauth://totp/Etiqueta?secret=...&issuer=...&algorithm=...&digits=...&period=...`.
///
/// Rechaza otros esquemas y tipos (`hotp`), parámetros repetidos o fuera de rango y todo lo que
/// pase de [`URI_MAXIMO`] bytes. Los parámetros desconocidos se ignoran.
pub fn analizar_otpauth(uri: &str) -> Resultado<TotpAnalizado> {
    if uri.len() > URI_MAXIMO || uri.contains('#') {
        return Err(invalido());
    }
    let resto = uri.strip_prefix("otpauth://").ok_or_else(invalido)?;
    let resto = resto.strip_prefix("totp/").ok_or_else(invalido)?;
    let (etiqueta_cruda, consulta) = resto.split_once('?').ok_or_else(invalido)?;
    let etiqueta_total = decodificar_porciento(etiqueta_cruda)?;

    let mut secreto: Option<Zeroizing<String>> = None;
    let mut emisor_param: Option<String> = None;
    let mut algoritmo: Option<Algoritmo> = None;
    let mut digitos: Option<u32> = None;
    let mut periodo: Option<u32> = None;

    for par in consulta.split('&').filter(|p| !p.is_empty()) {
        let (clave, valor) = par.split_once('=').ok_or_else(invalido)?;
        let valor = decodificar_porciento(valor)?;
        match clave {
            "secret" => {
                if secreto.replace(valor).is_some() {
                    return Err(invalido());
                }
            }
            "issuer" => {
                if emisor_param.replace(valor.to_string()).is_some() {
                    return Err(invalido());
                }
            }
            "algorithm" => {
                let a = match valor.to_ascii_uppercase().as_str() {
                    "SHA1" => Algoritmo::Sha1,
                    "SHA256" => Algoritmo::Sha256,
                    "SHA512" => Algoritmo::Sha512,
                    _ => return Err(invalido()),
                };
                if algoritmo.replace(a).is_some() {
                    return Err(invalido());
                }
            }
            "digits" => {
                let d: u32 = valor.parse().map_err(|_| invalido())?;
                if digitos.replace(d).is_some() {
                    return Err(invalido());
                }
            }
            "period" => {
                let p: u32 = valor.parse().map_err(|_| invalido())?;
                if periodo.replace(p).is_some() {
                    return Err(invalido());
                }
            }
            _ => {}
        }
    }

    let secreto = secreto.ok_or_else(invalido)?;
    let bytes = decodificar_base32(&secreto)?;
    let config = ConfigTotp::nuevo(
        &bytes,
        algoritmo.unwrap_or(Algoritmo::Sha1),
        digitos.unwrap_or(DIGITOS_OMISION),
        periodo.unwrap_or(PERIODO_OMISION),
    )?;

    let (prefijo, etiqueta) = match etiqueta_total.split_once(':') {
        Some((e, c)) => (Some(e.trim().to_owned()), c.trim().to_owned()),
        None => (None, etiqueta_total.trim().to_owned()),
    };
    let emisor = emisor_param
        .or(prefijo)
        .map(|e| e.trim().to_owned())
        .filter(|e| !e.is_empty());
    Ok(TotpAnalizado {
        config,
        emisor,
        etiqueta,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const S1: &[u8] = b"12345678901234567890";
    const S256: &[u8] = b"12345678901234567890123456789012";
    const S512: &[u8] = b"1234567890123456789012345678901234567890123456789012345678901234";

    #[test]
    fn rfc4226_apendice_d() {
        let esperados = [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583",
            "399871", "520489",
        ];
        for (c, e) in esperados.iter().enumerate() {
            assert_eq!(hotp(S1, Algoritmo::Sha1, c as u64, 6).as_str(), *e);
        }
    }

    #[test]
    fn rfc6238_apendice_b() {
        // (tiempo, SHA-1, SHA-256, SHA-512), 8 dígitos, periodo 30.
        let filas: [(u64, &str, &str, &str); 6] = [
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ];
        let c1 = ConfigTotp::nuevo(S1, Algoritmo::Sha1, 8, 30).unwrap();
        let c256 = ConfigTotp::nuevo(S256, Algoritmo::Sha256, 8, 30).unwrap();
        let c512 = ConfigTotp::nuevo(S512, Algoritmo::Sha512, 8, 30).unwrap();
        for (t, a, b, c) in filas {
            assert_eq!(c1.codigo(t).as_str(), a, "sha1 t={t}");
            assert_eq!(c256.codigo(t).as_str(), b, "sha256 t={t}");
            assert_eq!(c512.codigo(t).as_str(), c, "sha512 t={t}");
        }
    }

    #[test]
    fn segundos_restantes_y_cambio_de_ventana() {
        let c = ConfigTotp::nuevo(S1, Algoritmo::Sha1, 6, 30).unwrap();
        assert_eq!(c.segundos_restantes(0), 30);
        assert_eq!(c.segundos_restantes(29), 1);
        assert_eq!(c.segundos_restantes(30), 30);
        assert_eq!(c.codigo(30).as_str(), c.codigo(59).as_str());
        assert_ne!(c.codigo(29).as_str(), c.codigo(30).as_str());
    }

    #[test]
    fn config_valida_topes() {
        assert!(ConfigTotp::nuevo(&[1; 9], Algoritmo::Sha1, 6, 30).is_err());
        assert!(ConfigTotp::nuevo(&[1; 10], Algoritmo::Sha1, 6, 30).is_ok());
        assert!(ConfigTotp::nuevo(&[1; 128], Algoritmo::Sha1, 6, 30).is_ok());
        assert!(ConfigTotp::nuevo(&[1; 129], Algoritmo::Sha1, 6, 30).is_err());
        assert!(ConfigTotp::nuevo(&[1; 20], Algoritmo::Sha1, 7, 30).is_err());
        assert!(ConfigTotp::nuevo(&[1; 20], Algoritmo::Sha1, 6, 14).is_err());
        assert!(ConfigTotp::nuevo(&[1; 20], Algoritmo::Sha1, 6, 15).is_ok());
        assert!(ConfigTotp::nuevo(&[1; 20], Algoritmo::Sha1, 6, 120).is_ok());
        assert!(ConfigTotp::nuevo(&[1; 20], Algoritmo::Sha1, 6, 121).is_err());
    }

    #[test]
    fn debug_no_muestra_el_secreto() {
        let c = ConfigTotp::nuevo(b"supersecreto-visible", Algoritmo::Sha1, 6, 30).unwrap();
        let t = format!("{c:?} {c:#?}");
        assert!(t.contains("***"));
        assert!(!t.contains("supersecreto"));
        assert!(!t.contains("115")); // 's' en decimal: no se vuelca el vector
    }

    #[test]
    fn base32_vectores_rfc4648() {
        let casos: [(&str, &[u8]); 6] = [
            ("MY======", b"f"),
            ("MZXQ====", b"fo"),
            ("MZXW6===", b"foo"),
            ("MZXW6YQ=", b"foob"),
            ("MZXW6YTB", b"fooba"),
            ("MZXW6YTBOI======", b"foobar"),
        ];
        for (txt, esperado) in casos {
            assert_eq!(decodificar_base32(txt).unwrap().as_slice(), esperado);
            // Sin relleno, en minúsculas y con espacios.
            let sin: String = txt.trim_end_matches('=').to_lowercase();
            let con_espacios = format!(" {} {}", &sin[..1], &sin[1..]);
            assert_eq!(
                decodificar_base32(&con_espacios).unwrap().as_slice(),
                esperado
            );
        }
        assert!(decodificar_base32("").is_err());
    }

    #[test]
    fn base32_rechaza_basura() {
        for malo in [
            "MZXW6!!!",
            "MZ1W6YTB",
            "M",
            "MZX",
            "MZXW=6YT",
            "MY=====",
            "ñandú",
            "MZXW6YTB\0",
        ] {
            assert!(decodificar_base32(malo).is_err(), "debió fallar: {malo:?}");
        }
        // Siete símbolos sin relleno es un largo válido.
        assert!(decodificar_base32("MZXW6YT").is_ok());
    }

    const B32: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"; // "12345678901234567890"

    #[test]
    fn uri_completa() {
        let u = format!(
            "otpauth://totp/Ejemplo%20SA:ana%40correo.com?secret={B32}&issuer=Ejemplo%20SA&algorithm=SHA256&digits=8&period=60"
        );
        let a = analizar_otpauth(&u).unwrap();
        assert_eq!(a.emisor.as_deref(), Some("Ejemplo SA"));
        assert_eq!(a.etiqueta, "ana@correo.com");
        assert_eq!(a.config.algoritmo(), Algoritmo::Sha256);
        assert_eq!(a.config.digitos(), 8);
        assert_eq!(a.config.periodo_s(), 60);
    }

    #[test]
    fn uri_minima_usa_omisiones_y_emisor_de_la_etiqueta() {
        let a = analizar_otpauth(&format!("otpauth://totp/Acme:juan?secret={B32}")).unwrap();
        assert_eq!(a.emisor.as_deref(), Some("Acme"));
        assert_eq!(a.etiqueta, "juan");
        assert_eq!(a.config.algoritmo(), Algoritmo::Sha1);
        assert_eq!(a.config.digitos(), 6);
        assert_eq!(a.config.periodo_s(), 30);
        assert_eq!(a.config.codigo(59).as_str(), "287082");
        let b = analizar_otpauth(&format!("otpauth://totp/solo?secret={B32}")).unwrap();
        assert_eq!(b.emisor, None);
    }

    #[test]
    fn desde_texto_acepta_uri_o_base32() {
        let a = ConfigTotp::desde_texto(B32).unwrap();
        let b = ConfigTotp::desde_texto(&format!("otpauth://totp/x?secret={B32}")).unwrap();
        assert_eq!(a.codigo(59).as_str(), b.codigo(59).as_str());
        assert!(ConfigTotp::desde_texto("otpauth://hotp/x?secret=").is_err());
        assert!(ConfigTotp::desde_texto("").is_err());
    }

    #[test]
    fn uris_hostiles() {
        let grande = format!("otpauth://totp/x?secret={B32}&relleno={}", "a".repeat(2100));
        let secreto_enorme = "A".repeat(210); // 131 bytes
        let casos: Vec<String> = vec![
            "otpauth://totp/x".into(),
            "otpauth://totp/x?issuer=a".into(),
            "otpauth://totp/x?secret=".into(),
            "otpauth://totp/x?secret=MZXW6YQ=".into(), // 4 bytes
            format!("otpauth://totp/x?secret={secreto_enorme}"),
            "otpauth://totp/x?secret=MZ1W6!!!".into(),
            format!("otpauth://totp/x?secret={B32}&digits=7"),
            format!("otpauth://totp/x?secret={B32}&digits=abc"),
            format!("otpauth://totp/x?secret={B32}&period=0"),
            format!("otpauth://totp/x?secret={B32}&period=14"),
            format!("otpauth://totp/x?secret={B32}&period=121"),
            format!("otpauth://totp/x?secret={B32}&period=-30"),
            format!("otpauth://totp/x?secret={B32}&algorithm=MD5"),
            format!("otpauth://totp/x?secret={B32}&secret={B32}"),
            format!("otpauth://totp/x?secret={B32}&digits=6&digits=8"),
            format!("otpauth://totp/x%?secret={B32}"),
            format!("otpauth://totp/x%G1?secret={B32}"),
            "otpauth://totp/x?secret=%4".into(),
            format!("otpauth://totp/%FF?secret={B32}"),
            format!("otpauth://hotp/x?secret={B32}&counter=1"),
            format!("OTPAUTH://totp/x?secret={B32}"),
            format!("Otpauth://totp/x?secret={B32}"),
            format!("otpauth://TOTP/x?secret={B32}"),
            format!("https://totp/x?secret={B32}"),
            format!("otpauth:totp/x?secret={B32}"),
            format!("otpauth://totp/x?secret={B32}#frag"),
            grande,
        ];
        for u in casos {
            assert!(analizar_otpauth(&u).is_err(), "debió fallar: {u}");
        }
    }

    #[test]
    fn secreto_con_porciento_en_la_uri() {
        // %47%45 = "GE": el secreto llega codificado por ciento y se decodifica igual.
        let u = format!("otpauth://totp/x?secret=%47%45{}", &B32[2..]);
        let a = analizar_otpauth(&u).unwrap();
        assert_eq!(a.config.codigo(59).as_str(), "287082");
    }
}

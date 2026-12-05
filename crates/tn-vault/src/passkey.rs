//! Passkeys (claves de acceso WebAuthn) guardadas en la bóveda.
//!
//! La bóveda solo guarda: el sitio, los identificadores y la clave privada en PKCS#8. Firmar,
//! comprobar el sitio y armar las respuestas lo hace el motor (Chromium) con su autenticador
//! virtual; aquí no hay criptografía de curvas. Una passkey vive dentro de una [`Credencial`]
//! (etiqueta 8) y se cifra con ella.
//!
//! [`Credencial`]: crate::Credencial

use std::fmt;

use zeroize::Zeroizing;

use crate::credencial::host_valido;
use crate::error::{ErrorBoveda, Resultado};
use crate::secret::SecretoBytes;

const VERSION: u8 = 1;
const TOPE_ID: usize = 1023;
const TOPE_USUARIO_ID: usize = 64;
const TOPE_NOMBRE: usize = 256;
const TOPE_CLAVE: usize = 4096;
/// Tope de una passkey serializada.
pub(crate) const TOPE_PASSKEY: usize = 8192;

/// Qué contador ve el sitio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contador {
    /// Siempre cero: así la creó el gestor del que viene.
    Cero,
    /// La hora en segundos: siempre crece, sin guardar nada tras cada uso.
    Reloj,
}

/// Una passkey. `Debug` no muestra nada de su contenido.
pub struct Passkey {
    rp_id: String,
    id: Vec<u8>,
    usuario_id: Vec<u8>,
    usuario: Zeroizing<String>,
    nombre: Zeroizing<String>,
    clave: SecretoBytes,
    contador: Contador,
    /// Segundos desde 1970 en que se guardó.
    creada: u64,
}

impl fmt::Debug for Passkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Passkey(***)")
    }
}

impl Clone for Passkey {
    fn clone(&self) -> Self {
        Self {
            rp_id: self.rp_id.clone(),
            id: self.id.clone(),
            usuario_id: self.usuario_id.clone(),
            usuario: self.usuario.clone(),
            nombre: self.nombre.clone(),
            clave: SecretoBytes::nuevo(self.clave.como_bytes().to_vec()),
            contador: self.contador,
            creada: self.creada,
        }
    }
}

/// Lo que hace falta para armar una [`Passkey`].
pub struct DatosPasskey<'a> {
    pub rp_id: &'a str,
    pub id: &'a [u8],
    pub usuario_id: &'a [u8],
    pub usuario: &'a str,
    pub nombre: &'a str,
    /// Clave privada en PKCS#8 (DER).
    pub clave: &'a [u8],
    pub contador: Contador,
    pub creada: u64,
}

fn mala() -> ErrorBoveda {
    ErrorBoveda::CredencialInvalida
}

/// ¿Es un nombre de sitio para passkeys? Un dominio en minúsculas con punto que no sea una
/// dirección numérica.
pub fn rp_valido(rp_id: &str) -> bool {
    host_valido(rp_id)
        && rp_id.contains('.')
        && rp_id
            .rsplit('.')
            .next()
            .is_some_and(|fin| fin.bytes().any(|b| b.is_ascii_alphabetic()))
}

/// ¿Una página de `host` puede pedir passkeys de `rp_id`? El mismo dominio o uno por debajo. Que
/// `rp_id` no sea un dominio público (`com`, `github.io`) lo hace cumplir el motor al usarla.
pub fn rp_cubre(rp_id: &str, host: &str) -> bool {
    rp_valido(rp_id)
        && (host == rp_id
            || host
                .strip_suffix(rp_id)
                .is_some_and(|antes| antes.ends_with('.') && antes.len() > 1))
}

/// Comprobación mínima de que son bytes de un solo objeto DER (SEQUENCE) sin sobrantes.
fn parece_pkcs8(clave: &[u8]) -> bool {
    let largo = match clave {
        [0x30, n @ 0..=0x7F, ..] => 2 + usize::from(*n),
        [0x30, 0x81, n, ..] => 3 + usize::from(*n),
        [0x30, 0x82, a, b, ..] => 4 + (usize::from(*a) << 8 | usize::from(*b)),
        _ => return false,
    };
    largo == clave.len()
}

impl Passkey {
    /// Valida y arma. Los nombres demasiado largos se recortan: son solo para mostrar.
    pub fn nueva(datos: &DatosPasskey<'_>) -> Resultado<Self> {
        let rp_id = datos.rp_id.to_ascii_lowercase();
        if !rp_valido(&rp_id)
            || datos.id.is_empty()
            || datos.id.len() > TOPE_ID
            || datos.usuario_id.len() > TOPE_USUARIO_ID
            || datos.clave.len() > TOPE_CLAVE
            || !parece_pkcs8(datos.clave)
        {
            return Err(mala());
        }
        Ok(Self {
            rp_id,
            id: datos.id.to_vec(),
            usuario_id: datos.usuario_id.to_vec(),
            usuario: Zeroizing::new(recortado(datos.usuario)),
            nombre: Zeroizing::new(recortado(datos.nombre)),
            clave: SecretoBytes::nuevo(datos.clave.to_vec()),
            contador: datos.contador,
            creada: datos.creada,
        })
    }

    pub fn rp_id(&self) -> &str {
        &self.rp_id
    }

    /// Identificador de la credencial.
    pub fn id(&self) -> &[u8] {
        &self.id
    }

    /// Identificador de la cuenta en el sitio.
    pub fn usuario_id(&self) -> &[u8] {
        &self.usuario_id
    }

    pub fn usuario(&self) -> &str {
        &self.usuario
    }

    /// Nombre para mostrar que puso el sitio.
    pub fn nombre(&self) -> &str {
        &self.nombre
    }

    /// Clave privada en PKCS#8.
    pub fn clave(&self) -> &[u8] {
        self.clave.como_bytes()
    }

    pub fn creada(&self) -> u64 {
        self.creada
    }

    /// Contador con el que se carga en el motor: -1 pide cero siempre.
    pub fn contador_de_carga(&self, ahora_s: u64) -> i64 {
        match self.contador {
            Contador::Cero => -1,
            // El contador viaja en 32 bits.
            Contador::Reloj => i64::from(u32::try_from(ahora_s).unwrap_or(u32::MAX - 1)),
        }
    }

    /// Origen con el que se guarda el elemento que la lleva.
    pub fn origen(&self) -> String {
        format!("https://{}", self.rp_id)
    }

    pub(crate) fn a_bytes(&self) -> SecretoBytes {
        let campos = self.campos();
        let total = 1 + campos.iter().map(|c| 2 + c.len()).sum::<usize>() + 9;
        let mut v = Vec::with_capacity(total);
        v.push(VERSION);
        for campo in campos {
            // Todos los topes caben en 16 bits.
            v.extend_from_slice(&u16::try_from(campo.len()).unwrap_or(u16::MAX).to_le_bytes());
            v.extend_from_slice(campo);
        }
        v.push(match self.contador {
            Contador::Cero => 0,
            Contador::Reloj => 1,
        });
        v.extend_from_slice(&self.creada.to_le_bytes());
        SecretoBytes::nuevo(v)
    }

    fn campos(&self) -> [&[u8]; 6] {
        [
            self.rp_id.as_bytes(),
            &self.id,
            &self.usuario_id,
            self.usuario.as_bytes(),
            self.nombre.as_bytes(),
            self.clave.como_bytes(),
        ]
    }

    pub(crate) fn desde_bytes(bytes: &[u8]) -> Resultado<Self> {
        let (&version, mut resto) = bytes.split_first().ok_or_else(mala)?;
        if version != VERSION {
            return Err(ErrorBoveda::FormatoNoSoportado(version));
        }
        let mut campo = || -> Resultado<&[u8]> {
            let largo = resto.first_chunk::<2>().ok_or_else(mala)?;
            let largo = usize::from(u16::from_le_bytes(*largo));
            let valor = resto.get(2..2 + largo).ok_or_else(mala)?;
            resto = &resto[2 + largo..];
            Ok(valor)
        };
        let texto = |b| std::str::from_utf8(b).map_err(|_| mala());
        let rp_id = texto(campo()?)?;
        let id = campo()?;
        let usuario_id = campo()?;
        let usuario = texto(campo()?)?;
        let nombre = texto(campo()?)?;
        let clave = campo()?;
        let [contador, creada @ ..] = *resto.first_chunk::<9>().ok_or_else(mala)?;
        if resto.len() != 9 || rp_id != rp_id.to_ascii_lowercase() {
            return Err(mala());
        }
        Self::nueva(&DatosPasskey {
            rp_id,
            id,
            usuario_id,
            usuario,
            nombre,
            clave,
            contador: match contador {
                0 => Contador::Cero,
                1 => Contador::Reloj,
                _ => return Err(mala()),
            },
            creada: u64::from_le_bytes(creada),
        })
    }
}

/// Recorta sin partir una letra.
fn recortado(texto: &str) -> String {
    let mut fin = texto.len().min(TOPE_NOMBRE);
    while !texto.is_char_boundary(fin) {
        fin -= 1;
    }
    texto[..fin].to_owned()
}

/// PKCS#8 de una clave P-256: número privado y punto público.
pub fn pkcs8_p256(d: &[u8; 32], x: &[u8; 32], y: &[u8; 32]) -> Zeroizing<Vec<u8>> {
    const ANTES: [u8; 36] = [
        0x30, 0x81, 0x87, 0x02, 0x01, 0x00, 0x30, 0x13, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D,
        0x02, 0x01, 0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07, 0x04, 0x6D, 0x30,
        0x6B, 0x02, 0x01, 0x01, 0x04, 0x20,
    ];
    const MEDIO: [u8; 6] = [0xA1, 0x44, 0x03, 0x42, 0x00, 0x04];
    let mut v = Zeroizing::new(Vec::with_capacity(138));
    v.extend_from_slice(&ANTES);
    v.extend_from_slice(d);
    v.extend_from_slice(&MEDIO);
    v.extend_from_slice(x);
    v.extend_from_slice(y);
    v
}

/// PKCS#8 de una clave Ed25519.
pub fn pkcs8_ed25519(semilla: &[u8; 32]) -> Zeroizing<Vec<u8>> {
    const ANTES: [u8; 16] = [
        0x30, 0x2E, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2B, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    let mut v = Zeroizing::new(Vec::with_capacity(48));
    v.extend_from_slice(&ANTES);
    v.extend_from_slice(semilla);
    v
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;

    pub(crate) fn una(rp_id: &str, usuario: &str) -> Passkey {
        Passkey::nueva(&DatosPasskey {
            rp_id,
            id: &[7; 16],
            usuario_id: &[1, 2, 3],
            usuario,
            nombre: "Ana",
            clave: &pkcs8_p256(&[1; 32], &[2; 32], &[3; 32]),
            contador: Contador::Reloj,
            creada: 1_700_000_000,
        })
        .unwrap()
    }

    pub(crate) fn la_mas_grande() -> Passkey {
        let mut clave = vec![0x30, 0x82, 0x0F, 0xFC];
        clave.resize(TOPE_CLAVE, 1);
        Passkey::nueva(&DatosPasskey {
            rp_id: &format!("{0}.{0}.{0}.com", "a".repeat(63)),
            id: &[7; TOPE_ID],
            usuario_id: &[1; TOPE_USUARIO_ID],
            usuario: &"u".repeat(TOPE_NOMBRE),
            nombre: &"n".repeat(TOPE_NOMBRE),
            clave: &clave,
            contador: Contador::Reloj,
            creada: u64::MAX,
        })
        .unwrap()
    }

    #[test]
    fn la_mas_grande_cabe_en_su_tope() {
        let b = la_mas_grande().a_bytes();
        assert!(b.len() <= TOPE_PASSKEY);
        assert!(Passkey::desde_bytes(b.como_bytes()).is_ok());
    }

    #[test]
    fn ida_y_vuelta_y_rechazo_de_cualquier_recorte() {
        let p = una("Ejemplo.com", "ana@ejemplo.com");
        let b = p.a_bytes();
        let q = Passkey::desde_bytes(b.como_bytes()).unwrap();
        assert_eq!(q.rp_id(), "ejemplo.com");
        assert_eq!(q.origen(), "https://ejemplo.com");
        assert_eq!(q.id(), &[7; 16]);
        assert_eq!(q.usuario_id(), &[1, 2, 3]);
        assert_eq!((q.usuario(), q.nombre()), ("ana@ejemplo.com", "Ana"));
        assert_eq!(q.clave(), p.clave());
        assert_eq!(q.creada(), 1_700_000_000);
        assert_eq!(q.contador_de_carga(1_800_000_000), 1_800_000_000);
        for n in 0..b.len() {
            assert!(Passkey::desde_bytes(&b.como_bytes()[..n]).is_err(), "{n}");
        }
        let mut mas = b.como_bytes().to_vec();
        mas.push(0);
        assert!(Passkey::desde_bytes(&mas).is_err());
        assert_eq!(format!("{p:?}"), "Passkey(***)");
    }

    #[test]
    fn lo_que_no_sirve_no_se_arma() {
        let clave = pkcs8_p256(&[1; 32], &[2; 32], &[3; 32]);
        let base = || DatosPasskey {
            rp_id: "ejemplo.com",
            id: &[1],
            usuario_id: &[],
            usuario: "",
            nombre: "",
            clave: &clave,
            contador: Contador::Cero,
            creada: 0,
        };
        assert!(Passkey::nueva(&base()).is_ok());
        assert_eq!(
            Passkey::nueva(&base()).unwrap().contador_de_carga(99),
            -1,
            "cero siempre"
        );
        for rp_id in ["", "com", "localhost", "a b.com", "192.168.0.1", "ñ.com"] {
            assert!(Passkey::nueva(&DatosPasskey { rp_id, ..base() }).is_err());
        }
        let largo = [0u8; TOPE_ID + 1];
        assert!(Passkey::nueva(&DatosPasskey { id: &[], ..base() }).is_err());
        assert!(
            Passkey::nueva(&DatosPasskey {
                id: &largo,
                ..base()
            })
            .is_err()
        );
        assert!(
            Passkey::nueva(&DatosPasskey {
                usuario_id: &largo[..65],
                ..base()
            })
            .is_err()
        );
        for clave in [&b""[..], &[0x30], &[0x30, 2, 0], &[0x31, 0]] {
            assert!(Passkey::nueva(&DatosPasskey { clave, ..base() }).is_err());
        }
        // Un nombre larguísimo se recorta sin partir letras.
        let nombre = "ñ".repeat(400);
        let p = Passkey::nueva(&DatosPasskey {
            nombre: &nombre,
            ..base()
        })
        .unwrap();
        assert_eq!(p.nombre().len(), TOPE_NOMBRE);
    }

    #[test]
    fn el_sitio_cubre_su_dominio_y_los_de_debajo() {
        assert!(rp_cubre("google.com", "google.com"));
        assert!(rp_cubre("google.com", "accounts.google.com"));
        assert!(!rp_cubre("google.com", "google.com.malo.test"));
        assert!(!rp_cubre("google.com", "malogoogle.com"));
        assert!(!rp_cubre("google.com", ".google.com"));
        assert!(!rp_cubre("accounts.google.com", "google.com"));
        assert!(!rp_cubre("com", "google.com"));
    }

    #[test]
    fn los_pkcs8_miden_lo_que_dicen() {
        assert!(parece_pkcs8(&pkcs8_p256(&[1; 32], &[2; 32], &[3; 32])));
        assert!(parece_pkcs8(&pkcs8_ed25519(&[1; 32])));
        assert_eq!(pkcs8_p256(&[1; 32], &[2; 32], &[3; 32]).len(), 138);
    }
}

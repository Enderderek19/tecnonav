//! Lectura de un mensaje OpenPGP cifrado con una frase, lo justo para el archivo que exporta
//! Proton Pass (`data.pgp` dentro de su ZIP).
//!
//! Solo se acepta lo que ese archivo trae (RFC 9580): armadura ASCII, clave de sesión con frase
//! (SKESK v4, S2K salado e iterado con SHA-256, AES-256) y datos cifrados con integridad (SEIPD v1,
//! AES-256 en CFB con MDC SHA-1) que llevan un dato literal sin comprimir. Todo lo demás se rechaza:
//! nunca se aceptan datos sin integridad (etiqueta 9) ni llaves públicas.
//!
//! Nada sale de aquí antes de comprobar el MDC. Es lectura pura: sin disco, sin red, sin `unsafe`.

use aes::Aes256;
use aes::cipher::{Array, BlockCipherEncrypt, KeyInit};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::error::{ErrorBoveda, Resultado};

/// Tamaño máximo del texto con armadura.
pub const ARMADURA_MAXIMO: usize = 16 * 1024 * 1024;
/// Claves de sesión con frase que se prueban, como mucho (Proton escribe una).
const CLAVES_MAXIMO: usize = 4;
const BLOQUE: usize = 16;
const CLAVE: usize = 32;
const MDC: usize = 22;
const ALGORITMO_AES256: u8 = 9;
const RESUMEN_SHA256: u8 = 8;
const S2K_ITERADO: u8 = 3;

const T_CLAVE_CON_FRASE: u8 = 3;
const T_LITERAL: u8 = 11;
const T_MARCA: u8 = 10;
const T_CIFRADO_INTEGRO: u8 = 18;
const T_RELLENO: u8 = 21;

fn invalido() -> ErrorBoveda {
    ErrorBoveda::PgpInvalido
}

/// Descifra `armadura` con `frase` y devuelve el contenido.
///
/// [`ErrorBoveda::PgpFrase`] si la frase no abre el archivo o su contenido fue alterado (no se
/// distinguen); [`ErrorBoveda::PgpInvalido`] si no es un mensaje de los que se aceptan.
pub fn descifrar_con_frase(armadura: &[u8], frase: &str) -> Resultado<Zeroizing<Vec<u8>>> {
    if armadura.len() > ARMADURA_MAXIMO {
        return Err(invalido());
    }
    let binario = quitar_armadura(armadura)?;
    let mut resto = binario.as_slice();
    let mut claves: Vec<ClaveConFrase> = Vec::new();
    while let Some((etiqueta, cuerpo)) = paquete(&mut resto)? {
        match etiqueta {
            T_CLAVE_CON_FRASE => {
                // Las que no se entienden se saltan: puede haber otra que sí.
                if let Some(c) = ClaveConFrase::leer(&cuerpo)
                    && claves.len() < CLAVES_MAXIMO
                {
                    claves.push(c);
                }
            }
            T_MARCA | T_RELLENO => {}
            T_CIFRADO_INTEGRO => return abrir(&claves, cuerpo, frase),
            _ => return Err(invalido()),
        }
    }
    Err(invalido())
}

fn abrir(
    claves: &[ClaveConFrase],
    cuerpo: Zeroizing<Vec<u8>>,
    frase: &str,
) -> Resultado<Zeroizing<Vec<u8>>> {
    if claves.is_empty() || cuerpo.first() != Some(&1) || cuerpo.len() < 1 + BLOQUE + 2 + MDC {
        return Err(invalido());
    }
    for c in claves {
        let Some(sesion) = c.clave_de_sesion(frase) else {
            continue;
        };
        let mut datos = Zeroizing::new(cuerpo[1..].to_vec());
        if !descifrar_integro(&sesion, &mut datos) {
            continue;
        }
        let claro = &datos[BLOQUE + 2..datos.len() - MDC];
        return literal(claro);
    }
    Err(ErrorBoveda::PgpFrase)
}

/// Descifra en el sitio y comprueba la repetición del prefijo y el MDC.
fn descifrar_integro(clave: &[u8; CLAVE], datos: &mut [u8]) -> bool {
    cfb_descifrar(clave, datos);
    // Primero el atajo de la especificación: con la frase equivocada casi siempre falla aquí.
    if datos[BLOQUE - 2..BLOQUE] != datos[BLOQUE..BLOQUE + 2] {
        return false;
    }
    let (cubierto, mdc) = datos.split_at(datos.len() - 20);
    if !cubierto.ends_with(&[0xD3, 0x14]) {
        return false;
    }
    let calculado = Sha1::digest(cubierto);
    // Sin cortar en la primera diferencia.
    calculado
        .iter()
        .zip(mdc)
        .fold(0u8, |acumulado, (a, b)| acumulado | (a ^ b))
        == 0
}

/// Contenido del paquete literal que va dentro de los datos cifrados.
fn literal(claro: &[u8]) -> Resultado<Zeroizing<Vec<u8>>> {
    let mut resto = claro;
    while let Some((etiqueta, cuerpo)) = paquete(&mut resto)? {
        match etiqueta {
            T_MARCA | T_RELLENO => {}
            T_LITERAL => {
                // Formato (1), largo del nombre (1), nombre, fecha (4).
                let largo_nombre = usize::from(*cuerpo.get(1).ok_or_else(invalido)?);
                let inicio = 2 + largo_nombre + 4;
                let datos = cuerpo.get(inicio..).ok_or_else(invalido)?;
                return Ok(Zeroizing::new(datos.to_vec()));
            }
            // Comprimido, firmado u otro: Proton no lo escribe.
            _ => return Err(invalido()),
        }
    }
    Err(invalido())
}

/// AES-256 en modo CFB de bloque completo con vector inicial en cero, en el sitio.
fn cfb_descifrar(clave: &[u8; CLAVE], datos: &mut [u8]) {
    let aes = Aes256::new(&Array(*clave));
    let mut anterior = [0u8; BLOQUE];
    for trozo in datos.chunks_mut(BLOQUE) {
        let mut flujo = Array(anterior);
        aes.encrypt_block(&mut flujo);
        // El registro de realimentación es el cifrado de este trozo (el último puede ser corto).
        anterior[..trozo.len()].copy_from_slice(trozo);
        for (b, f) in trozo.iter_mut().zip(flujo.iter()) {
            *b ^= f;
        }
    }
}

/// Clave de sesión protegida con frase (SKESK v4, AES-256, S2K iterado con SHA-256).
struct ClaveConFrase {
    sal: [u8; 8],
    cuenta: u8,
    /// Algoritmo y clave cifrados. `None`: la clave derivada es la de sesión.
    cifrada: Option<[u8; 1 + CLAVE]>,
}

impl ClaveConFrase {
    fn leer(cuerpo: &[u8]) -> Option<Self> {
        let cabeza = cuerpo.get(..13)?;
        if cabeza[..4] != [4, ALGORITMO_AES256, S2K_ITERADO, RESUMEN_SHA256] {
            return None;
        }
        let cifrada = match &cuerpo[13..] {
            [] => None,
            c => Some(c.try_into().ok()?),
        };
        Some(Self {
            sal: cabeza[4..12].try_into().ok()?,
            cuenta: cabeza[12],
            cifrada,
        })
    }

    fn clave_de_sesion(&self, frase: &str) -> Option<Zeroizing<[u8; CLAVE]>> {
        let derivada = s2k(&self.sal, self.cuenta, frase);
        let Some(cifrada) = self.cifrada else {
            return Some(derivada);
        };
        let mut abierta = Zeroizing::new(cifrada);
        cfb_descifrar(&derivada, abierta.as_mut_slice());
        if abierta[0] != ALGORITMO_AES256 {
            return None;
        }
        let mut clave = Zeroizing::new([0u8; CLAVE]);
        clave.copy_from_slice(&abierta[1..]);
        Some(clave)
    }
}

/// S2K salado e iterado: SHA-256 de `sal || frase` repetido hasta `cuenta` bytes (65 MiB, como
/// mucho: el byte de cuenta no puede pedir más).
fn s2k(sal: &[u8; 8], cuenta: u8, frase: &str) -> Zeroizing<[u8; CLAVE]> {
    let unidad = sal.len() + frase.len();
    let pedidos = (16 + usize::from(cuenta & 15)) << ((cuenta >> 4) + 6);
    let total = pedidos.max(unidad);
    // Varias repeticiones juntas, con capacidad exacta, para no llamar al resumen de a pocos bytes.
    let repeticiones = (8192 / unidad).max(1);
    let mut bloque = Zeroizing::new(Vec::with_capacity(unidad * repeticiones));
    for _ in 0..repeticiones {
        bloque.extend_from_slice(sal);
        bloque.extend_from_slice(frase.as_bytes());
    }
    let mut resumen = Sha256::new();
    let mut faltan = total;
    while faltan > 0 {
        let n = faltan.min(bloque.len());
        resumen.update(&bloque[..n]);
        faltan -= n;
    }
    let mut clave = Zeroizing::new([0u8; CLAVE]);
    clave.copy_from_slice(&resumen.finalize());
    clave
}

/// Siguiente paquete: etiqueta y cuerpo. `None` al final.
fn paquete(resto: &mut &[u8]) -> Resultado<Option<(u8, Zeroizing<Vec<u8>>)>> {
    let Some(cabeza) = tomar_byte(resto) else {
        return Ok(None);
    };
    if cabeza & 0x80 == 0 {
        return Err(invalido());
    }
    // Nunca se reasigna: un cuerpo no es más largo que lo que queda.
    let mut cuerpo = Zeroizing::new(Vec::with_capacity(resto.len()));
    if cabeza & 0x40 == 0 {
        // Formato viejo. El largo indeterminado (3) no se acepta.
        let largo = match cabeza & 3 {
            0 => entero(resto, 1)?,
            1 => entero(resto, 2)?,
            2 => entero(resto, 4)?,
            _ => return Err(invalido()),
        };
        cuerpo.extend_from_slice(tomar(resto, largo)?);
        return Ok(Some(((cabeza >> 2) & 15, cuerpo)));
    }
    loop {
        let b = entero(resto, 1)?;
        let (largo, parcial) = match b {
            0..=191 => (b, false),
            192..=223 => (((b - 192) << 8) + entero(resto, 1)? + 192, false),
            255 => (entero(resto, 4)?, false),
            _ => (1 << (b & 31), true),
        };
        cuerpo.extend_from_slice(tomar(resto, largo)?);
        if !parcial {
            return Ok(Some((cabeza & 63, cuerpo)));
        }
    }
}

fn tomar_byte(resto: &mut &[u8]) -> Option<u8> {
    let (&b, sigue) = resto.split_first()?;
    *resto = sigue;
    Some(b)
}

fn tomar<'a>(resto: &mut &'a [u8], largo: usize) -> Resultado<&'a [u8]> {
    if largo > resto.len() {
        return Err(invalido());
    }
    let (toma, sigue) = resto.split_at(largo);
    *resto = sigue;
    Ok(toma)
}

/// Entero sin signo de `bytes` bytes, el más significativo primero.
fn entero(resto: &mut &[u8], bytes: usize) -> Resultado<usize> {
    Ok(tomar(resto, bytes)?
        .iter()
        .fold(0, |n, &b| (n << 8) | usize::from(b)))
}

/// Quita la armadura ASCII. La suma CRC-24 no se mira: es opcional y la integridad la da el MDC.
fn quitar_armadura(texto: &[u8]) -> Resultado<Vec<u8>> {
    const INICIO: &[u8] = b"-----BEGIN PGP MESSAGE-----";
    let texto = texto.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(texto);
    let mut lineas = texto.split(|&b| b == b'\n').map(<[u8]>::trim_ascii);
    if !lineas.any(|l| l == INICIO) {
        return Err(invalido());
    }
    // Encabezados (`Version: ...`) hasta la línea en blanco.
    if !lineas.by_ref().any(<[u8]>::is_empty) {
        return Err(invalido());
    }
    let mut salida = Vec::with_capacity(texto.len() / 4 * 3 + 3);
    let (mut acumulado, mut bits, mut relleno) = (0u32, 0u32, false);
    for linea in lineas {
        if linea.starts_with(b"-----END") || (linea.len() == 5 && linea[0] == b'=') {
            return Ok(salida);
        }
        for &b in linea {
            let valor = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => {
                    relleno = true;
                    continue;
                }
                _ => return Err(invalido()),
            };
            if relleno {
                return Err(invalido());
            }
            acumulado = (acumulado << 6) | u32::from(valor);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                salida.push((acumulado >> bits) as u8);
                acumulado &= (1 << bits) - 1;
            }
        }
    }
    // Sin la línea de cierre el archivo está cortado.
    Err(invalido())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Generados con `pgp_vectores.py` (Python y la biblioteca `cryptography`): otra
    /// implementación del mismo formato, con los parámetros de Proton.
    const CORTO: &str = include_str!("../tests/datos/pgp_corto.pgp");
    const PROTON: &str = include_str!("../tests/datos/pgp_proton.pgp");
    const FRASE: &str = "frase de prueba ñ 1";

    #[test]
    fn abre_un_mensaje_con_la_frase() {
        let claro = descifrar_con_frase(CORTO.as_bytes(), FRASE).unwrap();
        assert_eq!(claro.as_slice(), "{\"hola\":\"ñandú\"}".as_bytes());
    }

    #[test]
    fn abre_con_los_parametros_de_proton_y_largos_parciales() {
        let claro = descifrar_con_frase(PROTON.as_bytes(), "frase-ficticia-larga").unwrap();
        assert_eq!(claro.len(), 3000);
        assert!(claro.iter().enumerate().all(|(i, &b)| b == (i % 251) as u8));
    }

    /// Archivo real de las pruebas públicas de Proton Pass (no se versiona: es de ellos). Su frase
    /// no se conoce: solo muestra que el formato se entiende y se llega a pedir la frase.
    /// `TECNONAV_PGP_REAL=<ruta> cargo test -p tn-vault -- --ignored archivo_real`
    #[test]
    #[ignore = "necesita un archivo de fuera del repositorio"]
    fn el_archivo_real_de_proton_se_entiende_y_pide_su_frase() {
        let ruta = std::env::var_os("TECNONAV_PGP_REAL").unwrap();
        let real = std::fs::read(ruta).unwrap();
        assert_eq!(
            descifrar_con_frase(&real, "no es la frase").unwrap_err(),
            ErrorBoveda::PgpFrase
        );
    }

    #[test]
    fn otra_frase_no_abre() {
        for frase in ["", "frase de prueba n 1", "frase de prueba ñ 1 "] {
            assert_eq!(
                descifrar_con_frase(CORTO.as_bytes(), frase).unwrap_err(),
                ErrorBoveda::PgpFrase,
                "{frase}"
            );
        }
    }

    /// Cambiar un bit cualquiera del mensaje nunca devuelve contenido distinto.
    #[test]
    fn un_mensaje_alterado_no_entrega_nada() {
        let binario = quitar_armadura(CORTO.as_bytes()).unwrap();
        for i in 0..binario.len() {
            let mut malo = binario.clone();
            malo[i] ^= 1;
            assert!(
                descifrar_con_frase(armar(&malo).as_bytes(), FRASE).is_err(),
                "byte {i}"
            );
        }
        for corte in 0..binario.len() {
            assert!(descifrar_con_frase(armar(&binario[..corte]).as_bytes(), FRASE).is_err());
        }
    }

    #[test]
    fn lo_que_no_es_un_mensaje_se_rechaza() {
        for texto in [
            "",
            "name,url,username,password\n",
            "-----BEGIN PGP MESSAGE-----",
            "-----BEGIN PGP MESSAGE-----\n\n-----END PGP MESSAGE-----\n",
            "-----BEGIN PGP MESSAGE-----\n\n¡no!\n-----END PGP MESSAGE-----\n",
            "-----BEGIN PGP PUBLIC KEY BLOCK-----\n\nAAAA\n-----END PGP PUBLIC KEY BLOCK-----\n",
        ] {
            assert_eq!(
                descifrar_con_frase(texto.as_bytes(), "x").unwrap_err(),
                ErrorBoveda::PgpInvalido,
                "{texto}"
            );
        }
        // Sin la línea final: archivo cortado.
        let cortado = CORTO.replace("-----END PGP MESSAGE-----", "");
        let cortado: String =
            cortado
                .lines()
                .filter(|l| !l.starts_with('='))
                .fold(String::new(), |mut s, l| {
                    s.push_str(l);
                    s.push('\n');
                    s
                });
        assert_eq!(
            descifrar_con_frase(cortado.as_bytes(), FRASE).unwrap_err(),
            ErrorBoveda::PgpInvalido
        );
    }

    /// Datos sin integridad (etiqueta 9), SEIPD v2, otro cifrado y otro S2K: fuera.
    #[test]
    fn los_formatos_que_proton_no_usa_se_rechazan() {
        let binario = quitar_armadura(CORTO.as_bytes()).unwrap();
        let cabeza = usize::from(binario[1]) + 2;
        let casos: [(usize, u8); 5] = [
            (cabeza, 0xC0 | 9), // sin integridad
            (cabeza + 2, 2),    // SEIPD v2
            (2, 5),             // SKESK v5
            (3, 7),             // AES-128
            (4, 4),             // Argon2
        ];
        for (i, valor) in casos {
            let mut otro = binario.clone();
            otro[i] = valor;
            assert_eq!(
                descifrar_con_frase(armar(&otro).as_bytes(), FRASE).unwrap_err(),
                ErrorBoveda::PgpInvalido,
                "{i}"
            );
        }
    }

    #[test]
    fn los_largos_imposibles_no_rompen_nada() {
        for cuerpo in [
            &[0xD2u8, 255, 255, 255, 255, 255][..],
            &[0xD2, 254],
            &[0xD2, 200],
            &[0x8F, 1],
            &[0x8E, 255, 255, 255, 255],
            &[0x12, 0],
        ] {
            assert!(descifrar_con_frase(armar(cuerpo).as_bytes(), "x").is_err());
        }
    }

    fn armar(bytes: &[u8]) -> String {
        const LETRAS: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::from("-----BEGIN PGP MESSAGE-----\r\nVersion: x\r\n\r\n");
        for trozo in bytes.chunks(3) {
            let mut n = 0u32;
            for i in 0..3 {
                n = (n << 8) | u32::from(*trozo.get(i).unwrap_or(&0));
            }
            for i in 0..4 {
                if i <= trozo.len() {
                    s.push(char::from(LETRAS[(n >> (18 - 6 * i)) as usize & 63]));
                } else {
                    s.push('=');
                }
            }
        }
        s.push_str("\r\n-----END PGP MESSAGE-----\r\n");
        s
    }
}

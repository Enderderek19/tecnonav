//! Cifrado autenticado XChaCha20-Poly1305 con formato versionado:
//! `versión (1 B) ‖ nonce (24 B) ‖ texto cifrado ‖ etiqueta (16 B)`.
//!
//! El nonce sale siempre del azar del sistema; nunca es contador ni se deriva del contenido.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};

use crate::error::{ErrorBoveda, Resultado};
use crate::secret::{Secreto32, SecretoBytes};

/// Versión actual del formato de registros.
pub const VERSION_FORMATO: u8 = 1;
const NONCE_LEN: usize = 24;
const ETIQUETA_LEN: usize = 16;
/// Largo mínimo de un registro sellado (texto vacío).
pub const LARGO_MINIMO: usize = 1 + NONCE_LEN + ETIQUETA_LEN;

pub(crate) const AAD_VK: &[u8] = b"tn-vault/1/vk";
pub(crate) const AAD_VK_RECUP: &[u8] = b"tn-vault/1/vk-recup";
pub(crate) const AAD_IK: &[u8] = b"tn-vault/1/ik";
pub(crate) const AAD_ELEMENTO: &[u8] = b"tn-vault/1";

/// AAD = etiqueta ‖ id del elemento (8 B, si lo hay) ‖ versión de formato.
pub(crate) fn aad(etiqueta: &[u8], id: Option<u64>) -> Vec<u8> {
    let mut v = Vec::with_capacity(etiqueta.len() + 9);
    v.extend_from_slice(etiqueta);
    if let Some(id) = id {
        v.extend_from_slice(&id.to_be_bytes());
    }
    v.push(VERSION_FORMATO);
    v
}

fn cifrador(clave: &Secreto32) -> Resultado<XChaCha20Poly1305> {
    XChaCha20Poly1305::new_from_slice(clave.bytes()).map_err(|_| ErrorBoveda::Interno)
}

/// Sella `claro` con `clave` y el `aad` dado, con un nonce nuevo.
pub(crate) fn sellar(clave: &Secreto32, aad: &[u8], claro: &[u8]) -> Resultado<Vec<u8>> {
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| ErrorBoveda::Azar)?;
    let cifrado = cifrador(clave)?
        .encrypt(&XNonce::from(nonce), Payload { msg: claro, aad })
        .map_err(|_| ErrorBoveda::Interno)?;
    let mut fuera = Vec::with_capacity(1 + NONCE_LEN + cifrado.len());
    fuera.push(VERSION_FORMATO);
    fuera.extend_from_slice(&nonce);
    fuera.extend_from_slice(&cifrado);
    Ok(fuera)
}

/// Abre un registro sellado. Versión desconocida, truncado, alterado o AAD distinto: error.
pub(crate) fn abrir(clave: &Secreto32, aad: &[u8], sellado: &[u8]) -> Resultado<SecretoBytes> {
    let [version, resto @ ..] = sellado else {
        return Err(ErrorBoveda::Autenticacion);
    };
    if *version != VERSION_FORMATO {
        return Err(ErrorBoveda::FormatoNoSoportado(*version));
    }
    if sellado.len() < LARGO_MINIMO {
        return Err(ErrorBoveda::Autenticacion);
    }
    let (nonce, cifrado) = resto.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| ErrorBoveda::Autenticacion)?;
    let claro = cifrador(clave)?
        .decrypt(&XNonce::from(nonce), Payload { msg: cifrado, aad })
        .map_err(|_| ErrorBoveda::Autenticacion)?;
    Ok(SecretoBytes::nuevo(claro))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    // Vector de draft-irtf-cfrg-xchacha, apéndice A.1 (los mismos que trae el crate en sus pruebas).
    #[test]
    fn vector_conocido_xchacha20_poly1305() {
        let key: [u8; 32] = core::array::from_fn(|i| 0x80 + i as u8);
        let nonce: [u8; 24] = core::array::from_fn(|i| 0x40 + i as u8);
        let aad = [
            0x50, 0x51, 0x52, 0x53, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7,
        ];
        let claro = b"Ladies and Gentlemen of the class of '99: \
            If I could offer you only one tip for the future, sunscreen would be it.";
        let esperado_inicio: [u8; 8] = [0xbd, 0x6d, 0x17, 0x9d, 0x3e, 0x83, 0xd4, 0x3b];
        let esperado_etiqueta: [u8; 16] = [
            0xc0, 0x87, 0x59, 0x24, 0xc1, 0xc7, 0x98, 0x79, 0x47, 0xde, 0xaf, 0xd8, 0x78, 0x0a,
            0xcf, 0x49,
        ];
        let c = XChaCha20Poly1305::new_from_slice(&key).unwrap();
        let n = XNonce::from(nonce);
        let out = c
            .encrypt(
                &n,
                Payload {
                    msg: claro,
                    aad: &aad,
                },
            )
            .unwrap();
        assert_eq!(out.len(), claro.len() + ETIQUETA_LEN);
        assert_eq!(&out[..8], &esperado_inicio);
        assert_eq!(&out[out.len() - 16..], &esperado_etiqueta);
        let vuelta = c
            .decrypt(
                &n,
                Payload {
                    msg: &out,
                    aad: &aad,
                },
            )
            .unwrap();
        assert_eq!(vuelta, claro);
    }

    #[test]
    fn ida_y_vuelta_y_nonce_distinto() {
        let k = Secreto32::aleatorio().unwrap();
        let a = aad(AAD_ELEMENTO, Some(7));
        let s1 = sellar(&k, &a, b"hola").unwrap();
        let s2 = sellar(&k, &a, b"hola").unwrap();
        assert_ne!(
            s1[1..25],
            s2[1..25],
            "el nonce debe cambiar en cada cifrado"
        );
        assert_ne!(s1, s2);
        assert_eq!(s1.len(), LARGO_MINIMO + 4);
        assert_eq!(abrir(&k, &a, &s1).unwrap().como_bytes(), b"hola");
    }

    #[test]
    fn un_bit_alterado_falla_en_cada_zona() {
        let k = Secreto32::aleatorio().unwrap();
        let a = aad(AAD_ELEMENTO, Some(1));
        let s = sellar(&k, &a, b"secreto largo de prueba").unwrap();
        // Nonce, texto cifrado y etiqueta.
        for pos in [1, 12, 24, 25, 30, s.len() - 17, s.len() - 16, s.len() - 1] {
            let mut malo = s.clone();
            malo[pos] ^= 0x01;
            assert_eq!(
                abrir(&k, &a, &malo).unwrap_err(),
                ErrorBoveda::Autenticacion,
                "pos {pos}"
            );
        }
    }

    #[test]
    fn aad_de_otro_id_falla_y_version_alterada_falla() {
        let k = Secreto32::aleatorio().unwrap();
        let s = sellar(&k, &aad(AAD_ELEMENTO, Some(1)), b"x").unwrap();
        assert!(abrir(&k, &aad(AAD_ELEMENTO, Some(2)), &s).is_err());
        assert!(abrir(&k, &aad(AAD_IK, Some(1)), &s).is_err());
        let mut v = s.clone();
        v[0] = 2;
        assert_eq!(
            abrir(&k, &aad(AAD_ELEMENTO, Some(1)), &v).unwrap_err(),
            ErrorBoveda::FormatoNoSoportado(2)
        );
        // La versión también va en el AAD: un registro sellado bajo otra versión no abre.
        let mut aad_v2 = aad(AAD_ELEMENTO, Some(1));
        *aad_v2.last_mut().unwrap() = 2;
        assert!(abrir(&k, &aad_v2, &s).is_err());
    }

    #[test]
    fn truncado_o_vacio_falla() {
        let k = Secreto32::aleatorio().unwrap();
        let a = aad(AAD_ELEMENTO, Some(1));
        let s = sellar(&k, &a, b"x").unwrap();
        assert!(abrir(&k, &a, &[]).is_err());
        assert!(abrir(&k, &a, &s[..LARGO_MINIMO - 1]).is_err());
        assert!(abrir(&k, &a, &s[..s.len() - 1]).is_err());
    }

    #[test]
    fn clave_equivocada_falla() {
        let a = aad(AAD_ELEMENTO, Some(1));
        let s = sellar(&Secreto32::aleatorio().unwrap(), &a, b"x").unwrap();
        assert!(abrir(&Secreto32::aleatorio().unwrap(), &a, &s).is_err());
    }
}

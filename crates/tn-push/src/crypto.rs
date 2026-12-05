//! Llaves de una suscripción y descifrado del mensaje push (RFC 8291 sobre RFC 8188,
//! `Content-Encoding: aes128gcm`).

use aes_gcm::{
    Aes128Gcm, KeyInit, Nonce,
    aead::{Aead, array::Array},
};
use hkdf::Hkdf;
use p256::{PublicKey, SecretKey, elliptic_curve::sec1::ToSec1Point};
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{Error, Result};

/// Tamaño máximo de un mensaje push que se acepta (el estándar garantiza 4096).
pub const MAX_BODY: usize = 4096;

/// Llaves de una suscripción: las del navegador en el estándar (`p256dh` y `auth`).
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Keys {
    /// Escalar privado P-256.
    private: [u8; 32],
    /// Clave pública sin comprimir (65 bytes, empieza con 0x04).
    public: Vec<u8>,
    /// Secreto de autenticación.
    auth: [u8; 16],
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keys { .. }")
    }
}

fn uncompressed(public: &PublicKey) -> Vec<u8> {
    public.as_affine().to_sec1_point(false).as_bytes().to_vec()
}

impl Keys {
    /// Llaves nuevas con el azar del sistema.
    pub fn generate() -> Result<Self> {
        loop {
            let mut private = Zeroizing::new([0u8; 32]);
            getrandom::fill(&mut *private).map_err(|_| Error::Random)?;
            // Uno en 2^128 cae fuera del orden de la curva: se prueba otro.
            let Ok(secret) = SecretKey::from_slice(&*private) else {
                continue;
            };
            let mut auth = [0u8; 16];
            getrandom::fill(&mut auth).map_err(|_| Error::Random)?;
            return Ok(Self {
                private: *private,
                public: uncompressed(&secret.public_key()),
                auth,
            });
        }
    }

    /// Llaves guardadas (base64url del escalar privado y del secreto).
    pub fn from_saved(private: &str, auth: &str) -> Result<Self> {
        let private = Zeroizing::new(crate::b64::decode(private).ok_or(Error::Format("llave"))?);
        let auth = Zeroizing::new(crate::b64::decode(auth).ok_or(Error::Format("secreto"))?);
        let secret = SecretKey::from_slice(&private).map_err(|_| Error::Format("llave"))?;
        let private: [u8; 32] = private
            .as_slice()
            .try_into()
            .map_err(|_| Error::Format("llave"))?;
        let auth: [u8; 16] = auth
            .as_slice()
            .try_into()
            .map_err(|_| Error::Format("secreto"))?;
        Ok(Self {
            private,
            public: uncompressed(&secret.public_key()),
            auth,
        })
    }

    /// Escalar privado en base64url, para guardarlo.
    #[must_use]
    pub fn private_b64(&self) -> Zeroizing<String> {
        Zeroizing::new(crate::b64::encode(&self.private))
    }

    /// `p256dh` de la suscripción (base64url).
    #[must_use]
    pub fn p256dh(&self) -> String {
        crate::b64::encode(&self.public)
    }

    /// `auth` de la suscripción (base64url).
    #[must_use]
    pub fn auth_b64(&self) -> String {
        crate::b64::encode(&self.auth)
    }

    /// Descifra un mensaje `aes128gcm`. Devuelve el contenido sin relleno.
    pub fn decrypt(&self, body: &[u8]) -> Result<Vec<u8>> {
        if body.len() > MAX_BODY {
            return Err(Error::Format("mensaje demasiado grande"));
        }
        // Cabecera de RFC 8188: sal (16), tamaño de registro (4), largo del id (1), id.
        let salt = body.get(..16).ok_or(Error::Format("cabecera"))?;
        let rs_bytes: [u8; 4] = body
            .get(16..20)
            .and_then(|b| b.try_into().ok())
            .ok_or(Error::Format("cabecera"))?;
        let rs = u32::from_be_bytes(rs_bytes) as usize;
        let idlen = usize::from(*body.get(20).ok_or(Error::Format("cabecera"))?);
        let sender = body.get(21..21 + idlen).ok_or(Error::Format("cabecera"))?;
        let records = body.get(21 + idlen..).ok_or(Error::Format("cabecera"))?;
        if rs < 18 || idlen != 65 || records.is_empty() {
            return Err(Error::Format("cabecera"));
        }
        let sender_key = PublicKey::from_sec1_bytes(sender).map_err(|_| Error::Decrypt)?;
        let secret = SecretKey::from_slice(&self.private).map_err(|_| Error::Decrypt)?;
        let shared = p256::ecdh::diffie_hellman(secret.to_nonzero_scalar(), sender_key.as_affine());

        // RFC 8291 §3.4: el secreto de ECDH se mezcla con `auth`.
        let mut key_info = Vec::with_capacity(14 + 65 + 65);
        key_info.extend_from_slice(b"WebPush: info\0");
        key_info.extend_from_slice(&self.public);
        key_info.extend_from_slice(sender);
        let mut ikm = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(Some(&self.auth), shared.raw_secret_bytes())
            .expand(&key_info, &mut *ikm)
            .map_err(|_| Error::Decrypt)?;
        let prk = Hkdf::<Sha256>::new(Some(salt), &*ikm);
        let mut cek = Zeroizing::new([0u8; 16]);
        prk.expand(b"Content-Encoding: aes128gcm\0", &mut *cek)
            .map_err(|_| Error::Decrypt)?;
        let mut base_nonce = [0u8; 12];
        prk.expand(b"Content-Encoding: nonce\0", &mut base_nonce)
            .map_err(|_| Error::Decrypt)?;
        let cipher = Aes128Gcm::new_from_slice(&*cek).map_err(|_| Error::Decrypt)?;

        let mut out = Vec::new();
        let count = records.len().div_ceil(rs);
        for (seq, record) in records.chunks(rs).enumerate() {
            let mut nonce = base_nonce;
            for (i, b) in (seq as u64).to_be_bytes().iter().enumerate() {
                nonce[4 + i] ^= b;
            }
            let nonce: Nonce<_> = Array::from(nonce);
            let plain = Zeroizing::new(cipher.decrypt(&nonce, record).map_err(|_| Error::Decrypt)?);
            // Relleno: ceros al final, antes un delimitador 2 (último registro) o 1.
            let end = plain.iter().rposition(|&b| b != 0).ok_or(Error::Decrypt)?;
            let last = seq + 1 == count;
            match (plain[end], last) {
                (2, true) | (1, false) => out.extend_from_slice(&plain[..end]),
                _ => return Err(Error::Decrypt),
            }
        }
        Ok(out)
    }
}

/// Cifra como lo haría el servidor de una página (solo para las pruebas).
#[cfg(test)]
pub(crate) fn encrypt_for_test(keys: &Keys, plain: &[u8], salt: [u8; 16]) -> Vec<u8> {
    let mut seed = [7u8; 32];
    seed[0] = 1;
    let eph = SecretKey::from_slice(&seed).expect("llave fija");
    let eph_pub = uncompressed(&eph.public_key());
    let ua = PublicKey::from_sec1_bytes(&keys.public).expect("pública");
    let shared = p256::ecdh::diffie_hellman(eph.to_nonzero_scalar(), ua.as_affine());
    let mut key_info = Vec::new();
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(&keys.public);
    key_info.extend_from_slice(&eph_pub);
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&keys.auth), shared.raw_secret_bytes())
        .expand(&key_info, &mut ikm)
        .expect("hkdf");
    let prk = Hkdf::<Sha256>::new(Some(&salt), &ikm);
    let mut cek = [0u8; 16];
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .expect("hkdf");
    let mut nonce = [0u8; 12];
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .expect("hkdf");
    let cipher = Aes128Gcm::new_from_slice(&cek).expect("aes");
    let mut record = plain.to_vec();
    record.push(2);
    let ct = cipher
        .encrypt(&Array::from(nonce), record.as_slice())
        .expect("cifrar");
    let mut body = Vec::new();
    body.extend_from_slice(&salt);
    body.extend_from_slice(&4096u32.to_be_bytes());
    body.push(65);
    body.extend_from_slice(&eph_pub);
    body.extend_from_slice(&ct);
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let keys = Keys::generate().expect("llaves");
        assert_eq!(keys.public.len(), 65);
        assert_eq!(keys.public[0], 4);
        let body = encrypt_for_test(&keys, br#"{"title":"Hola"}"#, [9; 16]);
        assert_eq!(
            keys.decrypt(&body).expect("descifra"),
            br#"{"title":"Hola"}"#
        );
        // Guardadas y leídas de nuevo descifran igual.
        let again = Keys::from_saved(&keys.private_b64(), &keys.auth_b64()).expect("leer");
        assert_eq!(again.p256dh(), keys.p256dh());
        assert_eq!(
            again.decrypt(&body).expect("descifra"),
            br#"{"title":"Hola"}"#
        );
    }

    /// Mensaje real de la biblioteca `web-push` de Node, pasado por un servidor de push de prueba en
    /// `wrangler dev` (2026-12-03).
    #[test]
    fn decrypts_web_push_library_message() {
        let keys = Keys::from_saved(
            "c-ckRaMG1rLDMepr1S04zogHG2jkAAaZmqNnsATRtdg",
            "ZMpJ0t8J1SMVG6BUIJrdnQ",
        )
        .expect("llaves");
        assert_eq!(
            keys.p256dh(),
            "BFG1_Nl1LEec0Blf7nzJWnxhBpVM1K-fPzXvL24gZ1lzs7fJjZFa6KfkVlODem_ogdISplAA-tkuK0KOub01VL8"
        );
        let body = crate::b64::decode(
            "6mQCZaUU0chlnmPnjFYfvAAAEABBBDdHbVPK7Ouq7mPHACihJ35QS_5-Xase5CwfK3i2y_0T_FHKPhvjvTNCCJdAi1oJsRmS0dfA3Nox2LCDTg95gG82mfIbRBBIENuc6GbNtfHB1kcfKfZp_VpwKueDpLYUjrhha1aoMwQBj8FNHQW3Mggt",
        )
        .expect("cuerpo");
        assert_eq!(
            keys.decrypt(&body).expect("descifra"),
            br#"{"title":"Hola","body":"prueba"}"#
        );
    }

    #[test]
    fn tampering_and_other_keys_fail() {
        let keys = Keys::generate().expect("llaves");
        let other = Keys::generate().expect("llaves");
        let mut body = encrypt_for_test(&keys, b"secreto", [3; 16]);
        assert!(matches!(other.decrypt(&body), Err(Error::Decrypt)));
        let last = body.len() - 1;
        body[last] ^= 1;
        assert!(matches!(keys.decrypt(&body), Err(Error::Decrypt)));
        assert!(keys.decrypt(&body[..10]).is_err());
        assert!(keys.decrypt(&vec![0; MAX_BODY + 1]).is_err());
    }
}

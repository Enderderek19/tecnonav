//! Tipos que guardan secretos: se borran de la memoria al soltarse y no se pueden copiar ni imprimir.

use std::fmt;

use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::{ErrorBoveda, Resultado};

/// Clave de 256 bits (KEK, VK, IK, subclaves). Sin `Clone`, `Display` ni contenido en `Debug`.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct Secreto32(Box<[u8; 32]>);

impl Secreto32 {
    /// Clave nueva con azar del sistema.
    pub(crate) fn aleatorio() -> Resultado<Self> {
        // En el montón desde el primer byte: mover la clave no deja copias en la pila.
        let mut s = Self(Box::new([0u8; 32]));
        getrandom::fill(&mut *s.0).map_err(|_| ErrorBoveda::Azar)?;
        Ok(s)
    }

    /// Toma los bytes y borra la copia de origen (el arreglo del que llama).
    pub(crate) fn desde(b: &mut [u8; 32]) -> Self {
        let mut caja = Box::new([0u8; 32]);
        caja.copy_from_slice(&b[..]);
        b.zeroize();
        Self(caja)
    }

    /// Desde un trozo exacto de 32 bytes; falla si el largo no coincide.
    pub(crate) fn desde_trozo(t: &[u8]) -> Resultado<Self> {
        if t.len() != 32 {
            return Err(ErrorBoveda::Autenticacion);
        }
        let mut caja = Box::new([0u8; 32]);
        caja.copy_from_slice(t);
        Ok(Self(caja))
    }

    pub(crate) fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for Secreto32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secreto32(***)")
    }
}

/// Contenido descifrado de largo variable (contraseña, notas, secreto TOTP...).
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct SecretoBytes(Vec<u8>);

impl SecretoBytes {
    pub(crate) fn nuevo(v: Vec<u8>) -> Self {
        Self(v)
    }

    /// Los bytes en claro. Quien los lea no debe copiarlos a un `String` ni a un registro.
    pub fn como_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretoBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretoBytes(***)")
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn debug_no_muestra_secretos() {
        let s = Secreto32::desde(&mut [0xAB; 32]);
        let t = format!("{s:?} {s:#?}");
        assert!(!t.contains("171") && !t.to_lowercase().contains("ab"));
        assert!(t.contains("***"));
        let b = SecretoBytes::nuevo(b"hunter2".to_vec());
        let t = format!("{b:?}");
        assert!(!t.contains("hunter2") && !t.contains("104") && t.contains("***"));
    }

    #[test]
    fn trozo_de_largo_malo_falla() {
        assert!(Secreto32::desde_trozo(&[0u8; 31]).is_err());
        assert!(Secreto32::desde_trozo(&[0u8; 32]).is_ok());
    }
}

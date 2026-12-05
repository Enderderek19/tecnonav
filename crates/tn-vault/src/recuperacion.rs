//! Hoja de recuperación (opcional): clave de 256 bits al azar con representación legible.
//!
//! Se escribe en base32 de Crockford (sin I, L, O, U: no se confunden con 1, 0 ni con otra letra),
//! 52 símbolos en 13 grupos de 4 separados por guion. Al leerla se toleran espacios, guiones,
//! minúsculas y las confusiones clásicas (O por 0, I y L por 1).

use std::fmt;

use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::error::{ErrorBoveda, Resultado};
use crate::secret::Secreto32;

const ALFABETO: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// 256 bits / 5 bits por símbolo = 51,2 → 52 símbolos (los 4 bits sobrantes van en cero).
const SIMBOLOS: usize = 52;
const GRUPO: usize = 4;

/// Información de HKDF para la clave que envuelve la VK en la hoja de recuperación.
const INFO_ENVOLTURA: &[u8] = b"tn-vault/1/recuperacion";

/// Clave de recuperación. Sin `Clone` ni `Display`; se borra al soltarse.
pub struct ClaveRecuperacion(Secreto32);

impl fmt::Debug for ClaveRecuperacion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClaveRecuperacion(***)")
    }
}

impl ClaveRecuperacion {
    pub(crate) fn nueva() -> Resultado<Self> {
        Ok(Self(Secreto32::aleatorio()?))
    }

    /// Texto para mostrar o imprimir una sola vez: `XXXX-XXXX-...` (13 grupos). Se borra al soltarse.
    pub fn texto(&self) -> Zeroizing<String> {
        let mut fuera = Zeroizing::new(String::with_capacity(SIMBOLOS + SIMBOLOS / GRUPO));
        let mut acum: u32 = 0;
        let mut bits: u32 = 0;
        let mut n = 0usize;
        let mut poner = |idx: u8, fuera: &mut String| {
            if n > 0 && n.is_multiple_of(GRUPO) {
                fuera.push('-');
            }
            fuera.push(char::from(ALFABETO[usize::from(idx & 31)]));
            n += 1;
        };
        for &b in self.0.bytes() {
            acum = (acum << 8) | u32::from(b);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                poner(((acum >> bits) & 31) as u8, &mut fuera);
            }
        }
        if bits > 0 {
            poner(((acum << (5 - bits)) & 31) as u8, &mut fuera);
        }
        fuera
    }

    /// Lee el texto escrito por una persona: ignora espacios y guiones, acepta minúsculas.
    pub fn desde_texto(texto: &str) -> Resultado<Self> {
        let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(32));
        let mut acum: u32 = 0;
        let mut bits: u32 = 0;
        let mut simbolos = 0usize;
        for c in texto.chars() {
            if c.is_whitespace() || c == '-' {
                continue;
            }
            let valor = valor_simbolo(c).ok_or(ErrorBoveda::CodigoInvalido)?;
            simbolos += 1;
            if simbolos > SIMBOLOS {
                return Err(ErrorBoveda::CodigoInvalido);
            }
            acum = ((acum << 5) | u32::from(valor)) & 0x0FFF;
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                bytes.push(((acum >> bits) & 0xFF) as u8);
            }
        }
        // Los bits sobrantes del último símbolo deben ser cero: así una sola representación vale.
        if simbolos != SIMBOLOS || bytes.len() != 32 || (acum & ((1 << bits) - 1)) != 0 {
            return Err(ErrorBoveda::CodigoInvalido);
        }
        Ok(Self(Secreto32::desde_trozo(&bytes)?))
    }

    /// Clave que envuelve la VK: HKDF-SHA256 con información propia. Nunca la clave cruda.
    pub(crate) fn kek_envoltura(&self) -> Resultado<Secreto32> {
        let hk = Hkdf::<Sha256>::new(None, self.0.bytes());
        let mut salida = [0u8; 32];
        hk.expand(INFO_ENVOLTURA, &mut salida)
            .map_err(|_| ErrorBoveda::Interno)?;
        Ok(Secreto32::desde(&mut salida))
    }
}

fn valor_simbolo(c: char) -> Option<u8> {
    let c = match c.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        otro => otro,
    };
    let b = u8::try_from(c).ok()?;
    ALFABETO.iter().position(|&a| a == b).map(|p| p as u8)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ida_y_vuelta_del_texto() {
        let c = ClaveRecuperacion::nueva().unwrap();
        let t = c.texto();
        assert_eq!(t.len(), SIMBOLOS + 12, "52 símbolos y 12 guiones");
        assert!(t.split('-').all(|g| g.len() == 4));
        let d = ClaveRecuperacion::desde_texto(&t).unwrap();
        assert_eq!(c.0.bytes(), d.0.bytes());
    }

    #[test]
    fn tolera_espacios_minusculas_y_confusiones() {
        let c = ClaveRecuperacion::nueva().unwrap();
        let t = c.texto();
        let con_espacios = t.replace('-', " ").to_lowercase();
        let d = ClaveRecuperacion::desde_texto(&format!("  {con_espacios}\n")).unwrap();
        assert_eq!(c.0.bytes(), d.0.bytes());
        let sin_separador = t.replace('-', "");
        let d = ClaveRecuperacion::desde_texto(&sin_separador).unwrap();
        assert_eq!(c.0.bytes(), d.0.bytes());
        // O por 0 e I/L por 1 se leen igual.
        let confundido = t.replace('0', "o").replace('1', "l");
        let d = ClaveRecuperacion::desde_texto(&confundido).unwrap();
        assert_eq!(c.0.bytes(), d.0.bytes());
    }

    #[test]
    fn texto_malo_se_rechaza() {
        let t = ClaveRecuperacion::nueva().unwrap().texto();
        assert!(ClaveRecuperacion::desde_texto("").is_err());
        assert!(ClaveRecuperacion::desde_texto(&t[..t.len() - 1]).is_err()); // corto
        assert!(ClaveRecuperacion::desde_texto(&format!("{}0", t.as_str())).is_err()); // largo
        assert!(ClaveRecuperacion::desde_texto(&t.replacen(&t[..1], "U", 1)).is_err()); // U no existe
        // Bits sobrantes distintos de cero: el último símbolo solo admite múltiplos de 16.
        let mut base: Vec<char> = t.replace('-', "").chars().collect();
        *base.last_mut().unwrap() = '1';
        let s: String = base.into_iter().collect();
        assert!(ClaveRecuperacion::desde_texto(&s).is_err());
    }

    #[test]
    fn alterar_un_simbolo_da_otra_clave() {
        let c = ClaveRecuperacion::nueva().unwrap();
        let t = c.texto();
        let primero = t.chars().next().unwrap();
        let otro = if primero == '2' { '3' } else { '2' };
        let alterado = format!("{otro}{}", &t[1..]);
        let d = ClaveRecuperacion::desde_texto(&alterado).unwrap();
        assert_ne!(c.0.bytes(), d.0.bytes());
    }

    #[test]
    fn la_clave_de_envoltura_no_es_la_clave_cruda() {
        let c = ClaveRecuperacion::nueva().unwrap();
        let k = c.kek_envoltura().unwrap();
        assert_ne!(k.bytes(), c.0.bytes());
        assert_eq!(k.bytes(), c.kek_envoltura().unwrap().bytes());
    }

    #[test]
    fn debug_no_muestra_la_clave() {
        let c = ClaveRecuperacion::nueva().unwrap();
        let t = c.texto();
        let d = format!("{c:?}");
        assert!(d.contains("***") && !d.contains(&t[..4]));
    }
}

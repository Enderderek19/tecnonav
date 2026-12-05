//! Base64 para las passkeys: el protocolo del motor y las exportaciones lo usan para claves e
//! identificadores. Las salidas se borran de la memoria al soltarse.

use zeroize::Zeroizing;

const ALFABETO: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 estándar con relleno.
pub fn codificar(datos: &[u8]) -> Zeroizing<String> {
    // Capacidad exacta: sin reasignaciones que dejen copias sueltas en memoria.
    let mut salida = Zeroizing::new(String::with_capacity(datos.len().div_ceil(3) * 4));
    for trozo in datos.chunks(3) {
        let mut n = u32::from(trozo[0]) << 16;
        n |= trozo.get(1).map_or(0, |b| u32::from(*b) << 8);
        n |= trozo.get(2).map_or(0, |b| u32::from(*b));
        for i in 0..4u32 {
            let c = if i as usize <= trozo.len() {
                char::from(ALFABETO[(n >> (18 - 6 * i) & 0x3F) as usize])
            } else {
                '='
            };
            salida.push(c);
        }
    }
    salida
}

fn valor(c: u8) -> Option<u32> {
    Some(u32::from(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => return None,
    }))
}

/// Lee base64 estándar o el de direcciones, con o sin relleno. `None` si trae otra cosa.
pub fn decodificar(texto: &str) -> Option<Zeroizing<Vec<u8>>> {
    let limpio = texto.trim_end_matches('=').as_bytes();
    if texto.len() - limpio.len() > 2 || limpio.len() % 4 == 1 {
        return None;
    }
    let mut salida = Zeroizing::new(Vec::with_capacity(limpio.len() * 3 / 4 + 3));
    for trozo in limpio.chunks(4) {
        let mut n = 0u32;
        for (i, c) in trozo.iter().enumerate() {
            n |= valor(*c)? << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        let utiles = trozo.len() - 1;
        salida.extend_from_slice(&bytes[1..=utiles]);
        // Los bits que sobran del último trozo deben ser cero.
        if bytes[utiles + 1..].iter().any(|b| *b != 0) {
            return None;
        }
    }
    Some(salida)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        for (claro, texto) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(codificar(claro.as_bytes()).as_str(), texto);
            assert_eq!(&*decodificar(texto).unwrap(), claro.as_bytes());
            assert_eq!(
                &*decodificar(texto.trim_end_matches('=')).unwrap(),
                claro.as_bytes()
            );
        }
        let todos: Vec<u8> = (0..=255).collect();
        let texto = codificar(&todos);
        assert_eq!(&*decodificar(&texto).unwrap(), &todos);
        let direccion = texto.replace('+', "-").replace('/', "_");
        assert_eq!(&*decodificar(&direccion).unwrap(), &todos);
    }

    #[test]
    fn lo_que_no_es_base64_no_entra() {
        for malo in [
            "Z", "Zg=a", "Zm 9v", "Zm9v\n", "Zh==", "Zg===", "ñ", "Zm9vY",
        ] {
            assert!(decodificar(malo).is_none(), "{malo}");
        }
    }
}

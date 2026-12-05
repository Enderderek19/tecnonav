//! Lee la passkey que viene dentro de una exportación de Proton Pass.
//!
//! El contenido es MessagePack: un sobre `{c: bytes, v: 1}` y, dentro de `c`, un mapa con la clave
//! COSE (`key`), el identificador (`cid`), el sitio (`rid`), la cuenta (`uhd`, `un`, `udn`). El
//! lector es propio y mínimo: recorre los bytes sin armar un árbol, para no dejar copias de la
//! clave, y todo lo que no reconoce lo salta. Es contenido de otro programa: cualquier
//! irregularidad devuelve error sin detalle. Solo entran claves P-256 y Ed25519.

use zeroize::Zeroizing;

use crate::error::{ErrorBoveda, Resultado};
use crate::passkey::{Contador, DatosPasskey, Passkey, pkcs8_ed25519, pkcs8_p256};

/// Tope del contenido de una passkey en la exportación.
const TOPE: usize = 64 * 1024;
const HONDURA: u32 = 16;
/// Versión del sobre que se entiende.
const VERSION_SOBRE: i64 = 1;

// Etiquetas COSE.
const CURVA: i64 = -1;
const X: i64 = -2;
const Y: i64 = -3;
const D: i64 = -4;
const CURVA_P256: i64 = 1;
const CURVA_ED25519: i64 = 6;

fn mala() -> ErrorBoveda {
    ErrorBoveda::CredencialInvalida
}

/// Arma la passkey del contenido ya decodificado. `creada`: segundos desde 1970.
pub fn leer(contenido: &[u8], creada: u64) -> Resultado<Passkey> {
    if contenido.len() > TOPE {
        return Err(mala());
    }
    let mut sobre = Lector::nuevo(contenido);
    let (mut dentro, mut version) = (None, None);
    sobre.mapa(|lector, clave| {
        match clave {
            "c" => dentro = Some(lector.bytes()?),
            "v" => version = Some(lector.entero()?),
            _ => lector.saltar(0)?,
        }
        Ok(())
    })?;
    sobre.fin()?;
    if version != Some(VERSION_SOBRE) {
        return Err(mala());
    }
    leer_dentro(&dentro.ok_or_else(mala)?, creada)
}

#[derive(Default)]
struct Cose {
    curva: Option<i64>,
    x: Option<Zeroizing<Vec<u8>>>,
    y: Option<Zeroizing<Vec<u8>>>,
    d: Option<Zeroizing<Vec<u8>>>,
}

fn leer_dentro(contenido: &[u8], creada: u64) -> Resultado<Passkey> {
    let mut lector = Lector::nuevo(contenido);
    let mut cose = Cose::default();
    let (mut id, mut rp_id, mut usuario_id) = (None, None, None);
    let mut usuario = Zeroizing::new(String::new());
    let mut nombre = Zeroizing::new(String::new());
    lector.mapa(|lector, clave| {
        match clave {
            "key" => leer_clave(lector, &mut cose)?,
            "cid" => id = Some(lector.bytes()?),
            "rid" => rp_id = Some(lector.texto()?.to_owned()),
            "uhd" => usuario_id = lector.bytes_opcionales()?,
            "un" => usuario = Zeroizing::new(lector.texto_opcional()?.to_owned()),
            "udn" => nombre = Zeroizing::new(lector.texto_opcional()?.to_owned()),
            _ => lector.saltar(0)?,
        }
        Ok(())
    })?;
    lector.fin()?;
    let d = exacto(&cose.d)?;
    let clave = match cose.curva {
        Some(CURVA_P256) => pkcs8_p256(&d, &*exacto(&cose.x)?, &*exacto(&cose.y)?),
        Some(CURVA_ED25519) => pkcs8_ed25519(&d),
        _ => return Err(mala()),
    };
    Passkey::nueva(&DatosPasskey {
        rp_id: &rp_id.ok_or_else(mala)?,
        id: &id.ok_or_else(mala)?,
        usuario_id: usuario_id.as_deref().map_or(&[], Vec::as_slice),
        usuario: &usuario,
        nombre: &nombre,
        clave: &clave,
        contador: Contador::Cero,
        creada,
    })
}

fn exacto(valor: &Option<Zeroizing<Vec<u8>>>) -> Resultado<Zeroizing<[u8; 32]>> {
    let mut fuera = Zeroizing::new([0u8; 32]);
    let valor = valor.as_ref().filter(|v| v.len() == 32).ok_or_else(mala)?;
    fuera.copy_from_slice(valor);
    Ok(fuera)
}

/// La clave COSE: de ella solo interesa `par`, la lista de parejas (etiqueta, valor).
fn leer_clave(lector: &mut Lector<'_>, cose: &mut Cose) -> Resultado<()> {
    lector.mapa(|lector, clave| {
        if clave != "par" {
            return lector.saltar(0);
        }
        for _ in 0..lector.lista()? {
            if lector.lista()? != 2 {
                return Err(mala());
            }
            match leer_valor(lector)? {
                Valor::Entero(etiqueta) => match (etiqueta, leer_valor(lector)?) {
                    (CURVA, Valor::Entero(curva)) => cose.curva = Some(curva),
                    (X, Valor::Bytes(b)) => cose.x = Some(b),
                    (Y, Valor::Bytes(b)) => cose.y = Some(b),
                    (D, Valor::Bytes(b)) => cose.d = Some(b),
                    _ => {}
                },
                _ => {
                    leer_valor(lector)?;
                }
            }
        }
        Ok(())
    })
}

enum Valor {
    Entero(i64),
    Bytes(Zeroizing<Vec<u8>>),
    Otro,
}

/// Un valor `{t: tipo, c: contenido}`. El tipo se deduce del contenido.
fn leer_valor(lector: &mut Lector<'_>) -> Resultado<Valor> {
    let mut valor = Valor::Otro;
    lector.mapa(|lector, clave| {
        if clave != "c" {
            return lector.saltar(0);
        }
        valor = match lector.mirar()? {
            0x00..=0x7F | 0xCC..=0xD3 | 0xE0..=0xFF => Valor::Entero(lector.entero()?),
            0x90..=0x9F | 0xC4..=0xC6 | 0xDC | 0xDD => Valor::Bytes(lector.bytes()?),
            _ => {
                lector.saltar(0)?;
                Valor::Otro
            }
        };
        Ok(())
    })?;
    Ok(valor)
}

/// Lector de MessagePack sobre los bytes, sin copiarlos.
struct Lector<'a> {
    resto: &'a [u8],
}

impl<'a> Lector<'a> {
    fn nuevo(resto: &'a [u8]) -> Self {
        Self { resto }
    }

    fn mirar(&self) -> Resultado<u8> {
        self.resto.first().copied().ok_or_else(mala)
    }

    fn tomar(&mut self, n: usize) -> Resultado<&'a [u8]> {
        let (antes, despues) = self.resto.split_at_checked(n).ok_or_else(mala)?;
        self.resto = despues;
        Ok(antes)
    }

    fn byte(&mut self) -> Resultado<u8> {
        Ok(self.tomar(1)?[0])
    }

    /// Entero sin signo de `n` bytes.
    fn sin_signo(&mut self, n: usize) -> Resultado<u64> {
        Ok(self
            .tomar(n)?
            .iter()
            .fold(0, |total, b| total << 8 | u64::from(*b)))
    }

    /// Largo de `n` bytes, que nunca pasa de lo que queda por leer.
    fn largo(&mut self, n: usize) -> Resultado<usize> {
        let largo = usize::try_from(self.sin_signo(n)?).map_err(|_| mala())?;
        if largo > self.resto.len() {
            return Err(mala());
        }
        Ok(largo)
    }

    fn fin(&self) -> Resultado<()> {
        if self.resto.is_empty() {
            Ok(())
        } else {
            Err(mala())
        }
    }

    fn entero(&mut self) -> Resultado<i64> {
        let marca = self.byte()?;
        let con_signo = |v: u64, bits: u32| (v << (64 - bits)).cast_signed() >> (64 - bits);
        match marca {
            0x00..=0x7F => Ok(i64::from(marca)),
            0xE0..=0xFF => Ok(i64::from(marca.cast_signed())),
            0xCC => Ok(i64::try_from(self.sin_signo(1)?).map_err(|_| mala())?),
            0xCD => Ok(i64::try_from(self.sin_signo(2)?).map_err(|_| mala())?),
            0xCE => Ok(i64::try_from(self.sin_signo(4)?).map_err(|_| mala())?),
            0xCF => i64::try_from(self.sin_signo(8)?).map_err(|_| mala()),
            0xD0 => Ok(con_signo(self.sin_signo(1)?, 8)),
            0xD1 => Ok(con_signo(self.sin_signo(2)?, 16)),
            0xD2 => Ok(con_signo(self.sin_signo(4)?, 32)),
            0xD3 => Ok(con_signo(self.sin_signo(8)?, 64)),
            _ => Err(mala()),
        }
    }

    fn texto(&mut self) -> Resultado<&'a str> {
        let largo = match self.byte()? {
            m @ 0xA0..=0xBF => usize::from(m & 0x1F),
            0xD9 => self.largo(1)?,
            0xDA => self.largo(2)?,
            0xDB => self.largo(4)?,
            _ => return Err(mala()),
        };
        std::str::from_utf8(self.tomar(largo)?).map_err(|_| mala())
    }

    /// Texto, o vacío si es nulo.
    fn texto_opcional(&mut self) -> Resultado<&'a str> {
        if self.mirar()? == 0xC0 {
            self.byte()?;
            return Ok("");
        }
        self.texto()
    }

    /// Bytes: binarios, o una lista de números de 0 a 255 (así los escribe `serde`).
    fn bytes(&mut self) -> Resultado<Zeroizing<Vec<u8>>> {
        let n = match self.mirar()? {
            0xC4..=0xC6 => {
                let ancho = 1usize << (self.byte()? - 0xC4);
                let largo = self.largo(ancho)?;
                return Ok(Zeroizing::new(self.tomar(largo)?.to_vec()));
            }
            _ => self.lista()?,
        };
        // Capacidad exacta: sin reasignaciones que dejen copias sueltas en memoria.
        let mut fuera = Zeroizing::new(Vec::with_capacity(n));
        for _ in 0..n {
            fuera.push(u8::try_from(self.entero()?).map_err(|_| mala())?);
        }
        Ok(fuera)
    }

    fn bytes_opcionales(&mut self) -> Resultado<Option<Zeroizing<Vec<u8>>>> {
        if self.mirar()? == 0xC0 {
            self.byte()?;
            return Ok(None);
        }
        self.bytes().map(Some)
    }

    /// Cuántos elementos trae la lista que sigue.
    fn lista(&mut self) -> Resultado<usize> {
        match self.byte()? {
            m @ 0x90..=0x9F => {
                let n = usize::from(m & 0x0F);
                if n > self.resto.len() {
                    return Err(mala());
                }
                Ok(n)
            }
            0xDC => self.largo(2),
            0xDD => self.largo(4),
            _ => Err(mala()),
        }
    }

    /// Recorre un mapa de claves de texto.
    fn mapa(
        &mut self,
        mut entrada: impl FnMut(&mut Self, &'a str) -> Resultado<()>,
    ) -> Resultado<()> {
        let n = match self.byte()? {
            m @ 0x80..=0x8F => usize::from(m & 0x0F),
            0xDE => self.largo(2)?,
            0xDF => self.largo(4)?,
            _ => return Err(mala()),
        };
        for _ in 0..n {
            let clave = self.texto()?;
            entrada(self, clave)?;
        }
        Ok(())
    }

    /// Salta un valor entero, con lo que lleve dentro.
    fn saltar(&mut self, hondura: u32) -> Resultado<()> {
        if hondura > HONDURA {
            return Err(mala());
        }
        let marca = self.mirar()?;
        match marca {
            0x00..=0x7F | 0xC0 | 0xC2 | 0xC3 | 0xE0..=0xFF => {
                self.byte()?;
            }
            0xA0..=0xBF | 0xD9..=0xDB => {
                self.texto()?;
            }
            0xC4..=0xC6 => {
                self.byte()?;
                let largo = self.largo(1usize << (marca - 0xC4))?;
                self.tomar(largo)?;
            }
            0xCC..=0xCF => {
                self.tomar(1 + (1usize << (marca - 0xCC)))?;
            }
            0xD0..=0xD3 => {
                self.tomar(1 + (1usize << (marca - 0xD0)))?;
            }
            0xCA => {
                self.tomar(5)?;
            }
            0xCB => {
                self.tomar(9)?;
            }
            0x90..=0x9F | 0xDC | 0xDD => {
                for _ in 0..self.lista()? {
                    self.saltar(hondura + 1)?;
                }
            }
            0x80..=0x8F | 0xDE | 0xDF => {
                self.mapa(|lector, _| lector.saltar(hondura + 1))?;
            }
            // Extensiones: no las usa este formato.
            _ => return Err(mala()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Escritor mínimo, solo para armar los casos.
    fn texto(v: &mut Vec<u8>, t: &str) {
        assert!(t.len() < 256);
        v.extend_from_slice(&[0xD9, u8::try_from(t.len()).unwrap()]);
        v.extend_from_slice(t.as_bytes());
    }

    fn numeros(v: &mut Vec<u8>, bytes: &[u8]) {
        v.push(0xDC);
        v.extend_from_slice(&u16::try_from(bytes.len()).unwrap().to_be_bytes());
        for b in bytes {
            if *b > 0x7F {
                v.push(0xCC);
            }
            v.push(*b);
        }
    }

    fn pareja(v: &mut Vec<u8>, etiqueta: i8, valor: &dyn Fn(&mut Vec<u8>)) {
        v.push(0x92);
        v.push(0x82);
        texto(v, "t");
        texto(v, "int");
        texto(v, "c");
        v.push(etiqueta.cast_unsigned());
        v.push(0x82);
        texto(v, "t");
        texto(v, "x");
        texto(v, "c");
        valor(v);
    }

    fn clave_cose(curva: u8, y: bool) -> Vec<u8> {
        let mut v = vec![0x83];
        texto(&mut v, "kty");
        v.push(0x82);
        texto(&mut v, "t");
        texto(&mut v, "assign");
        texto(&mut v, "c");
        texto(&mut v, "EC2");
        texto(&mut v, "kid");
        numeros(&mut v, &[]);
        texto(&mut v, "par");
        v.push(0x94);
        pareja(&mut v, -1, &|v| v.push(curva));
        pareja(&mut v, -2, &|v| numeros(v, &[0xAA; 32]));
        if y {
            pareja(&mut v, -3, &|v| numeros(v, &[0xBB; 32]));
        } else {
            pareja(&mut v, -3, &|v| v.push(0xC3));
        }
        pareja(&mut v, -4, &|v| numeros(v, &[0x05; 32]));
        v
    }

    fn contenido(clave: &[u8], rp_id: &str) -> Vec<u8> {
        let mut v = vec![0x88];
        texto(&mut v, "key");
        v.extend_from_slice(clave);
        texto(&mut v, "cid");
        numeros(&mut v, &[9; 16]);
        texto(&mut v, "rid");
        texto(&mut v, rp_id);
        texto(&mut v, "uhd");
        numeros(&mut v, &[1, 200, 3]);
        texto(&mut v, "cnt");
        v.push(0xC0);
        texto(&mut v, "ext");
        v.extend_from_slice(&[0x81]);
        texto(&mut v, "hmac");
        v.push(0xC0);
        texto(&mut v, "udn");
        texto(&mut v, "Ana Prueba");
        texto(&mut v, "un");
        texto(&mut v, "ana@ejemplo.test");
        v
    }

    fn sobre(dentro: &[u8], version: u8) -> Vec<u8> {
        let mut v = vec![0x82];
        texto(&mut v, "c");
        numeros(&mut v, dentro);
        texto(&mut v, "v");
        v.push(version);
        v
    }

    #[test]
    fn lee_una_clave_p256() {
        let p = leer(
            &sobre(&contenido(&clave_cose(1, true), "ejemplo.test"), 1),
            5,
        )
        .unwrap();
        assert_eq!(p.rp_id(), "ejemplo.test");
        assert_eq!(p.id(), &[9; 16]);
        assert_eq!(p.usuario_id(), &[1, 200, 3]);
        assert_eq!(
            (p.usuario(), p.nombre()),
            ("ana@ejemplo.test", "Ana Prueba")
        );
        assert_eq!(
            p.clave(),
            pkcs8_p256(&[5; 32], &[0xAA; 32], &[0xBB; 32]).as_slice()
        );
        assert_eq!(p.contador_de_carga(7), -1);
        assert_eq!(p.creada(), 5);
    }

    #[test]
    fn lee_una_clave_ed25519_y_el_sobre_binario() {
        let dentro = contenido(&clave_cose(6, false), "ejemplo.test");
        let mut v = vec![0x82];
        texto(&mut v, "v");
        v.push(1);
        texto(&mut v, "c");
        v.push(0xC5);
        v.extend_from_slice(&u16::try_from(dentro.len()).unwrap().to_be_bytes());
        v.extend_from_slice(&dentro);
        let p = leer(&v, 0).unwrap();
        assert_eq!(p.clave(), pkcs8_ed25519(&[5; 32]).as_slice());
    }

    #[test]
    fn lo_que_no_se_entiende_se_rechaza_sin_caerse() {
        let buena = sobre(&contenido(&clave_cose(1, true), "ejemplo.test"), 1);
        for n in 0..buena.len() {
            assert!(leer(&buena[..n], 0).is_err(), "{n}");
        }
        let mut mas = buena.clone();
        mas.push(0);
        assert!(leer(&mas, 0).is_err());
        // Cada byte cambiado: nunca entra en pánico.
        for i in 0..buena.len() {
            for cambio in [0x00, 0x7F, 0x80, 0xC1, 0xDD, 0xDF, 0xFF] {
                let mut otra = buena.clone();
                otra[i] = cambio;
                let _ = leer(&otra, 0);
            }
        }
        let caso = |clave: &[u8], rp, version| leer(&sobre(&contenido(clave, rp), version), 0);
        assert!(caso(&clave_cose(1, true), "ejemplo.test", 2).is_err());
        assert!(caso(&clave_cose(1, false), "ejemplo.test", 1).is_err());
        assert!(caso(&clave_cose(2, true), "ejemplo.test", 1).is_err());
        assert!(caso(&clave_cose(1, true), "com", 1).is_err());
        // Anidado sin fin.
        let mut hondo = vec![0x81];
        texto(&mut hondo, "z");
        hondo.extend(std::iter::repeat_n(0x91, 5000));
        assert!(leer(&hondo, 0).is_err());
        assert!(leer(&[], 0).is_err());
    }
}

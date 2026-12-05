//! PIN de la bóveda: un atajo para volver a abrirla sin escribir la clave maestra.
//!
//! El PIN nunca abre la bóveda por sí solo. En disco solo queda su clave derivada **sellada con la
//! VK**: sin haber abierto antes con la clave maestra (o la hoja) no hay nada que probar. Al abrir
//! con la maestra se arma en memoria un [`AtajoPin`]: la VK envuelta con la clave del PIN. Al
//! bloquearse por inactividad se suelta la VK y queda solo ese atajo, que muere con el programa,
//! al cerrar la bóveda del todo o tras varios PIN equivocados (eso lo lleva `tn-app`).
//!
//! Riesgo aceptado: quien lea la memoria del proceso con la bóveda en pausa puede probar PIN contra
//! el atajo. Cada prueba cuesta un argon2id completo, y por eso el PIN pide seis caracteres.

use std::fmt;

use zeroize::Zeroizing;

use crate::boveda::{AJUSTE_REAL, Ajuste, Boveda, abrir_vk, desde_vk};
use crate::error::{ErrorBoveda, Resultado};
use crate::kdf::{ParametrosKdf, SAL_LEN, TOPES, Topes, derivar_kek, sal_nueva};
use crate::secret::Secreto32;
use crate::sello::{aad, abrir, sellar};

/// Largo mínimo del PIN, en caracteres.
pub const PIN_MINIMO: usize = 6;
/// Largo máximo del PIN, en caracteres.
pub const PIN_MAXIMO: usize = 64;

const AAD_PIN: &[u8] = b"tn-vault/1/pin";
const AAD_VK_PIN: &[u8] = b"tn-vault/1/vk-pin";
/// sal ‖ m_kib ‖ t ‖ p ‖ clave.
const LARGO: usize = SAL_LEN + 12 + 32;

/// La VK envuelta con la clave del PIN. Vive solo en memoria; sin el PIN no dice nada.
#[derive(Clone, PartialEq, Eq)]
pub struct AtajoPin {
    sal: [u8; SAL_LEN],
    kdf: ParametrosKdf,
    vk_envuelta: Vec<u8>,
}

impl fmt::Debug for AtajoPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AtajoPin(***)")
    }
}

/// ¿Sirve como PIN? Entre 6 y 64 caracteres, sin caracteres de control, y nada que se adivine a la
/// primera: todos iguales o en fila (`123456`, `654321`, `abcdef`).
pub fn exigir_pin(pin: &str) -> Resultado<()> {
    let letras = Zeroizing::new(pin.chars().map(u32::from).collect::<Vec<u32>>());
    let largo_ok = (PIN_MINIMO..=PIN_MAXIMO).contains(&letras.len());
    if !largo_ok || pin.chars().any(char::is_control) {
        return Err(ErrorBoveda::PinInvalido);
    }
    let paso = |i: usize| i64::from(letras[i + 1]) - i64::from(letras[i]);
    let primero = paso(0);
    let en_fila = primero.abs() <= 1 && (1..letras.len() - 1).all(|i| paso(i) == primero);
    if en_fila {
        return Err(ErrorBoveda::PinInvalido);
    }
    Ok(())
}

impl Boveda {
    /// Pone un PIN. Devuelve lo que se guarda en disco (sellado con la VK) y el atajo en memoria.
    pub fn poner_pin(&self, pin: &str) -> Resultado<(Vec<u8>, AtajoPin)> {
        self.poner_pin_con(pin, &AJUSTE_REAL)
    }

    pub(crate) fn poner_pin_con(
        &self,
        pin: &str,
        ajuste: &Ajuste,
    ) -> Resultado<(Vec<u8>, AtajoPin)> {
        exigir_pin(pin)?;
        let sal = sal_nueva()?;
        let clave = derivar_kek(pin, &sal, &ajuste.params, &ajuste.topes)?;
        self.guardar_pin(&sal, &ajuste.params, &clave)
    }

    fn guardar_pin(
        &self,
        sal: &[u8; SAL_LEN],
        kdf: &ParametrosKdf,
        clave: &Secreto32,
    ) -> Resultado<(Vec<u8>, AtajoPin)> {
        let mut claro = Zeroizing::new(Vec::with_capacity(LARGO));
        claro.extend_from_slice(sal);
        claro.extend_from_slice(&kdf.m_kib.to_be_bytes());
        claro.extend_from_slice(&kdf.t.to_be_bytes());
        claro.extend_from_slice(&kdf.p.to_be_bytes());
        claro.extend_from_slice(clave.bytes());
        let sellado = sellar(self.vk(), &aad(AAD_PIN, None), &claro)?;
        Ok((sellado, self.atajo(*sal, *kdf, clave)?))
    }

    fn atajo(
        &self,
        sal: [u8; SAL_LEN],
        kdf: ParametrosKdf,
        clave: &Secreto32,
    ) -> Resultado<AtajoPin> {
        Ok(AtajoPin {
            sal,
            kdf,
            vk_envuelta: sellar(clave, &aad(AAD_VK_PIN, None), self.vk().bytes())?,
        })
    }

    fn leer_pin(&self, sellado: &[u8]) -> Resultado<([u8; SAL_LEN], ParametrosKdf, Secreto32)> {
        let claro = abrir(self.vk(), &aad(AAD_PIN, None), sellado)?;
        let bytes = claro.como_bytes();
        if bytes.len() != LARGO {
            return Err(ErrorBoveda::Autenticacion);
        }
        let (sal, resto) = bytes.split_at(SAL_LEN);
        let sal: [u8; SAL_LEN] = sal.try_into().map_err(|_| ErrorBoveda::Autenticacion)?;
        let numero = |i: usize| {
            let mut b = [0u8; 4];
            b.copy_from_slice(&resto[i * 4..i * 4 + 4]);
            u32::from_be_bytes(b)
        };
        let kdf = ParametrosKdf {
            m_kib: numero(0),
            t: numero(1),
            p: numero(2),
        };
        Ok((sal, kdf, Secreto32::desde_trozo(&resto[12..])?))
    }

    /// Atajo en memoria a partir de lo guardado. Falla si no es de esta bóveda.
    pub fn atajo_de_pin(&self, sellado: &[u8]) -> Resultado<AtajoPin> {
        let (sal, kdf, clave) = self.leer_pin(sellado)?;
        self.atajo(sal, kdf, &clave)
    }

    /// El mismo PIN para una bóveda con la VK recién rotada. `self` es la de antes.
    pub fn pasar_pin(&self, sellado: &[u8], nueva: &Boveda) -> Resultado<(Vec<u8>, AtajoPin)> {
        let (sal, kdf, clave) = self.leer_pin(sellado)?;
        nueva.guardar_pin(&sal, &kdf, &clave)
    }

    /// Vuelve a abrir la bóveda con el PIN. Un PIN equivocado es `ClaveIncorrecta`.
    pub fn abrir_con_pin(pin: &str, atajo: &AtajoPin) -> Resultado<Boveda> {
        Self::abrir_con_pin_en(pin, atajo, &TOPES)
    }

    pub(crate) fn abrir_con_pin_en(
        pin: &str,
        atajo: &AtajoPin,
        topes: &Topes,
    ) -> Resultado<Boveda> {
        let clave = derivar_kek(pin, &atajo.sal, &atajo.kdf, topes)?;
        desde_vk(abrir_vk(&clave, AAD_VK_PIN, &atajo.vk_envuelta)?)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::kdf::pruebas_comunes::{PARAMS_PRUEBA, TOPES_PRUEBA};

    const AJUSTE: Ajuste = Ajuste {
        params: PARAMS_PRUEBA,
        topes: TOPES_PRUEBA,
    };
    const MAESTRA: &str = "frase de prueba larga";
    const PIN: &str = "482913";

    fn nueva() -> Boveda {
        Boveda::crear_con(MAESTRA, false, &AJUSTE).unwrap().0
    }

    #[test]
    fn el_pin_vuelve_a_abrir_la_misma_boveda() {
        let b = nueva();
        let e = b.cifrar_elemento(4, b"secreto").unwrap();
        let (_, atajo) = b.poner_pin_con(PIN, &AJUSTE).unwrap();
        drop(b);
        let otra = Boveda::abrir_con_pin_en(PIN, &atajo, &TOPES_PRUEBA).unwrap();
        assert_eq!(
            otra.descifrar_elemento(4, &e).unwrap().como_bytes(),
            b"secreto"
        );
        for malo in ["482914", "48291", "", "4829130"] {
            assert_eq!(
                Boveda::abrir_con_pin_en(malo, &atajo, &TOPES_PRUEBA).unwrap_err(),
                ErrorBoveda::ClaveIncorrecta,
                "{malo}"
            );
        }
    }

    #[test]
    fn lo_guardado_solo_lo_lee_la_boveda_abierta() {
        let b = nueva();
        let (sellado, atajo) = b.poner_pin_con(PIN, &AJUSTE).unwrap();
        // Ni el PIN ni su clave derivada están en claro.
        assert!(!sellado.windows(PIN.len()).any(|w| w == PIN.as_bytes()));
        let de_nuevo = b.atajo_de_pin(&sellado).unwrap();
        assert!(Boveda::abrir_con_pin_en(PIN, &de_nuevo, &TOPES_PRUEBA).is_ok());
        assert_ne!(de_nuevo, atajo, "nonce nuevo en cada atajo");
        // De otra bóveda, alterado o cortado: no.
        assert!(nueva().atajo_de_pin(&sellado).is_err());
        let mut malo = sellado.clone();
        *malo.last_mut().unwrap() ^= 1;
        assert!(b.atajo_de_pin(&malo).is_err());
        assert!(b.atajo_de_pin(&sellado[..20]).is_err());
        assert!(b.atajo_de_pin(b"").is_err());
        // Un sello de la bóveda con otro uso no pasa por PIN.
        let ajeno = sellar(b.vk(), &aad(b"tn-vault/1/vk", None), &[0u8; LARGO]).unwrap();
        assert!(b.atajo_de_pin(&ajeno).is_err());
    }

    #[test]
    fn el_pin_sobrevive_a_la_rotacion() {
        let b = nueva();
        let (sellado, viejo) = b.poner_pin_con(PIN, &AJUSTE).unwrap();
        let r = b
            .rotar_clave_con("otra frase de prueba larga", &[], &AJUSTE)
            .unwrap();
        assert!(r.boveda.atajo_de_pin(&sellado).is_err());
        let (guardado, atajo) = b.pasar_pin(&sellado, &r.boveda).unwrap();
        let e = r.boveda.cifrar_elemento(1, b"x").unwrap();
        let con = |a: &AtajoPin| Boveda::abrir_con_pin_en(PIN, a, &TOPES_PRUEBA).unwrap();
        assert!(con(&atajo).descifrar_elemento(1, &e).is_ok());
        assert!(con(&viejo).descifrar_elemento(1, &e).is_err());
        assert!(r.boveda.atajo_de_pin(&guardado).is_ok());
    }

    #[test]
    fn pin_facil_o_corto_no_sirve() {
        for malo in [
            "", "12345", "111111", "123456", "654321", "abcdef", "fedcba", "0000000", "12345\n",
        ] {
            assert_eq!(
                exigir_pin(malo).unwrap_err(),
                ErrorBoveda::PinInvalido,
                "{malo:?}"
            );
        }
        assert!(exigir_pin(&"aB".repeat(33)).is_err());
        for bueno in ["482913", "112233", "perro azul", "ñandú9", "135791"] {
            assert!(exigir_pin(bueno).is_ok(), "{bueno}");
        }
    }

    #[test]
    fn parametros_fuera_de_topes_no_se_usan() {
        let b = nueva();
        let (_, mut atajo) = b.poner_pin_con(PIN, &AJUSTE).unwrap();
        atajo.kdf.m_kib = u32::MAX;
        assert_eq!(
            Boveda::abrir_con_pin_en(PIN, &atajo, &TOPES_PRUEBA).unwrap_err(),
            ErrorBoveda::ParametrosFueraDeRango
        );
    }

    #[test]
    fn debug_no_muestra_nada() {
        let (_, atajo) = nueva().poner_pin_con(PIN, &AJUSTE).unwrap();
        assert_eq!(format!("{atajo:?}"), "AtajoPin(***)");
    }
}

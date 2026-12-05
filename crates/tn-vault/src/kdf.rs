//! Derivación de la clave de envoltura (KEK) desde la clave maestra con argon2id.
//!
//! Los parámetros se guardan junto a la bóveda y, como la base se puede editar a mano, al leerlos
//! se exige que estén entre un mínimo y un máximo: por debajo, la derivación sería débil; por
//! encima, congelaría un equipo de 8 GB.

use argon2::{Algorithm, Argon2, Params, Version};

use crate::error::{ErrorBoveda, Resultado};
use crate::secret::Secreto32;

/// Largo de la sal de argon2id.
pub const SAL_LEN: usize = 16;
/// Largo mínimo de la clave maestra, en caracteres Unicode (no bytes).
pub const MAESTRA_MINIMO: usize = 12;

/// Parámetros de argon2id guardados con la bóveda. `m` va en KiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParametrosKdf {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

/// Parámetros con los que se crean bóvedas nuevas: 64 MiB, 3 pasadas, 1 hilo.
pub const PARAMETROS_ACTUALES: ParametrosKdf = ParametrosKdf {
    m_kib: 64 * 1024,
    t: 3,
    p: 1,
};

/// Mínimo y máximo aceptados al leer parámetros guardados.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Topes {
    pub min: ParametrosKdf,
    pub max: ParametrosKdf,
}

/// Mínimo: el piso de OWASP (19 MiB, 2 pasadas). Máximo: 256 MiB, 10 pasadas, 4 hilos.
pub(crate) const TOPES: Topes = Topes {
    min: ParametrosKdf {
        m_kib: 19 * 1024,
        t: 2,
        p: 1,
    },
    max: ParametrosKdf {
        m_kib: 256 * 1024,
        t: 10,
        p: 4,
    },
};

impl ParametrosKdf {
    /// Rechaza parámetros fuera de los topes vigentes.
    pub fn comprobar(&self) -> Resultado<()> {
        self.comprobar_en(&TOPES)
    }

    pub(crate) fn comprobar_en(&self, topes: &Topes) -> Resultado<()> {
        let ok = (topes.min.m_kib..=topes.max.m_kib).contains(&self.m_kib)
            && (topes.min.t..=topes.max.t).contains(&self.t)
            && (topes.min.p..=topes.max.p).contains(&self.p);
        if ok {
            Ok(())
        } else {
            Err(ErrorBoveda::ParametrosFueraDeRango)
        }
    }

    /// Verdadero si están por debajo de los de bóvedas nuevas: conviene re-derivar al desbloquear.
    pub fn necesita_mejora(&self) -> bool {
        self.m_kib < PARAMETROS_ACTUALES.m_kib
            || self.t < PARAMETROS_ACTUALES.t
            || self.p < PARAMETROS_ACTUALES.p
    }
}

/// Exige el largo mínimo de una clave maestra nueva (cuenta caracteres, no bytes).
pub(crate) fn exigir_largo(maestra: &str) -> Resultado<()> {
    if maestra.chars().count() < MAESTRA_MINIMO {
        Err(ErrorBoveda::MaestraCorta {
            minimo: MAESTRA_MINIMO,
        })
    } else {
        Ok(())
    }
}

/// Sal nueva al azar.
pub(crate) fn sal_nueva() -> Resultado<[u8; SAL_LEN]> {
    let mut s = [0u8; SAL_LEN];
    getrandom::fill(&mut s).map_err(|_| ErrorBoveda::Azar)?;
    Ok(s)
}

/// argon2id(maestra, sal) → KEK de 32 bytes. Valida los parámetros contra `topes` antes de gastar memoria.
pub(crate) fn derivar_kek(
    maestra: &str,
    sal: &[u8; SAL_LEN],
    params: &ParametrosKdf,
    topes: &Topes,
) -> Resultado<Secreto32> {
    params.comprobar_en(topes)?;
    let p = Params::new(params.m_kib, params.t, params.p, Some(32))
        .map_err(|_| ErrorBoveda::ParametrosFueraDeRango)?;
    let mut salida = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p)
        .hash_password_into(maestra.as_bytes(), sal, &mut salida)
        .map_err(|_| ErrorBoveda::Interno)?;
    Ok(Secreto32::desde(&mut salida))
}

#[cfg(test)]
pub(crate) mod pruebas_comunes {
    use super::*;

    /// Parámetros diminutos solo para pruebas rápidas; nunca salen de `cfg(test)`.
    pub const PARAMS_PRUEBA: ParametrosKdf = ParametrosKdf {
        m_kib: 64,
        t: 1,
        p: 1,
    };
    pub const TOPES_PRUEBA: Topes = Topes {
        min: ParametrosKdf {
            m_kib: 8,
            t: 1,
            p: 1,
        },
        max: ParametrosKdf {
            m_kib: 1024,
            t: 4,
            p: 2,
        },
    };
}

#[cfg(test)]
mod pruebas {
    use super::pruebas_comunes::*;
    use super::*;

    #[test]
    fn largo_cuenta_caracteres_y_no_bytes() {
        assert_eq!(
            exigir_largo("corta"),
            Err(ErrorBoveda::MaestraCorta { minimo: 12 })
        );
        // 11 caracteres de 2 bytes = 22 bytes, pero solo 11 caracteres.
        assert!(exigir_largo(&"ñ".repeat(11)).is_err());
        assert!(exigir_largo(&"ñ".repeat(12)).is_ok());
        assert!(exigir_largo("una frase larga").is_ok());
    }

    #[test]
    fn topes_rechazan_por_debajo_y_por_encima() {
        let t = &TOPES;
        assert!(PARAMETROS_ACTUALES.comprobar().is_ok());
        for malo in [
            ParametrosKdf {
                m_kib: t.min.m_kib - 1,
                ..PARAMETROS_ACTUALES
            },
            ParametrosKdf {
                t: t.min.t - 1,
                ..PARAMETROS_ACTUALES
            },
            ParametrosKdf {
                p: 0,
                ..PARAMETROS_ACTUALES
            },
            ParametrosKdf {
                m_kib: t.max.m_kib + 1,
                ..PARAMETROS_ACTUALES
            },
            ParametrosKdf {
                m_kib: u32::MAX,
                ..PARAMETROS_ACTUALES
            },
            ParametrosKdf {
                t: t.max.t + 1,
                ..PARAMETROS_ACTUALES
            },
            ParametrosKdf {
                p: t.max.p + 1,
                ..PARAMETROS_ACTUALES
            },
        ] {
            assert_eq!(
                malo.comprobar(),
                Err(ErrorBoveda::ParametrosFueraDeRango),
                "{malo:?}"
            );
            // Y la derivación ni siquiera arranca.
            assert!(derivar_kek("x", &[0; 16], &malo, &TOPES).is_err());
        }
        // Los topes de los extremos exactos se aceptan.
        assert!(t.min.comprobar().is_ok() && t.max.comprobar().is_ok());
    }

    #[test]
    fn necesita_mejora_solo_por_debajo_de_los_actuales() {
        assert!(!PARAMETROS_ACTUALES.necesita_mejora());
        assert!(TOPES.min.necesita_mejora());
    }

    #[test]
    fn misma_entrada_misma_clave_y_sal_distinta_clave_distinta() {
        let a = derivar_kek("clave de prueba", &[1; 16], &PARAMS_PRUEBA, &TOPES_PRUEBA).unwrap();
        let b = derivar_kek("clave de prueba", &[1; 16], &PARAMS_PRUEBA, &TOPES_PRUEBA).unwrap();
        let c = derivar_kek("clave de prueba", &[2; 16], &PARAMS_PRUEBA, &TOPES_PRUEBA).unwrap();
        let d = derivar_kek("otra clave dist.", &[1; 16], &PARAMS_PRUEBA, &TOPES_PRUEBA).unwrap();
        assert_eq!(a.bytes(), b.bytes());
        assert_ne!(a.bytes(), c.bytes());
        assert_ne!(a.bytes(), d.bytes());
    }
}

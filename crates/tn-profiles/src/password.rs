//! Clave de persona con argon2id y espera creciente entre intentos fallidos.
//!
//! En la versión 1 la clave es control de acceso al abrir el perfil, no cifrado del disco
//! (`docs/decisiones.md`). Hashear y verificar cuesta decenas de milisegundos y 19 MiB de
//! memoria pasajera: quien integra lo llama fuera del hilo de interfaz.

use std::{fmt, time::Duration};

use argon2::{ARGON2ID_IDENT, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier};

/// Largo mínimo de una clave, en caracteres.
pub const MIN_PASSWORD_CHARS: usize = 4;
/// Largo máximo, en bytes: más allá no aporta y solo alarga el cálculo.
pub const MAX_PASSWORD_BYTES: usize = 1024;

// Límites para el hash guardado. El archivo de personas se puede editar a mano: un hash con
// parámetros enormes congelaría el equipo al verificarlo.
const MAX_M_COST_KIB: u32 = 64 * 1024;
const MAX_T_COST: u32 = 8;
const MAX_P_COST: u32 = 4;

/// Intentos fallidos seguidos que no esperan.
const FREE_ATTEMPTS: u32 = 3;
/// Tope de la espera entre intentos.
const MAX_WAIT: Duration = Duration::from_secs(60);

/// La clave no se puede usar o no se pudo hashear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordError {
    TooShort,
    TooLong,
    /// Falló el cálculo o el generador de números al azar del sistema.
    Hashing,
}

impl fmt::Display for PasswordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooShort => "la clave es demasiado corta",
            Self::TooLong => "la clave es demasiado larga",
            Self::Hashing => "no se pudo calcular la clave",
        })
    }
}

impl std::error::Error for PasswordError {}

/// Revisa el largo de una clave nueva.
pub fn check_password(password: &str) -> Result<(), PasswordError> {
    if password.len() > MAX_PASSWORD_BYTES {
        Err(PasswordError::TooLong)
    } else if password.chars().count() < MIN_PASSWORD_CHARS {
        Err(PasswordError::TooShort)
    } else {
        Ok(())
    }
}

/// Hash argon2id de una clave nueva, con sal al azar, en formato PHC (`$argon2id$v=19$...`).
pub fn hash_password(password: &str) -> Result<String, PasswordError> {
    check_password(password)?;
    let hash: PasswordHash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|_| PasswordError::Hashing)?;
    Ok(hash.to_string())
}

/// La clave coincide con el hash guardado. Un hash dañado, de otro algoritmo o con parámetros
/// fuera de los límites no coincide nunca.
pub fn verify_password(stored: &str, password: &str) -> bool {
    if password.len() > MAX_PASSWORD_BYTES {
        return false;
    }
    let Ok(hash) = PasswordHash::new(stored) else {
        return false;
    };
    if hash.algorithm != ARGON2ID_IDENT {
        return false;
    }
    let Ok(params) = Params::try_from(&hash) else {
        return false;
    };
    if params.m_cost() > MAX_M_COST_KIB
        || params.t_cost() > MAX_T_COST
        || params.p_cost() > MAX_P_COST
    {
        return false;
    }
    Argon2::default()
        .verify_password(password.as_bytes(), &hash)
        .is_ok()
}

/// Intentos fallidos seguidos de una persona. Se guarda con ella para que cerrar y abrir el
/// navegador no reinicie la espera.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Lockout {
    pub failures: u32,
    /// Milisegundos desde 1970 (UTC) del último intento fallido.
    pub last_failure_ms: i64,
}

impl Lockout {
    /// Espera que sigue a `failures` intentos fallidos: nada los primeros
    /// [`FREE_ATTEMPTS`], luego 1, 2, 4, 8... segundos hasta [`MAX_WAIT`].
    pub fn delay_after(failures: u32) -> Duration {
        if failures < FREE_ATTEMPTS {
            return Duration::ZERO;
        }
        let exponent = (failures - FREE_ATTEMPTS).min(16);
        Duration::from_secs(1u64 << exponent).min(MAX_WAIT)
    }

    /// Cuánto falta para poder intentar otra vez.
    pub fn remaining(&self, now_ms: i64) -> Duration {
        let delay = Self::delay_after(self.failures);
        if delay.is_zero() {
            return Duration::ZERO;
        }
        // Reloj atrasado (fecha del fallo en el futuro): se espera la pausa completa.
        let elapsed = u64::try_from(now_ms.saturating_sub(self.last_failure_ms)).unwrap_or(0);
        delay.saturating_sub(Duration::from_millis(elapsed))
    }

    pub fn record_failure(&mut self, now_ms: i64) {
        self.failures = self.failures.saturating_add(1);
        self.last_failure_ms = now_ms;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies() {
        let stored = hash_password("clave segura").unwrap();
        assert!(stored.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
        assert!(verify_password(&stored, "clave segura"));
        assert!(!verify_password(&stored, "clave Segura"));
        assert!(!verify_password(&stored, ""));
        // La sal cambia cada vez.
        assert_ne!(stored, hash_password("clave segura").unwrap());
    }

    #[test]
    fn rejects_bad_lengths() {
        assert_eq!(hash_password("abc"), Err(PasswordError::TooShort));
        assert!(check_password("ñañá").is_ok());
        let long = "a".repeat(MAX_PASSWORD_BYTES + 1);
        assert_eq!(hash_password(&long), Err(PasswordError::TooLong));
        assert!(!verify_password(
            "$argon2id$v=19$m=19456,t=2,p=1$x$y",
            &long
        ));
    }

    #[test]
    fn refuses_damaged_or_costly_hashes() {
        let stored = hash_password("1234").unwrap();
        assert!(!verify_password("", "1234"));
        assert!(!verify_password("texto", "1234"));
        // Otro algoritmo de la misma familia.
        assert!(!verify_password(
            &stored.replace("argon2id", "argon2i"),
            "1234"
        ));
        // Parámetros editados a mano por encima del límite: ni se calcula.
        let costly = stored.replace("m=19456", "m=4000000");
        assert!(!verify_password(&costly, "1234"));
        let slow = stored.replace("t=2", "t=100");
        assert!(!verify_password(&slow, "1234"));
    }

    #[test]
    fn wait_grows_and_has_a_cap() {
        let waits: Vec<u64> = (0..12).map(|n| Lockout::delay_after(n).as_secs()).collect();
        assert_eq!(waits, [0, 0, 0, 1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(Lockout::delay_after(u32::MAX), MAX_WAIT);
    }

    #[test]
    fn repeated_wrong_password_delays_the_next_try() {
        let mut lock = Lockout::default();
        for at in [1_000, 2_000, 3_000] {
            assert_eq!(lock.remaining(at), Duration::ZERO);
            lock.record_failure(at);
        }
        // Tercer fallo: un segundo de espera desde el último.
        assert_eq!(lock.remaining(3_000), Duration::from_secs(1));
        assert_eq!(lock.remaining(3_400), Duration::from_millis(600));
        assert_eq!(lock.remaining(4_000), Duration::ZERO);
        lock.record_failure(4_000);
        assert_eq!(lock.remaining(4_000), Duration::from_secs(2));
        // Reloj atrasado: se espera la pausa completa, no cero.
        assert_eq!(lock.remaining(0), Duration::from_secs(2));
        lock.reset();
        assert_eq!(lock.remaining(4_000), Duration::ZERO);
    }
}

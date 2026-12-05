//! Ajustes de la persona: pares clave y valor en texto.

use rusqlite::{OptionalExtension, params};

use crate::{Result, Store};

impl Store {
    /// Valor guardado para `key`.
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
            .query_row([key], |r| r.get(0))
            .optional()?)
    }

    /// Guarda `value` para `key`, reemplazando el anterior.
    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            )?
            .execute(params![key, value])?;
        Ok(())
    }

    /// Suma `delta` al número guardado en `key` (cero si no hay) en una sola sentencia, así dos
    /// ventanas de la misma persona no se pisan. Devuelve el total nuevo. Un valor que no es
    /// número cuenta como cero.
    pub fn add_to_counter(&self, key: &str, delta: u64) -> Result<u64> {
        let delta = i64::try_from(delta).unwrap_or(i64::MAX);
        let total: i64 = self
            .conn
            .prepare_cached(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = CAST(
                     MIN(MAX(CAST(value AS INTEGER), 0) + excluded.value, 9223372036854775807)
                     AS TEXT)
                 RETURNING CAST(value AS INTEGER)",
            )?
            .query_row(params![key, delta], |r| r.get(0))?;
        Ok(u64::try_from(total).unwrap_or(0))
    }

    /// Número guardado en `key` con [`Store::add_to_counter`]; cero si no hay o no es número.
    pub fn counter(&self, key: &str) -> Result<u64> {
        Ok(self
            .setting(key)?
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0))
    }

    /// Quita `key`.
    pub fn remove_setting(&self, key: &str) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM settings WHERE key = ?1")?
            .execute([key])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;

    #[test]
    fn counter_adds_and_survives_garbage() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.counter("escudo").unwrap(), 0);
        assert_eq!(s.add_to_counter("escudo", 5).unwrap(), 5);
        assert_eq!(s.add_to_counter("escudo", 0).unwrap(), 5);
        assert_eq!(s.add_to_counter("escudo", 37).unwrap(), 42);
        assert_eq!(s.counter("escudo").unwrap(), 42);
        assert_eq!(s.setting("escudo").unwrap().as_deref(), Some("42"));
        s.set_setting("escudo", "basura").unwrap();
        assert_eq!(s.counter("escudo").unwrap(), 0);
        assert_eq!(s.add_to_counter("escudo", 3).unwrap(), 3);
        s.set_setting("escudo", "-9").unwrap();
        assert_eq!(s.add_to_counter("escudo", 1).unwrap(), 1);
        assert_eq!(
            s.add_to_counter("escudo", u64::MAX).unwrap(),
            i64::MAX as u64
        );
    }

    #[test]
    fn set_overwrite_and_remove() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.setting("tema").unwrap(), None);
        s.set_setting("tema", "claro").unwrap();
        s.set_setting("tema", "oscuro").unwrap();
        assert_eq!(s.setting("tema").unwrap().as_deref(), Some("oscuro"));
        s.remove_setting("tema").unwrap();
        assert_eq!(s.setting("tema").unwrap(), None);
    }
}

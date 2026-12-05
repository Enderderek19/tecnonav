//! Íconos de sitio por servidor (migración 3), para que las pestañas restauradas y las
//! sugerencias de la barra los muestren aunque el navegador se haya cerrado.
//!
//! Un ícono por servidor (el último visto), con un tope de [`MAX_FAVICON_HOSTS`] servidores:
//! al pasarlo se borran los vistos hace más tiempo. Cada ícono pesa como mucho
//! [`MAX_FAVICON_BYTES`]; el peor caso es 2000 x 64 KiB = 125 MiB, y lo normal (íconos de 1 a
//! 5 KiB) unos pocos MiB.

use rusqlite::{OptionalExtension, params};

use crate::{MAX_FAVICON_BYTES, Result, Store, StoreError};

/// Servidores con ícono guardado; al pasar el tope se borran los vistos hace más tiempo.
pub const MAX_FAVICON_HOSTS: usize = 2000;

/// Largo máximo de un servidor (el máximo de un nombre de dominio).
const MAX_HOST_LEN: usize = 255;

fn check_host(host: &str) -> Result<()> {
    if host.is_empty() || host.len() > MAX_HOST_LEN {
        return Err(StoreError::InvalidInput("servidor del ícono"));
    }
    Ok(())
}

impl Store {
    /// Guarda el ícono de `host` visto en `seen` (milisegundos), reemplazando el anterior, y
    /// borra los más viejos si se pasa del tope. Un ícono vacío o más grande que el tope se
    /// rechaza.
    pub fn save_favicon(&mut self, host: &str, icon: &[u8], seen: i64) -> Result<()> {
        check_host(host)?;
        if icon.is_empty() || icon.len() > MAX_FAVICON_BYTES {
            return Err(StoreError::InvalidInput("ícono de sitio"));
        }
        let tx = self.conn.transaction()?;
        let known = tx
            .prepare_cached("SELECT 1 FROM favicons WHERE host = ?1")?
            .exists([host])?;
        tx.prepare_cached(
            "INSERT INTO favicons (host, icon, seen) VALUES (?1, ?2, ?3)
             ON CONFLICT(host) DO UPDATE SET icon = excluded.icon, seen = excluded.seen",
        )?
        .execute(params![host, icon, seen])?;
        // Solo un servidor nuevo puede pasar del tope: reemplazar uno conocido no hace barrer
        // la tabla entera.
        if !known {
            tx.prepare_cached(
                "DELETE FROM favicons WHERE host IN
                     (SELECT host FROM favicons ORDER BY seen DESC, host LIMIT -1 OFFSET ?1)",
            )?
            .execute([MAX_FAVICON_HOSTS as i64])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Ícono guardado de `host`, si hay.
    pub fn favicon(&self, host: &str) -> Result<Option<Vec<u8>>> {
        if check_host(host).is_err() {
            return Ok(None);
        }
        Ok(self
            .conn
            .prepare_cached("SELECT icon FROM favicons WHERE host = ?1")?
            .query_row([host], |r| r.get(0))
            .optional()?)
    }

    /// Íconos guardados de los servidores de `hosts` que tienen uno, sin repetir.
    pub fn favicons_for(&self, hosts: &[String]) -> Result<Vec<(String, Vec<u8>)>> {
        let mut out: Vec<(String, Vec<u8>)> = Vec::new();
        for host in hosts {
            if out.iter().any(|(known, _)| known == host) {
                continue;
            }
            if let Some(icon) = self.favicon(host)? {
                out.push((host.clone(), icon));
            }
        }
        Ok(out)
    }

    /// Borra los íconos vistos desde `from` (milisegundos, inclusive). Lo usa el borrado del
    /// historial por período.
    pub fn clear_favicons_since(&self, from: i64) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM favicons WHERE seen >= ?1")?
            .execute([from])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_replaces_and_reads_by_host() {
        let mut store = Store::open_in_memory().unwrap();
        store.save_favicon("a.test", b"uno", 1).unwrap();
        store.save_favicon("a.test", b"dos", 2).unwrap();
        assert_eq!(store.favicon("a.test").unwrap(), Some(b"dos".to_vec()));
        assert_eq!(store.favicon("b.test").unwrap(), None);
        assert_eq!(store.favicon("").unwrap(), None);
    }

    #[test]
    fn rejects_empty_oversized_and_bad_hosts() {
        let mut store = Store::open_in_memory().unwrap();
        assert!(store.save_favicon("a.test", b"", 1).is_err());
        assert!(
            store
                .save_favicon("a.test", &vec![0u8; MAX_FAVICON_BYTES + 1], 1)
                .is_err()
        );
        assert!(store.save_favicon("", b"x", 1).is_err());
        assert!(store.save_favicon(&"a".repeat(256), b"x", 1).is_err());
        store
            .save_favicon("a.test", &vec![0u8; MAX_FAVICON_BYTES], 1)
            .unwrap();
    }

    #[test]
    fn keeps_only_the_most_recent_hosts() {
        let mut store = Store::open_in_memory().unwrap();
        for i in 0..MAX_FAVICON_HOSTS + 3 {
            store
                .save_favicon(&format!("h{i}.test"), b"x", i as i64)
                .unwrap();
        }
        let count: i64 = store
            .conn
            .query_row("SELECT count(*) FROM favicons", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, MAX_FAVICON_HOSTS as i64);
        assert_eq!(store.favicon("h0.test").unwrap(), None);
        assert_eq!(store.favicon("h2.test").unwrap(), None);
        assert!(store.favicon("h3.test").unwrap().is_some());
        let last = format!("h{}.test", MAX_FAVICON_HOSTS + 2);
        assert!(store.favicon(&last).unwrap().is_some());
    }

    #[test]
    fn reads_several_hosts_without_repeats() {
        let mut store = Store::open_in_memory().unwrap();
        store.save_favicon("a.test", b"A", 1).unwrap();
        store.save_favicon("b.test", b"B", 2).unwrap();
        let hosts = ["a.test", "c.test", "a.test", "b.test"].map(String::from);
        let got = store.favicons_for(&hosts).unwrap();
        assert_eq!(
            got,
            vec![
                ("a.test".to_owned(), b"A".to_vec()),
                ("b.test".to_owned(), b"B".to_vec())
            ]
        );
    }

    #[test]
    fn clearing_history_by_period_clears_icons_seen_in_it() {
        let mut store = Store::open_in_memory().unwrap();
        store.save_favicon("viejo.test", b"V", 10).unwrap();
        store.save_favicon("nuevo.test", b"N", 50).unwrap();
        store.clear_history_since(20).unwrap();
        assert!(store.favicon("viejo.test").unwrap().is_some());
        assert_eq!(store.favicon("nuevo.test").unwrap(), None);
    }
}

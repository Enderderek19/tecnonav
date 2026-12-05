//! Pestañas de la sesión, para restaurarlas al abrir.

use rusqlite::params;

use crate::{Result, Store, check_url, clip_title};

/// Una pestaña guardada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTab {
    pub window: i64,
    pub context_id: i64,
    pub url: String,
    pub title: String,
    pub position: i64,
    pub pinned: bool,
    /// Milisegundos desde 1970 (UTC).
    pub last_active: i64,
}

impl Store {
    /// Reemplaza la sesión guardada por `tabs`, de una vez.
    pub fn save_session(&mut self, tabs: &[SessionTab]) -> Result<()> {
        for t in tabs {
            check_url(&t.url)?;
        }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM session_tabs", [])?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO session_tabs
                     (window, context_id, url, title, position, pinned, last_active)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for t in tabs {
                insert.execute(params![
                    t.window,
                    t.context_id,
                    t.url,
                    clip_title(&t.title),
                    t.position,
                    t.pinned,
                    t.last_active
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Sesión guardada, por ventana y posición.
    pub fn load_session(&self) -> Result<Vec<SessionTab>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT window, context_id, url, title, position, pinned, last_active
                 FROM session_tabs ORDER BY window, position, id",
            )?
            .query_map([], |r| {
                Ok(SessionTab {
                    window: r.get(0)?,
                    context_id: r.get(1)?,
                    url: r.get(2)?,
                    title: r.get(3)?,
                    position: r.get(4)?,
                    pinned: r.get(5)?,
                    last_active: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_URL_LEN, StoreError};

    fn tab(url: &str, position: i64) -> SessionTab {
        SessionTab {
            window: 0,
            context_id: 0,
            url: url.into(),
            title: "t".into(),
            position,
            pinned: position == 0,
            last_active: 7,
        }
    }

    #[test]
    fn save_replaces_and_loads_in_order() {
        let mut s = Store::open_in_memory().unwrap();
        s.save_session(&[tab("https://a.test/", 0), tab("https://b.test/", 1)])
            .unwrap();
        let second = [tab("https://d.test/", 1), tab("https://c.test/", 0)];
        s.save_session(&second).unwrap();
        let got = s.load_session().unwrap();
        assert_eq!(got, [second[1].clone(), second[0].clone()]);
        assert!(got[0].pinned);
    }

    #[test]
    fn bad_tab_leaves_previous_session() {
        let mut s = Store::open_in_memory().unwrap();
        s.save_session(&[tab("https://a.test/", 0)]).unwrap();
        let long = format!("https://a.test/{}", "x".repeat(MAX_URL_LEN));
        assert!(matches!(
            s.save_session(&[tab(&long, 0)]),
            Err(StoreError::InvalidInput(_))
        ));
        assert_eq!(s.load_session().unwrap().len(), 1);
    }
}

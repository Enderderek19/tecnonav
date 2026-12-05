//! Historial: una fila por dirección (`history_urls`) y una por visita (`history_visits`).

use rusqlite::{OptionalExtension, Row, params};

use crate::{Result, Store, check_url, clip_title};

/// Cómo se llegó a una página.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// Enlace, redirección o cualquier navegación que no escribió la persona.
    Link = 0,
    /// Escrita o elegida en la barra de direcciones. Pesa más en las sugerencias.
    Typed = 1,
    /// Recarga de la misma página.
    Reload = 2,
}

/// Una dirección del historial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visit_count: i64,
    pub typed_count: i64,
    /// Última visita, en milisegundos desde 1970 (UTC).
    pub last_visit: i64,
}

impl HistoryEntry {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            url: r.get(1)?,
            title: r.get(2)?,
            visit_count: r.get(3)?,
            typed_count: r.get(4)?,
            last_visit: r.get(5)?,
        })
    }
}

/// Columnas de la consulta, en el orden que lee `from_row`. Macro y no constante para
/// armar cada consulta con `concat!` en compilación, sin texto armado al correr.
macro_rules! entry_columns {
    () => {
        "id, url, title, visit_count, typed_count, last_visit"
    };
}

/// Dirección sin esquema `http(s)://` ni `www.`: lo que la persona suele escribir.
pub(crate) fn bare(url: &str) -> &str {
    let rest = strip_prefix_ci(url, "https://")
        .or_else(|| strip_prefix_ci(url, "http://"))
        .unwrap_or(url);
    strip_prefix_ci(rest, "www.").unwrap_or(rest)
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

/// Escapa los comodines de `LIKE` con `\`.
pub(crate) fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

impl Store {
    /// Anota una visita. Crea la dirección si es nueva; si no, suma la visita y, con `title`,
    /// cambia el título. Devuelve el id de la dirección.
    pub fn record_visit(
        &mut self,
        url: &str,
        title: Option<&str>,
        context_id: i64,
        transition: Transition,
        at: i64,
    ) -> Result<i64> {
        check_url(url)?;
        let title = title.map(clip_title);
        let typed = i64::from(transition == Transition::Typed);
        let tx = self.conn.transaction()?;
        let id: i64 = tx
            .prepare_cached(
                "INSERT INTO history_urls (url, bare, title, visit_count, typed_count, last_visit)
                 VALUES (?1, ?2, coalesce(?3, ''), 1, ?4, ?5)
                 ON CONFLICT (url) DO UPDATE SET
                     visit_count = visit_count + 1,
                     typed_count = typed_count + excluded.typed_count,
                     last_visit  = max(last_visit, excluded.last_visit),
                     title       = CASE WHEN ?3 IS NULL THEN title ELSE excluded.title END
                 RETURNING id",
            )?
            .query_row(params![url, bare(url), title, typed, at], |r| r.get(0))?;
        tx.prepare_cached(
            "INSERT INTO history_visits (url_id, context_id, at, transition)
             VALUES (?1, ?2, ?3, ?4)",
        )?
        .execute(params![id, context_id, at, transition as i64])?;
        tx.commit()?;
        Ok(id)
    }

    /// Cambia el título de una dirección ya visitada. Sin efecto si no está en el historial.
    pub fn set_history_title(&self, url: &str, title: &str) -> Result<()> {
        self.conn
            .prepare_cached("UPDATE history_urls SET title = ?2 WHERE url = ?1")?
            .execute(params![url, clip_title(title)])?;
        Ok(())
    }

    /// Dirección del historial, si está.
    pub fn history_entry(&self, url: &str) -> Result<Option<HistoryEntry>> {
        Ok(self
            .conn
            .prepare_cached(concat!(
                "SELECT ",
                entry_columns!(),
                " FROM history_urls WHERE url = ?1"
            ))?
            .query_row([url], HistoryEntry::from_row)
            .optional()?)
    }

    /// Sugerencias para lo escrito en la barra: primero las direcciones que empiezan por el
    /// texto (sin esquema ni `www.`), ordenadas por veces escrita, visitas y fecha; después,
    /// si faltan, las que lo contienen en la dirección o el título.
    pub fn suggest_history(&self, input: &str, limit: usize) -> Result<Vec<HistoryEntry>> {
        let input = bare(input.trim());
        if input.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let pattern = escape_like(input);
        let mut out: Vec<HistoryEntry> = self
            .conn
            .prepare_cached(concat!(
                "SELECT ",
                entry_columns!(),
                " FROM history_urls
                 WHERE bare LIKE ?1 || '%' ESCAPE '\\'
                 ORDER BY typed_count DESC, visit_count DESC, last_visit DESC
                 LIMIT ?2"
            ))?
            .query_map(params![pattern, limit as i64], HistoryEntry::from_row)?
            .collect::<rusqlite::Result<_>>()?;
        if out.len() < limit {
            let more = self
                .conn
                .prepare_cached(concat!(
                    "SELECT ",
                    entry_columns!(),
                    " FROM history_urls
                     WHERE bare NOT LIKE ?1 || '%' ESCAPE '\\'
                       AND (bare LIKE '%' || ?1 || '%' ESCAPE '\\'
                            OR title LIKE '%' || ?1 || '%' ESCAPE '\\')
                     ORDER BY typed_count DESC, visit_count DESC, last_visit DESC
                     LIMIT ?2"
                ))?
                .query_map(
                    params![pattern, (limit - out.len()) as i64],
                    HistoryEntry::from_row,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            out.extend(more);
        }
        Ok(out)
    }

    /// Historial de la más reciente a la más vieja, por páginas.
    pub fn recent_history(&self, offset: usize, limit: usize) -> Result<Vec<HistoryEntry>> {
        Ok(self
            .conn
            .prepare_cached(concat!(
                "SELECT ",
                entry_columns!(),
                " FROM history_urls
                 ORDER BY last_visit DESC, id DESC LIMIT ?1 OFFSET ?2"
            ))?
            .query_map(params![limit as i64, offset as i64], HistoryEntry::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Busca en el historial por subcadena, sin distinguir mayúsculas, en la dirección o el
    /// título; la más reciente primero, por páginas. Con texto vacío (tras recortar) devuelve
    /// lo mismo que [`Store::recent_history`].
    pub fn search_history(
        &self,
        text: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<HistoryEntry>> {
        let text = text.trim();
        if text.is_empty() {
            return self.recent_history(offset, limit);
        }
        let pattern = escape_like(text);
        Ok(self
            .conn
            .prepare_cached(concat!(
                "SELECT ",
                entry_columns!(),
                " FROM history_urls
                 WHERE url LIKE '%' || ?1 || '%' ESCAPE '\\'
                    OR title LIKE '%' || ?1 || '%' ESCAPE '\\'
                 ORDER BY last_visit DESC, id DESC LIMIT ?2 OFFSET ?3"
            ))?
            .query_map(
                params![pattern, limit as i64, offset as i64],
                HistoryEntry::from_row,
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Borra esas direcciones y sus visitas en una sola transacción. Devuelve cuántas
    /// direcciones existían y se borraron.
    pub fn delete_history_entries(&mut self, ids: &[i64]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut deleted = 0;
        {
            // Las visitas se borran a mano además de la cascada, para no depender de ella.
            let mut visits = tx.prepare_cached("DELETE FROM history_visits WHERE url_id = ?1")?;
            let mut urls = tx.prepare_cached("DELETE FROM history_urls WHERE id = ?1")?;
            for &id in ids {
                visits.execute([id])?;
                deleted += urls.execute([id])?;
            }
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Borra una dirección y todas sus visitas.
    pub fn delete_history_entry(&self, id: i64) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM history_urls WHERE id = ?1")?
            .execute([id])?;
        Ok(())
    }

    /// Borra las visitas desde `from` (milisegundos, inclusive) y recalcula las cuentas de
    /// las direcciones que quedan. Las direcciones sin visitas se borran.
    pub fn clear_history_since(&mut self, from: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM history_visits WHERE at >= ?1", [from])?;
        // Los íconos vistos en el período también delatan qué sitios se abrieron.
        tx.execute("DELETE FROM favicons WHERE seen >= ?1", [from])?;
        // Lo descargado en el período también cuenta como historial.
        tx.execute("DELETE FROM downloads WHERE at >= ?1", [from])?;
        tx.execute(
            "DELETE FROM history_urls
             WHERE NOT EXISTS (SELECT 1 FROM history_visits v WHERE v.url_id = history_urls.id)",
            [],
        )?;
        tx.execute(
            "UPDATE history_urls SET
                 visit_count = (SELECT count(*) FROM history_visits v WHERE v.url_id = history_urls.id),
                 typed_count = (SELECT count(*) FROM history_visits v
                                WHERE v.url_id = history_urls.id AND v.transition = ?1),
                 last_visit  = (SELECT max(at) FROM history_visits v WHERE v.url_id = history_urls.id)
             WHERE last_visit >= ?2",
            params![Transition::Typed as i64, from],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Quita la visita más reciente de `url` hecha desde el contexto `context_id` (lo que
    /// pide «Deshacer» al reabrir una pestaña cerrada). Baja las cuentas (`typed_count` si la
    /// visita era escrita), recalcula `last_visit` y borra la dirección si no le quedan
    /// visitas. Devuelve si había una visita que quitar.
    pub fn undo_visit(&mut self, url: &str, context_id: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let url_id: Option<i64> = tx
            .query_row("SELECT id FROM history_urls WHERE url = ?1", [url], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(url_id) = url_id else {
            return Ok(false);
        };
        let visit: Option<(i64, i64)> = tx
            .query_row(
                "SELECT id, transition FROM history_visits
                 WHERE url_id = ?1 AND context_id = ?2
                 ORDER BY at DESC, id DESC LIMIT 1",
                params![url_id, context_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((visit_id, transition)) = visit else {
            return Ok(false);
        };
        tx.execute("DELETE FROM history_visits WHERE id = ?1", [visit_id])?;
        let typed = i64::from(transition == Transition::Typed as i64);
        tx.execute(
            "UPDATE history_urls SET
                 visit_count = max(visit_count - 1, 0),
                 typed_count = max(typed_count - ?2, 0),
                 last_visit  = coalesce(
                     (SELECT max(at) FROM history_visits v WHERE v.url_id = history_urls.id),
                     last_visit)
             WHERE id = ?1",
            params![url_id, typed],
        )?;
        tx.execute(
            "DELETE FROM history_urls
             WHERE id = ?1 AND visit_count = 0
               AND NOT EXISTS (SELECT 1 FROM history_visits v WHERE v.url_id = ?1)",
            [url_id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Las direcciones web con más visitas, para los sitios frecuentes de la nueva pestaña.
    /// Solo `http` y `https`: las páginas internas no cuentan. Desempata la visita más
    /// reciente. Una fila por dirección.
    pub fn top_sites(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        Ok(self
            .conn
            .prepare_cached(concat!(
                "SELECT ",
                entry_columns!(),
                " FROM history_urls
                 WHERE url LIKE 'https://%' OR url LIKE 'http://%'
                 ORDER BY visit_count DESC, last_visit DESC, id DESC LIMIT ?1"
            ))?
            .query_map(params![limit as i64], HistoryEntry::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Borra todo el historial.
    pub fn clear_history(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM history_visits", [])?;
        tx.execute("DELETE FROM history_urls", [])?;
        tx.execute("DELETE FROM downloads", [])?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_URL_LEN, StoreError};

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    fn urls(v: &[HistoryEntry]) -> Vec<&str> {
        v.iter().map(|e| e.url.as_str()).collect()
    }

    #[test]
    fn bare_strips_scheme_and_www() {
        assert_eq!(bare("https://www.Example.com/a"), "Example.com/a");
        assert_eq!(bare("HTTP://example.com"), "example.com");
        assert_eq!(bare("www.example.com"), "example.com");
        assert_eq!(bare("tecnonav://ajustes"), "tecnonav://ajustes");
        assert_eq!(bare("ñ"), "ñ");
    }

    #[test]
    fn visits_accumulate_on_one_url() {
        let mut s = store();
        let a = s
            .record_visit("https://a.test/", Some("A"), 0, Transition::Typed, 10)
            .unwrap();
        let b = s
            .record_visit("https://a.test/", None, 0, Transition::Link, 20)
            .unwrap();
        assert_eq!(a, b);
        let e = s.history_entry("https://a.test/").unwrap().unwrap();
        assert_eq!(e.visit_count, 2);
        assert_eq!(e.typed_count, 1);
        assert_eq!(e.last_visit, 20);
        assert_eq!(e.title, "A", "sin título se conserva el anterior");
        s.record_visit("https://a.test/", Some("A2"), 0, Transition::Link, 5)
            .unwrap();
        let e = s.history_entry("https://a.test/").unwrap().unwrap();
        assert_eq!(e.title, "A2");
        assert_eq!(e.last_visit, 20, "una visita vieja no atrasa la fecha");
    }

    #[test]
    fn undo_visit_removes_the_latest_visit_of_that_context() {
        let mut s = store();
        s.record_visit("https://a.test/", Some("A"), 1, Transition::Typed, 10)
            .unwrap();
        s.record_visit("https://a.test/", None, 2, Transition::Link, 20)
            .unwrap();
        s.record_visit("https://a.test/", None, 1, Transition::Link, 30)
            .unwrap();
        // Quita la de las 30 (contexto 1, enlace): typed_count no cambia.
        assert!(s.undo_visit("https://a.test/", 1).unwrap());
        let e = s.history_entry("https://a.test/").unwrap().unwrap();
        assert_eq!((e.visit_count, e.typed_count, e.last_visit), (2, 1, 20));
        // Ahora la escrita (la única que queda del contexto 1): baja typed_count.
        assert!(s.undo_visit("https://a.test/", 1).unwrap());
        let e = s.history_entry("https://a.test/").unwrap().unwrap();
        assert_eq!((e.visit_count, e.typed_count, e.last_visit), (1, 0, 20));
        // El contexto 1 ya no tiene visitas: nada que quitar; la dirección sigue.
        assert!(!s.undo_visit("https://a.test/", 1).unwrap());
        assert!(!s.undo_visit("https://otra.test/", 1).unwrap());
        // La última visita se lleva la dirección.
        assert!(s.undo_visit("https://a.test/", 2).unwrap());
        assert!(s.history_entry("https://a.test/").unwrap().is_none());
    }

    #[test]
    fn top_sites_orders_by_visits_and_skips_internal_addresses() {
        let mut s = store();
        let visit = |s: &mut Store, url: &str, at: i64| {
            s.record_visit(url, Some("T"), 0, Transition::Link, at)
                .unwrap();
        };
        visit(&mut s, "https://poca.test/", 1);
        for at in 1..=3 {
            visit(&mut s, "https://mucha.test/", at);
        }
        for at in 1..=2 {
            visit(&mut s, "http://media.test/", at);
        }
        // Empata con `media.test` en visitas, pero es más reciente: va antes.
        for at in 10..=11 {
            visit(&mut s, "https://empate.test/", at);
        }
        for at in 1..=9 {
            visit(&mut s, "tecnonav://ajustes", at);
        }
        let top = s.top_sites(10).unwrap();
        assert_eq!(
            urls(&top),
            [
                "https://mucha.test/",
                "https://empate.test/",
                "http://media.test/",
                "https://poca.test/"
            ]
        );
        assert_eq!(top[0].visit_count, 3);
        assert_eq!(urls(&s.top_sites(2).unwrap()).len(), 2);
        assert!(s.top_sites(0).unwrap().is_empty());
    }

    #[test]
    fn top_sites_is_empty_without_history() {
        assert!(store().top_sites(8).unwrap().is_empty());
    }

    #[test]
    fn rejects_long_urls() {
        let mut s = store();
        let long = format!("https://a.test/{}", "x".repeat(MAX_URL_LEN));
        assert!(matches!(
            s.record_visit(&long, None, 0, Transition::Link, 1),
            Err(StoreError::InvalidInput(_))
        ));
        assert!(s.recent_history(0, 10).unwrap().is_empty());
    }

    #[test]
    fn suggests_prefix_matches_first() {
        let mut s = store();
        s.record_visit(
            "https://www.google.com/",
            Some("Google"),
            0,
            Transition::Link,
            1,
        )
        .unwrap();
        s.record_visit("https://good.test/", Some("Good"), 0, Transition::Typed, 2)
            .unwrap();
        s.record_visit("https://blog.test/go", Some("Go"), 0, Transition::Typed, 3)
            .unwrap();
        s.record_visit("https://other.test/", Some("Nada"), 0, Transition::Link, 4)
            .unwrap();
        let got = s.suggest_history("go", 10).unwrap();
        // Prefijo primero (la escrita antes), luego la que lo contiene.
        assert_eq!(
            urls(&got),
            [
                "https://good.test/",
                "https://www.google.com/",
                "https://blog.test/go"
            ]
        );
        assert_eq!(
            urls(&s.suggest_history("https://www.GOOG", 10).unwrap())[0],
            "https://www.google.com/"
        );
        assert_eq!(s.suggest_history("go", 1).unwrap().len(), 1);
        assert!(s.suggest_history("  ", 10).unwrap().is_empty());
    }

    #[test]
    fn suggest_matches_titles_and_escapes_wildcards() {
        let mut s = store();
        s.record_visit(
            "https://a.test/",
            Some("Oferta 50% hoy"),
            0,
            Transition::Link,
            1,
        )
        .unwrap();
        s.record_visit("https://b.test/", Some("Otra"), 0, Transition::Link, 2)
            .unwrap();
        assert_eq!(
            urls(&s.suggest_history("50%", 10).unwrap()),
            ["https://a.test/"]
        );
        // «%» se busca tal cual: solo el título que lo trae, no todo el historial.
        assert_eq!(
            urls(&s.suggest_history("%", 10).unwrap()),
            ["https://a.test/"]
        );
        assert!(s.suggest_history("_", 10).unwrap().is_empty());
        assert_eq!(
            urls(&s.suggest_history("otra", 10).unwrap()),
            ["https://b.test/"]
        );
    }

    #[test]
    fn prefix_suggestion_uses_index() {
        let s = store();
        let plan: Vec<String> = s
            .conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT id FROM history_urls
                 WHERE bare LIKE 'goo' || '%' ESCAPE '\\'",
            )
            .unwrap()
            .query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter().any(|p| p.contains("history_urls_bare")),
            "plan: {plan:?}"
        );
    }

    #[test]
    fn recent_history_pages_newest_first() {
        let mut s = store();
        for (i, u) in ["https://a.test/", "https://b.test/", "https://c.test/"]
            .iter()
            .enumerate()
        {
            s.record_visit(u, None, 0, Transition::Link, i as i64)
                .unwrap();
        }
        assert_eq!(
            urls(&s.recent_history(0, 2).unwrap()),
            ["https://c.test/", "https://b.test/"]
        );
        assert_eq!(urls(&s.recent_history(2, 2).unwrap()), ["https://a.test/"]);
    }

    #[test]
    fn delete_entry_removes_its_visits() {
        let mut s = store();
        let id = s
            .record_visit("https://a.test/", None, 0, Transition::Link, 1)
            .unwrap();
        s.record_visit("https://a.test/", None, 0, Transition::Link, 2)
            .unwrap();
        s.delete_history_entry(id).unwrap();
        let visits: i64 = s
            .conn
            .query_row("SELECT count(*) FROM history_visits", [], |r| r.get(0))
            .unwrap();
        assert_eq!(visits, 0);
        assert!(s.history_entry("https://a.test/").unwrap().is_none());
    }

    #[test]
    fn search_history_matches_url_or_title_case_insensitive() {
        let mut s = store();
        s.record_visit(
            "https://a.test/Pagina",
            Some("Oferta 50% hoy"),
            0,
            Transition::Link,
            1,
        )
        .unwrap();
        s.record_visit("https://b.test/", Some("Otra"), 0, Transition::Link, 3)
            .unwrap();
        s.record_visit(
            "https://c.test/pagina2",
            Some("Tres"),
            0,
            Transition::Link,
            2,
        )
        .unwrap();
        assert_eq!(
            urls(&s.search_history("PAGINA", 0, 10).unwrap()),
            ["https://c.test/pagina2", "https://a.test/Pagina"]
        );
        assert_eq!(
            urls(&s.search_history("50%", 0, 10).unwrap()),
            ["https://a.test/Pagina"]
        );
        assert_eq!(s.search_history("%", 0, 10).unwrap().len(), 1);
        assert!(s.search_history("_", 0, 10).unwrap().is_empty());
        assert_eq!(
            s.search_history("  ", 0, 10).unwrap(),
            s.recent_history(0, 10).unwrap()
        );
        assert_eq!(s.search_history("test", 1, 1).unwrap().len(), 1);
    }

    #[test]
    fn delete_entries_leaves_no_rows() {
        let mut s = store();
        let a = s
            .record_visit("https://a.test/", None, 0, Transition::Link, 1)
            .unwrap();
        s.record_visit("https://a.test/", None, 0, Transition::Link, 2)
            .unwrap();
        let b = s
            .record_visit("https://b.test/", None, 0, Transition::Typed, 3)
            .unwrap();
        let c = s
            .record_visit("https://c.test/", None, 0, Transition::Link, 4)
            .unwrap();
        assert_eq!(s.delete_history_entries(&[a, b, 9999]).unwrap(), 2);
        assert_eq!(s.delete_history_entries(&[]).unwrap(), 0);
        for id in [a, b] {
            let urls_n: i64 = s
                .conn
                .query_row(
                    "SELECT count(*) FROM history_urls WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .unwrap();
            let visits_n: i64 = s
                .conn
                .query_row(
                    "SELECT count(*) FROM history_visits WHERE url_id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!((urls_n, visits_n), (0, 0), "id {id}");
        }
        let left = s.recent_history(0, 10).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, c);
    }

    #[test]
    fn clear_leaves_no_orphan_visits() {
        let mut s = store();
        s.record_visit("https://a.test/", None, 0, Transition::Link, 1)
            .unwrap();
        s.record_visit("https://b.test/", None, 0, Transition::Link, 50)
            .unwrap();
        s.clear_history_since(10).unwrap();
        let n: i64 = s
            .conn
            .query_row("SELECT count(*) FROM history_visits", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        s.clear_history().unwrap();
        let n: i64 = s
            .conn
            .query_row(
                "SELECT (SELECT count(*) FROM history_visits) + (SELECT count(*) FROM history_urls)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn clear_since_recounts_what_remains() {
        let mut s = store();
        s.record_visit("https://a.test/", None, 0, Transition::Typed, 10)
            .unwrap();
        s.record_visit("https://a.test/", None, 0, Transition::Typed, 30)
            .unwrap();
        s.record_visit("https://b.test/", None, 0, Transition::Link, 40)
            .unwrap();
        s.clear_history_since(25).unwrap();
        assert!(s.history_entry("https://b.test/").unwrap().is_none());
        let a = s.history_entry("https://a.test/").unwrap().unwrap();
        assert_eq!((a.visit_count, a.typed_count, a.last_visit), (1, 1, 10));
        s.clear_history().unwrap();
        assert!(s.recent_history(0, 10).unwrap().is_empty());
    }
}

//! Historial: la base SQLite `History` de Brave y Chrome.
//!
//! Mientras el navegador de origen está abierto deja `History` bloqueado para abrirlo con
//! SQLite. Por eso se copia a una carpeta temporal propia, se lee la copia en solo lectura y
//! la carpeta se borra al terminar, también si la lectura falla.

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OpenFlags, params};

use crate::{
    HISTORY_DAYS, ImportError, ImportedUrl, ImportedVisit, MAX_URLS, MAX_VISITS, Result,
    SourceProfile, accept_url, chrome_to_unix_ms, clip_title, unix_ms_to_chrome,
};

/// Mayor tamaño de `History` que se copia. Más allá, el disco temporal sufre y el archivo es
/// raro: se rechaza.
const MAX_HISTORY_FILE: u64 = 1024 * 1024 * 1024;
/// Mayor número de visitas que se acepta para una dirección importada.
pub(crate) const MAX_VISIT_COUNT: i64 = 1_000_000;
/// Prefijo de las carpetas temporales de la copia del historial y de los íconos.
const TEMP_PREFIX: &str = "tecnonav-importar-";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Historial leído.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryRead {
    /// Las direcciones más recientes, hasta [`MAX_URLS`].
    pub urls: Vec<ImportedUrl>,
    /// Visitas de los últimos [`HISTORY_DAYS`] días, hasta [`MAX_VISITS`], de la más nueva a
    /// la más vieja. Solo de direcciones que están en `urls`.
    pub visits: Vec<ImportedVisit>,
    /// Direcciones descartadas: no web, demasiado largas o sin fecha válida.
    pub skipped: usize,
}

/// Carpeta temporal con nombre único; se borra al soltarla.
pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    pub(crate) fn create() -> std::io::Result<Self> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("{TEMP_PREFIX}{}-{n}-{nanos}", std::process::id()));
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.0) {
            // Sin la ruta: el texto del error no la lleva.
            log::warn!("no se pudo borrar la copia temporal del historial: {err}");
        }
    }
}

/// Borra las copias temporales que dejó una importación interrumpida (cierre forzado o
/// caída) de otro proceso: guardan el historial completo de otro navegador. Las de este
/// proceso no se tocan.
pub(crate) fn sweep_orphans() {
    let own = format!("{TEMP_PREFIX}{}-", std::process::id());
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with(TEMP_PREFIX)
            && !name.starts_with(&own)
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Err(err) = fs::remove_dir_all(entry.path())
        {
            log::warn!("no se pudo borrar una copia temporal vieja del historial: {err}");
        }
    }
}

/// Lee el historial de un perfil de origen. `now_ms` es el momento actual (milisegundos desde
/// 1970, UTC) y fija la ventana de [`HISTORY_DAYS`] días. Hace trabajo de disco.
pub fn read_history(profile: &SourceProfile, now_ms: i64) -> Result<HistoryRead> {
    let source = profile.history_path();
    if fs::metadata(&source)?.len() > MAX_HISTORY_FILE {
        return Err(ImportError::TooLarge("el historial supera el límite"));
    }
    // La carpeta se declara antes que la conexión: al salir, primero se cierra el archivo y
    // luego se borra (Windows no borra un archivo abierto).
    sweep_orphans();
    let temp = TempDir::create()?;
    let copy = temp.0.join("History");
    fs::copy(&source, &copy)?;
    let conn = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    harden(&conn)?;
    read_from(&conn, now_ms)
}

/// La base de otro navegador es un dato no confiable: no se ejecuta nada de su esquema y
/// `urls` y `visits` tienen que ser tablas (una vista podría girar sin fin).
fn harden(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "trusted_schema", false)?;
    for table in ["urls", "visits"] {
        // Un archivo que no es base de datos sigue siendo error de base; uno sin la tabla, de
        // formato.
        let kind: Option<String> = match conn.query_row(
            "SELECT type FROM sqlite_master WHERE name = ?1",
            params![table],
            |row| row.get(0),
        ) {
            Ok(kind) => Some(kind),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(err) => return Err(err.into()),
        };
        if kind.as_deref() != Some("table") {
            return Err(ImportError::Format(
                "el historial no tiene la forma esperada",
            ));
        }
    }
    Ok(())
}

fn read_from(conn: &Connection, now_ms: i64) -> Result<HistoryRead> {
    let mut read = HistoryRead::default();
    // Identificador de cada dirección de Chrome -> posición en `read.urls`.
    let mut index: HashMap<i64, usize> = HashMap::new();

    let mut urls = conn.prepare(
        "SELECT id, url, title, visit_count, last_visit_time
         FROM urls
         WHERE last_visit_time > 0
         ORDER BY last_visit_time DESC
         LIMIT ?1",
    )?;
    let mut rows = urls.query(params![MAX_URLS as i64])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let url: Option<String> = row.get(1)?;
        let title: Option<String> = row.get(2)?;
        let count: Option<i64> = row.get(3)?;
        let time: i64 = row.get(4)?;
        let (Some(url), Some(last_visit_ms)) = (url, chrome_to_unix_ms(time)) else {
            read.skipped += 1;
            continue;
        };
        if !accept_url(&url) {
            read.skipped += 1;
            continue;
        }
        index.insert(id, read.urls.len());
        read.urls.push(ImportedUrl {
            url,
            title: clip_title(&title.unwrap_or_default()),
            // Un archivo editado a mano no fija un sitio para siempre ni desborda la cuenta.
            visit_count: count.unwrap_or(1).clamp(1, MAX_VISIT_COUNT),
            last_visit_ms: last_visit_ms.min(now_ms),
        });
    }

    let cutoff = unix_ms_to_chrome(now_ms.saturating_sub(HISTORY_DAYS * DAY_MS));
    let mut visits = conn.prepare(
        "SELECT url, visit_time
         FROM visits
         WHERE visit_time >= ?1
         ORDER BY visit_time DESC
         LIMIT ?2",
    )?;
    let mut rows = visits.query(params![cutoff, MAX_VISITS as i64])?;
    while let Some(row) = rows.next()? {
        let url_id: i64 = row.get(0)?;
        let time: i64 = row.get(1)?;
        let (Some(&url), Some(at_ms)) = (index.get(&url_id), chrome_to_unix_ms(time)) else {
            continue;
        };
        read.visits.push(ImportedVisit { url, at_ms });
    }
    Ok(read)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Browser,
        testutil::{TempDir as TestDir, create_history},
    };

    const NOW: i64 = 1_700_000_000_000;

    fn profile(dir: &TestDir) -> SourceProfile {
        SourceProfile {
            browser: Browser::Chrome,
            dir: dir.0.clone(),
            name: "Default".into(),
        }
    }

    fn add_url(conn: &Connection, url: &str, title: Option<&str>, count: i64, unix_ms: i64) -> i64 {
        conn.execute(
            "INSERT INTO urls (url, title, visit_count, last_visit_time) VALUES (?1, ?2, ?3, ?4)",
            params![url, title, count, unix_ms_to_chrome(unix_ms)],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn add_visit(conn: &Connection, url_id: i64, unix_ms: i64) {
        conn.execute(
            "INSERT INTO visits (url, visit_time) VALUES (?1, ?2)",
            params![url_id, unix_ms_to_chrome(unix_ms)],
        )
        .unwrap();
    }

    #[test]
    fn hand_edited_counts_and_future_dates_are_capped() {
        let dir = TestDir::new();
        let conn = create_history(&dir.0.join("History"));
        add_url(&conn, "https://a.test/", None, i64::MAX, NOW + 365 * DAY_MS);
        drop(conn);
        let read = read_history(&profile(&dir), NOW).unwrap();
        assert_eq!(read.urls[0].visit_count, MAX_VISIT_COUNT);
        assert_eq!(read.urls[0].last_visit_ms, NOW);
    }

    #[test]
    fn a_view_instead_of_a_table_is_rejected() {
        let dir = TestDir::new();
        let conn = Connection::open(dir.0.join("History")).unwrap();
        conn.execute_batch(
            "CREATE TABLE visits (id INTEGER PRIMARY KEY, url INTEGER, visit_time INTEGER);
             CREATE VIEW urls AS
                 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n)
                 SELECT i AS id, 'https://a.test/' AS url, '' AS title, 1 AS visit_count,
                        i AS last_visit_time FROM n;",
        )
        .unwrap();
        drop(conn);
        assert!(matches!(
            read_history(&profile(&dir), NOW),
            Err(ImportError::Format(_))
        ));
    }

    #[test]
    fn reads_urls_and_recent_visits_with_exact_times() {
        let dir = TestDir::new();
        // La conexión de «Chrome» sigue abierta mientras se lee.
        let conn = create_history(&dir.0.join("History"));
        let day = DAY_MS;
        let a = add_url(&conn, "https://a.test/", Some("Página A"), 5, NOW - day);
        let b = add_url(&conn, "http://b.test/x", None, 0, NOW - 2 * day);
        let js = add_url(&conn, "javascript:alert(1)", Some("js"), 1, NOW);
        add_url(&conn, "chrome://settings", Some("c"), 1, NOW);
        add_url(&conn, "file:///C:/x.html", Some("f"), 1, NOW);
        add_url(&conn, "data:text/html,hola", Some("d"), 1, NOW);
        // Sin fecha de visita: ni siquiera se consulta.
        conn.execute(
            "INSERT INTO urls (url, title, visit_count, last_visit_time) VALUES (?1, '', 1, 0)",
            params!["https://nunca.test/"],
        )
        .unwrap();
        add_visit(&conn, a, NOW - day);
        add_visit(&conn, a, NOW - 100 * day);
        add_visit(&conn, b, NOW - 2 * day);
        add_visit(&conn, js, NOW - day);
        add_visit(&conn, 999, NOW - day);

        let read = read_history(&profile(&dir), NOW).unwrap();
        let urls: Vec<(&str, &str, i64, i64)> = read
            .urls
            .iter()
            .map(|u| {
                (
                    u.url.as_str(),
                    u.title.as_str(),
                    u.visit_count,
                    u.last_visit_ms,
                )
            })
            .collect();
        assert_eq!(
            urls,
            [
                ("https://a.test/", "Página A", 5, NOW - day),
                ("http://b.test/x", "", 1, NOW - 2 * day),
            ]
        );
        assert_eq!(read.skipped, 4);
        // La visita de hace 100 días, la de una dirección filtrada y la de una dirección
        // inexistente quedan fuera.
        assert_eq!(
            read.visits,
            [
                ImportedVisit {
                    url: 0,
                    at_ms: NOW - day
                },
                ImportedVisit {
                    url: 1,
                    at_ms: NOW - 2 * day
                },
            ]
        );
        drop(conn);
    }

    #[test]
    fn the_source_file_is_left_untouched() {
        let dir = TestDir::new();
        let path = dir.0.join("History");
        let conn = create_history(&path);
        add_url(&conn, "https://a.test/", Some("A"), 1, NOW);
        drop(conn);
        let before = fs::read(&path).unwrap();
        read_history(&profile(&dir), NOW).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn visits_are_capped_to_the_newest() {
        let dir = TestDir::new();
        let conn = create_history(&dir.0.join("History"));
        let id = add_url(&conn, "https://a.test/", Some("A"), 1, NOW);
        conn.execute_batch("BEGIN").unwrap();
        {
            let mut insert = conn
                .prepare("INSERT INTO visits (url, visit_time) VALUES (?1, ?2)")
                .unwrap();
            for i in 0..(MAX_VISITS as i64 + 5) {
                insert
                    .execute(params![id, unix_ms_to_chrome(NOW - 1000 - i)])
                    .unwrap();
            }
        }
        conn.execute_batch("COMMIT").unwrap();
        drop(conn);
        let read = read_history(&profile(&dir), NOW).unwrap();
        assert_eq!(read.visits.len(), MAX_VISITS);
        assert_eq!(read.visits[0].at_ms, NOW - 1000);
        assert!(read.visits.windows(2).all(|w| w[0].at_ms > w[1].at_ms));
    }

    #[test]
    fn long_titles_are_clipped_and_long_addresses_dropped() {
        let dir = TestDir::new();
        let conn = create_history(&dir.0.join("History"));
        let title = "ñ".repeat(tn_store::MAX_TITLE_CHARS + 20);
        add_url(&conn, "https://a.test/", Some(&title), 1, NOW);
        let long = format!("https://b.test/{}", "x".repeat(tn_store::MAX_URL_LEN));
        add_url(&conn, &long, Some("larga"), 1, NOW - 1);
        drop(conn);
        let read = read_history(&profile(&dir), NOW).unwrap();
        assert_eq!(read.urls.len(), 1);
        assert_eq!(read.skipped, 1);
        assert_eq!(
            read.urls[0].title.chars().count(),
            tn_store::MAX_TITLE_CHARS
        );
    }

    #[test]
    fn fails_cleanly_without_file_or_with_garbage() {
        let dir = TestDir::new();
        assert!(matches!(
            read_history(&profile(&dir), NOW),
            Err(ImportError::Io(_))
        ));
        fs::write(dir.0.join("History"), b"esto no es una base de datos").unwrap();
        assert!(matches!(
            read_history(&profile(&dir), NOW),
            Err(ImportError::Database(_))
        ));
    }

    #[test]
    fn the_temporary_folder_is_unique_and_removed_on_drop() {
        let first = TempDir::create().unwrap();
        let second = TempDir::create().unwrap();
        assert_ne!(first.0, second.0);
        fs::write(first.0.join("History"), b"x").unwrap();
        let path = first.0.clone();
        assert!(path.is_dir());
        drop(first);
        assert!(!path.exists());
        drop(second);
    }
}

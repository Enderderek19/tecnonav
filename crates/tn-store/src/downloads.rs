//! Descargas terminadas, canceladas o fallidas: la lista que muestra `tecnonav://descargas`.
//!
//! Se guarda el nombre del archivo, su ruta, el servidor de origen, el tamaño y cómo terminó.
//! No se guarda la dirección completa de la descarga. Tope de [`MAX_DOWNLOADS`] filas por base:
//! al agregar una nueva se sueltan las más viejas.

use rusqlite::{OptionalExtension, Row, params};

use crate::history::escape_like;
use crate::{Result, Store, StoreError};

/// Descargas que se conservan como máximo; las más viejas se sueltan al agregar.
pub const MAX_DOWNLOADS: usize = 1000;
/// Nombre de archivo más largo que se guarda, en caracteres (los más largos se recortan).
pub const MAX_DOWNLOAD_NAME_CHARS: usize = 255;
/// Ruta más larga que se guarda, en bytes (las más largas se rechazan).
pub const MAX_DOWNLOAD_PATH_LEN: usize = 4096;
/// Servidor más largo que se guarda, en caracteres (los más largos se recortan).
pub const MAX_DOWNLOAD_HOST_CHARS: usize = 255;

/// Cómo terminó una descarga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    Completed = 0,
    Canceled = 1,
    Failed = 2,
}

impl DownloadState {
    fn from_i64(v: i64) -> Self {
        match v {
            0 => Self::Completed,
            1 => Self::Canceled,
            _ => Self::Failed,
        }
    }
}

/// Descarga que se va a guardar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDownload {
    pub file_name: String,
    /// Ruta completa del archivo en disco.
    pub path: String,
    /// Servidor de origen, sin esquema ni ruta.
    pub host: String,
    pub bytes: u64,
    pub state: DownloadState,
    /// Fecha en milisegundos desde 1970 (UTC).
    pub at: i64,
}

/// Descarga guardada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRecord {
    pub id: i64,
    pub file_name: String,
    pub path: String,
    pub host: String,
    pub bytes: u64,
    pub state: DownloadState,
    pub at: i64,
}

impl DownloadRecord {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            file_name: row.get(1)?,
            path: row.get(2)?,
            host: row.get(3)?,
            bytes: row.get::<_, i64>(4)?.max(0) as u64,
            state: DownloadState::from_i64(row.get(5)?),
            at: row.get(6)?,
        })
    }
}

const COLUMNS: &str = "id, file_name, path, host, bytes, state, at";

fn clip_chars(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

impl Store {
    /// Guarda una descarga y suelta las más viejas si se pasa de [`MAX_DOWNLOADS`]. Una terminada
    /// reemplaza su intento fallido (la misma ruta). Devuelve su id.
    pub fn add_download(&mut self, d: &NewDownload) -> Result<i64> {
        if d.file_name.is_empty() {
            return Err(StoreError::InvalidInput("nombre de descarga vacío"));
        }
        if d.path.len() > MAX_DOWNLOAD_PATH_LEN {
            return Err(StoreError::InvalidInput("ruta de descarga demasiado larga"));
        }
        let name = clip_chars(&d.file_name, MAX_DOWNLOAD_NAME_CHARS);
        let host = clip_chars(&d.host, MAX_DOWNLOAD_HOST_CHARS);
        let bytes = i64::try_from(d.bytes).unwrap_or(i64::MAX);
        let tx = self.conn.transaction()?;
        if d.state == DownloadState::Completed {
            // Terminó la que antes había fallado con el mismo archivo.
            tx.execute(
                "DELETE FROM downloads WHERE path = ?1 AND state = ?2",
                params![d.path, DownloadState::Failed as i64],
            )?;
        }
        tx.execute(
            "INSERT INTO downloads (file_name, path, host, bytes, state, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![name, d.path, host, bytes, d.state as i64, d.at],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "DELETE FROM downloads WHERE id NOT IN
                 (SELECT id FROM downloads ORDER BY at DESC, id DESC LIMIT ?1)",
            [MAX_DOWNLOADS as i64],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Descargas más nuevas primero. Con `text` no vacío, las que lo llevan en el nombre o en
    /// el servidor. `offset` y `limit` paginan.
    pub fn downloads(
        &self,
        text: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<DownloadRecord>> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(self
                .conn
                .prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM downloads ORDER BY at DESC, id DESC LIMIT ?1 OFFSET ?2"
                ))?
                .query_map(
                    params![limit as i64, offset as i64],
                    DownloadRecord::from_row,
                )?
                .collect::<rusqlite::Result<_>>()?);
        }
        let pattern = escape_like(text);
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM downloads
                 WHERE file_name LIKE '%' || ?1 || '%' ESCAPE '\\'
                    OR host LIKE '%' || ?1 || '%' ESCAPE '\\'
                 ORDER BY at DESC, id DESC LIMIT ?2 OFFSET ?3"
            ))?
            .query_map(
                params![pattern, limit as i64, offset as i64],
                DownloadRecord::from_row,
            )?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Una descarga por su id, si está.
    pub fn download(&self, id: i64) -> Result<Option<DownloadRecord>> {
        Ok(self
            .conn
            .prepare_cached(&format!("SELECT {COLUMNS} FROM downloads WHERE id = ?1"))?
            .query_row([id], DownloadRecord::from_row)
            .optional()?)
    }

    /// Quita esas descargas de la lista (el archivo en disco no se toca). Devuelve cuántas
    /// existían.
    pub fn delete_downloads(&mut self, ids: &[i64]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut deleted = 0;
        {
            let mut stmt = tx.prepare_cached("DELETE FROM downloads WHERE id = ?1")?;
            for &id in ids {
                deleted += stmt.execute([id])?;
            }
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Vacía la lista: todo, o lo registrado desde `from` (milisegundos, inclusive). Los
    /// archivos en disco no se tocan. Devuelve cuántas filas se quitaron.
    pub fn clear_downloads(&self, from: Option<i64>) -> Result<usize> {
        Ok(match from {
            Some(from) => self
                .conn
                .prepare_cached("DELETE FROM downloads WHERE at >= ?1")?
                .execute([from])?,
            None => self.conn.execute("DELETE FROM downloads", [])?,
        })
    }

    /// Hay al menos una descarga guardada.
    pub fn has_downloads(&self) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM downloads)")?
            .query_row([], |r| r.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(name: &str, host: &str, at: i64) -> NewDownload {
        NewDownload {
            file_name: name.into(),
            path: format!("C:\\Descargas\\{name}"),
            host: host.into(),
            bytes: 1234,
            state: DownloadState::Completed,
            at,
        }
    }

    #[test]
    fn a_finished_download_replaces_its_failed_attempt() {
        let mut s = Store::open_in_memory().unwrap();
        let failed = NewDownload {
            state: DownloadState::Failed,
            ..new("a.zip", "uno.test", 10)
        };
        s.add_download(&failed).unwrap();
        s.add_download(&new("otro.zip", "uno.test", 11)).unwrap();
        s.add_download(&new("a.zip", "uno.test", 12)).unwrap();
        let all = s.downloads("", 0, 10).unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|d| d.state == DownloadState::Completed));
        // Dos terminadas con la misma ruta son dos descargas.
        s.add_download(&new("a.zip", "uno.test", 13)).unwrap();
        assert_eq!(s.downloads("", 0, 10).unwrap().len(), 3);
    }

    #[test]
    fn adds_lists_newest_first_and_reads_by_id() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(!s.has_downloads().unwrap());
        let a = s.add_download(&new("a.zip", "uno.test", 10)).unwrap();
        let b = s
            .add_download(&NewDownload {
                state: DownloadState::Failed,
                ..new("b.pdf", "dos.test", 20)
            })
            .unwrap();
        assert!(s.has_downloads().unwrap());
        let all = s.downloads("", 0, 10).unwrap();
        assert_eq!(all.iter().map(|d| d.id).collect::<Vec<_>>(), [b, a]);
        assert_eq!(all[0].state, DownloadState::Failed);
        assert_eq!(all[1].bytes, 1234);
        let one = s.download(a).unwrap().unwrap();
        assert_eq!(one.file_name, "a.zip");
        assert_eq!(one.path, "C:\\Descargas\\a.zip");
        assert!(s.download(9999).unwrap().is_none());
        // Paginación.
        assert_eq!(s.downloads("", 1, 10).unwrap().len(), 1);
        assert_eq!(s.downloads("", 0, 1).unwrap()[0].id, b);
    }

    #[test]
    fn searches_name_or_host_and_escapes_wildcards() {
        let mut s = Store::open_in_memory().unwrap();
        s.add_download(&new("informe.pdf", "banco.test", 1))
            .unwrap();
        s.add_download(&new("foto.png", "fotos.test", 2)).unwrap();
        s.add_download(&new("100%_listo.txt", "x.test", 3)).unwrap();
        assert_eq!(s.downloads("INFORME", 0, 10).unwrap().len(), 1);
        assert_eq!(s.downloads("fotos", 0, 10).unwrap().len(), 1);
        assert_eq!(s.downloads("%", 0, 10).unwrap().len(), 1, "el % es literal");
        assert_eq!(s.downloads("_", 0, 10).unwrap().len(), 1, "el _ es literal");
        assert!(s.downloads("nada", 0, 10).unwrap().is_empty());
    }

    #[test]
    fn deletes_by_ids_and_clears_by_range() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s.add_download(&new("a", "h", 10)).unwrap();
        let b = s.add_download(&new("b", "h", 20)).unwrap();
        s.add_download(&new("c", "h", 30)).unwrap();
        assert_eq!(s.delete_downloads(&[a, 9999]).unwrap(), 1);
        assert!(s.download(a).unwrap().is_none());
        assert_eq!(s.clear_downloads(Some(25)).unwrap(), 1);
        assert_eq!(s.downloads("", 0, 10).unwrap().len(), 1);
        assert!(s.download(b).unwrap().is_some());
        s.clear_downloads(None).unwrap();
        assert!(!s.has_downloads().unwrap());
    }

    #[test]
    fn keeps_only_the_newest_thousand() {
        let mut s = Store::open_in_memory().unwrap();
        for i in 0..(MAX_DOWNLOADS as i64 + 5) {
            s.add_download(&new(&format!("f{i}"), "h", i)).unwrap();
        }
        let all = s.downloads("", 0, MAX_DOWNLOADS + 50).unwrap();
        assert_eq!(all.len(), MAX_DOWNLOADS);
        assert_eq!(all[0].file_name, format!("f{}", MAX_DOWNLOADS + 4));
        assert_eq!(all.last().unwrap().file_name, "f5");
    }

    #[test]
    fn enforces_length_limits() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(s.add_download(&new("", "h", 1)).is_err());
        let long_path = NewDownload {
            path: "p".repeat(MAX_DOWNLOAD_PATH_LEN + 1),
            ..new("a", "h", 1)
        };
        assert!(s.add_download(&long_path).is_err());
        let id = s
            .add_download(&new(&"ñ".repeat(MAX_DOWNLOAD_NAME_CHARS + 9), "h", 1))
            .unwrap();
        let d = s.download(id).unwrap().unwrap();
        assert_eq!(d.file_name.chars().count(), MAX_DOWNLOAD_NAME_CHARS);
    }

    #[test]
    fn clearing_history_also_clears_downloads_of_the_period() {
        use crate::Transition;
        let mut s = Store::open_in_memory().unwrap();
        s.record_visit("https://a.test/", None, 0, Transition::Link, 10)
            .unwrap();
        s.record_visit("https://b.test/", None, 0, Transition::Link, 30)
            .unwrap();
        s.add_download(&new("viejo", "h", 10)).unwrap();
        s.add_download(&new("nuevo", "h", 30)).unwrap();
        s.save_favicon("b.test", b"i", 30).unwrap();
        s.clear_history_since(20).unwrap();
        let left = s.downloads("", 0, 10).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].file_name, "viejo");
        assert!(
            s.favicon("b.test").unwrap().is_none(),
            "los íconos siguen borrándose"
        );
        s.clear_history().unwrap();
        assert!(!s.has_downloads().unwrap());
    }
}

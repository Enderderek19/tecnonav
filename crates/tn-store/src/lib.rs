//! Almacén local SQLite: historial, marcadores, sesión, ajustes y migraciones.
//!
//! Una base por persona (`personas\<id>\tecnonav.db`, modo WAL). Toda consulta usa parámetros
//! y todo cambio de esquema es una migración numerada en [`migrations`]. Las llamadas esperan
//! al disco: se hacen desde un hilo de trabajo, nunca desde el hilo de interfaz.
//!
//! Los errores no llevan direcciones ni títulos: se pueden registrar tal cual.

#![forbid(unsafe_code)]

mod bookmarks;
mod downloads;
mod favicons;
mod history;
mod import;
mod migrations;
mod session;
mod settings;
mod vault;

use std::fmt;
use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

pub use bookmarks::{Bookmark, BookmarkKind};
pub use downloads::{
    DownloadRecord, DownloadState, MAX_DOWNLOAD_HOST_CHARS, MAX_DOWNLOAD_NAME_CHARS,
    MAX_DOWNLOAD_PATH_LEN, MAX_DOWNLOADS, NewDownload,
};
pub use favicons::MAX_FAVICON_HOSTS;
pub use history::{HistoryEntry, Transition};
pub use import::{BookmarkImport, HistoryImport, ImportBookmark, ImportUrl, ImportVisit};
pub use session::SessionTab;
pub use vault::{RotatedItem, VaultItem, VaultMeta};

/// Dirección más larga que se guarda. Las más largas (casi siempre `data:`) no se guardan.
pub const MAX_URL_LEN: usize = 8 * 1024;
/// Título más largo que se guarda, en caracteres. Los más largos se recortan.
pub const MAX_TITLE_CHARS: usize = 1024;
/// Ícono de sitio más grande que se guarda con un marcador importado, en bytes.
pub const MAX_FAVICON_BYTES: usize = 64 * 1024;

/// Páginas de caché de la conexión, en KiB (valor negativo de `cache_size`). El valor por
/// omisión de SQLite es 2 MiB; con una persona casi siempre basta medio.
const CACHE_KIB: i64 = 512;
/// Espera máxima si otra conexión tiene la base bloqueada.
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

/// Error del almacén. Su texto no contiene datos de navegación.
#[derive(Debug)]
pub enum StoreError {
    /// Error de SQLite.
    Sqlite(rusqlite::Error),
    /// La base la escribió una versión más nueva del navegador; no se toca.
    NewerSchema { found: i64, known: i64 },
    /// Dato fuera de los límites del almacén.
    InvalidInput(&'static str),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "error de SQLite: {e}"),
            Self::NewerSchema { found, known } => write!(
                f,
                "la base tiene el esquema {found} y este navegador conoce hasta el {known}"
            ),
            Self::InvalidInput(what) => write!(f, "dato no válido: {what}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Conexión a la base de una persona, con el esquema al día.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Abre o crea la base en `path` y aplica las migraciones pendientes.
    pub fn open(path: &Path) -> Result<Self> {
        Self::setup(Connection::open(path)?)
    }

    /// Base en memoria: para pruebas y para la ventana privada, que no escribe nada a disco.
    pub fn open_in_memory() -> Result<Self> {
        Self::setup(Connection::open_in_memory()?)
    }

    fn setup(conn: Connection) -> Result<Self> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // `journal_mode` devuelve el modo que quedó; en memoria es `memory`.
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        // Con WAL, `NORMAL` no arriesga la base ante un corte: a lo sumo pierde la última
        // transacción, y ahorra una sincronización con el disco por escritura.
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "cache_size", -CACHE_KIB)?;
        let mut store = Self { conn };
        migrations::apply(&mut store.conn)?;
        Ok(store)
    }

    /// Versión del esquema aplicada.
    pub fn schema_version(&self) -> Result<i64> {
        migrations::current(&self.conn)
    }
}

/// Recorta `s` a [`MAX_TITLE_CHARS`] caracteres.
fn clip_title(s: &str) -> &str {
    match s.char_indices().nth(MAX_TITLE_CHARS) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Rechaza direcciones vacías o más largas que [`MAX_URL_LEN`].
fn check_url(url: &str) -> Result<()> {
    if url.is_empty() {
        return Err(StoreError::InvalidInput("dirección vacía"));
    }
    if url.len() > MAX_URL_LEN {
        return Err(StoreError::InvalidInput("dirección demasiado larga"));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Carpeta temporal propia de una prueba; se borra al soltarla.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("tn-store-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use testutil::TempDir;

    #[test]
    fn file_store_uses_wal_and_reopens() {
        let dir = TempDir::new();
        let path = dir.0.join("tecnonav.db");
        {
            let store = Store::open(&path).unwrap();
            let mode: String = store
                .conn
                .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                .unwrap();
            assert_eq!(mode, "wal");
            assert_eq!(store.schema_version().unwrap(), migrations::LATEST);
            store.set_setting("a", "1").unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), migrations::LATEST);
        assert_eq!(store.setting("a").unwrap().as_deref(), Some("1"));
    }

    #[test]
    fn foreign_keys_are_on() {
        let store = Store::open_in_memory().unwrap();
        let on: i64 = store
            .conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(on, 1);
    }

    #[test]
    fn clip_title_respects_char_boundaries() {
        let long = "ñ".repeat(MAX_TITLE_CHARS + 5);
        assert_eq!(clip_title(&long).chars().count(), MAX_TITLE_CHARS);
        assert_eq!(clip_title("corto"), "corto");
    }

    #[test]
    fn error_text_has_no_input_data() {
        let e = check_url(&"a".repeat(MAX_URL_LEN + 1)).unwrap_err();
        assert_eq!(e.to_string(), "dato no válido: dirección demasiado larga");
    }
}

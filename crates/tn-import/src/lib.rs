//! Importación de marcadores (con sus íconos) e historial desde Brave y Chrome.
//!
//! Solo lee archivos de esos navegadores cuando la persona lo pide: nunca los modifica, nunca
//! abre una conexión y nunca toca contraseñas ni cookies. Todo lo que lee pasa por los mismos
//! filtros: solo direcciones `http` y `https` de largo razonable, títulos recortados y límites
//! de tamaño en cada archivo. La lectura hace trabajo de disco: se llama desde un hilo de
//! trabajo, nunca desde el hilo de interfaz.
//!
//! Los errores no llevan rutas, direcciones ni títulos: se pueden registrar tal cual.

#![forbid(unsafe_code)]

mod bookmarks;
mod favicons;
mod history;

use std::{
    ffi::OsStr,
    fmt, fs, io,
    io::Read,
    path::{Path, PathBuf},
};

pub use bookmarks::{BookmarkRead, parse_bookmarks, read_bookmarks};
pub use favicons::read_favicons;
pub use history::{HistoryRead, read_history};

/// Tamaño máximo del archivo de marcadores.
pub const MAX_BOOKMARKS_FILE: u64 = 8 * 1024 * 1024;
/// Niveles de carpetas que se recorren como máximo.
pub const MAX_DEPTH: usize = 64;
/// Nodos (carpetas y enlaces) que se leen como máximo.
pub const MAX_NODES: usize = 100_000;
/// Direcciones del historial que se leen como máximo (las más recientes).
pub const MAX_URLS: usize = 50_000;
/// Visitas que se leen como máximo (las más recientes).
pub const MAX_VISITS: usize = 50_000;
/// De cuántos días atrás se leen visitas.
pub const HISTORY_DAYS: i64 = 90;
/// Perfiles de origen que se listan como máximo. El puente acepta índices de 0 a 31.
pub const MAX_SOURCES: usize = 32;
/// Tamaño máximo de «Local State» (de ahí solo se lee el nombre de cada perfil).
const MAX_LOCAL_STATE: u64 = 8 * 1024 * 1024;
/// Caracteres máximos del nombre visible de un perfil.
const MAX_PROFILE_NAME: usize = 100;

/// Milisegundos entre el 1601-01-01 y el 1970-01-01 (UTC): el origen de las fechas de Chrome.
pub const CHROME_EPOCH_OFFSET_MS: i64 = 11_644_473_600_000;

/// Navegador de origen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Brave,
    Chrome,
}

impl Browser {
    /// Nombre para mostrar.
    pub fn label(self) -> &'static str {
        match self {
            Self::Brave => "Brave",
            Self::Chrome => "Chrome",
        }
    }

    /// Carpeta «User Data» de este navegador dentro de `LOCALAPPDATA`.
    fn user_data(self, local_app_data: &Path) -> PathBuf {
        match self {
            Self::Brave => local_app_data
                .join("BraveSoftware")
                .join("Brave-Browser")
                .join("User Data"),
            Self::Chrome => local_app_data
                .join("Google")
                .join("Chrome")
                .join("User Data"),
        }
    }
}

/// Un perfil de otro navegador del que se puede importar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceProfile {
    pub browser: Browser,
    /// Carpeta del perfil («Default», «Profile 1»…). No se muestra a la persona.
    pub dir: PathBuf,
    /// Nombre visible del perfil.
    pub name: String,
}

impl SourceProfile {
    fn bookmarks_path(&self) -> PathBuf {
        self.dir.join("Bookmarks")
    }

    fn history_path(&self) -> PathBuf {
        self.dir.join("History")
    }

    fn favicons_path(&self) -> PathBuf {
        self.dir.join("Favicons")
    }

    /// ¿Tiene base de íconos de sitio?
    pub fn has_favicons(&self) -> bool {
        self.favicons_path().is_file()
    }

    /// ¿Tiene archivo de marcadores?
    pub fn has_bookmarks(&self) -> bool {
        self.bookmarks_path().is_file()
    }

    /// ¿Tiene archivo de historial?
    pub fn has_history(&self) -> bool {
        self.history_path().is_file()
    }
}

/// Lo que se leyó, en cifras.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportSummary {
    /// Enlaces de marcadores leídos.
    pub bookmarks: usize,
    /// Direcciones del historial leídas.
    pub history_urls: usize,
    /// Visitas leídas.
    pub visits: usize,
    /// Elementos descartados por no cumplir los filtros.
    pub skipped: usize,
}

impl ImportSummary {
    /// Cifras de lo que se leyó de cada parte (la que no se pidió, `None`).
    pub fn of(bookmarks: Option<&BookmarkRead>, history: Option<&HistoryRead>) -> Self {
        Self {
            bookmarks: bookmarks.map_or(0, |b| b.links),
            history_urls: history.map_or(0, |h| h.urls.len()),
            visits: history.map_or(0, |h| h.visits.len()),
            skipped: bookmarks.map_or(0, |b| b.skipped) + history.map_or(0, |h| h.skipped),
        }
    }
}

/// Un marcador o carpeta leído. Va en una lista donde cada elemento aparece después de su
/// carpeta madre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedBookmark {
    /// Posición de su carpeta madre en la misma lista; `None`: va en la raíz de lo importado.
    pub parent: Option<usize>,
    /// `true` si es carpeta.
    pub folder: bool,
    pub title: String,
    /// Solo en enlaces.
    pub url: Option<String>,
}

/// Una dirección del historial leída.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedUrl {
    pub url: String,
    pub title: String,
    /// Visitas que tenía en el navegador de origen.
    pub visit_count: i64,
    /// Última visita, en milisegundos desde 1970 (UTC).
    pub last_visit_ms: i64,
}

/// Una visita leída.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportedVisit {
    /// Posición de su dirección en `HistoryRead::urls`.
    pub url: usize,
    /// Momento, en milisegundos desde 1970 (UTC).
    pub at_ms: i64,
}

/// Por qué falló una lectura. Su texto no lleva rutas, direcciones ni títulos.
#[derive(Debug)]
pub enum ImportError {
    /// No se pudo leer o copiar un archivo.
    Io(io::Error),
    /// El archivo pasa los límites de tamaño o de forma.
    TooLarge(&'static str),
    /// El archivo no tiene la forma esperada.
    Format(&'static str),
    /// Error de SQLite al leer el historial o los íconos.
    Database(rusqlite::Error),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "no se pudo leer un archivo: {e}"),
            Self::TooLarge(what) => write!(f, "demasiado grande: {what}"),
            Self::Format(what) => write!(f, "formato no válido: {what}"),
            Self::Database(e) => write!(f, "error al leer una base de datos: {e}"),
        }
    }
}

impl std::error::Error for ImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Database(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for ImportError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<rusqlite::Error> for ImportError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}

pub type Result<T> = std::result::Result<T, ImportError>;

/// Carpeta de datos locales de Windows (`LOCALAPPDATA`), donde viven Brave y Chrome.
pub fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Perfiles de Brave y de Chrome que hay bajo `local_app_data`, Brave primero. Solo mira los
/// nombres de carpeta y «Local State»; no abre marcadores ni historial.
pub fn detect(local_app_data: &Path) -> Vec<SourceProfile> {
    let mut found = Vec::new();
    for browser in [Browser::Brave, Browser::Chrome] {
        found.extend(detect_in(&browser.user_data(local_app_data), browser));
    }
    found.truncate(MAX_SOURCES);
    found
}

/// Perfiles de un navegador dentro de su carpeta «User Data»: «Default» y «Profile N» que
/// tengan marcadores o historial. «Default» va primero y luego por número.
pub fn detect_in(user_data: &Path, browser: Browser) -> Vec<SourceProfile> {
    let Ok(entries) = fs::read_dir(user_data) else {
        return Vec::new();
    };
    let names = profile_names(user_data);
    let mut found: Vec<(u32, SourceProfile)> = Vec::new();
    for entry in entries.flatten() {
        let folder = entry.file_name();
        let Some(order) = profile_order(&folder) else {
            continue;
        };
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let name = folder
            .to_str()
            .and_then(|key| names.as_ref().and_then(|names| names.name_of(key)))
            .unwrap_or_else(|| folder.to_string_lossy().into_owned());
        let profile = SourceProfile { browser, dir, name };
        if profile.has_bookmarks() || profile.has_history() {
            found.push((order, profile));
        }
    }
    found.sort_by_key(|(order, _)| *order);
    found.into_iter().map(|(_, profile)| profile).collect()
}

/// Orden de una carpeta de perfil si lo es: «Default» 0, «Profile N» N.
fn profile_order(folder: &OsStr) -> Option<u32> {
    let folder = folder.to_str()?;
    if folder == "Default" {
        return Some(0);
    }
    let number = folder.strip_prefix("Profile ")?;
    if number.is_empty() || number.len() > 6 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    number.parse().ok()
}

/// Nombres de perfil de «Local State».
struct ProfileNames(serde_json::Value);

impl ProfileNames {
    fn name_of(&self, folder: &str) -> Option<String> {
        let raw = self
            .0
            .get("profile")?
            .get("info_cache")?
            .get(folder)?
            .get("name")?
            .as_str()?;
        let clean: String = raw
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_PROFILE_NAME)
            .collect();
        let clean = clean.trim();
        (!clean.is_empty()).then(|| clean.to_owned())
    }
}

fn profile_names(user_data: &Path) -> Option<ProfileNames> {
    let bytes = read_limited(&user_data.join("Local State"), MAX_LOCAL_STATE).ok()?;
    serde_json::from_slice(&bytes).ok().map(ProfileNames)
}

/// Lee un archivo entero si no pasa de `max` bytes.
pub(crate) fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    if file.metadata()?.len() > max {
        return Err(ImportError::TooLarge("el archivo supera el límite"));
    }
    let mut bytes = Vec::new();
    // Un archivo que crece mientras se lee tampoco pasa del límite.
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(ImportError::TooLarge("el archivo supera el límite"));
    }
    Ok(bytes)
}

/// ¿La dirección se importa? Solo `http` y `https`, no vacías ni pasadas de
/// [`tn_store::MAX_URL_LEN`], y sin caracteres de control.
pub(crate) fn accept_url(url: &str) -> bool {
    if url.len() > tn_store::MAX_URL_LEN || url.chars().any(hidden_or_space) {
        return false;
    }
    let rest = ["https://", "http://"].iter().find_map(|scheme| {
        let head = url.get(..scheme.len())?;
        head.eq_ignore_ascii_case(scheme)
            .then(|| &url[scheme.len()..])
    });
    let Some(rest) = rest else { return false };
    // Autoridad: hasta la primera `/`, `?` o `#`. Sin usuario ni clave y con host.
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit_once(':')
        .map_or(authority, |(host, port)| {
            if port.chars().all(|c| c.is_ascii_digit()) {
                host
            } else {
                authority
            }
        });
    !authority.contains('@') && !host.is_empty()
}

/// Caracteres que no se aceptan en una dirección importada: de control, espacios y los
/// invisibles de formato (cambio de dirección del texto, ancho cero), que harían que una
/// dirección se vea distinta de lo que es.
fn hidden_or_space(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{061C}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
        )
}

/// Recorta un título a [`tn_store::MAX_TITLE_CHARS`] caracteres.
pub(crate) fn clip_title(title: &str) -> String {
    title.chars().take(tn_store::MAX_TITLE_CHARS).collect()
}

/// Fecha de Chrome (microsegundos desde 1601-01-01 UTC) a milisegundos desde 1970. `None` si
/// no hay fecha (0 o negativa) o es anterior a 1970.
pub fn chrome_to_unix_ms(chrome_us: i64) -> Option<i64> {
    if chrome_us <= 0 {
        return None;
    }
    let ms = chrome_us / 1000 - CHROME_EPOCH_OFFSET_MS;
    (ms >= 0).then_some(ms)
}

/// Lo contrario de [`chrome_to_unix_ms`].
pub fn unix_ms_to_chrome(unix_ms: i64) -> i64 {
    unix_ms
        .saturating_add(CHROME_EPOCH_OFFSET_MS)
        .saturating_mul(1000)
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    use rusqlite::Connection;

    /// Carpeta temporal de una prueba; se borra al soltarla.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("tn-import-prueba-{}-{n}", std::process::id()));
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

    /// Crea `History` con el esquema mínimo de Chrome.
    pub fn create_history(path: &Path) -> Connection {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE urls (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 url LONGVARCHAR,
                 title LONGVARCHAR,
                 visit_count INTEGER DEFAULT 0 NOT NULL,
                 typed_count INTEGER DEFAULT 0 NOT NULL,
                 last_visit_time INTEGER NOT NULL,
                 hidden INTEGER DEFAULT 0 NOT NULL
             );
             CREATE TABLE visits (
                 id INTEGER PRIMARY KEY,
                 url INTEGER NOT NULL,
                 visit_time INTEGER NOT NULL,
                 from_visit INTEGER,
                 transition INTEGER DEFAULT 0 NOT NULL,
                 segment_id INTEGER,
                 visit_duration INTEGER DEFAULT 0 NOT NULL
             );",
        )
        .unwrap();
        conn
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::TempDir;
    use super::*;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"{}").unwrap();
    }

    #[test]
    fn converts_chrome_time_to_unix_milliseconds() {
        let unix_ms = 1_700_000_000_000;
        let chrome = 13_344_473_600_000_000;
        assert_eq!(unix_ms_to_chrome(unix_ms), chrome);
        assert_eq!(chrome_to_unix_ms(chrome), Some(unix_ms));
        // El 1970-01-01 en tiempo de Chrome.
        assert_eq!(chrome_to_unix_ms(CHROME_EPOCH_OFFSET_MS * 1000), Some(0));
        assert_eq!(chrome_to_unix_ms(0), None);
        assert_eq!(chrome_to_unix_ms(-5), None);
        assert_eq!(chrome_to_unix_ms(1_000_000), None, "anterior a 1970");
    }

    #[test]
    fn rejects_hidden_characters_credentials_and_missing_hosts() {
        for good in [
            "https://a.test:8080/x",
            "http://[::1]:80/",
            "https://a.test/b@c",
        ] {
            assert!(accept_url(good), "{good}");
        }
        for bad in [
            "https://a.test/\u{202E}gpj.exe",
            "https://a\u{200B}.test/",
            "https://a.test/ x",
            "https://usuario:clave@a.test/",
            "https://@a.test/",
            "https:///ruta",
            "https://?x=1",
            "https://:80/",
        ] {
            assert!(!accept_url(bad), "{bad:?}");
        }
    }

    #[test]
    fn accepts_only_web_addresses_within_limits() {
        for good in ["https://a.test/", "http://a.test", "HTTPS://A.TEST/x?y=1#z"] {
            assert!(accept_url(good), "{good}");
        }
        let long = format!("https://a.test/{}", "x".repeat(tn_store::MAX_URL_LEN));
        let exact = format!(
            "https://a.test/{}",
            "x".repeat(tn_store::MAX_URL_LEN - "https://a.test/".len())
        );
        assert!(accept_url(&exact));
        for bad in [
            "javascript:alert(1)",
            "chrome://settings",
            "brave://settings",
            "file:///C:/x.html",
            "data:text/html,hola",
            "about:blank",
            "ftp://a.test/",
            "https://",
            "http://",
            "",
            "https://a.test/\u{7}",
            "https://a.test/\nx",
            long.as_str(),
        ] {
            assert!(!accept_url(bad), "{bad:?}");
        }
    }

    #[test]
    fn titles_are_clipped_by_characters() {
        let long = "ñ".repeat(tn_store::MAX_TITLE_CHARS + 10);
        assert_eq!(clip_title(&long).chars().count(), tn_store::MAX_TITLE_CHARS);
        assert_eq!(clip_title("corto"), "corto");
    }

    #[test]
    fn detects_profiles_of_both_browsers_with_their_names() {
        let local = TempDir::new();
        let brave = Browser::Brave.user_data(&local.0);
        let chrome = Browser::Chrome.user_data(&local.0);
        touch(&brave.join("Default").join("Bookmarks"));
        touch(&brave.join("Profile 10").join("History"));
        touch(&brave.join("Profile 2").join("Bookmarks"));
        touch(&brave.join("Profile 3").join("Preferences"));
        touch(&brave.join("System Profile").join("Bookmarks"));
        touch(&brave.join("Profile X").join("Bookmarks"));
        touch(&brave.join("Guest Profile").join("History"));
        fs::write(
            brave.join("Local State"),
            r#"{"profile":{"info_cache":{"Default":{"name":"Persona Uno"},"Profile 2":{"name":"  \u0007 "}}}}"#,
        )
        .unwrap();
        touch(&chrome.join("Default").join("History"));

        let found = detect(&local.0);
        let summary: Vec<(Browser, String)> =
            found.iter().map(|p| (p.browser, p.name.clone())).collect();
        assert_eq!(
            summary,
            [
                (Browser::Brave, "Persona Uno".to_owned()),
                // Nombre vacío tras limpiar: se usa el de la carpeta.
                (Browser::Brave, "Profile 2".to_owned()),
                (Browser::Brave, "Profile 10".to_owned()),
                (Browser::Chrome, "Default".to_owned()),
            ]
        );
        assert!(found[0].has_bookmarks() && !found[0].has_history());
        assert!(!found[2].has_bookmarks() && found[2].has_history());
        assert_eq!(found[3].dir, chrome.join("Default"));
    }

    #[test]
    fn detects_nothing_without_browsers_or_with_a_broken_local_state() {
        let local = TempDir::new();
        assert!(detect(&local.0).is_empty());
        let chrome = Browser::Chrome.user_data(&local.0);
        touch(&chrome.join("Default").join("Bookmarks"));
        fs::write(chrome.join("Local State"), b"no es json").unwrap();
        let found = detect(&local.0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Default");
    }

    #[test]
    fn read_limited_refuses_big_files() {
        let dir = TempDir::new();
        let path = dir.0.join("grande");
        fs::write(&path, vec![b'a'; 11]).unwrap();
        assert!(read_limited(&path, 11).is_ok());
        assert!(matches!(
            read_limited(&path, 10),
            Err(ImportError::TooLarge(_))
        ));
        assert!(matches!(
            read_limited(&dir.0.join("no-existe"), 10),
            Err(ImportError::Io(_))
        ));
    }

    #[test]
    fn error_text_has_no_paths() {
        let err = ImportError::TooLarge("el archivo supera el límite");
        assert_eq!(
            err.to_string(),
            "demasiado grande: el archivo supera el límite"
        );
    }
}

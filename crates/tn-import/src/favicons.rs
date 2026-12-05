//! Íconos de sitio: la base SQLite `Favicons` de Brave y Chrome.
//!
//! Igual que `History`, el navegador de origen la deja bloqueada mientras está abierto: se copia
//! a una carpeta temporal propia, se lee la copia en solo lectura y la carpeta se borra al
//! terminar. Solo se toman imágenes PNG pequeñas; la interfaz las decodifica después con los
//! mismos límites que el ícono que manda una página.

use std::{collections::HashMap, fs};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::{
    ImportError, Result, SourceProfile,
    history::{TempDir, sweep_orphans},
};

/// Mayor tamaño de `Favicons` que se copia.
const MAX_FAVICONS_FILE: u64 = 512 * 1024 * 1024;
/// Suma de bytes de íconos que se leen como máximo en una importación.
const MAX_TOTAL_BYTES: usize = 32 * 1024 * 1024;
/// Firma de un archivo PNG.
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Ícono de cada dirección de `urls`, en el mismo orden: `None` si no tiene, si no es un PNG
/// válido o si se llegó al límite total. Primero busca la dirección exacta y, si no está,
/// cualquier página del mismo sitio. Hace trabajo de disco.
pub fn read_favicons(profile: &SourceProfile, urls: &[&str]) -> Result<Vec<Option<Vec<u8>>>> {
    if urls.is_empty() {
        return Ok(Vec::new());
    }
    let source = profile.favicons_path();
    if fs::metadata(&source)?.len() > MAX_FAVICONS_FILE {
        return Err(ImportError::TooLarge("los íconos superan el límite"));
    }
    // La carpeta se declara antes que la conexión: al salir, primero se cierra el archivo y
    // luego se borra.
    sweep_orphans();
    let temp = TempDir::create()?;
    let copy = temp.0.join("Favicons");
    fs::copy(&source, &copy)?;
    let conn = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    harden(&conn)?;
    read_from(&conn, urls)
}

/// La base de otro navegador es un dato no confiable: no se ejecuta nada de su esquema y las
/// dos tablas que se leen tienen que ser tablas.
fn harden(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "trusted_schema", false)?;
    for table in ["icon_mapping", "favicon_bitmaps"] {
        let kind: Option<String> = conn
            .query_row(
                "SELECT type FROM sqlite_master WHERE name = ?1",
                params![table],
                |row| row.get(0),
            )
            .optional()?;
        if kind.as_deref() != Some("table") {
            return Err(ImportError::Format(
                "los íconos no tienen la forma esperada",
            ));
        }
    }
    Ok(())
}

fn read_from(conn: &Connection, urls: &[&str]) -> Result<Vec<Option<Vec<u8>>>> {
    let max = tn_store::MAX_FAVICON_BYTES as i64;
    // Del tamaño más cercano a 32 px (el ícono se ve a 16 px por 1,5 o 2 de escala), sin bajar
    // de 24 si hay uno más grande.
    let mut exact = conn.prepare(
        "SELECT b.image_data FROM icon_mapping m
         JOIN favicon_bitmaps b ON b.icon_id = m.icon_id
         WHERE m.page_url = ?1 AND length(b.image_data) BETWEEN 8 AND ?2
         ORDER BY b.width < 24, abs(b.width - 32)
         LIMIT 1",
    )?;
    // Cualquier página del sitio: las direcciones entre «origen/» y «origen0» («0» sigue a «/»),
    // un rango que usa el índice de `page_url`.
    let mut by_site = conn.prepare(
        "SELECT b.image_data FROM icon_mapping m
         JOIN favicon_bitmaps b ON b.icon_id = m.icon_id
         WHERE m.page_url >= ?1 AND m.page_url < ?2 AND length(b.image_data) BETWEEN 8 AND ?3
         ORDER BY b.width < 24, abs(b.width - 32)
         LIMIT 1",
    )?;
    let mut sites: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    let mut total = 0usize;
    let mut found = Vec::with_capacity(urls.len());
    for url in urls {
        if total >= MAX_TOTAL_BYTES {
            found.push(None);
            continue;
        }
        let mut icon: Option<Vec<u8>> = exact
            .query_row(params![url, max], |row| row.get(0))
            .optional()?
            .filter(|bytes: &Vec<u8>| is_png(bytes));
        if icon.is_none()
            && let Some(origin) = origin_of(url)
        {
            icon = match sites.get(origin) {
                Some(cached) => cached.clone(),
                None => {
                    let site: Option<Vec<u8>> = by_site
                        .query_row(
                            params![format!("{origin}/"), format!("{origin}0"), max],
                            |row| row.get(0),
                        )
                        .optional()?
                        .filter(|bytes: &Vec<u8>| is_png(bytes));
                    sites.insert(origin.to_owned(), site.clone());
                    site
                }
            };
        }
        if let Some(bytes) = &icon {
            total += bytes.len();
        }
        found.push(icon);
    }
    Ok(found)
}

fn is_png(bytes: &[u8]) -> bool {
    bytes.len() <= tn_store::MAX_FAVICON_BYTES && bytes.starts_with(PNG_SIGNATURE)
}

/// «esquema://autoridad» de una dirección ya aceptada por [`crate::accept_url`].
fn origin_of(url: &str) -> Option<&str> {
    let start = url.find("://")? + 3;
    let end = url[start..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |i| start + i);
    (end > start).then(|| &url[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Browser, testutil::TempDir as TestDir};

    const PNG_A: &[u8] = b"\x89PNG\r\n\x1a\nAAAA";
    const PNG_B: &[u8] = b"\x89PNG\r\n\x1a\nBBBB";

    fn profile(dir: &TestDir) -> SourceProfile {
        SourceProfile {
            browser: Browser::Brave,
            dir: dir.0.clone(),
            name: "Default".into(),
        }
    }

    /// `Favicons` con el esquema mínimo de Chrome.
    fn create(dir: &TestDir) -> Connection {
        let conn = Connection::open(dir.0.join("Favicons")).unwrap();
        conn.execute_batch(
            "CREATE TABLE favicons (id INTEGER PRIMARY KEY, url LONGVARCHAR NOT NULL);
             CREATE TABLE favicon_bitmaps (
                 id INTEGER PRIMARY KEY,
                 icon_id INTEGER NOT NULL,
                 image_data BLOB,
                 width INTEGER DEFAULT 0,
                 height INTEGER DEFAULT 0
             );
             CREATE TABLE icon_mapping (
                 id INTEGER PRIMARY KEY,
                 page_url LONGVARCHAR NOT NULL,
                 icon_id INTEGER
             );
             CREATE INDEX icon_mapping_page_url_idx ON icon_mapping(page_url);",
        )
        .unwrap();
        conn
    }

    fn add(conn: &Connection, page: &str, icon: i64, width: i64, data: &[u8]) {
        conn.execute(
            "INSERT INTO favicon_bitmaps (icon_id, image_data, width, height) VALUES (?1, ?2, ?3, ?3)",
            params![icon, data, width],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO icon_mapping (page_url, icon_id) VALUES (?1, ?2)",
            params![page, icon],
        )
        .unwrap();
    }

    #[test]
    fn picks_the_exact_page_then_the_site_and_the_size_near_32() {
        let dir = TestDir::new();
        let conn = create(&dir);
        add(&conn, "https://a.test/x", 1, 16, PNG_B);
        add(&conn, "https://a.test/x", 1, 32, PNG_A);
        add(&conn, "https://b.test/inicio", 2, 16, PNG_B);
        // No es PNG: se descarta.
        add(&conn, "https://c.test/", 3, 32, b"<svg></svg>");
        // Otro sitio que empieza igual no cuenta como el mismo.
        add(&conn, "https://b.test.evil/", 4, 32, PNG_A);
        drop(conn);
        let urls = [
            "https://a.test/x",
            "https://b.test/otra?y=1",
            "https://c.test/",
            "https://d.test/",
            "https://b.test",
        ];
        let icons = read_favicons(&profile(&dir), &urls).unwrap();
        assert_eq!(
            icons,
            [
                Some(PNG_A.to_vec()),
                Some(PNG_B.to_vec()),
                None,
                None,
                Some(PNG_B.to_vec()),
            ]
        );
    }

    #[test]
    fn a_view_instead_of_a_table_is_rejected() {
        let dir = TestDir::new();
        let conn = Connection::open(dir.0.join("Favicons")).unwrap();
        conn.execute_batch(
            "CREATE TABLE favicon_bitmaps (id INTEGER PRIMARY KEY, icon_id INTEGER, image_data BLOB, width INTEGER);
             CREATE VIEW icon_mapping AS SELECT 1 AS id, 'https://a.test/' AS page_url, 1 AS icon_id;",
        )
        .unwrap();
        drop(conn);
        assert!(matches!(
            read_favicons(&profile(&dir), &["https://a.test/"]),
            Err(ImportError::Format(_))
        ));
    }

    #[test]
    fn big_images_are_skipped() {
        let dir = TestDir::new();
        let conn = create(&dir);
        let mut big = PNG_A.to_vec();
        big.resize(tn_store::MAX_FAVICON_BYTES + 1, 0);
        add(&conn, "https://a.test/", 1, 32, &big);
        drop(conn);
        assert_eq!(
            read_favicons(&profile(&dir), &["https://a.test/"]).unwrap(),
            [None]
        );
    }

    #[test]
    fn origin_stops_at_the_path_query_or_fragment() {
        assert_eq!(origin_of("https://a.test/x"), Some("https://a.test"));
        assert_eq!(
            origin_of("http://a.test:8080?q"),
            Some("http://a.test:8080")
        );
        assert_eq!(origin_of("https://a.test#f"), Some("https://a.test"));
        assert_eq!(origin_of("https://a.test"), Some("https://a.test"));
        assert_eq!(origin_of("https:///x"), None);
    }
}

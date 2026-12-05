//! Inserción masiva de lo importado desde otros navegadores.
//!
//! Los tipos de entrada son simples y propios de este crate: quien importa (`tn-app`) convierte
//! lo que leyó `tn-import` a estos tipos. Cada función corre en UNA transacción: o entra todo
//! o no entra nada. Los datos que no pasan los límites del almacén se cuentan como omitidos;
//! nunca se registran direcciones ni títulos.

use std::collections::HashSet;

use rusqlite::{OptionalExtension, Transaction, params};

use crate::{Result, Store, check_url, clip_title};

/// Nombre de una carpeta que llegó sin nombre.
const UNNAMED_FOLDER: &str = "Sin nombre";
/// Subcarpeta con la barra de origen dentro de la carpeta «Importado de …» de las versiones
/// anteriores a la 1.2.
const LEGACY_BAR_TITLE: &str = "Barra de marcadores";
/// Niveles de carpetas que se unen como máximo al desarmar la carpeta vieja.
const MAX_MERGE_DEPTH: u32 = 64;

/// Un marcador o carpeta por importar. Va en una lista donde cada elemento aparece después de
/// su carpeta madre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportBookmark {
    /// Posición, dentro de la misma lista, de la carpeta que lo contiene. `None` o una posición
    /// que no es anterior: queda en la raíz (la barra de marcadores).
    pub parent: Option<usize>,
    /// `true` si es carpeta.
    pub folder: bool,
    pub title: String,
    /// Solo en enlaces.
    pub url: Option<String>,
    /// Ícono del sitio (PNG), solo en enlaces. Uno de más de [`crate::MAX_FAVICON_BYTES`] no se
    /// guarda.
    pub favicon: Option<Vec<u8>>,
}

/// Qué pasó con los marcadores de una importación.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BookmarkImport {
    /// Enlaces nuevos guardados.
    pub links: usize,
    /// Carpetas nuevas creadas (incluida la de la importación, si no existía).
    pub folders: usize,
    /// Enlaces que ya estaban en la carpeta de la importación.
    pub duplicates: usize,
    /// Enlaces con una dirección que el almacén no guarda.
    pub skipped: usize,
}

/// Una dirección del historial por importar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportUrl {
    pub url: String,
    pub title: String,
    /// Visitas que tenía en el navegador de origen.
    pub visit_count: i64,
    /// Última visita, en milisegundos desde 1970 (UTC).
    pub last_visit: i64,
}

/// Una visita por importar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportVisit {
    /// Posición de su dirección en la lista de [`ImportUrl`].
    pub url: usize,
    /// Momento, en milisegundos desde 1970 (UTC).
    pub at: i64,
}

/// Qué pasó con el historial de una importación.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryImport {
    /// Direcciones que no estaban y se crearon.
    pub urls_added: usize,
    /// Direcciones que ya estaban y se unieron.
    pub urls_merged: usize,
    /// Visitas nuevas guardadas.
    pub visits: usize,
    /// Direcciones que el almacén no guarda.
    pub skipped: usize,
}

/// Nombre de carpeta listo para guardar: recortado, y con un nombre por omisión si está vacío.
fn folder_name(title: &str) -> &str {
    let title = title.trim();
    if title.is_empty() {
        UNNAMED_FOLDER
    } else {
        clip_title(title)
    }
}

/// Carpeta hija de `parent` con ese título exacto, si ya existe.
fn find_folder(tx: &Transaction<'_>, parent: Option<i64>, title: &str) -> Result<Option<i64>> {
    Ok(tx
        .prepare_cached(
            "SELECT id FROM bookmarks
             WHERE parent_id IS ?1 AND kind = 0 AND title = ?2
             ORDER BY id LIMIT 1",
        )?
        .query_row(params![parent, title], |r| r.get(0))
        .optional()?)
}

/// Crea una carpeta (`kind` 0) o un enlace (`kind` 1) al final de `parent`.
fn insert_bookmark(
    tx: &Transaction<'_>,
    parent: Option<i64>,
    kind: i64,
    title: &str,
    url: Option<&str>,
    favicon: Option<&[u8]>,
    now: i64,
) -> Result<i64> {
    Ok(tx
        .prepare_cached(
            "INSERT INTO bookmarks (parent_id, kind, title, url, favicon, position, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5,
                     (SELECT coalesce(max(position) + 1, 0) FROM bookmarks WHERE parent_id IS ?1),
                     ?6)
             RETURNING id",
        )?
        .query_row(
            params![parent, kind, clip_title(title), url, favicon, now],
            |r| r.get(0),
        )?)
}

/// A los enlaces con esa dirección que no tienen ícono (en cualquier carpeta) les pone
/// `favicon`. Devuelve cuántos cambió.
pub(crate) fn fill_missing_favicon(
    conn: &rusqlite::Connection,
    url: &str,
    favicon: &[u8],
) -> Result<usize> {
    if favicon.is_empty() || favicon.len() > crate::MAX_FAVICON_BYTES {
        return Ok(0);
    }
    Ok(conn
        .prepare_cached(
            "UPDATE bookmarks SET favicon = ?2
             WHERE kind = 1 AND url = ?1 AND favicon IS NULL",
        )?
        .execute(params![url, favicon])?)
}

/// Un marcador al desarmar la carpeta vieja: (id, es carpeta, título, dirección).
type Node = (i64, bool, String, Option<String>);

/// Hijos de `parent` en orden.
fn children_of(tx: &Transaction<'_>, parent: i64) -> Result<Vec<Node>> {
    let mut statement = tx.prepare_cached(
        "SELECT id, kind, title, url FROM bookmarks WHERE parent_id = ?1 ORDER BY position, id",
    )?;
    let rows = statement
        .query_map(params![parent], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)? == 0,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Pasa el marcador `id` al final de `parent`. Si ahí ya hay una carpeta con el mismo nombre,
/// une su contenido con ella; si ya hay un enlace con la misma dirección, este sobra y se
/// quita (pasándole su ícono al que queda si no tenía).
fn move_into(
    tx: &Transaction<'_>,
    (id, is_folder, title, url): Node,
    parent: Option<i64>,
    depth: u32,
) -> Result<()> {
    if is_folder && depth < MAX_MERGE_DEPTH {
        if let Some(existing) = find_folder(tx, parent, &title)?.filter(|&e| e != id) {
            for child in children_of(tx, id)? {
                move_into(tx, child, Some(existing), depth + 1)?;
            }
            tx.prepare_cached("DELETE FROM bookmarks WHERE id = ?1")?
                .execute(params![id])?;
            return Ok(());
        }
    } else if let Some(url) = &url {
        let twin: Option<i64> = tx
            .prepare_cached(
                "SELECT id FROM bookmarks
                 WHERE parent_id IS ?1 AND kind = 1 AND url = ?2 AND id <> ?3 LIMIT 1",
            )?
            .query_row(params![parent, url, id], |r| r.get(0))
            .optional()?;
        if let Some(twin) = twin {
            tx.prepare_cached(
                "UPDATE bookmarks SET favicon = (SELECT favicon FROM bookmarks WHERE id = ?2)
                 WHERE id = ?1 AND favicon IS NULL",
            )?
            .execute(params![twin, id])?;
            tx.prepare_cached("DELETE FROM bookmarks WHERE id = ?1")?
                .execute(params![id])?;
            return Ok(());
        }
    }
    tx.prepare_cached(
        "UPDATE bookmarks SET parent_id = ?2,
             position = (SELECT coalesce(max(position) + 1, 0) FROM bookmarks WHERE parent_id IS ?2)
         WHERE id = ?1",
    )?
    .execute(params![id, parent])?;
    Ok(())
}

/// Enlaces que ya existen, como (carpeta, dirección).
fn existing_links(tx: &Transaction<'_>) -> Result<HashSet<(Option<i64>, String)>> {
    let mut statement = tx.prepare_cached("SELECT parent_id, url FROM bookmarks WHERE kind = 1")?;
    let found = statement
        .query_map([], |r| {
            Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<HashSet<(Option<i64>, String)>>>()?;
    Ok(found)
}

impl Store {
    /// Desarma la carpeta `folder_title` («Importado de Brave», «Importado de Chrome») que
    /// creaban las versiones anteriores a la 1.2: lo de su subcarpeta «Barra de marcadores» pasa
    /// a la raíz (la barra) y lo demás también, uniendo carpetas con el mismo nombre. No se
    /// pierde nada: un enlace solo se quita si ya está la misma dirección en la misma carpeta.
    /// Devuelve si encontró la carpeta.
    pub fn unwrap_legacy_import(&mut self, folder_title: &str) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let Some(wrapper) = find_folder(&tx, None, folder_name(folder_title))? else {
            return Ok(false);
        };
        for child in children_of(&tx, wrapper)? {
            if child.1 && child.2 == LEGACY_BAR_TITLE {
                let bar = child.0;
                for item in children_of(&tx, bar)? {
                    move_into(&tx, item, None, 1)?;
                }
                if children_of(&tx, bar)?.is_empty() {
                    tx.execute("DELETE FROM bookmarks WHERE id = ?1", params![bar])?;
                }
            } else {
                move_into(&tx, child, None, 1)?;
            }
        }
        if children_of(&tx, wrapper)?.is_empty() {
            tx.execute("DELETE FROM bookmarks WHERE id = ?1", params![wrapper])?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Pone `favicon` a los marcadores con dirección `url` que no tienen ícono (al visitar la
    /// página). Devuelve cuántos cambió; uno de más de [`crate::MAX_FAVICON_BYTES`] no se guarda.
    pub fn fill_bookmark_favicon(&self, url: &str, favicon: &[u8]) -> Result<usize> {
        fill_missing_favicon(&self.conn, url, favicon)
    }

    /// Guarda marcadores importados. Los de primer nivel (`parent` en `None`) quedan en la raíz,
    /// que es la barra de marcadores; las carpetas se crean dentro, o se reutilizan si ya hay
    /// una con el mismo nombre en el mismo lugar. Un enlace con la misma dirección en la misma
    /// carpeta no se repite: importar dos veces lo mismo no duplica nada. Con `items` vacío no
    /// crea nada.
    pub fn import_bookmarks(
        &mut self,
        items: &[ImportBookmark],
        now: i64,
    ) -> Result<BookmarkImport> {
        let mut counts = BookmarkImport::default();
        if items.is_empty() {
            return Ok(counts);
        }
        let tx = self.conn.transaction()?;
        let mut known = existing_links(&tx)?;
        // Carpeta donde quedó cada elemento (o, en un enlace, donde quedaría); `None`, la raíz.
        let mut placed: Vec<Option<i64>> = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let parent = item.parent.filter(|&p| p < i).and_then(|p| placed[p]);
            if item.folder {
                let title = folder_name(&item.title);
                let id = match find_folder(&tx, parent, title)? {
                    Some(id) => id,
                    None => {
                        counts.folders += 1;
                        insert_bookmark(&tx, parent, 0, title, None, None, now)?
                    }
                };
                placed.push(Some(id));
                continue;
            }
            placed.push(parent);
            let Some(url) = item.url.as_deref() else {
                counts.skipped += 1;
                continue;
            };
            if check_url(url).is_err() {
                counts.skipped += 1;
                continue;
            }
            let favicon = item
                .favicon
                .as_deref()
                .filter(|bytes| !bytes.is_empty() && bytes.len() <= crate::MAX_FAVICON_BYTES);
            if !known.insert((parent, url.to_owned())) {
                counts.duplicates += 1;
                // Importar de nuevo le pone el ícono a lo que se trajo antes sin él.
                if let Some(favicon) = favicon {
                    fill_missing_favicon(&tx, url, favicon)?;
                }
                continue;
            }
            insert_bookmark(&tx, parent, 1, &item.title, Some(url), favicon, now)?;
            counts.links += 1;
        }
        tx.commit()?;
        Ok(counts)
    }

    /// Une el historial importado con el existente. Una dirección que ya estaba conserva su
    /// título (salvo que esté vacío) y su fecha más reciente. Las visitas se agregan sin repetir
    /// una que ya tenga la misma dirección y el mismo momento; a una dirección que ya estaba se
    /// le suman las visitas realmente nuevas. Importar dos veces lo mismo no cambia nada la
    /// segunda vez.
    pub fn import_history(
        &mut self,
        urls: &[ImportUrl],
        visits: &[ImportVisit],
    ) -> Result<HistoryImport> {
        let mut counts = HistoryImport::default();
        let tx = self.conn.transaction()?;
        // Id de cada dirección importada (`None`: no se guarda) y si la creó esta importación.
        let mut ids: Vec<Option<i64>> = Vec::with_capacity(urls.len());
        let mut created = vec![false; urls.len()];
        let mut fresh_visits = vec![0_i64; urls.len()];
        for (i, entry) in urls.iter().enumerate() {
            if check_url(&entry.url).is_err() || entry.last_visit < 0 {
                counts.skipped += 1;
                ids.push(None);
                continue;
            }
            let title = clip_title(&entry.title);
            let found: Option<i64> = tx
                .prepare_cached("SELECT id FROM history_urls WHERE url = ?1")?
                .query_row(params![entry.url], |r| r.get(0))
                .optional()?;
            if let Some(id) = found {
                tx.prepare_cached(
                    "UPDATE history_urls
                     SET last_visit = max(last_visit, ?2),
                         title = CASE WHEN title = '' THEN ?3 ELSE title END
                     WHERE id = ?1",
                )?
                .execute(params![id, entry.last_visit, title])?;
                counts.urls_merged += 1;
                ids.push(Some(id));
            } else {
                let id: i64 = tx
                    .prepare_cached(
                        "INSERT INTO history_urls
                             (url, bare, title, visit_count, typed_count, last_visit)
                         VALUES (?1, ?2, ?3, ?4, 0, ?5)
                         RETURNING id",
                    )?
                    .query_row(
                        params![
                            entry.url,
                            crate::history::bare(&entry.url),
                            title,
                            entry.visit_count.clamp(1, 1_000_000),
                            entry.last_visit
                        ],
                        |r| r.get(0),
                    )?;
                created[i] = true;
                counts.urls_added += 1;
                ids.push(Some(id));
            }
        }
        for visit in visits {
            let Some(Some(id)) = ids.get(visit.url).copied() else {
                continue;
            };
            if visit.at < 0 {
                continue;
            }
            let exists: bool = tx
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM history_visits WHERE url_id = ?1 AND at = ?2)",
                )?
                .query_row(params![id, visit.at], |r| r.get(0))?;
            if exists {
                continue;
            }
            // Contexto 0 (principal) y transición «enlace»: de dónde vino no se sabe más.
            tx.prepare_cached(
                "INSERT INTO history_visits (url_id, context_id, at, transition)
                 VALUES (?1, 0, ?2, 0)",
            )?
            .execute(params![id, visit.at])?;
            counts.visits += 1;
            if !created[visit.url] {
                fresh_visits[visit.url] += 1;
            }
        }
        for (i, extra) in fresh_visits.iter().enumerate() {
            if *extra == 0 {
                continue;
            }
            if let Some(Some(id)) = ids.get(i).copied() {
                tx.prepare_cached(
                    "UPDATE history_urls SET visit_count = visit_count + ?2 WHERE id = ?1",
                )?
                .execute(params![id, extra])?;
            }
        }
        tx.commit()?;
        Ok(counts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BookmarkKind, Transition};

    fn folder(parent: Option<usize>, title: &str) -> ImportBookmark {
        ImportBookmark {
            parent,
            folder: true,
            title: title.into(),
            url: None,
            favicon: None,
        }
    }

    fn link(parent: Option<usize>, title: &str, url: &str) -> ImportBookmark {
        ImportBookmark {
            parent,
            folder: false,
            title: title.into(),
            url: Some(url.into()),
            favicon: None,
        }
    }

    fn sample() -> Vec<ImportBookmark> {
        vec![
            link(None, "Uno", "https://uno.test/"),      // 0
            folder(None, "Trabajo"),                     // 1
            link(Some(1), "Dos", "https://dos.test/"),   // 2
            folder(None, "Otros marcadores"),            // 3
            link(Some(3), "Tres", "https://tres.test/"), // 4
        ]
    }

    #[test]
    fn imports_the_bar_into_the_root() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .add_bookmark_link(None, "Mío", "https://mio.test/", None, 1)
            .unwrap();
        let counts = store.import_bookmarks(&sample(), 100).unwrap();
        assert_eq!(
            counts,
            BookmarkImport {
                links: 3,
                folders: 2,
                duplicates: 0,
                skipped: 0
            }
        );
        // Lo importado va después de lo que ya estaba en la barra.
        let root = store.bookmark_children(None).unwrap();
        let titles: Vec<&str> = root.iter().map(|b| b.title.as_str()).collect();
        assert_eq!(titles, ["Mío", "Uno", "Trabajo", "Otros marcadores"]);
        assert_eq!(root[1].url.as_deref(), Some("https://uno.test/"));
        assert_eq!(root[2].kind, BookmarkKind::Folder);
        let work = store.bookmark_children(Some(root[2].id)).unwrap();
        assert_eq!(work[0].url.as_deref(), Some("https://dos.test/"));
        assert_eq!(work[0].created_at, 100);
    }

    #[test]
    fn importing_twice_adds_nothing_the_second_time() {
        let mut store = Store::open_in_memory().unwrap();
        store.import_bookmarks(&sample(), 1).unwrap();
        let again = store.import_bookmarks(&sample(), 2).unwrap();
        assert_eq!(
            again,
            BookmarkImport {
                links: 0,
                folders: 0,
                duplicates: 3,
                skipped: 0
            }
        );
        assert_eq!(store.bookmark_children(None).unwrap().len(), 3);
        assert_eq!(
            store.bookmarks_for_url("https://dos.test/").unwrap().len(),
            1
        );
    }

    #[test]
    fn keeps_the_favicon_and_fills_it_on_a_second_import() {
        let mut store = Store::open_in_memory().unwrap();
        // Primera importación sin íconos, como las de antes.
        store.import_bookmarks(&sample(), 1).unwrap();
        let mut items = sample();
        items[0].favicon = Some(b"\x89PNG uno".to_vec());
        items[2].favicon = Some(vec![0; crate::MAX_FAVICON_BYTES + 1]);
        items.push(ImportBookmark {
            favicon: Some(b"\x89PNG cuatro".to_vec()),
            ..link(None, "Cuatro", "https://cuatro.test/")
        });
        store.import_bookmarks(&items, 2).unwrap();
        let root = store.bookmark_children(None).unwrap();
        assert_eq!(root[0].favicon.as_deref(), Some(&b"\x89PNG uno"[..]));
        assert_eq!(root[3].favicon.as_deref(), Some(&b"\x89PNG cuatro"[..]));
        // El demasiado grande no se guarda.
        let work = store.bookmark_children(Some(root[1].id)).unwrap();
        assert_eq!(work[0].favicon, None);
        // Uno que ya tiene ícono no se cambia.
        items[0].favicon = Some(b"\x89PNG otro".to_vec());
        store.import_bookmarks(&items, 3).unwrap();
        let root = store.bookmark_children(None).unwrap();
        assert_eq!(root[0].favicon.as_deref(), Some(&b"\x89PNG uno"[..]));
    }

    /// Lo que dejaba la versión 1.1: todo dentro de «Importado de Brave».
    fn legacy_store() -> Store {
        let mut store = Store::open_in_memory().unwrap();
        let wrapper = store
            .add_bookmark_folder(None, "Importado de Brave", 1)
            .unwrap();
        let bar = store
            .add_bookmark_folder(Some(wrapper), "Barra de marcadores", 1)
            .unwrap();
        store
            .add_bookmark_link(Some(bar), "Uno", "https://uno.test/", None, 1)
            .unwrap();
        let work = store.add_bookmark_folder(Some(bar), "Trabajo", 1).unwrap();
        store
            .add_bookmark_link(Some(work), "Dos", "https://dos.test/", None, 1)
            .unwrap();
        let other = store
            .add_bookmark_folder(Some(wrapper), "Otros marcadores", 1)
            .unwrap();
        store
            .add_bookmark_link(Some(other), "Tres", "https://tres.test/", None, 1)
            .unwrap();
        store
    }

    #[test]
    fn the_old_import_folder_is_unwrapped_into_the_bar() {
        let mut store = legacy_store();
        store
            .add_bookmark_link(None, "Mío", "https://mio.test/", None, 1)
            .unwrap();
        assert!(store.unwrap_legacy_import("Importado de Brave").unwrap());
        let root = store.bookmark_children(None).unwrap();
        let titles: Vec<&str> = root.iter().map(|b| b.title.as_str()).collect();
        assert_eq!(titles, ["Mío", "Uno", "Trabajo", "Otros marcadores"]);
        // Reimportar lo mismo ya no agrega nada y pone los íconos.
        let mut items = sample();
        for item in &mut items {
            if item.url.is_some() {
                item.favicon = Some(b"\x89PNG".to_vec());
            }
        }
        let counts = store.import_bookmarks(&items, 2).unwrap();
        assert_eq!((counts.links, counts.folders, counts.duplicates), (0, 0, 3));
        let root = store.bookmark_children(None).unwrap();
        assert_eq!(root.len(), 4);
        assert!(root[1].favicon.is_some());
        let work = store.bookmark_children(Some(root[2].id)).unwrap();
        assert!(work[0].favicon.is_some());
        assert!(!store.unwrap_legacy_import("Importado de Brave").unwrap());
    }

    #[test]
    fn unwrapping_merges_with_folders_that_already_exist() {
        let mut store = legacy_store();
        let other = store
            .add_bookmark_folder(None, "Otros marcadores", 1)
            .unwrap();
        store
            .add_bookmark_link(Some(other), "Tres", "https://tres.test/", Some(b"ico"), 1)
            .unwrap();
        store.unwrap_legacy_import("Importado de Brave").unwrap();
        let root = store.bookmark_children(None).unwrap();
        let titles: Vec<&str> = root.iter().map(|b| b.title.as_str()).collect();
        assert_eq!(titles, ["Otros marcadores", "Uno", "Trabajo"]);
        let inside = store.bookmark_children(Some(other)).unwrap();
        assert_eq!(inside.len(), 1, "el enlace repetido no se duplica");
    }

    #[test]
    fn visiting_a_page_fills_the_missing_favicon_everywhere() {
        let mut store = legacy_store();
        store
            .add_bookmark_link(None, "Uno otra vez", "https://uno.test/", Some(b"ya"), 1)
            .unwrap();
        assert_eq!(
            store
                .fill_bookmark_favicon("https://uno.test/", b"nuevo")
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .fill_bookmark_favicon("https://uno.test/", b"otro")
                .unwrap(),
            0
        );
        let marks = store.bookmarks_for_url("https://uno.test/").unwrap();
        let icons: Vec<Option<&[u8]>> = marks.iter().map(|b| b.favicon.as_deref()).collect();
        assert!(icons.contains(&Some(&b"nuevo"[..])) && icons.contains(&Some(&b"ya"[..])));
        let big = vec![0; crate::MAX_FAVICON_BYTES + 1];
        assert_eq!(
            store
                .fill_bookmark_favicon("https://dos.test/", &big)
                .unwrap(),
            0
        );
    }

    #[test]
    fn same_url_in_another_folder_is_not_a_duplicate() {
        let mut store = Store::open_in_memory().unwrap();
        let mine = store.add_bookmark_folder(None, "Mía", 1).unwrap();
        store
            .add_bookmark_link(Some(mine), "Mío", "https://uno.test/", None, 1)
            .unwrap();
        let counts = store.import_bookmarks(&sample(), 2).unwrap();
        assert_eq!(counts.links, 3);
        assert_eq!(
            store.bookmarks_for_url("https://uno.test/").unwrap().len(),
            2
        );
    }

    #[test]
    fn skips_bad_links_and_repairs_bad_parents() {
        let mut store = Store::open_in_memory().unwrap();
        let long = format!("https://a.test/{}", "x".repeat(crate::MAX_URL_LEN));
        let items = vec![
            folder(None, "Importado"),
            link(Some(0), "Sin madre", "https://a.test/"),
            // Una madre que no es anterior (aquí, él mismo) cae en la raíz.
            link(Some(2), "Madre rara", "https://b.test/"),
            link(Some(0), "Larga", &long),
            ImportBookmark {
                parent: Some(0),
                folder: false,
                title: "Sin dirección".into(),
                url: None,
                favicon: None,
            },
            folder(Some(0), "   "),
        ];
        let counts = store.import_bookmarks(&items, 5).unwrap();
        assert_eq!(counts.links, 2);
        assert_eq!(counts.skipped, 2);
        let root = store.bookmark_children(None).unwrap();
        assert_eq!(root.len(), 2);
        assert_eq!(root[1].url.as_deref(), Some("https://b.test/"));
        let kids = store.bookmark_children(Some(root[0].id)).unwrap();
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[1].title, "Sin nombre");
    }

    #[test]
    fn empty_bookmark_list_creates_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let counts = store.import_bookmarks(&[], 1).unwrap();
        assert_eq!(counts, BookmarkImport::default());
        assert!(store.bookmark_children(None).unwrap().is_empty());
    }

    fn url(url: &str, title: &str, count: i64, last: i64) -> ImportUrl {
        ImportUrl {
            url: url.into(),
            title: title.into(),
            visit_count: count,
            last_visit: last,
        }
    }

    #[test]
    fn imports_history_and_merges_with_existing_urls() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .record_visit("https://uno.test/", Some(""), 0, Transition::Typed, 5000)
            .unwrap();
        let urls = vec![
            url("https://uno.test/", "Uno", 10, 9000),
            url("https://dos.test/Pagina", "Dos", 4, 7000),
            url("", "Vacía", 1, 1),
        ];
        let visits = vec![
            ImportVisit { url: 0, at: 8000 },
            ImportVisit { url: 0, at: 9000 },
            ImportVisit { url: 1, at: 7000 },
            ImportVisit { url: 1, at: 6500 },
            ImportVisit { url: 2, at: 1 },
            ImportVisit { url: 99, at: 1 },
        ];
        let counts = store.import_history(&urls, &visits).unwrap();
        assert_eq!(
            counts,
            HistoryImport {
                urls_added: 1,
                urls_merged: 1,
                visits: 4,
                skipped: 1
            }
        );
        let uno = store.history_entry("https://uno.test/").unwrap().unwrap();
        assert_eq!(uno.title, "Uno", "el título vacío se completa");
        assert_eq!(uno.last_visit, 9000);
        assert_eq!(uno.visit_count, 3, "1 propia + 2 visitas nuevas");
        assert_eq!(uno.typed_count, 1);
        let dos = store
            .history_entry("https://dos.test/Pagina")
            .unwrap()
            .unwrap();
        assert_eq!(
            dos.visit_count, 4,
            "una dirección nueva trae su cuenta de origen"
        );
        assert_eq!(dos.last_visit, 7000);
        // Se puede sugerir por lo escrito: `bare` quedó bien.
        assert_eq!(store.suggest_history("dos.test", 5).unwrap().len(), 1);
    }

    #[test]
    fn existing_title_wins_and_history_import_is_idempotent() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .record_visit(
                "https://uno.test/",
                Some("Mi título"),
                0,
                Transition::Link,
                100,
            )
            .unwrap();
        let urls = vec![url("https://uno.test/", "Otro título", 2, 50)];
        let visits = vec![ImportVisit { url: 0, at: 50 }];
        let first = store.import_history(&urls, &visits).unwrap();
        assert_eq!(first.visits, 1);
        let second = store.import_history(&urls, &visits).unwrap();
        assert_eq!(second.visits, 0);
        assert_eq!(second.urls_merged, 1);
        let entry = store.history_entry("https://uno.test/").unwrap().unwrap();
        assert_eq!(entry.title, "Mi título");
        assert_eq!(entry.last_visit, 100, "la fecha más reciente se conserva");
        assert_eq!(entry.visit_count, 2, "1 propia + 1 nueva, una sola vez");
    }

    #[test]
    fn history_import_rejects_negative_dates_and_oversized_urls() {
        let mut store = Store::open_in_memory().unwrap();
        let long = format!("https://a.test/{}", "x".repeat(crate::MAX_URL_LEN));
        let urls = vec![
            url("https://a.test/", "A", 1, -5),
            url(&long, "Larga", 1, 10),
            url("https://b.test/", "B", 0, 10),
        ];
        let counts = store
            .import_history(&urls, &[ImportVisit { url: 2, at: -1 }])
            .unwrap();
        assert_eq!(counts.skipped, 2);
        assert_eq!(counts.urls_added, 1);
        assert_eq!(counts.visits, 0);
        let b = store.history_entry("https://b.test/").unwrap().unwrap();
        assert_eq!(b.visit_count, 1, "nunca menos de una visita");
    }

    #[test]
    fn imported_history_shows_in_the_history_list() {
        let mut store = Store::open_in_memory().unwrap();
        let urls = vec![
            url("https://a.test/", "A", 1, 10),
            url("https://b.test/", "B", 1, 20),
        ];
        store.import_history(&urls, &[]).unwrap();
        let list = store.recent_history(0, 10).unwrap();
        let got: Vec<&str> = list.iter().map(|e| e.url.as_str()).collect();
        assert_eq!(got, ["https://b.test/", "https://a.test/"]);
    }
}

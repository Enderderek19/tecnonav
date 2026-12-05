//! Marcadores: árbol de carpetas y enlaces. `parent_id` nulo es la raíz.

use rusqlite::{OptionalExtension, Row, params};

use crate::{Result, Store, StoreError, check_url, clip_title};

/// Carpeta o enlace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookmarkKind {
    Folder = 0,
    Link = 1,
}

/// Un marcador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub kind: BookmarkKind,
    pub title: String,
    /// Solo en enlaces.
    pub url: Option<String>,
    pub position: i64,
    /// Milisegundos desde 1970 (UTC).
    pub created_at: i64,
    /// Ícono del sitio (bytes de imagen); `None` si el marcador no tiene.
    pub favicon: Option<Vec<u8>>,
}

impl Bookmark {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Self> {
        let kind = if r.get::<_, i64>(2)? == 0 {
            BookmarkKind::Folder
        } else {
            BookmarkKind::Link
        };
        Ok(Self {
            id: r.get(0)?,
            parent_id: r.get(1)?,
            kind,
            title: r.get(3)?,
            url: r.get(4)?,
            position: r.get(5)?,
            created_at: r.get(6)?,
            favicon: r.get(7)?,
        })
    }
}

/// Columnas de la consulta, en el orden que lee `from_row`. Macro y no constante para
/// armar cada consulta con `concat!` en compilación, sin texto armado al correr.
macro_rules! bookmark_columns {
    () => {
        "id, parent_id, kind, title, url, position, created_at, favicon"
    };
}

/// Niveles máximos que recorre [`Store::bookmark_path`].
const MAX_PATH_DEPTH: usize = 64;

impl Store {
    /// Crea una carpeta al final de `parent` (o de la raíz).
    pub fn add_bookmark_folder(
        &mut self,
        parent: Option<i64>,
        title: &str,
        now: i64,
    ) -> Result<i64> {
        self.insert_bookmark(parent, BookmarkKind::Folder, title, None, None, now)
    }

    /// Crea un enlace al final de `parent` (o de la raíz), con el ícono del sitio si se tiene.
    pub fn add_bookmark_link(
        &mut self,
        parent: Option<i64>,
        title: &str,
        url: &str,
        favicon: Option<&[u8]>,
        now: i64,
    ) -> Result<i64> {
        check_url(url)?;
        self.insert_bookmark(parent, BookmarkKind::Link, title, Some(url), favicon, now)
    }

    /// Cambia (o pone) el ícono del marcador `id`.
    pub fn set_bookmark_favicon(&self, id: i64, favicon: Option<&[u8]>) -> Result<()> {
        self.conn
            .prepare_cached("UPDATE bookmarks SET favicon = ?2 WHERE id = ?1")?
            .execute(params![id, favicon])?;
        Ok(())
    }

    fn insert_bookmark(
        &mut self,
        parent: Option<i64>,
        kind: BookmarkKind,
        title: &str,
        url: Option<&str>,
        favicon: Option<&[u8]>,
        now: i64,
    ) -> Result<i64> {
        let tx = self.conn.transaction()?;
        if let Some(p) = parent {
            let parent_kind: Option<i64> = tx
                .prepare_cached("SELECT kind FROM bookmarks WHERE id = ?1")?
                .query_row([p], |r| r.get(0))
                .optional()?;
            if parent_kind != Some(BookmarkKind::Folder as i64) {
                return Err(StoreError::InvalidInput("la carpeta destino no existe"));
            }
        }
        let id: i64 = tx
            .prepare_cached(
                "INSERT INTO bookmarks (parent_id, kind, title, url, favicon, position, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5,
                         (SELECT coalesce(max(position) + 1, 0) FROM bookmarks WHERE parent_id IS ?1),
                         ?6)
                 RETURNING id",
            )?
            .query_row(
                params![parent, kind as i64, clip_title(title), url, favicon, now],
                |r| r.get(0),
            )?;
        tx.commit()?;
        Ok(id)
    }

    /// Un marcador por id.
    pub fn bookmark(&self, id: i64) -> Result<Option<Bookmark>> {
        Ok(self
            .conn
            .prepare_cached(concat!(
                "SELECT ",
                bookmark_columns!(),
                " FROM bookmarks WHERE id = ?1"
            ))?
            .query_row([id], Bookmark::from_row)
            .optional()?)
    }

    /// Camino desde la raíz hasta `id` inclusive (carpetas y, al final, el propio marcador).
    /// Vacío si `id` no existe. Falla si pasa de `MAX_PATH_DEPTH` niveles, así que un ciclo
    /// no cuelga.
    pub fn bookmark_path(&self, id: i64) -> Result<Vec<Bookmark>> {
        let mut path = Vec::new();
        let mut next = Some(id);
        while let Some(cur) = next {
            if path.len() >= MAX_PATH_DEPTH {
                return Err(StoreError::InvalidInput(
                    "árbol de marcadores demasiado hondo",
                ));
            }
            let Some(b) = self.bookmark(cur)? else { break };
            next = b.parent_id;
            path.push(b);
        }
        path.reverse();
        Ok(path)
    }

    /// Hijos de `parent` (o de la raíz), en orden.
    pub fn bookmark_children(&self, parent: Option<i64>) -> Result<Vec<Bookmark>> {
        Ok(self
            .conn
            .prepare_cached(concat!(
                "SELECT ",
                bookmark_columns!(),
                " FROM bookmarks WHERE parent_id IS ?1 ORDER BY position, id"
            ))?
            .query_map([parent], Bookmark::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Enlaces guardados con esta dirección exacta.
    pub fn bookmarks_for_url(&self, url: &str) -> Result<Vec<Bookmark>> {
        Ok(self
            .conn
            .prepare_cached(concat!(
                "SELECT ",
                bookmark_columns!(),
                " FROM bookmarks WHERE url = ?1 ORDER BY id"
            ))?
            .query_map([url], Bookmark::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Enlaces cuya dirección (sin esquema ni `www.`) o título contienen lo escrito, los más
    /// nuevos primero. Para las sugerencias de la barra.
    pub fn suggest_bookmarks(&self, input: &str, limit: usize) -> Result<Vec<Bookmark>> {
        let input = crate::history::bare(input.trim());
        if input.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let pattern = crate::history::escape_like(input);
        Ok(self
            .conn
            .prepare_cached(concat!(
                "SELECT ",
                bookmark_columns!(),
                " FROM bookmarks
                 WHERE kind = 1
                   AND (url LIKE '%' || ?1 || '%' ESCAPE '\\'
                        OR title LIKE '%' || ?1 || '%' ESCAPE '\\')
                 ORDER BY created_at DESC, id DESC
                 LIMIT ?2"
            ))?
            .query_map(params![pattern, limit as i64], Bookmark::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Cambia el título de un marcador.
    pub fn rename_bookmark(&self, id: i64, title: &str) -> Result<()> {
        self.conn
            .prepare_cached("UPDATE bookmarks SET title = ?2 WHERE id = ?1")?
            .execute(params![id, clip_title(title)])?;
        Ok(())
    }

    /// Pasa el marcador `id` a la carpeta `parent` (o a la raíz, que es la barra) en la posición
    /// `index` entre sus hermanos (un índice de más lo deja al final). Una carpeta no puede ir
    /// dentro de sí misma ni de lo que contiene. Las posiciones de la carpeta destino quedan
    /// numeradas de 0 en adelante.
    pub fn move_bookmark(&mut self, id: i64, parent: Option<i64>, index: usize) -> Result<()> {
        let tx = self.conn.transaction()?;
        let exists: bool = tx
            .prepare_cached("SELECT 1 FROM bookmarks WHERE id = ?1")?
            .query_row([id], |_| Ok(true))
            .optional()?
            .unwrap_or(false);
        if !exists {
            return Err(StoreError::InvalidInput("el marcador no existe"));
        }
        // Subir desde el destino hasta la raíz: si aparece `id`, sería un ciclo.
        let mut cursor = parent;
        let mut depth = 0;
        while let Some(cur) = cursor {
            if cur == id {
                return Err(StoreError::InvalidInput(
                    "una carpeta no puede ir dentro de sí misma",
                ));
            }
            depth += 1;
            if depth > MAX_PATH_DEPTH {
                return Err(StoreError::InvalidInput(
                    "árbol de marcadores demasiado hondo",
                ));
            }
            let row: Option<(i64, Option<i64>)> = tx
                .prepare_cached("SELECT kind, parent_id FROM bookmarks WHERE id = ?1")?
                .query_row([cur], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            match row {
                Some((kind, up)) if cur != parent.unwrap_or(-1) || kind == 0 => cursor = up,
                _ => return Err(StoreError::InvalidInput("la carpeta destino no existe")),
            }
        }
        let mut siblings: Vec<i64> = tx
            .prepare_cached(
                "SELECT id FROM bookmarks WHERE parent_id IS ?1 AND id <> ?2 ORDER BY position, id",
            )?
            .query_map(params![parent, id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        siblings.insert(index.min(siblings.len()), id);
        {
            let mut set = tx.prepare_cached(
                "UPDATE bookmarks SET parent_id = ?2, position = ?3 WHERE id = ?1",
            )?;
            for (position, sibling) in siblings.iter().enumerate() {
                set.execute(params![sibling, parent, position as i64])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Ordena por nombre lo que hay en `parent` (o en la raíz): carpetas primero y, dentro de
    /// cada grupo, por título sin distinguir mayúsculas.
    pub fn sort_bookmarks(&mut self, parent: Option<i64>) -> Result<()> {
        let mut children = self.bookmark_children(parent)?;
        children.sort_by_cached_key(|b| (b.kind != BookmarkKind::Folder, b.title.to_lowercase()));
        let tx = self.conn.transaction()?;
        {
            let mut set = tx.prepare_cached("UPDATE bookmarks SET position = ?2 WHERE id = ?1")?;
            for (position, b) in children.iter().enumerate() {
                set.execute(params![b.id, position as i64])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Cambia el título y, en un enlace, la dirección. Una carpeta no lleva dirección.
    pub fn update_bookmark(&self, id: i64, title: &str, url: Option<&str>) -> Result<()> {
        let kind: Option<i64> = self
            .conn
            .prepare_cached("SELECT kind FROM bookmarks WHERE id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?;
        match (kind, url) {
            (None, _) => Err(StoreError::InvalidInput("el marcador no existe")),
            (Some(0), Some(_)) => Err(StoreError::InvalidInput("una carpeta no lleva dirección")),
            (Some(_), Some(url)) => {
                check_url(url)?;
                self.conn
                    .prepare_cached("UPDATE bookmarks SET title = ?2, url = ?3 WHERE id = ?1")?
                    .execute(params![id, clip_title(title), url])?;
                Ok(())
            }
            (Some(_), None) => self.rename_bookmark(id, title),
        }
    }

    /// Borra un marcador; si es carpeta, con todo lo que contiene.
    pub fn remove_bookmark(&self, id: i64) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM bookmarks WHERE id = ?1")?
            .execute([id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(s: &Store, parent: Option<i64>) -> Vec<String> {
        s.bookmark_children(parent)
            .unwrap()
            .into_iter()
            .map(|b| b.title)
            .collect()
    }

    #[test]
    fn moving_reorders_and_changes_folder() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s
            .add_bookmark_link(None, "A", "https://a.test/", None, 1)
            .unwrap();
        let b = s
            .add_bookmark_link(None, "B", "https://b.test/", None, 1)
            .unwrap();
        let f = s.add_bookmark_folder(None, "F", 1).unwrap();
        s.move_bookmark(a, None, 2).unwrap();
        assert_eq!(titles(&s, None), ["B", "F", "A"]);
        s.move_bookmark(a, None, 0).unwrap();
        assert_eq!(titles(&s, None), ["A", "B", "F"]);
        s.move_bookmark(b, Some(f), usize::MAX).unwrap();
        assert_eq!(titles(&s, None), ["A", "F"]);
        assert_eq!(titles(&s, Some(f)), ["B"]);
        s.move_bookmark(b, None, 1).unwrap();
        assert_eq!(titles(&s, None), ["A", "B", "F"]);
        let positions: Vec<i64> = s
            .bookmark_children(None)
            .unwrap()
            .iter()
            .map(|b| b.position)
            .collect();
        assert_eq!(positions, [0, 1, 2]);
    }

    #[test]
    fn sorting_puts_folders_first_then_by_name() {
        let mut s = Store::open_in_memory().unwrap();
        s.add_bookmark_link(None, "zeta", "https://z.test/", None, 1)
            .unwrap();
        s.add_bookmark_folder(None, "Banco", 1).unwrap();
        s.add_bookmark_link(None, "Alfa", "https://a.test/", None, 1)
            .unwrap();
        s.add_bookmark_folder(None, "agenda", 1).unwrap();
        s.sort_bookmarks(None).unwrap();
        assert_eq!(titles(&s, None), ["agenda", "Banco", "Alfa", "zeta"]);
    }

    #[test]
    fn a_folder_cannot_go_inside_itself() {
        let mut s = Store::open_in_memory().unwrap();
        let f = s.add_bookmark_folder(None, "F", 1).unwrap();
        let g = s.add_bookmark_folder(Some(f), "G", 1).unwrap();
        let link = s
            .add_bookmark_link(None, "L", "https://l.test/", None, 1)
            .unwrap();
        assert!(s.move_bookmark(f, Some(f), 0).is_err());
        assert!(s.move_bookmark(f, Some(g), 0).is_err());
        assert!(
            s.move_bookmark(g, Some(link), 0).is_err(),
            "un enlace no es carpeta"
        );
        assert!(s.move_bookmark(g, Some(999), 0).is_err());
        assert!(s.move_bookmark(999, None, 0).is_err());
        assert_eq!(titles(&s, Some(f)), ["G"]);
    }

    #[test]
    fn editing_changes_title_and_address() {
        let s0 = &mut Store::open_in_memory().unwrap();
        let link = s0
            .add_bookmark_link(None, "L", "https://l.test/", None, 1)
            .unwrap();
        let f = s0.add_bookmark_folder(None, "F", 1).unwrap();
        s0.update_bookmark(link, "Nuevo", Some("https://nuevo.test/"))
            .unwrap();
        let b = s0.bookmark(link).unwrap().unwrap();
        assert_eq!(
            (b.title.as_str(), b.url.as_deref()),
            ("Nuevo", Some("https://nuevo.test/"))
        );
        assert!(s0.update_bookmark(link, "x", Some("")).is_err());
        assert!(s0.update_bookmark(f, "x", Some("https://x.test/")).is_err());
        s0.update_bookmark(f, "Carpeta", None).unwrap();
        assert_eq!(s0.bookmark(f).unwrap().unwrap().title, "Carpeta");
    }

    #[test]
    fn children_keep_insertion_order() {
        let mut s = Store::open_in_memory().unwrap();
        let bar = s.add_bookmark_folder(None, "Barra", 1).unwrap();
        let a = s
            .add_bookmark_link(Some(bar), "A", "https://a.test/", None, 2)
            .unwrap();
        let b = s
            .add_bookmark_link(Some(bar), "B", "https://b.test/", None, 3)
            .unwrap();
        let root = s.bookmark_children(None).unwrap();
        assert_eq!(root.len(), 1);
        assert_eq!(root[0].kind, BookmarkKind::Folder);
        assert_eq!(root[0].url, None);
        let kids = s.bookmark_children(Some(bar)).unwrap();
        assert_eq!(kids.iter().map(|k| k.id).collect::<Vec<_>>(), [a, b]);
        assert_eq!(kids[1].position, 1);
        assert_eq!(kids[0].parent_id, Some(bar));
    }

    #[test]
    fn link_cannot_hold_children() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s
            .add_bookmark_link(None, "A", "https://a.test/", None, 1)
            .unwrap();
        assert!(matches!(
            s.add_bookmark_link(Some(a), "B", "https://b.test/", None, 2),
            Err(StoreError::InvalidInput(_))
        ));
        assert!(matches!(
            s.add_bookmark_folder(Some(999), "X", 2),
            Err(StoreError::InvalidInput(_))
        ));
    }

    #[test]
    fn removing_folder_removes_contents() {
        let mut s = Store::open_in_memory().unwrap();
        let f = s.add_bookmark_folder(None, "F", 1).unwrap();
        let g = s.add_bookmark_folder(Some(f), "G", 2).unwrap();
        s.add_bookmark_link(Some(g), "A", "https://a.test/", None, 3)
            .unwrap();
        s.remove_bookmark(f).unwrap();
        assert!(s.bookmarks_for_url("https://a.test/").unwrap().is_empty());
        assert!(s.bookmark_children(None).unwrap().is_empty());
    }

    #[test]
    fn bookmark_and_path() {
        let mut s = Store::open_in_memory().unwrap();
        let f = s.add_bookmark_folder(None, "F", 1).unwrap();
        let g = s.add_bookmark_folder(Some(f), "G", 2).unwrap();
        let a = s
            .add_bookmark_link(Some(g), "A", "https://a.test/", None, 3)
            .unwrap();
        assert_eq!(s.bookmark(a).unwrap().unwrap().title, "A");
        assert!(s.bookmark(999).unwrap().is_none());
        let ids: Vec<i64> = s.bookmark_path(a).unwrap().iter().map(|b| b.id).collect();
        assert_eq!(ids, [f, g, a]);
        assert_eq!(s.bookmark_path(f).unwrap().len(), 1);
        assert!(s.bookmark_path(999).unwrap().is_empty());
    }

    #[test]
    fn bookmark_path_survives_cycles() {
        let mut s = Store::open_in_memory().unwrap();
        let f = s.add_bookmark_folder(None, "F", 1).unwrap();
        let g = s.add_bookmark_folder(Some(f), "G", 2).unwrap();
        s.conn
            .execute("UPDATE bookmarks SET parent_id = ?1 WHERE id = ?2", [g, f])
            .unwrap();
        assert!(matches!(
            s.bookmark_path(g),
            Err(StoreError::InvalidInput(_))
        ));
    }

    #[test]
    fn remove_folder_cascades_in_database() {
        let mut s = Store::open_in_memory().unwrap();
        let f = s.add_bookmark_folder(None, "F", 1).unwrap();
        let g = s.add_bookmark_folder(Some(f), "G", 2).unwrap();
        s.add_bookmark_link(Some(g), "A", "https://a.test/", None, 3)
            .unwrap();
        s.add_bookmark_link(None, "B", "https://b.test/", None, 4)
            .unwrap();
        s.remove_bookmark(f).unwrap();
        let n: i64 = s
            .conn
            .query_row("SELECT count(*) FROM bookmarks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn add_validates_input() {
        let mut s = Store::open_in_memory().unwrap();
        let long = format!("https://a.test/{}", "x".repeat(crate::MAX_URL_LEN));
        assert!(matches!(
            s.add_bookmark_link(None, "A", &long, None, 1),
            Err(StoreError::InvalidInput(_))
        ));
        assert!(matches!(
            s.add_bookmark_link(None, "A", "", None, 1),
            Err(StoreError::InvalidInput(_))
        ));
        let title = "ñ".repeat(crate::MAX_TITLE_CHARS + 10);
        let id = s.add_bookmark_folder(None, &title, 1).unwrap();
        assert_eq!(
            s.bookmark(id).unwrap().unwrap().title.chars().count(),
            crate::MAX_TITLE_CHARS
        );
        assert!(matches!(
            s.add_bookmark_folder(Some(12345), "X", 1),
            Err(StoreError::InvalidInput(_))
        ));
        assert_eq!(s.bookmark_children(None).unwrap().len(), 1);
    }

    #[test]
    fn suggests_links_by_url_or_title() {
        let mut s = Store::open_in_memory().unwrap();
        s.add_bookmark_folder(None, "Banco", 1).unwrap();
        s.add_bookmark_link(None, "Mi banco", "https://www.banco.test/", None, 2)
            .unwrap();
        s.add_bookmark_link(None, "Correo", "https://mail.test/banco", None, 3)
            .unwrap();
        s.add_bookmark_link(None, "Otro", "https://otro.test/", None, 4)
            .unwrap();
        let got: Vec<String> = s
            .suggest_bookmarks("https://www.banco", 10)
            .unwrap()
            .into_iter()
            .map(|b| b.title)
            .collect();
        // Solo enlaces (no la carpeta), los más nuevos primero.
        assert_eq!(got, ["Correo", "Mi banco"]);
        assert!(s.suggest_bookmarks("%", 10).unwrap().is_empty());
        assert_eq!(s.suggest_bookmarks("banco", 1).unwrap().len(), 1);
    }

    #[test]
    fn finds_and_renames_by_url() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s
            .add_bookmark_link(None, "A", "https://a.test/", None, 1)
            .unwrap();
        s.rename_bookmark(a, "Nuevo").unwrap();
        let found = s.bookmarks_for_url("https://a.test/").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Nuevo");
        assert!(s.bookmarks_for_url("https://b.test/").unwrap().is_empty());
    }
}

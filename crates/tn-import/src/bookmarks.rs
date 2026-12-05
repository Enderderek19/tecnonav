//! Marcadores: el archivo JSON `Bookmarks` de Brave y Chrome.

use serde::Deserialize;

use crate::{
    ImportError, ImportedBookmark, MAX_BOOKMARKS_FILE, MAX_DEPTH, MAX_NODES, Result, SourceProfile,
    accept_url, clip_title, read_limited,
};

/// Nombres de las raíces que se vuelven carpetas. La barra de marcadores del origen no lleva
/// carpeta: su contenido va directo a la raíz, que es la barra de marcadores de TECNO NAV.
const OTHER_TITLE: &str = "Otros marcadores";
const MOBILE_TITLE: &str = "Marcadores del móvil";

/// Marcadores leídos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BookmarkRead {
    /// Carpetas y enlaces, cada uno después de su carpeta madre.
    pub items: Vec<ImportedBookmark>,
    /// Cuántos de `items` son enlaces.
    pub links: usize,
    /// Nodos descartados: dirección no web, demasiado larga o tipo desconocido.
    pub skipped: usize,
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    roots: Roots,
}

#[derive(Deserialize, Default)]
struct Roots {
    bookmark_bar: Option<Node>,
    other: Option<Node>,
    synced: Option<Node>,
}

#[derive(Deserialize)]
struct Node {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    children: Vec<Node>,
}

struct Walk {
    items: Vec<ImportedBookmark>,
    nodes: usize,
    links: usize,
    skipped: usize,
}

impl Walk {
    fn push_folder(&mut self, parent: Option<usize>, title: &str) -> usize {
        self.items.push(ImportedBookmark {
            parent,
            folder: true,
            title: clip_title(title),
            url: None,
        });
        self.items.len() - 1
    }

    fn visit(&mut self, node: &Node, parent: Option<usize>, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(ImportError::TooLarge("demasiados niveles de carpetas"));
        }
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(ImportError::TooLarge("demasiados marcadores"));
        }
        match node.kind.as_str() {
            "url" => match node.url.as_deref() {
                Some(url) if accept_url(url) => {
                    let title = if node.name.trim().is_empty() {
                        url
                    } else {
                        node.name.as_str()
                    };
                    self.items.push(ImportedBookmark {
                        parent,
                        folder: false,
                        title: clip_title(title),
                        url: Some(url.to_owned()),
                    });
                    self.links += 1;
                }
                _ => self.skipped += 1,
            },
            "folder" => {
                let folder = self.push_folder(parent, &node.name);
                for child in &node.children {
                    self.visit(child, Some(folder), depth + 1)?;
                }
            }
            _ => self.skipped += 1,
        }
        Ok(())
    }
}

/// Lee los marcadores del JSON de `Bookmarks`. Lo de la barra de marcadores queda en el primer
/// nivel (sin carpeta); las otras dos raíces (otros y móvil) pasan a ser carpetas de primer
/// nivel con nombre en español. Una raíz vacía no se incluye.
pub fn parse_bookmarks(bytes: &[u8]) -> Result<BookmarkRead> {
    let file: File = serde_json::from_slice(bytes)
        .map_err(|_| ImportError::Format("el archivo de marcadores no se pudo leer"))?;
    let mut walk = Walk {
        items: Vec::new(),
        nodes: 0,
        links: 0,
        skipped: 0,
    };
    if let Some(bar) = file.roots.bookmark_bar {
        for child in &bar.children {
            walk.visit(child, None, 1)?;
        }
    }
    let roots = [
        (OTHER_TITLE, file.roots.other),
        (MOBILE_TITLE, file.roots.synced),
    ];
    for (title, root) in roots {
        let Some(root) = root else { continue };
        if root.children.is_empty() {
            continue;
        }
        let folder = walk.push_folder(None, title);
        for child in &root.children {
            walk.visit(child, Some(folder), 1)?;
        }
        // Una raíz donde nada pasó los filtros no deja una carpeta vacía.
        if walk.items.len() == folder + 1 {
            walk.items.pop();
        }
    }
    Ok(BookmarkRead {
        items: walk.items,
        links: walk.links,
        skipped: walk.skipped,
    })
}

/// Lee los marcadores de un perfil de origen. Hace trabajo de disco.
pub fn read_bookmarks(profile: &SourceProfile) -> Result<BookmarkRead> {
    let bytes = read_limited(&profile.bookmarks_path(), MAX_BOOKMARKS_FILE)?;
    parse_bookmarks(&bytes)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{Browser, testutil::TempDir};

    const SAMPLE: &str = r#"{
        "checksum": "abc",
        "roots": {
            "bookmark_bar": {
                "type": "folder", "name": "Bookmarks bar", "id": "1",
                "children": [
                    {"type": "url", "name": "Uno", "url": "https://uno.test/", "id": "5"},
                    {"type": "folder", "name": "Trabajo", "id": "6", "children": [
                        {"type": "url", "name": "Dos", "url": "http://dos.test/a?b=1"},
                        {"type": "url", "name": "Código", "url": "javascript:alert(1)"},
                        {"type": "url", "name": "Ajustes", "url": "chrome://settings"},
                        {"type": "url", "name": "Local", "url": "file:///C:/x.html"},
                        {"type": "url", "name": "Datos", "url": "data:text/html,hola"}
                    ]},
                    {"type": "url", "name": "   ", "url": "https://sin-titulo.test/"}
                ]
            },
            "other": {
                "type": "folder", "name": "Other bookmarks", "children": [
                    {"type": "url", "name": "Tres", "url": "https://tres.test/"},
                    {"type": "algo-raro", "name": "X"}
                ]
            },
            "synced": {"type": "folder", "name": "Mobile bookmarks", "children": []},
            "sync_transaction_version": "9"
        },
        "version": 1
    }"#;

    #[test]
    fn reads_roots_folders_and_web_links() {
        let read = parse_bookmarks(SAMPLE.as_bytes()).unwrap();
        // Lo de la barra queda en el primer nivel; «Trabajo» y «Otros marcadores» son carpetas.
        // Cuatro enlaces buenos; la raíz del móvil, vacía, no aparece.
        let shape: Vec<(Option<usize>, bool, &str)> = read
            .items
            .iter()
            .map(|b| (b.parent, b.folder, b.title.as_str()))
            .collect();
        assert_eq!(
            shape,
            [
                (None, false, "Uno"),
                (None, true, "Trabajo"),
                (Some(1), false, "Dos"),
                (None, false, "https://sin-titulo.test/"),
                (None, true, "Otros marcadores"),
                (Some(4), false, "Tres"),
            ]
        );
        assert_eq!(read.links, 4);
        // javascript:, chrome:, file:, data: y el tipo desconocido.
        assert_eq!(read.skipped, 5);
        assert_eq!(read.items[2].url.as_deref(), Some("http://dos.test/a?b=1"));
        assert_eq!(read.items[1].url, None);
    }

    #[test]
    fn parents_always_come_before_their_children() {
        let read = parse_bookmarks(SAMPLE.as_bytes()).unwrap();
        for (i, item) in read.items.iter().enumerate() {
            if let Some(parent) = item.parent {
                assert!(parent < i);
                assert!(read.items[parent].folder);
            }
        }
    }

    #[test]
    fn empty_or_missing_roots_give_nothing() {
        for json in [
            r#"{}"#,
            r#"{"roots":{}}"#,
            r#"{"roots":{"other":{"children":[]}}}"#,
        ] {
            let read = parse_bookmarks(json.as_bytes()).unwrap();
            assert_eq!(read, BookmarkRead::default(), "{json}");
        }
        // Una raíz donde todo se descarta no deja carpeta vacía.
        let only_bad = r#"{"roots":{"other":{"children":[
            {"type":"url","name":"x","url":"chrome://x"}]}}}"#;
        let read = parse_bookmarks(only_bad.as_bytes()).unwrap();
        assert!(read.items.is_empty());
        assert_eq!(read.skipped, 1);
    }

    #[test]
    fn rejects_files_that_are_not_bookmarks() {
        for bytes in [&b""[..], b"no es json", b"[1,2]", br#"{"roots":5}"#] {
            assert!(
                matches!(parse_bookmarks(bytes), Err(ImportError::Format(_))),
                "{bytes:?}"
            );
        }
    }

    #[test]
    fn clips_long_titles_and_drops_long_addresses() {
        let title = "ñ".repeat(tn_store::MAX_TITLE_CHARS + 50);
        let long_url = format!("https://a.test/{}", "x".repeat(tn_store::MAX_URL_LEN));
        let json = format!(
            r#"{{"roots":{{"other":{{"children":[
                {{"type":"url","name":"{title}","url":"https://a.test/"}},
                {{"type":"url","name":"larga","url":"{long_url}"}}]}}}}}}"#
        );
        let read = parse_bookmarks(json.as_bytes()).unwrap();
        assert_eq!(read.links, 1);
        assert_eq!(read.skipped, 1);
        assert_eq!(
            read.items[1].title.chars().count(),
            tn_store::MAX_TITLE_CHARS
        );
    }

    /// `n` carpetas anidadas, la última con un enlace.
    fn nested(n: usize) -> String {
        let mut json = String::from(r#"{"roots":{"other":{"children":["#);
        for _ in 0..n {
            json.push_str(r#"{"type":"folder","name":"f","children":["#);
        }
        json.push_str(r#"{"type":"url","name":"a","url":"https://a.test/"}"#);
        for _ in 0..n {
            json.push_str("]}");
        }
        json.push_str("]}}}");
        json
    }

    #[test]
    fn limits_the_depth_of_folders() {
        let ok = parse_bookmarks(nested(30).as_bytes()).unwrap();
        assert_eq!(ok.links, 1);
        // Pasado el límite falla, sea por la profundidad propia o por la de `serde_json`.
        assert!(parse_bookmarks(nested(MAX_DEPTH + 10).as_bytes()).is_err());
    }

    #[test]
    fn limits_the_number_of_nodes() {
        let node = r#"{"type":"url","name":"a","url":"https://a.test/"}"#;
        let build = |n: usize| {
            let items = vec![node; n].join(",");
            format!(r#"{{"roots":{{"other":{{"children":[{items}]}}}}}}"#)
        };
        let ok = parse_bookmarks(build(MAX_NODES).as_bytes()).unwrap();
        assert_eq!(ok.links, MAX_NODES);
        assert!(matches!(
            parse_bookmarks(build(MAX_NODES + 1).as_bytes()),
            Err(ImportError::TooLarge(_))
        ));
    }

    #[test]
    fn reads_the_file_of_a_profile_and_refuses_a_missing_one() {
        let dir = TempDir::new();
        let profile = SourceProfile {
            browser: Browser::Brave,
            dir: dir.0.clone(),
            name: "Default".into(),
        };
        assert!(matches!(read_bookmarks(&profile), Err(ImportError::Io(_))));
        fs::write(dir.0.join("Bookmarks"), SAMPLE).unwrap();
        assert_eq!(read_bookmarks(&profile).unwrap().links, 4);
    }
}

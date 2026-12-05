//! Migraciones numeradas del esquema. Una migración publicada no se edita: los cambios van en
//! una nueva al final de [`MIGRATIONS`].

use rusqlite::{Connection, params};

use crate::{Result, StoreError};

/// Migraciones en orden. La posición `i` es la versión `i + 1`.
const MIGRATIONS: &[&str] = &[
    // 1 · Historial, marcadores, sesión y ajustes. Fechas en milisegundos desde 1970 (UTC).
    r"
CREATE TABLE history_urls (
    id          INTEGER PRIMARY KEY,
    url         TEXT    NOT NULL UNIQUE,
    -- Dirección sin esquema ni «www.», para sugerir por lo que se escribe.
    bare        TEXT    NOT NULL COLLATE NOCASE,
    title       TEXT    NOT NULL DEFAULT '',
    visit_count INTEGER NOT NULL DEFAULT 0,
    typed_count INTEGER NOT NULL DEFAULT 0,
    last_visit  INTEGER NOT NULL
);
CREATE INDEX history_urls_bare ON history_urls (bare);
CREATE INDEX history_urls_last ON history_urls (last_visit);

CREATE TABLE history_visits (
    id         INTEGER PRIMARY KEY,
    url_id     INTEGER NOT NULL REFERENCES history_urls (id) ON DELETE CASCADE,
    context_id INTEGER NOT NULL DEFAULT 0,
    at         INTEGER NOT NULL,
    transition INTEGER NOT NULL
);
CREATE INDEX history_visits_url ON history_visits (url_id);
CREATE INDEX history_visits_at ON history_visits (at);

CREATE TABLE bookmarks (
    id         INTEGER PRIMARY KEY,
    parent_id  INTEGER REFERENCES bookmarks (id) ON DELETE CASCADE,
    -- 0 carpeta, 1 enlace.
    kind       INTEGER NOT NULL CHECK (kind IN (0, 1)),
    title      TEXT    NOT NULL,
    url        TEXT,
    position   INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    CHECK ((kind = 0 AND url IS NULL) OR (kind = 1 AND url IS NOT NULL))
);
CREATE INDEX bookmarks_parent ON bookmarks (parent_id, position);
CREATE INDEX bookmarks_url ON bookmarks (url);

CREATE TABLE session_tabs (
    id          INTEGER PRIMARY KEY,
    window      INTEGER NOT NULL,
    context_id  INTEGER NOT NULL DEFAULT 0,
    url         TEXT    NOT NULL,
    title       TEXT    NOT NULL DEFAULT '',
    position    INTEGER NOT NULL,
    pinned      INTEGER NOT NULL DEFAULT 0,
    last_active INTEGER NOT NULL
);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;
",
    // 2 · Ícono del sitio guardado con cada marcador (bytes de imagen), para la barra de
    // marcadores. Opcional: un marcador sin ícono lo deja en NULL.
    r"
ALTER TABLE bookmarks ADD COLUMN favicon BLOB;
",
    // 3 · Ícono del último sitio visto por servidor, para las pestañas restauradas y las
    // sugerencias después de cerrar el navegador. `seen` en milisegundos: con él se borran
    // los más viejos al pasar el tope y los del período que se borra del historial.
    r"
CREATE TABLE favicons (
    host TEXT PRIMARY KEY,
    icon BLOB NOT NULL,
    seen INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX favicons_seen ON favicons (seen);
",
    // 4 · Bóveda de contraseñas (Etapa 8). Nada legible en claro: todo lo sensible vive en
    // blobs cifrados por `tn-vault`. Fechas en milisegundos desde 1970 (UTC).
    r"
CREATE TABLE vault_meta (
    id                INTEGER PRIMARY KEY CHECK (id = 1),
    formato           INTEGER NOT NULL,
    kdf_sal           BLOB    NOT NULL,
    kdf_m             INTEGER NOT NULL,
    kdf_t             INTEGER NOT NULL,
    kdf_p             INTEGER NOT NULL,
    -- Clave de la bóveda envuelta con la clave derivada de la contraseña maestra.
    vk_envuelta       BLOB    NOT NULL,
    -- Lo mismo con la hoja de recuperación; NULL si no hay hoja.
    vk_recuperacion   BLOB,
    creada_en         INTEGER NOT NULL,
    cambio_maestra_en INTEGER NOT NULL
);

CREATE TABLE vault_item (
    -- AUTOINCREMENT: un id no se reutiliza nunca, porque el cifrado ata el texto a su id.
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    ik_envuelta   BLOB    NOT NULL,
    datos         BLOB    NOT NULL,
    -- Índice ciego del origen (16 bytes), para buscar sin guardar la dirección.
    tag_origen    BLOB    NOT NULL,
    creado_en     INTEGER NOT NULL,
    modificado_en INTEGER NOT NULL,
    version       INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX vault_item_tag ON vault_item (tag_origen);
",
    // 5 · Lista de descargas (`tecnonav://descargas`). `state`: 0 lista, 1 cancelada, 2
    // fallida. `at` en milisegundos desde 1970 (UTC): con él se borran las del período que se
    // borra del historial y las más viejas al pasar el tope.
    r"
CREATE TABLE downloads (
    id        INTEGER PRIMARY KEY,
    file_name TEXT    NOT NULL,
    path      TEXT    NOT NULL,
    host      TEXT    NOT NULL DEFAULT '',
    bytes     INTEGER NOT NULL DEFAULT 0,
    state     INTEGER NOT NULL,
    at        INTEGER NOT NULL
);
CREATE INDEX downloads_at ON downloads (at);
",
];

/// Última versión del esquema que conoce este navegador.
pub const LATEST: i64 = MIGRATIONS.len() as i64;

/// Versión aplicada; 0 si la base es nueva.
pub fn current(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT coalesce(max(version), 0) FROM schema_migrations",
        [],
        |r| r.get(0),
    )?)
}

/// Aplica las migraciones pendientes, cada una en su transacción.
pub fn apply(conn: &mut Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version    INTEGER PRIMARY KEY,
            applied_at INTEGER NOT NULL
        );",
    )?;
    let found = current(conn)?;
    if found > LATEST {
        return Err(StoreError::NewerSchema {
            found,
            known: LATEST,
        });
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(found as usize) {
        let version = i as i64 + 1;
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            params![version, now_ms()],
        )?;
        tx.commit()?;
        log::info!("esquema de la base: migración {version} aplicada");
    }
    Ok(())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_once() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn).unwrap();
        apply(&mut conn).unwrap();
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, LATEST);
        assert_eq!(current(&conn).unwrap(), LATEST);
    }

    #[test]
    fn upgrades_existing_database_keeping_data() {
        // Base con las migraciones 1 a 3 (antes de la bóveda) y datos dentro; la de la bóveda
        // debe aplicarse encima sin tocarlos.
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL);",
        )
        .unwrap();
        for (i, sql) in MIGRATIONS.iter().take(3).enumerate() {
            conn.execute_batch(sql).unwrap();
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
                [i as i64 + 1],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('tema', 'oscuro')",
            [],
        )
        .unwrap();
        assert_eq!(current(&conn).unwrap(), 3);
        apply(&mut conn).unwrap();
        assert_eq!(current(&conn).unwrap(), LATEST);
        let tema: String = conn
            .query_row("SELECT value FROM settings WHERE key = 'tema'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(tema, "oscuro");
        for table in ["vault_meta", "vault_item"] {
            let n: i64 = conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0);
        }
    }

    #[test]
    fn upgrades_from_version_four_keeping_data() {
        // Base con las migraciones 1 a 4 y datos dentro; la de descargas se aplica encima.
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL);",
        )
        .unwrap();
        for (i, sql) in MIGRATIONS.iter().take(4).enumerate() {
            conn.execute_batch(sql).unwrap();
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
                [i as i64 + 1],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO history_urls (url, bare, title, visit_count, typed_count, last_visit)
             VALUES ('https://a.test/', 'a.test/', 'A', 2, 1, 7)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('tema', 'claro')",
            [],
        )
        .unwrap();
        assert_eq!(current(&conn).unwrap(), 4);
        apply(&mut conn).unwrap();
        assert_eq!(current(&conn).unwrap(), LATEST);
        let urls: i64 = conn
            .query_row("SELECT count(*) FROM history_urls", [], |r| r.get(0))
            .unwrap();
        assert_eq!(urls, 1);
        let tema: String = conn
            .query_row("SELECT value FROM settings WHERE key = 'tema'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(tema, "claro");
        let downloads: i64 = conn
            .query_row("SELECT count(*) FROM downloads", [], |r| r.get(0))
            .unwrap();
        assert_eq!(downloads, 0);
    }

    #[test]
    fn refuses_newer_schema() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
            [LATEST + 1],
        )
        .unwrap();
        match apply(&mut conn) {
            Err(StoreError::NewerSchema { found, known }) => {
                assert_eq!(found, LATEST + 1);
                assert_eq!(known, LATEST);
            }
            other => panic!("se esperaba NewerSchema, llegó {other:?}"),
        }
    }
}

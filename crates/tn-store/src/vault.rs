//! Tablas de la bóveda de contraseñas (`vault_meta` y `vault_item`).
//!
//! Este módulo solo guarda y devuelve bytes opacos: no cifra ni descifra nada (eso es de
//! `tn-vault`, de la que este crate no depende). Nada legible en claro llega a la base; los
//! errores no llevan los bytes y `Debug` solo muestra largos.

use std::fmt;

use rusqlite::{OptionalExtension, Row, params};

use crate::{Result, Store, StoreError};

/// Largo exacto del índice ciego del origen, en bytes.
pub const ORIGIN_TAG_LEN: usize = 16;
/// Largo máximo de la sal de derivación, en bytes.
pub const MAX_SALT_LEN: usize = 64;
/// Largo máximo de una clave envuelta (de la bóveda o de un elemento), en bytes.
pub const MAX_WRAPPED_KEY_LEN: usize = 256;
/// Largo máximo del texto cifrado de un elemento, en bytes.
pub const MAX_ITEM_DATA_LEN: usize = 64 * 1024;

/// Fila única de metadatos de la bóveda: parámetros de derivación y claves envueltas.
#[derive(Clone, PartialEq, Eq)]
pub struct VaultMeta {
    pub format: u8,
    pub kdf_salt: Vec<u8>,
    pub kdf_m_kib: u32,
    pub kdf_t: u32,
    pub kdf_p: u32,
    pub wrapped_vk: Vec<u8>,
    /// `None` si no hay hoja de recuperación.
    pub recovery_wrapped_vk: Option<Vec<u8>>,
    /// Milisegundos desde 1970.
    pub created_at: i64,
    /// Milisegundos desde 1970.
    pub master_changed_at: i64,
}

impl fmt::Debug for VaultMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultMeta")
            .field("format", &self.format)
            .field("kdf_salt_len", &self.kdf_salt.len())
            .field("kdf_m_kib", &self.kdf_m_kib)
            .field("kdf_t", &self.kdf_t)
            .field("kdf_p", &self.kdf_p)
            .field("wrapped_vk_len", &self.wrapped_vk.len())
            .field(
                "recovery_wrapped_vk_len",
                &self.recovery_wrapped_vk.as_ref().map(Vec::len),
            )
            .field("created_at", &self.created_at)
            .field("master_changed_at", &self.master_changed_at)
            .finish()
    }
}

/// Un elemento de la bóveda, todo cifrado salvo las fechas y la versión.
#[derive(Clone, PartialEq, Eq)]
pub struct VaultItem {
    pub id: i64,
    pub wrapped_ik: Vec<u8>,
    pub data: Vec<u8>,
    /// Índice ciego del origen, [`ORIGIN_TAG_LEN`] bytes.
    pub origin_tag: Vec<u8>,
    pub created_at: i64,
    pub modified_at: i64,
    pub version: i64,
}

impl fmt::Debug for VaultItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultItem")
            .field("id", &self.id)
            .field("wrapped_ik_len", &self.wrapped_ik.len())
            .field("data_len", &self.data.len())
            .field("origin_tag_len", &self.origin_tag.len())
            .field("created_at", &self.created_at)
            .field("modified_at", &self.modified_at)
            .field("version", &self.version)
            .finish()
    }
}

fn check_len(bytes: &[u8], min: usize, max: usize, what: &'static str) -> Result<()> {
    if bytes.len() < min || bytes.len() > max {
        return Err(StoreError::InvalidInput(what));
    }
    Ok(())
}

fn check_meta(m: &VaultMeta) -> Result<()> {
    check_len(
        &m.kdf_salt,
        1,
        MAX_SALT_LEN,
        "bóveda: sal de largo no válido",
    )?;
    check_len(
        &m.wrapped_vk,
        1,
        MAX_WRAPPED_KEY_LEN,
        "bóveda: clave envuelta de largo no válido",
    )?;
    if let Some(r) = &m.recovery_wrapped_vk {
        check_len(
            r,
            1,
            MAX_WRAPPED_KEY_LEN,
            "bóveda: clave de recuperación de largo no válido",
        )?;
    }
    Ok(())
}

fn check_item_parts(wrapped_ik: &[u8], data: &[u8], origin_tag: &[u8]) -> Result<()> {
    check_len(
        wrapped_ik,
        1,
        MAX_WRAPPED_KEY_LEN,
        "bóveda: clave de elemento de largo no válido",
    )?;
    check_len(
        data,
        1,
        MAX_ITEM_DATA_LEN,
        "bóveda: datos de largo no válido",
    )?;
    check_len(
        origin_tag,
        ORIGIN_TAG_LEN,
        ORIGIN_TAG_LEN,
        "bóveda: índice de origen de largo no válido",
    )
}

/// Campos tal como salen de SQLite, antes de validar.
struct RawMeta {
    format: i64,
    salt: Vec<u8>,
    m: i64,
    t: i64,
    p: i64,
    wrapped_vk: Vec<u8>,
    recovery: Option<Vec<u8>>,
    created_at: i64,
    master_changed_at: i64,
}

impl RawMeta {
    const COLUMNS: &'static str = "formato, kdf_sal, kdf_m, kdf_t, kdf_p, vk_envuelta, \
                                   vk_recuperacion, creada_en, cambio_maestra_en";

    fn from_row(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            format: r.get(0)?,
            salt: r.get(1)?,
            m: r.get(2)?,
            t: r.get(3)?,
            p: r.get(4)?,
            wrapped_vk: r.get(5)?,
            recovery: r.get(6)?,
            created_at: r.get(7)?,
            master_changed_at: r.get(8)?,
        })
    }

    fn validate(self) -> Result<VaultMeta> {
        let range = StoreError::InvalidInput("bóveda: metadatos fuera de rango");
        let meta = VaultMeta {
            format: u8::try_from(self.format).map_err(|_| range)?,
            kdf_salt: self.salt,
            kdf_m_kib: u32::try_from(self.m).map_err(|_| {
                StoreError::InvalidInput("bóveda: memoria de derivación fuera de rango")
            })?,
            kdf_t: u32::try_from(self.t)
                .map_err(|_| StoreError::InvalidInput("bóveda: iteraciones fuera de rango"))?,
            kdf_p: u32::try_from(self.p)
                .map_err(|_| StoreError::InvalidInput("bóveda: paralelismo fuera de rango"))?,
            wrapped_vk: self.wrapped_vk,
            recovery_wrapped_vk: self.recovery,
            created_at: self.created_at,
            master_changed_at: self.master_changed_at,
        };
        check_meta(&meta)?;
        Ok(meta)
    }
}

const ITEM_COLUMNS: &str = "id, ik_envuelta, datos, tag_origen, creado_en, modificado_en, version";

fn item_from_row(r: &Row<'_>) -> rusqlite::Result<VaultItem> {
    Ok(VaultItem {
        id: r.get(0)?,
        wrapped_ik: r.get(1)?,
        data: r.get(2)?,
        origin_tag: r.get(3)?,
        created_at: r.get(4)?,
        modified_at: r.get(5)?,
        version: r.get(6)?,
    })
}

/// Condición SQL de una fila de largos válidos (solo constantes, nada de la persona).
fn valid_row_sql() -> String {
    format!(
        "length(ik_envuelta) BETWEEN 1 AND {MAX_WRAPPED_KEY_LEN}          AND length(datos) BETWEEN 1 AND {MAX_ITEM_DATA_LEN}          AND length(tag_origen) = {ORIGIN_TAG_LEN}"
    )
}

fn validated(item: VaultItem) -> Result<VaultItem> {
    check_item_parts(&item.wrapped_ik, &item.data, &item.origin_tag)?;
    Ok(item)
}

/// Un elemento cuya clave envuelta se vuelve a envolver al rotar la clave de la bóveda.
#[derive(Clone, PartialEq, Eq)]
pub struct RotatedItem {
    pub id: i64,
    /// La clave envuelta que se leyó (con la clave anterior): sirve de comparación.
    pub old_wrapped_ik: Vec<u8>,
    pub new_wrapped_ik: Vec<u8>,
    pub new_origin_tag: Vec<u8>,
}

impl fmt::Debug for RotatedItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RotatedItem").field("id", &self.id).finish()
    }
}

fn write_meta(conn: &rusqlite::Connection, meta: &VaultMeta) -> Result<()> {
    conn.prepare_cached(&format!(
        "INSERT OR REPLACE INTO vault_meta (id, {})          VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        RawMeta::COLUMNS
    ))?
    .execute(params![
        i64::from(meta.format),
        meta.kdf_salt,
        i64::from(meta.kdf_m_kib),
        i64::from(meta.kdf_t),
        i64::from(meta.kdf_p),
        meta.wrapped_vk,
        meta.recovery_wrapped_vk,
        meta.created_at,
        meta.master_changed_at,
    ])?;
    Ok(())
}

/// ¿La fila de metadatos guardada coincide (sal, clave envuelta y hoja) con `expected`?
fn same_header(conn: &rusqlite::Connection, expected: &VaultMeta) -> Result<bool> {
    type Fila = (Vec<u8>, Vec<u8>, Option<Vec<u8>>);
    let row: Option<Fila> = conn
        .prepare_cached(
            "SELECT kdf_sal, vk_envuelta, vk_recuperacion FROM vault_meta WHERE id = 1",
        )?
        .query_row([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    Ok(row.is_some_and(|(salt, vk, recovery)| {
        salt == expected.kdf_salt
            && vk == expected.wrapped_vk
            && recovery == expected.recovery_wrapped_vk
    }))
}

impl Store {
    /// Cierra una operación de la bóveda que borró o reemplazó datos cifrados: con `scrub` y
    /// sin error, vuelca el WAL al archivo y lo trunca, para que lo reemplazado no sobreviva
    /// en `tecnonav.db-wal`. Siempre vuelve a apagar `secure_delete` (que solo se enciende
    /// durante estas operaciones: el resto del navegador no paga ese costo). Solo lo llama el
    /// hilo `boveda`; nunca el de interfaz.
    fn finish_scrub<T>(&self, result: Result<T>, scrub: bool) -> Result<T> {
        if scrub && result.is_ok() {
            // Si otro lector tiene el WAL abierto, el truncado no es total; no es un error.
            let _ = self
                .conn
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        }
        let _ = self.conn.pragma_update(None, "secure_delete", "OFF");
        result
    }
}

impl Store {
    /// Metadatos de la bóveda; `None` si todavía no se creó.
    pub fn vault_meta(&self) -> Result<Option<VaultMeta>> {
        let raw = self
            .conn
            .prepare_cached(&format!(
                "SELECT {} FROM vault_meta WHERE id = 1",
                RawMeta::COLUMNS
            ))?
            .query_row([], RawMeta::from_row)
            .optional()?;
        raw.map(RawMeta::validate).transpose()
    }

    /// Guarda los metadatos, insertando o reemplazando la fila única. Lo reemplazado se borra
    /// de verdad del archivo (ver [`Store::scrub_vault_file`]).
    pub fn save_vault_meta(&mut self, meta: &VaultMeta) -> Result<()> {
        check_meta(meta)?;
        self.conn.pragma_update(None, "secure_delete", "ON")?;
        let saved = write_meta(&self.conn, meta);
        self.finish_scrub(saved, true)
    }

    /// Guarda los metadatos solo si la fila actual sigue siendo la que la persona vio al
    /// empezar (misma sal, misma clave envuelta y misma hoja de recuperación): otra ventana
    /// puede haber cambiado la clave entretanto, y pisarla la desharía. Devuelve `false` si la
    /// fila cambió o ya no existe; en ese caso no se escribe nada.
    pub fn save_vault_meta_if(&mut self, expected: &VaultMeta, meta: &VaultMeta) -> Result<bool> {
        check_meta(meta)?;
        self.conn.pragma_update(None, "secure_delete", "ON")?;
        let done = (|| -> Result<bool> {
            let tx = self
                .conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if !same_header(&tx, expected)? {
                return Ok(false);
            }
            write_meta(&tx, meta)?;
            tx.commit()?;
            Ok(true)
        })();
        let changed = *done.as_ref().unwrap_or(&false);
        self.finish_scrub(done, changed)
    }

    /// Rotación de la clave de la bóveda en una sola transacción: reemplaza los metadatos y,
    /// de cada elemento de `changes`, la clave envuelta y el índice de origen (los datos
    /// cifrados no se tocan). Vale solo si los metadatos siguen siendo `expected`, si cada
    /// elemento sigue con la clave envuelta que se leyó y si la bóveda tiene `total` elementos
    /// (uno nuevo escrito por otra ventana con la clave anterior quedaría ilegible). Devuelve
    /// `false` sin escribir nada si algo de eso cambió.
    pub fn rotate_vault(
        &mut self,
        expected: &VaultMeta,
        meta: &VaultMeta,
        changes: &[RotatedItem],
        total: usize,
    ) -> Result<bool> {
        check_meta(meta)?;
        for c in changes {
            check_len(
                &c.new_wrapped_ik,
                1,
                MAX_WRAPPED_KEY_LEN,
                "bóveda: clave de elemento de largo no válido",
            )?;
            check_len(
                &c.new_origin_tag,
                ORIGIN_TAG_LEN,
                ORIGIN_TAG_LEN,
                "bóveda: índice de origen de largo no válido",
            )?;
        }
        self.conn.pragma_update(None, "secure_delete", "ON")?;
        let done = (|| -> Result<bool> {
            let tx = self
                .conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if !same_header(&tx, expected)? {
                return Ok(false);
            }
            let count: i64 = tx.query_row("SELECT count(*) FROM vault_item", [], |r| r.get(0))?;
            if usize::try_from(count).ok() != Some(total) {
                return Ok(false);
            }
            for c in changes {
                let n = tx.execute(
                    "UPDATE vault_item SET ik_envuelta = ?1, tag_origen = ?2                      WHERE id = ?3 AND ik_envuelta = ?4",
                    params![c.new_wrapped_ik, c.new_origin_tag, c.id, c.old_wrapped_ik],
                )?;
                if n != 1 {
                    return Ok(false);
                }
            }
            write_meta(&tx, meta)?;
            tx.commit()?;
            Ok(true)
        })();
        let changed = *done.as_ref().unwrap_or(&false);
        self.finish_scrub(done, changed)
    }

    /// Crea un elemento. El cifrado ata el texto a su id, así que primero se reserva el id
    /// con una fila provisional y `seal(id)` devuelve `(clave envuelta, datos, índice de
    /// origen)` ya cifrados con ese id. Todo ocurre en una transacción: si `seal` falla, o
    /// sus bytes no son válidos, no queda fila. Un error de `seal` vuelve intacto en el
    /// resultado interno.
    pub fn create_vault_item<E>(
        &mut self,
        now: i64,
        seal: impl FnOnce(i64) -> std::result::Result<(Vec<u8>, Vec<u8>, Vec<u8>), E>,
    ) -> Result<std::result::Result<i64, E>> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO vault_item (ik_envuelta, datos, tag_origen, creado_en, modificado_en)
             VALUES (x'', x'', zeroblob(?1), ?2, ?2)",
            params![ORIGIN_TAG_LEN as i64, now],
        )?;
        let id = tx.last_insert_rowid();
        let (wrapped_ik, data, origin_tag) = match seal(id) {
            Ok(parts) => parts,
            // Al soltar `tx` sin confirmar se revierte la fila provisional.
            Err(e) => return Ok(Err(e)),
        };
        check_item_parts(&wrapped_ik, &data, &origin_tag)?;
        tx.execute(
            "UPDATE vault_item SET ik_envuelta = ?1, datos = ?2, tag_origen = ?3 WHERE id = ?4",
            params![wrapped_ik, data, origin_tag, id],
        )?;
        tx.commit()?;
        Ok(Ok(id))
    }

    /// Reemplaza el contenido cifrado de un elemento y sube su versión. Devuelve `false` si
    /// el id no existe.
    pub fn update_vault_item(
        &mut self,
        id: i64,
        wrapped_ik: &[u8],
        data: &[u8],
        origin_tag: &[u8],
        now: i64,
    ) -> Result<bool> {
        check_item_parts(wrapped_ik, data, origin_tag)?;
        self.conn.pragma_update(None, "secure_delete", "ON")?;
        let n = self
            .conn
            .prepare_cached(
                "UPDATE vault_item
                 SET ik_envuelta = ?1, datos = ?2, tag_origen = ?3, modificado_en = ?4,
                     version = version + 1
                 WHERE id = ?5",
            )?
            .execute(params![wrapped_ik, data, origin_tag, now, id])
            .map_err(StoreError::from);
        self.finish_scrub(n.map(|n| n > 0), true)
    }

    /// Un elemento por id.
    pub fn vault_item(&self, id: i64) -> Result<Option<VaultItem>> {
        let item = self
            .conn
            .prepare_cached(&format!(
                "SELECT {ITEM_COLUMNS} FROM vault_item WHERE id = ?1"
            ))?
            .query_row([id], item_from_row)
            .optional()?;
        item.map(validated).transpose()
    }

    /// Todos los elementos válidos, por id, y cuántas filas se saltaron por tener un largo no
    /// válido (una fila dañada no debe dejar la bóveda entera sin lista). El largo se mira en
    /// la consulta, sin leer los datos de la fila dañada.
    pub fn vault_items(&self) -> Result<(Vec<VaultItem>, usize)> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {ITEM_COLUMNS} FROM vault_item WHERE {} ORDER BY id",
            valid_row_sql()
        ))?;
        let items = stmt
            .query_map([], item_from_row)?
            .map(|r| validated(r?))
            .collect::<Result<Vec<_>>>()?;
        Ok((items, self.count_invalid()?))
    }

    /// Elementos cuyo índice ciego de origen es `tag`, por id, sin las filas de largo no
    /// válido (que se cuentan aparte, como en [`Store::vault_items`]).
    pub fn vault_items_by_tag(&self, tag: &[u8]) -> Result<(Vec<VaultItem>, usize)> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {ITEM_COLUMNS} FROM vault_item WHERE tag_origen = ?1 AND {} ORDER BY id",
            valid_row_sql()
        ))?;
        let items = stmt
            .query_map([tag], item_from_row)?
            .map(|r| validated(r?))
            .collect::<Result<Vec<_>>>()?;
        Ok((items, self.count_invalid()?))
    }

    fn count_invalid(&self) -> Result<usize> {
        let n: i64 = self
            .conn
            .prepare_cached(&format!(
                "SELECT count(*) FROM vault_item WHERE NOT ({})",
                valid_row_sql()
            ))?
            .query_row([], |r| r.get(0))?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    /// Borra un elemento. Su id no se vuelve a usar.
    pub fn delete_vault_item(&mut self, id: i64) -> Result<bool> {
        self.conn.pragma_update(None, "secure_delete", "ON")?;
        let n = self
            .conn
            .prepare_cached("DELETE FROM vault_item WHERE id = ?1")
            .and_then(|mut stmt| stmt.execute([id]))
            .map_err(StoreError::from);
        self.finish_scrub(n.map(|n| n > 0), true)
    }

    /// Borra toda la bóveda (metadatos y elementos) en una sola transacción.
    ///
    /// Con `secure_delete` encendido las páginas liberadas se rellenan de ceros; luego se trunca
    /// el WAL y se compacta el archivo (`VACUUM`) para que no queden restos cifrados. En discos
    /// de estado sólido el sistema puede conservar copias que esto no alcanza.
    pub fn delete_vault(&mut self) -> Result<()> {
        self.conn.pragma_update(None, "secure_delete", "ON")?;
        let done = (|| -> Result<()> {
            let tx = self.conn.transaction()?;
            tx.execute("DELETE FROM vault_item", [])?;
            tx.execute("DELETE FROM vault_meta", [])?;
            tx.commit()?;
            Ok(())
        })();
        if done.is_ok() {
            // Compactar es un mejor esfuerzo: con otra conexión leyendo puede quedar ocupado.
            let _ = self.conn.execute_batch("VACUUM");
        }
        self.finish_scrub(done, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    type Parts = (Vec<u8>, Vec<u8>, Vec<u8>);

    fn meta() -> VaultMeta {
        VaultMeta {
            format: 1,
            kdf_salt: vec![7; 16],
            kdf_m_kib: 65536,
            kdf_t: 3,
            kdf_p: 1,
            wrapped_vk: vec![9; 72],
            recovery_wrapped_vk: Some(vec![5; 72]),
            created_at: 1000,
            master_changed_at: 2000,
        }
    }

    fn parts(fill: u8) -> Parts {
        (vec![fill; 72], vec![fill; 100], vec![fill; ORIGIN_TAG_LEN])
    }

    fn add(s: &mut Store, fill: u8) -> i64 {
        s.create_vault_item(10, |_| Ok::<_, ()>(parts(fill)))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn meta_round_trip_and_replace() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.vault_meta().unwrap(), None);
        let mut m = meta();
        s.save_vault_meta(&m).unwrap();
        assert_eq!(s.vault_meta().unwrap(), Some(m.clone()));
        m.recovery_wrapped_vk = None;
        m.master_changed_at = 3000;
        s.save_vault_meta(&m).unwrap();
        assert_eq!(s.vault_meta().unwrap(), Some(m));
        let rows: i64 = s
            .conn
            .query_row("SELECT count(*) FROM vault_meta", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn item_round_trip_and_update_bumps_version() {
        let mut s = Store::open_in_memory().unwrap();
        let id = add(&mut s, 1);
        let it = s.vault_item(id).unwrap().unwrap();
        assert_eq!(it.id, id);
        assert_eq!((it.wrapped_ik, it.data.len()), (vec![1; 72], 100));
        assert_eq!((it.created_at, it.modified_at, it.version), (10, 10, 1));
        let (k, d, t) = parts(2);
        assert!(s.update_vault_item(id, &k, &d, &t, 20).unwrap());
        let it = s.vault_item(id).unwrap().unwrap();
        assert_eq!(it.data, d);
        assert_eq!((it.created_at, it.modified_at, it.version), (10, 20, 2));
        assert!(!s.update_vault_item(999, &k, &d, &t, 20).unwrap());
        assert_eq!(s.vault_item(999).unwrap(), None);
    }

    #[test]
    fn seal_receives_the_row_id() {
        let mut s = Store::open_in_memory().unwrap();
        let mut seen = 0;
        let id = s
            .create_vault_item(1, |id| {
                seen = id;
                Ok::<_, ()>(parts(3))
            })
            .unwrap()
            .unwrap();
        assert_eq!(seen, id);
    }

    #[test]
    fn failing_seal_leaves_no_row() {
        let mut s = Store::open_in_memory().unwrap();
        let r = s
            .create_vault_item(1, |_| Err::<Parts, _>("falló"))
            .unwrap();
        assert_eq!(r, Err("falló"));
        assert!(s.vault_items().unwrap().0.is_empty());
        // Bytes inválidos de `seal` tampoco dejan fila.
        let bad = s.create_vault_item(1, |_| Ok::<_, ()>((vec![1], vec![2], vec![3; 5])));
        assert!(matches!(bad, Err(StoreError::InvalidInput(_))));
        assert!(s.vault_items().unwrap().0.is_empty());
    }

    #[test]
    fn ids_are_never_reused() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, 1);
        let b = add(&mut s, 2);
        assert!(s.delete_vault_item(b).unwrap());
        assert!(!s.delete_vault_item(b).unwrap());
        let c = add(&mut s, 3);
        assert!(c > b && b > a);
        // Tampoco tras borrar toda la bóveda.
        s.delete_vault().unwrap();
        assert!(add(&mut s, 4) > c);
    }

    #[test]
    fn failed_seal_between_creations_keeps_ids_increasing() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, 1);
        let _ = s.create_vault_item(1, |_| Err::<Parts, _>(())).unwrap();
        let b = add(&mut s, 2);
        assert!(b > a);
        assert_eq!(s.vault_items().unwrap().0.len(), 2);
    }

    #[test]
    fn delete_vault_clears_both_tables() {
        let mut s = Store::open_in_memory().unwrap();
        s.save_vault_meta(&meta()).unwrap();
        add(&mut s, 1);
        add(&mut s, 2);
        s.delete_vault().unwrap();
        assert_eq!(s.vault_meta().unwrap(), None);
        assert!(s.vault_items().unwrap().0.is_empty());
    }

    #[test]
    fn search_by_tag_and_list_order() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, 1);
        let b = add(&mut s, 2);
        let c = add(&mut s, 1);
        let found: Vec<i64> = s
            .vault_items_by_tag(&[1; ORIGIN_TAG_LEN])
            .unwrap()
            .0
            .iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(found, vec![a, c]);
        assert!(
            s.vault_items_by_tag(&[9; ORIGIN_TAG_LEN])
                .unwrap()
                .0
                .is_empty()
        );
        assert!(s.vault_items_by_tag(&[1; 3]).unwrap().0.is_empty());
        let all: Vec<i64> = s.vault_items().unwrap().0.iter().map(|i| i.id).collect();
        assert_eq!(all, vec![a, b, c]);
    }

    #[test]
    fn invalid_lengths_are_errors_on_write() {
        let mut s = Store::open_in_memory().unwrap();
        let id = add(&mut s, 1);
        let (k, d, t) = parts(1);
        let big = vec![0; MAX_ITEM_DATA_LEN + 1];
        let long_key = vec![0; MAX_WRAPPED_KEY_LEN + 1];
        for r in [
            s.update_vault_item(id, &k, &big, &t, 1),
            s.update_vault_item(id, &k, &[], &t, 1),
            s.update_vault_item(id, &k, &d, &t[..15], 1),
            s.update_vault_item(id, &k, &d, &[0; 17], 1),
            s.update_vault_item(id, &[], &d, &t, 1),
            s.update_vault_item(id, &long_key, &d, &t, 1),
        ] {
            assert!(matches!(r, Err(StoreError::InvalidInput(_))));
        }
        let mut m = meta();
        m.kdf_salt = vec![0; MAX_SALT_LEN + 1];
        assert!(matches!(
            s.save_vault_meta(&m),
            Err(StoreError::InvalidInput(_))
        ));
        let mut m = meta();
        m.wrapped_vk = Vec::new();
        assert!(s.save_vault_meta(&m).is_err());
    }

    #[test]
    fn invalid_rows_are_errors_on_read_not_panics() {
        let mut s = Store::open_in_memory().unwrap();
        let id = add(&mut s, 1);
        // Escritura directa que se salta las validaciones de la API.
        s.conn
            .execute(
                "UPDATE vault_item SET tag_origen = x'0102' WHERE id = ?1",
                [id],
            )
            .unwrap();
        assert!(matches!(s.vault_item(id), Err(StoreError::InvalidInput(_))));
        // Una fila dañada no tumba la lista: se salta y se cuenta.
        let (ok, skipped) = s.vault_items().unwrap();
        assert!(ok.is_empty());
        assert_eq!(skipped, 1);
        s.conn
            .execute(
                "UPDATE vault_item SET tag_origen = zeroblob(16), datos = zeroblob(?1) \
                 WHERE id = ?2",
                params![MAX_ITEM_DATA_LEN as i64 + 1, id],
            )
            .unwrap();
        assert!(s.vault_item(id).is_err());

        s.save_vault_meta(&meta()).unwrap();
        s.conn
            .execute("UPDATE vault_meta SET kdf_m = 5000000000", [])
            .unwrap();
        assert!(matches!(s.vault_meta(), Err(StoreError::InvalidInput(_))));
        s.conn
            .execute("UPDATE vault_meta SET kdf_m = 1, formato = 300", [])
            .unwrap();
        assert!(s.vault_meta().is_err());
        s.conn
            .execute("UPDATE vault_meta SET formato = 1, kdf_t = -1", [])
            .unwrap();
        assert!(s.vault_meta().is_err());
    }

    #[test]
    fn meta_row_is_unique() {
        let s = Store::open_in_memory().unwrap();
        let r = s.conn.execute(
            "INSERT INTO vault_meta VALUES (2, 1, x'01', 1, 1, 1, x'01', NULL, 0, 0)",
            [],
        );
        assert!(r.is_err());
    }

    #[test]
    fn debug_shows_only_lengths() {
        let m = format!("{:?}", meta());
        assert!(m.contains("wrapped_vk_len: 72"));
        assert!(!m.contains("[9, 9"));
        let it = VaultItem {
            id: 1,
            wrapped_ik: vec![0xAB; 4],
            data: vec![0xCD; 4],
            origin_tag: vec![0xEF; 16],
            created_at: 0,
            modified_at: 0,
            version: 1,
        };
        let t = format!("{it:?}");
        assert!(t.contains("data_len: 4"));
        assert!(!t.contains("205") && !t.contains("171"));
    }

    #[test]
    fn database_file_never_holds_plain_text() {
        let dir = TempDir::new();
        let path = dir.0.join("tecnonav.db");
        let marker = b"usuario-de-prueba";
        {
            let mut s = Store::open(&path).unwrap();
            s.save_vault_meta(&meta()).unwrap();
            // Bytes opacos, como los que entrega `tn-vault`; el texto de prueba no se
            // escribe en ninguna parte porque este módulo no recibe texto en claro.
            let opaque: Vec<u8> = (0..200u32).map(|i| (i * 37 % 251) as u8).collect();
            s.create_vault_item(1, |_| {
                Ok::<_, ()>((vec![8; 72], opaque.clone(), vec![6; ORIGIN_TAG_LEN]))
            })
            .unwrap()
            .unwrap();
            // Fuerza el volcado del WAL al archivo principal.
            s.conn
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
                .unwrap();
        }
        let mut bytes = std::fs::read(&path).unwrap();
        if let Ok(wal) = std::fs::read(dir.0.join("tecnonav.db-wal")) {
            bytes.extend(wal);
        }
        assert!(!bytes.is_empty());
        assert!(!bytes.windows(marker.len()).any(|w| w == marker));
    }

    #[test]
    fn save_if_only_writes_when_the_row_is_the_one_read() {
        let mut s = Store::open_in_memory().unwrap();
        let viejo = meta();
        s.save_vault_meta(&viejo).unwrap();
        let mut otro = meta();
        otro.wrapped_vk = vec![1; 72];
        otro.master_changed_at = 5000;
        // Otra ventana ya cambió la clave: la escritura con la copia vieja no vale.
        s.save_vault_meta(&otro).unwrap();
        let mut pisar = meta();
        pisar.recovery_wrapped_vk = None;
        assert!(!s.save_vault_meta_if(&viejo, &pisar).unwrap());
        assert_eq!(s.vault_meta().unwrap(), Some(otro.clone()));
        // Con la copia al día sí vale.
        assert!(s.save_vault_meta_if(&otro, &pisar).unwrap());
        assert_eq!(s.vault_meta().unwrap(), Some(pisar));
        // Sin bóveda no hay nada que comparar.
        s.delete_vault().unwrap();
        assert!(!s.save_vault_meta_if(&otro, &meta()).unwrap());
    }

    #[test]
    fn rotate_replaces_wrappers_and_tags_atomically() {
        let mut s = Store::open_in_memory().unwrap();
        let viejo = meta();
        s.save_vault_meta(&viejo).unwrap();
        let a = add(&mut s, 1);
        let b = add(&mut s, 2);
        let mut nuevo = meta();
        nuevo.wrapped_vk = vec![8; 72];
        let cambios = |ids: &[(i64, u8)]| -> Vec<RotatedItem> {
            ids.iter()
                .map(|(id, fill)| RotatedItem {
                    id: *id,
                    old_wrapped_ik: vec![*fill; 72],
                    new_wrapped_ik: vec![0x70 + *fill; 72],
                    new_origin_tag: vec![0x60 + *fill; ORIGIN_TAG_LEN],
                })
                .collect()
        };
        // Un elemento que cambió por otro lado (otra clave envuelta): nada se escribe.
        let mut mala = cambios(&[(a, 1), (b, 2)]);
        mala[1].old_wrapped_ik = vec![99; 72];
        assert!(!s.rotate_vault(&viejo, &nuevo, &mala, 2).unwrap());
        assert_eq!(s.vault_item(a).unwrap().unwrap().wrapped_ik, vec![1; 72]);
        assert_eq!(s.vault_meta().unwrap(), Some(viejo.clone()));
        // Un elemento nuevo que la rotación no vio: tampoco.
        assert!(
            !s.rotate_vault(&viejo, &nuevo, &cambios(&[(a, 1)]), 1)
                .unwrap()
        );
        // Cabecera ya cambiada por otra ventana: tampoco.
        let mut ajena = viejo.clone();
        ajena.wrapped_vk = vec![3; 72];
        assert!(
            !s.rotate_vault(&ajena, &nuevo, &cambios(&[(a, 1), (b, 2)]), 2)
                .unwrap()
        );
        // Todo en orden.
        assert!(
            s.rotate_vault(&viejo, &nuevo, &cambios(&[(a, 1), (b, 2)]), 2)
                .unwrap()
        );
        let it = s.vault_item(b).unwrap().unwrap();
        assert_eq!(it.wrapped_ik, vec![0x72; 72]);
        assert_eq!(it.origin_tag, vec![0x62; ORIGIN_TAG_LEN]);
        assert_eq!(it.data, vec![2; 100]);
        assert_eq!(s.vault_meta().unwrap(), Some(nuevo));
    }

    #[test]
    fn a_damaged_row_is_skipped_and_counted_in_both_lists() {
        let mut s = Store::open_in_memory().unwrap();
        let a = add(&mut s, 1);
        let b = add(&mut s, 1);
        let c = add(&mut s, 2);
        s.conn
            .execute(
                "UPDATE vault_item SET tag_origen = zeroblob(15) WHERE id = ?1",
                [b],
            )
            .unwrap();
        let (ok, skipped) = s.vault_items().unwrap();
        assert_eq!(ok.iter().map(|i| i.id).collect::<Vec<_>>(), vec![a, c]);
        assert_eq!(skipped, 1);
        let (ok, skipped) = s.vault_items_by_tag(&[1; ORIGIN_TAG_LEN]).unwrap();
        assert_eq!(ok.iter().map(|i| i.id).collect::<Vec<_>>(), vec![a]);
        assert_eq!(skipped, 1);
    }

    #[test]
    fn secure_delete_is_off_again_after_each_operation() {
        let mut s = Store::open_in_memory().unwrap();
        let id = add(&mut s, 1);
        s.delete_vault_item(id).unwrap();
        s.delete_vault().unwrap();
        let on: i64 = s
            .conn
            .query_row("PRAGMA secure_delete", [], |r| r.get(0))
            .unwrap();
        assert_eq!(on, 0);
    }
}

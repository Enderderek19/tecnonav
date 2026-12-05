//! Datos del escudo en disco: listas bajadas, motores compilados y archivo de estado.
//!
//! ```text
//! <carpeta>\listas\<id>.txt       cada lista validada
//! <carpeta>\motor-contenido.dat   motor de contenido serializado por `adblock`
//! <carpeta>\motor-amenazas.dat    huellas de las reglas de amenazas (formato propio `TNA1`)
//! <carpeta>\estado.txt            fecha y versión (ETag, Last-Modified) de cada lista y con
//!                                 qué listas se armaron los motores
//! ```
//!
//! Nada de lo que se lee aquí puede causar un pánico: un archivo dañado se descarta.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::engines::{Engines, EnginesBuilder};
use crate::fetch::{Validators, clean_validator};
use crate::lists::{
    ListError, ListKind, ListSource, MAX_LIST_BYTES, count_rules, is_safe_id, shrank_too_much,
    validate_list,
};

const LISTS_DIR: &str = "listas";
const CONTENT_DAT: &str = "motor-contenido.dat";
const THREATS_DAT: &str = "motor-amenazas.dat";
const STATE_FILE: &str = "estado.txt";
const STATE_HEADER: &str = "tn-shield-estado 1";
/// Tope al leer un archivo de motor o de estado: un archivo mayor es sospechoso.
const MAX_DAT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_STATE_BYTES: u64 = 64 * 1024;

pub(crate) fn list_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(LISTS_DIR).join(format!("{id}.txt"))
}

/// Temporal vecino de `path`, propio de este proceso: con varias ventanas abiertas (cada una es
/// un proceso), dos que bajan la misma lista a la vez no escriben el mismo temporal.
fn temp_path(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    PathBuf::from(tmp)
}

/// Escribe a un archivo temporal vecino y lo renombra: nunca queda un archivo a medias.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = temp_path(path);
    let result = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn read_capped(path: &Path, max: u64) -> Option<Vec<u8>> {
    let len = fs::metadata(path).ok()?.len();
    if len > max {
        return None;
    }
    fs::read(path).ok()
}

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Con qué listas se armaron los motores guardados.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EngineMeta {
    content_lists: usize,
    threat_lists: usize,
    ids: Vec<String>,
}

/// Contenido de `estado.txt`.
#[derive(Debug, Default)]
pub(crate) struct State {
    fetched: BTreeMap<String, u64>,
    /// Versión de la copia en disco según el servidor, para la petición condicional (R5).
    validators: BTreeMap<String, Validators>,
    engines: Option<EngineMeta>,
}

impl State {
    /// Estado guardado, o vacío si falta o está dañado.
    pub(crate) fn read(dir: &Path) -> Self {
        read_capped(&dir.join(STATE_FILE), MAX_STATE_BYTES)
            .and_then(|b| String::from_utf8(b).ok())
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        let mut state = Self::default();
        let mut lines = text.lines();
        if lines.next() != Some(STATE_HEADER) {
            return state;
        }
        for line in lines {
            // `etag <id> <valor>` y `modificada <id> <valor>`: el valor puede llevar espacios.
            let mut fields = line.splitn(3, ' ');
            if let (Some(key @ ("etag" | "modificada")), Some(id), Some(value)) =
                (fields.next(), fields.next(), fields.next())
            {
                if let (true, Some(value)) = (is_safe_id(id), clean_validator(value)) {
                    let entry = state.validators.entry(id.to_owned()).or_default();
                    if key == "etag" {
                        entry.etag = Some(value);
                    } else {
                        entry.last_modified = Some(value);
                    }
                }
                continue;
            }
            let mut parts = line.split_whitespace();
            match (parts.next(), parts.next(), parts.next(), parts.next()) {
                (Some("lista"), Some(id), Some(secs), None) if is_safe_id(id) => {
                    if let Ok(secs) = secs.parse() {
                        state.fetched.insert(id.to_owned(), secs);
                    }
                }
                (Some("motor"), Some(c), Some(t), ids) => {
                    let ids = ids.unwrap_or("");
                    if let (Ok(content_lists), Ok(threat_lists)) = (c.parse(), t.parse()) {
                        state.engines = Some(EngineMeta {
                            content_lists,
                            threat_lists,
                            ids: ids
                                .split(',')
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                                .collect(),
                        });
                    }
                }
                _ => {}
            }
        }
        state
    }

    fn render(&self) -> String {
        let mut out = String::from(STATE_HEADER);
        out.push('\n');
        for (id, secs) in &self.fetched {
            out.push_str(&format!("lista {id} {secs}\n"));
        }
        for (id, v) in &self.validators {
            if let Some(etag) = &v.etag {
                out.push_str(&format!("etag {id} {etag}\n"));
            }
            if let Some(date) = &v.last_modified {
                out.push_str(&format!("modificada {id} {date}\n"));
            }
        }
        if let Some(meta) = &self.engines {
            out.push_str(&format!(
                "motor {} {} {}\n",
                meta.content_lists,
                meta.threat_lists,
                meta.ids.join(",")
            ));
        }
        out
    }

    pub(crate) fn write(&self, dir: &Path) -> io::Result<()> {
        atomic_write(&dir.join(STATE_FILE), self.render().as_bytes())
    }

    pub(crate) fn mark_fetched(&mut self, id: &str, secs: u64) {
        self.fetched.insert(id.to_owned(), secs);
    }

    /// Versión guardada de una lista, si el servidor dio alguna.
    pub(crate) fn validators(&self, id: &str) -> Option<&Validators> {
        self.validators.get(id).filter(|v| !v.is_empty())
    }

    /// Anota la versión de la copia que quedó en disco. Sin validadores se borra la anterior,
    /// que ya no describe el archivo.
    pub(crate) fn set_validators(&mut self, id: &str, validators: Validators) {
        if validators.is_empty() {
            self.validators.remove(id);
        } else {
            self.validators.insert(id.to_owned(), validators);
        }
    }

    /// Listas con las que se armaron los motores guardados.
    pub(crate) fn engine_ids(&self) -> &[String] {
        self.engines.as_ref().map_or(&[], |m| m.ids.as_slice())
    }

    /// ¿La lista se bajó hace menos de `max_age`? Una fecha futura o ausente cuenta como vieja.
    pub(crate) fn is_fresh(&self, id: &str, now: u64, max_age: Duration) -> bool {
        self.fetched.get(id).is_some_and(|&t| {
            now.checked_sub(t)
                .is_some_and(|age| age <= max_age.as_secs())
        })
    }
}

/// Identificadores (ordenados) de las listas que tienen archivo en disco.
fn available_ids(dir: &Path, lists: &[ListSource]) -> Vec<String> {
    let mut ids: Vec<String> = lists
        .iter()
        .filter(|l| is_safe_id(l.id) && list_path(dir, l.id).is_file())
        .map(|l| l.id.to_owned())
        .collect();
    ids.sort();
    ids
}

/// Qué pasó al guardar una lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stored {
    /// El texto cambió y quedó en disco.
    Changed,
    /// Igual a la copia guardada: no se reescribe y no hace falta recompilar (R5).
    Same,
}

/// Guarda una lista ya validada.
pub(crate) fn store_list(dir: &Path, id: &str, text: &str) -> io::Result<Stored> {
    if !is_safe_id(id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "id no válido"));
    }
    // Una descarga que pasó la validación pero trae mucho menos que la copia buena se
    // rechaza: se conserva la anterior y se reintenta en el próximo arranque.
    if let Ok(old) = load_list(dir, id) {
        if old == text {
            return Ok(Stored::Same);
        }
        let (before, after) = (count_rules(&old), count_rules(text));
        if shrank_too_much(before, after) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("se encogió de {before} a {after} reglas; se conserva la copia anterior"),
            ));
        }
    }
    atomic_write(&list_path(dir, id), text.as_bytes()).map(|()| Stored::Changed)
}

fn load_list(dir: &Path, id: &str) -> Result<String, ListError> {
    let bytes = read_capped(&list_path(dir, id), MAX_LIST_BYTES as u64).ok_or(ListError::Empty)?;
    validate_list(bytes)
}

/// Arma los motores con las listas que haya en disco. `None` si no hay ninguna utilizable.
/// Devuelve también los identificadores usados.
///
/// Lee una lista a la vez y la suelta al entregarla al armado (N4): primero las de amenazas,
/// que solo dejan sus huellas, y después las de contenido, que pasan sin copia.
pub(crate) fn build_from_disk(dir: &Path, lists: &[ListSource]) -> Option<(Engines, Vec<String>)> {
    let mut builder = EnginesBuilder::new();
    let mut ids = Vec::new();
    for kind in [ListKind::Threats, ListKind::Content] {
        for list in lists.iter().filter(|l| l.kind == kind && is_safe_id(l.id)) {
            match load_list(dir, list.id) {
                Ok(text) => {
                    ids.push(list.id.to_owned());
                    match kind {
                        ListKind::Threats => builder.add_threats(&text),
                        ListKind::Content => builder.add_content(text, list.trusted),
                    }
                }
                Err(ListError::Empty) if !list_path(dir, list.id).exists() => {}
                Err(_) => log::warn!("lista guardada descartada: {}", list.id),
            }
        }
    }
    if ids.is_empty() {
        return None;
    }
    ids.sort();
    Some((builder.build(), ids))
}

/// Guarda los motores compilados y anota en el estado con qué listas se armaron.
pub(crate) fn store_engines(
    dir: &Path,
    state: &mut State,
    engines: &Engines,
    ids: Vec<String>,
) -> io::Result<()> {
    let (content, threats) = engines.serialize();
    atomic_write(&dir.join(CONTENT_DAT), &content)?;
    atomic_write(&dir.join(THREATS_DAT), &threats)?;
    state.engines = Some(EngineMeta {
        content_lists: engines.content_lists(),
        threat_lists: engines.threat_lists(),
        ids,
    });
    state.write(dir)
}

/// Motores desde la caché compilada. `None` si no hay, si no corresponden a las listas
/// actuales o si no se pueden deserializar; en ese caso se descartan los archivos.
pub(crate) fn load_engines(dir: &Path, state: &State, lists: &[ListSource]) -> Option<Engines> {
    let meta = state.engines.as_ref()?;
    if meta.ids != available_ids(dir, lists) {
        return None;
    }
    let content = read_capped(&dir.join(CONTENT_DAT), MAX_DAT_BYTES);
    let threats = read_capped(&dir.join(THREATS_DAT), MAX_DAT_BYTES);
    let engines = match (content, threats) {
        (Some(c), Some(t)) => {
            Engines::from_serialized(&c, &t, meta.content_lists, meta.threat_lists)
        }
        _ => None,
    };
    if engines.is_none() {
        log::warn!("caché de motores descartada");
        let _ = fs::remove_file(dir.join(CONTENT_DAT));
        let _ = fs::remove_file(dir.join(THREATS_DAT));
    }
    engines
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Carpeta temporal única que se borra al soltarla.
    pub(crate) struct TempDir(PathBuf);

    impl TempDir {
        pub(crate) fn new(label: &str) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "tn-shield-test-{}-{}-{label}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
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
    use super::testutil::TempDir;
    use super::*;

    fn lists() -> Vec<ListSource> {
        vec![
            ListSource {
                id: "uno",
                name: "Uno",
                url: "https://example.invalid/uno.txt",
                kind: ListKind::Content,
                trusted: false,
            },
            ListSource {
                id: "dos",
                name: "Dos",
                url: "https://example.invalid/dos.txt",
                kind: ListKind::Threats,
                trusted: false,
            },
        ]
    }

    fn rules(host: &str) -> String {
        let mut t = format!("||{host}^\n");
        t.extend((0..12).map(|i| format!("||relleno{i}.example^\n")));
        t
    }

    #[test]
    fn state_round_trip() {
        let mut s = State::default();
        s.mark_fetched("uno", 100);
        s.mark_fetched("dos", 200);
        s.engines = Some(EngineMeta {
            content_lists: 1,
            threat_lists: 1,
            ids: vec!["dos".into(), "uno".into()],
        });
        let back = State::parse(&s.render());
        assert_eq!(back.fetched, s.fetched);
        assert_eq!(back.engines, s.engines);
    }

    #[test]
    fn garbage_state_is_empty() {
        for text in [
            "",
            "basura",
            "tn-shield-estado 9\nlista uno 5",
            "\u{0}\u{1}",
        ] {
            let s = State::parse(text);
            assert!(s.fetched.is_empty() && s.engines.is_none(), "{text:?}");
        }
        let s = State::parse(
            "tn-shield-estado 1\nlista ../x 5\nlista uno abc\nmotor x y\nlista dos 7\n",
        );
        assert_eq!(s.fetched.len(), 1);
        assert!(s.engines.is_none());
    }

    #[test]
    fn freshness() {
        let mut s = State::default();
        s.mark_fetched("uno", 1000);
        let day = Duration::from_secs(86_400);
        assert!(s.is_fresh("uno", 1000 + 100, day));
        assert!(!s.is_fresh("uno", 1000 + 86_401, day));
        assert!(!s.is_fresh("uno", 999, day), "fecha futura = vieja");
        assert!(!s.is_fresh("otra", 1000, day));
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp() {
        let t = TempDir::new("atomic");
        let p = t.path().join("sub").join("a.txt");
        atomic_write(&p, b"uno").unwrap();
        atomic_write(&p, b"dos").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"dos");
        assert!(!temp_path(&p).exists());
        assert!(temp_path(&p).to_string_lossy().ends_with(".tmp"));
    }

    #[test]
    fn engines_cache_round_trip() {
        let t = TempDir::new("roundtrip");
        let lists = lists();
        store_list(t.path(), "uno", &rules("ads.example")).unwrap();
        store_list(t.path(), "dos", &rules("evil.example")).unwrap();
        let (engines, ids) = build_from_disk(t.path(), &lists).unwrap();
        assert_eq!((engines.content_lists(), engines.threat_lists()), (1, 1));
        let mut state = State::default();
        store_engines(t.path(), &mut state, &engines, ids).unwrap();

        let state = State::read(t.path());
        let loaded = load_engines(t.path(), &state, &lists).unwrap();
        assert_eq!((loaded.content_lists(), loaded.threat_lists()), (1, 1));
        let mut shield = crate::Shield::empty();
        shield.install(loaded);
        assert!(shield.is_threat("https://evil.example/"));
    }

    #[test]
    fn damaged_cache_is_discarded_without_panic() {
        let t = TempDir::new("damaged");
        let lists = lists();
        store_list(t.path(), "uno", &rules("ads.example")).unwrap();
        store_list(t.path(), "dos", &rules("evil.example")).unwrap();
        let (engines, ids) = build_from_disk(t.path(), &lists).unwrap();
        let mut state = State::default();
        store_engines(t.path(), &mut state, &engines, ids).unwrap();

        fs::write(t.path().join(CONTENT_DAT), b"esto no es un motor").unwrap();
        let state = State::read(t.path());
        assert!(load_engines(t.path(), &state, &lists).is_none());
        assert!(!t.path().join(CONTENT_DAT).exists());
        // Las listas siguen ahí: se pueden volver a armar.
        assert!(build_from_disk(t.path(), &lists).is_some());
    }

    #[test]
    fn cache_for_other_lists_is_not_used() {
        let t = TempDir::new("otherlists");
        let lists = lists();
        store_list(t.path(), "uno", &rules("ads.example")).unwrap();
        store_list(t.path(), "dos", &rules("evil.example")).unwrap();
        let (engines, ids) = build_from_disk(t.path(), &lists).unwrap();
        let mut state = State::default();
        store_engines(t.path(), &mut state, &engines, ids).unwrap();
        // Se quita una lista de la configuración: la caché ya no corresponde.
        assert!(load_engines(t.path(), &State::read(t.path()), &lists[..1]).is_none());
    }

    #[test]
    fn invalid_stored_list_is_skipped() {
        let t = TempDir::new("badlist");
        let lists = lists();
        store_list(t.path(), "uno", "<html>no es una lista</html>").unwrap();
        assert!(build_from_disk(t.path(), &lists).is_none());
        store_list(t.path(), "dos", &rules("evil.example")).unwrap();
        let (engines, _) = build_from_disk(t.path(), &lists).unwrap();
        assert_eq!((engines.content_lists(), engines.threat_lists()), (0, 1));
    }

    #[test]
    fn unsafe_ids_never_touch_disk() {
        let t = TempDir::new("unsafeid");
        assert!(store_list(t.path(), "../fuera", "x").is_err());
    }

    #[test]
    fn validators_survive_the_state_file() {
        let t = TempDir::new("validadores");
        let mut s = State::default();
        s.mark_fetched("uno", 100);
        s.set_validators(
            "uno",
            Validators {
                etag: Some("W/\"6b05-1f7e\"".to_owned()),
                last_modified: Some("Tue, 24 Nov 2026 19:56:28 GMT".to_owned()),
            },
        );
        s.set_validators(
            "dos",
            Validators {
                etag: None,
                last_modified: Some("Mon, 23 Nov 2026 10:00:00 GMT".to_owned()),
            },
        );
        s.write(t.path()).unwrap();
        let mut back = State::read(t.path());
        assert_eq!(back.validators("uno"), s.validators("uno"));
        assert_eq!(back.validators("dos"), s.validators("dos"));
        assert!(back.is_fresh("uno", 100, Duration::from_secs(1)));
        // Sin validadores nuevos se borra el viejo.
        back.set_validators("uno", Validators::default());
        assert_eq!(back.validators("uno"), None);
    }

    #[test]
    fn bad_validator_lines_are_ignored() {
        let s = State::parse(
            "tn-shield-estado 1\netag ../x \"a\"\netag uno \nmodificada dos ñ\netag tres \"ok\"\n",
        );
        assert_eq!(s.validators("uno"), None);
        assert_eq!(s.validators("dos"), None);
        assert_eq!(
            s.validators("tres").and_then(|v| v.etag.as_deref()),
            Some("\"ok\"")
        );
    }

    #[test]
    fn same_text_is_not_rewritten() {
        let t = TempDir::new("igual");
        let text = rules("ads.example");
        assert_eq!(store_list(t.path(), "uno", &text).unwrap(), Stored::Changed);
        assert_eq!(store_list(t.path(), "uno", &text).unwrap(), Stored::Same);
        let other = rules("otro.example");
        assert_eq!(
            store_list(t.path(), "uno", &other).unwrap(),
            Stored::Changed
        );
    }

    #[test]
    fn engines_from_disk_match_engines_from_memory() {
        let t = TempDir::new("armado");
        let (ads, evil) = (rules("ads.example"), rules("evil.example"));
        store_list(t.path(), "uno", &ads).unwrap();
        store_list(t.path(), "dos", &evil).unwrap();
        let (from_disk, ids) = build_from_disk(t.path(), &lists()).unwrap();
        assert_eq!(ids, ["dos", "uno"]);
        let from_memory = Engines::from_lists(&[&ads], &[&evil]);
        assert_eq!(from_disk.serialize(), from_memory.serialize());
        assert_eq!(from_disk.content_lists(), 1);
        assert_eq!(from_disk.threat_lists(), 1);
    }

    #[test]
    fn a_tiny_download_never_replaces_a_good_list() {
        let t = TempDir::new("encogida");
        let good: String = (0..1_000).map(|i| format!("||ads{i}.example^\n")).collect();
        store_list(t.path(), "uno", &good).unwrap();
        let tiny: String = (0..10).map(|i| format!("||otro{i}.example^\n")).collect();
        assert!(store_list(t.path(), "uno", &tiny).is_err());
        assert_eq!(load_list(t.path(), "uno").unwrap(), good);
        // Un cambio normal sí se guarda.
        let next: String = (0..900).map(|i| format!("||nuevo{i}.example^\n")).collect();
        store_list(t.path(), "uno", &next).unwrap();
        assert_eq!(load_list(t.path(), "uno").unwrap(), next);
    }
}

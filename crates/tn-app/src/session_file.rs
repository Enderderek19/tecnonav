//! Lectura y escritura del archivo de sesión (pestañas abiertas) de una persona.
//!
//! El formato vive en `tn-tabs` (versión 4: una sección por ventana); aquí solo está el disco. Solución simple hasta que exista
//! `tn-store` (etapa 3).

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use tn_tabs::SessionSet;

const FILE_NAME: &str = "sesion.txt";
const TEMP_SUFFIX: &str = ".tmp";
/// Copia de una sesión que no se pudo leer (`sesion.txt.danada`), para que el primer guardado
/// no la pise.
const DAMAGED_SUFFIX: &str = ".danada";
/// El formato rechaza más de 1 MiB; no vale la pena leer un archivo mayor.
const MAX_BYTES: u64 = 1024 * 1024;

pub fn path_in(persona_dir: &Path) -> PathBuf {
    persona_dir.join(FILE_NAME)
}

/// Sesión guardada (todas las ventanas), o `None` si no hay archivo, es demasiado grande o no
/// se entiende. Un archivo de las versiones 1 a 3 sale como una sola ventana. Un archivo dañado
/// no impide arrancar: se registra, se aparta como `sesion.txt.danada` y se empieza sin sesión.
pub fn load(path: &Path) -> Option<SessionSet> {
    let size = fs::metadata(path).ok()?.len();
    if size > MAX_BYTES {
        log::warn!("archivo de sesión demasiado grande ({size} bytes); se ignora");
        set_aside(path);
        return None;
    }
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            log::warn!("no se pudo leer la sesión: {err}");
            set_aside(path);
            return None;
        }
    };
    match SessionSet::from_text_counted(&text) {
        Ok((session, skipped)) => {
            if skipped > 0 {
                log::warn!("sesión: {skipped} líneas ilegibles se omitieron");
            }
            Some(session)
        }
        Err(err) => {
            log::warn!("sesión guardada no válida: {err}");
            set_aside(path);
            None
        }
    }
}

/// `path` con `suffix` al final del nombre.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Renombra la sesión ilegible a `<nombre>.danada` (reemplaza una copia anterior).
fn set_aside(path: &Path) {
    match fs::rename(path, sibling(path, DAMAGED_SUFFIX)) {
        Ok(()) => log::warn!("la sesión ilegible se guardó aparte ({DAMAGED_SUFFIX})"),
        Err(err) => log::warn!("no se pudo apartar la sesión ilegible: {err}"),
    }
}

/// Número de orden de cada guardado pedido. Con guardados en hilos de trabajo, el que llega
/// tarde con un texto viejo no debe pisar al más nuevo.
static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
/// Serializa las escrituras (comparten el mismo temporal) y recuerda el último número escrito.
static GATE: Mutex<u64> = Mutex::new(0);
/// Algún guardado en segundo plano falló desde la última revisión.
static FAILED: AtomicBool = AtomicBool::new(false);

/// Guarda la sesión sin esperar: la escritura (con espera de disco) corre en un hilo de un
/// disparo. El texto ya viene armado desde el hilo de interfaz. Si falla, se enciende la marca
/// que lee [`take_failure`].
pub fn save_in_background(path: PathBuf, text: String) {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let spawned = std::thread::Builder::new()
        .name("guardar-sesion".into())
        .spawn(move || {
            if let Err(err) = write_ordered(&GATE, &path, &text, seq) {
                log::warn!("no se pudo guardar la sesión: {err}");
                FAILED.store(true, Ordering::Release);
            }
        });
    if let Err(err) = spawned {
        log::warn!("no se pudo crear el hilo de guardado: {err}");
        FAILED.store(true, Ordering::Release);
    }
}

/// Guarda la sesión y espera a que quede en disco, tras esperar al guardado en curso. Solo para
/// el cierre y el fin de sesión de Windows, donde esperar no frena a nadie.
pub fn save_blocking(path: &Path, text: &str) -> io::Result<()> {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    write_ordered(&GATE, path, text, seq)
}

/// Dice si algún guardado en segundo plano falló desde la última vez y baja la marca.
pub fn take_failure() -> bool {
    FAILED.swap(false, Ordering::AcqRel)
}

/// Escribe bajo el cerrojo, salvo que ya se haya escrito algo más nuevo.
fn write_ordered(gate: &Mutex<u64>, path: &Path, text: &str, seq: u64) -> io::Result<()> {
    let mut last = gate.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if seq < *last {
        return Ok(());
    }
    write_durable(path, text)?;
    *last = seq;
    Ok(())
}

/// Escribe primero un archivo temporal y luego lo renombra, para que un corte a mitad de
/// escritura no dañe la sesión anterior.
fn write_durable(path: &Path, text: &str) -> io::Result<()> {
    let Some(dir) = path.parent() else {
        return Err(io::Error::other("ruta de sesión sin carpeta"));
    };
    fs::create_dir_all(dir)?;
    let temp = sibling(path, TEMP_SUFFIX);
    {
        let mut file = fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        // A disco antes del renombre: si se corta la luz justo después, el archivo nuevo no
        // queda vacío en lugar del anterior.
        file.sync_all()?;
    }
    fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carpeta(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tn-sesion-{nombre}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn un_guardado_viejo_no_pisa_a_uno_nuevo() {
        let dir = carpeta("orden");
        let path = dir.join(FILE_NAME);
        let gate = Mutex::new(0);
        write_ordered(&gate, &path, "nuevo", 5).unwrap();
        write_ordered(&gate, &path, "viejo", 4).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "nuevo");
        write_ordered(&gate, &path, "mas nuevo", 6).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "mas nuevo");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn una_sesion_ilegible_se_aparta_y_no_se_pierde() {
        let dir = carpeta("danada");
        let path = dir.join(FILE_NAME);
        fs::write(&path, "esto no es una sesion").unwrap();
        assert!(load(&path).is_none());
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(dir.join("sesion.txt.danada")).unwrap(),
            "esto no es una sesion"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_guardado_fallido_devuelve_error() {
        let dir = carpeta("fallo");
        // La "carpeta" del archivo es un archivo: crear el temporal falla.
        let bloqueo = dir.join("archivo");
        fs::write(&bloqueo, "x").unwrap();
        let gate = Mutex::new(0);
        assert!(write_ordered(&gate, &bloqueo.join(FILE_NAME), "x", 1).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn una_sesion_de_varias_ventanas_se_guarda_y_se_lee_entera() {
        let dir = carpeta("varias");
        let path = dir.join(FILE_NAME);
        let ventana = |url: &str| tn_tabs::Session {
            tabs: vec![tn_tabs::SessionTab {
                url: url.to_owned(),
                title: String::new(),
                context: tn_tabs::DEFAULT_CONTEXT,
                pinned: false,
                group: None,
            }],
            groups: Vec::new(),
            active: Some(0),
        };
        let set = SessionSet {
            windows: vec![ventana("https://a.test/"), ventana("https://b.test/")],
        };
        save_blocking(&path, &set.to_text()).unwrap();
        assert_eq!(load(&path), Some(set));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn una_sesion_de_la_version_3_se_lee_como_una_ventana() {
        let dir = carpeta("v3");
        let path = dir.join(FILE_NAME);
        fs::write(
            &path,
            "tecnonav-sesion 3\nactiva 1\ngrupo\t7\tturquesa\t0\tTrabajo\n\
             https://a.test/\tA\nhttps://b.test/\tB\t1\tg7\n",
        )
        .unwrap();
        let set = load(&path).unwrap();
        assert_eq!(set.windows.len(), 1);
        assert_eq!(set.windows[0].tabs.len(), 2);
        assert_eq!(set.windows[0].groups.len(), 1);
        assert_eq!(set.windows[0].active, Some(1));
        // Sigue donde estaba: leer no la aparta.
        assert!(path.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}

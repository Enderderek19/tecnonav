//! Ventana privada (1.13.0): un proceso aparte que no deja rastro de la navegación.
//!
//! `tecnonav.exe --privada` abre un TECNO NAV que no escribe nada de lo que se navega:
//!
//! - Sus datos viven en una carpeta propia, `privada\<proceso>-<marca>` dentro de la carpeta de
//!   datos, que se borra al cerrar (después de que terminen los procesos del motor). Si el
//!   programa se cae, la borra el próximo TECNO NAV que abra una ventana privada o la principal.
//! - El motor crea las vistas en modo InPrivate: cookies, caché y almacenamiento de los sitios
//!   solo en memoria.
//! - La base (historial, marcadores, descargas, íconos) es una base en memoria: nada a disco.
//! - No guarda la sesión, no escribe el registro de actividad y no usa el gestor de contraseñas.
//! - Lee una copia de los ajustes de la persona (tema, consentimiento): lo que se cambie desde
//!   la ventana privada se pierde al cerrarla.
//!
//! Lo que queda fuera del alcance de un navegador se dice en `docs/decisiones.md`: archivos
//! descargados, la caché de nombres (DNS) de Windows y lo que ven el sitio y el proveedor de
//! internet (para eso, la ventana con Tor: `--privada=tor`, ver `tor`).

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tn_profiles::{DataRoot, PersonaId};

use crate::{instance, settings};

/// Marca de la línea de órdenes que abre una ventana privada.
pub const FLAG: &str = "--privada";
/// Marca de la ventana privada con Tor.
pub const FLAG_TOR: &str = "--privada=tor";
/// Carpeta, dentro de la carpeta de datos, donde viven las carpetas temporales.
const BASE_DIR: &str = "privada";
/// Candado de cada carpeta temporal: mientras su ventana vive, nadie la borra.
const LOCK_NAME: &str = "privada.lock";
/// Cuánto se espera a que terminen los procesos del motor antes de borrar la carpeta.
const ENGINE_EXIT: Duration = Duration::from_secs(10);

/// Clase de ventana privada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateKind {
    /// Sin rastro en el equipo; el sitio ve la conexión de siempre.
    Plain,
    /// Además, por la red Tor: el sitio no ve la IP (ver `tor`).
    Tor,
}

impl PrivateKind {
    /// Nombre que se ve en la barra (la de Tor dice además cómo va la conexión).
    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Privada",
            Self::Tor => "Tor",
        }
    }

    /// Lo que se suma al título de la ventana.
    pub fn title(self) -> &'static str {
        match self {
            Self::Plain => "Ventana privada",
            Self::Tor => "Ventana privada con Tor",
        }
    }

    fn flag(self) -> &'static str {
        match self {
            Self::Plain => FLAG,
            Self::Tor => FLAG_TOR,
        }
    }
}

/// Separa la marca de ventana privada de los argumentos. Solo cuenta antes de `--` (lo que
/// sigue son direcciones). Devuelve la clase pedida y los argumentos sin la marca.
pub fn take_flag(args: Vec<String>) -> (Option<PrivateKind>, Vec<String>) {
    let mut kind = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut addresses = false;
    for arg in args {
        if !addresses && arg == FLAG {
            kind = Some(PrivateKind::Plain);
            continue;
        }
        if !addresses && arg == FLAG_TOR {
            kind = Some(PrivateKind::Tor);
            continue;
        }
        addresses |= arg == "--";
        rest.push(arg);
    }
    (kind, rest)
}

/// Carpeta temporal de una ventana privada, con su candado.
pub struct PrivateRoot {
    dir: PathBuf,
    lock: Option<instance::InstanceLock>,
}

impl PrivateRoot {
    /// Carpeta de datos de la ventana privada.
    pub fn root(&self) -> DataRoot {
        DataRoot::at(self.dir.clone())
    }

    /// Ruta de la carpeta temporal.
    pub fn path(&self) -> &Path {
        &self.dir
    }
}

/// Arma la carpeta temporal de esta ventana privada dentro de `real` y copia los ajustes que
/// necesita para abrir como siempre (tema, consentimiento, carpeta de descargas). De paso borra
/// las carpetas que dejaron ventanas privadas que se cayeron.
pub fn prepare(real: &DataRoot) -> io::Result<PrivateRoot> {
    let base = real.path().join(BASE_DIR);
    fs::create_dir_all(&base)?;
    purge_stale(&base);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let dir = base.join(format!("{}-{stamp:08x}", std::process::id()));
    let lock = match instance::claim_named(&dir, LOCK_NAME)? {
        instance::Claim::First(lock) => lock,
        instance::Claim::Running => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "carpeta privada en uso",
            ));
        }
    };
    let private = DataRoot::at(dir.clone());
    let persona = PersonaId::default_persona();
    copy_if_present(
        &settings::path_in(real.path()),
        &settings::path_in(private.path()),
    )?;
    copy_if_present(
        &settings::path_in(&real.persona_dir(&persona)),
        &settings::path_in(&private.persona_dir(&persona)),
    )?;
    Ok(PrivateRoot {
        dir,
        lock: Some(lock),
    })
}

fn copy_if_present(from: &Path, to: &Path) -> io::Result<()> {
    if !from.is_file() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(from, to).map(|_| ())
}

/// ¿Es el nombre de una carpeta temporal de ventana privada (`<proceso>-<marca hex>`)? Solo
/// esas se borran: nada que la persona haya dejado ahí a mano.
fn is_private_dir_name(name: &str) -> bool {
    let Some((pid, stamp)) = name.split_once('-') else {
        return false;
    };
    !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && stamp.len() == 8
        && stamp.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Borra las carpetas temporales cuya ventana privada ya no vive (se cayó o la apagaron).
/// Una carpeta con su candado tomado es de una ventana abierta: no se toca.
pub fn purge_stale(base: &Path) {
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let is_ours = name.to_str().is_some_and(is_private_dir_name);
        if !is_ours || !path.is_dir() || instance::is_held(&path, LOCK_NAME) {
            continue;
        }
        match fs::remove_dir_all(&path) {
            Ok(()) => log::info!("carpeta de una ventana privada anterior borrada"),
            Err(err) => log::warn!("no se pudo borrar una carpeta privada anterior: {err}"),
        }
    }
}

/// Borra las carpetas privadas abandonadas de la carpeta de datos `real` (al abrir la ventana
/// principal).
pub fn purge_stale_in(real: &DataRoot) {
    purge_stale(&real.path().join(BASE_DIR));
}

/// Al cerrar la ventana privada: espera a que terminen los procesos del motor `engines`, suelta
/// el candado y borra la carpeta temporal entera.
pub fn finish(mut root: PrivateRoot, engines: &[u32]) {
    for &pid in engines {
        if !tn_shell::wait_engine_exit(pid, ENGINE_EXIT) {
            log::warn!("el motor de la ventana privada no terminó a tiempo");
        }
    }
    drop(root.lock.take());
    // El motor puede tardar un instante en soltar sus archivos después de salir.
    for attempt in 0..5 {
        match fs::remove_dir_all(&root.dir) {
            Ok(()) => return,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return,
            Err(err) if attempt == 4 => {
                eprintln!("No se pudo borrar la carpeta de la ventana privada: {err}");
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Abre una ventana privada nueva en otro proceso.
pub fn launch(kind: PrivateKind) {
    let started =
        std::env::current_exe().and_then(|exe| Command::new(exe).arg(kind.flag()).spawn());
    match started {
        Ok(_) => log::info!("ventana privada pedida"),
        Err(err) => log::warn!("no se pudo abrir la ventana privada: {err}"),
    }
}

/// Abre TECNO NAV normal (desde una ventana privada, «Nueva ventana»): la instancia abierta
/// decide qué perfil (la página de perfiles) o abre la principal si no hay ninguna.
pub fn launch_normal() {
    let started = std::env::current_exe().and_then(|exe| Command::new(exe).spawn());
    if let Err(err) = started {
        log::warn!("no se pudo abrir una ventana normal: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_flag_is_taken_only_before_the_addresses() {
        assert_eq!(
            take_flag(args(&["--privada"])),
            (Some(PrivateKind::Plain), Vec::new())
        );
        assert_eq!(
            take_flag(args(&["--privada", "--", "a.example"])),
            (Some(PrivateKind::Plain), args(&["--", "a.example"]))
        );
        // Después de `--` es una dirección (o una búsqueda), no la marca.
        assert_eq!(
            take_flag(args(&["--", "--privada"])),
            (None, args(&["--", "--privada"]))
        );
        assert_eq!(
            take_flag(args(&["a.example"])),
            (None, args(&["a.example"]))
        );
        assert_eq!(
            take_flag(args(&["--privadas"])),
            (None, args(&["--privadas"]))
        );
        assert_eq!(
            take_flag(args(&["--privada=tor", "a.example"])),
            (Some(PrivateKind::Tor), args(&["a.example"]))
        );
        assert_eq!(
            take_flag(args(&["--", "--privada=tor"])),
            (None, args(&["--", "--privada=tor"]))
        );
        assert_eq!(
            take_flag(args(&["--privada=TOR"])),
            (None, args(&["--privada=TOR"]))
        );
        assert_eq!(PrivateKind::Tor.flag(), "--privada=tor");
        assert_eq!(PrivateKind::Plain.flag(), "--privada");
    }

    #[test]
    fn only_private_folder_names_are_purged() {
        assert!(is_private_dir_name("1234-0abc12ef"));
        for name in [
            "",
            "1234",
            "abc-0abc12ef",
            "1234-0abc12e",
            "1234-0abc12eg",
            "-0abc12ef",
        ] {
            assert!(!is_private_dir_name(name), "{name}");
        }
    }

    #[test]
    fn prepare_copies_settings_and_finish_removes_everything() {
        let base = std::env::temp_dir().join(format!("tn-privada-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let real = DataRoot::at(base.join("real"));
        let persona = PersonaId::default_persona();
        fs::create_dir_all(real.persona_dir(&persona)).unwrap();
        fs::write(settings::path_in(real.path()), b"{\"tema\":\"claro\"}").unwrap();
        fs::write(
            settings::path_in(&real.persona_dir(&persona)),
            b"{\"pausa\":[]}",
        )
        .unwrap();
        // Una carpeta de una ventana que se cayó, y algo que no es de una ventana privada.
        let stale = real.path().join(BASE_DIR).join("99-0000abcd");
        fs::create_dir_all(stale.join("webview")).unwrap();
        let other = real.path().join(BASE_DIR).join("notas");
        fs::create_dir_all(&other).unwrap();

        let private = prepare(&real).unwrap();
        assert!(!stale.exists(), "la abandonada se borra");
        assert!(
            other.exists(),
            "lo que no es de una ventana privada se queda"
        );
        let root = private.root();
        assert_eq!(
            fs::read(settings::path_in(root.path())).unwrap(),
            b"{\"tema\":\"claro\"}"
        );
        assert!(settings::path_in(&root.persona_dir(&persona)).is_file());
        // Mientras vive, otra purga no la toca.
        purge_stale(&real.path().join(BASE_DIR));
        assert!(root.path().is_dir());

        let dir = root.path().to_path_buf();
        fs::write(dir.join("rastro.txt"), b"x").unwrap();
        finish(private, &[]);
        assert!(!dir.exists());
        let _ = fs::remove_dir_all(&base);
    }
}

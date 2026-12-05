//! Una ventana por contexto. Cada contexto de una persona se abre en su propia ventana, que es
//! su propio `tecnonav.exe`, como dos navegadores distintos. Todas comparten el entorno de
//! WebView2 de la persona (sus procesos del motor) y su base; cada una tiene su sesión.
//!
//! Archivos en la carpeta de la persona, por contexto `n`:
//! - `instancia-n.lock`: candado de la ventana abierta (ver [`crate::instance`]).
//! - `sesion.txt` (contexto principal) o `sesion-n.txt`: sus pestañas.
//! - `ventana-n.abierta`: la ventana de un contexto secundario sigue abierta. Si al cerrar
//!   TECNO NAV (o al apagar Windows) quedó, la próxima vez se vuelve a abrir con sus pestañas.
//! - `boleto-n.txt`: permiso de un solo uso para abrir sin clave el contexto de una persona con
//!   clave, porque otra ventana ya la desbloqueó. Vale unos segundos.
//! - `tecnonav-n.db`: historial, marcadores e íconos del perfil (el principal usa `tecnonav.db`).
//! - `perfil-borrado-n`: el perfil se borró de la lista y sus datos esperan a que no quede
//!   ninguna ventana de la persona abierta para irse del disco (ver [`purge_deleted`]).

use std::{
    collections::hash_map::RandomState,
    fs,
    hash::{BuildHasher, Hasher},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use tn_profiles::{MAIN_CONTEXT_ID, PersonaId, Registry};
use tn_tabs::Session;

use crate::{registry_file, session_file};

const PERSONA_FLAG: &str = "--persona=";
const CONTEXT_FLAG: &str = "--contexto=";
const TICKET_FLAG: &str = "--boleto=";
const RESTORE_FLAG: &str = "--restaurar";
/// Desde aquí todo son direcciones. Windows abre los enlaces con `-- "dirección"`: una dirección
/// con comillas no puede colar una de las marcas de arriba.
const ONLY_ADDRESSES: &str = "--";
/// Cuánto vale un boleto desde que se escribió.
const TICKET_TTL: Duration = Duration::from_secs(60);
/// Un boleto es un texto corto; uno mayor no es nuestro.
const MAX_TICKET_BYTES: u64 = 128;

/// La ventana de un contexto que pidió otra ventana (por la línea de órdenes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub persona: PersonaId,
    pub context: u32,
    pub ticket: Option<String>,
    /// Reapertura al arrancar: si ya está abierta, no se trae al frente.
    pub restore: bool,
}

/// Separa las marcas propias del resto de argumentos (direcciones sin validar).
pub fn parse(args: impl IntoIterator<Item = String>) -> (Option<Target>, Vec<String>) {
    let mut persona = None;
    let mut context = None;
    let mut ticket = None;
    let mut restore = false;
    let mut rest = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == ONLY_ADDRESSES {
            // Ninguna dirección real lleva comillas ni caracteres de control.
            rest.extend(args.filter(|text| !text.contains(|c: char| c == '"' || c.is_control())));
            break;
        }
        if let Some(value) = arg.strip_prefix(PERSONA_FLAG) {
            persona = PersonaId::new(value).ok();
        } else if let Some(value) = arg.strip_prefix(CONTEXT_FLAG) {
            context = value.parse::<u32>().ok().filter(|&n| n > 0);
        } else if let Some(value) = arg.strip_prefix(TICKET_FLAG) {
            ticket = Some(value.to_owned()).filter(|t| is_token(t));
        } else if arg == RESTORE_FLAG {
            restore = true;
        } else {
            rest.push(arg);
        }
    }
    let target = persona.zip(context).map(|(persona, context)| Target {
        persona,
        context,
        ticket,
        restore,
    });
    (target, rest)
}

pub fn lock_name(context: u32) -> String {
    format!("instancia-{context}.lock")
}

/// Sesión del contexto: la del principal conserva el nombre de siempre.
pub fn session_path(persona_dir: &Path, context: u32) -> PathBuf {
    if context == MAIN_CONTEXT_ID {
        session_file::path_in(persona_dir)
    } else {
        persona_dir.join(format!("sesion-{context}.txt"))
    }
}

/// Nombre del registro de la ventana: cada proceso escribe el suyo.
pub fn log_stem(target: Option<&Target>) -> String {
    match target {
        Some(t) if t.context != MAIN_CONTEXT_ID => {
            format!("tecnonav-{}-{}", t.persona.as_str(), t.context)
        }
        _ => "tecnonav".to_owned(),
    }
}

fn marker_path(persona_dir: &Path, context: u32) -> PathBuf {
    persona_dir.join(format!("ventana-{context}.abierta"))
}

fn ticket_path(persona_dir: &Path, context: u32) -> PathBuf {
    persona_dir.join(format!("boleto-{context}.txt"))
}

/// Anota (o borra) que la ventana del contexto está abierta.
pub fn mark_open(persona_dir: &Path, context: u32, open: bool) {
    let path = marker_path(persona_dir, context);
    let result = if open {
        fs::write(&path, b"")
    } else {
        match fs::remove_file(&path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    };
    if let Err(err) = result {
        log::warn!("no se pudo anotar la ventana del contexto {context}: {err}");
    }
}

/// La ventana del contexto quedó abierta la última vez.
pub fn marked_open(persona_dir: &Path, context: u32) -> bool {
    marker_path(persona_dir, context).exists()
}

/// Usa el boleto del contexto: lo borra y dice si coincide con `token` y sigue vigente.
pub fn take_ticket(persona_dir: &Path, context: u32, token: &str) -> bool {
    let path = ticket_path(persona_dir, context);
    let Ok(meta) = fs::metadata(&path) else {
        return false;
    };
    let fresh = meta.len() <= MAX_TICKET_BYTES
        && meta
            .modified()
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age <= TICKET_TTL);
    let stored = fs::read_to_string(&path).unwrap_or_default();
    let _ = fs::remove_file(&path);
    fresh && is_token(token) && stored.trim() == token
}

/// 128 bits al azar en hexadecimal. Las claves de `RandomState` salen del generador del
/// sistema; dos estados distintos sobre entradas distintas dan dos mitades independientes.
fn new_token() -> String {
    let half = |salt: u8| {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u8(salt);
        hasher.write_u128(
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        hasher.finish()
    };
    format!("{:016x}{:016x}", half(1), half(2))
}

fn is_token(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Abre (o trae al frente) la ventana del contexto `context` de la persona. Con
/// `unlocked_password`, la persona tiene clave y esta ventana ya la desbloqueó: la nueva recibe
/// un boleto y no la vuelve a pedir. Con `registry`, el archivo de personas se guarda antes
/// (un contexto recién creado debe estar en él cuando la ventana nueva lo lea). Escribe y lanza
/// en un hilo de un disparo.
pub fn open_window(
    persona_dir: PathBuf,
    persona: PersonaId,
    context: u32,
    unlocked_password: bool,
    restore: bool,
    registry: Option<Registry>,
) {
    let spawned = std::thread::Builder::new()
        .name("abrir-ventana".into())
        .spawn(move || {
            if let Some(registry) = registry
                && !registry_file::save_ordered(&registry)
            {
                return;
            }
            let mut args = vec![
                format!("{PERSONA_FLAG}{}", persona.as_str()),
                format!("{CONTEXT_FLAG}{context}"),
            ];
            if unlocked_password {
                let token = new_token();
                if let Err(err) = fs::write(ticket_path(&persona_dir, context), &token) {
                    log::warn!("no se pudo preparar el boleto de la ventana: {err}");
                    return;
                }
                args.push(format!("{TICKET_FLAG}{token}"));
            }
            if restore {
                args.push(RESTORE_FLAG.to_owned());
            }
            if tn_shell::launch_sibling(&args) {
                log::info!("ventana del contexto {context} pedida");
            }
        });
    if let Err(err) = spawned {
        log::warn!("no se pudo crear el hilo para abrir la ventana: {err}");
    }
}

/// Sesión de las versiones con todos los contextos en una ventana: las pestañas de cada
/// contexto secundario (que exista, según `exists`) pasan a su propia sesión y su ventana queda
/// anotada para abrirse. Si esa sesión ya existe no se pisa. Devuelve si `session` cambió.
pub fn split_legacy(
    session: &mut Session,
    persona_dir: &Path,
    exists: impl Fn(u32) -> bool,
) -> bool {
    let mut contexts: Vec<u32> = session
        .tabs
        .iter()
        .map(|t| t.context)
        .filter(|&c| c != MAIN_CONTEXT_ID && exists(c))
        .collect();
    contexts.sort_unstable();
    contexts.dedup();
    if contexts.is_empty() {
        return false;
    }
    let active_context = session
        .active
        .and_then(|i| session.tabs.get(i))
        .map(|t| t.context);
    let active_url = session
        .active
        .and_then(|i| session.tabs.get(i))
        .map(|t| t.url.clone());
    for &context in &contexts {
        let tabs: Vec<_> = session
            .tabs
            .iter()
            .filter(|t| t.context == context)
            .cloned()
            .collect();
        let path = session_path(persona_dir, context);
        if !path.exists() {
            let active = (active_context == Some(context))
                .then(|| {
                    tabs.iter()
                        .position(|t| Some(&t.url) == active_url.as_ref())
                })
                .flatten()
                .or(Some(0));
            // Los grupos viajan enteros: `to_text` solo escribe los que usa alguna pestaña.
            let text = Session {
                tabs,
                active,
                groups: session.groups.clone(),
            }
            .to_text();
            if let Err(err) = session_file::save_blocking(&path, &text) {
                // Sin su propia sesión, las pestañas se quedan en la principal.
                log::warn!("no se pudo separar la sesión del contexto {context}: {err}");
                continue;
            }
        }
        mark_open(persona_dir, context, true);
        let kept_active = session.active.and_then(|i| session.tabs.get(i)).cloned();
        session.tabs.retain(|t| t.context != context);
        session.active = kept_active
            .and_then(|a| session.tabs.iter().position(|t| *t == a))
            .or((!session.tabs.is_empty()).then_some(0));
    }
    log::info!("sesión separada por contexto: {} contextos", contexts.len());
    true
}

fn deleted_marker(persona_dir: &Path, context: u32) -> PathBuf {
    persona_dir.join(format!("perfil-borrado-{context}"))
}

/// Anota que el perfil `context` se borró: sus datos se van del disco con [`purge_deleted`].
/// La ventana del perfil ya no se reabre al arrancar.
pub fn mark_deleted(persona_dir: &Path, context: u32) {
    if context == MAIN_CONTEXT_ID {
        return;
    }
    if let Err(err) = fs::write(deleted_marker(persona_dir, context), b"") {
        log::warn!("no se pudo anotar el perfil borrado {context}: {err}");
    }
    mark_open(persona_dir, context, false);
}

/// Perfiles borrados cuyos datos siguen en el disco.
pub fn pending_deleted(persona_dir: &Path) -> Vec<u32> {
    let Ok(entries) = fs::read_dir(persona_dir) else {
        return Vec::new();
    };
    let mut ids: Vec<u32> = entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name();
            name.to_str()?.strip_prefix("perfil-borrado-")?.parse().ok()
        })
        .filter(|id| *id != MAIN_CONTEXT_ID)
        .collect();
    ids.sort_unstable();
    ids
}

/// Archivos y carpetas de un perfil (nunca del principal) dentro de la carpeta de la persona.
fn profile_paths(persona_dir: &Path, context: u32) -> (Vec<PathBuf>, PathBuf) {
    let files = vec![
        persona_dir.join(format!("tecnonav-{context}.db")),
        persona_dir.join(format!("tecnonav-{context}.db-wal")),
        persona_dir.join(format!("tecnonav-{context}.db-shm")),
        persona_dir.join(format!("sesion-{context}.txt")),
        marker_path(persona_dir, context),
        ticket_path(persona_dir, context),
        persona_dir.join(lock_name(context)),
    ];
    let webview = persona_dir
        .join("webview")
        .join("EBWebView")
        .join(format!("WV2Profile_contexto-{context}"));
    (files, webview)
}

/// Borra del disco los datos de un perfil borrado: cookies y cuentas (su perfil de WebView2),
/// historial, marcadores, sesión. Solo se llama sin ninguna ventana de la persona abierta, con
/// el motor cerrado. Si algo queda (el motor tarda en soltar archivos), la marca se conserva y
/// se intenta otra vez la próxima vez.
pub fn purge_deleted(persona_dir: &Path, context: u32) -> bool {
    if context == MAIN_CONTEXT_ID {
        return false;
    }
    let (files, webview) = profile_paths(persona_dir, context);
    let mut done = true;
    for file in files {
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                log::warn!("no se pudo borrar un archivo del perfil {context}: {err}");
                done = false;
            }
        }
    }
    match fs::remove_dir_all(&webview) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            log::warn!("no se pudieron borrar las cookies del perfil {context}: {err}");
            done = false;
        }
    }
    if done && let Err(err) = fs::remove_file(deleted_marker(persona_dir, context)) {
        log::warn!("no se pudo quitar la marca del perfil borrado {context}: {err}");
    }
    done
}

#[cfg(test)]
mod tests {
    #[test]
    fn un_perfil_borrado_se_va_del_disco_sin_tocar_el_principal() {
        let dir = std::env::temp_dir().join(format!("tn-perfil-borrado-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cookies = dir
            .join("webview")
            .join("EBWebView")
            .join("WV2Profile_contexto-3");
        fs::create_dir_all(cookies.join("Network")).unwrap();
        fs::write(cookies.join("Network").join("Cookies"), b"x").unwrap();
        let main_cookies = dir.join("webview").join("EBWebView").join("Default");
        fs::create_dir_all(&main_cookies).unwrap();
        for name in [
            "tecnonav.db",
            "tecnonav-3.db",
            "tecnonav-3.db-wal",
            "sesion.txt",
            "sesion-3.txt",
        ] {
            fs::write(dir.join(name), b"x").unwrap();
        }
        mark_open(&dir, 3, true);
        assert!(pending_deleted(&dir).is_empty());
        mark_deleted(&dir, 3);
        mark_deleted(&dir, MAIN_CONTEXT_ID);
        assert!(!marked_open(&dir, 3), "la ventana borrada no se reabre");
        assert_eq!(pending_deleted(&dir), vec![3]);
        assert!(purge_deleted(&dir, 3));
        assert!(pending_deleted(&dir).is_empty());
        assert!(!cookies.exists());
        assert!(!dir.join("tecnonav-3.db").exists());
        assert!(!dir.join("sesion-3.txt").exists());
        assert!(dir.join("tecnonav.db").exists() && dir.join("sesion.txt").exists());
        assert!(main_cookies.exists());
        assert!(!purge_deleted(&dir, MAIN_CONTEXT_ID));
        let _ = fs::remove_dir_all(&dir);
    }

    use tn_tabs::SessionTab;

    use super::*;

    fn carpeta(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tn-ventanas-{nombre}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn tab(url: &str, context: u32) -> SessionTab {
        SessionTab {
            url: url.to_owned(),
            title: String::new(),
            context,
            pinned: false,
            group: None,
        }
    }

    #[test]
    fn after_the_separator_nothing_is_an_option() {
        let (target, rest) = parse(
            [
                "--",
                "https://x.test/",
                "--persona=ana",
                "--contexto=2",
                "--restaurar",
                "https://y.test/\"z",
            ]
            .map(String::from),
        );
        assert_eq!(target, None);
        assert_eq!(
            rest,
            [
                "https://x.test/",
                "--persona=ana",
                "--contexto=2",
                "--restaurar"
            ]
        );
        // Las marcas de antes siguen valiendo.
        let (target, rest) =
            parse(["--persona=ana", "--contexto=2", "--", "a.test"].map(String::from));
        assert_eq!(target.map(|t| t.context), Some(2));
        assert_eq!(rest, ["a.test"]);
    }

    #[test]
    fn las_marcas_propias_se_separan_de_las_direcciones() {
        let (target, rest) = parse(
            [
                "--persona=ana",
                "--contexto=3",
                "ejemplo.com",
                "--restaurar",
            ]
            .map(String::from),
        );
        let target = target.unwrap();
        assert_eq!(
            (target.persona.as_str(), target.context, target.restore),
            ("ana", 3, true)
        );
        assert_eq!(target.ticket, None);
        assert_eq!(rest, ["ejemplo.com"]);
        // Sin persona válida o sin contexto no hay ventana pedida.
        assert!(
            parse(["--persona=Ana", "--contexto=2"].map(String::from))
                .0
                .is_none()
        );
        assert!(
            parse(["--persona=ana", "--contexto=0"].map(String::from))
                .0
                .is_none()
        );
        assert!(parse(["--persona=ana"].map(String::from)).0.is_none());
        // Un boleto mal formado se ignora.
        let (t, _) = parse(["--persona=ana", "--contexto=2", "--boleto=zz"].map(String::from));
        assert_eq!(t.unwrap().ticket, None);
    }

    #[test]
    fn el_boleto_sirve_una_sola_vez() {
        let dir = carpeta("boleto");
        let token = new_token();
        assert!(is_token(&token));
        assert_ne!(token, new_token());
        fs::write(ticket_path(&dir, 2), &token).unwrap();
        assert!(!take_ticket(&dir, 3, &token), "es de otro contexto");
        assert!(take_ticket(&dir, 2, &token));
        assert!(!take_ticket(&dir, 2, &token), "ya se usó");
        fs::write(ticket_path(&dir, 2), &token).unwrap();
        assert!(!take_ticket(&dir, 2, &new_token()), "no coincide");
        assert!(
            !ticket_path(&dir, 2).exists(),
            "uno fallido también se borra"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn la_sesion_mezclada_se_reparte_por_contexto() {
        let dir = carpeta("reparto");
        let mut session = Session {
            tabs: vec![
                tab("https://a.test/", 1),
                tab("https://b.test/", 2),
                tab("https://c.test/", 1),
                tab("https://d.test/", 2),
                tab("https://e.test/", 9),
            ],
            active: Some(3),
            groups: Vec::new(),
        };
        // El contexto 9 ya no existe: se queda (quien llama lo pasa al principal).
        assert!(split_legacy(&mut session, &dir, |c| c == 2));
        let urls: Vec<&str> = session.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(
            urls,
            ["https://a.test/", "https://c.test/", "https://e.test/"]
        );
        assert_eq!(session.active, Some(0));
        let other = session_file::load(&session_path(&dir, 2))
            .unwrap()
            .windows
            .remove(0);
        let urls: Vec<&str> = other.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["https://b.test/", "https://d.test/"]);
        assert_eq!(other.active, Some(1));
        assert!(marked_open(&dir, 2));
        mark_open(&dir, 2, false);
        assert!(!marked_open(&dir, 2));
        // Una sesión que ya está separada no cambia.
        assert!(!split_legacy(&mut session, &dir, |c| c == 2));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn la_sesion_propia_del_contexto_no_se_pisa() {
        let dir = carpeta("nopisa");
        let path = session_path(&dir, 2);
        let own = Session {
            tabs: vec![tab("https://propia.test/", 2)],
            active: Some(0),
            groups: Vec::new(),
        };
        session_file::save_blocking(&path, &own.to_text()).unwrap();
        let mut session = Session {
            tabs: vec![tab("https://a.test/", 1), tab("https://vieja.test/", 2)],
            active: Some(0),
            groups: Vec::new(),
        };
        assert!(split_legacy(&mut session, &dir, |_| true));
        assert_eq!(session.tabs.len(), 1);
        assert_eq!(session_file::load(&path).unwrap().windows, [own]);
        let _ = fs::remove_dir_all(&dir);
    }
}

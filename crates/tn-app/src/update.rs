//! Actualización automática (1.16.0).
//!
//! - Al abrir la ventana principal, como mucho una vez al día y solo si la persona lo dejó
//!   encendido, un hilo de un solo uso baja de GitHub Releases el anuncio de la última versión
//!   (`tecnonav-actualizacion.json`) y su firma (`.sig`). El anuncio vale solo si lo firmó la
//!   llave de TECNOSOFTT (`UPDATE_KEYS`, ECDSA P-256 con la criptografía de Windows).
//! - Si la versión es más nueva, baja el instalador que nombra el anuncio, con tope de tamaño, y
//!   lo acepta solo si su SHA-256 y su tamaño son los del anuncio firmado. Queda en
//!   `%LOCALAPPDATA%\TecnoNav\actualizacion\` y se avisa a la persona.
//! - Al cerrar la última ventana de TECNO NAV, se comprueba el instalador otra vez y corre en
//!   silencio. La próxima vez que se abre, ya es la versión nueva.
//!
//! Nunca baja de versión ni instala algo sin firma. Una copia portátil o de desarrollo (sin el
//! desinstalador de Inno Setup al lado del ejecutable) no busca ni instala nada.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Llaves públicas que pueden firmar anuncios (`BCRYPT_ECCPUBLIC_BLOB` de P-256). Las crea
/// `scripts\publicar-version.ps1 -CrearLlave` en el almacén de llaves de Windows del equipo que
/// publica. Para cambiar de llave, una versión firmada con la vieja trae las dos.
pub const UPDATE_KEYS: &[[u8; tn_shell::UPDATE_PUBLIC_KEY_LEN]] = &[[
    0x45, 0x43, 0x53, 0x31, 0x20, 0x00, 0x00, 0x00, 0xaf, 0x11, 0x90, 0xd0, 0xd6, 0xed, 0x4f, 0x48,
    0xa3, 0x62, 0x5e, 0xe8, 0x0f, 0x30, 0xc7, 0xc9, 0x22, 0x8f, 0xd3, 0xf9, 0x83, 0xf8, 0xd7, 0x2a,
    0xee, 0x5a, 0xf0, 0x9f, 0xd0, 0x65, 0x1e, 0xd3, 0x70, 0x9d, 0xd1, 0x67, 0x62, 0xc4, 0x2b, 0x92,
    0x15, 0x47, 0x98, 0x09, 0x7f, 0xc5, 0x4e, 0x20, 0xdc, 0x9d, 0x5a, 0x94, 0x58, 0xe2, 0xc1, 0xc0,
    0x30, 0x7b, 0xd8, 0x87, 0x8e, 0x29, 0x63, 0x28,
]];

/// Versiones publicadas del repositorio público.
const RELEASES: &str = "https://github.com/Enderderek19/tecnonav/releases";
const MANIFEST_NAME: &str = "tecnonav-actualizacion.json";
const SIGNATURE_NAME: &str = "tecnonav-actualizacion.sig";
/// El anuncio ocupa unos 250 bytes.
const MAX_MANIFEST_BYTES: usize = 4 * 1024;
/// El instalador de la 1.15 ocupa 12 MiB; con Tor y margen, nunca más de esto.
const MAX_INSTALLER_BYTES: u64 = 64 * 1024 * 1024;
/// Una consulta al día como mucho.
const CHECK_EVERY_MS: u64 = 24 * 60 * 60 * 1000;
const DIR_NAME: &str = "actualizacion";
const STATE_NAME: &str = "estado.json";
const STATE_TEMP: &str = "estado.json.tmp";
const PART_SUFFIX: &str = ".parcial";
/// Veces que se intenta correr un instalador antes de descartarlo (si falla, la persona no
/// lo ve: corre en silencio).
const MAX_ATTEMPTS: u32 = 3;
/// `FILE_SHARE_READ`: mientras se comprueba y se arranca, nadie puede cambiar ni borrar el
/// instalador.
const SHARE_READ_ONLY: u32 = 0x1;
/// Instalación en silencio, sin reiniciar Windows y sin botón de cancelar. El instalador no
/// reabre TECNO NAV en este modo (`skipifsilent`).
pub const INSTALLER_ARGS: [&str; 4] = [
    "/VERYSILENT",
    "/SUPPRESSMSGBOXES",
    "/NORESTART",
    "/NOCANCEL",
];
/// Agente genérico: sin versión ni identificadores del equipo (como las listas del escudo).
const USER_AGENT: &str = "TecnoNav";
/// El desinstalador de Inno Setup: si no está al lado del ejecutable, la copia no es instalada.
const UNINSTALLER: &str = "unins000.exe";

/// Carpeta de la actualización dentro de la carpeta de datos.
pub fn dir_in(data_root: &Path) -> PathBuf {
    data_root.join(DIR_NAME)
}

/// Versión `mayor.menor.parche`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// Solo tres números de hasta 5 cifras separados por puntos (`1.16.0`).
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let mut next = || {
            let part = parts.next()?;
            (!part.is_empty() && part.len() <= 5 && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse().ok())
                .flatten()
        };
        let version = Self(next()?, next()?, next()?);
        parts.next().is_none().then_some(version)
    }

    /// La versión de este ejecutable. En una compilación de desarrollo,
    /// `TECNONAV_VERSION_PRUEBA` la reemplaza para probar la actualización.
    pub fn current() -> Self {
        #[cfg(debug_assertions)]
        if let Some(version) = std::env::var("TECNONAV_VERSION_PRUEBA")
            .ok()
            .and_then(|v| Self::parse(&v))
        {
            return version;
        }
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self(0, 0, 0))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// Forma exacta del anuncio. Un campo de más o de menos lo invalida.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    producto: String,
    version: String,
    instalador: String,
    sha256: String,
    bytes: u64,
    #[allow(dead_code)]
    fecha: String,
}

/// Una versión nueva anunciada con firma válida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    pub installer: String,
    pub sha256: [u8; 32],
    pub bytes: u64,
}

/// Por qué no se acepta un anuncio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejected {
    BadSignature,
    BadManifest,
    NotNewer,
}

/// Nombre que debe tener el instalador de una versión. Sin separadores de carpeta: no puede
/// apuntar fuera de la carpeta de la actualización.
fn installer_name(version: Version) -> String {
    format!("TecnoNav-{version}-instalador.exe")
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_hex32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Comprueba la firma del anuncio y su contenido. La firma va primero: lo que no firmó
/// TECNOSOFTT ni se lee.
pub fn read_offer(
    manifest: &[u8],
    signature: &[u8],
    keys: &[[u8; tn_shell::UPDATE_PUBLIC_KEY_LEN]],
    current: Version,
) -> Result<Offer, Rejected> {
    let digest = sha256(manifest);
    if !keys
        .iter()
        .any(|key| tn_shell::verify_update_signature(key, &digest, signature))
    {
        return Err(Rejected::BadSignature);
    }
    let manifest: Manifest = serde_json::from_slice(manifest).map_err(|_| Rejected::BadManifest)?;
    let version = Version::parse(&manifest.version).ok_or(Rejected::BadManifest)?;
    let sha256 = parse_hex32(&manifest.sha256).ok_or(Rejected::BadManifest)?;
    if manifest.producto != "tecnonav"
        || manifest.instalador != installer_name(version)
        || !(1..=MAX_INSTALLER_BYTES).contains(&manifest.bytes)
    {
        return Err(Rejected::BadManifest);
    }
    if version <= current {
        return Err(Rejected::NotNewer);
    }
    Ok(Offer {
        version,
        installer: manifest.instalador,
        sha256,
        bytes: manifest.bytes,
    })
}

/// ¿Toca consultar? Una vez al día; si el reloj volvió atrás, también.
pub fn due(last_ms: u64, now_ms: u64) -> bool {
    now_ms < last_ms || now_ms - last_ms >= CHECK_EVERY_MS
}

/// Estado en `actualizacion\estado.json`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    ultima_consulta_ms: u64,
    pendiente: Option<Pending>,
}

/// Instalador ya bajado y comprobado, que corre al cerrar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Pending {
    version: String,
    archivo: String,
    sha256: String,
    /// Veces que ya se arrancó este instalador.
    #[serde(default)]
    intentos: u32,
}

impl Pending {
    /// Versión, ruta y huella, revisadas otra vez: el archivo de estado es del disco.
    fn checked(&self, dir: &Path) -> Option<(Version, PathBuf, [u8; 32])> {
        let version = Version::parse(&self.version)?;
        (self.archivo == installer_name(version))
            .then(|| (version, dir.join(&self.archivo), parse_hex32(&self.sha256)))
            .and_then(|(v, path, sha)| Some((v, path, sha?)))
    }
}

/// Lectura tolerante: un archivo dañado cuenta como vacío (se consulta de nuevo).
fn load(dir: &Path) -> State {
    fs::read(dir.join(STATE_NAME))
        .ok()
        .filter(|bytes| bytes.len() <= MAX_MANIFEST_BYTES)
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Escritura atómica: temporal y renombre.
fn save(dir: &Path, state: &State) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let text = serde_json::to_vec_pretty(state).map_err(io::Error::other)?;
    let temp = dir.join(STATE_TEMP);
    fs::write(&temp, text)?;
    fs::rename(temp, dir.join(STATE_NAME))
}

/// SHA-256 de un archivo, leído por partes.
fn file_sha256(path: &Path) -> io::Result<([u8; 32], u64)> {
    sha256_of(&mut fs::File::open(path)?)
}

/// SHA-256 de lo que queda por leer de un archivo abierto.
fn sha256_of(file: &mut fs::File) -> io::Result<([u8; 32], u64)> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((hasher.finalize().into(), total))
}

/// ¿Esta copia la instaló el instalador? Las portátiles y las de desarrollo no se actualizan
/// solas. En desarrollo, `TECNONAV_ACTUALIZACION_PRUEBA` la hace pasar por instalada (y al
/// cerrar solo anota qué instalaría).
/// Se mira el disco una sola vez: después lo consulta la interfaz sin esperas.
pub fn installed_copy() -> bool {
    static INSTALLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *INSTALLED.get_or_init(|| {
        testing()
            || std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.join(UNINSTALLER).is_file()))
                .unwrap_or(false)
    })
}

fn testing() -> bool {
    cfg!(debug_assertions) && std::env::var_os("TECNONAV_ACTUALIZACION_PRUEBA").is_some()
}

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_global(Some(Duration::from_secs(600)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .user_agent(USER_AGENT)
        .tls_config(tls)
        .build();
    ureq::Agent::new_with_config(config)
}

/// Baja un archivo pequeño completo, con tope al leer (sin confiar en `Content-Length`).
fn fetch_small(agent: &ureq::Agent, url: &str, cap: usize) -> Result<Vec<u8>, &'static str> {
    let mut response = agent.get(url).call().map_err(|_| "red")?;
    if response.status().as_u16() != 200 {
        return Err("respuesta");
    }
    let limit = cap as u64 + 1;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .reader()
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|_| "red")?;
    if bytes.len() > cap {
        return Err("tamaño");
    }
    Ok(bytes)
}

/// Baja el instalador a un archivo parcial, comprobando tamaño y huella, y lo deja con su
/// nombre solo si coincide con el anuncio.
fn fetch_installer(
    agent: &ureq::Agent,
    dir: &Path,
    offer: &Offer,
) -> Result<PathBuf, &'static str> {
    let url = format!("{RELEASES}/download/v{}/{}", offer.version, offer.installer);
    let mut response = agent.get(&url).call().map_err(|_| "red")?;
    if response.status().as_u16() != 200 {
        return Err("respuesta");
    }
    let path = dir.join(&offer.installer);
    let part = dir.join(format!("{}{PART_SUFFIX}", offer.installer));
    let result = (|| {
        let mut file = fs::File::create(&part).map_err(|_| "disco")?;
        let limit = offer.bytes + 1;
        let mut reader = response
            .body_mut()
            .with_config()
            .limit(limit)
            .reader()
            .take(limit);
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|_| "red")?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > offer.bytes {
                return Err("tamaño");
            }
            hasher.update(&buf[..n]);
            file.write_all(&buf[..n]).map_err(|_| "disco")?;
        }
        file.sync_all().map_err(|_| "disco")?;
        let digest: [u8; 32] = hasher.finalize().into();
        if total != offer.bytes || digest != offer.sha256 {
            return Err("huella");
        }
        Ok(())
    })();
    if let Err(why) = result {
        let _ = fs::remove_file(&part);
        return Err(why);
    }
    fs::rename(&part, &path).map_err(|_| "disco")?;
    Ok(path)
}

/// Borra instaladores viejos o a medias y la copia del anuncio.
fn remove_leftovers(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = (name.starts_with("TecnoNav-")
            && (name.ends_with("-instalador.exe") || name.ends_with(PART_SUFFIX)))
            || name == MANIFEST_NAME
            || name == SIGNATURE_NAME;
        if ours {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// ¿Hay un instalador bajado en la carpeta? Lectura de la carpeta, sin abrir archivos.
pub fn has_installer(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with("TecnoNav-") && name.ends_with("-instalador.exe")
        })
    })
}

/// Descarta lo pendiente: borra el instalador y el anuncio guardados.
fn discard_pending(dir: &Path) {
    remove_leftovers(dir);
    let _ = save(
        dir,
        &State {
            pendiente: None,
            ..load(dir)
        },
    );
}

/// Lee un archivo pequeño de la carpeta, con tope.
fn read_small(path: &Path, cap: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= cap).then_some(bytes)
}

/// El anuncio firmado que se guardó junto al instalador, comprobado otra vez con la llave:
/// `estado.json` no está firmado y no basta para correr nada.
fn saved_offer(dir: &Path, current: Version) -> Option<Offer> {
    let manifest = read_small(&dir.join(MANIFEST_NAME), MAX_MANIFEST_BYTES)?;
    let signature = read_small(&dir.join(SIGNATURE_NAME), tn_shell::UPDATE_SIGNATURE_LEN)?;
    read_offer(&manifest, &signature, UPDATE_KEYS, current).ok()
}

/// Lo que la consulta cuenta a la interfaz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateEvent {
    /// La versión nueva quedó bajada y se instala al cerrar.
    Ready(String),
    /// La versión que estaba pendiente ya es la que corre: se instaló.
    Installed(String),
}

/// Una consulta completa. Devuelve la versión que quedó lista para instalar al cerrar.
fn check(
    dir: &Path,
    now_ms: u64,
    current: Version,
    report: &dyn Fn(UpdateEvent),
) -> Result<Option<Version>, &'static str> {
    let mut state = load(dir);
    // Lo pendiente ya es la versión que corre: se instaló. Se cuenta una sola vez (se limpia
    // justo abajo).
    if let Some((version, _, _)) = state.pendiente.as_ref().and_then(|p| p.checked(dir))
        && version == current
    {
        report(UpdateEvent::Installed(version.to_string()));
    }
    // Lo pendiente que ya quedó instalado (o que no sirve) se limpia.
    let ready = state
        .pendiente
        .as_ref()
        .and_then(|p| p.checked(dir))
        .filter(|(version, _, _)| *version > current);
    if ready.is_none() && state.pendiente.take().is_some() {
        remove_leftovers(dir);
        save(dir, &state).map_err(|_| "disco")?;
    }
    if !due(state.ultima_consulta_ms, now_ms) {
        return Ok(None);
    }

    // Sin red o con la versión a medio publicar no se gasta el día: se vuelve a mirar en la
    // próxima apertura. El día cuenta solo cuando hubo respuesta firmada (o rechazada).
    let agent = agent();
    let manifest = fetch_small(
        &agent,
        &format!("{RELEASES}/latest/download/{MANIFEST_NAME}"),
        MAX_MANIFEST_BYTES,
    )?;
    let signature = fetch_small(
        &agent,
        &format!("{RELEASES}/latest/download/{SIGNATURE_NAME}"),
        tn_shell::UPDATE_SIGNATURE_LEN,
    )?;
    let verdict = read_offer(&manifest, &signature, UPDATE_KEYS, current);
    state.ultima_consulta_ms = now_ms;
    save(dir, &state).map_err(|_| "disco")?;
    let offer = match verdict {
        Ok(offer) => offer,
        Err(Rejected::NotNewer) => return Ok(None),
        Err(Rejected::BadSignature) => return Err("firma"),
        Err(Rejected::BadManifest) => return Err("anuncio"),
    };
    // Ya bajado y comprobado antes: nada que hacer.
    if let Some((version, path, sha)) = ready
        && version == offer.version
        && file_sha256(&path).is_ok_and(|(got, _)| got == sha)
    {
        return Ok(None);
    }
    remove_leftovers(dir);
    fetch_installer(&agent, dir, &offer)?;
    // El anuncio y su firma se guardan: al cerrar se comprueban otra vez antes de correr nada.
    fs::write(dir.join(MANIFEST_NAME), &manifest).map_err(|_| "disco")?;
    fs::write(dir.join(SIGNATURE_NAME), &signature).map_err(|_| "disco")?;
    state.pendiente = Some(Pending {
        version: offer.version.to_string(),
        archivo: offer.installer.clone(),
        sha256: hex(&offer.sha256),
        intentos: 0,
    });
    save(dir, &state).map_err(|_| "disco")?;
    Ok(Some(offer.version))
}

/// Consulta en un hilo de un solo uso que termina al acabar (tabla «Despertadores» de
/// `docs/rendimiento.md`). `report` recibe la versión recién instalada y la nueva si quedó lista.
pub fn start_check(dir: PathBuf, now_ms: u64, report: impl Fn(UpdateEvent) + Send + 'static) {
    if !installed_copy() {
        log::info!("actualización: copia portátil o de desarrollo, no se busca");
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("actualizacion".to_owned())
        .spawn(
            move || match check(&dir, now_ms, Version::current(), &report) {
                Ok(Some(version)) => {
                    log::info!(
                        "actualización: la versión {version} está lista para instalar al cerrar"
                    );
                    report(UpdateEvent::Ready(version.to_string()));
                }
                Ok(None) => log::info!("actualización: nada nuevo"),
                Err(why) => log::warn!("actualización: no se pudo comprobar ({why})"),
            },
        );
    if let Err(err) = spawned {
        log::warn!("actualización: no se pudo arrancar la consulta: {err}");
    }
}

/// Pide al instalador que vuelva a abrir TECNO NAV al terminar (`[Run]` de
/// `instalador\tecnonav.iss`): se usa cuando la versión nueva se instala al abrir.
pub const RELAUNCH_ARG: &str = "/RELANZAR=1";

/// Al cerrar (o al abrir, con `relaunch`): si hay un instalador listo, con su anuncio firmado
/// comprobado otra vez, y no queda otra ventana de TECNO NAV abierta, lo corre en silencio.
/// Devuelve si lo arrancó.
pub fn apply_if_ready(dir: &Path, relaunch: bool) -> bool {
    use std::os::windows::fs::OpenOptionsExt;

    if !installed_copy() {
        return false;
    }
    let mut state = load(dir);
    let Some(pending) = state.pendiente.clone() else {
        return false;
    };
    let current = Version::current();
    let Some((version, path, _)) = pending.checked(dir) else {
        discard_pending(dir);
        return false;
    };
    // Ya instalada (o más vieja): la consulta la limpia y avisa «se actualizó».
    if version <= current {
        return false;
    }
    let Some(offer) = saved_offer(dir, current)
        .filter(|offer| offer.version == version && offer.installer == pending.archivo)
    else {
        log::warn!("actualización: el anuncio guardado no pasa la firma; se descarta");
        discard_pending(dir);
        return false;
    };
    if pending.intentos >= MAX_ATTEMPTS {
        log::warn!(
            "actualización: el instalador de la versión {version} no terminó tras {MAX_ATTEMPTS} intentos; se descarta"
        );
        discard_pending(dir);
        return false;
    }
    if tn_shell::other_instances_running() {
        log::info!(
            "actualización: hay otra ventana de TECNO NAV abierta; se instala al cerrar la última"
        );
        return false;
    }
    // Abierto sin permitir escribir ni borrar: lo que se comprueba es lo que corre.
    let Ok(mut file) = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ_ONLY)
        .open(&path)
    else {
        log::warn!("actualización: no se pudo abrir el instalador; se descarta");
        discard_pending(dir);
        return false;
    };
    match sha256_of(&mut file) {
        Ok((got, bytes)) if got == offer.sha256 && bytes == offer.bytes => {}
        _ => {
            log::warn!(
                "actualización: el instalador guardado no coincide con su anuncio; se descarta"
            );
            drop(file);
            discard_pending(dir);
            return false;
        }
    }
    if let Some(p) = state.pendiente.as_mut() {
        p.intentos += 1;
    }
    if save(dir, &state).is_err() {
        return false;
    }
    if testing() {
        log::info!(
            "actualización (prueba): se instalaría la versión {version} con {INSTALLER_ARGS:?}{}",
            if relaunch {
                " y se volvería a abrir"
            } else {
                ""
            }
        );
        return true;
    }
    let started = std::process::Command::new(&path)
        .args(INSTALLER_ARGS)
        .args(relaunch.then_some(RELAUNCH_ARG))
        .spawn();
    // El archivo sigue abierto hasta que el instalador ya arrancó.
    drop(file);
    match started {
        Ok(_) => {
            log::info!("actualización: instalando la versión {version}");
            true
        }
        Err(err) => {
            log::warn!("actualización: no arrancó el instalador: {err}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn versions_parse_strictly_and_compare_by_number() {
        assert!(v("1.16.0") > v("1.15.4"));
        assert!(v("1.10.0") > v("1.9.9"));
        assert!(v("2.0.0") > v("1.99.99"));
        for bad in [
            "",
            "1.16",
            "1.16.0.1",
            "1.16.x",
            "1..0",
            "+1.2.3",
            "1.2.3 ",
            "123456.0.0",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        assert_eq!(v("1.16.0").to_string(), "1.16.0");
        assert!(Version::parse(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[test]
    fn the_shipped_key_is_well_formed() {
        // `ECS1` y 32: llave pública de ECDSA P-256 en el formato de CNG.
        let key = &UPDATE_KEYS[0];
        assert_eq!(&key[..8], &[0x45, 0x43, 0x53, 0x31, 0x20, 0, 0, 0]);
        let digest = [0u8; 32];
        assert!(!tn_shell::verify_update_signature(key, &digest, &[0u8; 64]));
    }

    #[test]
    fn an_unsigned_or_forged_manifest_is_refused_before_reading_it() {
        let manifest = br#"{"producto":"tecnonav","version":"9.0.0","instalador":"TecnoNav-9.0.0-instalador.exe","sha256":"00","bytes":1,"fecha":"2026-12-05"}"#;
        assert_eq!(
            read_offer(manifest, &[0u8; 64], UPDATE_KEYS, v("1.0.0")),
            Err(Rejected::BadSignature)
        );
        assert_eq!(
            read_offer(manifest, &[], UPDATE_KEYS, v("1.0.0")),
            Err(Rejected::BadSignature)
        );
    }

    /// Anuncio firmado con la llave real de TECNOSOFTT por `publicar-version.ps1`, pero de otro
    /// producto (`tecnonav-prueba`): la firma pasa y el contenido no sirve para instalar nada.
    const SIGNED_TEST: &[u8] = include_bytes!("../tests/datos/actualizacion-prueba.json");
    const SIGNED_TEST_SIG: &[u8] = include_bytes!("../tests/datos/actualizacion-prueba.sig");

    #[test]
    fn a_signature_of_the_real_key_passes_and_one_changed_byte_does_not() {
        assert_eq!(
            read_offer(SIGNED_TEST, SIGNED_TEST_SIG, UPDATE_KEYS, v("1.0.0")),
            Err(Rejected::BadManifest),
            "firma válida, producto ajeno"
        );
        let mut changed = SIGNED_TEST.to_vec();
        let at = changed.iter().position(|&b| b == b'9').unwrap();
        changed[at] = b'8';
        assert_eq!(
            read_offer(&changed, SIGNED_TEST_SIG, UPDATE_KEYS, v("1.0.0")),
            Err(Rejected::BadSignature)
        );
        assert_eq!(
            read_offer(SIGNED_TEST, SIGNED_TEST_SIG, &[], v("1.0.0")),
            Err(Rejected::BadSignature),
            "sin llaves no pasa nada"
        );
    }

    #[test]
    fn checking_is_daily_and_survives_a_clock_going_back() {
        assert!(due(0, CHECK_EVERY_MS));
        assert!(!due(1_000, 1_000 + CHECK_EVERY_MS - 1));
        assert!(due(1_000, 1_000 + CHECK_EVERY_MS));
        assert!(due(5_000, 4_000));
    }

    #[test]
    fn hex_is_strict() {
        let text = "ab".repeat(32);
        assert_eq!(parse_hex32(&text), Some([0xab; 32]));
        assert_eq!(hex(&[0xab; 32]), text);
        assert_eq!(parse_hex32(&"AB".repeat(32)), None);
        assert_eq!(parse_hex32(&"ab".repeat(31)), None);
        assert_eq!(parse_hex32(&format!("{}zz", "ab".repeat(31))), None);
    }

    #[test]
    fn a_pending_installer_cannot_point_outside_its_folder() {
        let dir = Path::new("C:/datos/actualizacion");
        let good = Pending {
            version: "1.16.0".into(),
            archivo: "TecnoNav-1.16.0-instalador.exe".into(),
            sha256: "ab".repeat(32),
            intentos: 0,
        };
        let (version, path, _) = good.checked(dir).unwrap();
        assert_eq!(version, v("1.16.0"));
        assert_eq!(path, dir.join("TecnoNav-1.16.0-instalador.exe"));
        for archivo in [
            "..\\otro.exe",
            "C:\\Windows\\x.exe",
            "TecnoNav-1.17.0-instalador.exe",
            "TecnoNav-1.16.0-instalador.exe\\..\\x.exe",
        ] {
            let bad = Pending {
                archivo: archivo.into(),
                ..good.clone()
            };
            assert!(bad.checked(dir).is_none(), "{archivo}");
        }
    }

    #[test]
    fn a_damaged_state_file_counts_as_empty() {
        let dir = std::env::temp_dir().join(format!("tn-actualizacion-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(STATE_NAME), b"{no es json").unwrap();
        assert_eq!(load(&dir), State::default());
        let state = State {
            ultima_consulta_ms: 42,
            pendiente: None,
        };
        save(&dir, &state).unwrap();
        assert_eq!(load(&dir), state);
        let _ = fs::remove_file(dir.join(STATE_NAME));
        let _ = fs::remove_dir(&dir);
    }

    #[test]
    fn an_old_state_file_without_attempts_still_reads() {
        let state: State = serde_json::from_str(
            r#"{"ultima_consulta_ms":1,"pendiente":{"version":"1.16.0","archivo":"TecnoNav-1.16.0-instalador.exe","sha256":"00"}}"#,
        )
        .unwrap();
        assert_eq!(state.pendiente.unwrap().intentos, 0);
    }

    #[test]
    fn the_saved_manifest_must_pass_the_signature_again() {
        let dir =
            std::env::temp_dir().join(format!("tn-actualizacion-anuncio-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Sin anuncio guardado, nada corre.
        assert_eq!(saved_offer(&dir, v("1.0.0")), None);
        // Firmado con la llave real pero de otro producto: tampoco.
        fs::write(dir.join(MANIFEST_NAME), SIGNED_TEST).unwrap();
        fs::write(dir.join(SIGNATURE_NAME), SIGNED_TEST_SIG).unwrap();
        assert_eq!(saved_offer(&dir, v("1.0.0")), None);
        // Un anuncio cambiado en el disco no pasa la firma.
        let mut forged = SIGNED_TEST.to_vec();
        forged.extend_from_slice(b" ");
        fs::write(dir.join(MANIFEST_NAME), &forged).unwrap();
        assert_eq!(saved_offer(&dir, v("1.0.0")), None);
        // Al descartar se borran el anuncio y la firma.
        fs::write(dir.join("TecnoNav-9.9.9-instalador.exe"), b"x").unwrap();
        remove_leftovers(&dir);
        assert!(!dir.join(MANIFEST_NAME).exists());
        assert!(!dir.join(SIGNATURE_NAME).exists());
        assert!(!dir.join("TecnoNav-9.9.9-instalador.exe").exists());
        let _ = fs::remove_dir(&dir);
    }

    #[test]
    fn the_installer_runs_silently_without_reboot() {
        assert!(INSTALLER_ARGS.contains(&"/VERYSILENT"));
        assert!(INSTALLER_ARGS.contains(&"/NORESTART"));
    }
}

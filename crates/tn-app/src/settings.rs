//! Ajustes del navegador en `ajustes.json`, con número de versión.
//!
//! Hay dos archivos con el mismo nombre:
//! - En la carpeta de datos: lo que vale para todo el equipo (apariencia, pestañas, descargas
//!   y el consentimiento de la primera ejecución).
//! - En la carpeta de cada persona: lo suyo (sitios con el bloqueo de anuncios en pausa).
//!
//! Lectura tolerante: un valor ausente, de otro tipo o fuera de rango toma su valor por defecto
//! sin perder el resto. Las claves que esta versión no conoce (de una más nueva, o escritas a
//! mano) se conservan al guardar. La escritura es atómica: archivo temporal y renombre.
//!
//! Si todavía no hay `ajustes.json`, se leen una vez los `.txt` de las versiones anteriores
//! (`tema.txt`, `memoria.txt`, `escudo-pausa.txt`) y se escribe el archivo nuevo con todos los
//! valores, para que quien lo abra vea qué se puede ajustar.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use tn_shell::Theme;
use tn_tabs::MemorySettings;

use crate::{dev_flags::DevSettings, memory_file, paused_sites, theme_file};

/// Versión del formato que escribe este programa.
pub const VERSION: u64 = 1;
const FILE_NAME: &str = "ajustes.json";
const TEMP_NAME: &str = "ajustes.json.tmp";
/// Copia de un archivo que no se pudo leer, para no perderlo al guardar encima.
const DAMAGED_NAME: &str = "ajustes-danado.json";
/// Mil sitios en pausa de 253 caracteres caben de sobra.
const MAX_BYTES: u64 = 512 * 1024;

const TABS_RANGE: std::ops::RangeInclusive<u64> = 1..=200;
/// Entre 5 segundos y un día.
const SECONDS_RANGE: std::ops::RangeInclusive<u64> = 5..=86_400;

const THEME_SYSTEM: &str = "sistema";
const THEME_LIGHT: &str = "claro";
const THEME_DARK: &str = "nocturno";

/// Ruta de carpeta de descargas más larga que se acepta del archivo, en caracteres.
const MAX_FOLDER_CHARS: usize = 1024;

pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// Ajustes de todo el equipo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `None`: seguir el tema de Windows.
    pub theme: Option<Theme>,
    pub memory: MemorySettings,
    /// `None`: la persona todavía no respondió la pantalla de consentimiento.
    pub consent: Option<Consent>,
    /// La barra de marcadores se muestra bajo la barra de direcciones. Encendida de fábrica.
    pub bookmarks_bar: bool,
    /// Las páginas web se ven en modo nocturno, lo traigan o no. Apagado de fábrica.
    pub night_pages: bool,
    /// Carpeta elegida para las descargas. `None`: la de siempre (la del motor).
    pub downloads_folder: Option<PathBuf>,
    /// Preguntar dónde guardar cada descarga. Apagado de fábrica.
    pub downloads_ask: bool,
    /// Opciones de desarrollo (banderas del motor). Todas apagadas de fábrica.
    pub dev: DevSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: None,
            memory: MemorySettings::default(),
            consent: None,
            bookmarks_bar: true,
            night_pages: false,
            downloads_folder: None,
            downloads_ask: false,
            dev: DevSettings::default(),
        }
    }
}

/// Lo que la persona aceptó en la pantalla de consentimiento.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Consent {
    /// Versión del texto que leyó. Si el texto cambia de versión, se vuelve a preguntar.
    pub version: u32,
    /// Fecha y hora en UTC, ISO 8601 (`2026-11-25T13:02:11Z`).
    pub date: String,
    /// Consulta de reputación de SmartScreen (Microsoft).
    pub smartscreen: bool,
    /// Buscar e instalar solas las versiones nuevas de TECNO NAV (1.16.0, `update.rs`).
    pub updates: bool,
}

/// Ajustes de una persona.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PersonaSettings {
    pub paused_sites: HashSet<String>,
    /// Sitios que se ven como son aunque el modo nocturno de las páginas esté encendido.
    pub day_sites: HashSet<String>,
    /// Sitios que pueden abrir ventanas emergentes sin un clic de la persona (1.15.3). La
    /// persona los agrega con «Permitir» en el aviso de ventanas emergentes.
    pub popup_sites: HashSet<String>,
}

// Forma del archivo. Todo es opcional: lo que falte o no sirva se completa con el valor por
// defecto al convertir.

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct AppFile {
    #[serde(deserialize_with = "lenient")]
    version: Option<u64>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    apariencia: Option<AppearanceFile>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pestanas: Option<TabsFile>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    consentimiento: Option<ConsentFile>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    descargas: Option<DownloadsFile>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    desarrollo: Option<DevFile>,
}

/// Opciones de desarrollo (Ajustes › Desarrollo). Se aplican al arrancar el motor.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct DevFile {
    /// Orígenes `http` de la red tratados como seguros. Cada uno se revisa por separado.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    sitios_seguros: Option<Vec<Value>>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    localhost_sin_certificado: Option<bool>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    funciones_experimentales: Option<bool>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    camara_de_prueba: Option<bool>,
}

fn dev_from_file(file: Option<DevFile>) -> DevSettings {
    let Some(file) = file else {
        return DevSettings::default();
    };
    let sites = file.sitios_seguros.unwrap_or_default();
    DevSettings {
        secure_sites: crate::dev_flags::clean_sites(sites.iter().filter_map(Value::as_str)),
        localhost_certificates: file.localhost_sin_certificado.unwrap_or(false),
        experimental_web: file.funciones_experimentales.unwrap_or(false),
        fake_media: file.camara_de_prueba.unwrap_or(false),
    }
}

fn dev_to_file(dev: &DevSettings) -> DevFile {
    DevFile {
        sitios_seguros: Some(
            dev.secure_sites
                .iter()
                .map(|s| Value::from(s.as_str()))
                .collect(),
        ),
        localhost_sin_certificado: Some(dev.localhost_certificates),
        funciones_experimentales: Some(dev.experimental_web),
        camara_de_prueba: Some(dev.fake_media),
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct DownloadsFile {
    /// Carpeta absoluta; vacía: la de siempre.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    carpeta: Option<String>,
    /// Preguntar dónde guardar cada descarga.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    preguntar: Option<bool>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct ConsentFile {
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    version: Option<u64>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    fecha: Option<String>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    smartscreen: Option<bool>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    actualizaciones: Option<bool>,
    // Ya no se ofrecen: se leen y se escriben apagados para que un archivo viejo no los deje
    // encendidos.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    reportes_fallos: Option<bool>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    estadisticas: Option<bool>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct AppearanceFile {
    /// `sistema`, `claro` o `nocturno`.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    tema: Option<String>,
    /// Mostrar la barra de marcadores.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    barra_marcadores: Option<bool>,
    /// Páginas web en modo nocturno.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    paginas_nocturnas: Option<bool>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct TabsFile {
    /// Pestañas que conservan su vista web; las demás la liberan.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    maximo_activas: Option<u64>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    suspender_tras_segundos: Option<u64>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    descartar_tras_segundos: Option<u64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersonaFile {
    #[serde(deserialize_with = "lenient")]
    version: Option<u64>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    escudo: Option<ShieldFile>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    noche: Option<NightFile>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    ventanas: Option<PopupFile>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct ShieldFile {
    /// Nombres de host. Cada elemento se revisa por separado: uno malo no tumba la lista.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    sitios_en_pausa: Option<Vec<Value>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct NightFile {
    /// Nombres de host, como en [`ShieldFile`].
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    sitios_claros: Option<Vec<Value>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct PopupFile {
    /// Nombres de host, como en [`ShieldFile`].
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    emergentes_permitidas: Option<Vec<Value>>,
}

/// Un valor del tipo equivocado cuenta como ausente en vez de invalidar todo el archivo.
fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

fn theme_from_text(text: Option<&str>) -> Option<Theme> {
    match text {
        Some(THEME_LIGHT) => Some(Theme::Light),
        Some(THEME_DARK) => Some(Theme::Dark),
        _ => None,
    }
}

fn theme_to_text(theme: Option<Theme>) -> &'static str {
    match theme {
        None => THEME_SYSTEM,
        Some(Theme::Light) => THEME_LIGHT,
        Some(Theme::Dark) => THEME_DARK,
    }
}

fn seconds(value: Option<u64>) -> Option<Duration> {
    value
        .filter(|s| SECONDS_RANGE.contains(s))
        .map(Duration::from_secs)
}

/// Un consentimiento sin versión o sin fecha no cuenta: se vuelve a preguntar. Las casillas
/// ausentes quedan apagadas.
fn consent_from_file(file: ConsentFile) -> Option<Consent> {
    let version = u32::try_from(file.version?).ok().filter(|v| *v > 0)?;
    let date = file.fecha.filter(|d| !d.is_empty() && d.len() <= 40)?;
    Some(Consent {
        version,
        date,
        smartscreen: file.smartscreen.unwrap_or(false),
        updates: file.actualizaciones.unwrap_or(false),
    })
}

/// Carpeta de descargas del archivo: absoluta, de largo razonable y sin `..`. Lo demás (vacía,
/// relativa, rara) cuenta como "la de siempre".
fn folder_from_text(text: Option<&str>) -> Option<PathBuf> {
    let text = text?.trim();
    if text.is_empty() || text.chars().count() > MAX_FOLDER_CHARS {
        return None;
    }
    let path = PathBuf::from(text);
    let clean = path.is_absolute()
        && !path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        // Una carpeta de otro equipo puede detener la ventana: aquí no se elige.
        && !tn_shell::is_network_path(&path);
    clean.then_some(path)
}

fn consent_to_file(consent: &Consent) -> ConsentFile {
    ConsentFile {
        version: Some(u64::from(consent.version)),
        fecha: Some(consent.date.clone()),
        smartscreen: Some(consent.smartscreen),
        actualizaciones: Some(consent.updates),
        reportes_fallos: Some(false),
        estadisticas: Some(false),
    }
}

/// Milisegundos desde 1970 a ISO 8601 en UTC, al segundo.
pub fn iso_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Días a fecha civil (algoritmo de Howard Hinnant, calendario gregoriano proléptico).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn app_from_file(file: AppFile) -> Settings {
    let apariencia = file.apariencia;
    let mut settings = Settings {
        theme: theme_from_text(apariencia.as_ref().and_then(|a| a.tema.as_deref())),
        memory: MemorySettings::default(),
        consent: file.consentimiento.and_then(consent_from_file),
        // Ausente (archivo viejo o de otra persona): la barra se muestra.
        bookmarks_bar: apariencia
            .as_ref()
            .and_then(|a| a.barra_marcadores)
            .unwrap_or(true),
        night_pages: apariencia
            .as_ref()
            .and_then(|a| a.paginas_nocturnas)
            .unwrap_or(false),
        downloads_folder: file
            .descargas
            .as_ref()
            .and_then(|d| folder_from_text(d.carpeta.as_deref())),
        downloads_ask: file
            .descargas
            .as_ref()
            .and_then(|d| d.preguntar)
            .unwrap_or(false),
        dev: dev_from_file(file.desarrollo),
    };
    if let Some(tabs) = file.pestanas {
        let memory = &mut settings.memory;
        if let Some(n) = tabs.maximo_activas.filter(|n| TABS_RANGE.contains(n))
            && let Ok(n) = usize::try_from(n)
        {
            memory.max_live_tabs = n;
        }
        if let Some(after) = seconds(tabs.suspender_tras_segundos) {
            memory.suspend_after = after;
        }
        if let Some(after) = seconds(tabs.descartar_tras_segundos) {
            memory.discard_after = after;
        }
    }
    settings
}

/// Texto de la carpeta para el archivo: vacío es "la de siempre".
fn folder_to_text(folder: Option<&Path>) -> String {
    folder
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn app_to_file(settings: &Settings) -> AppFile {
    let memory = &settings.memory;
    AppFile {
        version: Some(VERSION),
        apariencia: Some(AppearanceFile {
            tema: Some(theme_to_text(settings.theme).to_owned()),
            barra_marcadores: Some(settings.bookmarks_bar),
            paginas_nocturnas: Some(settings.night_pages),
        }),
        pestanas: Some(TabsFile {
            maximo_activas: Some(memory.max_live_tabs as u64),
            suspender_tras_segundos: Some(memory.suspend_after.as_secs()),
            descartar_tras_segundos: Some(memory.discard_after.as_secs()),
        }),
        consentimiento: settings.consent.as_ref().map(consent_to_file),
        descargas: Some(DownloadsFile {
            carpeta: Some(folder_to_text(settings.downloads_folder.as_deref())),
            preguntar: Some(settings.downloads_ask),
        }),
        desarrollo: Some(dev_to_file(&settings.dev)),
    }
}

fn persona_from_file(file: PersonaFile) -> PersonaSettings {
    PersonaSettings {
        paused_sites: sites_from(file.escudo.and_then(|e| e.sitios_en_pausa)),
        day_sites: sites_from(file.noche.and_then(|n| n.sitios_claros)),
        popup_sites: sites_from(file.ventanas.and_then(|v| v.emergentes_permitidas)),
    }
}

fn sites_from(list: Option<Vec<Value>>) -> HashSet<String> {
    list.unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .filter(|host| paused_sites::is_valid_host(host))
        .take(paused_sites::MAX_HOSTS)
        .map(str::to_owned)
        .collect()
}

fn sites_value(hosts: &HashSet<String>) -> Vec<Value> {
    let mut sorted: Vec<&String> = hosts.iter().collect();
    sorted.sort();
    sorted
        .into_iter()
        .map(|h| Value::from(h.as_str()))
        .collect()
}

fn persona_to_file(settings: &PersonaSettings) -> PersonaFile {
    PersonaFile {
        version: Some(VERSION),
        escudo: Some(ShieldFile {
            sitios_en_pausa: Some(sites_value(&settings.paused_sites)),
        }),
        noche: Some(NightFile {
            sitios_claros: Some(sites_value(&settings.day_sites)),
        }),
        ventanas: Some(PopupFile {
            emergentes_permitidas: Some(sites_value(&settings.popup_sites)),
        }),
    }
}

/// Lo que hay en disco.
enum OnDisk {
    Missing,
    /// Existe pero no es un objeto JSON legible, o es demasiado grande.
    Damaged,
    Object(Map<String, Value>),
}

fn read(path: &Path) -> OnDisk {
    let Ok(meta) = fs::metadata(path) else {
        return OnDisk::Missing;
    };
    if meta.len() > MAX_BYTES {
        return OnDisk::Damaged;
    }
    // Un editor de Windows (o `Set-Content -Encoding utf8` de PowerShell 5.1) guarda con BOM;
    // `serde_json` no lo acepta y el archivo se trataría como dañado.
    match fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok())
    {
        Some(Value::Object(map)) => OnDisk::Object(map),
        _ => OnDisk::Damaged,
    }
}

fn file_version(map: &Map<String, Value>) -> u64 {
    map.get("version").and_then(Value::as_u64).unwrap_or(1)
}

/// Lee y convierte. `Err(false)`: no hay archivo. `Err(true)`: está dañado.
fn load_file<T: DeserializeOwned + Default>(path: &Path) -> Result<T, bool> {
    match read(path) {
        OnDisk::Missing => Err(false),
        OnDisk::Damaged => {
            log::warn!("ajustes ilegibles; se usan los valores por defecto y se guarda una copia");
            if let Some(dir) = path.parent()
                && let Err(err) = fs::copy(path, dir.join(DAMAGED_NAME))
            {
                log::warn!("no se pudo copiar los ajustes ilegibles: {err}");
            }
            Err(true)
        }
        OnDisk::Object(map) => {
            if file_version(&map) > VERSION {
                log::info!("ajustes de una versión más nueva; se usan las claves conocidas");
            }
            // Con todos los campos tolerantes, un objeto siempre se convierte.
            Ok(serde_json::from_value(Value::Object(map)).unwrap_or_default())
        }
    }
}

/// Mezcla `ours` sobre `base`: los objetos se combinan clave por clave; el resto se reemplaza.
fn merge(base: &mut Value, ours: Value) {
    match (base, ours) {
        (Value::Object(base), Value::Object(ours)) => {
            for (key, value) in ours {
                merge(base.entry(key).or_insert(Value::Null), value);
            }
        }
        (base, ours) => *base = ours,
    }
}

/// Candado de toda escritura de un `ajustes.json`: leer, mezclar y escribir van juntos, así
/// dos hilos no se pisan el archivo temporal ni dejan un valor viejo (por ejemplo, una
/// opción de privacidad ya cambiada).
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Escribe `ours` sobre lo que ya haya en el archivo, sin perder claves desconocidas.
fn write_merged<T: Serialize>(path: &Path, ours: &T) -> io::Result<()> {
    let _guard = WRITE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(dir) = path.parent() else {
        return Err(io::Error::other("ruta de ajustes sin carpeta"));
    };
    fs::create_dir_all(dir)?;
    let mut ours = serde_json::to_value(ours).map_err(io::Error::other)?;
    let mut base = match read(path) {
        OnDisk::Object(map) => Value::Object(map),
        OnDisk::Missing | OnDisk::Damaged => Value::Object(Map::new()),
    };
    // Un archivo de una versión más nueva conserva su número.
    if let (Value::Object(existing), Value::Object(mine)) = (&base, &mut ours)
        && file_version(existing) > VERSION
    {
        mine.remove("version");
    }
    merge(&mut base, ours);
    let mut text = serde_json::to_string_pretty(&base).map_err(io::Error::other)?;
    text.push('\n');
    let temp = dir.join(TEMP_NAME);
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

/// Ajustes del equipo en `path` (`ajustes.json` de la carpeta de datos).
pub fn load_app(path: &Path) -> Settings {
    match load_file::<AppFile>(path) {
        Ok(file) => app_from_file(file),
        Err(damaged) => {
            let settings = if damaged {
                Settings::default()
            } else {
                migrate_app(path)
            };
            if !damaged && let Err(err) = write_merged(path, &app_to_file(&settings)) {
                log::warn!("no se pudieron escribir los ajustes: {err}");
            }
            settings
        }
    }
}

/// Valores de `tema.txt` y `memoria.txt`, si existen junto a `path`.
fn migrate_app(path: &Path) -> Settings {
    let Some(dir) = path.parent() else {
        return Settings::default();
    };
    Settings {
        theme: theme_file::load(&theme_file::path_in(dir)),
        memory: memory_file::load(dir),
        consent: None,
        bookmarks_bar: true,
        night_pages: false,
        downloads_folder: None,
        downloads_ask: false,
        dev: DevSettings::default(),
    }
}

/// Ajustes de la persona en `path` (`ajustes.json` de su carpeta).
pub fn load_persona(path: &Path) -> PersonaSettings {
    match load_file::<PersonaFile>(path) {
        Ok(file) => persona_from_file(file),
        Err(damaged) => {
            if damaged {
                return PersonaSettings::default();
            }
            let settings =
                path.parent()
                    .map_or_else(PersonaSettings::default, |dir| PersonaSettings {
                        paused_sites: paused_sites::load(&paused_sites::path_in(dir)),
                        day_sites: HashSet::new(),
                        popup_sites: HashSet::new(),
                    });
            if let Err(err) = write_merged(path, &persona_to_file(&settings)) {
                log::warn!("no se pudieron escribir los ajustes de la persona: {err}");
            }
            settings
        }
    }
}

/// Guarda solo el tema; el resto del archivo queda como estaba.
pub fn save_theme(path: &Path, theme: Option<Theme>) -> io::Result<()> {
    let file = AppFile {
        version: Some(VERSION),
        apariencia: Some(AppearanceFile {
            tema: Some(theme_to_text(theme).to_owned()),
            ..AppearanceFile::default()
        }),
        pestanas: None,
        consentimiento: None,
        descargas: None,
        desarrollo: None,
    };
    write_merged(path, &file)
}

/// Guarda solo si la barra de marcadores se muestra; el resto del archivo queda como estaba.
pub fn save_bookmarks_bar(path: &Path, visible: bool) -> io::Result<()> {
    let file = AppFile {
        version: Some(VERSION),
        apariencia: Some(AppearanceFile {
            barra_marcadores: Some(visible),
            ..AppearanceFile::default()
        }),
        pestanas: None,
        consentimiento: None,
        descargas: None,
        desarrollo: None,
    };
    write_merged(path, &file)
}

/// Guarda solo si las páginas se ven en modo nocturno; el resto del archivo queda como estaba.
pub fn save_night_pages(path: &Path, on: bool) -> io::Result<()> {
    let file = AppFile {
        version: Some(VERSION),
        apariencia: Some(AppearanceFile {
            paginas_nocturnas: Some(on),
            ..AppearanceFile::default()
        }),
        pestanas: None,
        consentimiento: None,
        descargas: None,
        desarrollo: None,
    };
    write_merged(path, &file)
}

/// Guarda solo la carpeta de descargas (`None`: la de siempre); el resto queda como estaba.
pub fn save_downloads_folder(path: &Path, folder: Option<&Path>) -> io::Result<()> {
    let file = AppFile {
        version: Some(VERSION),
        descargas: Some(DownloadsFile {
            carpeta: Some(folder_to_text(folder)),
            preguntar: None,
        }),
        ..AppFile::default()
    };
    write_merged(path, &file)
}

/// Guarda solo las opciones de desarrollo; el resto del archivo queda como estaba.
pub fn save_dev(path: &Path, dev: &DevSettings) -> io::Result<()> {
    let file = AppFile {
        version: Some(VERSION),
        desarrollo: Some(dev_to_file(dev)),
        ..AppFile::default()
    };
    write_merged(path, &file)
}

/// Guarda solo si se pregunta dónde guardar cada descarga; el resto queda como estaba.
pub fn save_downloads_ask(path: &Path, ask: bool) -> io::Result<()> {
    let file = AppFile {
        version: Some(VERSION),
        descargas: Some(DownloadsFile {
            carpeta: None,
            preguntar: Some(ask),
        }),
        ..AppFile::default()
    };
    write_merged(path, &file)
}

/// Guarda solo el consentimiento; el resto del archivo queda como estaba.
pub fn save_consent(path: &Path, consent: &Consent) -> io::Result<()> {
    let file = AppFile {
        version: Some(VERSION),
        apariencia: None,
        pestanas: None,
        consentimiento: Some(consent_to_file(consent)),
        descargas: None,
        desarrollo: None,
    };
    write_merged(path, &file)
}

/// Guarda solo la lista de sitios en pausa.
pub fn save_paused_sites(path: &Path, hosts: &HashSet<String>) -> io::Result<()> {
    write_merged(
        path,
        &PersonaFile {
            version: Some(VERSION),
            escudo: Some(ShieldFile {
                sitios_en_pausa: Some(sites_value(hosts)),
            }),
            noche: None,
            ventanas: None,
        },
    )
}

/// Guarda solo la lista de sitios que se ven como son con el modo nocturno encendido.
pub fn save_day_sites(path: &Path, hosts: &HashSet<String>) -> io::Result<()> {
    write_merged(
        path,
        &PersonaFile {
            version: Some(VERSION),
            escudo: None,
            noche: Some(NightFile {
                sitios_claros: Some(sites_value(hosts)),
            }),
            ventanas: None,
        },
    )
}

/// Guarda solo la lista de sitios que pueden abrir ventanas emergentes.
pub fn save_popup_sites(path: &Path, hosts: &HashSet<String>) -> io::Result<()> {
    write_merged(
        path,
        &PersonaFile {
            version: Some(VERSION),
            escudo: None,
            noche: None,
            ventanas: Some(PopupFile {
                emergentes_permitidas: Some(sites_value(hosts)),
            }),
        },
    )
}

/// Guarda solo los tres ajustes de memoria; el resto del archivo queda como estaba.
pub fn save_memory(path: &Path, memory: &MemorySettings) -> io::Result<()> {
    let file = AppFile {
        version: Some(VERSION),
        apariencia: None,
        pestanas: Some(TabsFile {
            maximo_activas: Some(memory.max_live_tabs as u64),
            suspender_tras_segundos: Some(memory.suspend_after.as_secs()),
            descartar_tras_segundos: Some(memory.discard_after.as_secs()),
        }),
        consentimiento: None,
        descargas: None,
        desarrollo: None,
    };
    write_merged(path, &file)
}

/// Un cambio de ajustes pedido desde la página de ajustes, para guardarlo fuera del hilo de
/// interfaz con [`save_in_background`].
#[derive(Debug, Clone)]
pub enum Change {
    /// Tema (`None`: seguir a Windows). Va al `ajustes.json` del equipo.
    Theme(Option<Theme>),
    /// Consentimiento y opciones de privacidad. Va al `ajustes.json` del equipo.
    Consent(Consent),
    /// Memoria de las pestañas. Va al `ajustes.json` del equipo.
    Memory(MemorySettings),
    /// Sitios con el escudo en pausa. Va al `ajustes.json` de la persona.
    PausedSites(HashSet<String>),
    /// Mostrar u ocultar la barra de marcadores. Va al `ajustes.json` del equipo.
    BookmarksBar(bool),
    /// Páginas en modo nocturno. Va al `ajustes.json` del equipo.
    NightPages(bool),
    /// Sitios sin modo nocturno. Va al `ajustes.json` de la persona.
    DaySites(HashSet<String>),
    /// Carpeta de descargas (`None`: la de siempre). Va al `ajustes.json` del equipo.
    DownloadsFolder(Option<PathBuf>),
    /// Preguntar dónde guardar cada descarga. Va al `ajustes.json` del equipo.
    DownloadsAsk(bool),
    /// Opciones de desarrollo. Va al `ajustes.json` del equipo.
    Dev(DevSettings),
    /// Sitios que pueden abrir ventanas emergentes. Va al `ajustes.json` de la persona.
    PopupSites(HashSet<String>),
}

impl Change {
    /// Cada clase de cambio lleva su propia cuenta: uno viejo no pisa a uno nuevo de su clase.
    fn kind(&self) -> usize {
        match self {
            Self::Theme(_) => 0,
            Self::Consent(_) => 1,
            Self::Memory(_) => 2,
            Self::PausedSites(_) => 3,
            Self::BookmarksBar(_) => 4,
            Self::NightPages(_) => 5,
            Self::DaySites(_) => 6,
            Self::DownloadsFolder(_) => 7,
            Self::DownloadsAsk(_) => 8,
            Self::Dev(_) => 9,
            Self::PopupSites(_) => 10,
        }
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        match self {
            Self::Theme(theme) => save_theme(path, *theme),
            Self::Consent(consent) => save_consent(path, consent),
            Self::Memory(memory) => save_memory(path, memory),
            Self::PausedSites(hosts) => save_paused_sites(path, hosts),
            Self::BookmarksBar(visible) => save_bookmarks_bar(path, *visible),
            Self::NightPages(on) => save_night_pages(path, *on),
            Self::DaySites(hosts) => save_day_sites(path, hosts),
            Self::DownloadsFolder(folder) => save_downloads_folder(path, folder.as_deref()),
            Self::DownloadsAsk(ask) => save_downloads_ask(path, *ask),
            Self::Dev(dev) => save_dev(path, dev),
            Self::PopupSites(hosts) => save_popup_sites(path, hosts),
        }
    }
}

/// Número de orden de cada guardado pedido.
static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
/// Clases de cambio: una casilla de [`LAST_WRITTEN`] por cada valor de [`Change::kind`]. Una
/// clase nueva sube este número; la prueba `each_change_kind_has_its_slot` lo exige.
const CHANGE_KINDS: usize = 11;
/// Serializa las escrituras y recuerda el último número escrito de cada clase de cambio.
static LAST_WRITTEN: Mutex<[u64; CHANGE_KINDS]> = Mutex::new([0; CHANGE_KINDS]);

/// Escribe `change` en `path` en un hilo de un disparo, sin esperar al disco en el hilo de
/// interfaz. Las escrituras van de una en una (comparten archivo temporal) y, si dos de la
/// misma clase se cruzan, la más vieja no pisa a la más nueva. Un fallo queda en el registro.
pub fn save_in_background(path: PathBuf, change: Change) {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let kind = change.kind();
    let spawned = std::thread::Builder::new()
        .name("guardar-ajustes".into())
        .spawn(move || {
            let mut last = LAST_WRITTEN
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if seq < last[kind] {
                return;
            }
            match change.write(&path) {
                Ok(()) => last[kind] = seq,
                Err(err) => log::warn!("no se pudieron guardar los ajustes: {err}"),
            }
        });
    if let Err(err) = spawned {
        log::warn!("no se pudo crear el hilo para guardar los ajustes: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Carpeta de prueba propia de cada caso, vacía al empezar.
    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tn-ajustes-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn json(path: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn first_run_writes_every_default_value() {
        let dir = dir("primera");
        let path = path_in(&dir);
        assert_eq!(load_app(&path), Settings::default());
        let written = json(&path);
        assert_eq!(written["version"], VERSION);
        assert_eq!(written["apariencia"]["tema"], "sistema");
        assert_eq!(written["pestanas"]["maximo_activas"], 6);
        assert_eq!(written["pestanas"]["suspender_tras_segundos"], 600);
        assert_eq!(written["pestanas"]["descartar_tras_segundos"], 1800);
        // Lo escrito se vuelve a leer igual.
        assert_eq!(load_app(&path), Settings::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_valid_values() {
        let dir = dir("validos");
        let path = path_in(&dir);
        fs::write(
            &path,
            r#"{"version":1,"apariencia":{"tema":"nocturno"},
               "pestanas":{"maximo_activas":3,"suspender_tras_segundos":20,"descartar_tras_segundos":60}}"#,
        )
        .unwrap();
        let settings = load_app(&path);
        assert_eq!(settings.theme, Some(Theme::Dark));
        assert_eq!(settings.memory.max_live_tabs, 3);
        assert_eq!(settings.memory.suspend_after, Duration::from_secs(20));
        assert_eq!(settings.memory.discard_after, Duration::from_secs(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_saved_with_bom_is_not_damaged() {
        let dir = dir("bom");
        let path = path_in(&dir);
        fs::write(
            &path,
            "\u{feff}{\"version\":1,\"apariencia\":{\"tema\":\"nocturno\"}}",
        )
        .unwrap();
        assert_eq!(load_app(&path).theme, Some(Theme::Dark));
        // No se guardó una copia de archivo dañado.
        let copies = fs::read_dir(&dir).unwrap().count();
        assert_eq!(copies, 1, "solo debe quedar ajustes.json");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_values_fall_back_one_by_one() {
        let dir = dir("malos");
        let path = path_in(&dir);
        fs::write(
            &path,
            r#"{"apariencia":5,
               "pestanas":{"maximo_activas":0,"suspender_tras_segundos":"diez","descartar_tras_segundos":90}}"#,
        )
        .unwrap();
        let settings = load_app(&path);
        let defaults = MemorySettings::default();
        assert_eq!(settings.theme, None);
        assert_eq!(settings.memory.max_live_tabs, defaults.max_live_tabs);
        assert_eq!(settings.memory.suspend_after, defaults.suspend_after);
        assert_eq!(settings.memory.discard_after, Duration::from_secs(90));
        for (tabs, secs) in [(201, 4), (200, 86_401)] {
            let text = format!(
                r#"{{"pestanas":{{"maximo_activas":{tabs},"suspender_tras_segundos":{secs}}}}}"#
            );
            fs::write(&path, text).unwrap();
            let memory = load_app(&path).memory;
            assert_eq!(memory.suspend_after, defaults.suspend_after);
            assert_eq!(memory.max_live_tabs == 200, tabs == 200);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_the_old_text_files_once() {
        let dir = dir("migrar");
        fs::write(dir.join("tema.txt"), "nocturno").unwrap();
        fs::write(dir.join("memoria.txt"), "max_vivas=4\nsuspender_seg=30\n").unwrap();
        let path = path_in(&dir);
        let settings = load_app(&path);
        assert_eq!(settings.theme, Some(Theme::Dark));
        assert_eq!(settings.memory.max_live_tabs, 4);
        assert_eq!(settings.memory.suspend_after, Duration::from_secs(30));
        assert_eq!(json(&path)["pestanas"]["maximo_activas"], 4);
        // Desde ahora manda el JSON, aunque el `.txt` cambie.
        fs::write(dir.join("tema.txt"), "claro").unwrap();
        assert_eq!(load_app(&path).theme, Some(Theme::Dark));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_keeps_keys_it_does_not_know() {
        let dir = dir("desconocidas");
        let path = path_in(&dir);
        fs::write(
            &path,
            r#"{"version":1,"apariencia":{"tema":"claro","zoom":110},"futuro":{"x":true}}"#,
        )
        .unwrap();
        save_theme(&path, Some(Theme::Dark)).unwrap();
        let written = json(&path);
        assert_eq!(written["apariencia"]["tema"], "nocturno");
        assert_eq!(written["apariencia"]["zoom"], 110);
        assert_eq!(written["futuro"]["x"], true);
        assert!(!dir.join(TEMP_NAME).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn newer_version_number_is_kept() {
        let dir = dir("nueva");
        let path = path_in(&dir);
        fs::write(&path, r#"{"version":7,"apariencia":{"tema":"claro"}}"#).unwrap();
        assert_eq!(load_app(&path).theme, Some(Theme::Light));
        save_theme(&path, None).unwrap();
        let written = json(&path);
        assert_eq!(written["version"], 7);
        assert_eq!(written["apariencia"]["tema"], "sistema");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn damaged_file_gives_defaults_and_a_copy() {
        let dir = dir("danado");
        let path = path_in(&dir);
        fs::write(&path, "{ esto no es json").unwrap();
        fs::write(dir.join("tema.txt"), "nocturno").unwrap();
        // Dañado no es lo mismo que ausente: no se migra ni se pisa al leer.
        assert_eq!(load_app(&path), Settings::default());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ esto no es json");
        assert_eq!(
            fs::read_to_string(dir.join(DAMAGED_NAME)).unwrap(),
            "{ esto no es json"
        );
        fs::write(&path, "[1, 2]").unwrap();
        assert_eq!(load_app(&path), Settings::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn oversized_file_is_ignored() {
        let dir = dir("grande");
        let path = path_in(&dir);
        let padding = " ".repeat(usize::try_from(MAX_BYTES).unwrap());
        fs::write(
            &path,
            format!(r#"{{"apariencia":{{"tema":"nocturno"}}}}{padding}"#),
        )
        .unwrap();
        assert_eq!(load_app(&path).theme, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn consent_is_saved_with_version_and_date() {
        let dir = dir("consentimiento");
        let path = path_in(&dir);
        assert_eq!(load_app(&path).consent, None);
        save_theme(&path, Some(Theme::Dark)).unwrap();
        let consent = Consent {
            version: 1,
            date: iso_utc(1_795_000_000_000),
            smartscreen: true,
            updates: true,
        };
        save_consent(&path, &consent).unwrap();
        let written = json(&path);
        assert_eq!(written["consentimiento"]["version"], 1);
        assert_eq!(written["consentimiento"]["fecha"], "2026-11-18T11:06:40Z");
        assert_eq!(written["consentimiento"]["smartscreen"], true);
        assert_eq!(written["consentimiento"]["reportes_fallos"], false);
        assert_eq!(written["consentimiento"]["estadisticas"], false);
        // Guardar el consentimiento no borra el tema, y guardar el tema no borra el consentimiento.
        assert_eq!(written["apariencia"]["tema"], "nocturno");
        save_theme(&path, None).unwrap();
        let loaded = load_app(&path);
        assert_eq!(loaded.consent, Some(consent));
        assert_eq!(loaded.theme, None);
    }

    #[test]
    fn consent_without_version_or_date_asks_again() {
        let dir = dir("consentimiento-roto");
        let path = path_in(&dir);
        for body in [
            r#"{"version":1,"consentimiento":{"fecha":"2026-11-25T00:00:00Z"}}"#,
            r#"{"version":1,"consentimiento":{"version":1}}"#,
            r#"{"version":1,"consentimiento":{"version":0,"fecha":"x"}}"#,
            r#"{"version":1,"consentimiento":"si"}"#,
        ] {
            fs::write(&path, body).unwrap();
            assert_eq!(load_app(&path).consent, None, "{body}");
        }
        fs::write(
            &path,
            r#"{"version":1,"consentimiento":{"version":1,"fecha":"2026-11-25T00:00:00Z","smartscreen":"si"}}"#,
        )
        .unwrap();
        let consent = load_app(&path).consent.unwrap();
        assert!(!consent.smartscreen, "un valor raro cuenta como apagado");
    }

    #[test]
    fn theme_choice_is_saved_and_read_back() {
        let dir = dir("tema");
        let path = path_in(&dir);
        for theme in [Some(Theme::Light), Some(Theme::Dark), None] {
            Change::Theme(theme).write(&path).unwrap();
            assert_eq!(load_app(&path).theme, theme);
        }
        assert_eq!(json(&path)["apariencia"]["tema"], "sistema");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bookmarks_bar_defaults_on_and_round_trips_without_touching_the_theme() {
        let dir = dir("barra");
        let path = path_in(&dir);
        // Archivo sin la clave: la barra se muestra.
        fs::write(&path, r#"{"version":1,"apariencia":{"tema":"nocturno"}}"#).unwrap();
        assert!(load_app(&path).bookmarks_bar);
        // Ocultarla no borra el tema.
        Change::BookmarksBar(false).write(&path).unwrap();
        assert!(!load_app(&path).bookmarks_bar);
        assert_eq!(load_app(&path).theme, Some(Theme::Dark));
        Change::BookmarksBar(true).write(&path).unwrap();
        assert!(load_app(&path).bookmarks_bar);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn night_pages_default_off_and_round_trip_without_touching_the_rest() {
        let dir = dir("noche");
        let path = path_in(&dir);
        fs::write(&path, r#"{"version":1,"apariencia":{"tema":"nocturno"}}"#).unwrap();
        assert!(!load_app(&path).night_pages);
        Change::NightPages(true).write(&path).unwrap();
        let loaded = load_app(&path);
        assert!(loaded.night_pages && loaded.bookmarks_bar);
        assert_eq!(loaded.theme, Some(Theme::Dark));
        // Un valor raro cuenta como apagado.
        fs::write(
            &path,
            r#"{"version":1,"apariencia":{"paginas_nocturnas":"si"}}"#,
        )
        .unwrap();
        assert!(!load_app(&path).night_pages);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn popup_sites_keep_the_other_lists() {
        let dir = dir("emergentes");
        let path = path_in(&dir);
        let set = |hosts: &[&str]| -> HashSet<String> {
            hosts.iter().map(|host| (*host).to_owned()).collect()
        };
        Change::PausedSites(set(&["a.example"]))
            .write(&path)
            .unwrap();
        Change::PopupSites(set(&["c.example"]))
            .write(&path)
            .unwrap();
        let loaded = load_persona(&path);
        assert_eq!(loaded.paused_sites, set(&["a.example"]));
        assert_eq!(loaded.popup_sites, set(&["c.example"]));
        Change::PopupSites(set(&[])).write(&path).unwrap();
        let loaded = load_persona(&path);
        assert!(loaded.popup_sites.is_empty());
        assert_eq!(loaded.paused_sites, set(&["a.example"]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn day_sites_and_paused_sites_do_not_touch_each_other() {
        let dir = dir("sitios-claros");
        let path = path_in(&dir);
        let set = |hosts: &[&str]| -> HashSet<String> {
            hosts.iter().map(|host| (*host).to_owned()).collect()
        };
        Change::PausedSites(set(&["a.example"]))
            .write(&path)
            .unwrap();
        Change::DaySites(set(&["b.example"])).write(&path).unwrap();
        let loaded = load_persona(&path);
        assert_eq!(loaded.paused_sites, set(&["a.example"]));
        assert_eq!(loaded.day_sites, set(&["b.example"]));
        Change::DaySites(set(&[])).write(&path).unwrap();
        let loaded = load_persona(&path);
        assert_eq!(loaded.paused_sites, set(&["a.example"]));
        assert!(loaded.day_sites.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_old_password_manager_key_is_ignored() {
        // Hasta la 1.8.1 se podía elegir el guardado del navegador; desde la 1.8.2 el único
        // gestor es la bóveda. Un archivo con la clave vieja se lee sin perder lo demás.
        let dir = dir("gestor-viejo");
        let path = path_in(&dir);
        for value in ["navegador", "tecnonav", "ninguno"] {
            fs::write(
                &path,
                format!(r#"{{"version":1,"gestor_contrasenas":"{value}","apariencia":{{"barra_marcadores":false}}}}"#),
            )
            .unwrap();
            assert!(!load_app(&path).bookmarks_bar, "{value}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dev_options_round_trip_and_bad_sites_are_dropped() {
        let dir = dir("desarrollo");
        let path = path_in(&dir);
        let dev = DevSettings {
            secure_sites: vec!["http://10.0.0.5".into(), "http://central:8080".into()],
            localhost_certificates: true,
            experimental_web: false,
            fake_media: true,
        };
        save_dev(&path, &dev).unwrap();
        assert_eq!(load_app(&path).dev, dev);
        fs::write(
            &path,
            r#"{"version":1,"desarrollo":{"sitios_seguros":["http://example.com",7,"http://10.0.0.9","http://10.0.0.9"],"funciones_experimentales":"si"}}"#,
        )
        .unwrap();
        let read = load_app(&path).dev;
        assert_eq!(read.secure_sites, ["http://10.0.0.9"]);
        assert!(!read.experimental_web && !read.localhost_certificates && !read.fake_media);
    }

    #[test]
    fn each_change_kind_has_its_slot() {
        // `save_in_background` indexa `LAST_WRITTEN` con `kind()`: una clase sin casilla
        // aborta el proceso en el ejecutable de entrega (`panic = "abort"`).
        let all = [
            Change::Theme(None),
            Change::Consent(Consent::default()),
            Change::Memory(MemorySettings::default()),
            Change::PausedSites(HashSet::new()),
            Change::BookmarksBar(true),
            Change::NightPages(true),
            Change::DaySites(HashSet::new()),
            Change::DownloadsFolder(None),
            Change::DownloadsAsk(true),
            Change::Dev(DevSettings::default()),
            Change::PopupSites(HashSet::new()),
        ];
        let mut seen = HashSet::new();
        for change in &all {
            assert!(change.kind() < CHANGE_KINDS, "{change:?}");
            assert!(seen.insert(change.kind()), "{change:?}");
        }
        assert_eq!(seen.len(), CHANGE_KINDS);
    }

    #[test]
    fn privacy_choices_are_saved_without_touching_the_rest() {
        let dir = dir("privacidad");
        let path = path_in(&dir);
        save_theme(&path, Some(Theme::Dark)).unwrap();
        let mut consent = Consent {
            version: 1,
            date: iso_utc(1_795_000_000_000),
            smartscreen: true,
            updates: true,
        };
        Change::Consent(consent.clone()).write(&path).unwrap();
        let loaded = load_app(&path);
        assert_eq!(loaded.consent, Some(consent.clone()));
        assert_eq!(loaded.theme, Some(Theme::Dark));
        // Apagar una opción y volver a leer.
        consent.smartscreen = false;
        Change::Consent(consent.clone()).write(&path).unwrap();
        assert_eq!(load_app(&path).consent, Some(consent));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_settings_are_saved_and_read_back() {
        let dir = dir("memoria");
        let path = path_in(&dir);
        save_theme(&path, Some(Theme::Light)).unwrap();
        let memory = MemorySettings {
            max_live_tabs: 4,
            suspend_after: Duration::from_secs(900),
            discard_after: Duration::from_secs(7200),
        };
        Change::Memory(memory).write(&path).unwrap();
        let loaded = load_app(&path);
        assert_eq!(loaded.memory, memory);
        assert_eq!(loaded.theme, Some(Theme::Light));
        let written = json(&path);
        assert_eq!(written["pestanas"]["maximo_activas"], 4);
        assert_eq!(written["pestanas"]["suspender_tras_segundos"], 900);
        assert_eq!(written["pestanas"]["descartar_tras_segundos"], 7200);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resuming_a_paused_site_is_saved_per_persona() {
        let dir = dir("reanudar");
        let path = path_in(&dir);
        let mut hosts: HashSet<String> = ["a.example", "b.example"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        Change::PausedSites(hosts.clone()).write(&path).unwrap();
        assert_eq!(load_persona(&path).paused_sites, hosts);
        hosts.remove("a.example");
        Change::PausedSites(hosts.clone()).write(&path).unwrap();
        assert_eq!(load_persona(&path).paused_sites, hosts);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_kind_of_change_counts_on_its_own() {
        let kinds = [
            Change::Theme(None).kind(),
            Change::Consent(Consent::default()).kind(),
            Change::Memory(MemorySettings::default()).kind(),
            Change::PausedSites(HashSet::new()).kind(),
            Change::BookmarksBar(true).kind(),
            Change::DownloadsFolder(None).kind(),
            Change::DownloadsAsk(false).kind(),
        ];
        let unique: HashSet<usize> = kinds.into_iter().collect();
        assert_eq!(unique.len(), 7);
        assert!(
            kinds
                .iter()
                .all(|k| *k < LAST_WRITTEN.lock().unwrap().len())
        );
    }

    #[test]
    fn old_consent_with_reports_is_read_and_rewritten_off() {
        let dir = dir("consentimiento-viejo");
        let path = path_in(&dir);
        fs::write(
            &path,
            r#"{"version":1,"consentimiento":{"version":1,"fecha":"2026-11-18T11:06:40Z",
               "smartscreen":true,"reportes_fallos":true,"estadisticas":true}}"#,
        )
        .unwrap();
        let consent = load_app(&path).consent.unwrap();
        assert!(consent.smartscreen);
        save_consent(&path, &consent).unwrap();
        let written = json(&path);
        assert_eq!(written["consentimiento"]["reportes_fallos"], false);
        assert_eq!(written["consentimiento"]["estadisticas"], false);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_settings_default_and_old_files_without_them() {
        let dir = dir("descargas-omision");
        let path = path_in(&dir);
        fs::write(&path, r#"{"version":1,"apariencia":{"tema":"claro"}}"#).unwrap();
        let settings = load_app(&path);
        assert_eq!(settings.downloads_folder, None);
        assert!(!settings.downloads_ask);
        let _ = fs::remove_dir_all(&dir);
        // Primera ejecución: el archivo nuevo trae la sección con sus valores.
        let dir = self::dir("descargas-primera");
        let path = path_in(&dir);
        assert_eq!(load_app(&path), Settings::default());
        let written = json(&path);
        assert_eq!(written["descargas"]["carpeta"], "");
        assert_eq!(written["descargas"]["preguntar"], false);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_folder_and_ask_are_saved_without_touching_the_rest() {
        let dir = dir("descargas-guardar");
        let path = path_in(&dir);
        save_theme(&path, Some(Theme::Dark)).unwrap();
        let folder = PathBuf::from(r"D:\Mis descargas");
        Change::DownloadsFolder(Some(folder.clone()))
            .write(&path)
            .unwrap();
        Change::DownloadsAsk(true).write(&path).unwrap();
        let loaded = load_app(&path);
        assert_eq!(loaded.downloads_folder, Some(folder));
        assert!(loaded.downloads_ask);
        assert_eq!(loaded.theme, Some(Theme::Dark));
        // Quitar la carpeta no apaga "preguntar" ni al revés.
        Change::DownloadsFolder(None).write(&path).unwrap();
        let loaded = load_app(&path);
        assert_eq!(loaded.downloads_folder, None);
        assert!(loaded.downloads_ask);
        Change::DownloadsAsk(false).write(&path).unwrap();
        assert!(!load_app(&path).downloads_ask);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_downloads_folders_fall_back_to_the_default() {
        for text in [
            "",
            "   ",
            "relativa\\carpeta",
            r"C:\Users\ana\..\otra",
            "\\u0000",
        ] {
            assert_eq!(folder_from_text(Some(text)), None, "{text}");
        }
        assert_eq!(folder_from_text(None), None);
        assert_eq!(
            folder_from_text(Some(&format!("C:\\{}", "a".repeat(2000)))),
            None
        );
        assert_eq!(
            folder_from_text(Some(r" D:\Descargas ")),
            Some(PathBuf::from(r"D:\Descargas"))
        );
        let dir = dir("descargas-malas");
        let path = path_in(&dir);
        fs::write(&path, r#"{"descargas":{"carpeta":5,"preguntar":"si"}}"#).unwrap();
        let settings = load_app(&path);
        assert_eq!(settings.downloads_folder, None);
        assert!(!settings.downloads_ask);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn iso_dates() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400_000), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_764_028_799_000), "2025-11-24T23:59:59Z");
        assert_eq!(iso_utc(-1000), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn persona_sites_are_filtered_and_round_trip() {
        let dir = dir("persona");
        let path = path_in(&dir);
        fs::write(
            &path,
            r#"{"version":1,"escudo":{"sitios_en_pausa":
               ["ok.example", 5, "https://x.example/ruta", "Mayus.example", "[::1]", null]}}"#,
        )
        .unwrap();
        let settings = load_persona(&path);
        let expected: HashSet<String> = ["ok.example", "[::1]"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(settings.paused_sites, expected);
        save_paused_sites(&path, &expected).unwrap();
        assert_eq!(load_persona(&path), settings);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persona_migrates_the_old_list() {
        let dir = dir("persona-migrar");
        fs::write(dir.join("escudo-pausa.txt"), "noticias.example\n").unwrap();
        let path = path_in(&dir);
        let settings = load_persona(&path);
        assert!(settings.paused_sites.contains("noticias.example"));
        assert_eq!(
            json(&path)["escudo"]["sitios_en_pausa"][0],
            "noticias.example"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persona_list_is_capped() {
        let dir = dir("persona-tope");
        let path = path_in(&dir);
        let sites: Vec<String> = (0..paused_sites::MAX_HOSTS + 50)
            .map(|i| format!("\"s{i}.example\""))
            .collect();
        fs::write(
            &path,
            format!(
                r#"{{"escudo":{{"sitios_en_pausa":[{}]}}}}"#,
                sites.join(",")
            ),
        )
        .unwrap();
        assert_eq!(
            load_persona(&path).paused_sites.len(),
            paused_sites::MAX_HOSTS
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

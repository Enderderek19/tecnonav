//! Puente entre las páginas internas y el navegador, con tipos estrictos.
//!
//! Las páginas envían objetos JSON con un campo `tipo`. [`parse`] solo acepta los mensajes
//! exactos que cada página puede enviar: sin campos de más ni de menos, dentro de los límites
//! y desde la página correcta. Todo lo demás se descarta. Las respuestas al revés son
//! [`PageReply`].

use serde::{Deserialize, Serialize};

use crate::vault::{
    CopyField, GENERATOR_MAX, GENERATOR_MIN, IDLE_MAX_MINUTES, IDLE_MIN_MINUTES, MAX_CSV_BYTES,
    MAX_CSV_CHUNK_CHARS, MAX_CSV_CHUNKS, MAX_ITEM_TITLE_BYTES, MAX_MASTER_BYTES, MAX_NOTES_BYTES,
    MAX_ORIGIN_BYTES, MAX_PASSPHRASE_BYTES, MAX_PASSWORD_BYTES, MAX_PIN_BYTES,
    MAX_RECOVERY_CODE_BYTES, MAX_TOTP_BYTES, MAX_USER_BYTES, SecretText, VaultErrorCode,
    VaultItemView, VaultPasskeySite, VaultSkipCount, VaultState, VaultStrengthLevel, VaultSummary,
};
use crate::{NEW_TAB_URL, WARNING_URL};

/// Dirección de la página de historial.
pub const HISTORY_URL: &str = "https://interno.tecnonav.example/historial.html";
/// Dirección de la página de marcadores.
pub const BOOKMARKS_URL: &str = "https://interno.tecnonav.example/marcadores.html";
/// Dirección de la página de consentimiento de la primera ejecución.
pub const CONSENT_URL: &str = "https://interno.tecnonav.example/consentimiento.html";
/// Dirección de la página para importar marcadores e historial de otros navegadores.
pub const IMPORT_URL: &str = "https://interno.tecnonav.example/importar.html";
/// Mayor índice de fuente de importación que acepta el puente (hasta 32 fuentes).
pub const MAX_IMPORT_SOURCE: u8 = 31;

/// Dirección de la página del gestor de contraseñas.
pub const PASSWORDS_URL: &str = "https://interno.tecnonav.example/contrasenas.html";

/// Dirección de la página de ajustes.
pub const SETTINGS_URL: &str = "https://interno.tecnonav.example/ajustes.html";

/// Dirección de la página de descargas.
pub const DOWNLOADS_URL: &str = "https://interno.tecnonav.example/descargas.html";

/// Dirección de la página de ayuda y atajos (estática, sin puente).
pub const HELP_URL: &str = "https://interno.tecnonav.example/ayuda.html";

/// Dirección de la página «¿Qué perfil quiere abrir?» (1.12.6), la ventana de paso que sale al
/// abrir TECNO NAV otra vez con Shift o desde Inicio.
pub const PROFILES_URL: &str = "https://interno.tecnonav.example/perfiles.html";

/// Versión del texto de consentimiento que se muestra. Si cambia, hay que volver a preguntar.
pub const CONSENT_VERSION: u32 = 2;

/// Filas por página del historial.
pub const HISTORY_PAGE_SIZE: usize = 100;
/// Largo máximo del texto de búsqueda, en caracteres.
pub const MAX_QUERY_CHARS: usize = 200;
/// Máximo de identificadores en un borrado.
pub const MAX_IDS: usize = 500;
/// Largo máximo del origen de un permiso recordado, en caracteres.
pub const MAX_PERMISSION_ORIGIN_CHARS: usize = 300;
/// Largo máximo del código corto de un permiso, en caracteres.
pub const MAX_PERMISSION_CODE_CHARS: usize = 40;
/// Permisos que se pueden fijar de una vez para un sitio («Restablecer todos»).
pub const MAX_PERMISSION_CODES: usize = 16;
/// Largo máximo del sitio que se escribe en Ajustes › Desarrollo, en caracteres.
pub const MAX_DEV_SITE_CHARS: usize = 300;
/// Largo máximo de un título, en caracteres (igual que `tn-store`).
pub const MAX_TITLE_CHARS: usize = 1024;
/// Sitios frecuentes que muestra la nueva pestaña como máximo.
pub const HOME_SITES: usize = 8;
/// Mayor desplazamiento aceptado en el historial.
const MAX_OFFSET: u32 = 1_000_000;
/// Largo máximo del nombre de una persona o de un contexto, en caracteres (igual que
/// `tn-profiles`).
pub const MAX_PROFILE_NAME_CHARS: usize = 40;
/// Largo máximo de un nombre de host (un dominio no pasa de 253 caracteres).
pub const MAX_HOST_CHARS: usize = 253;
/// Largo máximo de la dirección escrita al editar un marcador.
pub const MAX_BOOKMARK_URL_CHARS: usize = 8 * 1024;
/// Resultados como máximo de una búsqueda en los marcadores.
pub const MAX_BOOKMARK_RESULTS: usize = 200;
/// Rango de pestañas con vista que acepta la política de memoria.
const MEMORY_TABS_RANGE: std::ops::RangeInclusive<u32> = 1..=200;
/// Rango de plazos de la política de memoria, en segundos: de 5 s a un día.
const MEMORY_SECONDS_RANGE: std::ops::RangeInclusive<u32> = 5..=86_400;

/// Páginas internas conocidas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InternalPage {
    /// Nueva pestaña.
    NewTab,
    /// Aviso de sitio peligroso.
    Warning,
    /// Historial.
    History,
    /// Marcadores.
    Bookmarks,
    /// Consentimiento de la primera ejecución.
    Consent,
    /// Ajustes.
    Settings,
    /// Importar marcadores e historial de otros navegadores.
    Import,
    /// Gestor de contraseñas (bóveda local).
    Passwords,
    /// Descargas guardadas.
    Downloads,
    /// Ayuda y atajos. Estática: no envía mensajes.
    Help,
    /// «¿Qué perfil quiere abrir?»: una tarjeta por perfil.
    Profiles,
}

/// Página interna a la que corresponde la dirección, por ruta exacta. Ignora consulta y
/// fragmento.
pub fn page_of(url: &str) -> Option<InternalPage> {
    let exact = |base: &str| {
        url.strip_prefix(base)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['?', '#']))
    };
    if exact(NEW_TAB_URL) {
        Some(InternalPage::NewTab)
    } else if exact(WARNING_URL) {
        Some(InternalPage::Warning)
    } else if exact(HISTORY_URL) {
        Some(InternalPage::History)
    } else if exact(BOOKMARKS_URL) {
        Some(InternalPage::Bookmarks)
    } else if exact(CONSENT_URL) {
        Some(InternalPage::Consent)
    } else if exact(SETTINGS_URL) {
        Some(InternalPage::Settings)
    } else if exact(IMPORT_URL) {
        Some(InternalPage::Import)
    } else if exact(PASSWORDS_URL) {
        Some(InternalPage::Passwords)
    } else if exact(DOWNLOADS_URL) {
        Some(InternalPage::Downloads)
    } else if exact(HELP_URL) {
        Some(InternalPage::Help)
    } else if exact(PROFILES_URL) {
        Some(InternalPage::Profiles)
    } else {
        None
    }
}

/// Cómo se escribe y se ve la dirección de las páginas internas. Es solo un nombre para la
/// persona: el motor sigue usando el origen interno, que es el que revisa el puente.
const ALIAS_SCHEME: &str = "tecnonav://";

/// Nombre corto, página, y si se puede abrir escribiéndola.
const ALIASES: [(&str, &str, bool); 11] = [
    ("inicio", NEW_TAB_URL, true),
    ("ajustes", SETTINGS_URL, true),
    ("contrasenas", PASSWORDS_URL, true),
    ("marcadores", BOOKMARKS_URL, true),
    ("historial", HISTORY_URL, true),
    ("importar", IMPORT_URL, true),
    ("descargas", DOWNLOADS_URL, true),
    ("ayuda", HELP_URL, true),
    ("perfiles", PROFILES_URL, true),
    ("bienvenida", CONSENT_URL, false),
    ("aviso", WARNING_URL, false),
];

/// Dirección con la que se muestra una página interna (`tecnonav://ajustes`). Ignora consulta y
/// fragmento.
pub fn alias_of(url: &str) -> Option<String> {
    let page = page_of(url)?;
    ALIASES
        .iter()
        .find(|(_, base, _)| page_of(base) == Some(page))
        .map(|(name, _, _)| format!("{ALIAS_SCHEME}{name}"))
}

/// Página interna de un texto escrito por la persona (`tecnonav://ajustes`, `tecnonav:ajustes`).
/// `None` si el texto no empieza por `tecnonav:`; un nombre que no existe lleva al inicio.
pub fn page_of_alias(text: &str) -> Option<&'static str> {
    let lower = text.trim().to_lowercase();
    let rest = lower.strip_prefix("tecnonav:")?;
    let name = rest.trim_start_matches('/');
    let name = name.split(['/', '?', '#']).next().unwrap_or(name);
    // Con la eñe también vale: es como se llama la página.
    let name = if name == "contraseñas" {
        "contrasenas"
    } else {
        name
    };
    Some(
        ALIASES
            .iter()
            .find(|(known, _, open)| *open && *known == name)
            .map_or(NEW_TAB_URL, |(_, url, _)| url),
    )
}

/// Respuesta que la persona fija para un permiso de un sitio en Ajustes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum PermissionChoice {
    /// Que el sitio pregunte cuando lo necesite (lo normal; borra lo guardado).
    #[serde(rename = "preguntar")]
    Ask,
    /// Permitir sin preguntar.
    #[serde(rename = "permitir")]
    Allow,
    /// Bloquear sin preguntar.
    #[serde(rename = "bloquear")]
    Block,
}

/// Rango de tiempo para vaciar el historial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum ClearRange {
    /// Última hora.
    #[serde(rename = "hora")]
    Hour,
    /// Último día.
    #[serde(rename = "dia")]
    Day,
    /// Última semana.
    #[serde(rename = "semana")]
    Week,
    /// Todo.
    #[serde(rename = "todo")]
    All,
}

/// Tema que la persona elige en los ajustes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum ThemeChoice {
    /// Seguir el tema de Windows.
    #[serde(rename = "sistema")]
    System,
    /// Siempre claro.
    #[serde(rename = "claro")]
    Light,
    /// Siempre nocturno.
    #[serde(rename = "nocturno")]
    Dark,
}

/// Mensaje de una página al navegador.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "tipo", deny_unknown_fields)]
pub enum PageMessage {
    /// Aviso: volver a un lugar seguro.
    #[serde(rename = "aviso-volver")]
    WarningGoBack,
    /// Aviso: continuar bajo riesgo.
    #[serde(rename = "aviso-continuar")]
    WarningProceed,
    /// Nueva pestaña: pedir la cifra de bloqueos, las pestañas en reposo y los sitios
    /// frecuentes. Sin datos.
    #[serde(rename = "inicio-pedir")]
    HomeQuery,
    /// Consentimiento: lo que la persona aceptó.
    #[serde(rename = "consentimiento")]
    Consent {
        /// Versión del texto mostrado.
        version: u32,
        /// Consulta de reputación SmartScreen.
        smartscreen: bool,
        /// Buscar e instalar solas las versiones nuevas de TECNO NAV (1.16.0).
        actualizaciones: bool,
    },
    /// Historial: pedir una página de resultados.
    #[serde(rename = "historial-pedir")]
    HistoryQuery {
        /// Texto a buscar (vacío: todo).
        texto: String,
        /// Desplazamiento desde el inicio.
        desde: u32,
    },
    /// Historial: borrar filas.
    #[serde(rename = "historial-borrar")]
    HistoryDelete {
        /// Identificadores de las filas.
        ids: Vec<i64>,
    },
    /// Historial: borrar datos de navegación de un rango. Al menos una de las tres clases
    /// debe ir marcada.
    #[serde(rename = "datos-borrar")]
    DataClear {
        /// Rango a borrar.
        rango: ClearRange,
        /// Borrar el historial.
        historial: bool,
        /// Borrar los archivos guardados para cargar más rápido (caché).
        cache: bool,
        /// Borrar cookies y sesiones.
        cookies: bool,
    },
    /// Descargas: pedir una página de resultados.
    #[serde(rename = "descargas-pedir")]
    DownloadsQuery {
        /// Texto a buscar (vacío: todo).
        texto: String,
        /// Desplazamiento desde el inicio.
        desde: u32,
    },
    /// Descargas: abrir un archivo descargado.
    #[serde(rename = "descarga-abrir")]
    DownloadOpen {
        /// Identificador de la descarga.
        id: i64,
    },
    /// Descargas: mostrar un archivo descargado en su carpeta.
    #[serde(rename = "descarga-mostrar")]
    DownloadShow {
        /// Identificador de la descarga.
        id: i64,
    },
    /// Descargas: borrar filas de la lista (no borra el archivo).
    #[serde(rename = "descargas-borrar")]
    DownloadsDelete {
        /// Identificadores de las filas.
        ids: Vec<i64>,
    },
    /// Descargas: vaciar la lista. Sin datos.
    #[serde(rename = "descargas-vaciar")]
    DownloadsClear,
    /// Descargas: abrir la carpeta de descargas. Sin datos.
    #[serde(rename = "descargas-carpeta")]
    DownloadsFolder,
    /// Marcadores: pedir el contenido de una carpeta (`None`: la raíz).
    #[serde(rename = "marcadores-pedir")]
    BookmarksQuery {
        /// Carpeta pedida.
        carpeta: Option<i64>,
    },
    /// Marcadores: abrir un enlace en otra pestaña sin salir de la página.
    #[serde(rename = "marcador-abrir-fondo")]
    BookmarkOpenBackground {
        /// Identificador del enlace.
        id: i64,
    },
    /// Marcadores: renombrar un marcador o carpeta.
    #[serde(rename = "marcador-renombrar")]
    BookmarkRename {
        /// Identificador.
        id: i64,
        /// Título nuevo.
        titulo: String,
    },
    /// Marcadores: borrar un marcador o carpeta.
    #[serde(rename = "marcador-borrar")]
    BookmarkDelete {
        /// Identificador.
        id: i64,
    },
    /// Marcadores: cambiar nombre y dirección de un enlace. La dirección pasa por las mismas
    /// reglas que la barra de direcciones antes de guardarse.
    #[serde(rename = "marcador-editar")]
    BookmarkEdit {
        /// Identificador del enlace.
        id: i64,
        /// Título nuevo.
        titulo: String,
        /// Dirección escrita.
        url: String,
    },
    /// Marcadores: mover un marcador o carpeta a `padre` (`None`: la raíz), en la posición
    /// `posicion` (si se pasa del final, va al final).
    #[serde(rename = "marcador-mover")]
    BookmarkMove {
        /// Identificador.
        id: i64,
        /// Carpeta de destino.
        padre: Option<i64>,
        /// Posición dentro de la carpeta.
        posicion: u32,
    },
    /// Marcadores: buscar enlaces por título o dirección en todas las carpetas.
    #[serde(rename = "marcadores-buscar")]
    BookmarksSearch {
        /// Texto a buscar (no vacío).
        texto: String,
    },
    /// Marcadores: crear una carpeta.
    #[serde(rename = "carpeta-crear")]
    FolderCreate {
        /// Carpeta padre (`None`: la raíz).
        padre: Option<i64>,
        /// Título de la carpeta nueva.
        titulo: String,
    },
    /// Ajustes: pedir el estado completo. Sin datos.
    #[serde(rename = "ajustes-pedir")]
    SettingsQuery,
    /// Ajustes: elegir el tema.
    #[serde(rename = "ajuste-tema")]
    SettingTheme {
        /// Tema elegido.
        tema: ThemeChoice,
    },
    /// Ajustes: páginas en modo nocturno, encendido o apagado.
    #[serde(rename = "ajuste-noche")]
    SettingNight {
        /// ¿Encendido?
        activo: bool,
    },
    /// Ajustes: volver a ver en modo nocturno un sitio que estaba como excepción.
    #[serde(rename = "sitio-noche")]
    SiteNight {
        /// Nombre del sitio.
        host: String,
    },
    /// Ajustes: cambiar lo que sale del equipo (la opción del consentimiento).
    #[serde(rename = "ajuste-privacidad")]
    SettingPrivacy {
        /// Consulta de reputación SmartScreen.
        smartscreen: bool,
        /// Buscar e instalar solas las versiones nuevas de TECNO NAV (1.16.0).
        actualizaciones: bool,
    },
    /// Ajustes: preguntar dónde guardar cada archivo descargado.
    #[serde(rename = "ajuste-descargas-preguntar")]
    SettingDownloadsAsk {
        /// ¿Preguntar?
        activo: bool,
    },
    /// Ajustes: elegir la carpeta de descargas con el selector del sistema. Sin datos.
    #[serde(rename = "descargas-carpeta-elegir")]
    DownloadsFolderPick,
    /// Ajustes: volver a la carpeta de descargas normal de Windows. Sin datos.
    #[serde(rename = "descargas-carpeta-normal")]
    DownloadsFolderReset,
    /// Ajustes: abrir la pantalla de aplicaciones predeterminadas de Windows. Sin datos.
    #[serde(rename = "navegador-elegir")]
    DefaultBrowserOpen,
    /// Ajustes: pedir la lista de permisos de sitios respondidos. Sin datos.
    #[serde(rename = "permisos-pedir")]
    PermissionsQuery,
    /// Ajustes › Desarrollo: banderas del motor que se encienden o apagan (se aplican al
    /// reiniciar).
    #[serde(rename = "ajuste-desarrollo")]
    SettingDev {
        /// Aceptar certificados no válidos en `localhost`.
        localhost: bool,
        /// Funciones web experimentales.
        experimentales: bool,
        /// Cámara y micrófono de prueba.
        camara_prueba: bool,
    },
    /// Ajustes › Desarrollo: tratar como seguro un sitio `http` de la red. La aplicación lo
    /// valida y normaliza; uno que no sea de la red se rechaza.
    #[serde(rename = "desarrollo-sitio-agregar")]
    DevSiteAdd {
        /// Lo que escribió la persona o un sitio sugerido, de 1 a [`MAX_DEV_SITE_CHARS`].
        sitio: String,
    },
    /// Ajustes › Desarrollo: quitar un sitio de la lista.
    #[serde(rename = "desarrollo-sitio-quitar")]
    DevSiteRemove {
        /// Origen tal como está en la lista.
        sitio: String,
    },
    /// Ajustes › Desarrollo: cerrar TECNO NAV y abrirlo otra vez para aplicar las banderas.
    /// Sin datos.
    #[serde(rename = "desarrollo-reiniciar")]
    DevRelaunch,
    /// Ajustes: mostrar u ocultar la barra de marcadores.
    #[serde(rename = "ajuste-barra-marcadores")]
    SettingBookmarksBar {
        /// Mostrarla.
        activo: bool,
    },
    /// Ajustes: fijar la respuesta de uno o varios permisos de un sitio. «Preguntar» borra lo
    /// guardado y el sitio vuelve a pedirlo.
    #[serde(rename = "permiso-fijar")]
    PermissionSet {
        /// Origen del sitio.
        origen: String,
        /// Códigos cortos de los permisos (`camara`, `ubicacion`, …), de 1 a
        /// [`MAX_PERMISSION_CODES`].
        permisos: Vec<String>,
        /// Respuesta para todos ellos.
        estado: PermissionChoice,
    },
    /// Ajustes: política de memoria de las pestañas.
    #[serde(rename = "ajuste-memoria")]
    SettingMemory {
        /// Pestañas que conservan su vista web (1 a 200).
        pestanas: u32,
        /// Segundos en segundo plano antes de suspender una pestaña (5 a 86 400).
        suspender: u32,
        /// Segundos en segundo plano antes de liberar su vista (5 a 86 400, no menos que
        /// `suspender`).
        descartar: u32,
    },
    /// Ajustes: volver a bloquear anuncios en un sitio que estaba en pausa.
    #[serde(rename = "sitio-reanudar")]
    SiteResume {
        /// Nombre del sitio.
        host: String,
    },
    /// Ajustes: crear un contexto en la persona activa.
    #[serde(rename = "contexto-crear")]
    ContextCreate {
        /// Nombre del contexto nuevo.
        nombre: String,
    },
    /// Ajustes: renombrar un contexto de la persona activa.
    #[serde(rename = "contexto-renombrar")]
    ContextRename {
        /// Número del contexto.
        id: u32,
        /// Nombre nuevo.
        nombre: String,
    },
    /// Ajustes: borrar un contexto de la persona activa.
    #[serde(rename = "contexto-borrar")]
    ContextDelete {
        /// Número del contexto.
        id: u32,
    },
    /// Ajustes: renombrar a la persona activa.
    #[serde(rename = "persona-renombrar")]
    PersonaRename {
        /// Nombre nuevo.
        nombre: String,
    },
    /// Perfiles: pedir la lista de perfiles de la persona activa. Sin datos.
    #[serde(rename = "perfiles-pedir")]
    ProfilesQuery,
    /// Perfiles: abrir el perfil elegido (su ventana, o esta si es el de esta ventana).
    #[serde(rename = "perfil-abrir")]
    ProfileOpen {
        /// Número del contexto.
        id: u32,
    },
    /// Importar: pedir la lista de perfiles de Brave y Chrome detectados. Sin datos.
    #[serde(rename = "importar-fuentes")]
    ImportSources,
    /// Importar: traer marcadores y/o historial de uno de esos perfiles.
    #[serde(rename = "importar")]
    Import {
        /// Posición del perfil en la última lista de fuentes (0 a [`MAX_IMPORT_SOURCE`]).
        fuente: u8,
        /// Traer los marcadores.
        marcadores: bool,
        /// Traer el historial.
        historial: bool,
    },
    /// Contraseñas: pedir el estado de la bóveda (y el plazo). Sin datos.
    #[serde(rename = "boveda-estado")]
    VaultStatus,
    /// Contraseñas: crear la bóveda con una clave maestra (viaja una sola vez). Con `con_hoja`
    /// se genera también la hoja de recuperación.
    #[serde(rename = "boveda-crear")]
    VaultCreate {
        /// Clave maestra.
        maestra: SecretText,
        /// ¿Generar la hoja de recuperación?
        con_hoja: bool,
    },
    /// Contraseñas: desbloquear con la clave maestra (viaja una sola vez).
    #[serde(rename = "boveda-desbloquear")]
    VaultUnlock {
        /// Clave maestra.
        maestra: SecretText,
    },
    /// Contraseñas: desbloquear con el código de la hoja de recuperación (una sola vez).
    #[serde(rename = "boveda-desbloquear-hoja")]
    VaultUnlockSheet {
        /// Código de la hoja.
        codigo: SecretText,
    },
    /// Contraseñas: volver a abrir con el PIN (viaja una sola vez).
    #[serde(rename = "boveda-desbloquear-pin")]
    VaultUnlockPin {
        /// PIN.
        pin: SecretText,
    },
    /// Contraseñas: poner o cambiar el PIN. Exige la clave maestra.
    #[serde(rename = "boveda-pin-poner")]
    VaultPinSet {
        /// Clave maestra (viaja una sola vez).
        maestra: SecretText,
        /// PIN nuevo (viaja una sola vez).
        pin: SecretText,
    },
    /// Contraseñas: quitar el PIN. Sin datos.
    #[serde(rename = "boveda-pin-quitar")]
    VaultPinClear,
    /// Contraseñas: bloquear ahora. Con un PIN puesto se vuelve a abrir con él. Sin datos.
    #[serde(rename = "boveda-bloquear")]
    VaultLock,
    /// Contraseñas: cerrar del todo. La próxima vez se pide la clave maestra. Sin datos.
    #[serde(rename = "boveda-cerrar")]
    VaultClose,
    /// Contraseñas: pedir la lista de resúmenes (sin contraseñas). Sin datos.
    #[serde(rename = "boveda-listar")]
    VaultList,
    /// Contraseñas: pedir un elemento sin su contraseña.
    #[serde(rename = "boveda-ver")]
    VaultView {
        /// Identificador del elemento.
        id: u64,
    },
    /// Contraseñas: revelar la contraseña de un elemento; reautentica con la clave maestra.
    #[serde(rename = "boveda-revelar")]
    VaultReveal {
        /// Identificador del elemento.
        id: u64,
        /// Clave maestra (viaja una sola vez).
        maestra: SecretText,
    },
    /// Contraseñas: revelar la contraseña de un elemento con el PIN (viaja una sola vez).
    #[serde(rename = "boveda-revelar-pin")]
    VaultRevealPin {
        /// Identificador.
        id: u64,
        /// PIN.
        pin: SecretText,
    },
    /// Contraseñas: copiar al portapapeles un dato de un elemento. La copia la hace Rust: la
    /// contraseña no viaja a la página.
    #[serde(rename = "boveda-copiar")]
    VaultCopy {
        /// Identificador del elemento.
        id: u64,
        /// Qué copiar.
        campo: CopyField,
    },
    /// Contraseñas: guardar un elemento nuevo.
    #[serde(rename = "boveda-elemento-crear")]
    VaultItemCreate {
        /// Título.
        titulo: SecretText,
        /// Sitio (`https://host`); Rust lo normaliza.
        origen: SecretText,
        /// Usuario.
        usuario: SecretText,
        /// Contraseña (viaja una sola vez).
        contrasena: SecretText,
        /// Notas.
        notas: SecretText,
        /// Secreto o dirección `otpauth://` del segundo factor (vacío: sin segundo factor).
        totp: SecretText,
    },
    /// Contraseñas: cambiar un elemento. `contrasena` ausente o nula conserva la actual;
    /// `totp` ausente o nulo conserva el actual y vacío lo quita.
    #[serde(rename = "boveda-elemento-editar")]
    VaultItemEdit {
        /// Identificador del elemento.
        id: u64,
        /// Título.
        titulo: SecretText,
        /// Sitio (`https://host`); Rust lo normaliza.
        origen: SecretText,
        /// Usuario.
        usuario: SecretText,
        /// Contraseña nueva (viaja una sola vez), o ninguna para conservar la actual.
        contrasena: Option<SecretText>,
        /// Notas.
        notas: SecretText,
        /// Segundo factor nuevo, vacío para quitarlo o ninguno para conservarlo.
        totp: Option<SecretText>,
    },
    /// Contraseñas: borrar un elemento.
    #[serde(rename = "boveda-elemento-borrar")]
    VaultItemDelete {
        /// Identificador del elemento.
        id: u64,
    },
    /// Contraseñas: generar una contraseña con las opciones de `tn_vault::generator`.
    #[serde(rename = "boveda-generar")]
    VaultGenerate {
        /// Largo (8 a 128).
        largo: u32,
        /// Incluir mayúsculas.
        mayusculas: bool,
        /// Incluir minúsculas.
        minusculas: bool,
        /// Incluir dígitos.
        digitos: bool,
        /// Incluir símbolos.
        simbolos: bool,
        /// Excluir caracteres que se confunden (`0 O o l 1 I |`).
        excluir_confusos: bool,
    },
    /// Contraseñas: medir la fortaleza de una contraseña que la persona teclea. La
    /// contraseña viaja una vez por consulta y no se guarda.
    #[serde(rename = "boveda-fortaleza")]
    VaultStrength {
        /// Contraseña a medir.
        contrasena: SecretText,
    },
    /// Contraseñas: código TOTP actual de un elemento y segundos que le quedan.
    #[serde(rename = "boveda-totp")]
    VaultTotp {
        /// Identificador del elemento.
        id: u64,
    },
    /// Contraseñas: una parte del archivo a importar (un CSV, o el `data.pgp` de Proton Pass). El puente no admite mensajes de más de
    /// 64 KiB, por eso el archivo viaja en partes de hasta [`MAX_CSV_CHUNK_CHARS`] caracteres;
    /// la parte 0 empieza de nuevo y la parte con `ultima` verdadera dispara la importación.
    /// Solo la última recibe respuesta. La última de un archivo de Proton lleva su frase.
    #[serde(rename = "boveda-importar-parte")]
    VaultImportChunk {
        /// Número de parte, desde 0 y sin saltos.
        parte: u32,
        /// ¿Es la última parte?
        ultima: bool,
        /// Texto de esta parte del archivo.
        texto: SecretText,
        /// Frase del archivo cifrado (viaja una sola vez, con la última parte). Si está, el
        /// archivo es la exportación cifrada de Proton Pass; si no, es un CSV.
        #[serde(default)]
        frase: Option<SecretText>,
    },
    /// Contraseñas: exportar todo en un CSV sin protección; reautentica con la clave maestra.
    #[serde(rename = "boveda-exportar")]
    VaultExport {
        /// Clave maestra (viaja una sola vez).
        maestra: SecretText,
    },
    /// Contraseñas: cambiar la clave maestra.
    #[serde(rename = "boveda-cambiar-maestra")]
    VaultChangeMaster {
        /// Clave maestra actual (viaja una sola vez).
        actual: SecretText,
        /// Clave maestra nueva (viaja una sola vez).
        nueva: SecretText,
        /// Cambiar también la clave interna (VK): una copia anterior de la carpeta deja de
        /// abrirse con la clave vieja, y la hoja de recuperación actual deja de servir.
        #[serde(default)]
        rotar: bool,
    },
    /// Contraseñas: generar una hoja de recuperación nueva; reautentica con la clave maestra.
    #[serde(rename = "boveda-hoja")]
    VaultRecoverySheet {
        /// Clave maestra (viaja una sola vez).
        maestra: SecretText,
    },
    /// Contraseñas: borrar la bóveda entera; reautentica con la clave maestra.
    #[serde(rename = "boveda-borrar")]
    VaultDestroy {
        /// Clave maestra (viaja una sola vez).
        maestra: SecretText,
    },
    /// Contraseñas: plazo de inactividad para bloquear sola la bóveda, en minutos (1 a 60).
    #[serde(rename = "boveda-plazo")]
    VaultIdle {
        /// Minutos.
        minutos: u32,
    },
    /// Contraseñas: encender o apagar los avisos del gestor (ofrecer guardar al iniciar
    /// sesión, sugerir cuentas al hacer clic en un campo de acceso y usar las passkeys).
    #[serde(rename = "boveda-avisos")]
    VaultPrompts {
        /// Ofrecer guardar al iniciar sesión.
        ofrecer: bool,
        /// Sugerir cuentas al hacer clic en un campo de acceso.
        sugerir: bool,
        /// Usar y guardar passkeys cuando una página las pide.
        passkeys: bool,
    },
    /// Contraseñas: borrar las contraseñas que guardó el motor de páginas. No se puede
    /// deshacer: `confirmado` debe ser verdadero, y la página lo pide a la persona antes.
    #[serde(rename = "motor-borrar-contrasenas")]
    EngineClearPasswords {
        /// La persona confirmó explícitamente.
        confirmado: bool,
    },
}

impl PageMessage {
    /// Variantes sin datos: `serde` no les aplica `deny_unknown_fields`, se revisan a mano.
    fn is_dataless(&self) -> bool {
        matches!(
            self,
            Self::WarningGoBack
                | Self::WarningProceed
                | Self::HomeQuery
                | Self::SettingsQuery
                | Self::ProfilesQuery
                | Self::DownloadsClear
                | Self::DownloadsFolder
                | Self::DownloadsFolderPick
                | Self::DownloadsFolderReset
                | Self::DefaultBrowserOpen
                | Self::PermissionsQuery
                | Self::ImportSources
                | Self::VaultStatus
                | Self::VaultLock
                | Self::VaultClose
                | Self::VaultPinClear
                | Self::VaultList
        )
    }

    /// ¿Esta página puede enviar este mensaje?
    fn allowed_from(&self, page: InternalPage) -> bool {
        use PageMessage as M;
        match self {
            M::WarningGoBack | M::WarningProceed => page == InternalPage::Warning,
            M::HomeQuery => page == InternalPage::NewTab,
            M::Consent { .. } => page == InternalPage::Consent,
            M::HistoryQuery { .. } | M::HistoryDelete { .. } | M::DataClear { .. } => {
                page == InternalPage::History
            }
            M::DownloadsQuery { .. }
            | M::DownloadOpen { .. }
            | M::DownloadShow { .. }
            | M::DownloadsDelete { .. }
            | M::DownloadsClear
            | M::DownloadsFolder => page == InternalPage::Downloads,
            M::BookmarksQuery { .. }
            | M::BookmarkOpenBackground { .. }
            | M::BookmarkRename { .. }
            | M::BookmarkDelete { .. }
            | M::BookmarkEdit { .. }
            | M::BookmarkMove { .. }
            | M::BookmarksSearch { .. }
            | M::FolderCreate { .. } => page == InternalPage::Bookmarks,
            M::SettingsQuery
            | M::SettingTheme { .. }
            | M::SettingNight { .. }
            | M::SettingBookmarksBar { .. }
            | M::SiteNight { .. }
            | M::SettingPrivacy { .. }
            | M::SettingDownloadsAsk { .. }
            | M::DownloadsFolderPick
            | M::DownloadsFolderReset
            | M::DefaultBrowserOpen
            | M::PermissionsQuery
            | M::PermissionSet { .. }
            | M::SettingDev { .. }
            | M::DevSiteAdd { .. }
            | M::DevSiteRemove { .. }
            | M::DevRelaunch
            | M::SettingMemory { .. }
            | M::SiteResume { .. }
            | M::ContextCreate { .. }
            | M::ContextRename { .. }
            | M::ContextDelete { .. }
            | M::PersonaRename { .. } => page == InternalPage::Settings,
            M::ProfilesQuery | M::ProfileOpen { .. } => page == InternalPage::Profiles,
            M::ImportSources | M::Import { .. } => page == InternalPage::Import,
            M::VaultStatus
            | M::VaultCreate { .. }
            | M::VaultUnlock { .. }
            | M::VaultUnlockSheet { .. }
            | M::VaultUnlockPin { .. }
            | M::VaultPinSet { .. }
            | M::VaultPinClear
            | M::VaultRevealPin { .. }
            | M::VaultLock
            | M::VaultClose
            | M::VaultList
            | M::VaultView { .. }
            | M::VaultReveal { .. }
            | M::VaultCopy { .. }
            | M::VaultItemCreate { .. }
            | M::VaultItemEdit { .. }
            | M::VaultItemDelete { .. }
            | M::VaultGenerate { .. }
            | M::VaultStrength { .. }
            | M::VaultTotp { .. }
            | M::VaultImportChunk { .. }
            | M::VaultExport { .. }
            | M::VaultChangeMaster { .. }
            | M::VaultRecoverySheet { .. }
            | M::VaultDestroy { .. }
            | M::VaultIdle { .. }
            | M::VaultPrompts { .. }
            | M::EngineClearPasswords { .. } => page == InternalPage::Passwords,
        }
    }

    /// ¿Los datos están dentro de los límites?
    fn within_limits(&self) -> bool {
        let title_ok = |t: &str| !t.trim().is_empty() && t.chars().count() <= MAX_TITLE_CHARS;
        // Clave o código: no vacío y con tope en bytes.
        let key_ok = |t: &SecretText, max: usize| !t.is_empty() && t.len() <= max;
        // Campo de un elemento: puede ir vacío, con tope en bytes.
        let field_ok = |t: &SecretText, max: usize| t.len() <= max;
        let item_ok =
            |titulo: &SecretText, origen: &SecretText, usuario: &SecretText, notas: &SecretText| {
                !titulo.expose().trim().is_empty()
                    && titulo.len() <= MAX_ITEM_TITLE_BYTES
                    && !origen.expose().trim().is_empty()
                    && origen.len() <= MAX_ORIGIN_BYTES
                    && field_ok(usuario, MAX_USER_BYTES)
                    && field_ok(notas, MAX_NOTES_BYTES)
            };
        match self {
            Self::Consent { version, .. } => *version == CONSENT_VERSION,
            Self::HistoryQuery { texto, desde } | Self::DownloadsQuery { texto, desde } => {
                texto.chars().count() <= MAX_QUERY_CHARS && *desde <= MAX_OFFSET
            }
            Self::HistoryDelete { ids } | Self::DownloadsDelete { ids } => {
                !ids.is_empty() && ids.len() <= MAX_IDS
            }
            Self::DataClear {
                historial,
                cache,
                cookies,
                ..
            } => *historial || *cache || *cookies,
            Self::DevSiteAdd { sitio } | Self::DevSiteRemove { sitio } => {
                !sitio.trim().is_empty() && sitio.chars().count() <= MAX_DEV_SITE_CHARS
            }
            Self::PermissionSet {
                origen, permisos, ..
            } => {
                !origen.is_empty()
                    && origen.chars().count() <= MAX_PERMISSION_ORIGIN_CHARS
                    && !permisos.is_empty()
                    && permisos.len() <= MAX_PERMISSION_CODES
                    && permisos.iter().all(|code| {
                        !code.is_empty() && code.chars().count() <= MAX_PERMISSION_CODE_CHARS
                    })
            }
            Self::BookmarkRename { titulo, .. } | Self::FolderCreate { titulo, .. } => {
                title_ok(titulo)
            }
            Self::BookmarkEdit { titulo, url, .. } => {
                title_ok(titulo)
                    && !url.trim().is_empty()
                    && url.chars().count() <= MAX_BOOKMARK_URL_CHARS
            }
            Self::BookmarksSearch { texto } => {
                !texto.trim().is_empty() && texto.chars().count() <= MAX_QUERY_CHARS
            }
            Self::SettingMemory {
                pestanas,
                suspender,
                descartar,
            } => {
                MEMORY_TABS_RANGE.contains(pestanas)
                    && MEMORY_SECONDS_RANGE.contains(suspender)
                    && MEMORY_SECONDS_RANGE.contains(descartar)
                    && descartar >= suspender
            }
            Self::Import {
                fuente,
                marcadores,
                historial,
            } => *fuente <= MAX_IMPORT_SOURCE && (*marcadores || *historial),
            Self::VaultCreate { maestra, .. }
            | Self::VaultUnlock { maestra }
            | Self::VaultReveal { maestra, .. }
            | Self::VaultExport { maestra }
            | Self::VaultRecoverySheet { maestra }
            | Self::VaultDestroy { maestra } => key_ok(maestra, MAX_MASTER_BYTES),
            Self::VaultUnlockSheet { codigo } => key_ok(codigo, MAX_RECOVERY_CODE_BYTES),
            Self::VaultUnlockPin { pin } | Self::VaultRevealPin { pin, .. } => {
                key_ok(pin, MAX_PIN_BYTES)
            }
            Self::VaultPinSet { maestra, pin } => {
                key_ok(maestra, MAX_MASTER_BYTES) && key_ok(pin, MAX_PIN_BYTES)
            }
            Self::VaultChangeMaster { actual, nueva, .. } => {
                key_ok(actual, MAX_MASTER_BYTES) && key_ok(nueva, MAX_MASTER_BYTES)
            }
            Self::VaultItemCreate {
                titulo,
                origen,
                usuario,
                contrasena,
                notas,
                totp,
            } => {
                item_ok(titulo, origen, usuario, notas)
                    && key_ok(contrasena, MAX_PASSWORD_BYTES)
                    && field_ok(totp, MAX_TOTP_BYTES)
            }
            Self::VaultItemEdit {
                titulo,
                origen,
                usuario,
                contrasena,
                notas,
                totp,
                ..
            } => {
                item_ok(titulo, origen, usuario, notas)
                    && contrasena
                        .as_ref()
                        .is_none_or(|c| key_ok(c, MAX_PASSWORD_BYTES))
                    && totp.as_ref().is_none_or(|t| field_ok(t, MAX_TOTP_BYTES))
            }
            Self::VaultGenerate { largo, .. } => (GENERATOR_MIN..=GENERATOR_MAX).contains(largo),
            Self::VaultStrength { contrasena } => field_ok(contrasena, MAX_PASSWORD_BYTES),
            Self::VaultImportChunk {
                parte,
                ultima,
                texto,
                frase,
            } => {
                *parte < MAX_CSV_CHUNKS
                    && texto.len() <= MAX_CSV_BYTES.min(MAX_CSV_CHUNK_CHARS * 4)
                    && texto.expose().chars().count() <= MAX_CSV_CHUNK_CHARS
                    // Una parte vacía solo puede cerrar un archivo vacío (parte 0 y última).
                    && (!texto.is_empty() || (*parte == 0 && *ultima))
                    && frase.as_ref().is_none_or(|f| {
                        *ultima && !f.is_empty() && f.len() <= MAX_PASSPHRASE_BYTES
                    })
            }
            Self::VaultIdle { minutos } => (IDLE_MIN_MINUTES..=IDLE_MAX_MINUTES).contains(minutos),
            Self::EngineClearPasswords { confirmado } => *confirmado,
            Self::SiteResume { host } | Self::SiteNight { host } => {
                !host.is_empty() && host.len() <= MAX_HOST_CHARS
            }
            Self::ContextCreate { nombre }
            | Self::ContextRename { nombre, .. }
            | Self::PersonaRename { nombre } => {
                !nombre.trim().is_empty() && nombre.chars().count() <= MAX_PROFILE_NAME_CHARS
            }
            _ => true,
        }
    }
}

/// Interpreta un mensaje que llegó desde `page`. `None` si el JSON no encaja con ningún
/// mensaje (campo de más, de menos, tipo o dato errado), si se pasa de un límite o si esa
/// página no puede enviarlo.
pub fn parse(json: &str, page: InternalPage) -> Option<PageMessage> {
    // Se lee directo al mensaje, sin pasar por un `Value`. Ojo: el `enum` lleva la etiqueta
    // dentro (`tag = "tipo"`), así que `serde` guarda el contenido en una estructura
    // intermedia antes de armar la variante, y esa copia no se borra desde aquí. Lo que sí
    // se hace es no copiar el texto de más: el JSON entrante se suelta en un búfer que se
    // borra (`tn-app`) y la página no manda la clave maestra por tecla (G11-02).
    let message: PageMessage = serde_json::from_str(json).ok()?;
    // serde no aplica `deny_unknown_fields` a las variantes sin datos: se revisa a mano que
    // el objeto solo traiga `tipo` (esas variantes no llevan secretos, pasar por `Value` es
    // seguro).
    if message.is_dataless() {
        let value: serde_json::Value = serde_json::from_str(json).ok()?;
        if value.as_object()?.len() != 1 {
            return None;
        }
    }
    (message.allowed_from(page) && message.within_limits()).then_some(message)
}

/// Fila del historial enviada a la página.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryRow {
    /// Identificador.
    pub id: i64,
    /// Dirección visitada.
    pub url: String,
    /// Título de la página.
    pub titulo: String,
    /// Momento de la visita, en milisegundos UTC.
    pub fecha: i64,
}

/// Miga de la ruta de carpetas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FolderCrumb {
    /// Identificador de la carpeta.
    pub id: i64,
    /// Título de la carpeta.
    pub titulo: String,
}

/// Carpeta en la lista de destinos de "Mover a", con su nivel de anidado (1 directo en la
/// raíz).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FolderOption {
    /// Identificador.
    pub id: i64,
    /// Título.
    pub titulo: String,
    /// Nivel de anidado.
    pub nivel: u32,
    /// Elementos directos que contiene.
    pub cantidad: u32,
}

/// Enlace encontrado al buscar, con la carpeta donde está.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundBookmark {
    /// Identificador.
    pub id: i64,
    /// Título.
    pub titulo: String,
    /// Dirección.
    pub url: String,
    /// Carpeta que lo contiene (`None`: la raíz).
    pub carpeta: Option<i64>,
}

/// Fila de marcadores: carpeta o enlace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BookmarkRow {
    /// Identificador.
    pub id: i64,
    /// `true` si es carpeta.
    pub carpeta: bool,
    /// Título.
    pub titulo: String,
    /// Dirección (solo enlaces).
    pub url: Option<String>,
}

/// Sitio frecuente enviado a la nueva pestaña.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HomeSite {
    /// Dirección (solo `http` o `https`).
    pub url: String,
    /// Título de la página; vacío si no se guardó.
    pub titulo: String,
}

/// Persona del equipo, para la lista de los ajustes. Sin la clave ni su hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonaRow {
    /// Nombre de la persona.
    pub nombre: String,
    /// Color `#RRGGBB`.
    pub color: String,
    /// ¿Es la persona que tiene abierto el navegador?
    pub activa: bool,
    /// ¿Tiene clave? Solo el hecho, nunca la clave.
    pub clave: bool,
}

/// Contexto de la persona activa, para la lista de los ajustes y la de «¿Qué perfil quiere
/// abrir?».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContextRow {
    /// Número del contexto.
    pub id: u32,
    /// Nombre del contexto.
    pub nombre: String,
    /// Color `#RRGGBB`.
    pub color: String,
    /// ¿Es el contexto principal? No se puede borrar.
    pub principal: bool,
}

/// Todo lo que muestra la página de ajustes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingsState {
    /// Tema elegido.
    pub tema: ThemeChoice,
    /// SmartScreen activado.
    pub smartscreen: bool,
    /// Actualización automática encendida (1.16.0).
    pub actualizaciones: bool,
    /// ¿Esta copia puede actualizarse sola? Falso en la portátil (sin instalador).
    pub actualizaciones_posibles: bool,
    /// ¿La persona ya respondió el consentimiento?
    pub consentimiento: bool,
    /// Sitios con el escudo en pausa de la persona activa, en orden alfabético.
    pub sitios_en_pausa: Vec<String>,
    /// Páginas en modo nocturno.
    pub noche: bool,
    /// Barra de marcadores a la vista.
    pub barra_marcadores: bool,
    /// Sitios que se ven como son aunque `noche` esté encendido, en orden alfabético.
    pub sitios_claros: Vec<String>,
    /// Pestañas que conservan su vista web.
    pub pestanas: u32,
    /// Segundos en segundo plano antes de suspender una pestaña.
    pub suspender: u64,
    /// Segundos en segundo plano antes de liberar la vista de una pestaña.
    pub descartar: u64,
    /// Personas del equipo.
    pub personas: Vec<PersonaRow>,
    /// Contextos de la persona activa.
    pub contextos: Vec<ContextRow>,
    /// El archivo de personas es de una versión más nueva: no se puede cambiar.
    pub solo_lectura: bool,
    /// Versión del programa.
    pub version: String,
    /// Versión del motor WebView2, si se pudo leer.
    pub motor: Option<String>,
    /// ¿TECNO NAV es el navegador predeterminado de Windows? `None` si no se pudo saber.
    pub predeterminado: Option<bool>,
    /// Carpeta donde se guardan las descargas (para mostrarla; no se usa como dirección).
    pub descargas_carpeta: String,
    /// ¿Se pregunta dónde guardar cada archivo?
    pub descargas_preguntar: bool,
    /// Ajustes › Desarrollo.
    pub desarrollo: DevState,
}

/// Opciones de desarrollo (banderas del motor) para la página de ajustes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct DevState {
    /// Sitios `http` de la red tratados como seguros.
    pub sitios: Vec<String>,
    /// Sitios `http` de la red abiertos en una pestaña que todavía no están en la lista.
    pub sugeridos: Vec<String>,
    /// Aceptar certificados no válidos en `localhost`.
    pub localhost: bool,
    /// Funciones web experimentales.
    pub experimentales: bool,
    /// Cámara y micrófono de prueba.
    pub camara_prueba: bool,
    /// Lo guardado difiere de lo que usa el motor: hace falta reiniciar.
    pub reiniciar: bool,
    /// Esta ventana puede reiniciar TECNO NAV (la principal; la de otro perfil, no).
    pub puede_reiniciar: bool,
}

/// Resultado de una descarga guardada en la lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DownloadOutcome {
    /// Terminó bien.
    #[serde(rename = "lista")]
    Done,
    /// La persona la canceló.
    #[serde(rename = "cancelada")]
    Cancelled,
    /// Falló.
    #[serde(rename = "fallida")]
    Failed,
}

/// Fila de las descargas enviada a la página.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DownloadRow {
    /// Identificador.
    pub id: i64,
    /// Nombre del archivo.
    pub archivo: String,
    /// Tipo de archivo, para su icono (`pdf`); vacío si no se conoce.
    pub tipo: String,
    /// Sitio de donde viene (nombre del sitio).
    pub sitio: String,
    /// Tamaño, en bytes.
    pub bytes: u64,
    /// Cómo terminó.
    pub estado: DownloadOutcome,
    /// Momento de la descarga, en milisegundos UTC.
    pub fecha: i64,
    /// ¿El archivo sigue en su carpeta?
    pub existe: bool,
}

/// Icono de Windows de un tipo de archivo, para dibujarlo en un `canvas`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileTypeIcon {
    /// Tipo de archivo, como en [`DownloadRow::tipo`].
    pub tipo: String,
    /// Lado del cuadrado, en píxeles.
    pub lado: u32,
    /// Píxeles RGBA, de arriba abajo, en base64.
    pub datos: String,
}

/// Permiso de un sitio ya respondido, para la lista de los ajustes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PermissionRow {
    /// Origen del sitio.
    pub origen: String,
    /// Código corto (`camara`, `microfono`, `ubicacion`, `avisos`, `portapapeles`, …).
    pub permiso: String,
    /// Nombre del permiso, en español.
    pub nombre: String,
    /// ¿Se permitió (`true`) o se bloqueó (`false`)?
    pub permitido: bool,
}

/// Un permiso que se puede fijar por sitio, para el desglose de los ajustes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PermissionKindRow {
    /// Código corto (`camara`, `ubicacion`, …).
    pub permiso: String,
    /// Nombre corto, en español.
    pub nombre: String,
    /// Qué le deja hacer al sitio, en español claro.
    pub detalle: String,
}

/// Perfil de otro navegador del que se puede importar. Nunca lleva la ruta de la carpeta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportSourceRow {
    /// Navegador de origen («Brave» o «Chrome»).
    pub navegador: String,
    /// Nombre visible del perfil.
    pub perfil: String,
    /// ¿Tiene marcadores?
    pub marcadores: bool,
    /// ¿Tiene historial?
    pub historial: bool,
}

/// Respuesta del navegador a una página.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "tipo")]
pub enum PageReply {
    /// Cifras y sitios de la nueva pestaña.
    #[serde(rename = "inicio")]
    Home {
        /// Anuncios y rastreadores bloqueados desde que se abrió el navegador.
        bloqueos: u64,
        /// Bloqueados desde el primer uso de esta persona (incluye los de la sesión).
        historico: u64,
        /// Datos que no se bajaron, estimados con el promedio medido por bloqueo.
        bytes_ahorrados: u64,
        /// Tiempo de carga ahorrado, estimado igual.
        segundos_ahorrados: u64,
        /// Pestañas dormidas ahora.
        en_reposo: u32,
        /// Sitios con más visitas, hasta [`HOME_SITES`].
        sitios: Vec<HomeSite>,
        /// Nombre del perfil de esta ventana.
        perfil: String,
        /// Nombre del perfil principal.
        principal: String,
        /// ¿Esta ventana es del perfil principal?
        es_principal: bool,
        /// ¿Es una ventana privada? La nueva pestaña dice que nada de aquí se guarda.
        privada: bool,
        /// ¿Es la ventana privada con Tor? La nueva pestaña dice además que el sitio no ve la IP.
        tor: bool,
    },
    /// Una página del historial.
    #[serde(rename = "historial")]
    History {
        /// Texto buscado.
        texto: String,
        /// Desplazamiento pedido.
        desde: u32,
        /// Filas.
        entradas: Vec<HistoryRow>,
        /// ¿Hay más filas después?
        mas: bool,
    },
    /// Una página de las descargas guardadas.
    #[serde(rename = "descargas")]
    Downloads {
        /// Texto buscado.
        texto: String,
        /// Desplazamiento pedido.
        desde: u32,
        /// ¿Hay más filas después?
        mas: bool,
        /// Filas.
        entradas: Vec<DownloadRow>,
    },
    /// Iconos de Windows de los tipos de archivo que se ven en la lista de descargas.
    #[serde(rename = "iconos")]
    FileIcons {
        /// Uno por tipo.
        iconos: Vec<FileTypeIcon>,
    },
    /// Permisos de sitios que la persona ya respondió.
    #[serde(rename = "permisos")]
    Permissions {
        /// Filas, una por sitio y permiso respondido.
        entradas: Vec<PermissionRow>,
        /// Todos los permisos que se pueden fijar por sitio, en el orden en que se muestran. Los
        /// que un sitio no tiene en `entradas` están en «Preguntar».
        clases: Vec<PermissionKindRow>,
    },
    /// Contenido de una carpeta de marcadores.
    #[serde(rename = "marcadores")]
    Bookmarks {
        /// Carpeta mostrada (`None`: la raíz).
        carpeta: Option<i64>,
        /// Ruta desde la raíz hasta la carpeta.
        ruta: Vec<FolderCrumb>,
        /// Contenido.
        items: Vec<BookmarkRow>,
        /// Todas las carpetas, en orden de árbol, para "Mover a".
        carpetas: Vec<FolderOption>,
        /// Elementos directos de la raíz (la barra de marcadores).
        raiz: u32,
        /// Enlaces guardados en total.
        enlaces: u32,
    },
    /// Resultado de una búsqueda en los marcadores.
    #[serde(rename = "marcadores-encontrados")]
    BookmarksFound {
        /// Lo buscado.
        texto: String,
        /// Enlaces encontrados, como máximo [`MAX_BOOKMARK_RESULTS`].
        items: Vec<FoundBookmark>,
    },
    /// Estado completo de los ajustes.
    #[serde(rename = "ajustes")]
    Settings(Box<SettingsState>),
    /// Perfiles de Brave y Chrome que se pueden importar, en el orden de sus índices.
    #[serde(rename = "importar-fuentes")]
    ImportSources {
        /// Fuentes detectadas.
        fuentes: Vec<ImportSourceRow>,
    },
    /// Terminó una importación. Las cifras son lo que quedó guardado.
    #[serde(rename = "importado")]
    Imported {
        /// Marcadores nuevos.
        marcadores: u32,
        /// Direcciones del historial (nuevas o unidas con las que ya había).
        historial: u32,
        /// Visitas nuevas.
        visitas: u32,
        /// Elementos descartados por no ser páginas web válidas o repetirse.
        omitidos: u32,
    },
    /// Estado de la bóveda de la persona activa.
    #[serde(rename = "boveda-estado")]
    VaultStatus {
        /// Sin bóveda, bloqueada o abierta.
        estado: VaultState,
        /// Segundos que faltan para poder intentar de nuevo tras demasiados intentos (0: ya
        /// se puede).
        espera_s: u32,
        /// Plazo de inactividad, en minutos.
        plazo_min: u32,
        /// ¿Se ofrece guardar al iniciar sesión?
        ofrecer: bool,
        /// ¿Se sugieren cuentas al hacer clic en un campo de acceso?
        sugerir: bool,
        /// ¿Se usan las passkeys de la bóveda en las páginas?
        passkeys: bool,
        /// ¿La persona puso un PIN?
        pin_puesto: bool,
        /// ¿Se puede usar el PIN ahora? Solo si ya se abrió con la clave maestra desde que
        /// arrancó el programa.
        pin_listo: bool,
    },
    /// Lista de resúmenes, sin contraseñas.
    #[serde(rename = "boveda-lista")]
    VaultList {
        /// Elementos.
        items: Vec<VaultSummary>,
    },
    /// Un elemento sin su contraseña.
    #[serde(rename = "boveda-elemento")]
    VaultItem(VaultItemView),
    /// Contraseña revelada, solo tras reautenticar. La página la muestra y la borra de su
    /// variable al ocultarla.
    #[serde(rename = "boveda-contrasena")]
    VaultRevealed {
        /// Identificador del elemento.
        id: u64,
        /// Contraseña.
        contrasena: SecretText,
    },
    /// Hoja de recuperación: se muestra una sola vez.
    #[serde(rename = "boveda-hoja")]
    VaultRecoverySheet {
        /// Código de la hoja, en grupos legibles.
        hoja: SecretText,
    },
    /// Terminó una importación de CSV.
    #[serde(rename = "boveda-importado")]
    VaultImported {
        /// Elementos nuevos guardados, con sus passkeys.
        nuevas: u32,
        /// Repetidas (mismo sitio y usuario) que no se guardaron.
        repetidas: u32,
        /// Filas omitidas, por motivo.
        omitidas: Vec<VaultSkipCount>,
        /// Cuántas de las nuevas son passkeys.
        passkeys: u32,
        /// De qué sitios son, primero las que no van con su acceso.
        sitios: Vec<VaultPasskeySite>,
    },
    /// CSV exportado, sin protección. La página lo ofrece como descarga y avisa.
    #[serde(rename = "boveda-exportado")]
    VaultExported {
        /// Contenido del CSV.
        csv: SecretText,
        /// Filas exportadas.
        filas: u32,
        /// ¿Alguna celda empieza como fórmula de hoja de cálculo? Título, usuario y notas ya
        /// salen con un apóstrofo delante; una contraseña así sale tal cual.
        formulas: bool,
    },
    /// Código TOTP actual.
    #[serde(rename = "boveda-totp")]
    VaultTotpCode {
        /// Identificador del elemento.
        id: u64,
        /// Código.
        codigo: SecretText,
        /// Segundos que le quedan.
        restantes: u32,
        /// Duración total del código, en segundos.
        periodo: u32,
    },
    /// Algo se copió al portapapeles.
    #[serde(rename = "boveda-copiado")]
    VaultCopied {
        /// Qué se copió.
        campo: CopyField,
        /// Segundos tras los cuales el portapapeles se vacía solo (0: no se vacía).
        limpia_en_s: u32,
    },
    /// Contraseña generada.
    #[serde(rename = "boveda-generada")]
    VaultGenerated {
        /// Contraseña.
        contrasena: SecretText,
        /// Entropía estimada, en bits (redondeada hacia abajo).
        bits: u32,
    },
    /// Fortaleza estimada de una contraseña.
    #[serde(rename = "boveda-fortaleza")]
    VaultStrength {
        /// Entropía estimada, en bits (redondeada hacia abajo).
        bits: u32,
        /// Nivel.
        nivel: VaultStrengthLevel,
    },
    /// Falló una acción de la bóveda. El texto es fijo (ver [`PageReply::vault_error`]).
    #[serde(rename = "boveda-error")]
    VaultError {
        /// Motivo, para que la página decida qué hacer.
        codigo: VaultErrorCode,
        /// Texto para la persona.
        mensaje: String,
        /// Segundos de espera, solo con [`VaultErrorCode::Wait`].
        espera_s: Option<u32>,
    },
    /// Perfiles de la persona activa, para «¿Qué perfil quiere abrir?».
    #[serde(rename = "perfiles")]
    Profiles {
        /// Un renglón por perfil, en el orden de la lista.
        contextos: Vec<ContextRow>,
    },
    /// La acción pedida se hizo.
    #[serde(rename = "listo")]
    Done,
    /// La acción pedida falló.
    #[serde(rename = "error")]
    Failed {
        /// Texto para la persona, sin direcciones ni títulos.
        mensaje: String,
    },
}

impl PageReply {
    /// Error de la bóveda con su texto fijo para la persona. `number` son los segundos de espera
    /// con [`VaultErrorCode::Wait`] y los intentos que quedan con [`VaultErrorCode::WrongPin`].
    pub fn vault_error(code: VaultErrorCode, number: Option<u32>) -> Self {
        Self::VaultError {
            codigo: code,
            mensaje: code.message(number),
            espera_s: number.filter(|_| code == VaultErrorCode::Wait),
        }
    }

    /// JSON listo para `PostWebMessageAsJson`.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self)
            .unwrap_or_else(|_| String::from("{\"tipo\":\"error\",\"mensaje\":\"Error interno\"}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::INTERNAL_ORIGIN;
    use InternalPage as P;
    use PageMessage as M;

    #[test]
    fn page_of_is_exact() {
        assert_eq!(page_of(NEW_TAB_URL), Some(P::NewTab));
        assert_eq!(page_of(WARNING_URL), Some(P::Warning));
        assert_eq!(page_of(&format!("{HISTORY_URL}?q=1#a")), Some(P::History));
        assert_eq!(page_of(BOOKMARKS_URL), Some(P::Bookmarks));
        assert_eq!(page_of(&format!("{CONSENT_URL}#x")), Some(P::Consent));
        for bad in [
            "https://interno.tecnonav.example/historial.html.evil",
            "https://interno.tecnonav.example/otra.html",
            "http://interno.tecnonav.example/historial.html",
            "https://example.com/historial.html",
            "",
        ] {
            assert_eq!(page_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn addresses_match_host_and_file() {
        assert_eq!(HISTORY_URL, format!("{INTERNAL_ORIGIN}/historial.html"));
        assert_eq!(BOOKMARKS_URL, format!("{INTERNAL_ORIGIN}/marcadores.html"));
        assert_eq!(
            CONSENT_URL,
            format!("{INTERNAL_ORIGIN}/consentimiento.html")
        );
    }

    #[test]
    fn accepts_every_valid_message_from_its_page() {
        let cases: Vec<(&str, P, PageMessage)> = vec![
            (r#"{"tipo":"aviso-volver"}"#, P::Warning, M::WarningGoBack),
            (
                r#"{"tipo":"aviso-continuar"}"#,
                P::Warning,
                M::WarningProceed,
            ),
            (
                r#"{"tipo":"consentimiento","version":2,"smartscreen":true,"actualizaciones":true}"#,
                P::Consent,
                M::Consent {
                    version: 2,
                    smartscreen: true,
                    actualizaciones: true,
                },
            ),
            (
                r#"{"tipo":"historial-pedir","texto":"rust","desde":100}"#,
                P::History,
                M::HistoryQuery {
                    texto: "rust".into(),
                    desde: 100,
                },
            ),
            (
                r#"{"tipo":"historial-borrar","ids":[1,2,3]}"#,
                P::History,
                M::HistoryDelete { ids: vec![1, 2, 3] },
            ),
            (
                r#"{"tipo":"datos-borrar","rango":"semana","historial":true,"cache":true,"cookies":false}"#,
                P::History,
                M::DataClear {
                    rango: ClearRange::Week,
                    historial: true,
                    cache: true,
                    cookies: false,
                },
            ),
            (
                r#"{"tipo":"marcadores-pedir","carpeta":null}"#,
                P::Bookmarks,
                M::BookmarksQuery { carpeta: None },
            ),
            (
                r#"{"tipo":"marcadores-pedir","carpeta":7}"#,
                P::Bookmarks,
                M::BookmarksQuery { carpeta: Some(7) },
            ),
            (
                r#"{"tipo":"marcador-renombrar","id":4,"titulo":"Hola"}"#,
                P::Bookmarks,
                M::BookmarkRename {
                    id: 4,
                    titulo: "Hola".into(),
                },
            ),
            (
                r#"{"tipo":"marcador-borrar","id":4}"#,
                P::Bookmarks,
                M::BookmarkDelete { id: 4 },
            ),
            (
                r#"{"tipo":"carpeta-crear","padre":null,"titulo":"Trabajo"}"#,
                P::Bookmarks,
                M::FolderCreate {
                    padre: None,
                    titulo: "Trabajo".into(),
                },
            ),
        ];
        for (json, page, expected) in cases {
            assert_eq!(parse(json, page), Some(expected), "{json}");
        }
    }

    #[test]
    fn settings_page_is_exact_and_matches_its_file() {
        assert_eq!(page_of(SETTINGS_URL), Some(P::Settings));
        // Su nombre para la persona, de ida y vuelta.
        for (name, url, open) in ALIASES {
            assert_eq!(alias_of(url).unwrap(), format!("tecnonav://{name}"));
            assert_eq!(alias_of(&format!("{url}#x")), alias_of(url));
            let back = page_of_alias(&format!("tecnonav://{name}"));
            assert_eq!(back, Some(if open { url } else { NEW_TAB_URL }));
        }
        assert_eq!(page_of_alias(" TecnoNav:Ajustes/ "), Some(SETTINGS_URL));
        assert_eq!(page_of_alias("tecnonav://contraseñas"), Some(PASSWORDS_URL));
        assert_eq!(page_of_alias("tecnonav://otra"), Some(NEW_TAB_URL));
        for other in ["tecnonav", "tecnonav.com", "https://tecnonav://ajustes", ""] {
            assert_eq!(page_of_alias(other), None, "{other}");
        }
        assert_eq!(alias_of("https://ejemplo.com/ajustes.html"), None);
        assert_eq!(
            page_of(&format!("{SETTINGS_URL}#memoria")),
            Some(P::Settings)
        );
        assert_eq!(page_of(&format!("{SETTINGS_URL}.evil")), None);
        assert_eq!(SETTINGS_URL, format!("{INTERNAL_ORIGIN}/ajustes.html"));
    }

    #[test]
    fn accepts_every_settings_message_from_the_settings_page() {
        let cases: Vec<(&str, PageMessage)> = vec![
            (r#"{"tipo":"ajustes-pedir"}"#, M::SettingsQuery),
            (
                r#"{"tipo":"ajuste-tema","tema":"sistema"}"#,
                M::SettingTheme {
                    tema: ThemeChoice::System,
                },
            ),
            (
                r#"{"tipo":"ajuste-tema","tema":"claro"}"#,
                M::SettingTheme {
                    tema: ThemeChoice::Light,
                },
            ),
            (
                r#"{"tipo":"ajuste-tema","tema":"nocturno"}"#,
                M::SettingTheme {
                    tema: ThemeChoice::Dark,
                },
            ),
            (
                r#"{"tipo":"ajuste-privacidad","smartscreen":true,"actualizaciones":true}"#,
                M::SettingPrivacy {
                    smartscreen: true,
                    actualizaciones: true,
                },
            ),
            (
                r#"{"tipo":"ajuste-memoria","pestanas":6,"suspender":600,"descartar":1800}"#,
                M::SettingMemory {
                    pestanas: 6,
                    suspender: 600,
                    descartar: 1800,
                },
            ),
            (
                r#"{"tipo":"ajuste-noche","activo":true}"#,
                M::SettingNight { activo: true },
            ),
            (
                r#"{"tipo":"ajuste-barra-marcadores","activo":false}"#,
                M::SettingBookmarksBar { activo: false },
            ),
            (
                r#"{"tipo":"sitio-noche","host":"noticias.example"}"#,
                M::SiteNight {
                    host: "noticias.example".into(),
                },
            ),
            (
                r#"{"tipo":"sitio-reanudar","host":"noticias.example"}"#,
                M::SiteResume {
                    host: "noticias.example".into(),
                },
            ),
            (
                r#"{"tipo":"contexto-crear","nombre":"Trabajo"}"#,
                M::ContextCreate {
                    nombre: "Trabajo".into(),
                },
            ),
            (
                r#"{"tipo":"contexto-renombrar","id":2,"nombre":"Casa"}"#,
                M::ContextRename {
                    id: 2,
                    nombre: "Casa".into(),
                },
            ),
            (
                r#"{"tipo":"contexto-borrar","id":2}"#,
                M::ContextDelete { id: 2 },
            ),
            (
                r#"{"tipo":"persona-renombrar","nombre":"Ana"}"#,
                M::PersonaRename {
                    nombre: "Ana".into(),
                },
            ),
        ];
        for (json, expected) in cases {
            assert_eq!(parse(json, P::Settings), Some(expected), "{json}");
        }
    }

    #[test]
    fn rejects_bad_settings_messages() {
        let bad = [
            // Campo de más, también en la variante sin datos.
            r#"{"tipo":"ajustes-pedir","x":1}"#,
            r#"{"tipo":"ajuste-tema","tema":"claro","x":1}"#,
            r#"{"tipo":"contexto-borrar","id":2,"extra":true}"#,
            // Campo de menos.
            r#"{"tipo":"ajuste-tema"}"#,
            r#"{"tipo":"ajuste-privacidad"}"#,
            // Los campos de reportes y estadísticas ya no existen.
            r#"{"tipo":"ajuste-privacidad","smartscreen":true,"actualizaciones":true,"fallos":false,"estadisticas":false}"#,
            r#"{"tipo":"ajuste-memoria","pestanas":6,"suspender":600}"#,
            r#"{"tipo":"sitio-reanudar"}"#,
            r#"{"tipo":"contexto-renombrar","id":2}"#,
            r#"{"tipo":"persona-renombrar"}"#,
            // Tipo de dato errado.
            r#"{"tipo":"ajuste-tema","tema":"rojo"}"#,
            r#"{"tipo":"ajuste-tema","tema":1}"#,
            r#"{"tipo":"ajuste-privacidad","smartscreen":"si"}"#,
            r#"{"tipo":"ajuste-memoria","pestanas":-1,"suspender":600,"descartar":1800}"#,
            r#"{"tipo":"contexto-borrar","id":"2"}"#,
            r#"{"tipo":"contexto-borrar","id":-1}"#,
            r#"{"tipo":"sitio-reanudar","host":5}"#,
        ];
        for json in bad {
            assert_eq!(parse(json, P::Settings), None, "{json}");
        }
    }

    #[test]
    fn enforces_settings_limits() {
        let memory = |tabs: u32, suspend: u32, discard: u32| {
            format!(
                r#"{{"tipo":"ajuste-memoria","pestanas":{tabs},"suspender":{suspend},"descartar":{discard}}}"#
            )
        };
        assert!(parse(&memory(1, 5, 5), P::Settings).is_some());
        assert!(parse(&memory(200, 86_400, 86_400), P::Settings).is_some());
        assert!(parse(&memory(0, 600, 1800), P::Settings).is_none());
        assert!(parse(&memory(201, 600, 1800), P::Settings).is_none());
        assert!(parse(&memory(6, 4, 1800), P::Settings).is_none());
        assert!(parse(&memory(6, 600, 86_401), P::Settings).is_none());
        // Liberar la vista antes de suspenderla no tiene sentido.
        assert!(parse(&memory(6, 600, 599), P::Settings).is_none());
        assert!(parse(&memory(6, 600, 600), P::Settings).is_some());

        let site = |h: &str| format!(r#"{{"tipo":"sitio-reanudar","host":"{h}"}}"#);
        assert!(parse(&site(""), P::Settings).is_none());
        assert!(parse(&site("a"), P::Settings).is_some());
        assert!(parse(&site(&"a".repeat(MAX_HOST_CHARS)), P::Settings).is_some());
        assert!(parse(&site(&"a".repeat(MAX_HOST_CHARS + 1)), P::Settings).is_none());

        let name_message = |kind: usize, n: &str| match kind {
            0 => format!(r#"{{"tipo":"contexto-crear","nombre":"{n}"}}"#),
            1 => format!(r#"{{"tipo":"contexto-renombrar","id":2,"nombre":"{n}"}}"#),
            _ => format!(r#"{{"tipo":"persona-renombrar","nombre":"{n}"}}"#),
        };
        for kind in 0..3 {
            let ok = |n: &str| parse(&name_message(kind, n), P::Settings).is_some();
            assert!(!ok(""));
            assert!(!ok("   "));
            assert!(ok("Trabajo"));
            assert!(ok(&"ñ".repeat(MAX_PROFILE_NAME_CHARS)));
            assert!(!ok(&"ñ".repeat(MAX_PROFILE_NAME_CHARS + 1)));
        }
    }

    #[test]
    fn settings_messages_only_come_from_the_settings_page() {
        let messages = [
            r#"{"tipo":"ajustes-pedir"}"#,
            r#"{"tipo":"ajuste-tema","tema":"claro"}"#,
            r#"{"tipo":"ajuste-privacidad","smartscreen":true,"actualizaciones":true}"#,
            r#"{"tipo":"ajuste-memoria","pestanas":6,"suspender":600,"descartar":1800}"#,
            r#"{"tipo":"sitio-reanudar","host":"a.example"}"#,
            r#"{"tipo":"contexto-crear","nombre":"Trabajo"}"#,
            r#"{"tipo":"contexto-renombrar","id":2,"nombre":"Casa"}"#,
            r#"{"tipo":"contexto-borrar","id":2}"#,
            r#"{"tipo":"persona-renombrar","nombre":"Ana"}"#,
        ];
        for json in messages {
            for page in [P::NewTab, P::Warning, P::History, P::Bookmarks, P::Consent] {
                assert_eq!(parse(json, page), None, "{json} desde {page:?}");
            }
            assert!(parse(json, P::Settings).is_some(), "{json}");
        }
        // Y la página de ajustes no puede enviar lo de las demás.
        for json in [
            r#"{"tipo":"datos-borrar","rango":"todo","historial":true,"cache":false,"cookies":false}"#,
            r#"{"tipo":"marcador-borrar","id":1}"#,
            r#"{"tipo":"aviso-continuar"}"#,
            r#"{"tipo":"consentimiento","version":2,"smartscreen":true,"actualizaciones":true}"#,
        ] {
            assert_eq!(parse(json, P::Settings), None, "{json}");
        }
    }

    #[test]
    fn settings_reply_serializes_as_expected() {
        let state = SettingsState {
            tema: ThemeChoice::Dark,
            smartscreen: true,
            actualizaciones: true,
            actualizaciones_posibles: true,
            consentimiento: true,
            sitios_en_pausa: vec!["a.example".into()],
            noche: true,
            barra_marcadores: true,
            sitios_claros: vec!["b.example".into()],
            pestanas: 6,
            suspender: 600,
            descartar: 1800,
            personas: vec![PersonaRow {
                nombre: "Ana".into(),
                color: "#59C7CF".into(),
                activa: true,
                clave: false,
            }],
            contextos: vec![ContextRow {
                id: 1,
                nombre: "Principal".into(),
                color: "#59C7CF".into(),
                principal: true,
            }],
            solo_lectura: false,
            version: "0.1.0".into(),
            motor: None,
            predeterminado: Some(false),
            descargas_carpeta: "Descargas".into(),
            descargas_preguntar: false,
            desarrollo: DevState {
                sitios: vec!["http://10.0.0.5".into()],
                sugeridos: vec!["http://central".into()],
                localhost: true,
                experimentales: false,
                camara_prueba: false,
                reiniciar: true,
                puede_reiniciar: true,
            },
        };
        assert_eq!(
            PageReply::Settings(Box::new(state)).to_json(),
            r##"{"tipo":"ajustes","tema":"nocturno","smartscreen":true,"actualizaciones":true,"actualizaciones_posibles":true,"consentimiento":true,"sitios_en_pausa":["a.example"],"noche":true,"barra_marcadores":true,"sitios_claros":["b.example"],"pestanas":6,"suspender":600,"descartar":1800,"personas":[{"nombre":"Ana","color":"#59C7CF","activa":true,"clave":false}],"contextos":[{"id":1,"nombre":"Principal","color":"#59C7CF","principal":true}],"solo_lectura":false,"version":"0.1.0","motor":null,"predeterminado":false,"descargas_carpeta":"Descargas","descargas_preguntar":false,"desarrollo":{"sitios":["http://10.0.0.5"],"sugeridos":["http://central"],"localhost":true,"experimentales":false,"camara_prueba":false,"reiniciar":true,"puede_reiniciar":true}}"##
        );
    }

    #[test]
    fn profile_messages_are_strict_and_only_for_the_profiles_page() {
        assert_eq!(page_of(PROFILES_URL), Some(P::Profiles));
        assert_eq!(
            alias_of(PROFILES_URL).as_deref(),
            Some("tecnonav://perfiles")
        );
        assert_eq!(page_of_alias("tecnonav://perfiles"), Some(PROFILES_URL));
        let ok = [
            r#"{"tipo":"perfiles-pedir"}"#,
            r#"{"tipo":"perfil-abrir","id":2}"#,
        ];
        for json in ok {
            assert!(parse(json, P::Profiles).is_some(), "{json}");
            for page in [
                P::NewTab,
                P::Settings,
                P::History,
                P::Consent,
                P::Help,
                P::Passwords,
            ] {
                assert_eq!(parse(json, page), None, "{json} desde {page:?}");
            }
        }
        for bad in [
            r#"{"tipo":"perfiles-pedir","todos":true}"#,
            r#"{"tipo":"perfil-abrir"}"#,
            r#"{"tipo":"perfil-abrir","id":-1}"#,
            r#"{"tipo":"perfil-abrir","id":"2"}"#,
            r#"{"tipo":"perfil-abrir","id":2,"persona":"otra"}"#,
            r#"{"tipo":"contexto-borrar","id":2}"#,
        ] {
            assert_eq!(parse(bad, P::Profiles), None, "{bad}");
        }
        let reply = PageReply::Profiles {
            contextos: vec![ContextRow {
                id: 1,
                nombre: "Principal".into(),
                color: "#59C7CF".into(),
                principal: true,
            }],
        };
        assert_eq!(
            reply.to_json(),
            r##"{"tipo":"perfiles","contextos":[{"id":1,"nombre":"Principal","color":"#59C7CF","principal":true}]}"##
        );
    }

    #[test]
    fn dev_messages_are_strict_and_only_for_settings() {
        let ok = [
            r#"{"tipo":"ajuste-desarrollo","localhost":true,"experimentales":false,"camara_prueba":false}"#,
            r#"{"tipo":"desarrollo-sitio-agregar","sitio":"192.168.1.20:8080"}"#,
            r#"{"tipo":"desarrollo-sitio-quitar","sitio":"http://192.168.1.20:8080"}"#,
            r#"{"tipo":"desarrollo-reiniciar"}"#,
        ];
        for json in ok {
            assert!(parse(json, P::Settings).is_some(), "{json}");
            for page in [
                P::NewTab,
                P::History,
                P::Downloads,
                P::Consent,
                P::Help,
                P::Passwords,
            ] {
                assert_eq!(parse(json, page), None, "{json} desde {page:?}");
            }
        }
        for bad in [
            r#"{"tipo":"ajuste-desarrollo","localhost":true}"#,
            r#"{"tipo":"ajuste-desarrollo","localhost":1,"experimentales":false,"camara_prueba":false}"#,
            r#"{"tipo":"ajuste-desarrollo","localhost":true,"experimentales":false,"camara_prueba":false,"web_insegura":true}"#,
            r#"{"tipo":"desarrollo-sitio-agregar","sitio":""}"#,
            r#"{"tipo":"desarrollo-sitio-agregar","sitio":"   "}"#,
            r#"{"tipo":"desarrollo-sitio-agregar"}"#,
            r#"{"tipo":"desarrollo-sitio-quitar","sitio":7}"#,
            r#"{"tipo":"desarrollo-bandera","nombre":"disable-web-security"}"#,
        ] {
            assert_eq!(parse(bad, P::Settings), None, "{bad}");
        }
        let site = |n: usize| {
            format!(
                r#"{{"tipo":"desarrollo-sitio-agregar","sitio":"{}"}}"#,
                "a".repeat(n)
            )
        };
        assert!(parse(&site(MAX_DEV_SITE_CHARS), P::Settings).is_some());
        assert!(parse(&site(MAX_DEV_SITE_CHARS + 1), P::Settings).is_none());
    }

    #[test]
    fn clear_range_names() {
        for (name, range) in [
            ("hora", ClearRange::Hour),
            ("dia", ClearRange::Day),
            ("semana", ClearRange::Week),
            ("todo", ClearRange::All),
        ] {
            let json = format!(
                r#"{{"tipo":"datos-borrar","rango":"{name}","historial":true,"cache":false,"cookies":false}}"#
            );
            assert_eq!(
                parse(&json, P::History),
                Some(M::DataClear {
                    rango: range,
                    historial: true,
                    cache: false,
                    cookies: false,
                })
            );
        }
        assert_eq!(
            parse(
                r#"{"tipo":"datos-borrar","rango":"mes","historial":true,"cache":false,"cookies":false}"#,
                P::History
            ),
            None
        );
        // Sin ninguna clase marcada no hay nada que borrar.
        assert_eq!(
            parse(
                r#"{"tipo":"datos-borrar","rango":"todo","historial":false,"cache":false,"cookies":false}"#,
                P::History
            ),
            None
        );
        // El mensaje viejo ya no existe.
        assert_eq!(
            parse(r#"{"tipo":"historial-vaciar","rango":"todo"}"#, P::History),
            None
        );
    }

    #[test]
    fn rejects_extra_and_missing_fields() {
        let bad = [
            // Campo de más, incluso en variantes sin datos.
            (r#"{"tipo":"aviso-volver","x":1}"#, P::Warning),
            (r#"{"tipo":"aviso-continuar","x":1}"#, P::Warning),
            (
                r#"{"tipo":"marcador-borrar","id":4,"extra":true}"#,
                P::Bookmarks,
            ),
            (
                r#"{"tipo":"historial-pedir","texto":"","desde":0,"x":1}"#,
                P::History,
            ),
            // Campo de menos.
            (r#"{"tipo":"historial-pedir","texto":""}"#, P::History),
            (r#"{"tipo":"marcador-borrar"}"#, P::Bookmarks),
            (r#"{"tipo":"consentimiento","version":1}"#, P::Consent),
            // Tipo desconocido o ausente, y formas que no son objeto.
            (r#"{"tipo":"otro"}"#, P::Warning),
            (r#"{}"#, P::Warning),
            (r#""aviso-volver""#, P::Warning),
            ("aviso-volver", P::Warning),
            ("", P::Warning),
            ("null", P::Warning),
            // Tipo de dato errado.
            (
                r#"{"tipo":"historial-pedir","texto":5,"desde":0}"#,
                P::History,
            ),
            (
                r#"{"tipo":"historial-pedir","texto":"","desde":-1}"#,
                P::History,
            ),
            (r#"{"tipo":"marcador-borrar","id":"4"}"#, P::Bookmarks),
            (r#"{"tipo":"historial-borrar","ids":["1"]}"#, P::History),
            (
                r#"{"tipo":"consentimiento","version":2,"smartscreen":"si"}"#,
                P::Consent,
            ),
        ];
        for (json, page) in bad {
            assert_eq!(parse(json, page), None, "{json}");
        }
    }

    #[test]
    fn enforces_limits() {
        let long_query = "a".repeat(MAX_QUERY_CHARS + 1);
        let ok_query = "ñ".repeat(MAX_QUERY_CHARS);
        let query =
            |t: &str, d: u32| format!(r#"{{"tipo":"historial-pedir","texto":"{t}","desde":{d}}}"#);
        assert!(parse(&query(&ok_query, 0), P::History).is_some());
        assert!(parse(&query(&long_query, 0), P::History).is_none());
        assert!(parse(&query("", 1_000_000), P::History).is_some());
        assert!(parse(&query("", 1_000_001), P::History).is_none());

        let ids = |n: usize| {
            let list: Vec<String> = (0..n).map(|i| i.to_string()).collect();
            format!(
                r#"{{"tipo":"historial-borrar","ids":[{}]}}"#,
                list.join(",")
            )
        };
        assert!(parse(&ids(0), P::History).is_none());
        assert!(parse(&ids(1), P::History).is_some());
        assert!(parse(&ids(MAX_IDS), P::History).is_some());
        assert!(parse(&ids(MAX_IDS + 1), P::History).is_none());

        let rename = |t: &str| format!(r#"{{"tipo":"marcador-renombrar","id":1,"titulo":"{t}"}}"#);
        assert!(parse(&rename(""), P::Bookmarks).is_none());
        assert!(parse(&rename("   "), P::Bookmarks).is_none());
        assert!(parse(&rename(&"t".repeat(MAX_TITLE_CHARS)), P::Bookmarks).is_some());
        assert!(parse(&rename(&"t".repeat(MAX_TITLE_CHARS + 1)), P::Bookmarks).is_none());
        let folder = r#"{"tipo":"carpeta-crear","padre":1,"titulo":" "}"#;
        assert!(parse(folder, P::Bookmarks).is_none());

        let consent = |v: u32| {
            format!(
                r#"{{"tipo":"consentimiento","version":{v},"smartscreen":false,"actualizaciones":true}}"#
            )
        };
        assert!(parse(&consent(CONSENT_VERSION), P::Consent).is_some());
        assert!(parse(&consent(CONSENT_VERSION + 1), P::Consent).is_none());
        assert!(parse(&consent(0), P::Consent).is_none());
    }

    #[test]
    fn rejects_messages_from_the_wrong_page() {
        let consent =
            r#"{"tipo":"consentimiento","version":2,"smartscreen":false,"actualizaciones":true}"#;
        let query = r#"{"tipo":"historial-pedir","texto":"","desde":0}"#;
        let mark = r#"{"tipo":"marcador-borrar","id":1}"#;
        let warn = r#"{"tipo":"aviso-volver"}"#;
        for page in [P::NewTab, P::Warning, P::History, P::Bookmarks] {
            if page != P::History {
                assert_eq!(parse(query, page), None, "{page:?}");
            }
            if page != P::Bookmarks {
                assert_eq!(parse(mark, page), None, "{page:?}");
            }
            assert_eq!(parse(consent, page), None, "{page:?}");
            if page != P::Warning {
                assert_eq!(parse(warn, page), None, "{page:?}");
            }
        }
        assert!(parse(query, P::History).is_some());
        assert!(parse(consent, P::Consent).is_some());
    }

    #[test]
    fn home_query_is_only_for_the_new_tab_and_carries_no_data() {
        let ok = r#"{"tipo":"inicio-pedir"}"#;
        assert_eq!(parse(ok, P::NewTab), Some(M::HomeQuery));
        // Campo de más: serde no lo rechaza en variantes sin datos, se revisa a mano.
        assert_eq!(parse(r#"{"tipo":"inicio-pedir","x":1}"#, P::NewTab), None);
        assert_eq!(
            parse(r#"{"tipo":"inicio-pedir","texto":""}"#, P::NewTab),
            None
        );
        // Formas que no son el objeto exacto.
        for bad in [r#""inicio-pedir""#, "inicio-pedir", "", "null", "{}"] {
            assert_eq!(parse(bad, P::NewTab), None, "{bad}");
        }
        // Página equivocada.
        for page in [P::Warning, P::History, P::Bookmarks, P::Consent] {
            assert_eq!(parse(ok, page), None, "{page:?}");
        }
        // La nueva pestaña no puede enviar nada más.
        for other in [
            r#"{"tipo":"aviso-volver"}"#,
            r#"{"tipo":"historial-pedir","texto":"","desde":0}"#,
            r#"{"tipo":"marcadores-pedir","carpeta":null}"#,
            r#"{"tipo":"consentimiento","version":2,"smartscreen":false,"actualizaciones":true}"#,
        ] {
            assert_eq!(parse(other, P::NewTab), None, "{other}");
        }
    }

    #[test]
    fn home_reply_serializes_as_expected() {
        let empty = PageReply::Home {
            bloqueos: 0,
            historico: 0,
            bytes_ahorrados: 0,
            segundos_ahorrados: 0,
            en_reposo: 0,
            sitios: Vec::new(),
            perfil: "Principal".into(),
            principal: "Principal".into(),
            es_principal: true,
            privada: false,
            tor: false,
        };
        assert_eq!(
            empty.to_json(),
            r#"{"tipo":"inicio","bloqueos":0,"historico":0,"bytes_ahorrados":0,"segundos_ahorrados":0,"en_reposo":0,"sitios":[],"perfil":"Principal","principal":"Principal","es_principal":true,"privada":false,"tor":false}"#
        );
        let full = PageReply::Home {
            bloqueos: 12_345_678_901,
            historico: 12_345_678_902,
            bytes_ahorrados: 3,
            segundos_ahorrados: 4,
            en_reposo: 2,
            sitios: vec![HomeSite {
                url: "https://a.example/".into(),
                titulo: "A".into(),
            }],
            perfil: "Trabajo".into(),
            principal: "Principal".into(),
            es_principal: false,
            privada: true,
            tor: true,
        };
        assert_eq!(
            full.to_json(),
            r#"{"tipo":"inicio","bloqueos":12345678901,"historico":12345678902,"bytes_ahorrados":3,"segundos_ahorrados":4,"en_reposo":2,"sitios":[{"url":"https://a.example/","titulo":"A"}],"perfil":"Trabajo","principal":"Principal","es_principal":false,"privada":true,"tor":true}"#
        );
    }

    #[test]
    fn replies_serialize_as_expected() {
        assert_eq!(PageReply::Done.to_json(), r#"{"tipo":"listo"}"#);
        assert_eq!(
            PageReply::Failed {
                mensaje: "No se pudo".into()
            }
            .to_json(),
            r#"{"tipo":"error","mensaje":"No se pudo"}"#
        );
        let history = PageReply::History {
            texto: "a".into(),
            desde: 0,
            entradas: vec![HistoryRow {
                id: 1,
                url: "https://a.example/".into(),
                titulo: "A".into(),
                fecha: 1_700_000_000_000,
            }],
            mas: true,
        };
        assert_eq!(
            history.to_json(),
            r#"{"tipo":"historial","texto":"a","desde":0,"entradas":[{"id":1,"url":"https://a.example/","titulo":"A","fecha":1700000000000}],"mas":true}"#
        );
        let marks = PageReply::Bookmarks {
            carpeta: Some(2),
            ruta: vec![FolderCrumb {
                id: 2,
                titulo: "T".into(),
            }],
            items: vec![
                BookmarkRow {
                    id: 3,
                    carpeta: true,
                    titulo: "F".into(),
                    url: None,
                },
                BookmarkRow {
                    id: 4,
                    carpeta: false,
                    titulo: "L".into(),
                    url: Some("https://b.example/".into()),
                },
            ],
            carpetas: vec![FolderOption {
                id: 2,
                titulo: "T".into(),
                nivel: 1,
                cantidad: 2,
            }],
            raiz: 1,
            enlaces: 1,
        };
        assert_eq!(
            marks.to_json(),
            r#"{"tipo":"marcadores","carpeta":2,"ruta":[{"id":2,"titulo":"T"}],"items":[{"id":3,"carpeta":true,"titulo":"F","url":null},{"id":4,"carpeta":false,"titulo":"L","url":"https://b.example/"}],"carpetas":[{"id":2,"titulo":"T","nivel":1,"cantidad":2}],"raiz":1,"enlaces":1}"#
        );
        let found = PageReply::BookmarksFound {
            texto: "b".into(),
            items: vec![FoundBookmark {
                id: 4,
                titulo: "L".into(),
                url: "https://b.example/".into(),
                carpeta: None,
            }],
        };
        assert_eq!(
            found.to_json(),
            r#"{"tipo":"marcadores-encontrados","texto":"b","items":[{"id":4,"titulo":"L","url":"https://b.example/","carpeta":null}]}"#
        );
    }

    #[test]
    fn bookmark_manager_messages_are_strict_and_bounded() {
        let edit = r#"{"tipo":"marcador-editar","id":4,"titulo":"A","url":"a.test"}"#;
        assert_eq!(
            parse(edit, P::Bookmarks),
            Some(M::BookmarkEdit {
                id: 4,
                titulo: "A".into(),
                url: "a.test".into()
            })
        );
        assert!(
            parse(edit, P::History).is_none(),
            "solo la página de marcadores"
        );
        let blank = r#"{"tipo":"marcador-editar","id":4,"titulo":"A","url":"  "}"#;
        assert!(parse(blank, P::Bookmarks).is_none());
        let long = format!(
            r#"{{"tipo":"marcador-editar","id":4,"titulo":"A","url":"{}"}}"#,
            "a".repeat(MAX_BOOKMARK_URL_CHARS + 1)
        );
        assert!(parse(&long, P::Bookmarks).is_none());
        let mv = r#"{"tipo":"marcador-mover","id":4,"padre":null,"posicion":2}"#;
        assert_eq!(
            parse(mv, P::Bookmarks),
            Some(M::BookmarkMove {
                id: 4,
                padre: None,
                posicion: 2
            })
        );
        let extra = r#"{"tipo":"marcador-mover","id":4,"padre":null,"posicion":2,"x":1}"#;
        assert!(parse(extra, P::Bookmarks).is_none(), "campos de más");
        let negative = r#"{"tipo":"marcador-mover","id":4,"padre":null,"posicion":-1}"#;
        assert!(parse(negative, P::Bookmarks).is_none());
        let search = r#"{"tipo":"marcadores-buscar","texto":"ab"}"#;
        assert!(parse(search, P::Bookmarks).is_some());
        let empty = r#"{"tipo":"marcadores-buscar","texto":" "}"#;
        assert!(parse(empty, P::Bookmarks).is_none());
        let huge = format!(
            r#"{{"tipo":"marcadores-buscar","texto":"{}"}}"#,
            "a".repeat(MAX_QUERY_CHARS + 1)
        );
        assert!(parse(&huge, P::Bookmarks).is_none());
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;
    use crate::INTERNAL_ORIGIN;
    use InternalPage as P;
    use PageMessage as M;

    const SOURCES: &str = r#"{"tipo":"importar-fuentes"}"#;
    const IMPORT: &str = r#"{"tipo":"importar","fuente":2,"marcadores":true,"historial":false}"#;

    #[test]
    fn import_address_is_exact_and_matches_host_and_file() {
        assert_eq!(IMPORT_URL, format!("{INTERNAL_ORIGIN}/importar.html"));
        assert_eq!(page_of(IMPORT_URL), Some(P::Import));
        assert_eq!(page_of(&format!("{IMPORT_URL}#x")), Some(P::Import));
        assert_eq!(page_of(&format!("{IMPORT_URL}.evil")), None);
        assert_eq!(page_of("https://example.com/importar.html"), None);
    }

    #[test]
    fn accepts_the_import_messages_from_the_import_page() {
        assert_eq!(parse(SOURCES, P::Import), Some(M::ImportSources));
        assert_eq!(
            parse(IMPORT, P::Import),
            Some(M::Import {
                fuente: 2,
                marcadores: true,
                historial: false,
            })
        );
        let both = r#"{"tipo":"importar","fuente":31,"marcadores":true,"historial":true}"#;
        assert_eq!(
            parse(both, P::Import),
            Some(M::Import {
                fuente: 31,
                marcadores: true,
                historial: true,
            })
        );
    }

    #[test]
    fn rejects_import_messages_from_any_other_page() {
        for page in [
            P::NewTab,
            P::Warning,
            P::History,
            P::Bookmarks,
            P::Consent,
            P::Settings,
        ] {
            assert_eq!(parse(SOURCES, page), None, "{page:?}");
            assert_eq!(parse(IMPORT, page), None, "{page:?}");
        }
    }

    #[test]
    fn rejects_import_extra_missing_and_mistyped_fields() {
        let bad = [
            // Campo de más, también en el mensaje sin datos.
            r#"{"tipo":"importar-fuentes","x":1}"#,
            r#"{"tipo":"importar","fuente":0,"marcadores":true,"historial":true,"ruta":"C:\\"}"#,
            // Campo de menos.
            r#"{"tipo":"importar","fuente":0,"marcadores":true}"#,
            r#"{"tipo":"importar","marcadores":true,"historial":true}"#,
            r#"{"tipo":"importar"}"#,
            // Tipo de dato errado.
            r#"{"tipo":"importar","fuente":"0","marcadores":true,"historial":true}"#,
            r#"{"tipo":"importar","fuente":0,"marcadores":"si","historial":true}"#,
            r#"{"tipo":"importar","fuente":-1,"marcadores":true,"historial":true}"#,
            r#"{"tipo":"importar","fuente":1.5,"marcadores":true,"historial":true}"#,
            r#"{"tipo":"importar","fuente":null,"marcadores":true,"historial":true}"#,
        ];
        for json in bad {
            assert_eq!(parse(json, P::Import), None, "{json}");
        }
    }

    #[test]
    fn enforces_the_import_limits() {
        let import = |fuente: u32, marks: bool, history: bool| {
            format!(
                r#"{{"tipo":"importar","fuente":{fuente},"marcadores":{marks},"historial":{history}}}"#
            )
        };
        assert!(parse(&import(0, true, true), P::Import).is_some());
        assert!(
            parse(
                &import(u32::from(MAX_IMPORT_SOURCE), false, true),
                P::Import
            )
            .is_some()
        );
        // Índice fuera de 0..=31, incluso si cabe en un `u8`.
        assert!(
            parse(
                &import(u32::from(MAX_IMPORT_SOURCE) + 1, true, true),
                P::Import
            )
            .is_none()
        );
        assert!(parse(&import(255, true, true), P::Import).is_none());
        // Más grande que un `u8`.
        assert!(parse(&import(256, true, true), P::Import).is_none());
        // Hay que pedir al menos una de las dos cosas.
        assert!(parse(&import(0, false, false), P::Import).is_none());
    }

    #[test]
    fn import_replies_serialize_as_expected() {
        let sources = PageReply::ImportSources {
            fuentes: vec![
                ImportSourceRow {
                    navegador: "Brave".into(),
                    perfil: "Persona Uno".into(),
                    marcadores: true,
                    historial: false,
                },
                ImportSourceRow {
                    navegador: "Chrome".into(),
                    perfil: "Default".into(),
                    marcadores: true,
                    historial: true,
                },
            ],
        };
        assert_eq!(
            sources.to_json(),
            r#"{"tipo":"importar-fuentes","fuentes":[{"navegador":"Brave","perfil":"Persona Uno","marcadores":true,"historial":false},{"navegador":"Chrome","perfil":"Default","marcadores":true,"historial":true}]}"#
        );
        assert_eq!(
            PageReply::ImportSources { fuentes: vec![] }.to_json(),
            r#"{"tipo":"importar-fuentes","fuentes":[]}"#
        );
        assert_eq!(
            PageReply::Imported {
                marcadores: 12,
                historial: 340,
                visitas: 1200,
                omitidos: 3,
            }
            .to_json(),
            r#"{"tipo":"importado","marcadores":12,"historial":340,"visitas":1200,"omitidos":3}"#
        );
    }
}

#[cfg(test)]
mod vault_tests {
    use super::*;
    use crate::vault::VaultSkipReason;
    use InternalPage as P;
    use PageMessage as M;

    fn secret(text: &str) -> SecretText {
        SecretText::new(text)
    }

    fn pw(json: &str) -> Option<PageMessage> {
        parse(json, P::Passwords)
    }

    #[test]
    fn address_and_page_match() {
        assert_eq!(
            PASSWORDS_URL,
            format!("{}/contrasenas.html", crate::INTERNAL_ORIGIN)
        );
        assert_eq!(page_of(PASSWORDS_URL), Some(P::Passwords));
    }

    #[test]
    fn reads_every_vault_message_from_valid_json() {
        let cases: Vec<(&str, PageMessage)> = vec![
            (r#"{"tipo":"boveda-estado"}"#, M::VaultStatus),
            (
                r#"{"tipo":"boveda-crear","maestra":"una clave larga","con_hoja":true}"#,
                M::VaultCreate {
                    maestra: secret("una clave larga"),
                    con_hoja: true,
                },
            ),
            (
                r#"{"tipo":"boveda-desbloquear","maestra":"abc"}"#,
                M::VaultUnlock {
                    maestra: secret("abc"),
                },
            ),
            (
                r#"{"tipo":"boveda-desbloquear-hoja","codigo":"AAAA-BBBB"}"#,
                M::VaultUnlockSheet {
                    codigo: secret("AAAA-BBBB"),
                },
            ),
            (r#"{"tipo":"boveda-bloquear"}"#, M::VaultLock),
            (r#"{"tipo":"boveda-cerrar"}"#, M::VaultClose),
            (r#"{"tipo":"boveda-pin-quitar"}"#, M::VaultPinClear),
            (
                r#"{"tipo":"boveda-desbloquear-pin","pin":"482913"}"#,
                M::VaultUnlockPin {
                    pin: secret("482913"),
                },
            ),
            (
                r#"{"tipo":"boveda-pin-poner","maestra":"abc","pin":"482913"}"#,
                M::VaultPinSet {
                    maestra: secret("abc"),
                    pin: secret("482913"),
                },
            ),
            (
                r#"{"tipo":"boveda-revelar-pin","id":7,"pin":"482913"}"#,
                M::VaultRevealPin {
                    id: 7,
                    pin: secret("482913"),
                },
            ),
            (r#"{"tipo":"boveda-listar"}"#, M::VaultList),
            (r#"{"tipo":"boveda-ver","id":7}"#, M::VaultView { id: 7 }),
            (
                r#"{"tipo":"boveda-revelar","id":7,"maestra":"x"}"#,
                M::VaultReveal {
                    id: 7,
                    maestra: secret("x"),
                },
            ),
            (
                r#"{"tipo":"boveda-copiar","id":7,"campo":"contrasena"}"#,
                M::VaultCopy {
                    id: 7,
                    campo: CopyField::Password,
                },
            ),
            (
                r#"{"tipo":"boveda-copiar","id":7,"campo":"usuario"}"#,
                M::VaultCopy {
                    id: 7,
                    campo: CopyField::User,
                },
            ),
            (
                r#"{"tipo":"boveda-copiar","id":7,"campo":"totp"}"#,
                M::VaultCopy {
                    id: 7,
                    campo: CopyField::Totp,
                },
            ),
            (
                r#"{"tipo":"boveda-elemento-crear","titulo":"Correo","origen":"https://mail.example","usuario":"ana","contrasena":"s3creto","notas":"","totp":""}"#,
                M::VaultItemCreate {
                    titulo: secret("Correo"),
                    origen: secret("https://mail.example"),
                    usuario: secret("ana"),
                    contrasena: secret("s3creto"),
                    notas: secret(""),
                    totp: secret(""),
                },
            ),
            (
                r#"{"tipo":"boveda-elemento-editar","id":3,"titulo":"Correo","origen":"https://mail.example","usuario":"ana","contrasena":null,"notas":"n","totp":null}"#,
                M::VaultItemEdit {
                    id: 3,
                    titulo: secret("Correo"),
                    origen: secret("https://mail.example"),
                    usuario: secret("ana"),
                    contrasena: None,
                    notas: secret("n"),
                    totp: None,
                },
            ),
            (
                r#"{"tipo":"boveda-elemento-editar","id":3,"titulo":"C","origen":"https://a.example","usuario":"","contrasena":"nueva","notas":"","totp":""}"#,
                M::VaultItemEdit {
                    id: 3,
                    titulo: secret("C"),
                    origen: secret("https://a.example"),
                    usuario: secret(""),
                    contrasena: Some(secret("nueva")),
                    notas: secret(""),
                    totp: Some(secret("")),
                },
            ),
            (
                r#"{"tipo":"boveda-elemento-borrar","id":3}"#,
                M::VaultItemDelete { id: 3 },
            ),
            (
                r#"{"tipo":"boveda-generar","largo":20,"mayusculas":true,"minusculas":true,"digitos":true,"simbolos":false,"excluir_confusos":true}"#,
                M::VaultGenerate {
                    largo: 20,
                    mayusculas: true,
                    minusculas: true,
                    digitos: true,
                    simbolos: false,
                    excluir_confusos: true,
                },
            ),
            (
                r#"{"tipo":"boveda-fortaleza","contrasena":"hola"}"#,
                M::VaultStrength {
                    contrasena: secret("hola"),
                },
            ),
            (r#"{"tipo":"boveda-totp","id":9}"#, M::VaultTotp { id: 9 }),
            (
                r#"{"tipo":"boveda-importar-parte","parte":0,"ultima":true,"texto":"name,url\r\n"}"#,
                M::VaultImportChunk {
                    parte: 0,
                    ultima: true,
                    texto: secret("name,url\r\n"),
                    frase: None,
                },
            ),
            (
                r#"{"tipo":"boveda-importar-parte","parte":1,"ultima":true,"texto":"x","frase":"la frase"}"#,
                M::VaultImportChunk {
                    parte: 1,
                    ultima: true,
                    texto: secret("x"),
                    frase: Some(secret("la frase")),
                },
            ),
            (
                r#"{"tipo":"boveda-exportar","maestra":"m"}"#,
                M::VaultExport {
                    maestra: secret("m"),
                },
            ),
            (
                r#"{"tipo":"boveda-cambiar-maestra","actual":"a","nueva":"b"}"#,
                M::VaultChangeMaster {
                    actual: secret("a"),
                    nueva: secret("b"),
                    rotar: false,
                },
            ),
            (
                r#"{"tipo":"boveda-cambiar-maestra","actual":"a","nueva":"b","rotar":true}"#,
                M::VaultChangeMaster {
                    actual: secret("a"),
                    nueva: secret("b"),
                    rotar: true,
                },
            ),
            (
                r#"{"tipo":"boveda-hoja","maestra":"m"}"#,
                M::VaultRecoverySheet {
                    maestra: secret("m"),
                },
            ),
            (
                r#"{"tipo":"boveda-borrar","maestra":"m"}"#,
                M::VaultDestroy {
                    maestra: secret("m"),
                },
            ),
            (
                r#"{"tipo":"boveda-plazo","minutos":5}"#,
                M::VaultIdle { minutos: 5 },
            ),
            (
                r#"{"tipo":"boveda-avisos","ofrecer":true,"sugerir":false,"passkeys":true}"#,
                M::VaultPrompts {
                    ofrecer: true,
                    sugerir: false,
                    passkeys: true,
                },
            ),
            (
                r#"{"tipo":"motor-borrar-contrasenas","confirmado":true}"#,
                M::EngineClearPasswords { confirmado: true },
            ),
        ];
        for (json, expected) in cases {
            assert_eq!(pw(json), Some(expected), "{json}");
        }
    }

    #[test]
    fn vault_messages_only_come_from_the_passwords_page() {
        let json = r#"{"tipo":"boveda-desbloquear","maestra":"x"}"#;
        assert!(pw(json).is_some());
        for page in [
            P::NewTab,
            P::Warning,
            P::History,
            P::Bookmarks,
            P::Consent,
            P::Settings,
            P::Import,
        ] {
            assert!(parse(json, page).is_none(), "{page:?}");
            assert!(
                parse(r#"{"tipo":"boveda-estado"}"#, page).is_none(),
                "{page:?}"
            );
            assert!(
                parse(
                    r#"{"tipo":"motor-borrar-contrasenas","confirmado":true}"#,
                    page
                )
                .is_none(),
                "{page:?}"
            );
        }
        // Y la página de contraseñas no envía mensajes de las demás.
        assert!(pw(r#"{"tipo":"ajustes-pedir"}"#).is_none());
        assert!(pw(r#"{"tipo":"datos-borrar","rango":"todo","historial":true,"cache":true,"cookies":true}"#).is_none());
    }

    #[test]
    fn unknown_or_missing_fields_are_rejected_including_dataless_variants() {
        for json in [
            r#"{"tipo":"boveda-estado","extra":1}"#,
            r#"{"tipo":"boveda-bloquear","extra":null}"#,
            r#"{"tipo":"boveda-listar","maestra":"x"}"#,
            r#"{"tipo":"boveda-crear","maestra":"x","con_hoja":true,"extra":1}"#,
            r#"{"tipo":"boveda-crear","maestra":"x"}"#,
            r#"{"tipo":"boveda-desbloquear"}"#,
            r#"{"tipo":"boveda-desbloquear","maestra":"x","otra":"y"}"#,
            r#"{"tipo":"boveda-ver","id":1,"contrasena":true}"#,
            r#"{"tipo":"boveda-copiar","id":1,"campo":"notas"}"#,
            r#"{"tipo":"boveda-copiar","id":1}"#,
            r#"{"tipo":"boveda-ver","id":-1}"#,
            r#"{"tipo":"boveda-ver","id":"1"}"#,
            r#"{"tipo":"boveda-elemento-crear","titulo":"a","origen":"https://a.example","usuario":"","contrasena":"x","notas":"","totp":"","extra":1}"#,
            r#"{"tipo":"boveda-elemento-editar","id":1,"titulo":"a","origen":"https://a.example","usuario":"","notas":"","extra":1}"#,
            r#"{"tipo":"boveda-generar","largo":20}"#,
            r#"{"tipo":"ajuste-gestor-contrasenas","gestor":"otro"}"#,
            r#"{"tipo":"ajuste-gestor-contrasenas","gestor":"navegador"}"#,
            r#"{"tipo":"ajuste-gestor-contrasenas","gestor":"tecnonav"}"#,
            r#"{"tipo":"motor-borrar-contrasenas"}"#,
            r#"{"tipo":"motor-borrar-contrasenas","confirmado":true,"x":1}"#,
            r#"{"tipo":"boveda-nueva"}"#,
            r#"["boveda-estado"]"#,
            r#""boveda-estado""#,
            "no es json",
        ] {
            assert_eq!(pw(json), None, "{json}");
        }
    }

    fn big(n: usize) -> String {
        "a".repeat(n)
    }

    fn create_item(
        title: &str,
        origin: &str,
        user: &str,
        pass: &str,
        notes: &str,
        totp: &str,
    ) -> String {
        format!(
            r#"{{"tipo":"boveda-elemento-crear","titulo":"{title}","origen":"{origin}","usuario":"{user}","contrasena":"{pass}","notas":"{notes}","totp":"{totp}"}}"#
        )
    }

    #[test]
    fn length_limits_of_secrets_and_item_fields() {
        // Clave maestra: hasta 1024 bytes, no vacía.
        for tipo in [
            "boveda-desbloquear",
            "boveda-exportar",
            "boveda-hoja",
            "boveda-borrar",
        ] {
            let ok = format!(r#"{{"tipo":"{tipo}","maestra":"{}"}}"#, big(1024));
            let long = format!(r#"{{"tipo":"{tipo}","maestra":"{}"}}"#, big(1025));
            let empty = format!(r#"{{"tipo":"{tipo}","maestra":""}}"#);
            assert!(pw(&ok).is_some(), "{tipo}");
            assert!(pw(&long).is_none(), "{tipo}");
            assert!(pw(&empty).is_none(), "{tipo}");
        }
        let create =
            |m: &str| format!(r#"{{"tipo":"boveda-crear","maestra":"{m}","con_hoja":false}}"#);
        assert!(pw(&create(&big(1024))).is_some());
        assert!(pw(&create(&big(1025))).is_none());
        let reveal = |m: &str| format!(r#"{{"tipo":"boveda-revelar","id":1,"maestra":"{m}"}}"#);
        assert!(pw(&reveal(&big(1025))).is_none());
        let change = |a: &str, n: &str| {
            format!(r#"{{"tipo":"boveda-cambiar-maestra","actual":"{a}","nueva":"{n}"}}"#)
        };
        assert!(pw(&change("a", &big(1024))).is_some());
        assert!(pw(&change("a", &big(1025))).is_none());
        assert!(pw(&change(&big(1025), "b")).is_none());
        assert!(pw(&change("", "b")).is_none());
        let sheet = |c: &str| format!(r#"{{"tipo":"boveda-desbloquear-hoja","codigo":"{c}"}}"#);
        assert!(pw(&sheet(&big(256))).is_some());
        assert!(pw(&sheet(&big(257))).is_none());
        assert!(pw(&sheet("")).is_none());

        // Elemento: topes de `tn_vault::credencial`.
        let origin = "https://a.example";
        assert!(pw(&create_item("t", origin, "u", "p", "", "")).is_some());
        assert!(pw(&create_item(&big(512), origin, "u", "p", "", "")).is_some());
        assert!(pw(&create_item(&big(513), origin, "u", "p", "", "")).is_none());
        assert!(pw(&create_item("", origin, "u", "p", "", "")).is_none());
        assert!(pw(&create_item("  ", origin, "u", "p", "", "")).is_none());
        assert!(pw(&create_item("t", &big(2048), "u", "p", "", "")).is_some());
        assert!(pw(&create_item("t", &big(2049), "u", "p", "", "")).is_none());
        assert!(pw(&create_item("t", "", "u", "p", "", "")).is_none());
        assert!(pw(&create_item("t", origin, &big(1024), "p", "", "")).is_some());
        assert!(pw(&create_item("t", origin, &big(1025), "p", "", "")).is_none());
        assert!(pw(&create_item("t", origin, "", "p", "", "")).is_some());
        assert!(pw(&create_item("t", origin, "u", &big(1024), "", "")).is_some());
        assert!(pw(&create_item("t", origin, "u", &big(1025), "", "")).is_none());
        assert!(pw(&create_item("t", origin, "u", "", "", "")).is_none());
        assert!(pw(&create_item("t", origin, "u", "p", &big(16384), "")).is_some());
        assert!(pw(&create_item("t", origin, "u", "p", &big(16385), "")).is_none());
        assert!(pw(&create_item("t", origin, "u", "p", "", &big(2048))).is_some());
        assert!(pw(&create_item("t", origin, "u", "p", "", &big(2049))).is_none());

        // Los dos campos opcionales de la edición también tienen tope.
        let edit = |pass: &str, totp: &str| {
            format!(
                r#"{{"tipo":"boveda-elemento-editar","id":1,"titulo":"t","origen":"https://a.example","usuario":"","contrasena":{pass},"notas":"","totp":{totp}}}"#
            )
        };
        assert!(pw(&edit("null", "null")).is_some());
        assert!(pw(&edit(&format!("\"{}\"", big(1024)), "\"\"")).is_some());
        assert!(pw(&edit(&format!("\"{}\"", big(1025)), "null")).is_none());
        assert!(pw(&edit("\"\"", "null")).is_none());
        assert!(pw(&edit("null", &format!("\"{}\"", big(2049)))).is_none());

        // Fortaleza: hasta 1024 bytes.
        let strength = |c: &str| format!(r#"{{"tipo":"boveda-fortaleza","contrasena":"{c}"}}"#);
        assert!(pw(&strength(&big(1024))).is_some());
        assert!(pw(&strength(&big(1025))).is_none());
    }

    #[test]
    fn numeric_limits_generator_idle_and_confirmation() {
        let gen_msg = |largo: u32| {
            format!(
                r#"{{"tipo":"boveda-generar","largo":{largo},"mayusculas":true,"minusculas":true,"digitos":true,"simbolos":true,"excluir_confusos":false}}"#
            )
        };
        assert!(pw(&gen_msg(8)).is_some());
        assert!(pw(&gen_msg(128)).is_some());
        assert!(pw(&gen_msg(7)).is_none());
        assert!(pw(&gen_msg(129)).is_none());
        let idle = |m: u32| format!(r#"{{"tipo":"boveda-plazo","minutos":{m}}}"#);
        assert!(pw(&idle(1)).is_some());
        assert!(pw(&idle(60)).is_some());
        assert!(pw(&idle(0)).is_none());
        assert!(pw(&idle(61)).is_none());
        assert!(pw(r#"{"tipo":"motor-borrar-contrasenas","confirmado":false}"#).is_none());
    }

    #[test]
    fn prompts_message_is_strict_and_only_for_the_passwords_page() {
        let ok = r#"{"tipo":"boveda-avisos","ofrecer":false,"sugerir":true,"passkeys":false}"#;
        assert!(pw(ok).is_some());
        for bad in [
            r#"{"tipo":"boveda-avisos","ofrecer":false}"#,
            r#"{"tipo":"boveda-avisos","ofrecer":false,"sugerir":true}"#,
            r#"{"tipo":"boveda-avisos","ofrecer":false,"sugerir":true,"passkeys":true,"extra":1}"#,
            r#"{"tipo":"boveda-avisos","ofrecer":"si","sugerir":true,"passkeys":true}"#,
        ] {
            assert!(pw(bad).is_none(), "{bad}");
        }
        assert!(parse(ok, P::Settings).is_none());
    }

    #[test]
    fn csv_chunks_respect_the_size_and_order_limits() {
        let chunk = |parte: u32, ultima: bool, texto: &str| {
            format!(
                r#"{{"tipo":"boveda-importar-parte","parte":{parte},"ultima":{ultima},"texto":"{texto}"}}"#
            )
        };
        assert!(pw(&chunk(0, false, &big(8000))).is_some());
        assert!(pw(&chunk(5, true, &big(8000))).is_some());
        assert!(pw(&chunk(0, false, &big(8001))).is_none());
        assert!(pw(&chunk(4095, true, "x")).is_some());
        assert!(pw(&chunk(4096, true, "x")).is_none());
        // Vacío solo para un archivo vacío (que Rust rechazará con texto fijo).
        assert!(pw(&chunk(0, true, "")).is_some());
        assert!(pw(&chunk(1, true, "")).is_none());
        assert!(pw(&chunk(0, false, "")).is_none());
        // La frase solo con la última parte, nunca vacía ni enorme.
        let with_phrase = |ultima: bool, frase: &str| {
            pw(&format!(
                r#"{{"tipo":"boveda-importar-parte","parte":0,"ultima":{ultima},"texto":"x","frase":"{frase}"}}"#
            ))
        };
        assert!(with_phrase(true, "una frase").is_some());
        assert!(with_phrase(false, "una frase").is_none());
        assert!(with_phrase(true, "").is_none());
        assert!(with_phrase(true, &big(1024)).is_some());
        assert!(with_phrase(true, &big(1025)).is_none());
        // El peor mensaje (8000 caracteres con escape) cabe en el límite de 64 KiB del puente.
        let worst = "\u{1}".repeat(8000);
        let json = serde_json::json!({
            "tipo": "boveda-importar-parte", "parte": 4095, "ultima": true, "texto": worst
        })
        .to_string();
        assert!(json.len() < 64 * 1024, "{}", json.len());
        assert!(pw(&json).is_some());
        // Un carácter de 4 bytes cuenta como uno.
        assert!(pw(&chunk(0, false, &"😀".repeat(8000))).is_some());
        assert!(pw(&chunk(0, false, &"😀".repeat(8001))).is_none());
    }

    #[test]
    fn debug_of_messages_never_shows_the_text() {
        let samples = [
            r#"{"tipo":"boveda-crear","maestra":"MAESTRA-SECRETA","con_hoja":false}"#,
            r#"{"tipo":"boveda-desbloquear","maestra":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-desbloquear-hoja","codigo":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-revelar","id":1,"maestra":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-exportar","maestra":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-cambiar-maestra","actual":"MAESTRA-SECRETA","nueva":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-hoja","maestra":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-borrar","maestra":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-fortaleza","contrasena":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-importar-parte","parte":0,"ultima":true,"texto":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-importar-parte","parte":0,"ultima":true,"texto":"x","frase":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-elemento-crear","titulo":"MAESTRA-SECRETA","origen":"MAESTRA-SECRETA","usuario":"MAESTRA-SECRETA","contrasena":"MAESTRA-SECRETA","notas":"MAESTRA-SECRETA","totp":"MAESTRA-SECRETA"}"#,
            r#"{"tipo":"boveda-elemento-editar","id":1,"titulo":"MAESTRA-SECRETA","origen":"MAESTRA-SECRETA","usuario":"MAESTRA-SECRETA","contrasena":"MAESTRA-SECRETA","notas":"MAESTRA-SECRETA","totp":"MAESTRA-SECRETA"}"#,
        ];
        for json in samples {
            let message = pw(json).unwrap_or_else(|| panic!("{json}"));
            let shown = format!("{message:?} {message:#?}");
            assert!(!shown.contains("MAESTRA-SECRETA"), "{shown}");
            assert!(shown.contains("***"), "{shown}");
        }
        assert_eq!(format!("{:?}", SecretText::new("abc")), "***");
    }

    #[test]
    fn debug_of_replies_never_shows_the_secrets() {
        let replies = [
            PageReply::VaultRevealed {
                id: 1,
                contrasena: secret("MAESTRA-SECRETA"),
            },
            PageReply::VaultRecoverySheet {
                hoja: secret("MAESTRA-SECRETA"),
            },
            PageReply::VaultExported {
                csv: secret("MAESTRA-SECRETA"),
                filas: 1,
                formulas: false,
            },
            PageReply::VaultTotpCode {
                id: 1,
                codigo: secret("MAESTRA-SECRETA"),
                restantes: 10,
                periodo: 30,
            },
            PageReply::VaultGenerated {
                contrasena: secret("MAESTRA-SECRETA"),
                bits: 100,
            },
            PageReply::VaultList {
                items: vec![VaultSummary {
                    id: 1,
                    titulo: secret("MAESTRA-SECRETA"),
                    usuario: secret("MAESTRA-SECRETA"),
                    origen: secret("MAESTRA-SECRETA"),
                    proveedor: Some("google"),
                    passkey: false,
                }],
            },
            PageReply::VaultItem(VaultItemView {
                id: 1,
                titulo: secret("MAESTRA-SECRETA"),
                origen: secret("MAESTRA-SECRETA"),
                usuario: secret("MAESTRA-SECRETA"),
                notas: secret("MAESTRA-SECRETA"),
                tiene_totp: true,
                tiene_contrasena: false,
                proveedor: Some("google"),
                tiene_passkey: false,
            }),
        ];
        for reply in replies {
            let shown = format!("{reply:?}");
            assert!(!shown.contains("MAESTRA-SECRETA"), "{shown}");
        }
    }

    #[test]
    fn replies_serialize_with_the_agreed_shape() {
        assert_eq!(
            PageReply::VaultStatus {
                estado: VaultState::Locked,
                espera_s: 12,
                plazo_min: 5,
                ofrecer: true,
                sugerir: false,
                passkeys: true,
                pin_puesto: true,
                pin_listo: false,
            }
            .to_json(),
            r#"{"tipo":"boveda-estado","estado":"bloqueada","espera_s":12,"plazo_min":5,"ofrecer":true,"sugerir":false,"passkeys":true,"pin_puesto":true,"pin_listo":false}"#
        );
        assert_eq!(
            PageReply::VaultList {
                items: vec![VaultSummary {
                    id: 4,
                    titulo: secret("Correo"),
                    usuario: secret("ana"),
                    origen: secret("https://mail.example"),
                    proveedor: None,
                    passkey: false,
                }],
            }
            .to_json(),
            r#"{"tipo":"boveda-lista","items":[{"id":4,"titulo":"Correo","usuario":"ana","origen":"https://mail.example"}]}"#
        );
        assert_eq!(
            PageReply::VaultList {
                items: vec![VaultSummary {
                    id: 5,
                    titulo: secret("Foro"),
                    usuario: secret(""),
                    origen: secret("https://foro.example"),
                    proveedor: Some("github"),
                    passkey: false,
                }],
            }
            .to_json(),
            r#"{"tipo":"boveda-lista","items":[{"id":5,"titulo":"Foro","usuario":"","origen":"https://foro.example","proveedor":"github"}]}"#
        );
        assert_eq!(
            PageReply::VaultItem(VaultItemView {
                id: 4,
                titulo: secret("Correo"),
                origen: secret("https://mail.example"),
                usuario: secret("ana"),
                notas: secret(""),
                tiene_totp: false,
                tiene_contrasena: true,
                proveedor: None,
                tiene_passkey: false,
            })
            .to_json(),
            r#"{"tipo":"boveda-elemento","id":4,"titulo":"Correo","origen":"https://mail.example","usuario":"ana","notas":"","tiene_totp":false,"tiene_contrasena":true}"#
        );
        assert_eq!(
            PageReply::VaultItem(VaultItemView {
                id: 5,
                titulo: secret("Foro"),
                origen: secret("https://foro.example"),
                usuario: secret(""),
                notas: secret(""),
                tiene_totp: false,
                tiene_contrasena: false,
                proveedor: Some("google"),
                tiene_passkey: false,
            })
            .to_json(),
            r#"{"tipo":"boveda-elemento","id":5,"titulo":"Foro","origen":"https://foro.example","usuario":"","notas":"","tiene_totp":false,"tiene_contrasena":false,"proveedor":"google"}"#
        );
        assert_eq!(
            PageReply::VaultRevealed {
                id: 4,
                contrasena: secret("p"),
            }
            .to_json(),
            r#"{"tipo":"boveda-contrasena","id":4,"contrasena":"p"}"#
        );
        assert_eq!(
            PageReply::VaultImported {
                nuevas: 3,
                repetidas: 1,
                omitidas: vec![VaultSkipCount {
                    motivo: VaultSkipReason::NoPassword,
                    cantidad: 2,
                }],
                passkeys: 1,
                sitios: vec![VaultPasskeySite {
                    sitio: "a.test".to_owned(),
                    cantidad: 1,
                    ajena: true,
                }],
            }
            .to_json(),
            r#"{"tipo":"boveda-importado","nuevas":3,"repetidas":1,"omitidas":[{"motivo":"sin_contrasena","cantidad":2}],"passkeys":1,"sitios":[{"sitio":"a.test","cantidad":1,"ajena":true}]}"#
        );
        assert_eq!(
            PageReply::VaultTotpCode {
                id: 4,
                codigo: secret("123456"),
                restantes: 17,
                periodo: 30,
            }
            .to_json(),
            r#"{"tipo":"boveda-totp","id":4,"codigo":"123456","restantes":17,"periodo":30}"#
        );
        assert_eq!(
            PageReply::VaultCopied {
                campo: CopyField::Totp,
                limpia_en_s: 30,
            }
            .to_json(),
            r#"{"tipo":"boveda-copiado","campo":"totp","limpia_en_s":30}"#
        );
        assert_eq!(
            PageReply::VaultStrength {
                bits: 61,
                nivel: VaultStrengthLevel::Strong,
            }
            .to_json(),
            r#"{"tipo":"boveda-fortaleza","bits":61,"nivel":"fuerte"}"#
        );
        assert_eq!(
            PageReply::VaultRecoverySheet {
                hoja: secret("ABCD-EFGH"),
            }
            .to_json(),
            r#"{"tipo":"boveda-hoja","hoja":"ABCD-EFGH"}"#
        );
        assert_eq!(
            PageReply::VaultExported {
                csv: secret("a,b\r\n"),
                filas: 1,
                formulas: true,
            }
            .to_json(),
            r#"{"tipo":"boveda-exportado","csv":"a,b\r\n","filas":1,"formulas":true}"#
        );
        assert_eq!(
            PageReply::VaultGenerated {
                contrasena: secret("x"),
                bits: 120,
            }
            .to_json(),
            r#"{"tipo":"boveda-generada","contrasena":"x","bits":120}"#
        );
    }

    #[test]
    fn errors_carry_fixed_texts_and_the_wait_only_when_it_applies() {
        assert_eq!(
            PageReply::vault_error(VaultErrorCode::WrongKey, Some(9)).to_json(),
            r#"{"tipo":"boveda-error","codigo":"clave_incorrecta","mensaje":"La clave no es correcta.","espera_s":null}"#
        );
        assert_eq!(
            PageReply::vault_error(VaultErrorCode::Wait, Some(30)).to_json(),
            r#"{"tipo":"boveda-error","codigo":"espera","mensaje":"Demasiados intentos. Espere 30 segundos.","espera_s":30}"#
        );
        assert_eq!(
            VaultErrorCode::Wait.message(Some(1)),
            "Demasiados intentos. Espere 1 segundo."
        );
        let all = [
            VaultErrorCode::WrongKey,
            VaultErrorCode::Wait,
            VaultErrorCode::MasterTooShort,
            VaultErrorCode::Locked,
            VaultErrorCode::NoVault,
            VaultErrorCode::AlreadyExists,
            VaultErrorCode::InvalidOrigin,
            VaultErrorCode::NotFound,
            VaultErrorCode::InvalidData,
            VaultErrorCode::InvalidTotp,
            VaultErrorCode::NoTotp,
            VaultErrorCode::InvalidFile,
            VaultErrorCode::WrongPassphrase,
            VaultErrorCode::NoClasses,
            VaultErrorCode::InvalidLength,
            VaultErrorCode::CopyFailed,
            VaultErrorCode::Internal,
        ];
        for code in all {
            let text = code.message(Some(5));
            assert!(!text.is_empty());
            assert!(!text.contains("http://") && !text.contains("https://"));
        }
    }

    // Los topes del puente tienen que seguir iguales a los de `tn-vault`.
    #[test]
    fn limits_match_tn_vault() {
        use tn_vault::credencial::Credencial;
        use zeroize::Zeroizing;

        assert_eq!(MAX_CSV_BYTES, tn_vault::csv::ARCHIVO_MAXIMO);
        assert_eq!(GENERATOR_MIN as usize, tn_vault::generator::LARGO_MIN);
        assert_eq!(GENERATOR_MAX as usize, tn_vault::generator::LARGO_MAX);

        let fits = |set: &dyn Fn(&mut Credencial, String), max: usize| {
            let mut ok = Credencial::default();
            set(&mut ok, "a".repeat(max));
            let mut over = Credencial::default();
            set(&mut over, "a".repeat(max + 1));
            ok.a_bytes().is_ok() && over.a_bytes().is_err()
        };
        assert!(fits(&|c, v| c.origen = Zeroizing::new(v), MAX_ORIGIN_BYTES));
        assert!(fits(&|c, v| c.usuario = Zeroizing::new(v), MAX_USER_BYTES));
        assert!(fits(
            &|c, v| c.contrasena = Zeroizing::new(v),
            MAX_PASSWORD_BYTES
        ));
        assert!(fits(
            &|c, v| c.titulo = Zeroizing::new(v),
            MAX_ITEM_TITLE_BYTES
        ));
        assert!(fits(&|c, v| c.notas = Zeroizing::new(v), MAX_NOTES_BYTES));
        assert!(fits(
            &|c, v| c.totp = Some(Zeroizing::new(v)),
            MAX_TOTP_BYTES
        ));
    }

    #[test]
    fn data_clear_needs_at_least_one_kind() {
        let msg = |h: bool, c: bool, k: bool| {
            format!(
                r#"{{"tipo":"datos-borrar","rango":"dia","historial":{h},"cache":{c},"cookies":{k}}}"#
            )
        };
        assert!(parse(&msg(true, false, false), P::History).is_some());
        assert!(parse(&msg(false, true, false), P::History).is_some());
        assert!(parse(&msg(false, false, true), P::History).is_some());
        assert!(parse(&msg(false, false, false), P::History).is_none());
        // Solo desde el historial, y sin campos de más.
        assert!(parse(&msg(true, true, true), P::Settings).is_none());
        assert!(parse(&msg(true, true, true), P::Downloads).is_none());
        assert!(
            parse(
                r#"{"tipo":"datos-borrar","rango":"dia","historial":true,"cache":true,"cookies":true,"x":1}"#,
                P::History
            )
            .is_none()
        );
    }

    #[test]
    fn downloads_messages_are_strict_and_only_from_their_page() {
        let cases: Vec<(&str, PageMessage)> = vec![
            (
                r#"{"tipo":"descargas-pedir","texto":"pdf","desde":50}"#,
                M::DownloadsQuery {
                    texto: "pdf".into(),
                    desde: 50,
                },
            ),
            (
                r#"{"tipo":"descarga-abrir","id":3}"#,
                M::DownloadOpen { id: 3 },
            ),
            (
                r#"{"tipo":"descarga-mostrar","id":3}"#,
                M::DownloadShow { id: 3 },
            ),
            (
                r#"{"tipo":"descargas-borrar","ids":[1,2]}"#,
                M::DownloadsDelete { ids: vec![1, 2] },
            ),
            (r#"{"tipo":"descargas-vaciar"}"#, M::DownloadsClear),
            (r#"{"tipo":"descargas-carpeta"}"#, M::DownloadsFolder),
        ];
        for (json, expected) in cases {
            assert_eq!(parse(json, P::Downloads), Some(expected), "{json}");
            for page in [P::NewTab, P::History, P::Bookmarks, P::Settings, P::Help] {
                assert_eq!(parse(json, page), None, "{json} desde {page:?}");
            }
        }
        for bad in [
            r#"{"tipo":"descargas-vaciar","x":1}"#,
            r#"{"tipo":"descargas-carpeta","x":1}"#,
            r#"{"tipo":"descarga-abrir"}"#,
            r#"{"tipo":"descarga-abrir","id":"3"}"#,
            r#"{"tipo":"descargas-borrar","ids":[]}"#,
            r#"{"tipo":"descargas-pedir","texto":"a"}"#,
        ] {
            assert_eq!(parse(bad, P::Downloads), None, "{bad}");
        }
        let many: Vec<String> = (0..=MAX_IDS).map(|n| n.to_string()).collect();
        let json = format!(
            r#"{{"tipo":"descargas-borrar","ids":[{}]}}"#,
            many.join(",")
        );
        assert_eq!(parse(&json, P::Downloads), None);
        let long = format!(
            r#"{{"tipo":"descargas-pedir","texto":"{}","desde":0}}"#,
            "a".repeat(MAX_QUERY_CHARS + 1)
        );
        assert_eq!(parse(&long, P::Downloads), None);
    }

    #[test]
    fn new_settings_messages_are_strict() {
        let ok = [
            r#"{"tipo":"ajuste-descargas-preguntar","activo":true}"#,
            r#"{"tipo":"descargas-carpeta-elegir"}"#,
            r#"{"tipo":"descargas-carpeta-normal"}"#,
            r#"{"tipo":"navegador-elegir"}"#,
            r#"{"tipo":"permisos-pedir"}"#,
            r#"{"tipo":"permiso-fijar","origen":"https://a.example","permisos":["camara"],"estado":"permitir"}"#,
            r#"{"tipo":"permiso-fijar","origen":"https://a.example","permisos":["camara","avisos"],"estado":"preguntar"}"#,
            r#"{"tipo":"permiso-fijar","origen":"https://a.example","permisos":["ubicacion"],"estado":"bloquear"}"#,
        ];
        for json in ok {
            assert!(parse(json, P::Settings).is_some(), "{json}");
            for page in [P::NewTab, P::History, P::Downloads, P::Consent, P::Help] {
                assert_eq!(parse(json, page), None, "{json} desde {page:?}");
            }
        }
        for bad in [
            r#"{"tipo":"ajuste-descargas-preguntar"}"#,
            r#"{"tipo":"ajuste-descargas-preguntar","activo":1}"#,
            r#"{"tipo":"descargas-carpeta-elegir","x":1}"#,
            r#"{"tipo":"descargas-carpeta-normal","x":1}"#,
            r#"{"tipo":"navegador-elegir","x":1}"#,
            r#"{"tipo":"permisos-pedir","x":1}"#,
            r#"{"tipo":"permiso-quitar","origen":"https://a.example","permiso":"camara"}"#,
            r#"{"tipo":"permiso-fijar","origen":"https://a.example","permisos":["camara"]}"#,
            r#"{"tipo":"permiso-fijar","origen":"https://a.example","permisos":["camara"],"estado":"siempre"}"#,
            r#"{"tipo":"permiso-fijar","origen":"","permisos":["camara"],"estado":"permitir"}"#,
            r#"{"tipo":"permiso-fijar","origen":"https://a.example","permisos":[],"estado":"permitir"}"#,
            r#"{"tipo":"permiso-fijar","origen":"https://a.example","permisos":[""],"estado":"permitir"}"#,
            r#"{"tipo":"permiso-fijar","origen":"https://a.example","permisos":"camara","estado":"permitir"}"#,
        ] {
            assert_eq!(parse(bad, P::Settings), None, "{bad}");
        }
        let perm = |origen: &str, permisos: &[String]| {
            let list = permisos
                .iter()
                .map(|code| format!("\"{code}\""))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                r#"{{"tipo":"permiso-fijar","origen":"{origen}","permisos":[{list}],"estado":"bloquear"}}"#
            )
        };
        let origin = "a".repeat(MAX_PERMISSION_ORIGIN_CHARS);
        let code = "p".repeat(MAX_PERMISSION_CODE_CHARS);
        let many = vec![code.clone(); MAX_PERMISSION_CODES];
        assert!(parse(&perm(&origin, &many), P::Settings).is_some());
        assert!(parse(&perm(&format!("{origin}a"), &many), P::Settings).is_none());
        assert!(parse(&perm(&origin, &[format!("{code}p")]), P::Settings).is_none());
        let too_many = vec![code; MAX_PERMISSION_CODES + 1];
        assert!(parse(&perm(&origin, &too_many), P::Settings).is_none());
    }

    #[test]
    fn bookmark_open_background_is_for_the_bookmarks_page() {
        let json = r#"{"tipo":"marcador-abrir-fondo","id":9}"#;
        assert_eq!(
            parse(json, P::Bookmarks),
            Some(M::BookmarkOpenBackground { id: 9 })
        );
        for page in [P::NewTab, P::History, P::Settings, P::Downloads] {
            assert_eq!(parse(json, page), None, "{page:?}");
        }
        assert_eq!(
            parse(r#"{"tipo":"marcador-abrir-fondo"}"#, P::Bookmarks),
            None
        );
    }

    #[test]
    fn consent_no_longer_carries_reports_or_statistics() {
        let json = r#"{"tipo":"consentimiento","version":2,"smartscreen":false,"actualizaciones":true,"fallos":false,"estadisticas":false}"#;
        assert_eq!(parse(json, P::Consent), None);
    }

    #[test]
    fn downloads_and_help_pages_resolve() {
        assert_eq!(page_of(DOWNLOADS_URL), Some(P::Downloads));
        assert_eq!(page_of(&format!("{DOWNLOADS_URL}#x")), Some(P::Downloads));
        assert_eq!(page_of(HELP_URL), Some(P::Help));
        assert_eq!(page_of(&format!("{HELP_URL}#atajos")), Some(P::Help));
        assert_eq!(page_of(&format!("{HELP_URL}.evil")), None);
        assert_eq!(
            alias_of(DOWNLOADS_URL).as_deref(),
            Some("tecnonav://descargas")
        );
        assert_eq!(alias_of(HELP_URL).as_deref(), Some("tecnonav://ayuda"));
        assert_eq!(page_of_alias("tecnonav://descargas"), Some(DOWNLOADS_URL));
        assert_eq!(page_of_alias("tecnonav:ayuda"), Some(HELP_URL));
    }

    #[test]
    fn downloads_and_permissions_replies_serialize_as_expected() {
        let downloads = PageReply::Downloads {
            texto: String::new(),
            desde: 0,
            mas: false,
            entradas: vec![DownloadRow {
                id: 4,
                archivo: "a.pdf".into(),
                tipo: "pdf".into(),
                sitio: "a.example".into(),
                bytes: 10,
                estado: DownloadOutcome::Done,
                fecha: 5,
                existe: true,
            }],
        };
        assert_eq!(
            downloads.to_json(),
            r#"{"tipo":"descargas","texto":"","desde":0,"mas":false,"entradas":[{"id":4,"archivo":"a.pdf","tipo":"pdf","sitio":"a.example","bytes":10,"estado":"lista","fecha":5,"existe":true}]}"#
        );
        for (outcome, name) in [
            (DownloadOutcome::Cancelled, "cancelada"),
            (DownloadOutcome::Failed, "fallida"),
        ] {
            assert_eq!(
                serde_json::to_string(&outcome).unwrap(),
                format!("\"{name}\"")
            );
        }
        let icons = PageReply::FileIcons {
            iconos: vec![FileTypeIcon {
                tipo: "pdf".into(),
                lado: 1,
                datos: "AAAA/w==".into(),
            }],
        };
        assert_eq!(
            icons.to_json(),
            r#"{"tipo":"iconos","iconos":[{"tipo":"pdf","lado":1,"datos":"AAAA/w=="}]}"#
        );
        let permissions = PageReply::Permissions {
            entradas: vec![PermissionRow {
                origen: "https://a.example".into(),
                permiso: "camara".into(),
                nombre: "Cámara".into(),
                permitido: false,
            }],
            clases: vec![PermissionKindRow {
                permiso: "camara".into(),
                nombre: "Cámara".into(),
                detalle: "Usar su cámara".into(),
            }],
        };
        assert_eq!(
            permissions.to_json(),
            r#"{"tipo":"permisos","entradas":[{"origen":"https://a.example","permiso":"camara","nombre":"Cámara","permitido":false}],"clases":[{"permiso":"camara","nombre":"Cámara","detalle":"Usar su cámara"}]}"#
        );
    }
}

//! Descargas e impresión propias (Etapa 10): lo que `tn-webview` avisa por [`UiEvent`] y lo que la
//! persona pide desde el panel de descargas.
//!
//! La lista del panel vive en memoria, por ventana (las últimas 50 de la sesión). Cuando una
//! descarga llega a su estado final (terminada, cancelada o fallida) se guarda además en la base
//! de la persona (`tn-store`, tabla `downloads`), de donde la lee `tecnonav://descargas`.
//!
//! Dónde se guarda cada archivo: por omisión, donde propone el motor (`accept()`). Si la persona
//! eligió una carpeta, en ella (con nombre saneado y sin pisar lo que haya); si pidió que se le
//! pregunte, con el diálogo de guardar de Windows. SmartScreen y los bloqueos del motor no se
//! tocan: si el motor marca una descarga como bloqueada o interrumpida, el panel muestra ese
//! estado y su motivo. Los tipos peligrosos (programas, guiones, accesos directos, lista
//! [`tn_shell::is_risky_kind`]) se preguntan con un aviso propio antes de conservarlos, porque
//! la pregunta del motor vive en su globo de descargas, que aquí no sale.
//!
//! Una pestaña que se cierra con descargas en curso (la persona la cerró o la página llamó a
//! `window.close()`, como hace un sitio que abre una ventana emergente solo para bajar un
//! archivo) no las pierde: su vista sigue oculta, silenciada y con poca memoria hasta que
//! terminen, y se suelta entonces. El motor ya seguía bajando el archivo con la vista cerrada,
//! pero sin vista no llegaba ningún aviso y el panel decía «se cerró antes de terminar» con el
//! archivo completo en la carpeta (`docs/soluciones/descarga-de-emergente-cerrada.md`).
//!
//! Registros: nunca el nombre del archivo, la ruta ni el sitio (regla 6); solo contadores y
//! motivos genéricos.
//!
//! ## Dónde se combina con las demás piezas de la interfaz propia
//!
//! * Opciones de la vista: [`ui_options_descargas_imprimir`] enciende `downloads` y
//!   `print_shortcut` sobre las que reciba. La creación de la vista llama a
//!   [`App::attach_ui_descargas_imprimir`], que hoy parte de `UiOptions::default()`; quien
//!   encienda menú, avisos, estado, zoom y búsqueda combina así:
//!   `ui_options_descargas_imprimir(UiOptions { context_menu: true, .. })`.
//! * Eventos: [`App::on_ui`] recibe todos los [`UiEvent`] de las vistas (`AppEvent::Ui`). Atiende
//!   primero lo de descargas e imprimir ([`App::on_ui_event_descargas_imprimir`], que devuelve el
//!   evento si no es suyo) y deja el resto para quien lo siga.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, channel},
};

use tn_shell::{
    DownloadAction, DownloadFailure, DownloadItem, DownloadStatus, OpenResult, PageAnswer,
    PageDialog,
};
use tn_store::{DownloadState as SavedState, NewDownload};
use tn_tabs::TabId;
use tn_webview::{
    DownloadProgress, DownloadState, InterruptReason, SaveCheckRequest, Shortcut, UiEvent,
    UiOptions, WebView,
};

use super::{App, AppEvent, Slot, iconos_archivo_flow::FileIcons};
use crate::{settings, store_worker};

/// Órdenes a Windows (abrir, mostrar) que pueden estar en marcha a la vez; las demás se ignoran:
/// es alguien pulsando de más mientras Windows responde.
const MAX_SHELL_JOBS: usize = 4;

const SHOW_FAILED: &str = "No se pudo mostrar el archivo. Puede que ya no esté en su carpeta.";
const OPEN_FAILED: &str = "No se pudo abrir el archivo. Puede que ya no esté en su carpeta.";
/// La carpeta elegida está en otro equipo.
const NETWORK_FOLDER: &str = "Elija una carpeta de este equipo. Para guardar en la red, active \
                              «Preguntar dónde guardar cada archivo».";
/// No se pudo abrir la pantalla de Windows.
const DEFAULT_APPS_FAILED: &str = "No se pudo abrir la configuración de Windows. Búsquela así: \
                                   Inicio, Configuración, Aplicaciones, Aplicaciones \
                                   predeterminadas.";
const FOLDER_FAILED: &str = "No se pudo abrir la carpeta de descargas.";
/// Descargas guardadas cuyo archivo ya no está donde quedó.
const GONE: &str = "El archivo ya no está en su carpeta. Puede que lo hayan movido o borrado.";
/// Nombre de archivo cuando el del sitio no sirve.
const FALLBACK_NAME: &str = "descarga";
/// Largo máximo del nombre propuesto, en caracteres (queda espacio para « (99)» y la ruta).
const MAX_NAME_CHARS: usize = 150;
/// Extensión más larga que se conserva al recortar, con su punto.
const MAX_EXT_CHARS: usize = 16;
/// Nombres que se prueban como máximo al buscar uno libre en la carpeta elegida (el propio y
/// sus «(1)», «(2)»…): son las comprobaciones de disco de la ruta de aceptar.
const MAX_NAME_TRIES: usize = 100;
const ONLY_SHOWN: &str = "Por seguridad, TECNO NAV no ejecuta programas ni guiones descargados \
                          desde aquí. Se mostró el archivo en su carpeta: ábralo desde allí solo \
                          si confía en quien se lo envió.";

/// Una descarga de la lista, con lo que solo la aplicación sabe.
struct Entry {
    item: DownloadItem,
    /// Pestaña de la vista que la inició y el identificador que esa vista le dio (para pausar,
    /// reanudar y cancelar).
    tab: u64,
    view_id: u64,
    /// Ruta propuesta por el motor; al terminar, la final.
    path: PathBuf,
    /// Estado con que ya se guardó en la base, y cuándo.
    saved: Option<(SavedState, i64)>,
}

/// Lista de descargas de la sesión de la ventana, la más nueva primero.
#[derive(Default)]
pub(super) struct Downloads {
    entries: Vec<Entry>,
    last_id: u64,
    /// Órdenes a Windows en marcha, cada una en su hilo: lo que haya que decirle a la persona.
    shell_jobs: Vec<Receiver<Option<&'static str>>>,
    /// Vistas de pestañas ya cerradas que siguen, ocultas, solo para terminar sus descargas.
    kept: Vec<(u64, WebView)>,
}

/// Lo que la persona eligió en los ajustes: vale para todas las ventanas.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct DownloadPrefs {
    /// Carpeta elegida (`None`: donde propone el motor).
    pub(super) folder: Option<PathBuf>,
    /// Preguntar dónde guardar cada descarga.
    pub(super) ask: bool,
}

/// Qué hacer con una descarga que empieza.
#[derive(Debug, PartialEq, Eq)]
enum Destination {
    /// Donde propone el motor.
    Engine,
    /// En esta ruta.
    Save(PathBuf),
    /// La persona cerró el diálogo de guardar: no se descarga.
    Cancel,
}

impl Downloads {
    /// Suelta de la lista lo que terminó desde `since` (los archivos no se tocan). `true` si
    /// cambió.
    fn forget_finished(&mut self, since: i64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| {
            tn_shell::download_is_live(entry.item.status)
                || entry.saved.is_some_and(|(_, at)| at < since)
        });
        self.entries.len() != before
    }

    /// Agrega una descarga que empieza y devuelve su identificador. Si la lista pasa del tope,
    /// suelta la más vieja que ya no corre (una descarga viva nunca se pierde de vista).
    fn add(
        &mut self,
        tab: u64,
        view_id: u64,
        file_name: String,
        host: String,
        total: Option<u64>,
        path: PathBuf,
    ) -> u64 {
        self.last_id += 1;
        let id = self.last_id;
        self.entries.insert(
            0,
            Entry {
                item: DownloadItem {
                    id,
                    file_name,
                    host,
                    bytes: 0,
                    total,
                    status: DownloadStatus::InProgress,
                    icon: None,
                },
                tab,
                view_id,
                path,
                saved: None,
            },
        );
        while self.entries.len() > tn_shell::MAX_DOWNLOADS {
            let Some(old) = self
                .entries
                .iter()
                .rposition(|e| !tn_shell::download_is_live(e.item.status))
            else {
                break;
            };
            self.entries.remove(old);
        }
        id
    }

    /// Aplica el avance que llegó de la vista `tab`. La descarga que cambió, si alguna cambió.
    fn apply_progress(&mut self, tab: u64, progress: &DownloadProgress) -> Option<&DownloadItem> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.tab == tab && e.view_id == progress.id)?;
        let status = status_from(progress.state);
        let total = progress.total.or(entry.item.total);
        let path_changes = progress.state == DownloadState::Completed && !progress.path.is_empty();
        let changed = entry.item.bytes != progress.bytes
            || entry.item.total != total
            || entry.item.status != status
            || path_changes;
        entry.item.bytes = progress.bytes;
        entry.item.total = total;
        entry.item.status = status;
        if path_changes {
            entry.path = PathBuf::from(&progress.path);
            // El motor pudo cambiarlo para no pisar otro archivo.
            if let Some(name) = name_of(&entry.path) {
                if tn_shell::file_kind(&name) != tn_shell::file_kind(&entry.item.file_name) {
                    entry.item.icon = None;
                }
                entry.item.file_name = name;
            }
        }
        changed.then_some(&entry.item)
    }

    /// Tipos de archivo de la lista que aún no tienen icono.
    fn kinds_without_icon(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.item.icon.is_none())
            .map(|e| tn_shell::file_kind(&e.item.file_name))
            .collect()
    }

    /// Pone los iconos que ya se saben. `true` si cambió alguno.
    fn fill_icons(&mut self, icons: &FileIcons) -> bool {
        let mut changed = false;
        for entry in self.entries.iter_mut().filter(|e| e.item.icon.is_none()) {
            entry.item.icon = icons.of(&entry.item.file_name);
            changed |= entry.item.icon.is_some();
        }
        changed
    }

    /// ¿Hay una descarga en marcha hacia esa ruta?
    fn is_downloading_to(&self, path: &Path) -> bool {
        self.entries
            .iter()
            .any(|e| tn_shell::download_is_live(e.item.status) && e.path == path)
    }

    fn find(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.item.id == id)
    }

    /// Quita de la lista una descarga que ya no corre. `true` si se quitó.
    fn remove(&mut self, id: u64) -> bool {
        let Some(at) = self
            .entries
            .iter()
            .position(|e| e.item.id == id && !tn_shell::download_is_live(e.item.status))
        else {
            return false;
        };
        self.entries.remove(at);
        true
    }

    /// La pestaña `tab` se cerró: lo que corría en ella quedó interrumpido. `true` si cambió.
    fn tab_closed(&mut self, tab: u64) -> bool {
        let mut changed = false;
        for entry in self.entries.iter_mut().filter(|e| e.tab == tab) {
            if tn_shell::download_is_live(entry.item.status) {
                entry.item.status = DownloadStatus::Failed(DownloadFailure::Closed);
                changed = true;
            }
        }
        changed
    }

    /// Marca como interrumpida una descarga viva cuya vista ya no existe.
    fn mark_closed(&mut self, id: u64) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.item.id == id)
            && tn_shell::download_is_live(entry.item.status)
        {
            entry.item.status = DownloadStatus::Failed(DownloadFailure::Closed);
        }
    }

    /// ¿La pestaña `tab` tiene alguna descarga bajando o en pausa? La política de memoria no
    /// suspende ni descarga una pestaña así.
    pub(super) fn has_live(&self, tab: u64) -> bool {
        self.entries
            .iter()
            .any(|e| e.tab == tab && tn_shell::download_is_live(e.item.status))
    }

    /// ¿Sigue la vista de la pestaña cerrada `tab` para terminar sus descargas?
    pub(super) fn keeps_view(&self, tab: u64) -> bool {
        self.kept.iter().any(|(t, _)| *t == tab)
    }

    fn kept_view(&self, tab: u64) -> Option<&WebView> {
        self.kept.iter().find(|(t, _)| *t == tab).map(|(_, v)| v)
    }

    /// La vista de `tab`, si seguía solo por sus descargas y ya no le queda ninguna viva.
    fn release_idle_view(&mut self, tab: u64) -> Option<WebView> {
        if self.has_live(tab) {
            return None;
        }
        let at = self.kept.iter().position(|(t, _)| *t == tab)?;
        Some(self.kept.swap_remove(at).1)
    }

    /// Todas las vistas que seguían por sus descargas, con su pestaña.
    fn take_kept_views(&mut self) -> Vec<(u64, WebView)> {
        std::mem::take(&mut self.kept)
    }

    /// Las descargas que llegaron a su estado final y aún no se guardaron, listas para la base.
    /// Cada una sale una sola vez.
    fn take_finished(&mut self, at: i64) -> Vec<NewDownload> {
        let mut out = Vec::new();
        for entry in &mut self.entries {
            let Some(state) = saved_state(entry.item.status) else {
                continue;
            };
            // Una que falló puede reanudarse y terminar: la base cambia una fila por la otra.
            let news = match entry.saved {
                None => true,
                Some((before, _)) => before != state && state == SavedState::Completed,
            };
            if !news {
                continue;
            }
            entry.saved = Some((state, at));
            let file_name = entry.item.file_name.clone();
            out.push(NewDownload {
                file_name: if file_name.is_empty() {
                    FALLBACK_NAME.to_owned()
                } else {
                    file_name
                },
                path: entry.path.to_string_lossy().into_owned(),
                host: entry.item.host.clone(),
                bytes: entry.item.bytes,
                state,
                at,
            });
        }
        out
    }

    fn items(&self) -> Vec<DownloadItem> {
        self.entries.iter().map(|e| e.item.clone()).collect()
    }

    /// Carpeta de la descarga más reciente, para "Abrir la carpeta de descargas".
    fn latest_folder(&self) -> Option<PathBuf> {
        self.entries
            .iter()
            .find_map(|e| e.path.parent().map(Path::to_path_buf))
    }
}

/// Nombre del archivo de una ruta.
fn name_of(path: &Path) -> Option<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// Estado con que se guarda una descarga; `None` mientras siga viva.
fn saved_state(status: DownloadStatus) -> Option<SavedState> {
    match status {
        DownloadStatus::Completed => Some(SavedState::Completed),
        DownloadStatus::Canceled => Some(SavedState::Canceled),
        DownloadStatus::Failed(_) => Some(SavedState::Failed),
        DownloadStatus::InProgress | DownloadStatus::Paused => None,
    }
}

/// Marcas de dirección de escritura y de ancho cero: con ellas un `.exe` se ve como un `.pdf`.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
    )
}

/// La pregunta antes de conservar un archivo de tipo peligroso. «Conservar» es el botón aparte
/// de la izquierda: el principal (y Enter) descarta, igual que Esc. Lógica pura.
pub(super) fn risky_file_dialog(file_name: &str, host: &str) -> PageDialog {
    let host: String = host
        .chars()
        .filter(|c| !c.is_control() && !is_invisible(*c))
        .take(80)
        .collect();
    let from = if host.is_empty() {
        "una página sin dirección".to_owned()
    } else {
        host
    };
    PageDialog {
        title: "Este tipo de archivo puede dañar su equipo".to_owned(),
        message: format!(
            "{}\nDe: {from}\n\nConsérvelo solo si esperaba este archivo y confía en el sitio.",
            safe_file_name(file_name)
        ),
        fields: Vec::new(),
        confirm: "Descartar",
        cancel: None,
        extra: Some("Conservar"),
        own: false,
        timeout: None,
    }
}

/// Nombre de archivo seguro a partir del que propone el sitio: solo el último tramo (sin
/// carpetas ni `..`), sin caracteres que Windows no admite ni de control, sin puntos ni espacios
/// al final, sin nombres reservados (`CON`, `NUL`…) y de largo acotado. Nunca vacío.
pub(super) fn safe_file_name(name: &str) -> String {
    let last = name.rsplit(['\\', '/']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .filter(|c| {
            !c.is_control()
                && !is_invisible(*c)
                && !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')
        })
        .collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']);
    // Lo que se recorta es el nombre: sin la extensión no se sabría qué es.
    let (base, ext) = match cleaned.rfind('.') {
        Some(dot) if dot > 0 && cleaned[dot..].chars().count() <= MAX_EXT_CHARS => {
            cleaned.split_at(dot)
        }
        _ => (cleaned, ""),
    };
    let room = MAX_NAME_CHARS - ext.chars().count();
    let base: String = base.chars().take(room).collect();
    let cleaned = if ext.is_empty() {
        base.trim_end_matches(['.', ' ']).to_owned()
    } else {
        format!("{base}{ext}")
    };
    if cleaned.is_empty() {
        return FALLBACK_NAME.to_owned();
    }
    let stem = cleaned.split('.').next().unwrap_or("").trim_end();
    let reserved = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
            | "CONIN$"
            | "CONOUT$"
    );
    if reserved {
        format!("_{cleaned}")
    } else {
        cleaned
    }
}

/// Ruta libre dentro de `folder` para `name`: el propio nombre o, si ya existe, `nombre (1).ext`,
/// `nombre (2).ext`… Mira a lo sumo [`MAX_NAME_TRIES`] nombres con `exists`; si todos están
/// ocupados devuelve `None` (y se deja al motor elegir). Lógica pura: `exists` es quien toca el
/// disco.
fn unique_path(folder: &Path, name: &str, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    for n in 0..MAX_NAME_TRIES {
        let candidate = if n == 0 {
            folder.join(name)
        } else {
            folder.join(format!("{stem} ({n}){ext}"))
        };
        if !exists(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Estado de la lista a partir del del motor. Lógica pura.
fn status_from(state: DownloadState) -> DownloadStatus {
    match state {
        DownloadState::InProgress => DownloadStatus::InProgress,
        DownloadState::Completed => DownloadStatus::Completed,
        DownloadState::Interrupted(InterruptReason::Paused) => DownloadStatus::Paused,
        DownloadState::Interrupted(InterruptReason::Canceled) => DownloadStatus::Canceled,
        DownloadState::Interrupted(reason) => DownloadStatus::Failed(match reason {
            InterruptReason::Network => DownloadFailure::Network,
            InterruptReason::Server => DownloadFailure::Server,
            InterruptReason::File => DownloadFailure::File,
            InterruptReason::NoSpace => DownloadFailure::NoSpace,
            InterruptReason::Blocked => DownloadFailure::Blocked,
            InterruptReason::Shutdown => DownloadFailure::Closed,
            InterruptReason::Paused
            | InterruptReason::Canceled
            | InterruptReason::Crashed
            | InterruptReason::Other => DownloadFailure::Other,
        }),
    }
}

/// Opciones de la vista que enciende esta pieza (descargas propias y Ctrl+P propio) sobre las
/// que ya traiga `options`. Función aparte para que quien encienda las demás las combine.
pub(super) fn ui_options_descargas_imprimir(options: UiOptions) -> UiOptions {
    UiOptions {
        downloads: true,
        print_shortcut: true,
        ..options
    }
}

/// Carpeta de descargas del perfil de Windows, si no hay ninguna descarga de la que sacarla.
fn default_downloads_folder() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("Downloads"))
}

impl App {
    /// Atiende las descargas y el atajo de imprimir. Devuelve el evento si no es de esta pieza.
    pub(super) fn on_ui_event_descargas_imprimir(
        &mut self,
        id: TabId,
        event: UiEvent,
    ) -> Option<UiEvent> {
        match event {
            UiEvent::Download(request) => {
                // Una pestaña cerrada solo termina lo que ya bajaba: no empieza nada nuevo.
                if self.strip.get(id).is_none() {
                    request.cancel();
                    return None;
                }
                let info = request.info.clone();
                let destination = self.download_destination(&info.path, &info.file_name);
                let path = match &destination {
                    Destination::Save(path) => path.clone(),
                    Destination::Engine | Destination::Cancel => PathBuf::from(&info.path),
                };
                // El nombre con que de verdad se guarda («informe (1).pdf»).
                let file_name = name_of(&path).unwrap_or(info.file_name);
                match destination {
                    // La persona cerró el diálogo de guardar: no se descarga ni se anota.
                    Destination::Cancel => {
                        request.cancel();
                        return None;
                    }
                    // En la ruta que propone el motor: lo que el motor y SmartScreen hacen con
                    // un archivo peligroso no se toca desde aquí.
                    Destination::Engine => request.accept(),
                    Destination::Save(path) => request.save_to(&path),
                }
                self.downloads
                    .add(id.get(), info.id, file_name, info.host, info.total, path);
                self.fill_download_icons();
                self.refresh_downloads();
                None
            }
            UiEvent::DownloadProgress(progress) => {
                if let Some(item) = self.downloads.apply_progress(id.get(), &progress) {
                    // Al terminar pudo cambiar de nombre, y con él de tipo.
                    let has_icon = item.icon.is_some();
                    let known = self.window.update_download(item);
                    let icon_found = !has_icon && self.fill_download_icons();
                    if !known || icon_found {
                        self.refresh_downloads();
                    }
                }
                self.save_finished_downloads();
                // Pestaña ya cerrada: con su última descarga terminada, la vista se cierra.
                if let Some(view) = self.downloads.release_idle_view(id.get()) {
                    drop(view);
                    log::info!(
                        "terminaron las descargas de una pestaña cerrada; su vista se cierra"
                    );
                }
                None
            }
            UiEvent::Shortcut(Shortcut::Print) => {
                self.open_print_screen(id);
                None
            }
            UiEvent::SaveCheck(request) => {
                self.on_save_check(id, request);
                None
            }
            other => Some(other),
        }
    }

    /// El motor revisa el tipo de un archivo que se guarda. Lo de tipo peligroso se pregunta y
    /// solo un clic en «Conservar» lo guarda (Enter, Esc o cerrar lo descartan); lo demás sigue
    /// con la revisión del motor.
    fn on_save_check(&mut self, id: TabId, request: SaveCheckRequest) {
        if !tn_shell::is_risky_kind(&request.extension) {
            request.engine();
            return;
        }
        // La pestaña se cerró mientras llegaba: nadie lo pidió a la vista.
        if self.strip.get(id).is_none() {
            request.discard();
            return;
        }
        let spec = risky_file_dialog(&request.file_name, &request.host);
        let keep = matches!(self.window.show_page_dialog(&spec), PageAnswer::Extra);
        log::info!(
            "archivo de tipo peligroso: {}",
            if keep { "conservado" } else { "descartado" }
        );
        if keep {
            request.keep();
        } else {
            request.discard();
        }
    }

    /// Dónde guardar una descarga que empieza. Lo único que toca el disco es un `exists` por
    /// nombre probado (con tope) y un `is_dir` de la carpeta elegida; el diálogo de guardar es
    /// el mismo modal de Windows que usa «Guardar como PDF».
    fn download_destination(&self, proposed: &str, file_name: &str) -> Destination {
        let name = safe_file_name(file_name);
        if self.download_prefs.ask {
            let start = self
                .download_prefs
                .folder
                .clone()
                .or_else(|| Path::new(proposed).parent().map(Path::to_path_buf));
            return match self.window.choose_save_path(start.as_deref(), &name) {
                Some(path) => Destination::Save(path),
                None => Destination::Cancel,
            };
        }
        let Some(folder) = self.download_prefs.folder.as_deref() else {
            return Destination::Engine;
        };
        // Una unidad de red caída detendría la ventana: no se mira siquiera si existe.
        if tn_shell::is_network_path(folder) || !folder.is_dir() {
            log::warn!(
                "la carpeta de descargas elegida no está en este equipo; se usa la del motor"
            );
            return Destination::Engine;
        }
        // Lo que sigue bajando aún no tiene su archivo final, pero ya tiene su nombre.
        let taken = |candidate: &Path| {
            std::iter::once(&self.downloads)
                .chain(self.parked.iter().map(|window| &window.downloads))
                .any(|list| list.is_downloading_to(candidate))
        };
        match unique_path(folder, &name, |candidate| {
            taken(candidate) || candidate.exists()
        }) {
            Some(path) => Destination::Save(path),
            None => Destination::Engine,
        }
    }

    /// Guarda en la base de la persona las descargas que acaban de llegar a su estado final.
    /// Nada de esto va al registro de texto (regla 6).
    fn save_finished_downloads(&mut self) {
        for download in self.downloads.take_finished(store_worker::now_ms()) {
            self.store.add_download(download);
        }
    }

    /// Carpeta en uso para las descargas, como texto para la página de ajustes: la elegida o, si
    /// no hay, la de Descargas del perfil de Windows (vacío si ni eso se sabe).
    pub(super) fn downloads_folder_text(&self) -> String {
        self.download_prefs
            .folder
            .clone()
            .or_else(default_downloads_folder)
            .map(|folder| folder.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Se pregunta dónde guardar cada descarga.
    pub(super) fn downloads_ask(&self) -> bool {
        self.download_prefs.ask
    }

    /// Enciende o apaga «Preguntar dónde guardar cada archivo» y lo guarda.
    pub(super) fn set_downloads_ask(&mut self, ask: bool) {
        self.download_prefs.ask = ask;
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::DownloadsAsk(ask),
        );
    }

    /// Abre el selector de carpetas de Windows y, si la persona elige una, la usa y la guarda.
    /// `true` si cambió.
    pub(super) fn pick_downloads_folder(&mut self) -> bool {
        let current = self
            .download_prefs
            .folder
            .clone()
            .or_else(default_downloads_folder);
        let Some(folder) = self
            .window
            .choose_folder("Carpeta de descargas", current.as_deref())
        else {
            return false;
        };
        if !folder.is_absolute() || tn_shell::is_network_path(&folder) {
            self.mailbox.post(AppEvent::DownloadNotice(NETWORK_FOLDER));
            return false;
        }
        self.download_prefs.folder = Some(folder.clone());
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::DownloadsFolder(Some(folder)),
        );
        true
    }

    /// Vuelve a la carpeta de siempre. `true` si había otra elegida.
    pub(super) fn reset_downloads_folder(&mut self) -> bool {
        if self.download_prefs.folder.take().is_none() {
            return false;
        }
        settings::save_in_background(
            self.paths.settings.clone(),
            settings::Change::DownloadsFolder(None),
        );
        true
    }

    /// Abre (`show` falso) o muestra en su carpeta (`show` verdadero) una descarga guardada, con
    /// la ruta que devolvió la base. `None`: la descarga ya no está o su archivo ya no existe.
    /// Pasa por el mismo camino seguro de siempre: nunca se ejecuta un programa.
    pub(super) fn open_saved_download(&mut self, path: Option<PathBuf>, show: bool) {
        let Some(path) = path else {
            self.mailbox.post(AppEvent::DownloadNotice(GONE));
            return;
        };
        if show {
            self.shell_job(move || (!tn_shell::show_in_folder(&path)).then_some(SHOW_FAILED));
        } else {
            self.open_path(path);
        }
    }

    /// Abre un archivo con su programa; los programas y guiones solo se muestran en su carpeta.
    fn open_path(&mut self, path: PathBuf) {
        self.shell_job(move || match tn_shell::open_file(&path) {
            OpenResult::Opened => None,
            OpenResult::Revealed => Some(ONLY_SHOWN),
            OpenResult::Failed => Some(OPEN_FAILED),
        });
    }

    /// Pone en la lista los iconos que ya se saben y pide los que falten. `true` si cambió.
    fn fill_download_icons(&mut self) -> bool {
        let changed = self.downloads.fill_icons(&self.file_icons);
        let missing = self.downloads.kinds_without_icon();
        self.ask_file_icons(missing.iter().map(String::as_str));
        changed
    }

    /// Llegaron iconos: si alguno es de esta lista, la ventana lo muestra.
    pub(super) fn refresh_downloads_if_icons(&mut self) {
        if self.downloads.fill_icons(&self.file_icons) {
            self.refresh_downloads();
        }
    }

    /// Entrega la lista a la ventana (que solo repinta si algo visible cambió).
    fn refresh_downloads(&self) {
        self.window.set_downloads(self.downloads.items());
    }

    /// La pestaña `id` se va a cerrar. Si tiene descargas bajando o en pausa, su vista sale de
    /// la franja y sigue oculta, silenciada y con poca memoria hasta que terminen (ver el
    /// comienzo del módulo). Una vista que aún se crea no tiene descargas.
    pub(super) fn keep_downloading(&mut self, id: TabId) {
        if !self.downloads.has_live(id.get())
            || !matches!(self.slots.get(&id), Some(Slot::Ready(_)))
        {
            return;
        }
        let Some(Slot::Ready(view)) = self.slots.remove(&id) else {
            return;
        };
        for result in [
            view.set_visible(false),
            view.set_muted(true),
            view.set_low_memory(true),
        ] {
            if let Err(err) = result {
                log::warn!("vista que sigue por sus descargas: {err}");
            }
        }
        log::info!(
            "pestaña cerrada con descargas en curso: su vista sigue oculta hasta que terminen"
        );
        self.downloads.kept.push((id.get(), view));
    }

    /// Cierra las vistas que seguían por sus descargas (se cierra su ventana o murió el motor):
    /// lo que bajaba queda interrumpido y así se anota.
    pub(super) fn release_kept_downloads(&mut self) {
        let kept = self.downloads.take_kept_views();
        if kept.is_empty() {
            return;
        }
        for (tab, view) in kept {
            drop(view);
            self.downloads.tab_closed(tab);
        }
        self.refresh_downloads();
        self.save_finished_downloads();
    }

    /// ¿Sigue la vista de la pestaña cerrada `id` en esta ventana por sus descargas?
    pub(super) fn keeps_download_view(&self, id: TabId) -> bool {
        self.downloads.keeps_view(id.get())
    }

    /// La pestaña `id` se cerró: sus descargas en curso quedan interrumpidas, salvo que su vista
    /// siga para terminarlas.
    pub(super) fn forget_downloads_of(&mut self, id: TabId) {
        if self.downloads.keeps_view(id.get()) {
            return;
        }
        if self.downloads.tab_closed(id.get()) {
            self.refresh_downloads();
            self.save_finished_downloads();
        }
    }

    /// La persona pulsó un botón del panel de descargas.
    pub(super) fn on_download_action(&mut self, id: u64, action: DownloadAction) {
        match action {
            DownloadAction::OpenFolder => self.open_downloads_folder(),
            DownloadAction::OpenPage => self.open_internal(tn_pages::DOWNLOADS_URL),
            DownloadAction::Remove => {
                if self.downloads.remove(id) {
                    self.refresh_downloads();
                }
            }
            DownloadAction::Open => self.open_download(id),
            DownloadAction::ShowInFolder => {
                let Some(path) = self.finished_path(id) else {
                    return;
                };
                self.shell_job(move || (!tn_shell::show_in_folder(&path)).then_some(SHOW_FAILED));
            }
            DownloadAction::Pause | DownloadAction::Resume | DownloadAction::Cancel => {
                self.control_download(id, action);
            }
        }
    }

    /// Ruta de una descarga terminada (solo de esas se abre o se muestra algo).
    fn finished_path(&self, id: u64) -> Option<PathBuf> {
        let entry = self.downloads.find(id)?;
        (entry.item.status == DownloadStatus::Completed).then(|| entry.path.clone())
    }

    fn open_download(&mut self, id: u64) {
        let Some(path) = self.finished_path(id) else {
            return;
        };
        self.open_path(path);
    }

    /// Abre la carpeta de descargas: la que eligió la persona o, si no, la de la descarga más
    /// reciente y, si tampoco, la de Descargas del perfil de Windows.
    pub(super) fn open_downloads_folder(&mut self) {
        let folder = self
            .download_prefs
            .folder
            .clone()
            .or_else(|| self.downloads.latest_folder())
            .or_else(default_downloads_folder);
        self.shell_job(move || {
            let opened = folder.is_some_and(|f| tn_shell::open_folder(&f));
            (!opened).then_some(FOLDER_FAILED)
        });
    }

    /// Abre la pantalla de Windows donde se elige el navegador predeterminado.
    pub(super) fn open_default_apps(&mut self) {
        self.shell_job(|| (!tn_shell::open_default_apps()).then_some(DEFAULT_APPS_FAILED));
    }

    /// Quita de la lista de la sesión, en todas las ventanas, lo que terminó desde `since`: la
    /// persona borró su historial o vació sus descargas. Los archivos no se tocan.
    pub(super) fn forget_finished_downloads(&mut self, since: i64) {
        self.each_window(|app| {
            if app.downloads.forget_finished(since) {
                app.refresh_downloads();
            }
        });
    }

    /// Corre una orden a Windows en su propio hilo de un disparo: abrir un programa o el
    /// Explorador puede tardar segundos y en el hilo de interfaz congelaba la ventana.
    fn shell_job(&mut self, work: impl FnOnce() -> Option<&'static str> + Send + 'static) {
        if self.downloads.shell_jobs.len() >= MAX_SHELL_JOBS {
            return;
        }
        let (tx, rx) = channel();
        let waker = self.waker;
        let spawned = std::thread::Builder::new()
            .name("abrir-descarga".into())
            .spawn(move || {
                // Si la aplicación ya se fue, nadie lo recoge: no importa.
                let _ = tx.send(work());
                waker.wake();
            });
        match spawned {
            Ok(_) => self.downloads.shell_jobs.push(rx),
            Err(err) => log::warn!("no se pudo crear el hilo de abrir descargas: {err}"),
        }
    }

    /// Recoge las órdenes a Windows que terminaron en cualquier ventana.
    pub(super) fn poll_shell_jobs(&mut self) {
        if self
            .parked
            .iter()
            .all(|w| w.downloads.shell_jobs.is_empty())
        {
            self.collect_shell_jobs();
        } else {
            self.each_window(Self::collect_shell_jobs);
        }
    }

    /// Las de esta ventana: deja en la cola lo que haya que decir.
    fn collect_shell_jobs(&mut self) {
        let mailbox = &self.mailbox;
        self.downloads
            .shell_jobs
            .retain(|job| match job.try_recv() {
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) | Ok(None) => false,
                Ok(Some(text)) => {
                    mailbox.post(AppEvent::DownloadNotice(text));
                    false
                }
            });
    }

    /// Pausar, reanudar o cancelar: lo hace la vista que inició la descarga. El resultado llega
    /// como un avance del motor, que es el que cambia la lista.
    fn control_download(&mut self, id: u64, action: DownloadAction) {
        let Some((tab, view_id)) = self.downloads.find(id).map(|e| (e.tab, e.view_id)) else {
            return;
        };
        let view = self
            .slots
            .iter()
            .find_map(|(tab_id, slot)| match slot {
                Slot::Ready(view) if tab_id.get() == tab => Some(view),
                _ => None,
            })
            .or_else(|| self.downloads.kept_view(tab));
        let Some(view) = view else {
            // La vista ya no existe (pestaña cerrada o descartada): la descarga se perdió.
            self.downloads.mark_closed(id);
            self.refresh_downloads();
            self.save_finished_downloads();
            return;
        };
        let result = match action {
            DownloadAction::Pause => view.download_pause(view_id),
            DownloadAction::Resume => view.download_resume(view_id),
            _ => view.download_cancel(view_id),
        };
        if let Err(err) = result {
            // Ya terminó o el motor no la reconoce: el próximo avance (o ninguno) la deja bien.
            log::warn!("el motor rechazó la orden sobre una descarga: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tn_webview::PermissionKind;

    #[test]
    fn el_archivo_peligroso_solo_se_conserva_con_su_boton() {
        let d = risky_file_dialog("instalador\u{202E}fdp.exe", "descargas.example");
        assert_eq!(d.extra, Some("Conservar"));
        assert_eq!(d.confirm, "Descartar");
        assert_eq!(d.cancel, None);
        assert!(d.fields.is_empty());
        assert!(!d.own);
        // El nombre sin la marca que lo haría pasar por un PDF, y el sitio a la vista.
        assert!(
            d.message
                .starts_with("instaladorfdp.exe\nDe: descargas.example")
        );
        let sin_sitio = risky_file_dialog("a.msi", "\u{7}");
        assert!(sin_sitio.message.contains("De: una página sin dirección"));
    }

    fn start(list: &mut Downloads, tab: u64, view_id: u64, total: Option<u64>) -> u64 {
        list.add(
            tab,
            view_id,
            format!("archivo{view_id}.zip"),
            "descargas.example".to_owned(),
            total,
            PathBuf::from(format!(r"C:\Users\ana\Downloads\archivo{view_id}.zip")),
        )
    }

    fn progress(id: u64, bytes: u64, state: DownloadState, path: &str) -> DownloadProgress {
        DownloadProgress {
            id,
            bytes,
            total: Some(1000),
            state,
            path: path.to_owned(),
        }
    }

    #[test]
    fn la_descarga_nueva_va_primero_y_empieza_en_curso() {
        let mut list = Downloads::default();
        let a = start(&mut list, 1, 1, Some(1000));
        let b = start(&mut list, 1, 2, None);
        assert_ne!(a, b);
        let items = list.items();
        assert_eq!(items[0].id, b);
        assert_eq!(items[1].id, a);
        assert_eq!(items[0].status, DownloadStatus::InProgress);
        assert_eq!(items[0].bytes, 0);
    }

    #[test]
    fn el_avance_actualiza_solo_su_descarga() {
        let mut list = Downloads::default();
        let a = start(&mut list, 1, 1, Some(1000));
        let b = start(&mut list, 2, 1, Some(1000));
        // Mismo identificador de vista en otra pestaña: no se confunden.
        assert!(
            list.apply_progress(2, &progress(1, 400, DownloadState::InProgress, ""))
                .is_some()
        );
        assert_eq!(list.find(a).unwrap().item.bytes, 0);
        assert_eq!(list.find(b).unwrap().item.bytes, 400);
        // Un avance igual no cambia nada.
        assert!(
            list.apply_progress(2, &progress(1, 400, DownloadState::InProgress, ""))
                .is_none()
        );
        // Una descarga desconocida se ignora.
        assert!(
            list.apply_progress(9, &progress(1, 1, DownloadState::InProgress, ""))
                .is_none()
        );
    }

    #[test]
    fn al_terminar_queda_la_ruta_final_del_motor() {
        let mut list = Downloads::default();
        let a = start(&mut list, 1, 1, Some(1000));
        let final_path = r"C:\Users\ana\Downloads\archivo1 (1).zip";
        assert!(
            list.apply_progress(1, &progress(1, 1000, DownloadState::Completed, final_path))
                .is_some()
        );
        let entry = list.find(a).unwrap();
        assert_eq!(entry.item.status, DownloadStatus::Completed);
        assert_eq!(entry.path, PathBuf::from(final_path));
    }

    #[test]
    fn los_estados_del_motor_se_traducen_con_su_motivo() {
        use InterruptReason::*;
        assert_eq!(
            status_from(DownloadState::InProgress),
            DownloadStatus::InProgress
        );
        assert_eq!(
            status_from(DownloadState::Completed),
            DownloadStatus::Completed
        );
        assert_eq!(
            status_from(DownloadState::Interrupted(Paused)),
            DownloadStatus::Paused
        );
        assert_eq!(
            status_from(DownloadState::Interrupted(Canceled)),
            DownloadStatus::Canceled
        );
        for (reason, why) in [
            (Network, DownloadFailure::Network),
            (Server, DownloadFailure::Server),
            (File, DownloadFailure::File),
            (NoSpace, DownloadFailure::NoSpace),
            (Blocked, DownloadFailure::Blocked),
            (Shutdown, DownloadFailure::Closed),
            (Crashed, DownloadFailure::Other),
            (Other, DownloadFailure::Other),
        ] {
            assert_eq!(
                status_from(DownloadState::Interrupted(reason)),
                DownloadStatus::Failed(why),
                "{reason:?}"
            );
        }
    }

    #[test]
    fn lo_que_marca_el_motor_como_bloqueado_se_muestra_como_tal() {
        let mut list = Downloads::default();
        let a = start(&mut list, 1, 1, Some(1000));
        list.apply_progress(
            1,
            &progress(
                1,
                10,
                DownloadState::Interrupted(InterruptReason::Blocked),
                "",
            ),
        );
        let status = list.find(a).unwrap().item.status;
        assert_eq!(status, DownloadStatus::Failed(DownloadFailure::Blocked));
        assert!(tn_shell::download_actions(status).contains(&DownloadAction::Remove));
        assert!(!tn_shell::download_actions(status).contains(&DownloadAction::Open));
    }

    #[test]
    fn solo_se_quita_lo_que_ya_no_corre() {
        let mut list = Downloads::default();
        let a = start(&mut list, 1, 1, Some(1000));
        assert!(!list.remove(a), "una descarga en curso no se quita");
        list.apply_progress(1, &progress(1, 1000, DownloadState::Completed, ""));
        assert!(list.remove(a));
        assert!(list.items().is_empty());
        assert!(!list.remove(a));
    }

    #[test]
    fn la_lista_guarda_las_ultimas_cincuenta_y_no_pierde_las_vivas() {
        let mut list = Downloads::default();
        let viva = start(&mut list, 1, 0, None);
        for n in 1..=60 {
            let id = start(&mut list, 1, n, Some(10));
            list.apply_progress(1, &progress(n, 10, DownloadState::Completed, ""));
            let _ = id;
        }
        let items = list.items();
        assert_eq!(items.len(), tn_shell::MAX_DOWNLOADS);
        // La viva más vieja sigue ahí aunque pasó del tope; cayeron las terminadas más viejas.
        assert!(items.iter().any(|i| i.id == viva));
        assert!(items.iter().all(|i| i.id == viva || i.id > 10));
    }

    #[test]
    fn cerrar_la_pestana_interrumpe_lo_que_corria_en_ella() {
        let mut list = Downloads::default();
        let a = start(&mut list, 1, 1, Some(1000));
        let b = start(&mut list, 2, 1, Some(1000));
        let c = start(&mut list, 1, 2, Some(1000));
        list.apply_progress(1, &progress(2, 1000, DownloadState::Completed, ""));
        assert!(list.tab_closed(1));
        assert_eq!(
            list.find(a).unwrap().item.status,
            DownloadStatus::Failed(DownloadFailure::Closed)
        );
        // La terminada de esa pestaña y las de otras pestañas no cambian.
        assert_eq!(list.find(c).unwrap().item.status, DownloadStatus::Completed);
        assert_eq!(
            list.find(b).unwrap().item.status,
            DownloadStatus::InProgress
        );
        assert!(!list.tab_closed(1), "ya no hay nada vivo");
    }

    #[test]
    fn solo_lo_que_baja_o_esta_en_pausa_retiene_la_vista_de_una_pestana_cerrada() {
        let mut list = Downloads::default();
        let a = start(&mut list, 1, 1, Some(1000));
        start(&mut list, 2, 1, Some(1000));
        assert!(list.has_live(1));
        list.apply_progress(
            1,
            &progress(
                1,
                10,
                DownloadState::Interrupted(InterruptReason::Paused),
                "",
            ),
        );
        assert!(list.has_live(1), "una pausa sigue viva");
        list.apply_progress(1, &progress(1, 1000, DownloadState::Completed, "a.pdf"));
        assert_eq!(list.find(a).unwrap().item.status, DownloadStatus::Completed);
        assert!(!list.has_live(1));
        assert!(list.has_live(2), "las de otra pestaña no cuentan");
        assert!(!list.has_live(3));
        // Sin vista retenida no hay nada que soltar.
        assert!(!list.keeps_view(1));
        assert!(list.release_idle_view(1).is_none());
        assert!(list.take_kept_views().is_empty());
    }

    #[test]
    fn al_llegar_al_estado_final_sale_una_sola_vez_para_la_base() {
        let mut list = Downloads::default();
        let a = start(&mut list, 1, 1, Some(1000));
        let b = start(&mut list, 1, 2, Some(1000));
        let c = start(&mut list, 2, 1, Some(1000));
        let _ = (a, b, c);
        // Nada terminó: nada que guardar. En pausa tampoco es final.
        assert!(list.take_finished(5).is_empty());
        list.apply_progress(
            1,
            &progress(
                2,
                10,
                DownloadState::Interrupted(InterruptReason::Paused),
                "",
            ),
        );
        assert!(list.take_finished(5).is_empty());
        // Una termina (con el nombre final que le dio el motor), otra falla, otra se cancela.
        let final_path = r"C:\Users\ana\Downloads\archivo1 (1).zip";
        list.apply_progress(1, &progress(1, 1000, DownloadState::Completed, final_path));
        list.apply_progress(
            1,
            &progress(
                2,
                10,
                DownloadState::Interrupted(InterruptReason::Network),
                "",
            ),
        );
        list.apply_progress(
            2,
            &progress(
                1,
                5,
                DownloadState::Interrupted(InterruptReason::Canceled),
                "",
            ),
        );
        let mut saved = list.take_finished(77);
        saved.sort_by(|x, y| x.file_name.cmp(&y.file_name));
        assert_eq!(saved.len(), 3);
        assert_eq!(saved[0].file_name, "archivo1 (1).zip");
        assert_eq!(saved[0].state, SavedState::Completed);
        assert_eq!(saved[0].path, final_path);
        assert_eq!(saved[0].host, "descargas.example");
        assert_eq!(saved[0].bytes, 1000);
        assert_eq!(saved[0].at, 77);
        assert_eq!(saved[1].file_name, "archivo1.zip");
        assert_eq!(saved[1].state, SavedState::Canceled);
        assert_eq!(saved[2].file_name, "archivo2.zip");
        assert_eq!(saved[2].state, SavedState::Failed);
        // Ya salieron: no se repiten aunque llegue otro avance.
        list.apply_progress(1, &progress(1, 1000, DownloadState::Completed, final_path));
        assert!(list.take_finished(78).is_empty());
        // La que falló se reanuda y termina: sale otra vez, ahora como completa.
        list.apply_progress(1, &progress(2, 50, DownloadState::InProgress, ""));
        assert!(list.take_finished(79).is_empty());
        list.apply_progress(1, &progress(2, 100, DownloadState::Completed, final_path));
        let again = list.take_finished(80);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].state, SavedState::Completed);
        assert!(list.take_finished(81).is_empty());
    }

    #[test]
    fn el_destino_de_una_descarga_en_marcha_cuenta_como_ocupado() {
        let mut list = Downloads::default();
        let id = start(&mut list, 1, 1, None);
        let path = list.find(id).map(|e| e.path.clone()).unwrap();
        assert!(list.is_downloading_to(&path));
        assert!(!list.is_downloading_to(Path::new("otro.zip")));
        list.mark_closed(id);
        assert!(!list.is_downloading_to(&path));
    }

    #[test]
    fn cerrar_la_pestana_guarda_lo_que_quedo_interrumpido() {
        let mut list = Downloads::default();
        start(&mut list, 1, 1, Some(1000));
        assert!(list.tab_closed(1));
        let saved = list.take_finished(1);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].state, SavedState::Failed);
    }

    #[test]
    fn vaciar_la_lista_deja_lo_que_sigue_bajando() {
        let mut list = Downloads::default();
        let add = |list: &mut Downloads, view: u64| {
            list.add(
                1,
                view,
                "a.pdf".into(),
                "sitio.test".into(),
                None,
                PathBuf::from("a.pdf"),
            )
        };
        let done = add(&mut list, 1);
        let live = add(&mut list, 2);
        assert!(!list.forget_finished(i64::MIN), "nada terminó todavía");
        list.mark_closed(done);
        assert_eq!(list.take_finished(50).len(), 1);
        assert!(
            !list.forget_finished(51),
            "terminó antes de lo que se borra"
        );
        assert!(list.forget_finished(50));
        assert!(list.find(done).is_none());
        assert!(list.find(live).is_some());
    }

    #[test]
    fn el_nombre_propuesto_se_sanea_antes_de_usarlo_en_una_carpeta() {
        assert_eq!(safe_file_name("informe.pdf"), "informe.pdf");
        // Solo el último tramo: nada de carpetas ni de salirse con `..`.
        assert_eq!(safe_file_name(r"..\..\Windows\system.ini"), "system.ini");
        assert_eq!(safe_file_name("../../etc/pasa"), "pasa");
        assert_eq!(safe_file_name(r"C:\Users\ana\a.zip"), "a.zip");
        // Caracteres que Windows no admite y de control.
        assert_eq!(safe_file_name("a<b>c:d\"e|f?g*h.txt"), "abcdefgh.txt");
        assert_eq!(safe_file_name("lin\nea\t.txt"), "linea.txt");
        // Puntos y espacios del final, vacíos y solo puntos.
        assert_eq!(safe_file_name("nombre. . "), "nombre");
        for vacio in ["", "   ", "..", "...", "\\", "/", "<>"] {
            assert_eq!(safe_file_name(vacio), FALLBACK_NAME, "{vacio:?}");
        }
        // Nombres reservados de Windows.
        assert_eq!(safe_file_name("CON"), "_CON");
        assert_eq!(safe_file_name("nul.txt"), "_nul.txt");
        assert_eq!(safe_file_name("com1.log"), "_com1.log");
        assert_eq!(safe_file_name("console.txt"), "console.txt");
        // Largo acotado.
        let largo = format!("{}.zip", "ñ".repeat(400));
        let corto = safe_file_name(&largo);
        assert_eq!(corto.chars().count(), MAX_NAME_CHARS);
        assert!(corto.ends_with(".zip"), "la extensión no se pierde");
        let sin_extension = format!("a.{}", "b".repeat(400));
        assert_eq!(
            safe_file_name(&sin_extension).chars().count(),
            MAX_NAME_CHARS
        );
        // Marcas que cambian cómo se lee el nombre, y reservados con espacio o de consola.
        assert_eq!(safe_file_name("informe\u{202E}fdp.exe"), "informefdp.exe");
        assert_eq!(safe_file_name("NUL .txt"), "_NUL .txt");
        assert_eq!(safe_file_name("conout$"), "_conout$");
    }

    #[test]
    fn el_nombre_libre_no_pisa_archivos_y_prueba_un_numero_acotado_de_nombres() {
        let folder = Path::new(r"D:\Descargas");
        let libre = unique_path(folder, "a.zip", |_| false).unwrap();
        assert_eq!(libre, folder.join("a.zip"));
        let ocupados = [folder.join("a.zip"), folder.join("a (1).zip")];
        let otro = unique_path(folder, "a.zip", |p| ocupados.iter().any(|o| o == p)).unwrap();
        assert_eq!(otro, folder.join("a (2).zip"));
        // Sin extensión y con nombre que empieza por punto.
        let ocupado = [folder.join("LEEME")];
        assert_eq!(
            unique_path(folder, "LEEME", |p| ocupado.iter().any(|o| o == p)).unwrap(),
            folder.join("LEEME (1)")
        );
        let ocupado = [folder.join(".gitignore")];
        assert_eq!(
            unique_path(folder, ".gitignore", |p| ocupado.iter().any(|o| o == p)).unwrap(),
            folder.join(".gitignore (1)")
        );
        // Con todo ocupado se rinde después de MAX_NAME_TRIES comprobaciones, ni una más.
        let calls = std::cell::Cell::new(0);
        let none = unique_path(folder, "a.zip", |_| {
            calls.set(calls.get() + 1);
            true
        });
        assert_eq!(none, None);
        assert_eq!(calls.get(), MAX_NAME_TRIES);
    }

    #[test]
    fn la_carpeta_de_descargas_sale_de_la_descarga_mas_reciente() {
        let mut list = Downloads::default();
        assert_eq!(list.latest_folder(), None);
        start(&mut list, 1, 1, None);
        assert_eq!(
            list.latest_folder(),
            Some(PathBuf::from(r"C:\Users\ana\Downloads"))
        );
    }

    #[test]
    fn solo_se_abre_lo_terminado() {
        let mut list = Downloads::default();
        let a = start(&mut list, 1, 1, Some(1000));
        assert_eq!(
            list.find(a)
                .map(|e| e.item.status == DownloadStatus::Completed),
            Some(false)
        );
        for status in [
            DownloadStatus::InProgress,
            DownloadStatus::Paused,
            DownloadStatus::Canceled,
            DownloadStatus::Failed(DownloadFailure::File),
        ] {
            assert!(!tn_shell::download_actions(status).contains(&DownloadAction::Open));
        }
    }

    #[test]
    fn las_opciones_encienden_descargas_e_imprimir_sin_apagar_lo_demas() {
        let off = ui_options_descargas_imprimir(UiOptions::default());
        assert!(off.downloads && off.print_shortcut);
        assert!(!off.context_menu && !off.dialogs && !off.find_shortcuts);
        let on = ui_options_descargas_imprimir(UiOptions {
            context_menu: true,
            find_shortcuts: true,
            ..UiOptions::default()
        });
        assert!(on.downloads && on.print_shortcut && on.context_menu && on.find_shortcuts);
    }

    /// Hallazgo de la Etapa 10: la segunda descarga automática de un sitio pide el permiso
    /// `MultipleDownloads`. Pasa por el aviso de permisos propio (no por el de Edge): se le
    /// pregunta a la persona y se dice en español qué pide el sitio.
    #[test]
    fn varias_descargas_a_la_vez_pasan_por_el_aviso_de_permisos_propio() {
        assert!(PermissionKind::MultipleDownloads.asks_person());
        let prompt = super::super::permisos_flow::prompt_for(
            "descargas.example",
            &[PermissionKind::MultipleDownloads],
        );
        assert_eq!(prompt.host, "descargas.example");
        assert_eq!(prompt.lines, ["Descargar varios archivos a la vez"]);
        assert!(super::super::permisos_flow::fits(
            &[PermissionKind::MultipleDownloads],
            PermissionKind::Camera
        ));
    }
}

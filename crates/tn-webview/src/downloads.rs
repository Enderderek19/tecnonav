//! Descargas propias (`DownloadStarting` y los eventos de `DownloadOperation`).
//!
//! Con [`crate::UiOptions::downloads`] el motor no muestra su globo de descargas (`Handled`);
//! la aplicación recibe cada descarga nueva con un responder (guardar donde diga ella o
//! cancelar) y después el avance por eventos del propio motor (`BytesReceivedChanged`,
//! `StateChanged`): sin sondeos ni temporizadores. Abrir el archivo y mostrarlo en su carpeta
//! no están aquí: son del shell.
//!
//! Los archivos de tipo peligroso (`SaveFileSecurityCheckStarting`): el motor los retiene hasta
//! que alguien pulse «Conservar» en su globo, que con las descargas propias no sale, y la
//! descarga quedaba en curso sin fin. La aplicación recibe cada revisión con un responder:
//! conservar (el motor no vuelve a preguntar), descartar o dejarla al motor.
//!
//! Registros: nunca el nombre del archivo, la ruta ni la dirección (regla 6).

use std::{
    cell::RefCell,
    collections::HashMap,
    fmt,
    path::{Component, Path},
    rc::Rc,
};

use webview2_com::{
    BytesReceivedChangedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2DownloadOperation, ICoreWebView2DownloadStartingEventArgs,
        ICoreWebView2SaveFileSecurityCheckStartingEventArgs,
    },
    StateChangedEventHandler,
};
use windows::{Win32::Foundation::E_INVALIDARG, core::HSTRING};

use crate::{Error, Result, Shared, UiEvent, host_of, read_string};

/// Cada cuántos bytes nuevos se avisa el avance, como mínimo (el estado siempre se avisa).
const PROGRESS_STEP: u64 = 64 * 1024;
/// En una descarga grande se avisa cada 1/200 de ella: es el paso de la barra del panel. Con un
/// paso fijo, una descarga rápida avisaba cientos de veces por segundo sin cambiar nada a la vista.
const PROGRESS_PARTS: u64 = 200;

/// Por qué una descarga quedó interrumpida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptReason {
    /// La persona la pausó (se puede reanudar).
    Paused,
    /// La persona la canceló.
    Canceled,
    /// Se cerró el navegador.
    Shutdown,
    /// Falló la red.
    Network,
    /// Falló o rechazó el servidor.
    Server,
    /// No se pudo escribir el archivo (permisos, nombre, tamaño, falla del disco).
    File,
    /// Sin espacio en el disco.
    NoSpace,
    /// El motor la bloqueó (software malicioso, política o revisión de seguridad).
    Blocked,
    /// Se cayó el proceso de descargas.
    Crashed,
    Other,
}

impl InterruptReason {
    /// A partir de `COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON`. Lógica pura.
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            28 => Self::Paused,
            26 => Self::Canceled,
            27 => Self::Shutdown,
            12..=16 => Self::Network,
            17..=25 => Self::Server,
            3 => Self::NoSpace,
            6 | 8 | 9 | 11 => Self::Blocked,
            1 | 2 | 4 | 5 | 7 | 10 => Self::File,
            29 => Self::Crashed,
            _ => Self::Other,
        }
    }
}

/// Estado de una descarga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    InProgress,
    Interrupted(InterruptReason),
    Completed,
}

impl DownloadState {
    /// A partir de `COREWEBVIEW2_DOWNLOAD_STATE` (0 en curso, 1 interrumpida, 2 terminada) y el
    /// motivo crudo. Lógica pura.
    pub fn from_raw(state: i32, reason: i32) -> Self {
        match state {
            2 => Self::Completed,
            1 => Self::Interrupted(InterruptReason::from_raw(reason)),
            _ => Self::InProgress,
        }
    }

    /// ¿Ya no va a cambiar sin que la persona haga algo? Una pausa se reanuda; un fallo de red
    /// puede reanudarse (`CanResume`), por eso solo lo no reanudable cierra el seguimiento.
    pub fn is_final(self, can_resume: bool) -> bool {
        match self {
            Self::InProgress => false,
            Self::Completed => true,
            Self::Interrupted(InterruptReason::Paused) => false,
            Self::Interrupted(_) => !can_resume,
        }
    }
}

/// Datos de una descarga nueva. Nada de esto va a registros.
#[derive(Clone, PartialEq, Eq)]
pub struct DownloadInfo {
    /// Identificador propio (único en la vista); es el que reciben `download_cancel` y demás.
    pub id: u64,
    /// Nombre de archivo propuesto.
    pub file_name: String,
    /// Ruta final propuesta por el motor (carpeta de descargas del perfil).
    pub path: String,
    /// Tamaño total si el servidor lo dijo.
    pub total: Option<u64>,
    /// Tipo MIME declarado.
    pub mime: String,
    /// Host de la dirección de origen.
    pub host: String,
}

impl fmt::Debug for DownloadInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DownloadInfo")
            .field("id", &self.id)
            .finish()
    }
}

/// Avance de una descarga.
#[derive(Clone, PartialEq, Eq)]
pub struct DownloadProgress {
    pub id: u64,
    pub bytes: u64,
    pub total: Option<u64>,
    pub state: DownloadState,
    /// Ruta final del archivo; vacía hasta que el motor la fija.
    pub path: String,
}

impl fmt::Debug for DownloadProgress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DownloadProgress")
            .field("id", &self.id)
            .field("bytes", &self.bytes)
            .field("state", &self.state)
            .finish()
    }
}

/// ¿Toca avisar este avance? Siempre si cambió el estado o es el primero; si no, cada
/// [`PROGRESS_STEP`] bytes o cada parte de la descarga (de lo recibido, si no se sabe el total).
/// Lógica pura.
pub(crate) fn should_report(
    last: Option<(u64, DownloadState)>,
    bytes: u64,
    total: u64,
    state: DownloadState,
) -> bool {
    match last {
        None => true,
        Some((_, last_state)) if last_state != state => true,
        Some((last_bytes, _)) => {
            let step = (total.max(bytes) / PROGRESS_PARTS).max(PROGRESS_STEP);
            bytes.saturating_sub(last_bytes) >= step
        }
    }
}

/// Ruta de destino aceptable para `save_to`: absoluta, con nombre de archivo y sin `..`.
/// Lógica pura.
pub(crate) fn valid_save_path(path: &Path) -> bool {
    path.is_absolute()
        && path.file_name().is_some()
        && !path.components().any(|c| matches!(c, Component::ParentDir))
}

/// Qué hacer con una descarga que empieza.
enum Decision {
    /// Guardar en la ruta propuesta por el motor.
    Default,
    /// Guardar en esta ruta.
    SaveTo(String),
    Cancel,
}

/// Respuesta de un solo uso a una descarga nueva. Soltarla sin responder guarda en la ruta
/// propuesta (como hacía el motor).
pub struct DownloadRequest {
    pub info: DownloadInfo,
    finish: Option<Box<dyn FnOnce(Decision)>>,
}

impl DownloadRequest {
    /// Guardar en la ruta propuesta ([`DownloadInfo::path`]).
    pub fn accept(mut self) {
        self.answer(Decision::Default);
    }

    /// Guardar en `path` (absoluta, con nombre de archivo y sin `..`); si no es válida se usa
    /// la propuesta.
    pub fn save_to(mut self, path: &Path) {
        let decision = if valid_save_path(path) {
            Decision::SaveTo(path.to_string_lossy().into_owned())
        } else {
            log::warn!("ruta de descarga no válida; se usa la propuesta");
            Decision::Default
        };
        self.answer(decision);
    }

    /// No descargar.
    pub fn cancel(mut self) {
        self.answer(Decision::Cancel);
    }

    fn answer(&mut self, decision: Decision) {
        if let Some(finish) = self.finish.take() {
            finish(decision);
        }
    }
}

impl Drop for DownloadRequest {
    fn drop(&mut self) {
        if let Some(finish) = self.finish.take() {
            finish(Decision::Default);
        }
    }
}

impl fmt::Debug for DownloadRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DownloadRequest")
            .field("id", &self.info.id)
            .finish()
    }
}

/// Qué hacer con un archivo en la revisión de tipo del motor.
enum SaveCheck {
    /// Lo que el motor haga por su cuenta.
    Engine,
    /// Guardarlo sin la pregunta del motor (la persona ya respondió).
    Keep,
    /// No guardarlo.
    Discard,
}

/// El motor va a revisar el tipo de un archivo que se guarda (una descarga o «Guardar como»).
/// Responder una sola vez; soltarlo sin responder lo deja al motor, como si no hubiera
/// manejador.
pub struct SaveCheckRequest {
    /// Nombre del archivo, sin carpeta. Lo propone el sitio: no es de confianza.
    pub file_name: String,
    /// Extensión tal como la da el motor (con su punto: `.exe`).
    pub extension: String,
    /// Host de la página que lo guarda.
    pub host: String,
    finish: Option<Box<dyn FnOnce(SaveCheck)>>,
}

impl SaveCheckRequest {
    /// Conservarlo: la persona ya dijo que sí y el motor no pregunta (ni lo retiene).
    pub fn keep(mut self) {
        self.answer(SaveCheck::Keep);
    }

    /// No guardarlo: la descarga queda cancelada.
    pub fn discard(mut self) {
        self.answer(SaveCheck::Discard);
    }

    /// Lo que haga el motor con su propia política de tipos.
    pub fn engine(mut self) {
        self.answer(SaveCheck::Engine);
    }

    fn answer(&mut self, check: SaveCheck) {
        if let Some(finish) = self.finish.take() {
            finish(check);
        }
    }
}

impl Drop for SaveCheckRequest {
    fn drop(&mut self) {
        if let Some(finish) = self.finish.take() {
            finish(SaveCheck::Engine);
        }
    }
}

impl fmt::Debug for SaveCheckRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SaveCheckRequest(..)")
    }
}

/// Atiende `SaveFileSecurityCheckStarting` cuando las descargas son propias: la aplicación decide
/// con un aplazamiento. Sin descargas propias el motor muestra lo suyo y no se toca.
pub(crate) fn on_save_check(
    shared: &Rc<Shared>,
    args: &ICoreWebView2SaveFileSecurityCheckStartingEventArgs,
) {
    if !shared.ui_options.get().downloads {
        return;
    }
    // SAFETY: `args` válido en su hilo; punteros a locales vivos y `read_string` libera las
    // cadenas.
    let (extension, path, origin) = unsafe {
        (
            read_string(|out| args.FileExtension(out)).unwrap_or_default(),
            read_string(|out| args.FilePath(out)).unwrap_or_default(),
            read_string(|out| args.DocumentOriginUri(out)).unwrap_or_default(),
        )
    };
    // SAFETY: igual; el aplazamiento retiene el guardado hasta la respuesta (o el `Drop`).
    let Ok(deferral) = (unsafe { args.GetDeferral() }) else {
        return;
    };
    let reply = args.clone();
    let finish = move |check: SaveCheck| {
        // SAFETY: interfaz COM válida, usada en el hilo de interfaz que la recibió.
        unsafe {
            match check {
                SaveCheck::Engine => {}
                SaveCheck::Keep => {
                    let _ = reply.SetSuppressDefaultPolicy(true);
                }
                SaveCheck::Discard => {
                    let _ = reply.SetCancelSave(true);
                }
            }
            let _ = deferral.Complete();
        }
    };
    let request = SaveCheckRequest {
        file_name: Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        extension,
        host: host_of(&origin),
        finish: Some(Box::new(finish)),
    };
    // Sin manejador o con reentrada la petición se suelta aquí y queda al motor.
    let _ = shared.ui.with(move |h| h(UiEvent::SaveCheck(request)));
}

/// Descarga en seguimiento.
pub(crate) struct Tracked {
    operation: ICoreWebView2DownloadOperation,
    bytes_token: i64,
    state_token: i64,
    last: Option<(u64, DownloadState)>,
}

/// Descargas en seguimiento de una vista, por id propio.
#[derive(Default)]
pub(crate) struct Downloads {
    pub(crate) tracked: RefCell<HashMap<u64, Tracked>>,
    pub(crate) next_id: std::cell::Cell<u64>,
}

impl Downloads {
    /// Suelta todos los seguimientos y sus manejadores (al cerrar la vista).
    pub(crate) fn clear(&self) {
        let all: Vec<Tracked> = self.tracked.borrow_mut().drain().map(|(_, t)| t).collect();
        for t in all {
            detach(&t);
        }
    }
}

fn detach(tracked: &Tracked) {
    // SAFETY: operación COM válida en su hilo; quitar un manejador ya quitado devuelve error.
    unsafe {
        let _ = tracked
            .operation
            .remove_BytesReceivedChanged(tracked.bytes_token);
        let _ = tracked.operation.remove_StateChanged(tracked.state_token);
    }
}

/// Atiende `DownloadStarting` cuando las descargas son propias. Devuelve `true` si la tomó (con
/// aplazamiento); `false` deja el flujo normal del motor.
pub(crate) fn on_starting(
    shared: &Rc<Shared>,
    args: &ICoreWebView2DownloadStartingEventArgs,
) -> bool {
    if !shared.ui_options.get().downloads {
        return false;
    }
    // SAFETY: `args` válido en su hilo; el aplazamiento mantiene viva la descarga hasta que el
    // responder (o su `Drop`) la complete.
    let Ok(deferral) = (unsafe { args.GetDeferral() }) else {
        return false;
    };
    // SAFETY: igual que arriba.
    let Ok(operation) = (unsafe { args.DownloadOperation() }) else {
        // SAFETY: aplazamiento recién obtenido.
        let _ = unsafe { deferral.Complete() };
        return false;
    };
    // SAFETY: operación y `args` válidos en su hilo; punteros a locales
    // vivos; `read_string` libera las cadenas.
    let (path, mime, uri, total) = unsafe {
        let mut total = 0i64;
        let _ = operation.TotalBytesToReceive(&mut total);
        (
            read_string(|out| args.ResultFilePath(out)).unwrap_or_default(),
            read_string(|out| operation.MimeType(out)).unwrap_or_default(),
            read_string(|out| operation.Uri(out)).unwrap_or_default(),
            total,
        )
    };
    let id = shared.downloads.next_id.get() + 1;
    shared.downloads.next_id.set(id);
    let info = DownloadInfo {
        id,
        file_name: Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path,
        total: u64::try_from(total).ok().filter(|t| *t > 0),
        mime,
        host: host_of(&uri),
    };
    log::info!("descarga nueva: id {id}");
    let s = shared.clone();
    let reply = args.clone();
    let finish = move |decision: Decision| {
        let accepted = match &decision {
            Decision::Cancel => {
                // SAFETY: interfaz COM válida, usada en el hilo de interfaz que la recibió.
                let _ = unsafe { reply.SetCancel(true) };
                false
            }
            Decision::SaveTo(path) => {
                // SAFETY: igual; `HSTRING` vive durante la llamada y WebView2 copia el texto.
                let _ = unsafe { reply.SetResultFilePath(&HSTRING::from(path.as_str())) };
                true
            }
            Decision::Default => true,
        };
        // SAFETY: igual. `Handled` evita el globo de descargas del motor; la descarga sigue.
        unsafe {
            let _ = reply.SetHandled(true);
            let _ = deferral.Complete();
        }
        if accepted {
            track(&s, id, operation);
        }
    };
    let request = DownloadRequest {
        info,
        finish: Some(Box::new(finish)),
    };
    // Sin manejador o con reentrada la petición se suelta aquí y su `Drop` guarda en la ruta
    // propuesta.
    let _ = shared.ui.with(move |h| h(UiEvent::Download(request)));
    true
}

/// Empieza a seguir una descarga aceptada: sus eventos llegan como [`UiEvent::DownloadProgress`].
fn track(shared: &Rc<Shared>, id: u64, operation: ICoreWebView2DownloadOperation) {
    let (s, op) = (shared.clone(), operation.clone());
    let on_bytes = BytesReceivedChangedEventHandler::create(Box::new(move |_, _| {
        report(&s, id, &op);
        Ok(())
    }));
    let (s, op) = (shared.clone(), operation.clone());
    let on_state = StateChangedEventHandler::create(Box::new(move |_, _| {
        report(&s, id, &op);
        Ok(())
    }));
    let (mut bytes_token, mut state_token) = (0i64, 0i64);
    // SAFETY: operación y manejadores válidos; los tokens permiten quitarlos al terminar.
    let added = unsafe {
        operation
            .add_BytesReceivedChanged(&on_bytes, &mut bytes_token)
            .and_then(|()| operation.add_StateChanged(&on_state, &mut state_token))
    };
    if added.is_err() {
        log::warn!("no se pudo seguir la descarga {id}");
        return;
    }
    shared.downloads.tracked.borrow_mut().insert(
        id,
        Tracked {
            operation,
            bytes_token,
            state_token,
            last: None,
        },
    );
}

/// Lee el estado de la operación y avisa a la aplicación si corresponde.
fn report(shared: &Rc<Shared>, id: u64, operation: &ICoreWebView2DownloadOperation) {
    let mut received = 0i64;
    let mut total = 0i64;
    let mut raw_state = Default::default();
    let mut raw_reason = Default::default();
    // SAFETY: operación COM válida en su hilo; punteros a locales vivos.
    unsafe {
        let _ = operation.BytesReceived(&mut received);
        let _ = operation.TotalBytesToReceive(&mut total);
        let _ = operation.State(&mut raw_state);
        let _ = operation.InterruptReason(&mut raw_reason);
    }
    let bytes = u64::try_from(received).unwrap_or(0);
    let total = u64::try_from(total).unwrap_or(0);
    let state = DownloadState::from_raw(raw_state.0, raw_reason.0);
    let last = shared.downloads.tracked.borrow().get(&id).map(|t| t.last);
    let Some(last) = last else {
        return;
    };
    if !should_report(last, bytes, total, state) {
        return;
    }
    if let Some(t) = shared.downloads.tracked.borrow_mut().get_mut(&id) {
        t.last = Some((bytes, state));
    }
    let mut can_resume = windows::core::BOOL::default();
    // SAFETY: operación COM válida en su hilo.
    let _ = unsafe { operation.CanResume(&mut can_resume) };
    let done = state.is_final(can_resume.as_bool());
    let path = if matches!(state, DownloadState::Completed) {
        // SAFETY: igual; `read_string` libera la cadena.
        read_string(|out| unsafe { operation.ResultFilePath(out) }).unwrap_or_default()
    } else {
        String::new()
    };
    let event = DownloadProgress {
        id,
        bytes,
        total: (total > 0).then_some(total),
        state,
        path,
    };
    let _ = shared.ui.with(|h| h(UiEvent::DownloadProgress(event)));
    if done {
        let removed = shared.downloads.tracked.borrow_mut().remove(&id);
        if let Some(t) = removed {
            detach(&t);
        }
    }
}

/// Acción pedida sobre una descarga en seguimiento.
pub(crate) enum Action {
    Cancel,
    Pause,
    Resume,
}

pub(crate) fn act(shared: &Shared, id: u64, action: Action) -> Result<()> {
    let operation = shared
        .downloads
        .tracked
        .borrow()
        .get(&id)
        .map(|t| t.operation.clone())
        .ok_or_else(|| Error::Windows(windows::core::Error::from(E_INVALIDARG)))?;
    // SAFETY: operación COM válida usada en su hilo.
    unsafe {
        match action {
            Action::Cancel => operation.Cancel(),
            Action::Pause => operation.Pause(),
            Action::Resume => operation.Resume(),
        }
    }?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motivos_agrupados() {
        assert_eq!(InterruptReason::from_raw(28), InterruptReason::Paused);
        assert_eq!(InterruptReason::from_raw(26), InterruptReason::Canceled);
        assert_eq!(InterruptReason::from_raw(14), InterruptReason::Network);
        assert_eq!(InterruptReason::from_raw(22), InterruptReason::Server);
        assert_eq!(InterruptReason::from_raw(3), InterruptReason::NoSpace);
        assert_eq!(InterruptReason::from_raw(6), InterruptReason::Blocked);
        assert_eq!(InterruptReason::from_raw(2), InterruptReason::File);
        assert_eq!(InterruptReason::from_raw(0), InterruptReason::Other);
        assert_eq!(InterruptReason::from_raw(999), InterruptReason::Other);
    }

    #[test]
    fn estados() {
        assert_eq!(DownloadState::from_raw(0, 0), DownloadState::InProgress);
        assert_eq!(DownloadState::from_raw(2, 0), DownloadState::Completed);
        assert_eq!(
            DownloadState::from_raw(1, 28),
            DownloadState::Interrupted(InterruptReason::Paused)
        );
        assert!(DownloadState::Completed.is_final(false));
        assert!(!DownloadState::InProgress.is_final(false));
        // Pausada: se reanuda, sigue en seguimiento.
        assert!(!DownloadState::Interrupted(InterruptReason::Paused).is_final(true));
        assert!(!DownloadState::Interrupted(InterruptReason::Paused).is_final(false));
        // Red caída: final solo si no se puede reanudar.
        assert!(!DownloadState::Interrupted(InterruptReason::Network).is_final(true));
        assert!(DownloadState::Interrupted(InterruptReason::Canceled).is_final(false));
    }

    #[test]
    fn avance_con_paso() {
        let en_curso = DownloadState::InProgress;
        assert!(should_report(None, 10, 0, en_curso));
        assert!(!should_report(
            Some((100, en_curso)),
            100 + PROGRESS_STEP - 1,
            0,
            en_curso
        ));
        assert!(should_report(
            Some((100, en_curso)),
            100 + PROGRESS_STEP,
            0,
            en_curso
        ));
        assert!(should_report(
            Some((100, en_curso)),
            101,
            0,
            DownloadState::Completed
        ));
        // Una grande avisa cada 1/200; una sin total, según lo que lleva.
        let grande = 1024 * 1024 * 1024;
        let desde = Some((0, en_curso));
        assert!(!should_report(desde, grande / 201, grande, en_curso));
        assert!(should_report(desde, grande / 200, grande, en_curso));
        let lleva = Some((grande, en_curso));
        assert!(!should_report(lleva, grande + PROGRESS_STEP, 0, en_curso));
        assert!(should_report(lleva, grande + grande / 100, 0, en_curso));
    }

    #[test]
    fn ruta_de_guardado() {
        assert!(valid_save_path(Path::new(r"C:\Descargas\a.pdf")));
        assert!(!valid_save_path(Path::new(r"a.pdf")));
        assert!(!valid_save_path(Path::new(
            r"C:\Descargas\..\Windows\a.dll"
        )));
        assert!(!valid_save_path(Path::new(r"C:\")));
    }

    #[test]
    fn soltar_guarda_en_la_ruta_propuesta() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let sink = log.clone();
        let request = DownloadRequest {
            info: DownloadInfo {
                id: 1,
                file_name: String::new(),
                path: String::new(),
                total: None,
                mime: String::new(),
                host: String::new(),
            },
            finish: Some(Box::new(move |d| {
                sink.borrow_mut().push(matches!(d, Decision::Default));
            })),
        };
        drop(request);
        assert_eq!(*log.borrow(), vec![true]);
    }
}

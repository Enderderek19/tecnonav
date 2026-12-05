//! Permisos que una página pide al motor (`PermissionRequested`): tipos, texto en español y la
//! respuesta de un solo uso. Lógica pura, sin COM; la parte `unsafe` vive en `lib.rs`.

use std::fmt;

/// Clase de permiso que pide una página.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionKind {
    Microphone,
    Camera,
    Geolocation,
    Notifications,
    ClipboardRead,
    /// Sensores y detección de inactividad (`OTHER_SENSORS`): el aviso que antes mostraba el
    /// motor con "saber cuándo está usando este dispositivo".
    Sensors,
    MidiSystemExclusive,
    WindowManagement,
    MultipleDownloads,
    FileAccess,
    LocalFonts,
    Autoplay,
    /// Guardado permanente (`PERSISTENT_STORAGE`, `navigator.storage.persist()`): el motor no
    /// borra los datos del sitio cuando falta espacio en disco. Lo pide WhatsApp Web al abrir.
    PersistentStorage,
    Unknown,
}

impl PermissionKind {
    /// Clase a partir del valor crudo de `COREWEBVIEW2_PERMISSION_KIND`.
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            1 => Self::Microphone,
            2 => Self::Camera,
            3 => Self::Geolocation,
            4 => Self::Notifications,
            5 => Self::Sensors,
            6 => Self::ClipboardRead,
            7 => Self::MultipleDownloads,
            8 => Self::FileAccess,
            9 => Self::Autoplay,
            10 => Self::LocalFonts,
            11 => Self::MidiSystemExclusive,
            12 => Self::WindowManagement,
            13 => Self::PersistentStorage,
            _ => Self::Unknown,
        }
    }

    /// Lo que la página quiere hacer, en español claro y tratando de usted.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Microphone => "Usar su micrófono",
            Self::Camera => "Usar su cámara",
            Self::Geolocation => "Conocer su ubicación",
            Self::Notifications => "Mostrarle notificaciones",
            Self::ClipboardRead => "Ver lo que usted copió",
            Self::Sensors => "Saber cuándo está usando este equipo",
            Self::MidiSystemExclusive => "Controlar sus dispositivos MIDI",
            Self::WindowManagement => "Ver y colocar ventanas en sus pantallas",
            Self::MultipleDownloads => "Descargar varios archivos a la vez",
            Self::FileAccess => "Leer y escribir archivos de su equipo",
            Self::LocalFonts => "Ver las fuentes instaladas en su equipo",
            Self::Autoplay => "Reproducir sonido o video automáticamente",
            Self::PersistentStorage => "Conservar sus datos aunque falte espacio en disco",
            Self::Unknown => "Usar una función que TECNO NAV no reconoce",
        }
    }

    /// ¿Hay que preguntarle a la persona? El guardado permanente no da acceso a nada nuevo
    /// (solo evita que el motor borre los datos del sitio con el disco lleno), y Chrome y Edge
    /// lo resuelven sin preguntar: un aviso por eso solo confunde.
    pub fn asks_person(self) -> bool {
        !matches!(self, Self::PersistentStorage)
    }
}

/// Solo el host de una dirección, para mostrarlo; vacío si no tiene (`file://`, `about:`).
/// Quita el usuario, el puerto y el camino.
pub fn host_of(uri: &str) -> String {
    let Some((_, rest)) = uri.split_once("://") else {
        return String::new();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        // IPv6 entre corchetes: se conserva con ellos.
        Some(inner) => inner
            .split_once(']')
            .map_or(authority.to_owned(), |(h, _)| format!("[{h}]")),
        None => authority.split(':').next().unwrap_or_default().to_owned(),
    };
    host.to_ascii_lowercase()
}

/// Respuesta a una petición de permiso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    pub allow: bool,
    /// El motor recuerda la decisión en el perfil y no vuelve a preguntar. Solo con una
    /// elección explícita; cerrar el aviso (X, Esc, otra pestaña) no se recuerda.
    pub remember: bool,
}

/// Respuesta de un solo uso a un permiso. Se consume al responder; si se suelta sin responder,
/// el permiso se niega esta vez (sin recordarlo).
pub struct PermissionResponder {
    finish: Option<Box<dyn FnOnce(Answer)>>,
}

impl PermissionResponder {
    pub(crate) fn new(finish: impl FnOnce(Answer) + 'static) -> Self {
        Self {
            finish: Some(Box::new(finish)),
        }
    }

    /// La persona eligió "Permitir": se concede y el motor lo recuerda.
    pub fn allow(self) {
        self.answer(Answer {
            allow: true,
            remember: true,
        });
    }

    /// La persona eligió "Bloquear": se niega y el motor lo recuerda.
    pub fn block(self) {
        self.answer(Answer {
            allow: false,
            remember: true,
        });
    }

    /// Se concede sin preguntar ni recordar (solo para lo que [`PermissionKind::asks_person`]
    /// deja fuera del aviso).
    pub fn grant_once(self) {
        self.answer(Answer {
            allow: true,
            remember: false,
        });
    }

    /// El aviso se cerró sin elegir: se niega solo esta vez.
    pub fn dismiss(self) {
        self.answer(Answer {
            allow: false,
            remember: false,
        });
    }

    fn answer(mut self, answer: Answer) {
        if let Some(finish) = self.finish.take() {
            finish(answer);
        }
    }
}

impl Drop for PermissionResponder {
    fn drop(&mut self) {
        if let Some(finish) = self.finish.take() {
            finish(Answer {
                allow: false,
                remember: false,
            });
        }
    }
}

impl fmt::Debug for PermissionResponder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PermissionResponder")
            .field("pending", &self.finish.is_some())
            .finish()
    }
}

/// Una página pidió un permiso. Nada se concede sin una respuesta explícita.
#[derive(Debug)]
pub struct PermissionRequest {
    pub kind: PermissionKind,
    /// Solo el host de la página que pide; nunca la dirección completa.
    pub host: String,
    /// Lo pidió la persona con un gesto (clic, tecla) y no el guion por su cuenta.
    pub user_initiated: bool,
    pub responder: PermissionResponder,
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use super::*;

    fn recorder() -> (Rc<RefCell<Vec<Answer>>>, PermissionResponder) {
        let log = Rc::new(RefCell::new(Vec::new()));
        let sink = log.clone();
        let responder = PermissionResponder::new(move |a| sink.borrow_mut().push(a));
        (log, responder)
    }

    #[test]
    fn raw_values_map_to_kinds() {
        assert_eq!(PermissionKind::from_raw(1), PermissionKind::Microphone);
        assert_eq!(PermissionKind::from_raw(2), PermissionKind::Camera);
        assert_eq!(PermissionKind::from_raw(3), PermissionKind::Geolocation);
        assert_eq!(PermissionKind::from_raw(4), PermissionKind::Notifications);
        assert_eq!(PermissionKind::from_raw(5), PermissionKind::Sensors);
        assert_eq!(
            PermissionKind::from_raw(12),
            PermissionKind::WindowManagement
        );
        assert_eq!(
            PermissionKind::from_raw(13),
            PermissionKind::PersistentStorage
        );
        assert_eq!(PermissionKind::from_raw(0), PermissionKind::Unknown);
        assert_eq!(PermissionKind::from_raw(99), PermissionKind::Unknown);
    }

    #[test]
    fn only_persistent_storage_skips_the_prompt() {
        for raw in 0..=13 {
            let kind = PermissionKind::from_raw(raw);
            assert_eq!(
                kind.asks_person(),
                kind != PermissionKind::PersistentStorage
            );
        }
        let (log, responder) = recorder();
        responder.grant_once();
        assert_eq!(
            *log.borrow(),
            vec![Answer {
                allow: true,
                remember: false
            }]
        );
    }

    #[test]
    fn every_kind_has_a_spanish_sentence() {
        assert_eq!(
            PermissionKind::Notifications.sentence(),
            "Mostrarle notificaciones"
        );
        assert_eq!(PermissionKind::Microphone.sentence(), "Usar su micrófono");
        assert_eq!(
            PermissionKind::Sensors.sentence(),
            "Saber cuándo está usando este equipo"
        );
        for raw in 0..=13 {
            let text = PermissionKind::from_raw(raw).sentence();
            assert!(!text.is_empty());
            assert!(!text.ends_with('.'));
        }
    }

    #[test]
    fn host_drops_scheme_port_path_and_credentials() {
        assert_eq!(
            host_of("https://mail.google.com/mail/u/0/?x=1"),
            "mail.google.com"
        );
        assert_eq!(host_of("https://Ejemplo.COM:8443/a"), "ejemplo.com");
        assert_eq!(host_of("https://user:pw@sitio.org/"), "sitio.org");
        assert_eq!(host_of("https://[::1]:3000/p"), "[::1]");
        assert_eq!(host_of("file:///C:/x.html"), "");
        assert_eq!(host_of("about:blank"), "");
        assert_eq!(host_of(""), "");
    }

    #[test]
    fn allow_answers_once_and_remembers() {
        let (log, responder) = recorder();
        responder.allow();
        assert_eq!(
            *log.borrow(),
            [Answer {
                allow: true,
                remember: true
            }]
        );
    }

    #[test]
    fn block_denies_and_remembers() {
        let (log, responder) = recorder();
        responder.block();
        assert_eq!(
            *log.borrow(),
            [Answer {
                allow: false,
                remember: true
            }]
        );
    }

    #[test]
    fn dismiss_denies_without_remembering_and_only_once() {
        let (log, responder) = recorder();
        responder.dismiss();
        assert_eq!(
            *log.borrow(),
            [Answer {
                allow: false,
                remember: false
            }]
        );
    }

    #[test]
    fn dropping_without_answer_denies_once_without_remembering() {
        let (log, responder) = recorder();
        drop(responder);
        assert_eq!(
            *log.borrow(),
            [Answer {
                allow: false,
                remember: false
            }]
        );
    }
}

impl PermissionKind {
    /// Código corto estable para el puente con las páginas internas. `None` si la clase no se
    /// administra desde Ajustes (`Unknown`).
    pub fn code(self) -> Option<&'static str> {
        Some(match self {
            Self::Camera => "camara",
            Self::Microphone => "microfono",
            Self::Geolocation => "ubicacion",
            Self::Notifications => "avisos",
            Self::ClipboardRead => "portapapeles",
            Self::Sensors => "sensores",
            Self::MidiSystemExclusive => "midi",
            Self::WindowManagement => "ventanas",
            Self::MultipleDownloads => "descargas-multiples",
            Self::FileAccess => "archivos",
            Self::LocalFonts => "fuentes",
            Self::Autoplay => "sonido-automatico",
            Self::PersistentStorage => "almacenamiento",
            Self::Unknown => return None,
        })
    }

    /// Los permisos que se pueden fijar por sitio desde Ajustes, en el orden en que se muestran:
    /// primero los que dan acceso a algo de la persona. Quedan fuera el guardado permanente (se
    /// resuelve sin preguntar, ver [`Self::asks_person`]) y los desconocidos.
    pub const SETTABLE: [PermissionKind; 12] = [
        Self::Geolocation,
        Self::Camera,
        Self::Microphone,
        Self::Notifications,
        Self::ClipboardRead,
        Self::Autoplay,
        Self::MultipleDownloads,
        Self::FileAccess,
        Self::WindowManagement,
        Self::LocalFonts,
        Self::Sensors,
        Self::MidiSystemExclusive,
    ];

    /// Clase a partir de su código corto; `None` si no existe.
    pub fn from_code(code: &str) -> Option<Self> {
        Some(match code {
            "camara" => Self::Camera,
            "microfono" => Self::Microphone,
            "ubicacion" => Self::Geolocation,
            "avisos" => Self::Notifications,
            "portapapeles" => Self::ClipboardRead,
            "sensores" => Self::Sensors,
            "midi" => Self::MidiSystemExclusive,
            "ventanas" => Self::WindowManagement,
            "descargas-multiples" => Self::MultipleDownloads,
            "archivos" => Self::FileAccess,
            "fuentes" => Self::LocalFonts,
            "sonido-automatico" => Self::Autoplay,
            "almacenamiento" => Self::PersistentStorage,
            _ => return None,
        })
    }

    /// Nombre corto en español, para la lista de permisos de Ajustes.
    pub fn name(self) -> &'static str {
        match self {
            Self::Camera => "Cámara",
            Self::Microphone => "Micrófono",
            Self::Geolocation => "Ubicación",
            Self::Notifications => "Notificaciones",
            Self::ClipboardRead => "Portapapeles",
            Self::Sensors => "Sensores",
            Self::MidiSystemExclusive => "Dispositivos MIDI",
            Self::WindowManagement => "Ventanas en varias pantallas",
            Self::MultipleDownloads => "Descargas múltiples",
            Self::FileAccess => "Archivos del equipo",
            Self::LocalFonts => "Fuentes instaladas",
            Self::Autoplay => "Sonido automático",
            Self::PersistentStorage => "Guardado permanente",
            Self::Unknown => "Otro permiso",
        }
    }

    /// Valor crudo de `COREWEBVIEW2_PERMISSION_KIND` (inverso de [`Self::from_raw`]).
    pub fn raw(self) -> i32 {
        match self {
            Self::Microphone => 1,
            Self::Camera => 2,
            Self::Geolocation => 3,
            Self::Notifications => 4,
            Self::Sensors => 5,
            Self::ClipboardRead => 6,
            Self::MultipleDownloads => 7,
            Self::FileAccess => 8,
            Self::Autoplay => 9,
            Self::LocalFonts => 10,
            Self::MidiSystemExclusive => 11,
            Self::WindowManagement => 12,
            Self::PersistentStorage => 13,
            Self::Unknown => 0,
        }
    }
}

/// Decisión que la persona dejó guardada para un sitio (permitir o bloquear).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitePermission {
    /// Origen tal como lo guarda el motor (por ejemplo `https://sitio.com`).
    pub origin: String,
    pub kind: PermissionKind,
    pub allowed: bool,
}

/// Arma la lista de decisiones guardadas a partir de filas crudas (origen, clase cruda, estado
/// crudo: 1 permitido, 2 bloqueado, 0 por defecto). Descarta clases desconocidas, orígenes
/// vacíos y las que siguen en "preguntar".
pub fn site_permissions_from_raw(rows: &[(String, i32, i32)]) -> Vec<SitePermission> {
    rows.iter()
        .filter_map(|(origin, kind, state)| {
            let kind = PermissionKind::from_raw(*kind);
            if origin.is_empty() || kind.code().is_none() {
                return None;
            }
            let allowed = match state {
                1 => true,
                2 => false,
                _ => return None,
            };
            Some(SitePermission {
                origin: origin.clone(),
                kind,
                allowed,
            })
        })
        .collect()
}

/// Máscara de `COREWEBVIEW2_BROWSING_DATA_KINDS` para "Borrar datos de navegación". La caché
/// y las cookies con los datos de sitios son opcionales; nunca incluye contraseñas, historial
/// de descargas, autorrelleno ni ajustes.
pub fn clear_data_mask(cache: bool, cookies: bool) -> i32 {
    // Valores de COREWEBVIEW2_BROWSING_DATA_KINDS (ver webview2-com-sys).
    const FILE_SYSTEMS: i32 = 1;
    const INDEXED_DB: i32 = 2;
    const LOCAL_STORAGE: i32 = 4;
    const WEB_SQL: i32 = 8;
    const CACHE_STORAGE: i32 = 16;
    const ALL_DOM_STORAGE: i32 = 32;
    const COOKIES: i32 = 64;
    const DISK_CACHE: i32 = 256;
    const SERVICE_WORKERS: i32 = 32768;
    let mut mask = 0;
    if cache {
        mask |= DISK_CACHE | CACHE_STORAGE;
    }
    if cookies {
        mask |= COOKIES
            | ALL_DOM_STORAGE
            | FILE_SYSTEMS
            | INDEXED_DB
            | LOCAL_STORAGE
            | WEB_SQL
            | SERVICE_WORKERS;
    }
    mask
}

#[cfg(test)]
mod site_tests {
    use super::*;

    const ALL: [PermissionKind; 13] = [
        PermissionKind::Microphone,
        PermissionKind::Camera,
        PermissionKind::Geolocation,
        PermissionKind::Notifications,
        PermissionKind::ClipboardRead,
        PermissionKind::Sensors,
        PermissionKind::MidiSystemExclusive,
        PermissionKind::WindowManagement,
        PermissionKind::MultipleDownloads,
        PermissionKind::FileAccess,
        PermissionKind::LocalFonts,
        PermissionKind::Autoplay,
        PermissionKind::PersistentStorage,
    ];

    #[test]
    fn codes_round_trip_and_names_exist() {
        for kind in ALL {
            let code = kind.code().expect("código");
            assert_eq!(PermissionKind::from_code(code), Some(kind));
            assert_eq!(PermissionKind::from_raw(kind.raw()), kind);
            assert!(!kind.name().is_empty());
        }
        assert_eq!(PermissionKind::Camera.code(), Some("camara"));
        assert_eq!(PermissionKind::Microphone.name(), "Micrófono");
        assert_eq!(PermissionKind::Unknown.code(), None);
        assert_eq!(PermissionKind::from_code("nada"), None);
    }

    #[test]
    fn site_rows_keep_only_decisions() {
        let rows = vec![
            ("https://a.test".to_owned(), 2, 1),
            ("https://b.test".to_owned(), 3, 2),
            ("https://c.test".to_owned(), 4, 0),
            ("https://d.test".to_owned(), 99, 1),
            (String::new(), 2, 1),
        ];
        let out = site_permissions_from_raw(&rows);
        assert_eq!(out.len(), 2);
        assert!(out[0].allowed && out[0].kind == PermissionKind::Camera);
        assert!(!out[1].allowed && out[1].kind == PermissionKind::Geolocation);
    }

    #[test]
    fn clear_mask_never_touches_passwords_or_history() {
        assert_eq!(clear_data_mask(false, false), 0);
        let cache = clear_data_mask(true, false);
        assert_eq!(cache, 256 | 16);
        let all = clear_data_mask(true, true);
        assert_eq!(all & cache, cache);
        assert_ne!(all & 64, 0);
        // Contraseñas 2048, historial de descargas 512, autorrelleno 1024, ajustes 8192.
        for forbidden in [2048, 512, 1024, 8192, 4096] {
            assert_eq!(all & forbidden, 0);
        }
    }
}

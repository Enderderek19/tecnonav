//! Rutas de datos del navegador.
//!
//! Todo vive bajo `%LOCALAPPDATA%\TecnoNav\`. Las rutas de una persona se derivan
//! de un [`PersonaId`] validado, nunca de texto libre: así un identificador no puede
//! salirse de la carpeta de datos (`docs/seguridad.md`, punto 7).

use std::{
    env,
    ffi::OsString,
    fmt,
    path::{Path, PathBuf},
};

const APP_DIR: &str = "TecnoNav";
const DATA_DIR_VAR: &str = "TECNONAV_DATOS";
const DEFAULT_PERSONA: &str = "predeterminada";
const MAX_ID_LEN: usize = 32;

/// Identificador de persona: de 1 a 32 caracteres, solo `a-z`, `0-9` y `-`,
/// sin empezar por guion.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PersonaId(String);

/// El texto no cumple el formato de [`PersonaId`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidPersonaId;

impl fmt::Display for InvalidPersonaId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("identificador de persona no válido")
    }
}

impl std::error::Error for InvalidPersonaId {}

impl PersonaId {
    pub fn new(raw: &str) -> Result<Self, InvalidPersonaId> {
        let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        let valid = !raw.is_empty()
            && raw.len() <= MAX_ID_LEN
            && !raw.starts_with('-')
            && raw.chars().all(allowed);
        if valid {
            Ok(Self(raw.to_owned()))
        } else {
            Err(InvalidPersonaId)
        }
    }

    /// Persona que existe siempre, antes de que el usuario cree otras.
    pub fn default_persona() -> Self {
        Self(DEFAULT_PERSONA.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Carpeta raíz de los datos del navegador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataRoot(PathBuf);

impl DataRoot {
    /// Ubica la carpeta de datos: `%LOCALAPPDATA%\TecnoNav`, o la que indique la variable
    /// `TECNONAV_DATOS` si trae una ruta absoluta. Devuelve `None` si no hay ninguna.
    ///
    /// `TECNONAV_DATOS` existe para que las pruebas automáticas no toquen el perfil real de
    /// quien usa el equipo.
    pub fn locate() -> Option<Self> {
        Self::locate_from(env::var_os(DATA_DIR_VAR), env::var_os("LOCALAPPDATA"))
    }

    fn locate_from(custom: Option<OsString>, local_app_data: Option<OsString>) -> Option<Self> {
        if let Some(custom) = custom.map(PathBuf::from)
            && custom.is_absolute()
        {
            return Some(Self(custom));
        }
        let base = local_app_data?;
        if base.is_empty() {
            return None;
        }
        Some(Self(PathBuf::from(base).join(APP_DIR)))
    }

    /// Raíz en una ruta dada. Para pruebas y herramientas.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.0.join("logs")
    }

    /// Carpeta donde se dejan los archivos de las páginas internas.
    pub fn internal_pages_dir(&self) -> PathBuf {
        self.0.join("interno")
    }

    /// Listas de filtros y motores compilados del escudo. Son comunes a todas las personas:
    /// no tienen datos de nadie.
    pub fn shield_dir(&self) -> PathBuf {
        self.0.join("escudo")
    }

    pub fn persona_dir(&self, id: &PersonaId) -> PathBuf {
        self.0.join("personas").join(id.as_str())
    }

    /// `UserDataFolder` de WebView2 de la persona.
    pub fn persona_webview_dir(&self, id: &PersonaId) -> PathBuf {
        self.persona_dir(id).join("webview")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_simple_ids() {
        for raw in ["predeterminada", "ana", "equipo-2", "a", "0"] {
            assert!(PersonaId::new(raw).is_ok(), "{raw}");
        }
    }

    #[test]
    fn rejects_ids_that_could_escape_the_data_folder() {
        for raw in [
            "",
            "..",
            "../otra",
            "a/b",
            "a\\b",
            "C:",
            "Ana",
            "con espacio",
            "-inicio",
            "ñ",
            "a.b",
        ] {
            assert_eq!(PersonaId::new(raw), Err(InvalidPersonaId), "{raw:?}");
        }
    }

    #[test]
    fn rejects_ids_longer_than_the_limit() {
        assert!(PersonaId::new(&"a".repeat(MAX_ID_LEN)).is_ok());
        assert!(PersonaId::new(&"a".repeat(MAX_ID_LEN + 1)).is_err());
    }

    #[test]
    fn uses_local_app_data_by_default() {
        let root = DataRoot::locate_from(None, Some(OsString::from(r"C:\Users\ana\AppData\Local")));
        assert_eq!(
            root,
            Some(DataRoot::at(r"C:\Users\ana\AppData\Local\TecnoNav"))
        );
        assert_eq!(DataRoot::locate_from(None, None), None);
        assert_eq!(DataRoot::locate_from(None, Some(OsString::new())), None);
    }

    #[test]
    fn honors_an_absolute_custom_folder_only() {
        let local = || Some(OsString::from(r"C:\Local"));
        assert_eq!(
            DataRoot::locate_from(Some(OsString::from(r"D:\pruebas\datos")), local()),
            Some(DataRoot::at(r"D:\pruebas\datos"))
        );
        // Una ruta relativa o vacía no se acepta: se usa la carpeta normal.
        for custom in ["", "datos", r"..\otra"] {
            assert_eq!(
                DataRoot::locate_from(Some(OsString::from(custom)), local()),
                Some(DataRoot::at(r"C:\Local\TecnoNav")),
                "{custom:?}"
            );
        }
    }

    #[test]
    fn persona_paths_stay_under_the_root() {
        let root = DataRoot::at("raiz");
        let id = PersonaId::default_persona();
        assert_eq!(
            root.persona_webview_dir(&id),
            Path::new("raiz")
                .join("personas")
                .join("predeterminada")
                .join("webview")
        );
        assert_eq!(root.logs_dir(), Path::new("raiz").join("logs"));
        assert_eq!(root.shield_dir(), Path::new("raiz").join("escudo"));
        assert!(root.persona_dir(&id).starts_with(root.path()));
    }
}

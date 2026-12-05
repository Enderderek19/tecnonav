//! Personas y contextos en `personas.json`, en la raíz de los datos.
//!
//! Se lee al arrancar, antes de abrir la base de ninguna persona: los contextos hacen falta
//! para crear los perfiles de WebView2. Por eso viven aquí y no en `tecnonav.db`, que se abre
//! con la primera visita (`docs/decisiones.md`).
//!
//! Lectura tolerante: un valor dañado toma su valor por defecto sin perder el resto. Un
//! archivo que no se puede leer se copia a `personas.json.danado` y se empieza con la persona
//! predeterminada. Un archivo de una versión más nueva se lee, pero no se sobrescribe.
//! La escritura es atómica: archivo temporal y renombre.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde_json::{Map, Value, json};

use crate::{
    DataRoot, PersonaId,
    password::{Lockout, verify_password},
};

const FILE_NAME: &str = "personas.json";
const TEMP_NAME: &str = "personas.json.tmp";
const DAMAGED_NAME: &str = "personas.json.danado";
/// Versión del formato que escribe este programa.
const VERSION: u64 = 1;
/// Más que esto no es un archivo de personas.
const MAX_BYTES: u64 = 256 * 1024;

/// Contexto con el que nace cada persona. Usa el perfil por omisión de WebView2, así que
/// conserva las sesiones abiertas antes de que existieran los contextos.
pub const MAIN_CONTEXT_ID: u32 = 1;
pub const MAX_PERSONAS: usize = 20;
pub const MAX_CONTEXTS: usize = 20;
/// Largo máximo de un nombre de persona o de contexto, en caracteres.
pub const MAX_NAME_CHARS: usize = 40;
const DEFAULT_NAME: &str = "Principal";
/// Colores que se reparten en orden a personas y contextos nuevos (marca TECNOSOFTT).
const PALETTE: [&str; 6] = [
    "#59C7CF", "#16365F", "#C04927", "#E0A100", "#7B5EA7", "#1B7B4F",
];

/// Espacio aislado dentro de una persona, con cookies y sesiones propias.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// Único dentro de la persona y nunca se reutiliza: el historial guarda este número.
    pub id: u32,
    pub name: String,
    /// `#RRGGBB`.
    pub color: String,
}

impl Context {
    /// Nombre del perfil de WebView2 del contexto. `None` es el perfil por omisión.
    pub fn webview_profile(&self) -> Option<String> {
        (self.id != MAIN_CONTEXT_ID).then(|| format!("contexto-{}", self.id))
    }
}

/// Quien usa el navegador en este equipo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Persona {
    pub id: PersonaId,
    pub name: String,
    /// `#RRGGBB`.
    pub color: String,
    /// Milisegundos desde 1970 (UTC).
    pub created_at: i64,
    /// En orden de presentación; el primero siempre es [`MAIN_CONTEXT_ID`].
    pub contexts: Vec<Context>,
    password_hash: Option<String>,
    lockout: Lockout,
    next_context: u32,
}

impl Persona {
    fn new(id: PersonaId, name: String, color: String, created_at: i64) -> Self {
        Self {
            id,
            name,
            color: color.clone(),
            created_at,
            contexts: vec![Context {
                id: MAIN_CONTEXT_ID,
                name: DEFAULT_NAME.to_owned(),
                color,
            }],
            password_hash: None,
            lockout: Lockout::default(),
            next_context: MAIN_CONTEXT_ID + 1,
        }
    }

    pub fn has_password(&self) -> bool {
        self.password_hash.is_some()
    }

    /// Hash guardado, para verificarlo fuera del hilo de interfaz con
    /// [`crate::verify_password`] y luego avisar con [`Registry::record_unlock`].
    pub fn password_hash(&self) -> Option<&str> {
        self.password_hash.as_deref()
    }

    pub fn context(&self, id: u32) -> Option<&Context> {
        self.contexts.iter().find(|c| c.id == id)
    }
}

/// Resultado de un intento de abrir una persona.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unlock {
    Granted,
    /// Clave errada; `wait` es la espera antes del próximo intento.
    Denied {
        wait: Duration,
    },
    /// Aún no se puede intentar: no se verificó nada.
    TooSoon {
        wait: Duration,
    },
}

#[derive(Debug)]
pub enum RegistryError {
    Io(io::Error),
    /// `personas.json` es de una versión más nueva: no se sobrescribe.
    ReadOnly,
    NotFound,
    /// Nombre vacío (tras quitar espacios).
    EmptyName,
    /// Se llegó a [`MAX_PERSONAS`] o a [`MAX_CONTEXTS`].
    Limit,
    /// El contexto principal no se puede quitar.
    MainContext,
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "no se pudo guardar el archivo de personas: {err}"),
            Self::ReadOnly => f.write_str("el archivo de personas es de una versión más nueva"),
            Self::NotFound => f.write_str("la persona o el contexto no existe"),
            Self::EmptyName => f.write_str("el nombre está vacío"),
            Self::Limit => f.write_str("se llegó al máximo permitido"),
            Self::MainContext => f.write_str("el contexto principal no se puede quitar"),
        }
    }
}

impl std::error::Error for RegistryError {}

impl From<io::Error> for RegistryError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

pub type Result<T> = std::result::Result<T, RegistryError>;

/// Lista de personas del equipo.
#[derive(Debug, Clone)]
pub struct Registry {
    root: DataRoot,
    personas: Vec<Persona>,
    read_only: bool,
}

impl Registry {
    pub fn path_in(root: &DataRoot) -> PathBuf {
        root.path().join(FILE_NAME)
    }

    /// Lee `personas.json`. Nunca falla: sin archivo, o con uno dañado, queda solo la persona
    /// predeterminada (lo que ya existía antes de las personas). No escribe nada salvo la copia
    /// de un archivo dañado.
    pub fn load(root: &DataRoot, now_ms: i64) -> Self {
        let path = Self::path_in(root);
        let (map, read_only) = match read(&path) {
            OnDisk::Missing => (Map::new(), false),
            OnDisk::Damaged => {
                log::warn!("archivo de personas dañado: se guarda una copia y se empieza de nuevo");
                if let Err(err) = fs::copy(&path, root.path().join(DAMAGED_NAME)) {
                    log::warn!("no se pudo copiar el archivo de personas dañado: {err}");
                }
                (Map::new(), false)
            }
            OnDisk::Object(map) => {
                let newer = map.get("version").and_then(Value::as_u64).unwrap_or(0) > VERSION;
                (map, newer)
            }
        };
        let mut personas: Vec<Persona> = Vec::new();
        for item in map
            .get("personas")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if personas.len() >= MAX_PERSONAS {
                break;
            }
            if let Some(p) = persona_from_value(item, personas.len())
                && personas.iter().all(|q| q.id != p.id)
            {
                personas.push(p);
            }
        }
        if personas.is_empty() {
            personas.push(Persona::new(
                PersonaId::default_persona(),
                DEFAULT_NAME.to_owned(),
                PALETTE[0].to_owned(),
                now_ms,
            ));
        }
        Self {
            root: root.clone(),
            personas,
            read_only,
        }
    }

    pub fn personas(&self) -> &[Persona] {
        &self.personas
    }

    /// El archivo es de una versión más nueva del navegador: se lee pero no se guarda.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn persona(&self, id: &PersonaId) -> Option<&Persona> {
        self.personas.iter().find(|p| &p.id == id)
    }

    fn persona_mut(&mut self, id: &PersonaId) -> Result<&mut Persona> {
        self.personas
            .iter_mut()
            .find(|p| &p.id == id)
            .ok_or(RegistryError::NotFound)
    }

    /// Crea una persona con su contexto principal. Su identificador es `persona-N`, con una
    /// N que no usa nadie ni tiene carpeta de datos (de una persona anterior).
    pub fn add_persona(&mut self, name: &str, now_ms: i64) -> Result<PersonaId> {
        let name = clean_name(name).ok_or(RegistryError::EmptyName)?;
        if self.personas.len() >= MAX_PERSONAS {
            return Err(RegistryError::Limit);
        }
        let id = (2u32..)
            .filter_map(|n| PersonaId::new(&format!("persona-{n}")).ok())
            .find(|id| self.persona(id).is_none() && !self.root.persona_dir(id).exists())
            .ok_or(RegistryError::Limit)?;
        let color = PALETTE[self.personas.len() % PALETTE.len()].to_owned();
        self.personas
            .push(Persona::new(id.clone(), name, color, now_ms));
        Ok(id)
    }

    pub fn rename_persona(&mut self, id: &PersonaId, name: &str) -> Result<()> {
        let name = clean_name(name).ok_or(RegistryError::EmptyName)?;
        self.persona_mut(id)?.name = name;
        Ok(())
    }

    /// Agrega un contexto al final y devuelve su número.
    pub fn add_context(&mut self, id: &PersonaId, name: &str) -> Result<u32> {
        let name = clean_name(name).ok_or(RegistryError::EmptyName)?;
        let persona = self.persona_mut(id)?;
        if persona.contexts.len() >= MAX_CONTEXTS {
            return Err(RegistryError::Limit);
        }
        let context_id = persona.next_context;
        persona.next_context = context_id.checked_add(1).ok_or(RegistryError::Limit)?;
        let color = PALETTE[persona.contexts.len() % PALETTE.len()].to_owned();
        persona.contexts.push(Context {
            id: context_id,
            name,
            color,
        });
        Ok(context_id)
    }

    pub fn rename_context(&mut self, id: &PersonaId, context: u32, name: &str) -> Result<()> {
        let name = clean_name(name).ok_or(RegistryError::EmptyName)?;
        let persona = self.persona_mut(id)?;
        let found = persona
            .contexts
            .iter_mut()
            .find(|c| c.id == context)
            .ok_or(RegistryError::NotFound)?;
        found.name = name;
        Ok(())
    }

    /// Quita un contexto de la lista. Sus datos de WebView2 quedan en disco: borrarlos es
    /// trabajo de quien integra, con el entorno cerrado.
    pub fn remove_context(&mut self, id: &PersonaId, context: u32) -> Result<()> {
        if context == MAIN_CONTEXT_ID {
            return Err(RegistryError::MainContext);
        }
        let persona = self.persona_mut(id)?;
        let before = persona.contexts.len();
        persona.contexts.retain(|c| c.id != context);
        if persona.contexts.len() == before {
            return Err(RegistryError::NotFound);
        }
        Ok(())
    }

    /// Pone (con un hash de [`crate::hash_password`]) o quita (`None`) la clave. Reinicia la
    /// espera.
    pub fn set_password_hash(&mut self, id: &PersonaId, hash: Option<String>) -> Result<()> {
        let persona = self.persona_mut(id)?;
        persona.password_hash = hash;
        persona.lockout.reset();
        Ok(())
    }

    /// Cuánto falta para poder intentar abrir la persona.
    pub fn unlock_wait(&self, id: &PersonaId, now_ms: i64) -> Duration {
        self.persona(id)
            .map_or(Duration::ZERO, |p| p.lockout.remaining(now_ms))
    }

    /// Anota el resultado de una verificación hecha fuera con [`crate::verify_password`].
    /// Devuelve la espera antes del próximo intento.
    pub fn record_unlock(&mut self, id: &PersonaId, ok: bool, now_ms: i64) -> Result<Duration> {
        let persona = self.persona_mut(id)?;
        if ok {
            persona.lockout.reset();
        } else {
            persona.lockout.record_failure(now_ms);
        }
        Ok(persona.lockout.remaining(now_ms))
    }

    /// Intenta abrir la persona con `password`, en este mismo hilo (decenas de milisegundos).
    /// Una persona sin clave se abre siempre.
    pub fn try_unlock(&mut self, id: &PersonaId, password: &str, now_ms: i64) -> Result<Unlock> {
        let persona = self.persona(id).ok_or(RegistryError::NotFound)?;
        let Some(hash) = persona.password_hash.as_deref() else {
            return Ok(Unlock::Granted);
        };
        let wait = persona.lockout.remaining(now_ms);
        if !wait.is_zero() {
            return Ok(Unlock::TooSoon { wait });
        }
        let ok = verify_password(hash, password);
        let wait = self.record_unlock(id, ok, now_ms)?;
        Ok(if ok {
            Unlock::Granted
        } else {
            Unlock::Denied { wait }
        })
    }

    /// Escribe `personas.json`.
    pub fn save(&self) -> Result<()> {
        if self.read_only {
            return Err(RegistryError::ReadOnly);
        }
        let dir = self.root.path();
        fs::create_dir_all(dir)?;
        let personas: Vec<Value> = self.personas.iter().map(persona_to_value).collect();
        let mut text = serde_json::to_string_pretty(&json!({
            "version": VERSION,
            "personas": personas,
        }))
        .map_err(io::Error::other)?;
        text.push('\n');
        let temp = dir.join(TEMP_NAME);
        fs::write(&temp, text)?;
        fs::rename(&temp, Self::path_in(&self.root))?;
        Ok(())
    }
}

enum OnDisk {
    Missing,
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
    // Un editor de Windows puede guardar con BOM, que `serde_json` no acepta.
    match fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok())
    {
        Some(Value::Object(map)) => OnDisk::Object(map),
        _ => OnDisk::Damaged,
    }
}

/// Sin espacios en los bordes, recortado a [`MAX_NAME_CHARS`]; `None` si queda vacío.
fn clean_name(raw: &str) -> Option<String> {
    let name: String = raw.trim().chars().take(MAX_NAME_CHARS).collect();
    let name = name.trim_end().to_owned();
    (!name.is_empty()).then_some(name)
}

fn valid_color(raw: Option<&Value>) -> Option<String> {
    let text = raw?.as_str()?;
    let hex = text.strip_prefix('#')?;
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| text.to_owned())
}

fn persona_from_value(value: &Value, index: usize) -> Option<Persona> {
    let obj = value.as_object()?;
    let id = PersonaId::new(obj.get("id")?.as_str()?).ok()?;
    let name = obj
        .get("nombre")
        .and_then(Value::as_str)
        .and_then(clean_name)
        .unwrap_or_else(|| DEFAULT_NAME.to_owned());
    let color =
        valid_color(obj.get("color")).unwrap_or_else(|| PALETTE[index % PALETTE.len()].to_owned());
    let created_at = obj.get("creada").and_then(Value::as_i64).unwrap_or(0);
    let mut persona = Persona::new(id, name, color, created_at);
    // Una clave presente pero ilegible deja la persona cerrada: nunca se abre sin clave por
    // un archivo dañado.
    persona.password_hash = match obj.get("clave") {
        None | Some(Value::Null) => None,
        Some(Value::String(hash)) => Some(hash.clone()),
        Some(_) => Some(String::new()),
    };
    persona.lockout = Lockout {
        failures: obj
            .get("intentos_fallidos")
            .and_then(Value::as_u64)
            .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX)),
        last_failure_ms: obj.get("ultimo_fallo").and_then(Value::as_i64).unwrap_or(0),
    };
    let mut contexts: Vec<Context> = Vec::new();
    for item in obj
        .get("contextos")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if contexts.len() >= MAX_CONTEXTS {
            break;
        }
        if let Some(c) = context_from_value(item, contexts.len())
            && contexts.iter().all(|d| d.id != c.id)
        {
            contexts.push(c);
        }
    }
    // El principal va primero, y existe siempre.
    match contexts.iter().position(|c| c.id == MAIN_CONTEXT_ID) {
        Some(0) => {}
        Some(at) => {
            let main = contexts.remove(at);
            contexts.insert(0, main);
        }
        None => {
            contexts.truncate(MAX_CONTEXTS - 1);
            contexts.insert(0, persona.contexts[0].clone());
        }
    }
    let highest = contexts
        .iter()
        .map(|c| c.id)
        .max()
        .unwrap_or(MAIN_CONTEXT_ID);
    let stored_next = obj
        .get("siguiente_contexto")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    persona.next_context = stored_next.max(highest.saturating_add(1));
    persona.contexts = contexts;
    Some(persona)
}

fn context_from_value(value: &Value, index: usize) -> Option<Context> {
    let obj = value.as_object()?;
    let id = u32::try_from(obj.get("id")?.as_u64()?).ok()?;
    if id == 0 {
        return None;
    }
    Some(Context {
        id,
        name: obj
            .get("nombre")
            .and_then(Value::as_str)
            .and_then(clean_name)
            // Los contextos pasaron a llamarse perfiles: el nombre puesto solo ("Contexto 2")
            // cambia; el que eligió la persona se respeta.
            .map(|name| {
                if name == format!("Contexto {id}") {
                    format!("Perfil {id}")
                } else {
                    name
                }
            })
            .unwrap_or_else(|| format!("Perfil {id}")),
        color: valid_color(obj.get("color"))
            .unwrap_or_else(|| PALETTE[index % PALETTE.len()].to_owned()),
    })
}

fn persona_to_value(p: &Persona) -> Value {
    let contexts: Vec<Value> = p
        .contexts
        .iter()
        .map(|c| json!({ "id": c.id, "nombre": c.name, "color": c.color }))
        .collect();
    json!({
        "id": p.id.as_str(),
        "nombre": p.name,
        "color": p.color,
        "creada": p.created_at,
        "clave": p.password_hash,
        "intentos_fallidos": p.lockout.failures,
        "ultimo_fallo": p.lockout.last_failure_ms,
        "contextos": contexts,
        "siguiente_contexto": p.next_context,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash_password;

    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("tn-profiles-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn root(&self) -> DataRoot {
            DataRoot::at(&self.0)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn starts_with_the_default_persona() {
        let tmp = TempRoot::new("vacio");
        let reg = Registry::load(&tmp.root(), 5);
        assert_eq!(reg.personas().len(), 1);
        let p = &reg.personas()[0];
        assert_eq!(p.id, PersonaId::default_persona());
        assert_eq!(p.created_at, 5);
        assert!(!p.has_password());
        assert_eq!(p.contexts.len(), 1);
        assert_eq!(p.contexts[0].id, MAIN_CONTEXT_ID);
        assert_eq!(p.contexts[0].webview_profile(), None);
        // Leer no escribe.
        assert!(!Registry::path_in(&tmp.root()).exists());
    }

    #[test]
    fn personas_and_contexts_round_trip() {
        let tmp = TempRoot::new("ida-vuelta");
        let mut reg = Registry::load(&tmp.root(), 1);
        let ana = reg.add_persona("  Ana  ", 2).unwrap();
        assert_eq!(ana.as_str(), "persona-2");
        let trabajo = reg.add_context(&ana, "Trabajo").unwrap();
        let cliente = reg.add_context(&ana, "Cliente X").unwrap();
        assert_eq!((trabajo, cliente), (2, 3));
        reg.rename_context(&ana, trabajo, "Oficina").unwrap();
        reg.remove_context(&ana, cliente).unwrap();
        // Un número de contexto no se reutiliza.
        assert_eq!(reg.add_context(&ana, "Otro").unwrap(), 4);
        reg.save().unwrap();

        let again = Registry::load(&tmp.root(), 9);
        let p = again.persona(&ana).unwrap();
        assert_eq!(p.name, "Ana");
        assert_eq!(p.created_at, 2);
        let names: Vec<&str> = p.contexts.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Principal", "Oficina", "Otro"]);
        assert_eq!(
            p.context(trabajo).unwrap().webview_profile().as_deref(),
            Some("contexto-2")
        );
        let mut again = again;
        assert_eq!(again.add_context(&ana, "Nuevo").unwrap(), 5);
    }

    #[test]
    fn validates_names_and_limits() {
        let tmp = TempRoot::new("limites");
        let mut reg = Registry::load(&tmp.root(), 1);
        let main = PersonaId::default_persona();
        assert!(matches!(
            reg.add_persona("   ", 1),
            Err(RegistryError::EmptyName)
        ));
        assert!(matches!(
            reg.remove_context(&main, MAIN_CONTEXT_ID),
            Err(RegistryError::MainContext)
        ));
        assert!(matches!(
            reg.remove_context(&main, 77),
            Err(RegistryError::NotFound)
        ));
        let long = "x".repeat(MAX_NAME_CHARS + 10);
        reg.rename_persona(&main, &long).unwrap();
        assert_eq!(
            reg.persona(&main).unwrap().name.chars().count(),
            MAX_NAME_CHARS
        );
        for n in 1..MAX_CONTEXTS {
            reg.add_context(&main, &format!("C{n}")).unwrap();
        }
        assert!(matches!(
            reg.add_context(&main, "uno más"),
            Err(RegistryError::Limit)
        ));
        for n in 1..MAX_PERSONAS {
            reg.add_persona(&format!("P{n}"), 1).unwrap();
        }
        assert!(matches!(
            reg.add_persona("otra", 1),
            Err(RegistryError::Limit)
        ));
    }

    #[test]
    fn new_persona_skips_folders_left_on_disk() {
        let tmp = TempRoot::new("carpetas");
        let root = tmp.root();
        fs::create_dir_all(root.persona_dir(&PersonaId::new("persona-2").unwrap())).unwrap();
        let mut reg = Registry::load(&root, 1);
        assert_eq!(reg.add_persona("Luis", 1).unwrap().as_str(), "persona-3");
    }

    #[test]
    fn wrong_password_repeated_delays_and_survives_restart() {
        let tmp = TempRoot::new("clave");
        let root = tmp.root();
        let mut reg = Registry::load(&root, 1);
        let id = PersonaId::default_persona();
        reg.set_password_hash(&id, Some(hash_password("buena clave").unwrap()))
            .unwrap();
        reg.save().unwrap();

        let mut reg = Registry::load(&root, 1);
        assert!(reg.persona(&id).unwrap().has_password());
        let mut now = 10_000;
        for _ in 0..2 {
            assert_eq!(
                reg.try_unlock(&id, "mala", now).unwrap(),
                Unlock::Denied {
                    wait: Duration::ZERO
                }
            );
            now += 100;
        }
        assert_eq!(
            reg.try_unlock(&id, "mala", now).unwrap(),
            Unlock::Denied {
                wait: Duration::from_secs(1)
            }
        );
        // Durante la espera ni la clave buena se verifica.
        assert_eq!(
            reg.try_unlock(&id, "buena clave", now + 500).unwrap(),
            Unlock::TooSoon {
                wait: Duration::from_millis(500)
            }
        );
        reg.save().unwrap();

        // Cerrar y abrir no reinicia la espera.
        let mut reg = Registry::load(&root, 1);
        assert_eq!(reg.unlock_wait(&id, now + 500), Duration::from_millis(500));
        now += 1_000;
        assert_eq!(
            reg.try_unlock(&id, "mala", now).unwrap(),
            Unlock::Denied {
                wait: Duration::from_secs(2)
            }
        );
        now += 2_000;
        assert_eq!(
            reg.try_unlock(&id, "buena clave", now).unwrap(),
            Unlock::Granted
        );
        assert_eq!(reg.unlock_wait(&id, now), Duration::ZERO);
        // Sin clave se abre con cualquier texto.
        reg.set_password_hash(&id, None).unwrap();
        assert_eq!(reg.try_unlock(&id, "", now).unwrap(), Unlock::Granted);
    }

    #[test]
    fn damaged_values_fall_back_one_by_one() {
        let tmp = TempRoot::new("tolerante");
        let root = tmp.root();
        let text = r##"{
            "version": 1,
            "personas": [
                {"id": "../fuera", "nombre": "Mala"},
                {"id": "ana", "nombre": "   ", "color": "rojo", "clave": 42,
                 "contextos": [
                    {"id": 3, "nombre": "Trabajo", "color": "#ABCDEF"},
                    {"id": 3, "nombre": "Repetido"},
                    {"id": 0, "nombre": "Cero"},
                    {"id": "x"}
                 ],
                 "siguiente_contexto": 2},
                {"id": "ana", "nombre": "Duplicada"},
                "no es un objeto"
            ]
        }"##;
        fs::write(Registry::path_in(&root), text).unwrap();
        let reg = Registry::load(&root, 1);
        assert_eq!(reg.personas().len(), 1);
        let p = &reg.personas()[0];
        assert_eq!(p.id.as_str(), "ana");
        assert_eq!(p.name, DEFAULT_NAME);
        assert_eq!(p.color, PALETTE[0]);
        // Clave ilegible: sigue cerrada.
        assert!(p.has_password());
        let ids: Vec<u32> = p.contexts.iter().map(|c| c.id).collect();
        assert_eq!(ids, [MAIN_CONTEXT_ID, 3]);
        assert_eq!(p.contexts[1].color, "#ABCDEF");
        assert_eq!(p.next_context, 4);
    }

    #[test]
    fn old_default_context_names_become_profiles() {
        let tmp = TempRoot::new("perfiles");
        let root = tmp.root();
        let text = r##"{"version": 1, "personas": [{"id": "ana", "nombre": "Ana",
            "contextos": [{"id": 1, "nombre": "Principal"}, {"id": 2, "nombre": "Contexto 2"},
                          {"id": 3, "nombre": "Contexto 7"}, {"id": 4}],
            "siguiente_contexto": 5}]}"##;
        fs::write(Registry::path_in(&root), text).unwrap();
        let reg = Registry::load(&root, 1);
        let names: Vec<&str> = reg.personas()[0]
            .contexts
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(names, ["Principal", "Perfil 2", "Contexto 7", "Perfil 4"]);
    }

    #[test]
    fn damaged_file_keeps_a_copy() {
        let tmp = TempRoot::new("danado");
        let root = tmp.root();
        fs::write(Registry::path_in(&root), "\u{feff}{ no es json").unwrap();
        let reg = Registry::load(&root, 1);
        assert_eq!(reg.personas()[0].id, PersonaId::default_persona());
        assert!(root.path().join(DAMAGED_NAME).exists());
        reg.save().unwrap();
        // Con BOM también se lee.
        let text = fs::read_to_string(Registry::path_in(&root)).unwrap();
        fs::write(Registry::path_in(&root), format!("\u{feff}{text}")).unwrap();
        let mut reg = Registry::load(&root, 1);
        assert!(reg.add_persona("Eva", 1).is_ok());
        reg.save().unwrap();
    }

    #[test]
    fn newer_file_is_not_overwritten() {
        let tmp = TempRoot::new("nuevo");
        let root = tmp.root();
        let text = r#"{"version": 2, "personas": [{"id": "ana", "nombre": "Ana"}]}"#;
        fs::write(Registry::path_in(&root), text).unwrap();
        let reg = Registry::load(&root, 1);
        assert_eq!(reg.personas()[0].name, "Ana");
        assert!(matches!(reg.save(), Err(RegistryError::ReadOnly)));
        assert_eq!(fs::read_to_string(Registry::path_in(&root)).unwrap(), text);
    }
}

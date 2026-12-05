//! Personas, contextos, bloqueo por clave y rutas de datos.

#![forbid(unsafe_code)]

mod password;
mod paths;
mod registry;

pub use password::{
    Lockout, MAX_PASSWORD_BYTES, MIN_PASSWORD_CHARS, PasswordError, check_password, hash_password,
    verify_password,
};
pub use paths::{DataRoot, InvalidPersonaId, PersonaId};
pub use registry::{
    Context, MAIN_CONTEXT_ID, MAX_CONTEXTS, MAX_NAME_CHARS, MAX_PERSONAS, Persona, Registry,
    RegistryError, Unlock,
};

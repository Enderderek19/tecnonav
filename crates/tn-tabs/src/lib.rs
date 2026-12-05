//! Modelo de pestañas y política de memoria. Lógica pura, sin Windows.
//!
//! - [`TabStrip`]: la tira de pestañas (orden, pestaña activa, estado de cada una).
//! - [`TabGroup`]: grupos de pestañas (nombre, color de una paleta cerrada, plegado).
//! - [`Session`]: foto de las pestañas para guardarla y restaurarla, con un formato
//!   de texto versionado que se trata como entrada no confiable al leerlo.
//!
//! El crate no hace entrada/salida: quien lo use decide dónde guardar el texto.

#![forbid(unsafe_code)]

mod groups;
mod memory;
mod session;
mod strip;

pub use groups::{GroupColor, GroupId, MAX_GROUP_NAME_CHARS, MAX_GROUPS, TabGroup};
pub use memory::{
    MemoryAction, MemoryPressure, MemorySettings, TabMemoryInfo, ViewState, effective_settings,
    next_check_in, plan_memory,
};
pub use session::{
    DEFAULT_CONTEXT, MAX_WINDOWS, Session, SessionError, SessionGroup, SessionSet, SessionTab,
};
pub use strip::{
    CLOSED_MEMORY, Closed, ClosedTab, CollapseResult, MovedTab, OpenPosition, Tab, TabId, TabStrip,
    next_close_seq,
};

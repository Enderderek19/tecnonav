//! Escudo: motor de bloqueo, listas y protección contra malware y phishing.
//!
//! Dos motores de `adblock`: uno de contenido (anuncios y rastreadores) y otro de
//! amenazas (malware y phishing). El [`Shield`] vive en el hilo de interfaz y solo
//! consulta. Leer listas, compilarlas y bajarlas pasa en un hilo de trabajo
//! ([`start_loading`]) y llega por un canal.

#![forbid(unsafe_code)]

mod cache;
mod contexto;
mod engines;
mod fetch;
mod lists;
mod loader;
mod preproceso;
mod recursos_manifiesto;
mod resources;
mod sha256;
mod threats;
mod ubo;

pub use engines::{Decision, Engines, RequestKind, Shield};
pub use lists::{ListKind, ListSource, default_lists};
pub use loader::{LoadSource, Loaded, start_loading, start_loading_offline, start_refresh};

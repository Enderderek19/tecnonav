//! `push.json` en la carpeta de la persona: `uaid` del equipo ante el servicio de push y las
//! suscripciones con sus llaves. Se escribe entero, en un archivo temporal que luego se renombra.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{Error, Result, crypto::Keys};

/// Tope de suscripciones por persona (el servidor acepta 100 por equipo).
pub const MAX_SUBSCRIPTIONS: usize = 100;

/// Una suscripción de una página.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    /// `channelID` en el servicio de push.
    pub id: String,
    /// Dirección que se le dio a la página.
    pub endpoint: String,
    /// Origen de la página (`https://intranet.ejemplo.com`).
    pub origin: String,
    /// Alcance del trabajador de servicio (`https://intranet.ejemplo.com/`).
    pub scope: String,
    /// Clave del servidor de la página (`applicationServerKey`, base64url).
    pub server_key: String,
    /// Escalar privado (base64url).
    pub private: String,
    /// Secreto `auth` (base64url).
    pub auth: String,
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription")
            .field("id", &self.id)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl Subscription {
    /// Llaves para descifrar.
    pub fn keys(&self) -> Result<Keys> {
        Keys::from_saved(&self.private, &self.auth)
    }

    /// Lo que la página ve con `subscription.toJSON()`.
    pub fn page_json(&self) -> Result<serde_json::Value> {
        let keys = self.keys()?;
        Ok(serde_json::json!({
            "endpoint": self.endpoint,
            "expirationTime": null,
            "keys": { "p256dh": keys.p256dh(), "auth": keys.auth_b64() },
            "serverKey": self.server_key,
        }))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.private);
        zeroize::Zeroize::zeroize(&mut self.auth);
    }
}

/// Contenido de `push.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PushFile {
    /// `uaid` del equipo ante el servicio de push (lo da el servicio). Vacío hasta la primera
    /// suscripción.
    #[serde(default)]
    pub token: String,
    /// Suscripciones.
    #[serde(default)]
    pub subscriptions: Vec<Subscription>,
}

impl std::fmt::Debug for PushFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushFile")
            .field("subscriptions", &self.subscriptions)
            .finish_non_exhaustive()
    }
}

impl Drop for PushFile {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.token);
    }
}

/// Ruta de `push.json` dentro de la carpeta de la persona.
#[must_use]
pub fn path_in(folder: &Path) -> PathBuf {
    folder.join("push.json")
}

impl PushFile {
    /// Lee el archivo; si no existe, uno vacío. Si está dañado se empieza de cero (las páginas
    /// vuelven a suscribirse) y se avisa en el registro.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read(path) else {
            return Self::default();
        };
        let text = Zeroizing::new(text);
        match serde_json::from_slice(&text) {
            Ok(file) => file,
            Err(_) => {
                log::warn!("push: push.json dañado; se empieza sin suscripciones");
                Self::default()
            }
        }
    }

    /// Guarda el archivo entero.
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = Zeroizing::new(
            serde_json::to_vec_pretty(self).map_err(|_| Error::Format("push.json"))?,
        );
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, &*text)?;
        fs::rename(&temp, path)?;
        Ok(())
    }

    /// Suscripción de ese alcance, si hay.
    #[must_use]
    pub fn find(&self, origin: &str, scope: &str) -> Option<&Subscription> {
        self.subscriptions
            .iter()
            .find(|s| s.origin == origin && s.scope == scope)
    }

    /// Suscripción por su id en el servidor.
    #[must_use]
    pub fn by_id(&self, id: &str) -> Option<&Subscription> {
        self.subscriptions.iter().find(|s| s.id == id)
    }

    /// Quita la de ese alcance y la devuelve.
    pub fn remove(&mut self, origin: &str, scope: &str) -> Option<Subscription> {
        let index = self
            .subscriptions
            .iter()
            .position(|s| s.origin == origin && s.scope == scope)?;
        Some(self.subscriptions.remove(index))
    }

    /// Quita todas las de un origen (la persona quitó el permiso de notificaciones).
    pub fn remove_origin(&mut self, origin: &str) -> Vec<Subscription> {
        let (gone, keep) = std::mem::take(&mut self.subscriptions)
            .into_iter()
            .partition(|s| s.origin == origin);
        self.subscriptions = keep;
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(id: &str, origin: &str) -> Subscription {
        let keys = Keys::generate().expect("llaves");
        Subscription {
            id: id.to_owned(),
            endpoint: format!("https://push.ejemplo/p/{id}"),
            origin: origin.to_owned(),
            scope: format!("{origin}/"),
            server_key: "AQID".to_owned(),
            private: keys.private_b64().to_string(),
            auth: keys.auth_b64(),
        }
    }

    #[test]
    fn save_load_and_lookups() {
        let dir = std::env::temp_dir().join(format!("tn-push-prueba-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("carpeta");
        let path = path_in(&dir);
        let mut file = PushFile::load(&path);
        assert!(file.subscriptions.is_empty());
        file.token = "e713a7aa915a4714be7fe132cafabe2a".to_owned();
        file.subscriptions.push(sub("a", "https://uno.ejemplo"));
        file.subscriptions.push(sub("b", "https://dos.ejemplo"));
        file.save(&path).expect("guardar");
        let mut again = PushFile::load(&path);
        assert_eq!(again.token, file.token);
        assert_eq!(again.subscriptions, file.subscriptions);
        assert!(
            again
                .find("https://uno.ejemplo", "https://uno.ejemplo/")
                .is_some()
        );
        assert!(again.by_id("b").is_some());
        assert!(again.subscriptions[0].keys().is_ok());
        assert!(again.subscriptions[0].page_json().is_ok());
        assert_eq!(again.remove_origin("https://dos.ejemplo").len(), 1);
        assert_eq!(again.subscriptions.len(), 1);
        fs::write(&path, b"{roto").expect("escribir");
        assert!(PushFile::load(&path).subscriptions.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}

//! Avisos de página propios: `alert`, `confirm`, `prompt`, `beforeunload` (`ScriptDialogOpening`)
//! y autenticación básica (`BasicAuthenticationRequested`).
//!
//! Con [`crate::UiOptions::dialogs`] los diálogos del motor no salen: la página espera mientras
//! la aplicación muestra su propio aviso (aplazamiento) y responde. Soltar la petición sin
//! responder cancela. Los mensajes llegan recortados y nada de esto (mensajes, textos,
//! credenciales) va a registros (regla 6). Las credenciales no tienen `Debug` con contenido y se
//! borran de la memoria al soltarlas.

use std::{fmt, rc::Rc};

use webview2_com::{
    BasicAuthenticationRequestedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2_10, ICoreWebView2BasicAuthenticationRequestedEventArgs,
        ICoreWebView2ScriptDialogOpeningEventArgs,
    },
    ScriptDialogOpeningEventHandler,
};
use windows::core::{Interface, PCWSTR};
use zeroize::Zeroizing;

use crate::{
    Result, Shared, UiEvent, read_string,
    ui::{origin_of, truncate_chars},
};

/// Máximo de caracteres del mensaje de un diálogo.
pub const DIALOG_MESSAGE_LIMIT: usize = 4096;
/// Máximo de caracteres del reino de una autenticación.
pub const REALM_LIMIT: usize = 256;

/// Qué diálogo pidió la página.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptDialogKind {
    Alert,
    Confirm,
    Prompt,
    /// «¿Salir de esta página?»: aceptar es salir.
    BeforeUnload,
}

impl ScriptDialogKind {
    /// A partir de `COREWEBVIEW2_SCRIPT_DIALOG_KIND` (0 alert, 1 confirm, 2 prompt, 3
    /// beforeunload). Lógica pura; lo desconocido se trata como `Alert` (solo informa).
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            1 => Self::Confirm,
            2 => Self::Prompt,
            3 => Self::BeforeUnload,
            _ => Self::Alert,
        }
    }
}

/// Respuesta a un diálogo.
enum DialogAnswer {
    Accept(Option<String>),
    Cancel,
}

/// Un diálogo de página que la aplicación debe mostrar.
pub struct ScriptDialogRequest {
    pub kind: ScriptDialogKind,
    /// Mensaje de la página, recortado a [`DIALOG_MESSAGE_LIMIT`] caracteres.
    pub message: String,
    /// Texto por omisión de un `prompt` (vacío en los demás).
    pub default_text: String,
    /// Origen de la página que lo pidió (`esquema://host[:puerto]`).
    pub origin: String,
    finish: Option<Box<dyn FnOnce(DialogAnswer)>>,
}

impl ScriptDialogRequest {
    /// Aceptar (OK, Sí, Salir). En un `prompt`, el texto que escribió la persona.
    pub fn accept(mut self, prompt_text: Option<&str>) {
        self.answer(DialogAnswer::Accept(prompt_text.map(str::to_owned)));
    }

    /// Cancelar (Cancelar, cerrar).
    pub fn cancel(mut self) {
        self.answer(DialogAnswer::Cancel);
    }

    fn answer(&mut self, answer: DialogAnswer) {
        if let Some(finish) = self.finish.take() {
            finish(answer);
        }
    }
}

impl Drop for ScriptDialogRequest {
    fn drop(&mut self) {
        if let Some(finish) = self.finish.take() {
            finish(DialogAnswer::Cancel);
        }
    }
}

impl fmt::Debug for ScriptDialogRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScriptDialogRequest")
            .field("kind", &self.kind)
            .finish()
    }
}

/// Usuario y contraseña de una autenticación. Se borran de la memoria al soltarlos; el `Debug`
/// no muestra el contenido.
pub struct Credentials {
    pub username: Zeroizing<String>,
    pub password: Zeroizing<String>,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credentials(..)")
    }
}

/// Una página pide usuario y contraseña (autenticación básica HTTP).
pub struct AuthRequest {
    /// Origen del servidor que pide (`esquema://host[:puerto]`).
    pub origin: String,
    /// Reino (`realm`) que declara el servidor, recortado a [`REALM_LIMIT`] caracteres. Lo
    /// escribe el servidor: no es de confianza.
    pub realm: String,
    finish: Option<Box<dyn FnOnce(Option<Credentials>)>>,
}

impl AuthRequest {
    /// Responder con las credenciales que escribió la persona.
    pub fn submit(mut self, credentials: Credentials) {
        if let Some(finish) = self.finish.take() {
            finish(Some(credentials));
        }
    }

    /// La persona canceló: la página recibe el 401.
    pub fn cancel(mut self) {
        if let Some(finish) = self.finish.take() {
            finish(None);
        }
    }
}

impl Drop for AuthRequest {
    fn drop(&mut self) {
        if let Some(finish) = self.finish.take() {
            finish(None);
        }
    }
}

impl fmt::Debug for AuthRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuthRequest(..)")
    }
}

/// Texto UTF-16 terminado en cero que se borra al soltarlo (para que el motor lo copie sin dejar
/// una copia nuestra con la contraseña).
fn wide_zeroizing(text: &str) -> Zeroizing<Vec<u16>> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    Zeroizing::new(wide)
}

/// Registra los dos manejadores. Los dos miran la opción en cada evento: apagada, no hacen nada y
/// el motor muestra lo suyo.
pub(crate) fn register(core: &ICoreWebView2, shared: &Rc<Shared>) -> Result<()> {
    let mut token = 0i64;
    let s = shared.clone();
    let handler = ScriptDialogOpeningEventHandler::create(Box::new(move |_, args| {
        if !s.ui_options.get().dialogs {
            return Ok(());
        }
        let Some(args) = args else {
            return Ok(());
        };
        on_script_dialog(&s, &args);
        Ok(())
    }));
    // SAFETY: interfaz COM y manejador válidos; el token no se usa porque el manejador vive
    // tanto como la vista.
    unsafe { core.add_ScriptDialogOpening(&handler, &mut token) }?;

    match core.cast::<ICoreWebView2_10>() {
        Ok(core10) => {
            let s = shared.clone();
            let handler =
                BasicAuthenticationRequestedEventHandler::create(Box::new(move |_, args| {
                    if !s.ui_options.get().dialogs {
                        return Ok(());
                    }
                    let Some(args) = args else {
                        return Ok(());
                    };
                    on_auth(&s, &args);
                    Ok(())
                }));
            // SAFETY: igual que arriba.
            unsafe { core10.add_BasicAuthenticationRequested(&handler, &mut token) }?;
        }
        Err(err) => log::warn!("el runtime no ofrece ICoreWebView2_10 (autenticación): {err}"),
    }
    Ok(())
}

fn on_script_dialog(shared: &Rc<Shared>, args: &ICoreWebView2ScriptDialogOpeningEventArgs) {
    // SAFETY: `args` válido en su hilo; el aplazamiento mantiene viva la petición hasta que el
    // responder (o su `Drop`) la complete.
    let Ok(deferral) = (unsafe { args.GetDeferral() }) else {
        return;
    };
    let mut raw_kind = Default::default();
    // SAFETY: `args` válido en su hilo; puntero a un local vivo;
    // `read_string` libera las cadenas.
    let (message, default_text, uri) = unsafe {
        let _ = args.Kind(&mut raw_kind);
        (
            read_string(|out| args.Message(out)).unwrap_or_default(),
            read_string(|out| args.DefaultText(out)).unwrap_or_default(),
            read_string(|out| args.Uri(out)).unwrap_or_default(),
        )
    };
    let kind = ScriptDialogKind::from_raw(raw_kind.0);
    log::info!("diálogo de página pedido: tipo {}", raw_kind.0);
    let reply = args.clone();
    let finish = move |answer: DialogAnswer| {
        // SAFETY: interfaces COM válidas, usadas en el hilo de interfaz que las recibió.
        unsafe {
            if let DialogAnswer::Accept(text) = answer {
                if let Some(text) = text {
                    let wide = wide_zeroizing(&text);
                    let _ = reply.SetResultText(PCWSTR(wide.as_ptr()));
                }
                let _ = reply.Accept();
            }
            let _ = deferral.Complete();
        }
    };
    let request = ScriptDialogRequest {
        kind,
        message: truncate_chars(&message, DIALOG_MESSAGE_LIMIT),
        default_text: truncate_chars(&default_text, DIALOG_MESSAGE_LIMIT),
        origin: origin_of(&uri),
        finish: Some(Box::new(finish)),
    };
    // Sin manejador o con reentrada se suelta aquí y su `Drop` cancela.
    let _ = shared.ui.with(move |h| h(UiEvent::ScriptDialog(request)));
}

fn on_auth(shared: &Rc<Shared>, args: &ICoreWebView2BasicAuthenticationRequestedEventArgs) {
    // SAFETY: `args` válido en su hilo; el aplazamiento mantiene viva la petición.
    let Ok(deferral) = (unsafe { args.GetDeferral() }) else {
        return;
    };
    // SAFETY: igual; `read_string` libera las cadenas.
    let (uri, challenge) = unsafe {
        (
            read_string(|out| args.Uri(out)).unwrap_or_default(),
            read_string(|out| args.Challenge(out)).unwrap_or_default(),
        )
    };
    let reply = args.clone();
    let finish = move |credentials: Option<Credentials>| {
        // SAFETY: interfaces COM válidas, usadas en el hilo de interfaz que las recibió.
        unsafe {
            match credentials {
                Some(credentials) => {
                    let sent = reply.Response().and_then(|response| {
                        let user = wide_zeroizing(&credentials.username);
                        let pass = wide_zeroizing(&credentials.password);
                        response
                            .SetUserName(PCWSTR(user.as_ptr()))
                            .and_then(|()| response.SetPassword(PCWSTR(pass.as_ptr())))
                    });
                    if sent.is_err() {
                        let _ = reply.SetCancel(true);
                    }
                }
                None => {
                    let _ = reply.SetCancel(true);
                }
            }
            let _ = deferral.Complete();
        }
    };
    log::info!("autenticación pedida");
    let request = AuthRequest {
        origin: origin_of(&uri),
        realm: truncate_chars(&challenge, REALM_LIMIT),
        finish: Some(Box::new(finish)),
    };
    // Sin manejador o con reentrada se suelta aquí y su `Drop` cancela.
    let _ = shared.ui.with(move |h| h(UiEvent::Auth(request)));
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn tipos_de_dialogo() {
        assert_eq!(ScriptDialogKind::from_raw(0), ScriptDialogKind::Alert);
        assert_eq!(ScriptDialogKind::from_raw(1), ScriptDialogKind::Confirm);
        assert_eq!(ScriptDialogKind::from_raw(2), ScriptDialogKind::Prompt);
        assert_eq!(
            ScriptDialogKind::from_raw(3),
            ScriptDialogKind::BeforeUnload
        );
        assert_eq!(ScriptDialogKind::from_raw(77), ScriptDialogKind::Alert);
    }

    fn request(log: &Rc<RefCell<Vec<String>>>) -> ScriptDialogRequest {
        let sink = log.clone();
        ScriptDialogRequest {
            kind: ScriptDialogKind::Prompt,
            message: String::new(),
            default_text: String::new(),
            origin: String::new(),
            finish: Some(Box::new(move |a| {
                sink.borrow_mut().push(match a {
                    DialogAnswer::Accept(t) => format!("ok:{}", t.unwrap_or_default()),
                    DialogAnswer::Cancel => "cancel".to_owned(),
                });
            })),
        }
    }

    #[test]
    fn soltar_cancela_y_aceptar_lleva_el_texto() {
        let log = Rc::new(RefCell::new(Vec::new()));
        drop(request(&log));
        request(&log).accept(Some("hola"));
        request(&log).cancel();
        assert_eq!(*log.borrow(), vec!["cancel", "ok:hola", "cancel"]);
    }

    #[test]
    fn credenciales_sin_contenido_en_debug() {
        let c = Credentials {
            username: Zeroizing::new("ana".into()),
            password: Zeroizing::new("secreta".into()),
        };
        let texto = format!("{c:?}");
        assert!(!texto.contains("ana") && !texto.contains("secreta"));
    }

    #[test]
    fn texto_ancho_termina_en_cero() {
        let w = wide_zeroizing("ñ");
        assert_eq!(w.last(), Some(&0));
        assert_eq!(w.len(), 2);
    }
}

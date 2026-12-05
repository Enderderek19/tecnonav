//! Avisos de Windows (avisos push de las páginas, 1.15.0).
//!
//! Windows solo muestra avisos de una aplicación de escritorio con identidad registrada: el
//! instalador pone `HKCU\Software\Classes\AppUserModelId\TECNOSOFTT.TecnoNav` con su nombre e
//! ícono. Sin esa clave (copia portable) `Show` no falla pero el aviso no sale.
//! El clic llega en un hilo del sistema: quien llama manda su aviso al hilo de interfaz.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{ToastNotification, ToastNotificationManager},
    core::{HSTRING, IInspectable},
};

/// Identidad de los avisos de TECNO NAV (la misma del instalador).
pub const TOAST_APP_ID: &str = "TECNOSOFTT.TecnoNav";

/// Avisos vivos: se guardan para que su clic siga llegando. Los más viejos se sueltan.
static LIVE: Mutex<VecDeque<ToastNotification>> = Mutex::new(VecDeque::new());
const MAX_LIVE: usize = 20;

fn escape(text: &str, max: usize) -> String {
    let mut out = String::new();
    for ch in text.chars().take(max) {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// Ícono grande del aviso: el que deja el instalador junto al ejecutable. Si no está (copia
/// portable), el aviso sale sin él: con una imagen que no carga, Windows no lo muestra.
const LOGO_FILE: &str = "tecnonav-aviso.png";

fn logo_path() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join(LOGO_FILE);
    path.is_file().then_some(path)
}

/// XML del aviso: título, texto, de qué sitio viene y el ícono de TECNO NAV en grande.
/// Escenario recordatorio (1.15.2, pedido del dueño: «no se ven tan bien»): el aviso queda en
/// pantalla hasta que la persona lo abre o lo cierra, con su sonido y dos botones. Windows exige
/// al menos un botón para respetar ese escenario.
fn toast_xml(title: &str, body: &str, site: &str, logo: Option<&Path>) -> String {
    let image = logo.map_or_else(String::new, |path| {
        format!(
            "<image placement=\"appLogoOverride\" src=\"{}\"/>",
            escape(&path.to_string_lossy(), 400)
        )
    });
    format!(
        "<toast scenario=\"reminder\" activationType=\"foreground\" launch=\"abrir\">\
         <visual><binding template=\"ToastGeneric\"><text hint-maxLines=\"2\">{}</text>\
         <text>{}</text><text placement=\"attribution\">{}</text>{image}</binding></visual>\
         <actions><action content=\"Abrir\" arguments=\"abrir\" activationType=\"foreground\"/>\
         <action content=\"Cerrar\" arguments=\"dismiss\" activationType=\"system\"/></actions>\
         <audio src=\"ms-winsoundevent:Notification.Reminder\"/></toast>",
        escape(title, 200),
        escape(body, 600),
        escape(site, 120)
    )
}

/// Aviso propio de TECNO NAV (no de un sitio): se va solo a los 25 segundos, sin sonido de
/// recordatorio y con un único botón «Entendido». No pide nada: solo informa.
fn own_toast_xml(title: &str, body: &str, attribution: &str, logo: Option<&Path>) -> String {
    let image = logo.map_or_else(String::new, |path| {
        format!(
            "<image placement=\"appLogoOverride\" src=\"{}\"/>",
            escape(&path.to_string_lossy(), 400)
        )
    });
    format!(
        "<toast duration=\"long\" activationType=\"foreground\" launch=\"propio\">         <visual><binding template=\"ToastGeneric\"><text hint-maxLines=\"2\">{}</text>         <text>{}</text><text placement=\"attribution\">{}</text>{image}</binding></visual>         <actions><action content=\"Entendido\" arguments=\"dismiss\" activationType=\"system\"/></actions>         </toast>",
        escape(title, 200),
        escape(body, 600),
        escape(attribution, 120)
    )
}

/// Muestra un aviso de Windows. `on_click` corre en un hilo del sistema al hacer clic.
pub fn show_toast(
    title: &str,
    body: &str,
    site: &str,
    on_click: impl Fn() + Send + Sync + 'static,
) -> windows::core::Result<()> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(toast_xml(
        title,
        body,
        site,
        logo_path().as_deref(),
    )))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, _| {
            on_click();
            Ok(())
        },
    ))?;
    show(toast)
}

/// Muestra un aviso propio de TECNO NAV (actualización), sin acción al hacer clic.
pub fn show_own_toast(title: &str, body: &str, attribution: &str) -> windows::core::Result<()> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(own_toast_xml(
        title,
        body,
        attribution,
        logo_path().as_deref(),
    )))?;
    show(ToastNotification::CreateToastNotification(&doc)?)
}

fn show(toast: ToastNotification) -> windows::core::Result<()> {
    let notifier =
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(TOAST_APP_ID))?;
    notifier.Show(&toast)?;
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    live.push_back(toast);
    while live.len() > MAX_LIVE {
        live.pop_front();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_toast_has_one_button_and_no_reminder() {
        let xml = own_toast_xml(
            "Hay <una> versión",
            "Texto",
            "Actualización automática",
            None,
        );
        assert!(!xml.contains("scenario="));
        assert!(!xml.contains("Abrir"));
        assert!(!xml.contains("<audio"));
        assert!(xml.contains("Entendido"));
        assert!(xml.contains("Hay &lt;una&gt; versión"));
        assert!(
            XmlDocument::new()
                .and_then(|d| d.LoadXml(&HSTRING::from(xml)))
                .is_ok()
        );
    }

    #[test]
    fn xml_escapes_page_text() {
        let xml = toast_xml(
            "<b>Hola</b> & \"todos\"",
            "línea\u{0007}",
            "intranet.ejemplo",
            Some(Path::new(r"C:\Program Files\TECNO NAV\tecnonav-aviso.png")),
        );
        assert!(xml.contains("&lt;b&gt;Hola&lt;/b&gt; &amp; &quot;todos&quot;"));
        assert!(xml.contains("<text>línea</text>"));
        assert!(xml.contains("scenario=\"reminder\""));
        assert!(xml.contains("appLogoOverride"));
        assert!(!toast_xml("a", "b", "c", None).contains("<image"));
        assert!(
            XmlDocument::new()
                .and_then(|d| d.LoadXml(&HSTRING::from(xml)))
                .is_ok()
        );
    }

    /// Manda el aviso real directo al centro de avisos, sin que salte en pantalla
    /// (`SuppressPopup`), con la etiqueta `tn-prueba`. Quien corre la prueba mira en el historial
    /// de Windows que llegó (con una imagen que no carga, Windows lo descarta) y lo quita
    /// mostrando otro aviso con la misma etiqueta que vence a los 2 s: `History.Remove` no
    /// encuentra avisos sin grupo.
    /// Necesita la identidad del instalador: `cargo test -p tn-shell -- --ignored toast_lands`.
    #[test]
    #[ignore = "usa la identidad de avisos instalada"]
    fn toast_lands_in_history() {
        let logo = std::env::var_os("LOCALAPPDATA")
            .map(|dir| {
                PathBuf::from(dir)
                    .join("Programs")
                    .join("TECNO NAV")
                    .join(LOGO_FILE)
            })
            .filter(|p| p.is_file());
        assert!(logo.is_some(), "falta el ícono instalado");
        let doc = XmlDocument::new().unwrap();
        doc.LoadXml(&HSTRING::from(toast_xml(
            "Prueba de TECNO NAV",
            "Aviso de prueba",
            "prueba.local",
            logo.as_deref(),
        )))
        .unwrap();
        let toast = ToastNotification::CreateToastNotification(&doc).unwrap();
        let tag = HSTRING::from("tn-prueba");
        toast.SetTag(&tag).unwrap();
        toast.SetSuppressPopup(true).unwrap();
        let id = HSTRING::from(TOAST_APP_ID);
        ToastNotificationManager::CreateToastNotifierWithId(&id)
            .unwrap()
            .Show(&toast)
            .unwrap();
    }
}

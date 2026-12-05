//! Avisos de página (Etapa 10): `alert`, `confirm`, `prompt`, `beforeunload` y autenticación
//! básica, dibujados con el diálogo propio de la interfaz en vez de los de Edge.
//!
//! Es el mismo diálogo modal de la interfaz (deshabilita la ventana principal mientras está
//! abierto y corre su propio bucle de mensajes): modal a la ventana, no solo a la pestaña,
//! porque la interfaz no tiene una capa por pestaña donde alojarlo.
//!
//! Lo que dice la página es texto no confiable. Aquí solo se arma el diálogo: quien integra
//! decide el título, recorta el mensaje y pone siempre a la vista el origen (ver
//! `tn-app::app::interfaz_flow`). El diálogo lo pinta como texto plano.

use std::time::Duration;

use crate::{
    Secret,
    dialog::{Field, Options, Outcome, Prompt},
};

/// Un campo de texto del aviso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageField {
    pub label: &'static str,
    /// Texto con que empieza (el valor por omisión de un `prompt`).
    pub value: String,
    /// Oculta lo escrito (una contraseña).
    pub secret: bool,
}

/// Lo que se le muestra a la persona.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageDialog {
    pub title: String,
    /// Mensaje en texto plano; puede llevar saltos de línea.
    pub message: String,
    pub fields: Vec<PageField>,
    /// Botón principal («Aceptar», «Salir», «Iniciar sesión»).
    pub confirm: &'static str,
    /// Botón secundario; `None` lo quita (un `alert`).
    pub cancel: Option<&'static str>,
    /// Botón extra a la izquierda («No permitir más»); responde [`PageAnswer::Extra`].
    pub extra: Option<&'static str>,
    /// Lo pide TECNO NAV y no una página (la clave maestra): franja navy con la llave y anclado a
    /// la barra de direcciones. Un aviso de página nunca lo lleva (G12-02).
    pub own: bool,
    /// Se cancela solo a este plazo, y lo escrito se borra.
    pub timeout: Option<Duration>,
}

/// Cómo respondió la persona.
pub enum PageAnswer {
    /// Botón principal o Enter: el texto de cada campo, en orden y tal cual (sin recortar). Cada
    /// uno es un [`Secret`]: se sobrescribe al soltarse (importa en las contraseñas).
    Accepted(Vec<Secret>),
    /// El botón extra.
    Extra,
    /// Cancelar, Esc o cerrar.
    Cancelled,
}

impl std::fmt::Debug for PageAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Nunca el contenido: puede ser una contraseña.
        match self {
            Self::Accepted(values) => write!(f, "PageAnswer::Accepted({} campos)", values.len()),
            Self::Extra => f.write_str("PageAnswer::Extra"),
            Self::Cancelled => f.write_str("PageAnswer::Cancelled"),
        }
    }
}

/// Alto en DIP que necesita el mensaje: una línea por salto y por cada ~54 caracteres que el
/// ancho del diálogo admite, entre 2 y 7 líneas. Lógica pura.
pub(crate) fn message_height(message: &str) -> f32 {
    const CHARS_PER_LINE: usize = 54;
    const LINE: f32 = 20.0;
    let lines: usize = message
        .split('\n')
        .map(|l| l.chars().count().div_ceil(CHARS_PER_LINE).max(1))
        .sum();
    lines.clamp(2, 7) as f32 * LINE + 6.0
}

/// Los ajustes y la petición del diálogo propio para `dialog`. Lógica pura.
pub(crate) fn build(dialog: &PageDialog) -> (Prompt, Options) {
    let prompt = Prompt {
        title: dialog.title.clone(),
        message: Some(dialog.message.clone()),
        fields: dialog
            .fields
            .iter()
            .map(|f| Field {
                label: f.label,
                value: f.value.clone(),
            })
            .collect(),
        choice: None,
        extra: dialog.extra,
        confirm: dialog.confirm,
    };
    let options = Options {
        cancel_label: dialog.cancel,
        raw: true,
        secret: dialog.fields.iter().map(|f| f.secret).collect(),
        message_h: message_height(&dialog.message),
        own: dialog.own,
        anchor: None,
        timeout: dialog.timeout,
    };
    (prompt, options)
}

/// La respuesta del diálogo propio como [`PageAnswer`]. Lógica pura.
pub(crate) fn answer(outcome: Outcome) -> PageAnswer {
    match outcome {
        Outcome::Saved { values, .. } => {
            PageAnswer::Accepted(values.into_iter().map(Secret::new).collect())
        }
        Outcome::Extra => PageAnswer::Extra,
        Outcome::Cancelled => PageAnswer::Cancelled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert() -> PageDialog {
        PageDialog {
            title: "Mensaje de https://ejemplo.com".into(),
            message: "Hola".into(),
            fields: Vec::new(),
            confirm: "Aceptar",
            cancel: None,
            extra: None,
            own: false,
            timeout: None,
        }
    }

    #[test]
    fn solo_lo_propio_lleva_la_franja_y_el_plazo() {
        let (_, options) = build(&alert());
        assert!(!options.own && options.timeout.is_none());
        let (_, options) = build(&PageDialog {
            own: true,
            timeout: Some(Duration::from_secs(5)),
            ..alert()
        });
        assert!(options.own);
        assert_eq!(options.timeout, Some(Duration::from_secs(5)));
    }

    #[test]
    fn un_alert_no_tiene_cancelar_ni_campos() {
        let (prompt, options) = build(&alert());
        assert_eq!(options.cancel_label, None);
        assert!(prompt.fields.is_empty());
        assert!(options.raw);
        assert_eq!(prompt.confirm, "Aceptar");
        assert_eq!(prompt.message.as_deref(), Some("Hola"));
    }

    #[test]
    fn el_boton_extra_pasa_al_dialogo() {
        let dialog = PageDialog {
            extra: Some("No permitir más"),
            ..alert()
        };
        let (prompt, _) = build(&dialog);
        assert_eq!(prompt.extra, Some("No permitir más"));
        assert_eq!(build(&alert()).0.extra, None);
    }

    #[test]
    fn la_contrasena_va_oculta_y_el_usuario_no() {
        let dialog = PageDialog {
            fields: vec![
                PageField {
                    label: "Usuario",
                    value: String::new(),
                    secret: false,
                },
                PageField {
                    label: "Contraseña",
                    value: String::new(),
                    secret: true,
                },
            ],
            cancel: Some("Cancelar"),
            confirm: "Iniciar sesión",
            ..alert()
        };
        let (prompt, options) = build(&dialog);
        assert_eq!(options.secret, vec![false, true]);
        assert_eq!(prompt.fields.len(), 2);
        assert_eq!(options.cancel_label, Some("Cancelar"));
    }

    #[test]
    fn la_respuesta_no_recorta_ni_muestra_el_texto() {
        let answered = answer(Outcome::Saved {
            values: vec!["  con espacios  ".into(), "clave".into()],
            choice: 0,
        });
        match &answered {
            PageAnswer::Accepted(values) => {
                assert_eq!(values[0].expose(), "  con espacios  ");
                assert_eq!(values[1].expose(), "clave");
            }
            PageAnswer::Extra | PageAnswer::Cancelled => panic!("debía aceptarse"),
        }
        let shown = format!("{answered:?}");
        assert!(!shown.contains("clave") && !shown.contains("espacios"));
        assert!(matches!(answer(Outcome::Cancelled), PageAnswer::Cancelled));
        assert!(matches!(answer(Outcome::Extra), PageAnswer::Extra));
    }

    #[test]
    fn el_alto_del_mensaje_crece_y_se_acota() {
        assert_eq!(message_height("Hola"), 2.0 * 20.0 + 6.0);
        // Dos párrafos cortos.
        assert_eq!(message_height("a\n\nb"), 3.0 * 20.0 + 6.0);
        // Un texto muy largo no pasa de 7 líneas.
        assert_eq!(message_height(&"x".repeat(5000)), 7.0 * 20.0 + 6.0);
    }
}

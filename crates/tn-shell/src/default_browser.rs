//! TECNO NAV como navegador predeterminado de Windows.
//!
//! El registro lo hace el instalador (`instalador/tecnonav.iss`, en las claves de la persona, sin
//! administrador). Aquí solo se pregunta cómo está y se abre la pantalla de Windows donde la
//! persona lo elige: Windows no deja cambiarlo de otra forma.

use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
        },
        UI::Shell::{ASSOCF_NONE, ASSOCSTR_PROGID, AssocQueryStringW},
    },
    core::{PWSTR, w},
};

use crate::native;

/// Identificador con el que el instalador registra las direcciones web.
const PROG_ID: &str = "TecnoNavURL";
/// Pantalla de aplicaciones predeterminadas, ya en la ficha de TECNO NAV (Windows 11). En las
/// versiones que no conocen el parámetro abre la lista general.
const SETTINGS: &str = "ms-settings:defaultapps?registeredAppUser=TECNO%20NAV";

/// `Some(true)` si los enlaces `https` abren aquí; `Some(false)` si los abre otro; `None` si
/// TECNO NAV no está registrado en este equipo (versión portable).
pub fn default_browser() -> Option<bool> {
    registered().then(|| https_handler().is_some_and(|id| id.eq_ignore_ascii_case(PROG_ID)))
}

/// El instalador dejó a TECNO NAV en la lista de aplicaciones de Windows: de la persona, o del
/// equipo si se instaló para todos.
fn registered() -> bool {
    registered_in(HKEY_CURRENT_USER) || registered_in(HKEY_LOCAL_MACHINE)
}

fn registered_in(root: HKEY) -> bool {
    let mut size = 0u32;
    // SAFETY: cadenas estáticas; sin búfer solo se pregunta el tamaño.
    let status = unsafe {
        RegGetValueW(
            root,
            w!("Software\\RegisteredApplications"),
            w!("TECNO NAV"),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    status == ERROR_SUCCESS && size > 2
}

/// Identificador de quien abre hoy los enlaces `https`.
fn https_handler() -> Option<String> {
    let mut text = [0u16; 128];
    let mut len = text.len() as u32;
    // SAFETY: `text` y `len` son destinos válidos y `len` lleva la capacidad del búfer.
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_PROGID,
            w!("https"),
            None,
            Some(PWSTR(text.as_mut_ptr())),
            &mut len,
        )
    }
    .ok()
    .ok()?;
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    String::from_utf16(&text[..end]).ok()
}

/// Abre la pantalla de Windows donde se elige el navegador. Solo por un clic de la persona y
/// fuera del hilo de la interfaz. `false` si no se pudo.
pub fn open_default_apps() -> bool {
    native::open_system_uri(SETTINGS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_windows_never_fails() {
        // Registrado o no, la consulta responde; sin registro no hay estado que mostrar.
        if !registered() {
            assert_eq!(default_browser(), None);
        }
        let _ = https_handler();
    }

    /// Lo que el instalador escribe en el registro: clave, nombre del valor y dato.
    fn installer_entries() -> Vec<(String, String, String)> {
        let script = include_str!("../../../instalador/tecnonav.iss");
        let field = |line: &str, name: &str| {
            let (_, rest) = line.split_once(&format!("{name}: \""))?;
            // Dentro de las comillas, `""` es una comilla.
            let mut text = String::new();
            let mut chars = rest.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '"' if chars.peek() == Some(&'"') => {
                        chars.next();
                        text.push('"');
                    }
                    '"' => break,
                    c => text.push(c),
                }
            }
            Some(text)
        };
        script
            .lines()
            .filter(|line| line.starts_with("Root: HKA;"))
            .map(|line| {
                let part = |name| field(line, name).unwrap_or_else(|| panic!("{name}: {line}"));
                (part("Subkey"), part("ValueName"), part("ValueData"))
            })
            .collect()
    }

    #[test]
    fn el_instalador_registra_lo_que_aqui_se_pregunta() {
        let entries = installer_entries();
        let value = |key: &str, name: &str| {
            entries
                .iter()
                .find(|(k, n, _)| k == key && n == name)
                .map(|(_, _, data)| data.as_str())
        };
        // El nombre que se pregunta es el mismo que abre la ficha de Windows.
        let capabilities = value(r"Software\RegisteredApplications", "TECNO NAV").unwrap();
        assert!(SETTINGS.ends_with("registeredAppUser=TECNO%20NAV"));
        for scheme in ["http", "https"] {
            let key = format!(r"{capabilities}\URLAssociations");
            assert_eq!(value(&key, scheme), Some(PROG_ID));
        }
        // Todo tipo que se ofrece existe como clase, y su orden abre con `--`: lo que siga es
        // una dirección, nunca una opción.
        let offered: Vec<&str> = entries
            .iter()
            .filter(|(key, _, _)| key.ends_with("Associations"))
            .map(|(_, _, data)| data.as_str())
            .collect();
        assert!(offered.len() >= 4);
        for class in offered {
            let key = format!(r"Software\Classes\{class}\shell\open\command");
            assert_eq!(
                value(&key, ""),
                Some(r#""{app}\tecnonav.exe" -- "%1""#),
                "{class}"
            );
        }
    }

    #[test]
    fn the_settings_address_is_a_system_one() {
        assert!(SETTINGS.starts_with("ms-settings:"));
        assert!(!SETTINGS.contains(char::is_whitespace));
    }
}

//! Imprimir con la pantalla propia (Etapa 10): Ctrl+P, el atajo de la página y, más adelante, el
//! menú de clic derecho y el menú principal abren [`App::open_print_screen`].
//!
//! La pantalla (`tn-shell`) recoge las elecciones como texto; aquí se convierten en
//! [`PrintSettings`], se revisan (con mensajes en español dentro de la propia pantalla) y se
//! mandan al motor: a una impresora (`print_to_printer`) o a un PDF (`print_to_pdf`, con el
//! diálogo de guardar de Windows). El resultado llega por el buzón como [`PrintResult`] y se
//! dice con un aviso corto. Sin vista previa en esta versión.
//!
//! Registros: nunca el título, la dirección, el nombre de la impresora ni la ruta del PDF.

use std::path::PathBuf;

use tn_shell::{MarginChoice, PrintAnswer, PrintChoices, PrintDestination, PrintForm};
use tn_tabs::TabId;
use tn_webview::{PrintColor, PrintMargins, PrintOutcome, PrintSettings};

use super::{App, AppEvent, Slot};

/// Cómo terminó un trabajo de impresión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintResult {
    /// Salió a la impresora.
    Printed,
    PdfSaved,
    PrinterUnavailable,
    Failed,
    PdfFailed,
}

impl PrintResult {
    /// Aviso corto para la persona.
    pub fn notice(self) -> &'static str {
        match self {
            Self::Printed => "Se envió a la impresora.",
            Self::PdfSaved => "PDF guardado.",
            Self::PrinterUnavailable => {
                "No se pudo imprimir: la impresora no está disponible. Revise que esté \
                 encendida y conectada."
            }
            Self::Failed => "No se pudo imprimir. Intente de nuevo o elija otra impresora.",
            Self::PdfFailed => "No se pudo guardar el PDF. Intente de nuevo en otra carpeta.",
        }
    }
}

/// Márgenes "mínimos": 5 mm aproximados, en pulgadas. Muchas impresoras no llegan más cerca del
/// borde; el controlador recorta lo que no pueda.
const MINIMUM_MARGIN: f64 = 0.2;

const COPIES_ERROR: &str = "Las copias deben ser un número entero entre 1 y 999.";
const SCALE_ERROR: &str = "La escala debe ser un número entero entre 10 y 200.";
const EMPTY_RANGE_ERROR: &str = "Escriba las páginas que quiere imprimir, por ejemplo 1-3, 5.";
const RANGE_ERROR: &str = "El rango de páginas no es válido. Use números y rangos separados por comas, por ejemplo 1-3, 5.";
const OTHER_ERROR: &str = "Revise los ajustes de impresión.";

/// Convierte lo elegido en la pantalla en ajustes del motor, o dice en español qué no vale.
/// Lógica pura.
pub(super) fn settings_from(choices: &PrintChoices) -> Result<PrintSettings, String> {
    let copies: u32 = choices
        .copies
        .parse()
        .map_err(|_| COPIES_ERROR.to_owned())?;
    if !(1..=tn_webview::MAX_COPIES).contains(&copies) {
        return Err(COPIES_ERROR.to_owned());
    }
    let percent: u32 = choices
        .scale_percent
        .trim_end_matches('%')
        .trim()
        .parse()
        .map_err(|_| SCALE_ERROR.to_owned())?;
    if !(10..=200).contains(&percent) {
        return Err(SCALE_ERROR.to_owned());
    }
    let page_ranges = match &choices.pages {
        Some(text) if text.is_empty() => return Err(EMPTY_RANGE_ERROR.to_owned()),
        Some(text) => text.clone(),
        None => String::new(),
    };
    let margins = match choices.margins {
        MarginChoice::Default => PrintMargins::default(),
        MarginChoice::None => PrintMargins {
            top: 0.0,
            bottom: 0.0,
            left: 0.0,
            right: 0.0,
        },
        MarginChoice::Minimum => PrintMargins {
            top: MINIMUM_MARGIN,
            bottom: MINIMUM_MARGIN,
            left: MINIMUM_MARGIN,
            right: MINIMUM_MARGIN,
        },
    };
    let settings = PrintSettings {
        printer: match &choices.destination {
            PrintDestination::Printer(name) => Some(name.clone()),
            PrintDestination::Pdf => None,
        },
        copies,
        landscape: choices.landscape,
        page_ranges,
        color: if choices.grayscale {
            PrintColor::Grayscale
        } else {
            PrintColor::Color
        },
        margins,
        header_footer: choices.header_footer,
        backgrounds: choices.backgrounds,
        scale: f64::from(percent) / 100.0,
        selection_only: false,
    };
    if settings.validate().is_err() {
        // El motor rechazó algo que no revisamos arriba: casi siempre el rango; si sin el
        // rango pasa, el culpable era él.
        let without_range = PrintSettings {
            page_ranges: String::new(),
            ..settings
        };
        return Err(if without_range.validate().is_ok() {
            RANGE_ERROR
        } else {
            OTHER_ERROR
        }
        .to_owned());
    }
    Ok(settings)
}

/// Nombres que Windows reserva para dispositivos (con cualquier extensión).
const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Nombre de archivo propuesto para el PDF a partir del título de la página: sin caracteres que
/// Windows no admite, sin espacios repetidos ni puntos al final, de hasta 80 caracteres y nunca
/// vacío ni reservado. Lógica pura.
pub(super) fn pdf_file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = collapsed.chars().take(80).collect();
    let name = short.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() {
        return "Documento".to_owned();
    }
    // `CON.txt` también es el dispositivo: se mira lo anterior al primer punto.
    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    if RESERVED_NAMES.contains(&stem.trim()) {
        return format!("{name} (página)");
    }
    name.to_owned()
}

/// La ruta con extensión `.pdf` (la del diálogo ya la trae, pero el motor la exige).
fn with_pdf_extension(path: PathBuf) -> PathBuf {
    let has = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if has {
        path
    } else {
        let mut text = path.into_os_string();
        text.push(".pdf");
        PathBuf::from(text)
    }
}

impl App {
    /// Ctrl+P: imprime la pestaña activa.
    pub(super) fn print_active(&mut self) {
        if let Some(id) = self.strip.active_id() {
            self.open_print_screen(id);
        }
    }

    /// Abre la pantalla de impresión de la pestaña `tab` (Ctrl+P, el atajo de la página, y el
    /// menú de clic derecho o el menú principal). Es modal: vuelve cuando la persona terminó.
    pub fn open_print_screen(&mut self, tab: TabId) {
        let ready = matches!(self.slots.get(&tab), Some(Slot::Ready(_)))
            && !self.suspended.contains(&tab)
            && self.strip.get(tab).is_some_and(|t| !t.is_crashed());
        if !ready {
            tn_shell::show_notice("TECNO NAV", "Esta pestaña no se puede imprimir ahora.");
            return;
        }
        let title = self
            .strip
            .get(tab)
            .map(|t| t.display_title().to_owned())
            .unwrap_or_default();
        // Sin esperas largas en el hilo de interfaz: solo impresoras locales y conectadas.
        let printers = tn_shell::list_printers();
        let form = PrintForm {
            printers: printers.names,
            default_printer: printers.default,
        };
        let answer = self
            .window
            .show_print_dialog(&form, |choices| settings_from(choices).map(|_| ()));
        // La vista se vuelve a buscar: el cuadro de diálogo bombeó mensajes.
        let Some(Slot::Ready(view)) = self.slots.get(&tab) else {
            return;
        };
        match answer {
            PrintAnswer::Cancelled => {}
            PrintAnswer::SystemDialog => {
                if let Err(err) = view.show_system_print_dialog() {
                    log::warn!("no se pudo abrir el diálogo de impresión del sistema: {err}");
                    tn_shell::show_notice("TECNO NAV", PrintResult::Failed.notice());
                }
            }
            PrintAnswer::Print(choices) => {
                // La pantalla ya los revisó; se vuelve a convertir por si cambió algo.
                let Ok(settings) = settings_from(&choices) else {
                    tn_shell::show_notice("TECNO NAV", OTHER_ERROR);
                    return;
                };
                let mailbox = self.mailbox.clone();
                match choices.destination {
                    PrintDestination::Printer(_) => {
                        let started = view.print_to_printer(&settings, move |result| {
                            let outcome = match result {
                                Ok(PrintOutcome::Succeeded) => PrintResult::Printed,
                                Ok(PrintOutcome::PrinterUnavailable) => {
                                    PrintResult::PrinterUnavailable
                                }
                                Ok(PrintOutcome::Failed) | Err(_) => PrintResult::Failed,
                            };
                            mailbox.post(AppEvent::PrintDone(outcome));
                        });
                        if let Err(err) = started {
                            log::warn!("no se pudo mandar a imprimir: {err}");
                            tn_shell::show_notice("TECNO NAV", PrintResult::Failed.notice());
                        }
                    }
                    PrintDestination::Pdf => {
                        let Some(path) = self.window.choose_pdf_path(&pdf_file_name(&title)) else {
                            return;
                        };
                        let path = with_pdf_extension(path);
                        let started = view.print_to_pdf(&path, &settings, move |result| {
                            let outcome = if result.is_ok() {
                                PrintResult::PdfSaved
                            } else {
                                PrintResult::PdfFailed
                            };
                            mailbox.post(AppEvent::PrintDone(outcome));
                        });
                        if let Err(err) = started {
                            log::warn!("no se pudo guardar el PDF: {err}");
                            tn_shell::show_notice("TECNO NAV", PrintResult::PdfFailed.notice());
                        }
                    }
                }
            }
        }
    }

    /// Terminó un trabajo de impresión: se le dice a la persona.
    pub(super) fn on_print_done(&mut self, result: PrintResult) {
        log::info!("impresión terminada: {result:?}");
        tn_shell::show_notice("TECNO NAV", result.notice());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> PrintChoices {
        PrintChoices {
            destination: PrintDestination::Printer("Oficina".to_owned()),
            copies: "1".to_owned(),
            landscape: false,
            pages: None,
            grayscale: false,
            margins: MarginChoice::Default,
            header_footer: false,
            backgrounds: false,
            scale_percent: "100".to_owned(),
        }
    }

    #[test]
    fn las_elecciones_por_omision_dan_ajustes_validos() {
        let s = settings_from(&choices()).unwrap();
        assert_eq!(s.printer.as_deref(), Some("Oficina"));
        assert_eq!(s.copies, 1);
        assert!(!s.landscape);
        assert_eq!(s.page_ranges, "");
        assert_eq!(s.color, PrintColor::Color);
        assert_eq!(s.margins, PrintMargins::default());
        assert_eq!(s.scale, 1.0);
        assert!(s.validate().is_ok());
    }

    #[test]
    fn el_pdf_no_lleva_impresora() {
        let mut c = choices();
        c.destination = PrintDestination::Pdf;
        assert_eq!(settings_from(&c).unwrap().printer, None);
    }

    #[test]
    fn cada_eleccion_llega_al_motor() {
        let mut c = choices();
        c.copies = "3".into();
        c.landscape = true;
        c.pages = Some("1-3, 5".into());
        c.grayscale = true;
        c.margins = MarginChoice::None;
        c.header_footer = true;
        c.backgrounds = true;
        c.scale_percent = "75".into();
        let s = settings_from(&c).unwrap();
        assert_eq!(s.copies, 3);
        assert!(s.landscape && s.header_footer && s.backgrounds);
        assert_eq!(s.page_ranges, "1-3, 5");
        assert_eq!(s.color, PrintColor::Grayscale);
        assert_eq!(
            s.margins.top + s.margins.left + s.margins.bottom + s.margins.right,
            0.0
        );
        assert_eq!(s.scale, 0.75);
        c.margins = MarginChoice::Minimum;
        assert_eq!(settings_from(&c).unwrap().margins.left, MINIMUM_MARGIN);
    }

    #[test]
    fn las_copias_fuera_de_rango_o_mal_escritas_dan_un_error_claro() {
        for bad in ["", "0", "1000", "-2", "dos", "1,5", "99999999999"] {
            let mut c = choices();
            c.copies = bad.into();
            assert_eq!(settings_from(&c), Err(COPIES_ERROR.to_owned()), "{bad:?}");
        }
        let mut c = choices();
        c.copies = "999".into();
        assert!(settings_from(&c).is_ok());
    }

    #[test]
    fn la_escala_debe_estar_entre_10_y_200() {
        for bad in ["", "9", "201", "mucho", "-5"] {
            let mut c = choices();
            c.scale_percent = bad.into();
            assert_eq!(settings_from(&c), Err(SCALE_ERROR.to_owned()), "{bad:?}");
        }
        for good in ["10", "200", "100 %", "100%"] {
            let mut c = choices();
            c.scale_percent = good.into();
            assert!(settings_from(&c).is_ok(), "{good:?}");
        }
    }

    #[test]
    fn el_rango_de_paginas_se_valida_y_el_error_va_en_espanol() {
        let mut c = choices();
        c.pages = Some(String::new());
        assert_eq!(settings_from(&c), Err(EMPTY_RANGE_ERROR.to_owned()));
        for bad in ["0", "5-3", "a-b", "1,,2", "1-", "-4"] {
            c.pages = Some(bad.into());
            assert_eq!(settings_from(&c), Err(RANGE_ERROR.to_owned()), "{bad:?}");
        }
        for good in ["1", "1-3", "1-3, 5", "2, 4-6, 9"] {
            c.pages = Some(good.into());
            assert!(settings_from(&c).is_ok(), "{good:?}");
        }
    }

    #[test]
    fn el_nombre_del_pdf_sale_del_titulo_sin_caracteres_prohibidos() {
        assert_eq!(pdf_file_name("Informe de ventas"), "Informe de ventas");
        assert_eq!(
            pdf_file_name("Ventas: 2026/Q4 <final> | ¿listo?*"),
            "Ventas 2026 Q4 final ¿listo"
        );
        assert_eq!(pdf_file_name("  muchos    espacios  "), "muchos espacios");
        assert_eq!(pdf_file_name("termina con puntos..."), "termina con puntos");
        assert_eq!(pdf_file_name("línea\ncon\tcontrol"), "línea con control");
    }

    #[test]
    fn el_nombre_del_pdf_nunca_queda_vacio_ni_reservado_ni_largo() {
        assert_eq!(pdf_file_name(""), "Documento");
        assert_eq!(pdf_file_name("???"), "Documento");
        assert_eq!(pdf_file_name("..."), "Documento");
        assert_ne!(pdf_file_name("CON"), "CON");
        assert_ne!(pdf_file_name("nul.txt"), "nul.txt");
        assert_ne!(pdf_file_name("COM1"), "COM1");
        assert!(pdf_file_name(&"a".repeat(500)).chars().count() <= 80);
        // Un título que empieza como un dispositivo pero es otra cosa no se toca.
        assert_eq!(pdf_file_name("Consulta"), "Consulta");
    }

    #[test]
    fn la_ruta_del_pdf_siempre_termina_en_pdf() {
        assert_eq!(
            with_pdf_extension(PathBuf::from(r"C:\Docs\a.pdf")),
            PathBuf::from(r"C:\Docs\a.pdf")
        );
        assert_eq!(
            with_pdf_extension(PathBuf::from(r"C:\Docs\a.PDF")),
            PathBuf::from(r"C:\Docs\a.PDF")
        );
        assert_eq!(
            with_pdf_extension(PathBuf::from(r"C:\Docs\a")),
            PathBuf::from(r"C:\Docs\a.pdf")
        );
    }

    #[test]
    fn cada_resultado_se_dice_en_espanol() {
        assert_eq!(PrintResult::Printed.notice(), "Se envió a la impresora.");
        assert_eq!(PrintResult::PdfSaved.notice(), "PDF guardado.");
        assert!(
            PrintResult::PrinterUnavailable
                .notice()
                .contains("impresora no está disponible")
        );
        assert!(
            PrintResult::Failed
                .notice()
                .starts_with("No se pudo imprimir")
        );
        assert!(PrintResult::PdfFailed.notice().contains("PDF"));
    }
}

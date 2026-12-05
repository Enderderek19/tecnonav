//! Impresión sin la pantalla de Edge: imprimir directo a una impresora por su nombre
//! (`ICoreWebView2_16::Print`), guardar como PDF (`PrintToPdf`) y, como respaldo, el diálogo de
//! impresión de Windows (`ShowPrintUI` tipo sistema).
//!
//! La pantalla de impresión es de la aplicación; aquí solo se validan los ajustes y se llama al
//! motor. La lista de impresoras no está aquí (va en el shell, con `EnumPrinters`): este crate
//! solo recibe el nombre. Nada de esto va a registros (ni rutas ni nombres de impresora).

use std::path::Path;

use webview2_com::{
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PRINT_COLOR_MODE_COLOR, COREWEBVIEW2_PRINT_COLOR_MODE_DEFAULT,
        COREWEBVIEW2_PRINT_COLOR_MODE_GRAYSCALE, COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM,
        COREWEBVIEW2_PRINT_ORIENTATION_LANDSCAPE, COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT,
        ICoreWebView2, ICoreWebView2_7, ICoreWebView2_16, ICoreWebView2Environment,
        ICoreWebView2Environment6, ICoreWebView2PrintSettings, ICoreWebView2PrintSettings2,
    },
    PrintCompletedHandler, PrintToPdfCompletedHandler,
};
use windows::core::{HSTRING, Interface};

use crate::{Error, Result, downloads::valid_save_path};

/// Tope de copias.
pub const MAX_COPIES: u32 = 999;
/// Escala permitida por el motor.
pub const SCALE_MIN: f64 = 0.1;
pub const SCALE_MAX: f64 = 2.0;
/// Tope de cada margen, en pulgadas.
pub const MARGIN_MAX_INCHES: f64 = 5.0;

/// Color de la impresión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrintColor {
    /// Lo que decida la impresora.
    #[default]
    Default,
    Color,
    Grayscale,
}

/// Márgenes en pulgadas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrintMargins {
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
}

impl Default for PrintMargins {
    /// 1 cm por lado, el valor por omisión del motor.
    fn default() -> Self {
        Self {
            top: 0.4,
            bottom: 0.4,
            left: 0.4,
            right: 0.4,
        }
    }
}

/// Ajustes de impresión que arma la pantalla de la aplicación. Se validan antes de llamar al
/// motor ([`PrintSettings::validate`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PrintSettings {
    /// Nombre de la impresora; `None` = la predeterminada del sistema. Ignorado al guardar PDF.
    pub printer: Option<String>,
    /// De 1 a [`MAX_COPIES`].
    pub copies: u32,
    pub landscape: bool,
    /// Páginas como texto, por ejemplo `1-3, 5, 8-10`; vacío = todas.
    pub page_ranges: String,
    pub color: PrintColor,
    pub margins: PrintMargins,
    /// Encabezado (título) y pie (dirección y número de página).
    pub header_footer: bool,
    /// Imprimir colores e imágenes de fondo.
    pub backgrounds: bool,
    /// De [`SCALE_MIN`] a [`SCALE_MAX`] (1.0 = 100 %).
    pub scale: f64,
    /// Solo lo que esté seleccionado en la página.
    pub selection_only: bool,
}

impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            printer: None,
            copies: 1,
            landscape: false,
            page_ranges: String::new(),
            color: PrintColor::Default,
            margins: PrintMargins::default(),
            header_footer: false,
            backgrounds: false,
            scale: 1.0,
            selection_only: false,
        }
    }
}

/// Ajustes ya validados.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Checked {
    pub(crate) settings: PrintSettings,
    /// Rango normalizado (`1-3,5`); `None` = todas las páginas.
    pub(crate) ranges: Option<String>,
}

impl PrintSettings {
    /// Revisa los ajustes. El error dice qué campo no vale.
    pub fn validate(&self) -> Result<()> {
        self.checked().map(|_| ())
    }

    pub(crate) fn checked(&self) -> Result<Checked> {
        if !(1..=MAX_COPIES).contains(&self.copies) {
            return Err(Error::InvalidArgument("copias fuera de rango (1 a 999)"));
        }
        if !self.scale.is_finite() || !(SCALE_MIN..=SCALE_MAX).contains(&self.scale) {
            return Err(Error::InvalidArgument("escala fuera de rango (0,1 a 2,0)"));
        }
        let m = self.margins;
        if [m.top, m.bottom, m.left, m.right]
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=MARGIN_MAX_INCHES).contains(v))
        {
            return Err(Error::InvalidArgument(
                "margen fuera de rango (0 a 5 pulgadas)",
            ));
        }
        if let Some(name) = &self.printer
            && !valid_printer_name(name)
        {
            return Err(Error::InvalidArgument("nombre de impresora no válido"));
        }
        let ranges = parse_page_ranges(&self.page_ranges)?;
        Ok(Checked {
            settings: self.clone(),
            ranges,
        })
    }
}

/// Nombre de impresora aceptable: de 1 a 256 caracteres, sin caracteres de control. (Windows
/// permite casi todo, incluso `\\servidor\cola`; el motor falla si no existe.) Lógica pura.
pub(crate) fn valid_printer_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 256 && !name.chars().any(char::is_control)
}

/// Valida el texto de páginas y lo normaliza: números positivos o rangos `a-b` con `a <= b`,
/// separados por comas; hasta 32 elementos y 128 caracteres. Vacío = todas (`None`). Lógica pura.
pub(crate) fn parse_page_ranges(text: &str) -> Result<Option<String>> {
    const BAD: Error = Error::InvalidArgument("rango de páginas no válido (ejemplo: 1-3, 5)");
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.chars().count() > 128 {
        return Err(BAD);
    }
    let number = |s: &str| -> Option<u32> {
        let s = s.trim();
        (!s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
            .filter(|n| *n >= 1)
    };
    let mut parts = Vec::new();
    for item in text.split(',') {
        let part = match item.split_once('-') {
            None => number(item).map(|n| n.to_string()),
            Some((a, b)) => match (number(a), number(b)) {
                (Some(a), Some(b)) if a <= b => Some(if a == b {
                    a.to_string()
                } else {
                    format!("{a}-{b}")
                }),
                _ => None,
            },
        };
        parts.push(part.ok_or(BAD)?);
        if parts.len() > 32 {
            return Err(BAD);
        }
    }
    Ok(Some(parts.join(",")))
}

/// Destino de un PDF aceptable: ruta absoluta, sin `..`, con extensión `.pdf`. Lógica pura.
pub(crate) fn valid_pdf_path(path: &Path) -> bool {
    valid_save_path(path)
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Resultado de mandar un trabajo a la impresora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintOutcome {
    Succeeded,
    /// La impresora no existe o no está disponible.
    PrinterUnavailable,
    Failed,
}

impl PrintOutcome {
    /// A partir de `COREWEBVIEW2_PRINT_STATUS` (0 bien, 1 impresora no disponible, 2 error).
    /// Lógica pura.
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            0 => Self::Succeeded,
            1 => Self::PrinterUnavailable,
            _ => Self::Failed,
        }
    }
}

/// Traduce los ajustes validados al objeto del motor.
fn build(
    environment: &ICoreWebView2Environment,
    checked: &Checked,
    for_pdf: bool,
) -> Result<ICoreWebView2PrintSettings> {
    let s = &checked.settings;
    let env6: ICoreWebView2Environment6 = environment.cast()?;
    // SAFETY: interfaz COM válida usada en su hilo; crea un objeto de ajustes nuevo.
    let ps = unsafe { env6.CreatePrintSettings() }?;
    // SAFETY: `ps` válido en su hilo; todos los argumentos son valores simples ya validados.
    unsafe {
        ps.SetOrientation(if s.landscape {
            COREWEBVIEW2_PRINT_ORIENTATION_LANDSCAPE
        } else {
            COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT
        })?;
        ps.SetScaleFactor(s.scale)?;
        ps.SetMarginTop(s.margins.top)?;
        ps.SetMarginBottom(s.margins.bottom)?;
        ps.SetMarginLeft(s.margins.left)?;
        ps.SetMarginRight(s.margins.right)?;
        ps.SetShouldPrintBackgrounds(s.backgrounds)?;
        ps.SetShouldPrintHeaderAndFooter(s.header_footer)?;
        ps.SetShouldPrintSelectionOnly(s.selection_only)?;
    }
    let needs_v2 = checked.ranges.is_some()
        || s.copies != 1
        || s.color != PrintColor::Default
        || (!for_pdf && s.printer.is_some());
    match ps.cast::<ICoreWebView2PrintSettings2>() {
        Ok(ps2) => {
            // SAFETY: `ps2` válido en su hilo; los textos viven durante la llamada y el motor
            // copia su contenido.
            unsafe {
                ps2.SetCopies(i32::try_from(s.copies).unwrap_or(1))?;
                ps2.SetColorMode(match s.color {
                    PrintColor::Default => COREWEBVIEW2_PRINT_COLOR_MODE_DEFAULT,
                    PrintColor::Color => COREWEBVIEW2_PRINT_COLOR_MODE_COLOR,
                    PrintColor::Grayscale => COREWEBVIEW2_PRINT_COLOR_MODE_GRAYSCALE,
                })?;
                if let Some(ranges) = &checked.ranges {
                    ps2.SetPageRanges(&HSTRING::from(ranges.as_str()))?;
                }
                if !for_pdf && let Some(name) = &s.printer {
                    ps2.SetPrinterName(&HSTRING::from(name.as_str()))?;
                }
            }
        }
        Err(err) if needs_v2 => return Err(err.into()),
        Err(_) => {}
    }
    Ok(ps)
}

/// Manda la página a la impresora. Asíncrono: `done` corre en el hilo de interfaz.
pub(crate) fn print_to_printer(
    core: &ICoreWebView2,
    environment: &ICoreWebView2Environment,
    settings: &PrintSettings,
    done: impl FnOnce(Result<PrintOutcome>) + 'static,
) -> Result<()> {
    let checked = settings.checked()?;
    let core16 = core.cast::<ICoreWebView2_16>()?;
    let ps = build(environment, &checked, false)?;
    let handler = PrintCompletedHandler::create(Box::new(move |code, status| {
        done(
            code.map(|()| PrintOutcome::from_raw(status.0))
                .map_err(Error::from),
        );
        Ok(())
    }));
    // SAFETY: interfaz, ajustes y manejador válidos; el manejador vive hasta que WebView2 lo
    // invoque.
    unsafe { core16.Print(&ps, &handler) }?;
    Ok(())
}

/// Guarda la página como PDF en `path`. Asíncrono: `done` corre en el hilo de interfaz.
pub(crate) fn print_to_pdf(
    core: &ICoreWebView2,
    environment: &ICoreWebView2Environment,
    path: &Path,
    settings: &PrintSettings,
    done: impl FnOnce(Result<()>) + 'static,
) -> Result<()> {
    if !valid_pdf_path(path) {
        return Err(Error::InvalidArgument(
            "la ruta del PDF debe ser absoluta, sin «..» y terminar en .pdf",
        ));
    }
    let checked = settings.checked()?;
    let core7 = core.cast::<ICoreWebView2_7>()?;
    let ps = build(environment, &checked, true)?;
    let handler = PrintToPdfCompletedHandler::create(Box::new(move |code, ok| {
        done(match code {
            Ok(()) if ok => Ok(()),
            Ok(()) => Err(Error::NoResult),
            Err(err) => Err(err.into()),
        });
        Ok(())
    }));
    let target = HSTRING::from(path.as_os_str());
    // SAFETY: interfaz, ajustes y manejador válidos; `target` vive durante la llamada y el
    // motor copia el texto.
    unsafe { core7.PrintToPdf(&target, &ps, &handler) }?;
    Ok(())
}

/// Diálogo de impresión de Windows (no el de Edge), como respaldo.
pub(crate) fn show_system_dialog(core: &ICoreWebView2) -> Result<()> {
    let core16 = core.cast::<ICoreWebView2_16>()?;
    // SAFETY: interfaz COM válida usada en su hilo; argumento por valor.
    unsafe { core16.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM) }?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(text: &str) -> Option<Option<String>> {
        parse_page_ranges(text).ok()
    }

    #[test]
    fn rangos_validos_se_normalizan() {
        assert_eq!(ranges(""), Some(None));
        assert_eq!(ranges("   "), Some(None));
        assert_eq!(ranges("1-3, 5 ,8-10"), Some(Some("1-3,5,8-10".into())));
        assert_eq!(ranges("4"), Some(Some("4".into())));
        assert_eq!(ranges("2-2"), Some(Some("2".into())));
    }

    #[test]
    fn rangos_invalidos() {
        for malo in [
            "0", "a", "3-1", "1-", "-3", "1,,2", "1;2", "1 2", "1--2", "1-2-3", "-1", "123456",
            "1.5", ",", "1,",
        ] {
            assert!(ranges(malo).is_none(), "debió rechazar {malo:?}");
        }
        let largo = vec!["1"; 40].join(",");
        assert!(ranges(&largo).is_none());
        assert!(ranges(&"9".repeat(200)).is_none());
    }

    #[test]
    fn ajustes_validos_por_omision() {
        assert!(PrintSettings::default().validate().is_ok());
    }

    #[test]
    fn ajustes_fuera_de_rango() {
        let base = PrintSettings::default;
        assert!(
            PrintSettings {
                copies: 0,
                ..base()
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintSettings {
                copies: 1000,
                ..base()
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintSettings {
                scale: 0.05,
                ..base()
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintSettings {
                scale: 2.5,
                ..base()
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintSettings {
                scale: f64::NAN,
                ..base()
            }
            .validate()
            .is_err()
        );
        let margins = PrintMargins {
            top: -0.1,
            ..PrintMargins::default()
        };
        assert!(PrintSettings { margins, ..base() }.validate().is_err());
        let margins = PrintMargins {
            left: 6.0,
            ..PrintMargins::default()
        };
        assert!(PrintSettings { margins, ..base() }.validate().is_err());
        assert!(
            PrintSettings {
                page_ranges: "x".into(),
                ..base()
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintSettings {
                printer: Some("  ".into()),
                ..base()
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintSettings {
                printer: Some("a\nb".into()),
                ..base()
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintSettings {
                printer: Some(r"\\srv\cola 1".into()),
                ..base()
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn destino_del_pdf() {
        assert!(valid_pdf_path(Path::new(r"C:\Docs\a.pdf")));
        assert!(valid_pdf_path(Path::new(r"C:\Docs\a.PDF")));
        assert!(!valid_pdf_path(Path::new(r"C:\Docs\a.txt")));
        assert!(!valid_pdf_path(Path::new(r"a.pdf")));
        assert!(!valid_pdf_path(Path::new(r"C:\Docs\..\a.pdf")));
    }

    #[test]
    fn estado_de_impresion() {
        assert_eq!(PrintOutcome::from_raw(0), PrintOutcome::Succeeded);
        assert_eq!(PrintOutcome::from_raw(1), PrintOutcome::PrinterUnavailable);
        assert_eq!(PrintOutcome::from_raw(2), PrintOutcome::Failed);
    }
}

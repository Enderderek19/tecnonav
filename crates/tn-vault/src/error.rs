//! Error propio del núcleo de la bóveda. Los mensajes nunca llevan claves, datos ni identificadores.

use std::fmt;

/// Fallos del núcleo criptográfico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorBoveda {
    /// La clave maestra tiene menos caracteres que el mínimo exigido.
    MaestraCorta { minimo: usize },
    /// El PIN es corto, largo o demasiado fácil de adivinar.
    PinInvalido,
    /// La clave maestra o el código de recuperación no abren la bóveda.
    ClaveIncorrecta,
    /// El código de recuperación no tiene el formato esperado (largo o caracteres).
    CodigoInvalido,
    /// Un registro no autentica: fue alterado, truncado o pertenece a otro elemento.
    Autenticacion,
    /// La versión de formato guardada no la entiende esta versión del programa.
    FormatoNoSoportado(u8),
    /// Los parámetros de derivación guardados están fuera de los topes permitidos.
    ParametrosFueraDeRango,
    /// La bóveda no tiene hoja de recuperación y se pidió usarla.
    SinRecuperacion,
    /// Un secreto o dirección TOTP no es válido (formato, largo o parámetros).
    TotpInvalido,
    /// El contenido de un elemento está dañado o pasa los topes del formato.
    CredencialInvalida,
    /// El archivo CSV no se puede leer (sin encabezado, columnas faltantes, comillas sin cerrar).
    CsvInvalido,
    /// El archivo CSV pasa el tope de tamaño.
    CsvDemasiadoGrande,
    /// El archivo CSV pasa el tope de filas.
    CsvDemasiadasFilas,
    /// El archivo PGP no es de los que se aceptan o está cortado.
    PgpInvalido,
    /// La frase no abre el archivo PGP, o su contenido fue alterado (no se distinguen).
    PgpFrase,
    /// El generador de azar del sistema falló.
    Azar,
    /// Fallo interno de una primitiva criptográfica (no debería ocurrir).
    Interno,
}

impl fmt::Display for ErrorBoveda {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MaestraCorta { minimo } => {
                write!(
                    f,
                    "La clave maestra debe tener al menos {minimo} caracteres."
                )
            }
            Self::PinInvalido => write!(f, "El PIN es corto o demasiado fácil de adivinar."),
            Self::ClaveIncorrecta => write!(f, "La clave no abre la bóveda."),
            Self::CodigoInvalido => write!(f, "El código de recuperación no es válido."),
            Self::Autenticacion => write!(f, "El registro está dañado o no corresponde."),
            Self::FormatoNoSoportado(v) => write!(f, "Formato de bóveda no soportado ({v})."),
            Self::ParametrosFueraDeRango => {
                write!(
                    f,
                    "Los parámetros de derivación guardados no son aceptables."
                )
            }
            Self::SinRecuperacion => write!(f, "La bóveda no tiene hoja de recuperación."),
            Self::TotpInvalido => write!(f, "El secreto del segundo factor no es válido."),
            Self::CredencialInvalida => write!(f, "El contenido del elemento no es válido."),
            Self::CsvInvalido => write!(f, "El archivo CSV no tiene un formato válido."),
            Self::CsvDemasiadoGrande => write!(f, "El archivo CSV es demasiado grande."),
            Self::CsvDemasiadasFilas => write!(f, "El archivo CSV tiene demasiadas filas."),
            Self::PgpInvalido => write!(f, "El archivo PGP no tiene un formato aceptado."),
            Self::PgpFrase => write!(f, "La frase no abre el archivo PGP."),
            Self::Azar => write!(f, "No se pudo obtener azar del sistema."),
            Self::Interno => write!(f, "Fallo interno de criptografía."),
        }
    }
}

impl std::error::Error for ErrorBoveda {}

/// Resultado del núcleo de la bóveda.
pub type Resultado<T> = Result<T, ErrorBoveda>;

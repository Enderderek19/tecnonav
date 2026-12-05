//! Tipos del puente para el gestor de contraseñas: texto secreto, topes de largo y las
//! respuestas de la bóveda.
//!
//! Todo texto que puede ser un secreto o un dato de la persona (clave maestra, contraseñas,
//! usuarios, títulos, notas, código de recuperación, CSV) viaja en [`SecretText`]: se borra de
//! la memoria al soltarse y su `Debug` imprime `***`, así que ningún registro puede filtrarlo.
//!
//! Cada secreto viaja una sola vez por mensaje: la página lo envía y vacía su campo; Rust lo
//! usa y lo suelta. La contraseña de un elemento solo vuelve a la página en
//! `boveda-contrasena`, tras reautenticar con la clave maestra, y nunca para copiar (la copia la
//! hace Rust). Límite honesto: `serde` y `serde_json` guardan copias intermedias del texto al
//! leer y escribir el JSON que no se pueden borrar desde aquí (con una etiqueta interna
//! `serde` arma antes una estructura intermedia), y las cadenas de JavaScript de la página
//! tampoco se pueden borrar: por eso la clave maestra no se manda por tecla (la fuerza se mide
//! una sola vez al salir del campo). Sacarla del proceso de página exige un diálogo nativo,
//! decisión pendiente del dueño (G11-02).

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

/// Largo máximo de la clave maestra, en bytes.
pub const MAX_MASTER_BYTES: usize = 1024;
/// Largo máximo del PIN, en bytes (64 caracteres, igual que `tn_vault::PIN_MAXIMO`).
pub const MAX_PIN_BYTES: usize = 256;
/// Largo máximo del código de la hoja de recuperación, en bytes.
pub const MAX_RECOVERY_CODE_BYTES: usize = 256;
/// Largo máximo del origen de un elemento, en bytes (igual que `tn_vault::credencial`).
pub const MAX_ORIGIN_BYTES: usize = 2048;
/// Largo máximo del usuario, en bytes (igual que `tn_vault::credencial`).
pub const MAX_USER_BYTES: usize = 1024;
/// Largo máximo de la contraseña, en bytes (igual que `tn_vault::credencial`).
pub const MAX_PASSWORD_BYTES: usize = 1024;
/// Largo máximo del título, en bytes (igual que `tn_vault::credencial`).
pub const MAX_ITEM_TITLE_BYTES: usize = 512;
/// Largo máximo de las notas, en bytes (igual que `tn_vault::credencial`).
pub const MAX_NOTES_BYTES: usize = 16384;
/// Largo máximo del secreto o la dirección `otpauth://` del segundo factor, en bytes (igual
/// que `tn_vault::credencial`).
pub const MAX_TOTP_BYTES: usize = 2048;
/// Largo del generador: mínimo (igual que `tn_vault::generator::LARGO_MIN`).
pub const GENERATOR_MIN: u32 = 8;
/// Largo del generador: máximo (igual que `tn_vault::generator::LARGO_MAX`).
pub const GENERATOR_MAX: u32 = 128;
/// Tamaño total máximo del CSV que se importa, en bytes (igual que
/// `tn_vault::csv::ARCHIVO_MAXIMO`).
pub const MAX_CSV_BYTES: usize = 16 * 1024 * 1024;
/// Caracteres como máximo de cada parte del CSV. `tn-webview` descarta todo mensaje de más de
/// 64 KiB: 8000 caracteres, aun con el peor escape de JSON (6 bytes cada uno), caben.
pub const MAX_CSV_CHUNK_CHARS: usize = 8000;
/// Mayor número de parte del CSV (con partes de 8000 caracteres, 16 MiB de ASCII son 2098).
pub const MAX_CSV_CHUNKS: u32 = 4096;
/// Largo máximo, en bytes, de la frase de un archivo cifrado.
pub const MAX_PASSPHRASE_BYTES: usize = 1024;
/// Plazo de inactividad mínimo, en minutos.
pub const IDLE_MIN_MINUTES: u32 = 1;
/// Plazo de inactividad máximo, en minutos.
pub const IDLE_MAX_MINUTES: u32 = 60;

/// Texto secreto o privado. `Debug` no muestra el contenido; se borra al soltarse.
pub struct SecretText(Zeroizing<String>);

impl SecretText {
    /// Envuelve un texto.
    pub fn new(text: impl Into<String>) -> Self {
        Self(Zeroizing::new(text.into()))
    }

    /// El texto, para usarlo y soltarlo.
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }

    /// Largo en bytes.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// ¿Está vacío?
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl Clone for SecretText {
    fn clone(&self) -> Self {
        Self::new(self.0.as_str())
    }
}

impl PartialEq for SecretText {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_str() == other.0.as_str()
    }
}

impl Eq for SecretText {}

impl<'de> Deserialize<'de> for SecretText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

impl Serialize for SecretText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.as_str())
    }
}

/// Qué dato de un elemento se copia al portapapeles. La copia la hace Rust.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum CopyField {
    /// El usuario.
    #[serde(rename = "usuario")]
    User,
    /// La contraseña (no viaja a la página).
    #[serde(rename = "contrasena")]
    Password,
    /// El código TOTP actual.
    #[serde(rename = "totp")]
    Totp,
}

/// Estado de la bóveda de la persona activa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VaultState {
    /// Todavía no se creó.
    #[serde(rename = "sin_boveda")]
    NoVault,
    /// Creada y bloqueada.
    #[serde(rename = "bloqueada")]
    Locked,
    /// Abierta.
    #[serde(rename = "abierta")]
    Open,
}

/// Resumen de un elemento para la lista. Nunca lleva la contraseña.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VaultSummary {
    /// Identificador.
    pub id: u64,
    /// Título.
    pub titulo: SecretText,
    /// Usuario.
    pub usuario: SecretText,
    /// Origen (`https://host`).
    pub origen: SecretText,
    /// Proveedor con el que se entra (`tn_vault::Proveedor::codigo()`: google, microsoft,
    /// apple, facebook, github). Se omite si no hay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proveedor: Option<&'static str>,
    /// ¿Es o lleva una passkey? Se omite si no.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub passkey: bool,
}

/// Elemento completo menos la contraseña, el secreto TOTP y la passkey.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VaultItemView {
    /// Identificador.
    pub id: u64,
    /// Título.
    pub titulo: SecretText,
    /// Origen (`https://host`).
    pub origen: SecretText,
    /// Usuario.
    pub usuario: SecretText,
    /// Notas.
    pub notas: SecretText,
    /// ¿Tiene segundo factor guardado? El secreto no viaja.
    pub tiene_totp: bool,
    /// ¿Tiene contraseña guardada? Un acceso con proveedor puede no tenerla.
    pub tiene_contrasena: bool,
    /// Proveedor con el que se entra (código de `tn_vault::Proveedor::codigo()`). Se omite si
    /// no hay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proveedor: Option<&'static str>,
    /// ¿Tiene una passkey guardada? Su clave no viaja. Se omite si no.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tiene_passkey: bool,
}

/// Por qué se omitió una fila del CSV importado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VaultSkipReason {
    /// Sin dirección.
    #[serde(rename = "sin_url")]
    NoUrl,
    /// Sin contraseña.
    #[serde(rename = "sin_contrasena")]
    NoPassword,
    /// La dirección no es un origen válido.
    #[serde(rename = "origen_invalido")]
    InvalidOrigin,
    /// Algún campo es demasiado largo.
    #[serde(rename = "campo_demasiado_largo")]
    FieldTooLong,
    /// Algún campo no es texto válido.
    #[serde(rename = "texto_invalido")]
    InvalidText,
    /// Proton: estaba en la papelera.
    #[serde(rename = "papelera")]
    Trashed,
    /// Proton: no es un inicio de sesión (nota, tarjeta, alias, identidad).
    #[serde(rename = "otro_tipo")]
    OtherKind,
    /// Proton: una passkey de tipo desconocido o dañada.
    #[serde(rename = "passkey")]
    Passkey,
    /// Proton: el acceso entró, pero su código de dos pasos no es válido.
    #[serde(rename = "totp_invalido")]
    InvalidTotp,
    /// Proton: el acceso entró, pero un campo propio oculto o de otro tipo no.
    #[serde(rename = "campo_oculto")]
    HiddenField,
}

/// Filas omitidas por un mismo motivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct VaultSkipCount {
    /// Motivo.
    pub motivo: VaultSkipReason,
    /// Cuántas filas.
    pub cantidad: u32,
}

/// Passkeys importadas de un mismo sitio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VaultPasskeySite {
    /// Sitio que dice la passkey.
    pub sitio: String,
    /// Cuántas.
    pub cantidad: u32,
    /// El acceso que la traía no tiene ninguna dirección de ese sitio.
    pub ajena: bool,
}

/// Nivel de fortaleza de una contraseña.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VaultStrengthLevel {
    /// Menos de 40 bits.
    #[serde(rename = "debil")]
    Weak,
    /// De 40 a 60 bits.
    #[serde(rename = "aceptable")]
    Fair,
    /// De 60 a 80 bits.
    #[serde(rename = "fuerte")]
    Strong,
    /// 80 bits o más.
    #[serde(rename = "muy_fuerte")]
    VeryStrong,
}

/// Motivo de un error de la bóveda. Cada uno tiene un texto fijo para la persona
/// ([`VaultErrorCode::message`]); nunca lleva direcciones, usuarios ni títulos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VaultErrorCode {
    /// La clave maestra o el código de recuperación no es el correcto.
    #[serde(rename = "clave_incorrecta")]
    WrongKey,
    /// Demasiados intentos: hay que esperar.
    #[serde(rename = "espera")]
    Wait,
    /// La clave maestra nueva es demasiado corta (mínimo 12 caracteres).
    #[serde(rename = "maestra_corta")]
    MasterTooShort,
    /// El PIN no es el correcto: quedan algunos intentos.
    #[serde(rename = "pin_incorrecto")]
    WrongPin,
    /// El PIN ya no se puede usar ahora: hace falta la clave maestra.
    #[serde(rename = "pin_no_disponible")]
    PinGone,
    /// El PIN nuevo es corto o demasiado fácil.
    #[serde(rename = "pin_invalido")]
    WeakPin,
    /// La bóveda está bloqueada.
    #[serde(rename = "bloqueada")]
    Locked,
    /// Todavía no hay bóveda.
    #[serde(rename = "sin_boveda")]
    NoVault,
    /// Ya existe una bóveda.
    #[serde(rename = "ya_existe")]
    AlreadyExists,
    /// La dirección del elemento no es un origen válido.
    #[serde(rename = "origen_invalido")]
    InvalidOrigin,
    /// El elemento no existe.
    #[serde(rename = "no_encontrado")]
    NotFound,
    /// El elemento tiene algún dato que no se puede guardar.
    #[serde(rename = "datos_invalidos")]
    InvalidData,
    /// El segundo factor (TOTP) no es un secreto válido.
    #[serde(rename = "totp_invalido")]
    InvalidTotp,
    /// El elemento no tiene segundo factor.
    #[serde(rename = "sin_totp")]
    NoTotp,
    /// El archivo CSV no sirve.
    #[serde(rename = "archivo_invalido")]
    InvalidFile,
    /// La frase no abre el archivo cifrado, o el archivo está dañado.
    #[serde(rename = "frase_incorrecta")]
    WrongPassphrase,
    /// No se eligió ningún tipo de carácter para generar.
    #[serde(rename = "sin_clases")]
    NoClasses,
    /// El largo pedido para generar no es válido.
    #[serde(rename = "largo_invalido")]
    InvalidLength,
    /// Falló la copia al portapapeles.
    #[serde(rename = "copia_fallida")]
    CopyFailed,
    /// Error interno.
    #[serde(rename = "interno")]
    Internal,
}

impl VaultErrorCode {
    /// Texto fijo para la persona. `number`: segundos en [`VaultErrorCode::Wait`] e intentos que
    /// quedan en [`VaultErrorCode::WrongPin`]; los demás no lo usan.
    pub fn message(self, number: Option<u32>) -> String {
        match self {
            Self::WrongKey => "La clave no es correcta.".to_owned(),
            Self::WrongPin => match number {
                Some(1) => "El PIN no es correcto. Queda 1 intento.".to_owned(),
                Some(n) => format!("El PIN no es correcto. Quedan {n} intentos."),
                None => "El PIN no es correcto.".to_owned(),
            },
            Self::PinGone => "Escriba su clave maestra para continuar.".to_owned(),
            Self::WeakPin => {
                "Use un PIN de 6 a 64 caracteres, distinto de su clave maestra, que no sea una fila como 123456 ni el mismo carácter repetido."
                    .to_owned()
            }
            Self::Wait => match number {
                Some(1) => "Demasiados intentos. Espere 1 segundo.".to_owned(),
                Some(n) => format!("Demasiados intentos. Espere {n} segundos."),
                None => "Demasiados intentos. Espere un momento.".to_owned(),
            },
            Self::MasterTooShort => {
                "La clave maestra debe tener al menos 12 caracteres.".to_owned()
            }
            Self::Locked => "La bóveda está cerrada. Ábrala para continuar.".to_owned(),
            Self::NoVault => "Todavía no creó su bóveda de contraseñas.".to_owned(),
            Self::AlreadyExists => "Ya existe una bóveda de contraseñas.".to_owned(),
            Self::InvalidOrigin => {
                "El sitio no es válido. Escriba la dirección completa del sitio, que empiece con https (o con http si es de su red local)."
                    .to_owned()
            }
            Self::NotFound => "No se encontró ese elemento.".to_owned(),
            Self::InvalidData => "Algún dato es demasiado largo o no se puede guardar.".to_owned(),
            Self::InvalidTotp => {
                "El código de dos pasos no es válido. Use el secreto o la dirección otpauth."
                    .to_owned()
            }
            Self::NoTotp => "Este elemento no tiene código de dos pasos.".to_owned(),
            Self::InvalidFile => {
                "El archivo no es un CSV de contraseñas ni una exportación cifrada de Proton Pass."
                    .to_owned()
            }
            Self::WrongPassphrase => {
                "La frase no abre el archivo, o el archivo está dañado. No se importó nada."
                    .to_owned()
            }
            Self::NoClasses => "Elija al menos un tipo de carácter.".to_owned(),
            Self::InvalidLength => "El largo debe estar entre 8 y 128 caracteres.".to_owned(),
            Self::CopyFailed => "No se pudo copiar al portapapeles.".to_owned(),
            Self::Internal => "No se pudo completar la acción. Intente de nuevo.".to_owned(),
        }
    }
}

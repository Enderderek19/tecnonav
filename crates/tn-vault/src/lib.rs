//! Bóveda de contraseñas de TECNO NAV (Etapa 8). Diseño y amenazas: `docs/contrasenas.md`.
//!
//! Solo lógica pura: sin disco, sin red, sin interfaz. La base (`tn-store`) guarda lo que este
//! crate cifra; la aplicación (`tn-app`) decide cuándo se desbloquea. Ningún secreto implementa
//! `Debug`, `Display` ni `Clone`, y todos se borran de la memoria al soltarse.
//!
//! Hasta que pase la revisión de seguridad independiente (tarea G11), el gestor está apagado en
//! las versiones que se reparten y solo se prueba con datos ficticios.
//!
//! Núcleo criptográfico (tarea G1): clave maestra → argon2id → KEK → VK al azar (envuelta) → IK
//! por elemento (envuelta con la VK) → contenido, todo con XChaCha20-Poly1305 y formato versionado.
#![forbid(unsafe_code)]

pub mod base64;
pub mod boveda;
pub mod credencial;
pub mod csv;
pub mod error;
pub mod generator;
pub mod kdf;
pub mod passkey;
pub mod passkey_proton;
pub mod pgp;
pub mod pin;
pub mod proveedor;
pub mod recuperacion;
pub mod secret;
pub mod sello;
pub mod totp;

pub use boveda::{
    Boveda, Cabecera, ETIQUETA_ORIGEN_LEN, ElementoCifrado, ElementoRotado, Rotacion,
};
pub use credencial::{
    Credencial, es_red_local, origen_escrito, origen_importado, origen_normalizado,
    origen_sin_cifrar,
};
pub use csv::{
    Importacion, MotivoOmision, Separacion, borrar_claves, clave_duplicado, exportar_csv,
    hay_celdas_de_formula, importar_csv, separar_duplicados,
};
pub use error::{ErrorBoveda, Resultado};
pub use kdf::{MAESTRA_MINIMO, PARAMETROS_ACTUALES, ParametrosKdf};
pub use passkey::{Contador, DatosPasskey, Passkey, rp_cubre, rp_valido};
pub use pin::{AtajoPin, PIN_MAXIMO, PIN_MINIMO};
pub use proveedor::{
    InicioConProveedor, Proveedor, detectar_autorizacion, es_sitio_del_proveedor,
    proveedor_de_autorizacion,
};
pub use recuperacion::ClaveRecuperacion;
pub use secret::SecretoBytes;
pub use totp::{Algoritmo, ConfigTotp, TotpAnalizado, analizar_otpauth, decodificar_base32};

//! Gesto nativo del gestor de contraseñas: rellenar y guardar desde la llave de la barra de
//! dirección (Etapa 8, tarea G8c). Diseño: `docs/contrasenas.md`, amenazas 6 y 7.
//!
//! Aquí vive la lógica pura y probada:
//!
//! - el armado del menú (bloqueada, sin credenciales, con credenciales, con TOTP);
//! - el trabajo que corre en el hilo de un disparo de `VaultFlow` ([`run`]): buscar las
//!   credenciales del origen exacto, descifrar la elegida, calcular el código de dos pasos y
//!   guardar o reemplazar. Genérico sobre el almacén para probarlo con `AlmacenMemoria`;
//! - la decisión de crear o reemplazar y los textos de error para la persona;
//! - el panel de cuentas junto al campo y el veredicto de un inicio de sesión (Etapa G12): ni uno
//!   ni otro cuentan como actividad, y ninguno rellena ni guarda sin un clic de la persona;
//! - las passkeys del sitio que pide una página (Etapa G14): buscarlas, entregar al motor la que la
//!   persona eligió y guardar la que se creó.
//!
//! Nada de esto corre en el hilo de interfaz salvo armar el menú. El rellenado ocurre siempre
//! por un gesto hecho fuera de la página y nunca al cargar. Los secretos viajan en `Zeroizing`;
//! ningún tipo de este módulo muestra contenido en `Debug` ni en los registros.

use std::{cmp::Reverse, fmt};

use tn_shell::{FieldIcon, FieldPanel, FieldRow, KeyMenuEntry};
use tn_vault::{
    ConfigTotp, Contador, Credencial, DatosPasskey, ErrorBoveda, Passkey, Proveedor, base64,
    origen_normalizado,
};
use tn_webview::{FillError, LoginFieldKind, PasskeyKey};
use zeroize::Zeroizing;

use crate::vault_service::{ErrorServicio, Estado, Momento, ServicioBoveda, VaultStorage};

/// Una credencial del origen de la página, sin contraseña: lo que el menú puede mostrar.
pub struct LoginChoice {
    pub id: u64,
    pub user: String,
    pub title: String,
    /// Sitio de la credencial: el nombre que se le pone sola al guardarla.
    pub site: String,
    pub has_totp: bool,
    /// Tiene contraseña: se puede rellenar. Un elemento de «entra con Google» no tiene.
    pub fillable: bool,
    /// Con qué proveedor se entra, si el elemento lo dice.
    pub provider: Option<Proveedor>,
    /// Es una passkey: no se rellena, se usa cuando el sitio la pide.
    pub passkey: bool,
}

impl fmt::Debug for LoginChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginChoice")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Una passkey del sitio, sin su clave: lo que se puede mostrar.
pub struct PasskeyChoice {
    pub id: u64,
    pub name: String,
}

impl fmt::Debug for PasskeyChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyChoice")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Las passkeys que una página acepta.
#[derive(Clone)]
pub struct PasskeyWant {
    pub rp_id: String,
    /// Identificadores en base64; vacía: cualquiera del sitio que la página pueda descubrir.
    pub allow: Vec<String>,
}

impl PasskeyWant {
    fn accepts(&self, passkey: &Passkey) -> bool {
        let listed = if self.allow.is_empty() {
            // Sin lista, el sitio reconoce la cuenta por el identificador que guardó en ella.
            !passkey.usuario_id().is_empty()
        } else {
            let id = base64::codificar(passkey.id());
            self.allow.contains(&id)
        };
        listed && passkey.rp_id() == self.rp_id
    }
}

/// Resultado de un pedido de passkeys.
pub enum PasskeyStep {
    /// Las que sirven, de la más nueva a la más vieja.
    Found {
        door: Door,
        choices: Vec<PasskeyChoice>,
    },
    /// La elegida, para que el motor firme una vez.
    Take(PasskeyKey),
    /// Identificadores (base64) de las del sitio, para que el motor reconozca las que la página
    /// excluye. Las claves no salen.
    Known(Vec<String>),
    Saved,
    Failed,
}

/// Cómo se guarda lo leído de la página.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    /// Primera pasada: crea, o avisa si ya hay una credencial del mismo origen y usuario.
    Check,
    /// La persona aceptó reemplazar la credencial `id`.
    Replace(u64),
}

/// Lo que se le pide al hilo de la bóveda.
pub enum GestureWork {
    /// Credenciales del origen exacto `origin` (ya normalizado).
    Lookup { origin: String },
    /// Usuario y contraseña de la credencial `id`, para rellenar en `origin`.
    Fill { id: u64, origin: String },
    /// Código de dos pasos de la credencial `id`.
    Totp { id: u64, origin: String },
    /// Guarda lo leído de la página.
    Save {
        origin: String,
        user: String,
        password: Zeroizing<String>,
        mode: SaveMode,
    },
    /// Cuentas del origen para el panel junto al campo, y las passkeys si la página espera una.
    /// No cuenta como actividad.
    Suggest {
        origin: String,
        passkey: Option<PasskeyWant>,
    },
    /// Passkeys que sirven para lo que pide la página. No cuenta como actividad.
    PasskeyFind { ticket: u32, want: PasskeyWant },
    /// La passkey del elemento `item`, que la persona eligió.
    PasskeyTake {
        ticket: u32,
        item: u64,
        want: PasskeyWant,
    },
    /// Todas las del sitio, antes de crear otra.
    PasskeyKnown { ticket: u32, rp_id: String },
    /// Guarda la que el motor acaba de crear.
    PasskeySave { ticket: u32, key: PasskeyKey },
    /// Código de dos pasos de la credencial `id`, para escribirlo en el campo de la página.
    Code { id: u64, origin: String },
    /// Desbloquea con lo escrito en el diálogo nativo.
    Unlock { key: UnlockKey },
    /// Qué hacer con un inicio de sesión visto en la página. No cuenta como actividad.
    Assess {
        /// Número de la captura: vuelve en el veredicto.
        ticket: u32,
        origin: String,
        user: Zeroizing<String>,
        password: Zeroizing<String>,
    },
    /// Guarda el inicio de sesión que la persona aceptó en el aviso; `update` es la credencial
    /// que cambia de contraseña.
    SavePrompted {
        origin: String,
        user: Zeroizing<String>,
        password: Zeroizing<String>,
        update: Option<u64>,
    },
    /// ¿Se ofrece recordar que en `origin` se entra con `provider`? No cuenta como actividad.
    AssessProvider {
        ticket: u32,
        origin: String,
        provider: Proveedor,
    },
    /// Recuerda que en `origin` se entra con `provider` (sin contraseña, sin tokens).
    SaveProvider { origin: String, provider: Proveedor },
    /// No volver a ofrecer en este sitio.
    Never { origin: String },
    /// Solo saber si hay bóveda y qué avisos están encendidos. No cuenta como actividad.
    State,
}

/// Con qué se desbloquea.
pub enum UnlockKey {
    Master(Zeroizing<String>),
    Pin(Zeroizing<String>),
}

/// Estado de la puerta de la bóveda para los avisos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Door {
    Open,
    Locked,
    /// Todavía no hay bóveda.
    Missing,
    /// La persona apagó este aviso.
    Off,
}

/// Qué ofrecer ante un inicio de sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Cuenta nueva: se ofrece guardarla.
    New,
    /// La cuenta `id` tiene otra contraseña: se ofrece actualizarla.
    Update(u64),
    /// Bóveda bloqueada: se ofrece guardar y se decide al abrirla.
    Locked,
    /// Nada que ofrecer: ya está igual, el sitio está en «nunca», no hay bóveda o está apagado.
    Nothing,
}

/// Por qué no se pudo completar un gesto. No lleva datos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureFail {
    Locked,
    NotFound,
    NoTotp,
    Invalid,
    Internal,
}

/// Lo que devuelve el hilo.
pub enum GestureDone {
    /// Credenciales del origen. Con `open` en falso, la bóveda está bloqueada o no existe.
    Choices {
        origin: String,
        open: bool,
        choices: Vec<LoginChoice>,
    },
    /// Lo que hace falta para rellenar.
    Fill {
        origin: String,
        user: Zeroizing<String>,
        password: Zeroizing<String>,
    },
    /// Código de dos pasos listo para copiar.
    Totp(Zeroizing<String>),
    /// Ya hay una credencial de ese origen y usuario: falta que la persona decida.
    SaveConflict(u64),
    Saved {
        replaced: bool,
    },
    /// Cuentas para el panel junto al campo.
    Suggestions {
        origin: String,
        door: Door,
        choices: Vec<LoginChoice>,
        passkeys: Vec<PasskeyChoice>,
    },
    /// Respuesta a un pedido de passkeys.
    Passkey {
        ticket: u32,
        step: PasskeyStep,
    },
    /// Código de dos pasos para escribirlo en la página.
    Code {
        origin: String,
        code: Zeroizing<String>,
    },
    Unlocked,
    /// La clave no era esa, o hay que esperar estos segundos.
    UnlockRefused(UnlockRefusal),
    Assessed {
        ticket: u32,
        verdict: Verdict,
    },
    ProviderAssessed {
        ticket: u32,
        origin: String,
        provider: Proveedor,
        verdict: Verdict,
    },
    /// Lo que se aceptó en el aviso quedó guardado.
    PromptSaved,
    /// El sitio quedó en «nunca».
    NeverSaved,
    /// Ya se sabe el estado (lo lleva `VaultFlow`), o no se pudo saber.
    Known,
    Failed(GestureFail),
}

/// Por qué no se desbloqueó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockRefusal {
    WrongKey,
    /// Demasiados intentos: segundos que faltan.
    Wait(u64),
    /// El PIN no era ese: intentos que quedan.
    WrongPin(u32),
    /// El PIN ya no se puede usar: hace falta la clave maestra.
    PinGone,
}

impl fmt::Debug for GestureDone {
    /// Solo el nombre de la variante: nunca contenido.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Choices { .. } => "GestureDone::Choices",
            Self::Fill { .. } => "GestureDone::Fill",
            Self::Totp(_) => "GestureDone::Totp",
            Self::SaveConflict(_) => "GestureDone::SaveConflict",
            Self::Saved { .. } => "GestureDone::Saved",
            Self::Suggestions { .. } => "GestureDone::Suggestions",
            Self::Passkey { .. } => "GestureDone::Passkey",
            Self::Code { .. } => "GestureDone::Code",
            Self::Unlocked => "GestureDone::Unlocked",
            Self::UnlockRefused(_) => "GestureDone::UnlockRefused",
            Self::Assessed { .. } => "GestureDone::Assessed",
            Self::ProviderAssessed { .. } => "GestureDone::ProviderAssessed",
            Self::PromptSaved => "GestureDone::PromptSaved",
            Self::NeverSaved => "GestureDone::NeverSaved",
            Self::Known => "GestureDone::Known",
            Self::Failed(_) => "GestureDone::Failed",
        })
    }
}

impl GestureDone {
    /// Lo que queda de un resultado si la bóveda se bloqueó mientras corría: ningún secreto, y lo
    /// que espera una página se contesta.
    pub fn after_lock(self) -> Self {
        match self {
            Self::Passkey { ticket, step } => Self::Passkey {
                ticket,
                step: match step {
                    PasskeyStep::Saved => PasskeyStep::Saved,
                    _ => PasskeyStep::Failed,
                },
            },
            _ => Self::Failed(GestureFail::Locked),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Decisión de guardar
// ---------------------------------------------------------------------------------------------

/// Qué hacer con una contraseña leída de la página.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveDecision {
    /// No hay otra del mismo usuario en ese origen: se crea un elemento nuevo.
    Create,
    /// Ya existe la credencial `id`: se pregunta antes de reemplazarla.
    AskReplace(u64),
}

/// Decide entre crear y preguntar por reemplazo. `existing` son las credenciales del mismo
/// origen exacto con su usuario; el usuario se compara tal cual (sin mayúsculas ni recortes:
/// son dos cuentas distintas para el sitio).
pub fn decide_save(existing: &[(u64, &str)], user: &str) -> SaveDecision {
    existing
        .iter()
        .find(|(_, other)| *other == user)
        .map_or(SaveDecision::Create, |(id, _)| {
            SaveDecision::AskReplace(*id)
        })
}

/// Una credencial del sitio, para decidir: número, usuario y contraseña.
pub struct Known<'a> {
    pub id: u64,
    pub user: &'a str,
    pub password: &'a str,
}

/// Decide qué ofrecer ante un inicio de sesión con `user` y `password`. Los elementos sin
/// contraseña («entra con Google») no cuentan. Con el usuario vacío (un cambio de contraseña o una
/// página sin campo de usuario) solo se ofrece actualizar si hay una única cuenta del sitio.
pub fn assess_login(existing: &[Known<'_>], user: &str, password: &str) -> Verdict {
    let mut with_password = existing.iter().filter(|k| !k.password.is_empty());
    if user.is_empty() {
        let known: Vec<&Known<'_>> = with_password.collect();
        return match known.as_slice() {
            _ if known.iter().any(|k| k.password == password) => Verdict::Nothing,
            [only] => Verdict::Update(only.id),
            _ => Verdict::New,
        };
    }
    match with_password.find(|k| k.user == user) {
        Some(k) if k.password == password => Verdict::Nothing,
        Some(k) => Verdict::Update(k.id),
        None => Verdict::New,
    }
}

/// Título de un elemento nuevo: el servidor del origen (con puerto si lo tiene).
pub fn title_of_origin(origin: &str) -> String {
    origin
        .split_once("://")
        .map_or(origin, |(_, rest)| rest)
        .to_owned()
}

// ---------------------------------------------------------------------------------------------
// Trabajo del hilo de un disparo
// ---------------------------------------------------------------------------------------------

fn fail_of(error: &ErrorServicio) -> GestureFail {
    match error {
        ErrorServicio::Bloqueada | ErrorServicio::Cancelado | ErrorServicio::SinBoveda => {
            GestureFail::Locked
        }
        ErrorServicio::NoEncontrado => GestureFail::NotFound,
        ErrorServicio::OrigenInvalido => GestureFail::Invalid,
        _ => GestureFail::Internal,
    }
}

fn unix_secs(now: Momento) -> u64 {
    u64::try_from(now.unix_ms / 1000).unwrap_or(0)
}

fn has_totp(credential: &Credencial) -> bool {
    credential
        .totp
        .as_ref()
        .is_some_and(|t| !t.trim().is_empty())
}

/// La credencial `id`, solo si es del origen exacto pedido. Cada llamada al servicio cuenta como
/// actividad para el plazo de inactividad.
fn credential_of<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    id: u64,
    origin: &str,
    now: Momento,
) -> Result<Credencial, GestureFail> {
    let credential = svc.get(id, now).map_err(|e| fail_of(&e))?;
    if origen_normalizado(&credential.origen).as_deref() == Some(origin) {
        Ok(credential)
    } else {
        Err(GestureFail::NotFound)
    }
}

/// Corre un pedido del gesto con el servicio ya en el hilo de un disparo.
pub fn run<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    work: GestureWork,
    now: Momento,
) -> GestureDone {
    let quiet = quiet_outcome(&work);
    match run_inner(svc, work, now) {
        Ok(done) => done,
        Err(fail) => quiet.unwrap_or(GestureDone::Failed(fail)),
    }
}

/// Resultado para un fallo en algo que la persona no pidió (mirar un inicio de sesión, las
/// cuentas de un campo o el estado): no se ofrece nada y no se le avisa.
pub fn quiet_outcome(work: &GestureWork) -> Option<GestureDone> {
    match work {
        GestureWork::State => Some(GestureDone::Known),
        GestureWork::Suggest { origin, .. } => Some(suggestions(origin.clone(), Door::Off)),
        GestureWork::PasskeyFind { ticket, .. }
        | GestureWork::PasskeyTake { ticket, .. }
        | GestureWork::PasskeyKnown { ticket, .. }
        | GestureWork::PasskeySave { ticket, .. } => Some(GestureDone::Passkey {
            ticket: *ticket,
            step: PasskeyStep::Failed,
        }),
        GestureWork::Assess { ticket, .. } => Some(GestureDone::Assessed {
            ticket: *ticket,
            verdict: Verdict::Nothing,
        }),
        GestureWork::AssessProvider {
            ticket,
            origin,
            provider,
        } => Some(GestureDone::ProviderAssessed {
            ticket: *ticket,
            origin: origin.clone(),
            provider: *provider,
            verdict: Verdict::Nothing,
        }),
        _ => None,
    }
}

fn run_inner<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    work: GestureWork,
    now: Momento,
) -> Result<GestureDone, GestureFail> {
    match work {
        GestureWork::Lookup { origin } => match svc.for_origin(&origin, now) {
            Ok(found) => Ok(GestureDone::Choices {
                origin,
                open: true,
                choices: found.iter().map(choice_of).collect(),
            }),
            // Bloqueada o sin bóveda: el menú ofrece desbloquear.
            Err(e) if fail_of(&e) == GestureFail::Locked => Ok(GestureDone::Choices {
                origin,
                open: false,
                choices: Vec::new(),
            }),
            Err(e) => Err(fail_of(&e)),
        },
        GestureWork::Fill { id, origin } => {
            let c = credential_of(svc, id, &origin, now)?;
            if c.contrasena.is_empty() {
                return Err(GestureFail::NotFound);
            }
            Ok(GestureDone::Fill {
                origin,
                user: c.usuario.clone(),
                password: c.contrasena.clone(),
            })
        }
        GestureWork::Totp { id, origin } => Ok(GestureDone::Totp(code_of(svc, id, &origin, now)?)),
        GestureWork::Code { id, origin } => {
            let code = code_of(svc, id, &origin, now)?;
            Ok(GestureDone::Code { origin, code })
        }
        GestureWork::Suggest { origin, passkey } => {
            if !svc.avisos().sugerir {
                return Ok(suggestions(origin, Door::Off));
            }
            match svc.for_origin_sin_actividad(&origin, now) {
                Ok(found) => {
                    let passkeys = passkey
                        .and_then(|want| passkeys_of(svc, &want, now).ok())
                        .unwrap_or_default();
                    Ok(GestureDone::Suggestions {
                        origin,
                        door: Door::Open,
                        choices: found.iter().map(choice_of).collect(),
                        passkeys: passkey_choices(&passkeys),
                    })
                }
                Err(e) if fail_of(&e) == GestureFail::Locked => {
                    let door = door_of(svc);
                    Ok(suggestions(origin, door))
                }
                Err(e) => Err(fail_of(&e)),
            }
        }
        GestureWork::PasskeyFind { ticket, want } => {
            let (door, choices) = match passkeys_of(svc, &want, now) {
                Ok(found) => (Door::Open, passkey_choices(&found)),
                Err(GestureFail::Locked) => (door_of(svc), Vec::new()),
                Err(fail) => return Err(fail),
            };
            Ok(GestureDone::Passkey {
                ticket,
                step: PasskeyStep::Found { door, choices },
            })
        }
        GestureWork::PasskeyTake { ticket, item, want } => {
            let credential = svc.get(item, now).map_err(|e| fail_of(&e))?;
            let key = (credential.passkey.as_ref())
                .filter(|passkey| want.accepts(passkey))
                .map(|passkey| engine_key(passkey, now))
                .ok_or(GestureFail::NotFound)?;
            Ok(GestureDone::Passkey {
                ticket,
                step: PasskeyStep::Take(key),
            })
        }
        GestureWork::PasskeyKnown { ticket, rp_id } => {
            let found = svc
                .for_origin(&site_of_rp(&rp_id), now)
                .map_err(|e| fail_of(&e))?;
            let ids = found
                .iter()
                .filter_map(|(_, c)| c.passkey.as_ref())
                .filter(|passkey| passkey.rp_id() == rp_id)
                .take(MAX_KNOWN)
                .map(|passkey| base64::codificar(passkey.id()).to_string())
                .collect();
            Ok(GestureDone::Passkey {
                ticket,
                step: PasskeyStep::Known(ids),
            })
        }
        GestureWork::PasskeySave { ticket, key } => {
            save_passkey(svc, &key, now)?;
            Ok(GestureDone::Passkey {
                ticket,
                step: PasskeyStep::Saved,
            })
        }
        GestureWork::Unlock { key } => unlock(svc, key, now),
        GestureWork::Assess {
            ticket,
            origin,
            user,
            password,
        } => {
            let verdict = assess(svc, &origin, &user, &password, now)?;
            Ok(GestureDone::Assessed { ticket, verdict })
        }
        GestureWork::SavePrompted {
            origin,
            user,
            password,
            update,
        } => save_prompted(svc, &origin, &user, password, update, now),
        GestureWork::AssessProvider {
            ticket,
            origin,
            provider,
        } => {
            let verdict = assess_provider(svc, &origin, provider, now)?;
            Ok(GestureDone::ProviderAssessed {
                ticket,
                origin,
                provider,
                verdict,
            })
        }
        GestureWork::SaveProvider { origin, provider } => {
            let origin = origen_normalizado(&origin).ok_or(GestureFail::Invalid)?;
            let credential = Credencial {
                titulo: Zeroizing::new(title_of_origin(&origin)),
                origen: Zeroizing::new(origin),
                proveedor: Some(provider),
                ..Credencial::default()
            };
            svc.add(credential, now).map_err(|e| fail_of(&e))?;
            Ok(GestureDone::PromptSaved)
        }
        GestureWork::State => Ok(GestureDone::Known),
        GestureWork::Never { origin } => {
            svc.never_add(&origin, now).map_err(|e| fail_of(&e))?;
            Ok(GestureDone::NeverSaved)
        }
        GestureWork::Save {
            origin,
            user,
            password,
            mode,
        } => save(svc, origin, user, password, mode, now),
    }
}

fn choice_of((id, c): &(u64, Credencial)) -> LoginChoice {
    LoginChoice {
        id: *id,
        user: c.usuario.to_string(),
        title: c.titulo.to_string(),
        site: title_of_origin(&c.origen),
        has_totp: has_totp(c),
        fillable: !c.contrasena.is_empty(),
        provider: c.proveedor,
        passkey: c.passkey.is_some(),
    }
}

// ---- Passkeys ---------------------------------------------------------------------------------

/// Passkeys de un sitio que se le pasan al motor al crear otra.
const MAX_KNOWN: usize = 64;

/// Dirección con la que se guardan las passkeys de un sitio.
fn site_of_rp(rp_id: &str) -> String {
    format!("https://{rp_id}")
}

/// Las passkeys que sirven para `want`, de la más nueva a la más vieja. No cuenta como actividad.
fn passkeys_of<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    want: &PasskeyWant,
    now: Momento,
) -> Result<Vec<(u64, Credencial)>, GestureFail> {
    let mut found = svc
        .for_origin_sin_actividad(&site_of_rp(&want.rp_id), now)
        .map_err(|e| fail_of(&e))?;
    found.retain(|(_, c)| c.passkey.as_ref().is_some_and(|p| want.accepts(p)));
    found.sort_by_key(|(id, c)| Reverse((c.passkey.as_ref().map_or(0, Passkey::creada), *id)));
    Ok(found)
}

/// Nombres distintos entre sí: los que se verían iguales llevan su número.
fn passkey_choices(found: &[(u64, Credencial)]) -> Vec<PasskeyChoice> {
    let names: Vec<String> = found
        .iter()
        .map(|(_, c)| {
            let shown = c.passkey.as_ref().map_or("", |p| p.nombre());
            [c.usuario.trim(), shown.trim(), c.titulo.trim()]
                .into_iter()
                .find(|name| !name.is_empty())
                .map_or_else(|| "Sin usuario".to_owned(), clipped)
        })
        .collect();
    found
        .iter()
        .enumerate()
        .map(|(i, (id, _))| {
            let name = &names[i];
            let total = names.iter().filter(|n| *n == name).count();
            let number = names[..=i].iter().filter(|n| *n == name).count();
            PasskeyChoice {
                id: *id,
                name: if total < 2 {
                    name.clone()
                } else {
                    format!("{name} · llave de acceso {number}")
                },
            }
        })
        .collect()
}

fn engine_key(passkey: &Passkey, now: Momento) -> PasskeyKey {
    PasskeyKey {
        id: base64::codificar(passkey.id()).to_string(),
        rp_id: passkey.rp_id().to_owned(),
        key: base64::codificar(passkey.clave()),
        user_id: base64::codificar(passkey.usuario_id()).to_string(),
        user: passkey.usuario().to_owned(),
        name: passkey.nombre().to_owned(),
        counter: passkey.contador_de_carga(unix_secs(now)),
    }
}

fn save_passkey<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    key: &PasskeyKey,
    now: Momento,
) -> Result<(), GestureFail> {
    let bytes = |text: &str| {
        if text.is_empty() {
            return Ok(Zeroizing::new(Vec::new()));
        }
        base64::decodificar(text).ok_or(GestureFail::Invalid)
    };
    let passkey = Passkey::nueva(&DatosPasskey {
        rp_id: &key.rp_id,
        id: &bytes(&key.id)?,
        usuario_id: &bytes(&key.user_id)?,
        usuario: &key.user,
        nombre: &key.name,
        clave: &bytes(&key.key)?,
        // El sitio recuerda el último contador que vio: si al crearla no fue cero, tiene que
        // seguir creciendo.
        contador: if key.counter > 0 {
            Contador::Reloj
        } else {
            Contador::Cero
        },
        creada: unix_secs(now),
    })
    .map_err(|_| GestureFail::Invalid)?;
    let origin = passkey.origen();
    let credential = Credencial {
        titulo: Zeroizing::new(title_of_origin(&origin)),
        origen: Zeroizing::new(origin),
        usuario: Zeroizing::new(passkey.usuario().to_owned()),
        passkey: Some(passkey),
        ..Credencial::default()
    };
    svc.add(credential, now).map_err(|e| fail_of(&e))?;
    Ok(())
}

/// Orden de «Usar Windows» en [`passkey_menu`].
pub const PASSKEY_WINDOWS: usize = usize::MAX;

/// Letras del sitio en el menú.
const MENU_HOST: usize = 40;

/// Menú para elegir entre varias passkeys de `host`. La orden de cada fila es su posición más uno.
pub fn passkey_menu(host: &str, choices: &[PasskeyChoice]) -> Vec<KeyMenuEntry> {
    let mut entries = vec![
        KeyMenuEntry::Header("Entrar con una llave de acceso".to_owned()),
        KeyMenuEntry::Header(host_tail(host)),
    ];
    entries.extend(
        choices
            .iter()
            .enumerate()
            .map(|(index, choice)| KeyMenuEntry::Item {
                label: choice.name.clone(),
                command: index + 1,
                enabled: true,
            }),
    );
    entries.push(KeyMenuEntry::Separator);
    entries.push(KeyMenuEntry::Item {
        label: "Usar Windows".to_owned(),
        command: PASSKEY_WINDOWS,
        enabled: true,
    });
    entries
}

/// El final de un sitio largo: es lo que dice de quién es.
fn host_tail(host: &str) -> String {
    let extra = host.chars().count().saturating_sub(MENU_HOST);
    if extra == 0 {
        return host.to_owned();
    }
    let tail: String = host.chars().skip(extra).collect();
    format!("…{tail}")
}

fn code_of<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    id: u64,
    origin: &str,
    now: Momento,
) -> Result<Zeroizing<String>, GestureFail> {
    let c = credential_of(svc, id, origin, now)?;
    let text = c
        .totp
        .as_ref()
        .filter(|t| !t.trim().is_empty())
        .ok_or(GestureFail::NoTotp)?;
    let config = ConfigTotp::desde_texto(text.as_str()).map_err(|_| GestureFail::Invalid)?;
    Ok(config.codigo(unix_secs(now)))
}

fn suggestions(origin: String, door: Door) -> GestureDone {
    GestureDone::Suggestions {
        origin,
        door,
        choices: Vec::new(),
        passkeys: Vec::new(),
    }
}

/// Estado de la puerta cuando la bóveda no está abierta.
fn door_of<S: VaultStorage>(svc: &ServicioBoveda<S>) -> Door {
    if svc.estado() == Estado::SinBoveda {
        Door::Missing
    } else {
        Door::Locked
    }
}

/// Desbloquea aquí mismo (ya se está en el hilo de un disparo). Los intentos y las esperas son los
/// del servicio: los mismos de la página de contraseñas.
fn unlock<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    key: UnlockKey,
    now: Momento,
) -> Result<GestureDone, GestureFail> {
    let refused = |e: &ErrorServicio| match e {
        ErrorServicio::Espera(left) => {
            let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
            Ok(GestureDone::UnlockRefused(UnlockRefusal::Wait(secs.max(1))))
        }
        ErrorServicio::Boveda(ErrorBoveda::ClaveIncorrecta) => {
            Ok(GestureDone::UnlockRefused(UnlockRefusal::WrongKey))
        }
        ErrorServicio::PinIncorrecto(left) => {
            Ok(GestureDone::UnlockRefused(UnlockRefusal::WrongPin(*left)))
        }
        ErrorServicio::PinNoDisponible => Ok(GestureDone::UnlockRefused(UnlockRefusal::PinGone)),
        e => Err(fail_of(e)),
    };
    let with_pin = matches!(key, UnlockKey::Pin(_));
    let job = match key {
        UnlockKey::Master(master) => svc.unlock_job(master, now),
        UnlockKey::Pin(pin) => svc.unlock_with_pin_job(pin, now),
    };
    let job = match job {
        Ok(job) => job,
        Err(ErrorServicio::YaAbierta) => return Ok(GestureDone::Unlocked),
        Err(e) => return refused(&e),
    };
    let result = job();
    let finished = if with_pin {
        svc.finish_unlock_with_pin(result, Momento::ahora())
    } else {
        svc.finish_unlock(result, Momento::ahora())
    };
    match finished {
        Ok(()) => Ok(GestureDone::Unlocked),
        Err(e) => refused(&e),
    }
}

/// Veredicto común: apagado, sin bóveda, bloqueada o sitio en «nunca». `None` si hay que mirar.
fn early_verdict<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    origin: &str,
    now: Momento,
) -> Result<Option<Verdict>, GestureFail> {
    if !svc.avisos().ofrecer {
        return Ok(Some(Verdict::Nothing));
    }
    match svc.never_contains(origin, now) {
        Ok(true) => Ok(Some(Verdict::Nothing)),
        Ok(false) => Ok(None),
        Err(e) if fail_of(&e) == GestureFail::Locked => Ok(Some(match door_of(svc) {
            Door::Missing => Verdict::Nothing,
            _ => Verdict::Locked,
        })),
        Err(e) => Err(fail_of(&e)),
    }
}

fn assess<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    origin: &str,
    user: &str,
    password: &str,
    now: Momento,
) -> Result<Verdict, GestureFail> {
    if password.is_empty() {
        return Ok(Verdict::Nothing);
    }
    if let Some(verdict) = early_verdict(svc, origin, now)? {
        return Ok(verdict);
    }
    let existing = svc
        .for_origin_sin_actividad(origin, now)
        .map_err(|e| fail_of(&e))?;
    let known: Vec<Known<'_>> = existing
        .iter()
        .map(|(id, c)| Known {
            id: *id,
            user: c.usuario.as_str(),
            password: c.contrasena.as_str(),
        })
        .collect();
    Ok(assess_login(&known, user, password))
}

fn assess_provider<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    origin: &str,
    provider: Proveedor,
    now: Momento,
) -> Result<Verdict, GestureFail> {
    if let Some(verdict) = early_verdict(svc, origin, now)? {
        return Ok(verdict);
    }
    let existing = svc
        .for_origin_sin_actividad(origin, now)
        .map_err(|e| fail_of(&e))?;
    if existing.iter().any(|(_, c)| c.proveedor == Some(provider)) {
        Ok(Verdict::Nothing)
    } else {
        Ok(Verdict::New)
    }
}

fn save_prompted<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    origin: &str,
    user: &str,
    password: Zeroizing<String>,
    update: Option<u64>,
    now: Momento,
) -> Result<GestureDone, GestureFail> {
    if password.is_empty() {
        return Err(GestureFail::Invalid);
    }
    let origin = origen_normalizado(origin).ok_or(GestureFail::Invalid)?;
    if let Some(id) = update {
        // Solo cambia la contraseña de una credencial del mismo origen y del mismo usuario (o
        // sin usuario en la página): notas, título y código de dos pasos quedan igual.
        let mut credential = credential_of(svc, id, &origin, now)?;
        if !user.is_empty() && credential.usuario.as_str() != user {
            return Err(GestureFail::NotFound);
        }
        credential.contrasena = password;
        svc.update(id, credential, now).map_err(|e| fail_of(&e))?;
    } else {
        let credential = Credencial {
            titulo: Zeroizing::new(title_of_origin(&origin)),
            origen: Zeroizing::new(origin),
            usuario: Zeroizing::new(user.to_owned()),
            contrasena: password,
            ..Credencial::default()
        };
        svc.add(credential, now).map_err(|e| fail_of(&e))?;
    }
    Ok(GestureDone::PromptSaved)
}

fn save<S: VaultStorage>(
    svc: &mut ServicioBoveda<S>,
    origin: String,
    user: String,
    password: Zeroizing<String>,
    mode: SaveMode,
    now: Momento,
) -> Result<GestureDone, GestureFail> {
    if password.is_empty() {
        return Err(GestureFail::Invalid);
    }
    let origin = origen_normalizado(&origin).ok_or(GestureFail::Invalid)?;
    match mode {
        SaveMode::Check => {
            let existing = svc.for_origin(&origin, now).map_err(|e| fail_of(&e))?;
            // Una passkey del mismo usuario no es una contraseña que reemplazar.
            let users: Vec<(u64, &str)> = existing
                .iter()
                .filter(|(_, c)| c.passkey.is_none() || !c.contrasena.is_empty())
                .map(|(id, c)| (*id, c.usuario.as_str()))
                .collect();
            match decide_save(&users, &user) {
                SaveDecision::AskReplace(id) => Ok(GestureDone::SaveConflict(id)),
                SaveDecision::Create => {
                    let credential = Credencial {
                        origen: Zeroizing::new(origin.clone()),
                        usuario: Zeroizing::new(user),
                        contrasena: password,
                        titulo: Zeroizing::new(title_of_origin(&origin)),
                        ..Credencial::default()
                    };
                    svc.add(credential, now).map_err(|e| fail_of(&e))?;
                    Ok(GestureDone::Saved { replaced: false })
                }
            }
        }
        SaveMode::Replace(id) => {
            // Solo se reemplaza una credencial del mismo origen y del mismo usuario.
            let mut credential = credential_of(svc, id, &origin, now)?;
            if credential.usuario.as_str() != user {
                return Err(GestureFail::NotFound);
            }
            credential.contrasena = password;
            svc.update(id, credential, now).map_err(|e| fail_of(&e))?;
            Ok(GestureDone::Saved { replaced: true })
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Menú de la llave
// ---------------------------------------------------------------------------------------------

/// Qué hace una fila del menú.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    /// Abrir la página de contraseñas para desbloquear.
    Unlock,
    /// Rellenar con la credencial `id`.
    Fill(u64),
    /// Copiar el código de dos pasos de la credencial `id`.
    CopyTotp(u64),
    /// "Guardar esta contraseña…".
    Save,
    /// "Abrir Contraseñas".
    OpenManager,
}

/// Una fila del menú, antes de pasarla a la interfaz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuLine {
    Header(String),
    /// Texto que no se elige.
    Note(String),
    Item {
        label: String,
        action: MenuAction,
    },
    Separator,
}

/// Largo máximo, en caracteres, de lo que se muestra de una credencial.
const MAX_LABEL: usize = 48;

fn clipped(text: &str) -> String {
    let mut out: String = text.chars().take(MAX_LABEL).collect();
    if text.chars().count() > MAX_LABEL {
        out.push('…');
    }
    out
}

/// Nombre de una credencial y, si hace falta, su detalle: el nombre que le puso la persona y el
/// usuario; sin nombre propio (el del sitio se pone solo al guardar), el usuario.
fn choice_names(choice: &LoginChoice) -> (String, String) {
    let user = choice.user.trim();
    let title = choice.title.trim();
    let own = !title.is_empty() && title != user && title != choice.site;
    match (own, user.is_empty()) {
        (true, true) => (clipped(title), String::new()),
        (true, false) => (clipped(title), clipped(user)),
        (false, false) => (clipped(user), String::new()),
        (false, true) => ("Sin usuario".to_owned(), String::new()),
    }
}

/// Nombre y detalle de cada credencial, distintos entre sí: las que se verían iguales llevan su
/// número.
fn names_of(choices: &[&LoginChoice]) -> Vec<(String, String)> {
    let names: Vec<(String, String)> = choices.iter().map(|c| choice_names(c)).collect();
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let total = names.iter().filter(|n| *n == name).count();
            if total < 2 {
                return name.clone();
            }
            let number = names[..=i].iter().filter(|n| *n == name).count();
            let detail = if name.1.is_empty() {
                format!("Cuenta {number}")
            } else {
                format!("{} · cuenta {number}", name.1)
            };
            (name.0.clone(), detail)
        })
        .collect()
}

/// Nombre y detalle en una sola línea, para el menú de la llave.
fn one_line((name, detail): &(String, String)) -> String {
    if detail.is_empty() {
        name.clone()
    } else {
        format!("{name} · {detail}")
    }
}

/// «Usted entra con Google», para un elemento sin contraseña que recuerda al proveedor.
fn provider_note(choice: &LoginChoice) -> Option<String> {
    let provider = choice.provider.filter(|_| !choice.fillable)?;
    let user = choice.user.trim();
    Some(if user.is_empty() {
        format!("Usted entra con {}", provider.nombre())
    } else {
        format!("Usted entra con {} ({})", provider.nombre(), clipped(user))
    })
}

/// «Passkey de ana»: no se elige aquí, se usa cuando el sitio la pide.
fn passkey_note(choice: &LoginChoice) -> Option<String> {
    let user = choice.user.trim();
    (choice.passkey && !choice.fillable).then(|| {
        if user.is_empty() {
            "Llave de acceso: se usa cuando el sitio la pide".to_owned()
        } else {
            format!(
                "Llave de acceso de {}: se usa cuando el sitio la pide",
                clipped(user)
            )
        }
    })
}

/// Qué hace una fila del panel junto al campo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldAction {
    Fill(u64),
    /// Entrar con la passkey del elemento.
    Passkey(u64),
    /// Escribir el código de dos pasos de la credencial.
    Code(u64),
    Unlock,
    /// Abrir el menú de la llave, con todas las cuentas.
    More,
}

/// Cuentas que muestra el panel junto al campo; si hay más, una fila lleva al menú de la llave.
const MAX_FIELD_ROWS: usize = 5;

/// Arma el panel junto al campo, o `None` si no hay nada útil que mostrar. La orden de cada fila
/// es su posición más uno en la lista de acciones; una fila informativa lleva `None`. `plain`:
/// el sitio es de la red local y viaja sin cifrar; el panel lo dice.
pub fn build_field_panel(
    door: Door,
    kind: LoginFieldKind,
    choices: &[LoginChoice],
    passkeys: &[PasskeyChoice],
    plain: bool,
) -> Option<(FieldPanel, Vec<Option<FieldAction>>)> {
    let mut rows: Vec<((String, String), FieldIcon, Option<FieldAction>)> = Vec::new();
    let alone = |label: &str| (label.to_owned(), String::new());
    let title = match door {
        Door::Off | Door::Missing => return None,
        Door::Locked => {
            rows.push((
                (
                    "Abrir la bóveda…".to_owned(),
                    "Ábrala para usar sus cuentas aquí".to_owned(),
                ),
                FieldIcon::Lock,
                Some(FieldAction::Unlock),
            ));
            "Bóveda cerrada"
        }
        Door::Open if kind == LoginFieldKind::OneTimeCode => {
            let with: Vec<&LoginChoice> = choices.iter().filter(|c| c.has_totp).collect();
            for (choice, (name, detail)) in with.iter().zip(names_of(&with)) {
                rows.push((
                    (format!("Código de {name}"), detail),
                    FieldIcon::Clock,
                    Some(FieldAction::Code(choice.id)),
                ));
            }
            "Código de dos pasos"
        }
        Door::Open => {
            for passkey in passkeys {
                rows.push((
                    (passkey.name.clone(), "Llave de acceso".to_owned()),
                    FieldIcon::Key,
                    Some(FieldAction::Passkey(passkey.id)),
                ));
            }
            let fillable: Vec<&LoginChoice> = choices.iter().filter(|c| c.fillable).collect();
            for (choice, names) in fillable.iter().zip(names_of(&fillable)) {
                rows.push((names, FieldIcon::Key, Some(FieldAction::Fill(choice.id))));
            }
            for note in choices.iter().filter_map(provider_note) {
                rows.push((alone(&note), FieldIcon::Globe, None));
            }
            if plain {
                "Cuentas · red local sin cifrar"
            } else {
                "Cuentas de este sitio"
            }
        }
    };
    if rows.is_empty() {
        return None;
    }
    if rows.len() > MAX_FIELD_ROWS {
        rows.truncate(MAX_FIELD_ROWS);
        rows.push((
            alone("Ver todas las cuentas…"),
            FieldIcon::Key,
            Some(FieldAction::More),
        ));
    }
    let actions = rows.iter().map(|(_, _, action)| *action).collect();
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(index, ((label, detail), icon, action))| FieldRow {
            label,
            detail,
            icon,
            command: index + 1,
            enabled: action.is_some(),
        })
        .collect();
    Some((
        FieldPanel {
            title: title.to_owned(),
            rows,
        },
        actions,
    ))
}

/// Arma el menú de la llave. `open` dice si la bóveda está abierta.
pub fn build_menu(open: bool, choices: &[LoginChoice]) -> Vec<MenuLine> {
    let mut lines = Vec::new();
    if !open {
        lines.push(MenuLine::Item {
            label: "Abrir la bóveda…".to_owned(),
            action: MenuAction::Unlock,
        });
    } else if choices.is_empty() {
        lines.push(MenuLine::Note(
            "No hay contraseñas guardadas para este sitio".to_owned(),
        ));
    } else {
        if choices.iter().any(|c| c.fillable) {
            lines.push(MenuLine::Header("Rellenar con".to_owned()));
        }
        let fillable: Vec<&LoginChoice> = choices.iter().filter(|c| c.fillable).collect();
        for (choice, names) in fillable.iter().zip(names_of(&fillable)) {
            lines.push(MenuLine::Item {
                label: one_line(&names),
                action: MenuAction::Fill(choice.id),
            });
        }
        // Un elemento sin contraseña no se rellena: solo recuerda cómo se entra.
        for note in choices.iter().filter_map(provider_note) {
            lines.push(MenuLine::Note(note));
        }
        for note in choices.iter().filter_map(passkey_note) {
            lines.push(MenuLine::Note(note));
        }
        // Con una sola entrada con código el texto es el de siempre; con varias, dice de cuál.
        let with: Vec<&LoginChoice> = choices.iter().filter(|c| c.has_totp).collect();
        for (choice, names) in with.iter().zip(names_of(&with)) {
            let label = if with.len() > 1 {
                format!("Copiar código de dos pasos ({})", one_line(&names))
            } else {
                "Copiar código de dos pasos".to_owned()
            };
            lines.push(MenuLine::Item {
                label,
                action: MenuAction::CopyTotp(choice.id),
            });
        }
    }
    lines.push(MenuLine::Separator);
    lines.push(MenuLine::Item {
        label: "Guardar esta contraseña…".to_owned(),
        action: MenuAction::Save,
    });
    lines.push(MenuLine::Item {
        label: "Abrir Contraseñas".to_owned(),
        action: MenuAction::OpenManager,
    });
    lines
}

/// Las filas para la interfaz. La orden de cada fila elegible es su posición más uno.
pub fn to_shell(lines: &[MenuLine]) -> Vec<KeyMenuEntry> {
    lines
        .iter()
        .enumerate()
        .map(|(index, line)| match line {
            MenuLine::Header(text) => KeyMenuEntry::Header(text.clone()),
            MenuLine::Separator => KeyMenuEntry::Separator,
            MenuLine::Note(text) => KeyMenuEntry::Item {
                label: text.clone(),
                command: index + 1,
                enabled: false,
            },
            MenuLine::Item { label, .. } => KeyMenuEntry::Item {
                label: label.clone(),
                command: index + 1,
                enabled: true,
            },
        })
        .collect()
}

/// Acción de la orden elegida (la posición más uno de [`to_shell`]).
pub fn action_at(lines: &[MenuLine], command: usize) -> Option<MenuAction> {
    match lines.get(command.checked_sub(1)?)? {
        MenuLine::Item { action, .. } => Some(*action),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Textos para la persona
// ---------------------------------------------------------------------------------------------

/// Texto de un fallo del rellenado o de la lectura, sin datos de la página.
pub fn fill_error_text(error: &FillError) -> &'static str {
    match error {
        FillError::NoFields => "No hay campos de contraseña visibles en esta página.",
        FillError::OriginMismatch => "El sitio cambió antes de rellenar.",
        FillError::Insecure => INSECURE_TEXT,
        FillError::ChangedAfterWrite => {
            "La página cambió justo después de rellenar. Si no la reconoce, cambie esa contraseña."
        }
        FillError::Engine(_) => "El motor no pudo completar la operación. Intente de nuevo.",
        FillError::Busy => "Ya hay una operación en curso en esta pestaña.",
    }
}

/// Texto de un fallo del gestor.
pub fn fail_text(fail: GestureFail) -> &'static str {
    match fail {
        GestureFail::Locked => "La bóveda está cerrada. Ábrala e intente de nuevo.",
        GestureFail::NotFound => "Esa contraseña ya no está guardada para este sitio.",
        GestureFail::NoTotp => "Esta entrada no tiene código de dos pasos.",
        GestureFail::Invalid => {
            "No se pudo guardar: falta la contraseña o la dirección no es válida."
        }
        GestureFail::Internal => "No se pudo completar la operación. Intente de nuevo.",
    }
}

/// Texto de lo guardado.
pub fn saved_text(replaced: bool) -> &'static str {
    if replaced {
        "Contraseña reemplazada en la bóveda."
    } else {
        "Guardada en la bóveda. La próxima vez TECNO NAV la escribe por usted."
    }
}

/// Aviso cuando la página no tiene una dirección apta para el gestor (`http` de internet).
pub const INSECURE_TEXT: &str =
    "Este sitio no es seguro: está en internet sin https. La bóveda no guarda ni rellena ahí.";
/// Aviso cuando la contraseña leída viene vacía.
pub const EMPTY_PASSWORD_TEXT: &str = "Escriba la contraseña en la página antes de guardarla.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault_service::{AlmacenMemoria, Estado};

    fn choice(id: u64, user: &str, title: &str, totp: bool) -> LoginChoice {
        LoginChoice {
            id,
            user: user.to_owned(),
            title: title.to_owned(),
            site: "acceso.ejemplo.com".to_owned(),
            has_totp: totp,
            fillable: true,
            provider: None,
            passkey: false,
        }
    }

    fn labels(lines: &[MenuLine]) -> Vec<&str> {
        lines
            .iter()
            .filter_map(|l| match l {
                MenuLine::Item { label, .. } | MenuLine::Note(label) | MenuLine::Header(label) => {
                    Some(label.as_str())
                }
                MenuLine::Separator => None,
            })
            .collect()
    }

    #[test]
    fn locked_menu_offers_to_unlock_then_the_fixed_entries() {
        let lines = build_menu(false, &[]);
        assert_eq!(
            labels(&lines),
            [
                "Abrir la bóveda…",
                "Guardar esta contraseña…",
                "Abrir Contraseñas"
            ]
        );
        assert_eq!(action_at(&lines, 1), Some(MenuAction::Unlock));
    }

    #[test]
    fn open_menu_without_credentials_says_so_and_cannot_be_picked() {
        let lines = build_menu(true, &[]);
        assert_eq!(
            labels(&lines)[0],
            "No hay contraseñas guardadas para este sitio"
        );
        // La nota ocupa la posición 1: no es una acción y va desactivada en la interfaz.
        assert_eq!(action_at(&lines, 1), None);
        let shell = to_shell(&lines);
        assert!(matches!(
            &shell[0],
            KeyMenuEntry::Item { enabled: false, .. }
        ));
        assert!(lines.iter().any(|l| matches!(
            l,
            MenuLine::Item {
                action: MenuAction::Save,
                ..
            }
        )));
        assert!(lines.iter().any(|l| matches!(
            l,
            MenuLine::Item {
                action: MenuAction::OpenManager,
                ..
            }
        )));
    }

    #[test]
    fn open_menu_lists_user_and_title_never_a_password() {
        let lines = build_menu(
            true,
            &[
                choice(7, "ana", "Correo", false),
                choice(9, "luis", "luis", false),
            ],
        );
        let shown = labels(&lines);
        assert_eq!(shown[0], "Rellenar con");
        assert_eq!(shown[1], "Correo · ana");
        assert_eq!(shown[2], "luis");
        assert_eq!(action_at(&lines, 2), Some(MenuAction::Fill(7)));
        assert_eq!(action_at(&lines, 3), Some(MenuAction::Fill(9)));
        assert!(!shown.iter().any(|l| l.contains("Copiar código")));
    }

    #[test]
    fn totp_entry_appears_only_when_the_item_has_one() {
        let single = build_menu(
            true,
            &[choice(1, "ana", "", true), choice(2, "luis", "", false)],
        );
        assert!(labels(&single).contains(&"Copiar código de dos pasos"));
        assert!(single.iter().any(|l| matches!(
            l,
            MenuLine::Item {
                action: MenuAction::CopyTotp(1),
                ..
            }
        )));
        let both = build_menu(
            true,
            &[choice(1, "ana", "", true), choice(2, "luis", "", true)],
        );
        assert!(labels(&both).contains(&"Copiar código de dos pasos (ana)"));
        assert!(labels(&both).contains(&"Copiar código de dos pasos (luis)"));
    }

    #[test]
    fn commands_map_back_and_unknown_ones_do_nothing() {
        let lines = build_menu(true, &[choice(3, "ana", "", false)]);
        for (index, line) in lines.iter().enumerate() {
            let action = action_at(&lines, index + 1);
            assert_eq!(action.is_some(), matches!(line, MenuLine::Item { .. }));
        }
        assert_eq!(action_at(&lines, 0), None);
        assert_eq!(action_at(&lines, 99), None);
    }

    #[test]
    fn long_labels_are_clipped_and_empty_ones_get_a_name() {
        let long = "x".repeat(80);
        let label = one_line(&choice_names(&choice(1, &long, "", false)));
        assert_eq!(label.chars().count(), MAX_LABEL + 1);
        assert!(label.ends_with('…'));
        assert_eq!(choice_names(&choice(1, "", "", false)).0, "Sin usuario");
        assert_eq!(choice_names(&choice(1, "", "Banco", false)).0, "Banco");
    }

    #[test]
    fn several_accounts_of_a_site_can_always_be_told_apart() {
        // El nombre puesto al guardar (el del sitio) no dice nada: manda el usuario.
        let site = "acceso.ejemplo.com";
        assert_eq!(
            choice_names(&choice(1, "ana", site, false)),
            ("ana".to_owned(), String::new())
        );
        assert_eq!(
            choice_names(&choice(1, "ana", "Caja principal", false)),
            ("Caja principal".to_owned(), "ana".to_owned())
        );
        let all = [
            choice(1, "", site, false),
            choice(2, "", "", false),
            choice(3, "ana", "Caja", false),
            choice(4, "ana", "Caja", false),
            choice(5, "luis", "Caja", false),
        ];
        let all: Vec<&LoginChoice> = all.iter().collect();
        let names: Vec<String> = names_of(&all).iter().map(one_line).collect();
        assert_eq!(
            names,
            [
                "Sin usuario · Cuenta 1",
                "Sin usuario · Cuenta 2",
                "Caja · ana · cuenta 1",
                "Caja · ana · cuenta 2",
                "Caja · luis",
            ]
        );
    }

    #[test]
    fn fill_errors_become_plain_spanish_without_data() {
        assert_eq!(
            fill_error_text(&FillError::OriginMismatch),
            "El sitio cambió antes de rellenar."
        );
        assert_eq!(fill_error_text(&FillError::Insecure), INSECURE_TEXT);
        for error in [
            FillError::NoFields,
            FillError::Engine("cdp"),
            FillError::Busy,
            FillError::ChangedAfterWrite,
        ] {
            let text = fill_error_text(&error);
            assert!(!text.is_empty());
            // El código interno del motor no se le muestra a la persona.
            assert!(!text.contains("cdp"));
        }
    }

    #[test]
    fn same_user_asks_to_replace_and_a_new_user_creates() {
        let existing = [(4, "ana"), (8, "luis")];
        assert_eq!(decide_save(&existing, "luis"), SaveDecision::AskReplace(8));
        assert_eq!(decide_save(&existing, "Luis"), SaveDecision::Create);
        assert_eq!(decide_save(&existing, "marta"), SaveDecision::Create);
        assert_eq!(decide_save(&[], "ana"), SaveDecision::Create);
        assert_eq!(decide_save(&existing, ""), SaveDecision::Create);
    }

    #[test]
    fn the_title_of_a_new_item_is_the_server() {
        assert_eq!(
            title_of_origin("https://acceso.ejemplo.com"),
            "acceso.ejemplo.com"
        );
        assert_eq!(title_of_origin("http://localhost:3000"), "localhost:3000");
    }

    const MAESTRA: &str = "frase maestra de prueba";

    fn z(text: &str) -> Zeroizing<String> {
        Zeroizing::new(text.to_owned())
    }

    fn lookup(svc: &mut ServicioBoveda<AlmacenMemoria>, origin: &str) -> GestureDone {
        run(
            svc,
            GestureWork::Lookup {
                origin: origin.to_owned(),
            },
            Momento::ahora(),
        )
    }

    fn save_work(origin: &str, user: &str, password: &str, mode: SaveMode) -> GestureWork {
        GestureWork::Save {
            origin: origin.to_owned(),
            user: user.to_owned(),
            password: z(password),
            mode,
        }
    }

    /// Una sola derivación argon2id real para todos los casos con el servicio en memoria.
    #[test]
    fn the_service_flow_with_an_in_memory_store() {
        const SITE: &str = "https://acceso.ejemplo.com";
        let mut svc = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();

        // Sin bóveda: el menú ofrece desbloquear, no falla.
        assert!(matches!(
            lookup(&mut svc, SITE),
            GestureDone::Choices { open: false, .. }
        ));

        let job = svc.create_job(z(MAESTRA), false).unwrap();
        svc.finish_create(job(), Momento::ahora()).unwrap();
        assert_eq!(svc.estado(), Estado::Abierta);

        // Abierta y vacía.
        match lookup(&mut svc, SITE) {
            GestureDone::Choices { open, choices, .. } => {
                assert!(open);
                assert!(choices.is_empty());
            }
            other => panic!("{other:?}"),
        }

        // Guardar crea; el título es el servidor.
        assert!(matches!(
            run(
                &mut svc,
                save_work(SITE, "ana", "clave-1", SaveMode::Check),
                Momento::ahora()
            ),
            GestureDone::Saved { replaced: false }
        ));
        let id = match lookup(&mut svc, SITE) {
            GestureDone::Choices { choices, .. } => {
                assert_eq!(choices.len(), 1);
                assert_eq!(choices[0].user, "ana");
                assert_eq!(choices[0].title, "acceso.ejemplo.com");
                assert!(!choices[0].has_totp);
                choices[0].id
            }
            other => panic!("{other:?}"),
        };

        // Otro usuario del mismo sitio crea otra; el mismo usuario pregunta.
        assert!(matches!(
            run(
                &mut svc,
                save_work(SITE, "luis", "clave-2", SaveMode::Check),
                Momento::ahora()
            ),
            GestureDone::Saved { replaced: false }
        ));
        assert!(matches!(
            run(&mut svc, save_work(SITE, "ana", "clave-3", SaveMode::Check), Momento::ahora()),
            GestureDone::SaveConflict(found) if found == id
        ));

        // Reemplazar cambia la contraseña y deja el resto.
        assert!(matches!(
            run(
                &mut svc,
                save_work(SITE, "ana", "clave-3", SaveMode::Replace(id)),
                Momento::ahora()
            ),
            GestureDone::Saved { replaced: true }
        ));
        match run(
            &mut svc,
            GestureWork::Fill {
                id,
                origin: SITE.to_owned(),
            },
            Momento::ahora(),
        ) {
            GestureDone::Fill {
                origin,
                user,
                password,
            } => {
                assert_eq!(origin, SITE);
                assert_eq!(user.as_str(), "ana");
                assert_eq!(password.as_str(), "clave-3");
            }
            other => panic!("{other:?}"),
        }

        // Reemplazar con otro usuario o rellenar en otro origen no encuentra la credencial.
        assert!(matches!(
            run(
                &mut svc,
                save_work(SITE, "luis", "clave-4", SaveMode::Replace(id)),
                Momento::ahora()
            ),
            GestureDone::Failed(GestureFail::NotFound)
        ));
        assert!(matches!(
            run(
                &mut svc,
                GestureWork::Fill {
                    id,
                    origin: "https://otro.ejemplo.com".to_owned()
                },
                Momento::ahora()
            ),
            GestureDone::Failed(GestureFail::NotFound)
        ));

        // Un subdominio es otro origen: no ve nada.
        assert!(matches!(
            lookup(&mut svc, "https://sub.acceso.ejemplo.com"),
            GestureDone::Choices { open: true, ref choices, .. } if choices.is_empty()
        ));

        // Sin código de dos pasos, pedirlo es un error claro.
        assert!(matches!(
            run(
                &mut svc,
                GestureWork::Totp {
                    id,
                    origin: SITE.to_owned()
                },
                Momento::ahora()
            ),
            GestureDone::Failed(GestureFail::NoTotp)
        ));

        // Contraseña vacía o dirección inválida: no se guarda.
        assert!(matches!(
            run(
                &mut svc,
                save_work(SITE, "x", "", SaveMode::Check),
                Momento::ahora()
            ),
            GestureDone::Failed(GestureFail::Invalid)
        ));
        assert!(matches!(
            run(
                &mut svc,
                save_work("ftp://no.ejemplo.com", "x", "y", SaveMode::Check),
                Momento::ahora()
            ),
            GestureDone::Failed(GestureFail::Invalid)
        ));

        // Bloqueada: nada se descifra.
        svc.lock_now();
        assert!(matches!(
            run(
                &mut svc,
                GestureWork::Fill {
                    id,
                    origin: SITE.to_owned()
                },
                Momento::ahora()
            ),
            GestureDone::Failed(GestureFail::Locked)
        ));
        assert!(matches!(
            lookup(&mut svc, SITE),
            GestureDone::Choices { open: false, .. }
        ));
    }

    fn known<'a>(id: u64, user: &'a str, password: &'a str) -> Known<'a> {
        Known { id, user, password }
    }

    #[test]
    fn a_login_is_new_the_same_or_an_update() {
        let site = [known(1, "ana", "a"), known(2, "luis", "b")];
        assert_eq!(assess_login(&site, "ana", "a"), Verdict::Nothing);
        assert_eq!(assess_login(&site, "ana", "z"), Verdict::Update(1));
        assert_eq!(assess_login(&site, "eva", "a"), Verdict::New);
        assert_eq!(assess_login(&[], "eva", "a"), Verdict::New);
        // Sin usuario en la página: solo se actualiza si hay una única cuenta.
        assert_eq!(assess_login(&site, "", "b"), Verdict::Nothing);
        assert_eq!(assess_login(&site, "", "z"), Verdict::New);
        assert_eq!(assess_login(&site[..1], "", "z"), Verdict::Update(1));
        // «Entra con Google» (sin contraseña) no cuenta como cuenta con contraseña.
        let provider = [known(1, "ana", "")];
        assert_eq!(assess_login(&provider, "ana", "a"), Verdict::New);
        assert_eq!(assess_login(&provider, "", "a"), Verdict::New);
    }

    fn provider_choice(id: u64, user: &str) -> LoginChoice {
        LoginChoice {
            fillable: false,
            provider: Some(Proveedor::Google),
            ..choice(id, user, "Ejemplo", false)
        }
    }

    #[test]
    fn the_field_panel_lists_accounts_and_never_a_password() {
        let choices = [
            choice(4, "ana", "Ejemplo", true),
            choice(9, "", "Solo título", false),
            provider_choice(11, "ana@ejemplo.com"),
        ];
        let (panel, actions) =
            build_field_panel(Door::Open, LoginFieldKind::Password, &choices, &[], false).unwrap();
        assert_eq!(panel.title, "Cuentas de este sitio");
        assert_eq!(panel.rows.len(), 3);
        assert_eq!(
            (panel.rows[0].label.as_str(), panel.rows[0].detail.as_str()),
            ("Ejemplo", "ana")
        );
        assert_eq!(
            actions,
            [Some(FieldAction::Fill(4)), Some(FieldAction::Fill(9)), None]
        );
        assert_eq!(panel.rows[0].command, 1);
        assert!(panel.rows[0].enabled && !panel.rows[2].enabled);
        assert_eq!(
            panel.rows[2].label,
            "Usted entra con Google (ana@ejemplo.com)"
        );
        // En un campo de código solo salen las cuentas con código.
        let (panel, actions) =
            build_field_panel(Door::Open, LoginFieldKind::OneTimeCode, &choices, &[], true)
                .unwrap();
        assert_eq!(panel.rows.len(), 1);
        assert_eq!(actions, [Some(FieldAction::Code(4))]);
        assert_eq!(panel.rows[0].label, "Código de Ejemplo");
        assert_eq!(panel.rows[0].detail, "ana");
        // Un sitio de la red local lo dice.
        let (panel, _) =
            build_field_panel(Door::Open, LoginFieldKind::Password, &choices, &[], true).unwrap();
        assert!(panel.title.contains("sin cifrar"));
    }

    #[test]
    fn the_field_panel_is_empty_or_offers_to_unlock_according_to_the_door() {
        let one = [choice(4, "ana", "Ejemplo", false)];
        for door in [Door::Off, Door::Missing] {
            assert!(build_field_panel(door, LoginFieldKind::Username, &one, &[], false).is_none());
        }
        assert!(build_field_panel(Door::Open, LoginFieldKind::Username, &[], &[], false).is_none());
        assert!(
            build_field_panel(Door::Open, LoginFieldKind::OneTimeCode, &one, &[], false).is_none()
        );
        let (panel, actions) =
            build_field_panel(Door::Locked, LoginFieldKind::Username, &[], &[], false).unwrap();
        assert_eq!(actions, [Some(FieldAction::Unlock)]);
        assert_eq!(panel.rows[0].icon, FieldIcon::Lock);
    }

    #[test]
    fn many_accounts_end_in_a_row_to_the_whole_list() {
        let many: Vec<LoginChoice> = (1..=9)
            .map(|id| choice(id, &format!("usuario{id}"), "Ejemplo", false))
            .collect();
        let (panel, actions) =
            build_field_panel(Door::Open, LoginFieldKind::Username, &many, &[], false).unwrap();
        assert_eq!(panel.rows.len(), MAX_FIELD_ROWS + 1);
        assert_eq!(actions.last(), Some(&Some(FieldAction::More)));
    }

    #[test]
    fn the_key_menu_shows_the_provider_as_a_note() {
        let lines = build_menu(true, &[provider_choice(3, "")]);
        assert_eq!(labels(&lines)[0], "Usted entra con Google");
        assert_eq!(action_at(&lines, 1), None);
        assert!(!labels(&lines).contains(&"Rellenar con"));
    }

    fn assess_work(origin: &str, user: &str, password: &str) -> GestureWork {
        GestureWork::Assess {
            ticket: 7,
            origin: origin.to_owned(),
            user: z(user),
            password: z(password),
        }
    }

    fn verdict_of(svc: &mut ServicioBoveda<AlmacenMemoria>, work: GestureWork) -> Verdict {
        match run(svc, work, Momento::ahora()) {
            GestureDone::Assessed { ticket, verdict } => {
                assert_eq!(ticket, 7);
                verdict
            }
            GestureDone::ProviderAssessed { verdict, .. } => verdict,
            other => panic!("{other:?}"),
        }
    }

    fn door(svc: &mut ServicioBoveda<AlmacenMemoria>, origin: &str) -> (Door, usize) {
        let work = GestureWork::Suggest {
            origin: origin.to_owned(),
            passkey: None,
        };
        match run(svc, work, Momento::ahora()) {
            GestureDone::Suggestions { door, choices, .. } => (door, choices.len()),
            other => panic!("{other:?}"),
        }
    }

    fn engine_passkey(id: &str, user: &str, counter: i64) -> PasskeyKey {
        PasskeyKey {
            id: base64::codificar(id.as_bytes()).to_string(),
            rp_id: "ejemplo.com".to_owned(),
            // Lo mínimo que parece un PKCS#8: una SEQUENCE con un entero.
            key: base64::codificar(&[0x30, 0x03, 0x02, 0x01, 0x00]),
            user_id: base64::codificar(user.as_bytes()).to_string(),
            user: user.to_owned(),
            name: String::new(),
            counter,
        }
    }

    fn want(allow: &[&str]) -> PasskeyWant {
        PasskeyWant {
            rp_id: "ejemplo.com".to_owned(),
            allow: allow
                .iter()
                .map(|id| base64::codificar(id.as_bytes()).to_string())
                .collect(),
        }
    }

    fn step(svc: &mut ServicioBoveda<AlmacenMemoria>, work: GestureWork) -> PasskeyStep {
        match run(svc, work, Momento::ahora()) {
            GestureDone::Passkey { ticket: 5, step } => step,
            other => panic!("{other:?}"),
        }
    }

    fn found(svc: &mut ServicioBoveda<AlmacenMemoria>, allow: &[&str]) -> (Door, Vec<String>) {
        let work = GestureWork::PasskeyFind {
            ticket: 5,
            want: want(allow),
        };
        match step(svc, work) {
            PasskeyStep::Found { door, choices } => {
                (door, choices.into_iter().map(|c| c.name).collect())
            }
            _ => panic!("no buscó"),
        }
    }

    /// Guardar, buscar, entregar y reconocer passkeys con el servicio en memoria.
    #[test]
    fn passkeys_are_saved_found_and_given_one_at_a_time() {
        let save = |svc: &mut ServicioBoveda<AlmacenMemoria>, key| {
            step(svc, GestureWork::PasskeySave { ticket: 5, key })
        };
        let mut svc = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();
        assert_eq!(found(&mut svc, &[]), (Door::Missing, vec![]));
        let failed = save(&mut svc, engine_passkey("uno", "ana", 1));
        assert!(matches!(failed, PasskeyStep::Failed));

        let job = svc.create_job(z(MAESTRA), false).unwrap();
        svc.finish_create(job(), Momento::ahora()).unwrap();
        assert_eq!(found(&mut svc, &[]), (Door::Open, vec![]));
        for key in [
            engine_passkey("uno", "ana", 1),
            engine_passkey("dos", "ana", 0),
            engine_passkey("tres", "", 0),
        ] {
            assert!(matches!(save(&mut svc, key), PasskeyStep::Saved));
        }
        // Una clave que no lo es no se guarda.
        let broken = PasskeyKey {
            key: base64::codificar(b"hola"),
            ..engine_passkey("cuatro", "ana", 0)
        };
        assert!(matches!(save(&mut svc, broken), PasskeyStep::Failed));

        // Sin lista, solo las que el sitio puede reconocer por su cuenta; mirar no es actividad.
        let deadline = svc.deadline();
        let both = vec![
            "ana · llave de acceso 1".to_owned(),
            "ana · llave de acceso 2".to_owned(),
        ];
        assert_eq!(found(&mut svc, &[]), (Door::Open, both));
        assert_eq!(found(&mut svc, &["dos"]).1, ["ana"]);
        assert_eq!(found(&mut svc, &["tres", "nadie"]).1, ["ejemplo.com"]);
        assert!(found(&mut svc, &["nadie"]).1.is_empty());
        assert_eq!(svc.deadline(), deadline);

        // Solo sale la elegida, y solo si sirve para lo que pidió la página.
        let items = svc
            .for_origin("https://ejemplo.com", Momento::ahora())
            .unwrap();
        let id_of = |id: &str| {
            items
                .iter()
                .find(|(_, c)| c.passkey.as_ref().unwrap().id() == id.as_bytes())
                .unwrap()
                .0
        };
        let take = |svc: &mut ServicioBoveda<AlmacenMemoria>, item, allow: &[&str]| {
            let work = GestureWork::PasskeyTake {
                ticket: 5,
                item,
                want: want(allow),
            };
            step(svc, work)
        };
        match take(&mut svc, id_of("uno"), &["uno"]) {
            PasskeyStep::Take(key) => {
                assert_eq!(key.id, engine_passkey("uno", "ana", 1).id);
                // La creó un contador que no era cero: sigue creciendo.
                assert!(key.counter > 1_600_000_000);
            }
            _ => panic!("no la entregó"),
        }
        match take(&mut svc, id_of("dos"), &[]) {
            PasskeyStep::Take(key) => assert_eq!(key.counter, -1),
            _ => panic!("no la entregó"),
        }
        for (item, allow) in [
            (id_of("dos"), vec!["uno"]),
            (id_of("tres"), vec![]),
            (9_999, vec![]),
        ] {
            assert!(matches!(take(&mut svc, item, &allow), PasskeyStep::Failed));
        }
        let other = GestureWork::PasskeyTake {
            ticket: 5,
            item: id_of("uno"),
            want: PasskeyWant {
                rp_id: "otro.com".to_owned(),
                allow: Vec::new(),
            },
        };
        assert!(matches!(step(&mut svc, other), PasskeyStep::Failed));
        let known = GestureWork::PasskeyKnown {
            ticket: 5,
            rp_id: "ejemplo.com".to_owned(),
        };
        match step(&mut svc, known) {
            PasskeyStep::Known(ids) => {
                assert_eq!(ids.len(), 3);
                assert!(ids.contains(&engine_passkey("dos", "", 0).id));
            }
            _ => panic!("no las dio"),
        }

        // El panel las ofrece solo si la página espera una, también en un subdominio del sitio.
        for (passkey, expected) in [(None, 0), (Some(want(&[])), 2)] {
            let work = GestureWork::Suggest {
                origin: "https://acceso.ejemplo.com".to_owned(),
                passkey,
            };
            match run(&mut svc, work, Momento::ahora()) {
                GestureDone::Suggestions { passkeys, .. } => assert_eq!(passkeys.len(), expected),
                other => panic!("{other:?}"),
            }
        }
        // Una passkey no estorba al guardar la contraseña del mismo usuario.
        let work = GestureWork::Save {
            origin: "https://ejemplo.com".to_owned(),
            user: "ana".to_owned(),
            password: z("clave"),
            mode: SaveMode::Check,
        };
        assert!(matches!(
            run(&mut svc, work, Momento::ahora()),
            GestureDone::Saved { replaced: false }
        ));

        svc.lock_now();
        assert_eq!(found(&mut svc, &[]), (Door::Locked, vec![]));
        assert!(matches!(
            take(&mut svc, id_of("uno"), &[]),
            PasskeyStep::Failed
        ));
    }

    #[test]
    fn what_a_page_waits_for_is_answered_even_if_the_vault_locks() {
        let done = |step| GestureDone::Passkey { ticket: 5, step };
        let after = |step| match done(step).after_lock() {
            GestureDone::Passkey { ticket: 5, step } => step,
            other => panic!("{other:?}"),
        };
        let taken = PasskeyStep::Take(engine_passkey("uno", "ana", 0));
        assert!(matches!(after(taken), PasskeyStep::Failed));
        assert!(matches!(after(PasskeyStep::Saved), PasskeyStep::Saved));
        assert!(matches!(
            GestureDone::Unlocked.after_lock(),
            GestureDone::Failed(GestureFail::Locked)
        ));
        let work = GestureWork::PasskeyKnown {
            ticket: 5,
            rp_id: String::new(),
        };
        assert!(matches!(
            quiet_outcome(&work),
            Some(GestureDone::Passkey {
                ticket: 5,
                step: PasskeyStep::Failed
            })
        ));
    }

    #[test]
    fn passkeys_show_up_in_the_panel_and_as_a_note_in_the_menu() {
        let passkeys = [PasskeyChoice {
            id: 8,
            name: "ana".to_owned(),
        }];
        let one = [choice(4, "ana", "Ejemplo", false)];
        let panel = |kind| build_field_panel(Door::Open, kind, &one, &passkeys, false);
        let (shown, actions) = panel(LoginFieldKind::Username).unwrap();
        assert_eq!(
            actions,
            [Some(FieldAction::Passkey(8)), Some(FieldAction::Fill(4))]
        );
        assert_eq!(shown.rows[0].detail, "Llave de acceso");
        assert!(panel(LoginFieldKind::OneTimeCode).is_none());

        let note = LoginChoice {
            fillable: false,
            passkey: true,
            ..choice(8, "ana", "Ejemplo", false)
        };
        let lines = build_menu(true, &[note]);
        assert_eq!(
            labels(&lines)[0],
            "Llave de acceso de ana: se usa cuando el sitio la pide"
        );
        assert_eq!(action_at(&lines, 1), None);
        let menu = passkey_menu("a.test", &passkeys);
        assert!(matches!(&menu[1], KeyMenuEntry::Header(host) if host == "a.test"));
        assert!(matches!(&menu[2], KeyMenuEntry::Item { command: 1, .. }));
        let long = format!("{}.malo.test", "x".repeat(60));
        assert!(host_tail(&long).starts_with('…') && host_tail(&long).ends_with(".malo.test"));
        assert!(matches!(
            menu.last(),
            Some(KeyMenuEntry::Item {
                command: PASSKEY_WINDOWS,
                ..
            })
        ));
    }

    /// El ciclo del aviso de guardar con el servicio en memoria (una derivación real al crear y
    /// otra por cada desbloqueo).
    #[test]
    fn the_login_prompt_flow_with_an_in_memory_store() {
        const SITE: &str = "https://acceso.ejemplo.com";
        let mut svc = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();
        // Sin bóveda: nada que ofrecer ni que sugerir.
        assert_eq!(
            verdict_of(&mut svc, assess_work(SITE, "ana", "uno")),
            Verdict::Nothing
        );
        assert_eq!(door(&mut svc, SITE), (Door::Missing, 0));

        let job = svc.create_job(z(MAESTRA), false).unwrap();
        svc.finish_create(job(), Momento::ahora()).unwrap();
        let deadline = svc.deadline();

        // Abierta: cuenta nueva, se guarda y deja de ofrecerse.
        assert_eq!(
            verdict_of(&mut svc, assess_work(SITE, "ana", "uno")),
            Verdict::New
        );
        assert_eq!(door(&mut svc, SITE), (Door::Open, 0));
        assert_eq!(svc.deadline(), deadline, "mirar no cuenta como actividad");
        let saved = run(
            &mut svc,
            GestureWork::SavePrompted {
                origin: SITE.to_owned(),
                user: z("ana"),
                password: z("uno"),
                update: None,
            },
            Momento::ahora(),
        );
        assert!(matches!(saved, GestureDone::PromptSaved));
        assert_eq!(
            verdict_of(&mut svc, assess_work(SITE, "ana", "uno")),
            Verdict::Nothing
        );
        assert_eq!(door(&mut svc, SITE), (Door::Open, 1));

        // Otra contraseña: se ofrece actualizar, y actualizar no toca lo demás.
        let Verdict::Update(id) = verdict_of(&mut svc, assess_work(SITE, "ana", "dos")) else {
            panic!("debía ofrecer actualizar");
        };
        let update = |user: &str, origin: &str| GestureWork::SavePrompted {
            origin: origin.to_owned(),
            user: z(user),
            password: z("dos"),
            update: Some(id),
        };
        // De otro usuario o de otro sitio no cambia nada.
        for work in [
            update("luis", SITE),
            update("ana", "https://otro.ejemplo.com"),
        ] {
            assert!(matches!(
                run(&mut svc, work, Momento::ahora()),
                GestureDone::Failed(GestureFail::NotFound)
            ));
        }
        assert!(matches!(
            run(&mut svc, update("ana", SITE), Momento::ahora()),
            GestureDone::PromptSaved
        ));
        let c = svc.get(id, Momento::ahora()).unwrap();
        assert_eq!(c.contrasena.as_str(), "dos");
        assert_eq!(c.usuario.as_str(), "ana");

        // «Entra con Google»: se ofrece una vez y no guarda contraseña.
        let provider = || GestureWork::AssessProvider {
            ticket: 7,
            origin: SITE.to_owned(),
            provider: Proveedor::Google,
        };
        assert_eq!(verdict_of(&mut svc, provider()), Verdict::New);
        assert!(matches!(
            run(
                &mut svc,
                GestureWork::SaveProvider {
                    origin: SITE.to_owned(),
                    provider: Proveedor::Google
                },
                Momento::ahora()
            ),
            GestureDone::PromptSaved
        ));
        assert_eq!(verdict_of(&mut svc, provider()), Verdict::Nothing);
        let found = svc.for_origin(SITE, Momento::ahora()).unwrap();
        let (provider_id, item) = found
            .iter()
            .find(|(_, c)| c.proveedor == Some(Proveedor::Google))
            .unwrap();
        assert!(item.contrasena.is_empty());
        // Y no se rellena.
        assert!(matches!(
            run(
                &mut svc,
                GestureWork::Fill {
                    id: *provider_id,
                    origin: SITE.to_owned()
                },
                Momento::ahora()
            ),
            GestureDone::Failed(GestureFail::NotFound)
        ));

        // «Nunca en este sitio».
        let other = "https://nunca.ejemplo.com";
        assert!(matches!(
            run(
                &mut svc,
                GestureWork::Never {
                    origin: other.to_owned()
                },
                Momento::ahora()
            ),
            GestureDone::NeverSaved
        ));
        assert_eq!(
            verdict_of(&mut svc, assess_work(other, "ana", "x")),
            Verdict::Nothing
        );
        // Una dirección que no es http(s) no ofrece ni avisa.
        assert_eq!(
            verdict_of(&mut svc, assess_work("ftp://x", "ana", "x")),
            Verdict::Nothing
        );
        assert_eq!(door(&mut svc, "ftp://x"), (Door::Off, 0));

        // Bloqueada: se ofrece guardar (se decide al abrir) y sugerir pide desbloquear.
        svc.lock_now();
        assert_eq!(
            verdict_of(&mut svc, assess_work(SITE, "ana", "dos")),
            Verdict::Locked
        );
        assert_eq!(door(&mut svc, SITE), (Door::Locked, 0));
        let unlock = |svc: &mut ServicioBoveda<AlmacenMemoria>, master: &str| {
            run(
                svc,
                GestureWork::Unlock {
                    key: UnlockKey::Master(z(master)),
                },
                Momento::ahora(),
            )
        };
        assert!(matches!(
            unlock(&mut svc, "esta clave no es la correcta"),
            GestureDone::UnlockRefused(UnlockRefusal::WrongKey)
        ));
        assert!(matches!(unlock(&mut svc, MAESTRA), GestureDone::Unlocked));
        assert_eq!(svc.estado(), Estado::Abierta);
        assert!(matches!(unlock(&mut svc, MAESTRA), GestureDone::Unlocked));

        // Apagados los avisos, ni se ofrece ni se sugiere.
        svc.set_avisos(crate::vault_service::Avisos {
            ofrecer: false,
            sugerir: false,
            passkeys: true,
        })
        .unwrap();
        assert_eq!(
            verdict_of(&mut svc, assess_work(SITE, "nueva", "x")),
            Verdict::Nothing
        );
        assert_eq!(door(&mut svc, SITE), (Door::Off, 0));
    }

    #[test]
    fn debug_never_shows_contents() {
        let done = GestureDone::Fill {
            origin: "https://a.example".to_owned(),
            user: z("ana"),
            password: z("clave-secreta"),
        };
        let shown = format!("{done:?} {:?}", choice(1, "ana", "Correo", true));
        assert!(!shown.contains("clave-secreta"));
        assert!(!shown.contains("ana"));
        assert!(!shown.contains("Correo"));
    }
}

//! Servicio de la bóveda de contraseñas (Etapa 8, tarea G3). Diseño: `docs/contrasenas.md`.
//!
//! Lógica pura y probada, sin ventana, sin hilos y sin reloj propio. Une `tn-vault` (criptografía)
//! con `tn-store` (bytes opacos en SQLite) y lleva el estado: sin bóveda, bloqueada, desbloqueando,
//! abierta.
//!
//! - Lo lento (argon2id, 64 MiB) nunca corre en el hilo que llama: cada pedido lento devuelve un
//!   [`Trabajo`] autocontenido y `Send` que la sesión principal corre en un hilo de un disparo, y
//!   su resultado vuelve por el método `finish_*` que corresponde.
//! - Sin temporizadores: el bloqueo por inactividad se calcula con [`ServicioBoveda::deadline`] y
//!   [`ServicioBoveda::on_tick`]; quien cablea decide cuándo despertar.
//! - Reloj recibido como [`Momento`] (instante monótono para plazos y espera, y hora de pared solo
//!   para las fechas que se guardan).
//! - Los registros solo llevan el hecho y el motivo; nunca direcciones, usuarios ni claves.

#[cfg(test)]
use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tn_store::{RotatedItem, Store, VaultItem, VaultMeta};
use tn_vault::kdf::SAL_LEN;
use tn_vault::{
    AtajoPin, Boveda, Cabecera, ClaveRecuperacion, Credencial, ElementoCifrado, ElementoRotado,
    ErrorBoveda, ParametrosKdf, Proveedor, Rotacion, SecretoBytes, origen_normalizado,
};
use zeroize::Zeroizing;

/// Largo del índice ciego de origen.
const ETIQUETA_LEN: usize = tn_vault::ETIQUETA_ORIGEN_LEN;
/// Plazo de inactividad por omisión, en minutos.
pub const INACTIVIDAD_OMISION_MIN: u32 = 5;
/// Rango permitido del plazo de inactividad, en minutos.
pub const INACTIVIDAD_RANGO_MIN: std::ops::RangeInclusive<u32> = 1..=60;
/// Cuánto vale una reautenticación antes de usarse.
pub const REAUTH_VIGENCIA: Duration = Duration::from_secs(60);
/// Fallos seguidos que no esperan (mismo criterio que `tn_profiles::password::Lockout`).
const INTENTOS_LIBRES: u32 = 3;
/// Espera máxima tras muchos fallos.
const ESPERA_MAXIMA: Duration = Duration::from_secs(60);
/// Ajuste (tabla `settings`) con los fallos seguidos y la hora del último: sobrevive al reinicio
/// y lo comparten todas las ventanas de la persona. Formato `fallos;milisegundos`.
const AJUSTE_INTENTOS: &str = "boveda.intentos";
/// Ajuste con el plazo de inactividad elegido, en minutos.
const AJUSTE_PLAZO: &str = "boveda.plazo_min";
/// Ofrecer guardar al iniciar sesión, sugerir cuentas en los campos y usar las passkeys en las
/// páginas: «0» lo apaga.
const AJUSTE_OFRECER: &str = "boveda.ofrecer";
const AJUSTE_SUGERIR: &str = "boveda.sugerir";
const AJUSTE_PASSKEYS: &str = "boveda.passkeys";
/// Sitios donde no se ofrece guardar: sus etiquetas ciegas (HMAC del origen) en hexadecimal,
/// separadas por comas. Sin la bóveda abierta no dicen qué sitios son; al rotar la clave interna
/// dejan de coincidir y la lista empieza de nuevo.
const AJUSTE_NUNCA: &str = "boveda.nunca";
/// PIN de la persona, sellado con la clave interna de la bóveda, en hexadecimal. Sin haber abierto
/// antes con la clave maestra no se puede probar nada contra él.
const AJUSTE_PIN: &str = "boveda.pin";
/// PIN equivocados seguidos antes de olvidar el atajo y volver a pedir la clave maestra.
pub const PIN_INTENTOS: u32 = 5;
/// Tope de esa lista: al pasarlo sale el más antiguo.
const MAX_NUNCA: usize = 500;

/// Trabajo lento autocontenido: se corre en un hilo de un disparo, sin tocar el servicio.
pub type Trabajo<T> = Box<dyn FnOnce() -> T + Send + 'static>;

/// Hora del pedido: instante monótono (plazos, espera) y milisegundos desde 1970 (fechas guardadas).
#[derive(Debug, Clone, Copy)]
pub struct Momento {
    pub instante: Instant,
    pub unix_ms: i64,
}

impl Momento {
    /// Lee el reloj. Solo lo llama quien cablea el servicio; la lógica de aquí nunca lo hace.
    pub fn ahora() -> Self {
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        Self {
            instante: Instant::now(),
            unix_ms,
        }
    }

    /// Un momento posterior (para las pruebas).
    #[cfg(test)]
    pub fn mas(&self, d: Duration) -> Self {
        Self {
            instante: self.instante + d,
            unix_ms: self
                .unix_ms
                .saturating_add(i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
        }
    }
}

/// Estado visible de la bóveda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    SinBoveda,
    Bloqueada,
    /// Hay una derivación de crear o desbloquear en curso.
    Desbloqueando,
    Abierta,
}

/// Por qué se bloqueó (solo se registra el motivo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotivoBloqueo {
    Manual,
    Inactividad,
    SesionDeWindows,
    PersonaCerrada,
    /// Cierre completo: aunque haya PIN, la próxima vez se pide la clave maestra.
    Cierre,
    /// Otra ventana de la misma persona cambió la clave o borró la bóveda.
    OtraVentana,
}

impl fmt::Display for MotivoBloqueo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Manual => "manual",
            Self::Inactividad => "inactividad",
            Self::SesionDeWindows => "sesión de Windows bloqueada",
            Self::PersonaCerrada => "persona cerrada",
            Self::Cierre => "cierre completo",
            Self::OtraVentana => "cambio hecho en otra ventana",
        })
    }
}

impl MotivoBloqueo {
    /// ¿La bóveda queda en pausa, lista para volver con el PIN? Si no, se cierra del todo.
    fn es_pausa(self) -> bool {
        matches!(
            self,
            Self::Manual | Self::Inactividad | Self::SesionDeWindows
        )
    }
}

/// Qué se sabe del PIN.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EstadoPin {
    /// La persona puso un PIN.
    pub puesto: bool,
    /// Se puede usar ahora (ya se abrió con la clave maestra desde que arrancó el programa).
    pub listo: bool,
}

/// Con qué se reautentica la persona.
pub enum ClaveReauth {
    Maestra(Zeroizing<String>),
    Pin(Zeroizing<String>),
}

/// Avisos del gestor que la persona puede apagar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Avisos {
    /// Ofrecer guardar al iniciar sesión.
    pub ofrecer: bool,
    /// Sugerir cuentas al hacer clic en un campo de acceso.
    pub sugerir: bool,
    /// Usar y guardar passkeys cuando una página las pide.
    pub passkeys: bool,
}

/// Errores del servicio. Ninguno lleva datos de la bóveda; los de almacenamiento son opacos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorServicio {
    /// Todavía no hay bóveda.
    SinBoveda,
    /// Ya existe una bóveda.
    YaExiste,
    /// La bóveda está bloqueada (o venció la inactividad).
    Bloqueada,
    /// Ya está abierta.
    YaAbierta,
    /// Hay otra derivación en curso.
    Ocupado,
    /// Demasiados fallos seguidos: falta este tiempo para intentar otra vez.
    Espera(Duration),
    /// No hay un trabajo de ese tipo esperando resultado.
    SinTrabajo,
    /// El resultado llegó después de bloquear: se descartó.
    Cancelado,
    /// El elemento no existe.
    NoEncontrado,
    /// El origen no se puede normalizar a `https://host` (o `http` de localhost).
    OrigenInvalido,
    /// Plazo de inactividad fuera de 1 a 60 minutos.
    PlazoInvalido,
    /// La reautenticación falta, venció o ya se usó.
    ReautenticacionInvalida,
    /// El PIN no es ese: quedan estos intentos antes de pedir la clave maestra.
    PinIncorrecto(u32),
    /// No hay PIN que usar ahora: se pide la clave maestra.
    PinNoDisponible,
    /// Falla de la base de datos (sin detalle).
    Almacen,
    /// Falla del núcleo criptográfico.
    Boveda(ErrorBoveda),
}

impl fmt::Display for ErrorServicio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SinBoveda => write!(f, "Todavía no hay una bóveda."),
            Self::YaExiste => write!(f, "Ya existe una bóveda."),
            Self::Bloqueada => write!(f, "La bóveda está cerrada."),
            Self::YaAbierta => write!(f, "La bóveda ya está abierta."),
            Self::Ocupado => write!(f, "Hay otra operación de la bóveda en curso."),
            Self::Espera(d) => write!(
                f,
                "Espere {} s antes de intentar de nuevo.",
                d.as_secs() + 1
            ),
            Self::SinTrabajo => write!(f, "No hay una operación esperando resultado."),
            Self::Cancelado => write!(f, "La operación se canceló al cerrar la bóveda."),
            Self::NoEncontrado => write!(f, "El elemento no existe."),
            Self::OrigenInvalido => write!(f, "La dirección del sitio no es válida."),
            Self::PlazoInvalido => write!(f, "El plazo debe estar entre 1 y 60 minutos."),
            Self::ReautenticacionInvalida => {
                write!(f, "Vuelva a escribir la clave maestra para continuar.")
            }
            Self::PinIncorrecto(n) => write!(f, "El PIN no es correcto. Quedan {n} intentos."),
            Self::PinNoDisponible => write!(f, "Escriba su clave maestra."),
            Self::Almacen => write!(f, "No se pudo leer o guardar la bóveda."),
            Self::Boveda(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ErrorServicio {}

impl From<ErrorBoveda> for ErrorServicio {
    fn from(e: ErrorBoveda) -> Self {
        Self::Boveda(e)
    }
}

pub type Resultado<T> = Result<T, ErrorServicio>;

// ---------------------------------------------------------------------------------------------
// Almacenamiento
// ---------------------------------------------------------------------------------------------

/// Lo mínimo que el servicio necesita de la base. Solo bytes opacos y fechas; los ids son los que
/// usa `tn-vault` para atar el cifrado al elemento.
pub trait VaultStorage {
    /// Cabecera guardada, si ya hay bóveda.
    fn header(&self) -> Resultado<Option<Cabecera>>;
    /// Guarda la cabecera (conserva la fecha de creación si ya existía).
    fn save_header(&mut self, cabecera: &Cabecera, now_ms: i64) -> Resultado<()>;
    /// Guarda `nueva` solo si la cabecera guardada sigue siendo `esperada` (otra ventana pudo
    /// cambiarla). `false` si cambió o ya no existe; en ese caso no escribe nada.
    fn save_header_if(
        &mut self,
        esperada: &Cabecera,
        nueva: &Cabecera,
        now_ms: i64,
    ) -> Resultado<bool>;
    /// Rotación de la VK en una sola operación: cabecera nueva y, de cada elemento de `cambios`,
    /// la IK envuelta y el índice de origen. Solo vale si la cabecera sigue siendo `esperada`,
    /// cada IK sigue como se leyó y hay `total` elementos. `false` si algo cambió.
    fn rotate(
        &mut self,
        esperada: &Cabecera,
        nueva: &Cabecera,
        cambios: &[ElementoRotado],
        total: usize,
        now_ms: i64,
    ) -> Resultado<bool>;
    /// Reserva un id y guarda lo que `seal(id)` devuelva; si `seal` falla no queda nada.
    fn create_item(
        &mut self,
        now_ms: i64,
        seal: &mut dyn FnMut(u64) -> Result<(ElementoCifrado, [u8; ETIQUETA_LEN]), ErrorBoveda>,
    ) -> Resultado<u64>;
    /// Reemplaza un elemento. `false` si el id no existe.
    fn update_item(
        &mut self,
        id: u64,
        elemento: &ElementoCifrado,
        etiqueta: &[u8; ETIQUETA_LEN],
        now_ms: i64,
    ) -> Resultado<bool>;
    fn item(&self, id: u64) -> Resultado<Option<ElementoCifrado>>;
    /// Los elementos de largo válido y cuántas filas dañadas se saltaron.
    fn items(&self) -> Resultado<(Vec<(u64, ElementoCifrado)>, usize)>;
    // Lo usa `for_origin`, que es del rellenado de formularios (tarea G8c).
    #[allow(dead_code)]
    fn items_by_tag(
        &self,
        etiqueta: &[u8; ETIQUETA_LEN],
    ) -> Resultado<(Vec<(u64, ElementoCifrado)>, usize)>;
    fn delete_item(&mut self, id: u64) -> Resultado<bool>;
    /// Borra cabecera y elementos.
    fn delete_all(&mut self) -> Resultado<()>;
    /// Ajuste de la persona guardado junto a la bóveda (tabla `settings`, sin esquema nuevo).
    fn setting(&self, clave: &str) -> Resultado<Option<String>>;
    fn set_setting(&mut self, clave: &str, valor: &str) -> Resultado<()>;
}

fn almacen_err<E>(_: E) -> ErrorServicio {
    // Sin detalle a propósito: un error de SQLite puede nombrar tablas o filas.
    log::warn!("boveda: fallo de almacenamiento");
    ErrorServicio::Almacen
}

fn cabecera_a_meta(c: &Cabecera, created_at: i64, changed_at: i64) -> VaultMeta {
    VaultMeta {
        format: c.formato,
        kdf_salt: c.sal.to_vec(),
        kdf_m_kib: c.kdf.m_kib,
        kdf_t: c.kdf.t,
        kdf_p: c.kdf.p,
        wrapped_vk: c.vk_envuelta.clone(),
        recovery_wrapped_vk: c.vk_recuperacion.clone(),
        created_at,
        master_changed_at: changed_at,
    }
}

fn meta_a_cabecera(m: VaultMeta) -> Resultado<Cabecera> {
    let sal: [u8; SAL_LEN] = m.kdf_salt.as_slice().try_into().map_err(almacen_err)?;
    Ok(Cabecera {
        formato: m.format,
        sal,
        kdf: ParametrosKdf {
            m_kib: m.kdf_m_kib,
            t: m.kdf_t,
            p: m.kdf_p,
        },
        vk_envuelta: m.wrapped_vk,
        vk_recuperacion: m.recovery_wrapped_vk,
    })
}

fn item_a_par(i: VaultItem) -> Resultado<(u64, ElementoCifrado)> {
    Ok((
        u64::try_from(i.id).map_err(almacen_err)?,
        ElementoCifrado {
            ik_envuelta: i.wrapped_ik,
            datos: i.data,
        },
    ))
}

fn id_i64(id: u64) -> Resultado<i64> {
    i64::try_from(id).map_err(almacen_err)
}

impl VaultStorage for Store {
    fn header(&self) -> Resultado<Option<Cabecera>> {
        self.vault_meta()
            .map_err(almacen_err)?
            .map(meta_a_cabecera)
            .transpose()
    }

    fn save_header(&mut self, cabecera: &Cabecera, now_ms: i64) -> Resultado<()> {
        let creada = self
            .vault_meta()
            .map_err(almacen_err)?
            .map_or(now_ms, |m| m.created_at);
        self.save_vault_meta(&cabecera_a_meta(cabecera, creada, now_ms))
            .map_err(almacen_err)
    }

    fn save_header_if(
        &mut self,
        esperada: &Cabecera,
        nueva: &Cabecera,
        now_ms: i64,
    ) -> Resultado<bool> {
        let Some(actual) = self.vault_meta().map_err(almacen_err)? else {
            return Ok(false);
        };
        self.save_vault_meta_if(
            &cabecera_a_meta(esperada, actual.created_at, actual.master_changed_at),
            &cabecera_a_meta(nueva, actual.created_at, now_ms),
        )
        .map_err(almacen_err)
    }

    fn rotate(
        &mut self,
        esperada: &Cabecera,
        nueva: &Cabecera,
        cambios: &[ElementoRotado],
        total: usize,
        now_ms: i64,
    ) -> Resultado<bool> {
        let Some(actual) = self.vault_meta().map_err(almacen_err)? else {
            return Ok(false);
        };
        let cambios = cambios
            .iter()
            .map(|c| {
                Ok(RotatedItem {
                    id: id_i64(c.id)?,
                    old_wrapped_ik: c.ik_envuelta_anterior.clone(),
                    new_wrapped_ik: c.ik_envuelta.clone(),
                    new_origin_tag: c.etiqueta.to_vec(),
                })
            })
            .collect::<Resultado<Vec<_>>>()?;
        self.rotate_vault(
            &cabecera_a_meta(esperada, actual.created_at, actual.master_changed_at),
            &cabecera_a_meta(nueva, actual.created_at, now_ms),
            &cambios,
            total,
        )
        .map_err(almacen_err)
    }

    fn create_item(
        &mut self,
        now_ms: i64,
        seal: &mut dyn FnMut(u64) -> Result<(ElementoCifrado, [u8; ETIQUETA_LEN]), ErrorBoveda>,
    ) -> Resultado<u64> {
        let dentro = self
            .create_vault_item(now_ms, |id| {
                let id = u64::try_from(id).map_err(|_| ErrorBoveda::Interno)?;
                seal(id).map(|(e, t)| (e.ik_envuelta, e.datos, t.to_vec()))
            })
            .map_err(almacen_err)?;
        let id = dentro?;
        u64::try_from(id).map_err(almacen_err)
    }

    fn update_item(
        &mut self,
        id: u64,
        elemento: &ElementoCifrado,
        etiqueta: &[u8; ETIQUETA_LEN],
        now_ms: i64,
    ) -> Resultado<bool> {
        self.update_vault_item(
            id_i64(id)?,
            &elemento.ik_envuelta,
            &elemento.datos,
            etiqueta,
            now_ms,
        )
        .map_err(almacen_err)
    }

    fn item(&self, id: u64) -> Resultado<Option<ElementoCifrado>> {
        let item = self.vault_item(id_i64(id)?).map_err(almacen_err)?;
        Ok(item.map(|i| ElementoCifrado {
            ik_envuelta: i.wrapped_ik,
            datos: i.data,
        }))
    }

    fn items(&self) -> Resultado<(Vec<(u64, ElementoCifrado)>, usize)> {
        let (items, saltadas) = self.vault_items().map_err(almacen_err)?;
        Ok((
            items
                .into_iter()
                .map(item_a_par)
                .collect::<Resultado<Vec<_>>>()?,
            saltadas,
        ))
    }

    fn items_by_tag(
        &self,
        etiqueta: &[u8; ETIQUETA_LEN],
    ) -> Resultado<(Vec<(u64, ElementoCifrado)>, usize)> {
        let (items, saltadas) = self.vault_items_by_tag(etiqueta).map_err(almacen_err)?;
        Ok((
            items
                .into_iter()
                .map(item_a_par)
                .collect::<Resultado<Vec<_>>>()?,
            saltadas,
        ))
    }

    fn delete_item(&mut self, id: u64) -> Resultado<bool> {
        self.delete_vault_item(id_i64(id)?).map_err(almacen_err)
    }

    fn delete_all(&mut self) -> Resultado<()> {
        self.delete_vault().map_err(almacen_err)
    }

    fn setting(&self, clave: &str) -> Resultado<Option<String>> {
        Store::setting(self, clave).map_err(almacen_err)
    }

    fn set_setting(&mut self, clave: &str, valor: &str) -> Resultado<()> {
        Store::set_setting(self, clave, valor).map_err(almacen_err)
    }
}

/// Almacenamiento en memoria, para las pruebas del servicio sin base de datos.
#[cfg(test)]
#[derive(Default)]
pub struct AlmacenMemoria {
    cabecera: Option<Cabecera>,
    elementos: BTreeMap<u64, (ElementoCifrado, [u8; ETIQUETA_LEN])>,
    siguiente: u64,
    ajustes: BTreeMap<String, String>,
}

#[cfg(test)]
impl VaultStorage for AlmacenMemoria {
    fn header(&self) -> Resultado<Option<Cabecera>> {
        Ok(self.cabecera.clone())
    }

    fn save_header(&mut self, cabecera: &Cabecera, _now_ms: i64) -> Resultado<()> {
        self.cabecera = Some(cabecera.clone());
        Ok(())
    }

    fn save_header_if(
        &mut self,
        esperada: &Cabecera,
        nueva: &Cabecera,
        _now_ms: i64,
    ) -> Resultado<bool> {
        if self.cabecera.as_ref() != Some(esperada) {
            return Ok(false);
        }
        self.cabecera = Some(nueva.clone());
        Ok(true)
    }

    fn rotate(
        &mut self,
        esperada: &Cabecera,
        nueva: &Cabecera,
        cambios: &[ElementoRotado],
        total: usize,
        _now_ms: i64,
    ) -> Resultado<bool> {
        if self.cabecera.as_ref() != Some(esperada) || self.elementos.len() != total {
            return Ok(false);
        }
        let coincide = cambios.iter().all(|c| {
            self.elementos
                .get(&c.id)
                .is_some_and(|(e, _)| e.ik_envuelta == c.ik_envuelta_anterior)
        });
        if !coincide {
            return Ok(false);
        }
        for c in cambios {
            if let Some((e, t)) = self.elementos.get_mut(&c.id) {
                e.ik_envuelta = c.ik_envuelta.clone();
                *t = c.etiqueta;
            }
        }
        self.cabecera = Some(nueva.clone());
        Ok(true)
    }

    fn create_item(
        &mut self,
        _now_ms: i64,
        seal: &mut dyn FnMut(u64) -> Result<(ElementoCifrado, [u8; ETIQUETA_LEN]), ErrorBoveda>,
    ) -> Resultado<u64> {
        // Los ids nunca se reutilizan, como en SQLite con AUTOINCREMENT.
        let id = self.siguiente + 1;
        let par = seal(id)?;
        self.siguiente = id;
        self.elementos.insert(id, par);
        Ok(id)
    }

    fn update_item(
        &mut self,
        id: u64,
        elemento: &ElementoCifrado,
        etiqueta: &[u8; ETIQUETA_LEN],
        _now_ms: i64,
    ) -> Resultado<bool> {
        Ok(match self.elementos.get_mut(&id) {
            Some(slot) => {
                *slot = (elemento.clone(), *etiqueta);
                true
            }
            None => false,
        })
    }

    fn item(&self, id: u64) -> Resultado<Option<ElementoCifrado>> {
        Ok(self.elementos.get(&id).map(|(e, _)| e.clone()))
    }

    fn items(&self) -> Resultado<(Vec<(u64, ElementoCifrado)>, usize)> {
        Ok((
            self.elementos
                .iter()
                .map(|(id, (e, _))| (*id, e.clone()))
                .collect(),
            0,
        ))
    }

    fn items_by_tag(
        &self,
        etiqueta: &[u8; ETIQUETA_LEN],
    ) -> Resultado<(Vec<(u64, ElementoCifrado)>, usize)> {
        Ok((
            self.elementos
                .iter()
                .filter(|(_, (_, t))| t == etiqueta)
                .map(|(id, (e, _))| (*id, e.clone()))
                .collect(),
            0,
        ))
    }

    fn delete_item(&mut self, id: u64) -> Resultado<bool> {
        Ok(self.elementos.remove(&id).is_some())
    }

    fn delete_all(&mut self) -> Resultado<()> {
        self.cabecera = None;
        self.elementos.clear();
        Ok(())
    }

    fn setting(&self, clave: &str) -> Resultado<Option<String>> {
        Ok(self.ajustes.get(clave).cloned())
    }

    fn set_setting(&mut self, clave: &str, valor: &str) -> Resultado<()> {
        self.ajustes.insert(clave.to_owned(), valor.to_owned());
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Servicio
// ---------------------------------------------------------------------------------------------

/// El PIN sellado con la clave interna: lo que se guarda.
pub type SecretoSellado = Vec<u8>;

/// Resultado de crear: la bóveda abierta y, si se pidió, la hoja de recuperación (se muestra una
/// sola vez).
pub type CreacionBoveda = (Boveda, Cabecera, Option<ClaveRecuperacion>);

/// Lo que produce el trabajo de cambiar la clave maestra.
pub enum CambioMaestra {
    /// Solo la clave maestra: la VK y los elementos quedan igual.
    Solo(Cabecera),
    /// También se rotó la VK: IK vueltas a envolver e índice recalculado.
    Rotado(Rotacion),
}

/// Resumen de un elemento para la lista de la página: sin contraseña, notas ni segundo factor.
#[derive(Clone, PartialEq, Eq)]
pub struct Resumen {
    pub id: u64,
    pub titulo: Zeroizing<String>,
    pub usuario: Zeroizing<String>,
    pub origen: Zeroizing<String>,
    /// Con qué proveedor se entra, si el elemento lo dice.
    pub proveedor: Option<Proveedor>,
    /// Identificador de su passkey, si tiene.
    pub passkey: Option<Vec<u8>>,
}

impl fmt::Debug for Resumen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resumen").field("id", &self.id).finish()
    }
}

/// Lista de resúmenes y cuántos elementos no se pudieron leer (dañados o de otro formato).
#[derive(Debug, Default)]
pub struct Listado {
    pub elementos: Vec<Resumen>,
    pub ilegibles: usize,
}

/// Prueba de reautenticación de un solo uso. No se copia ni se puede fabricar fuera del servicio.
#[derive(Debug)]
pub struct TokenReauth {
    id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operacion {
    Crear,
    Desbloquear,
    CambiarMaestra,
    Reautenticar,
    ReautenticarPin,
    DesbloquearPin,
    PonerPin,
}

pub struct ServicioBoveda<S: VaultStorage> {
    /// Avisos encendidos, tal como están guardados.
    avisos: Avisos,
    almacen: S,
    estado: Estado,
    boveda: Option<Boveda>,
    cabecera: Option<Cabecera>,
    en_curso: Option<Operacion>,
    /// Se bloqueó mientras había un trabajo corriendo: su resultado se descarta.
    descartar: bool,
    fallos: u32,
    ultimo_fallo: Option<Instant>,
    /// Hora de pared del último fallo, tal como está guardada (para saber si cambió).
    ultimo_fallo_ms: i64,
    /// Elementos que había al empezar un cambio de clave con rotación.
    cambio_total: usize,
    plazo: Duration,
    ultimo_uso: Option<Instant>,
    /// Token vigente, hasta cuándo vale y si fue con la clave maestra.
    reauth: Option<(u64, Instant, bool)>,
    siguiente_token: u64,
    /// Lo guardado del PIN (hexadecimal); vacío si no hay.
    pin_guardado: String,
    /// El atajo en memoria, con lo guardado del que salió.
    atajo: Option<(AtajoPin, String)>,
    fallos_pin: u32,
}

impl<S: VaultStorage> fmt::Debug for ServicioBoveda<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServicioBoveda")
            .field("estado", &self.estado)
            .finish()
    }
}

fn espera_tras(fallos: u32) -> Duration {
    if fallos < INTENTOS_LIBRES {
        return Duration::ZERO;
    }
    let exponente = (fallos - INTENTOS_LIBRES).min(16);
    Duration::from_secs(1u64 << exponente).min(ESPERA_MAXIMA)
}

impl<S: VaultStorage> ServicioBoveda<S> {
    /// Lee la cabecera: arranca `Bloqueada`, o `SinBoveda` si no hay.
    pub fn nuevo(almacen: S) -> Resultado<Self> {
        let cabecera = almacen.header()?;
        // El plazo elegido se conserva entre arranques; un valor ilegible vuelve al de fábrica.
        let minutos = almacen
            .setting(AJUSTE_PLAZO)
            .ok()
            .flatten()
            .and_then(|t| t.trim().parse::<u32>().ok())
            .filter(|m| INACTIVIDAD_RANGO_MIN.contains(m))
            .unwrap_or(INACTIVIDAD_OMISION_MIN);
        let encendido = |clave: &str| almacen.setting(clave).ok().flatten().as_deref() != Some("0");
        let avisos = Avisos {
            ofrecer: encendido(AJUSTE_OFRECER),
            sugerir: encendido(AJUSTE_SUGERIR),
            passkeys: encendido(AJUSTE_PASSKEYS),
        };
        let pin_guardado = almacen
            .setting(AJUSTE_PIN)
            .ok()
            .flatten()
            .unwrap_or_default();
        let estado = if cabecera.is_some() {
            Estado::Bloqueada
        } else {
            Estado::SinBoveda
        };
        Ok(Self {
            avisos,
            almacen,
            estado,
            boveda: None,
            cabecera,
            en_curso: None,
            descartar: false,
            fallos: 0,
            ultimo_fallo: None,
            ultimo_fallo_ms: 0,
            cambio_total: 0,
            plazo: Duration::from_secs(u64::from(minutos) * 60),
            ultimo_uso: None,
            reauth: None,
            siguiente_token: 1,
            pin_guardado,
            atajo: None,
            fallos_pin: 0,
        })
    }

    pub fn estado(&self) -> Estado {
        self.estado
    }

    /// Para recuperar la base (lo usan las pruebas).
    #[cfg(test)]
    pub fn into_almacen(self) -> S {
        self.almacen
    }

    // --- espera tras fallos ------------------------------------------------------------------

    /// Cuánto falta para poder volver a intentar una clave.
    pub fn espera_restante(&self, now: Momento) -> Duration {
        let espera = espera_tras(self.fallos);
        match (espera.is_zero(), self.ultimo_fallo) {
            (false, Some(t)) => espera.saturating_sub(now.instante.saturating_duration_since(t)),
            _ => Duration::ZERO,
        }
    }

    fn exigir_sin_espera(&self, now: Momento) -> Resultado<()> {
        let resto = self.espera_restante(now);
        if resto.is_zero() {
            Ok(())
        } else {
            Err(ErrorServicio::Espera(resto))
        }
    }

    /// Lee los fallos guardados (los de otra ventana o de antes de reiniciar) y adopta lo que
    /// haya cambiado. Un valor que no se entiende cuenta como cero fallos.
    fn cargar_intentos(&mut self, now: Momento) {
        let guardado = match self.almacen.setting(AJUSTE_INTENTOS) {
            Ok(g) => g,
            Err(_) => return,
        };
        let (fallos, ms) = guardado
            .as_deref()
            .and_then(|t| {
                let (f, m) = t.split_once(';')?;
                Some((f.trim().parse::<u32>().ok()?, m.trim().parse::<i64>().ok()?))
            })
            .unwrap_or((0, 0));
        if (fallos, ms) == (self.fallos, self.ultimo_fallo_ms) {
            return;
        }
        self.fallos = fallos;
        self.ultimo_fallo_ms = ms;
        // Una hora de pared a un instante monótono: cuánto pasó desde el fallo (nunca negativo).
        let pasado = u64::try_from(now.unix_ms.saturating_sub(ms)).unwrap_or(0);
        self.ultimo_fallo = (fallos > 0)
            .then(|| now.instante.checked_sub(Duration::from_millis(pasado)))
            .flatten();
    }

    fn guardar_intentos(&mut self) {
        let texto = format!("{};{}", self.fallos, self.ultimo_fallo_ms);
        if self.almacen.set_setting(AJUSTE_INTENTOS, &texto).is_err() {
            log::warn!("boveda: no se pudieron guardar los intentos");
        }
    }

    fn registrar_fallo(&mut self, e: &ErrorBoveda, now: Momento) {
        if matches!(
            e,
            ErrorBoveda::ClaveIncorrecta | ErrorBoveda::CodigoInvalido
        ) {
            self.fallos = self.fallos.saturating_add(1);
            self.ultimo_fallo = Some(now.instante);
            self.ultimo_fallo_ms = now.unix_ms;
            self.guardar_intentos();
            log::warn!("boveda: clave rechazada");
        } else {
            log::warn!("boveda: error {}", codigo(e));
        }
    }

    fn registrar_acierto(&mut self) {
        let habia = self.fallos > 0;
        self.fallos = 0;
        self.ultimo_fallo = None;
        self.ultimo_fallo_ms = 0;
        if habia {
            self.guardar_intentos();
        }
    }

    // --- otras ventanas ------------------------------------------------------------------------

    /// Relee de la base lo que otra ventana de la misma persona pudo cambiar: los intentos y la
    /// cabecera. Cada ventana es un proceso con su propio servicio, así que sin esto una clave
    /// cambiada o una bóveda borrada en otra seguirían valiendo aquí. Si la VK o la clave
    /// maestra cambiaron, las claves en memoria ya no corresponden: se bloquea. Un cambio solo
    /// de la hoja de recuperación se adopta sin bloquear. No hace nada mientras corre un trabajo
    /// lento (el servicio no está libre).
    fn refrescar(&mut self, now: Momento) -> Resultado<()> {
        if self.en_curso.is_some() {
            return Ok(());
        }
        self.cargar_intentos(now);
        let en_disco = self.almacen.header()?;
        match (self.cabecera.clone(), en_disco) {
            (None, None) => {}
            (None, Some(nueva)) => {
                self.cabecera = Some(nueva);
                if self.estado == Estado::SinBoveda {
                    self.estado = Estado::Bloqueada;
                }
            }
            (Some(_), None) => {
                self.bloquear(MotivoBloqueo::OtraVentana);
                self.cabecera = None;
                self.estado = Estado::SinBoveda;
                log::info!("boveda: borrada desde otra ventana");
            }
            (Some(local), Some(nueva)) => {
                if local != nueva {
                    let misma_clave = local.sal == nueva.sal
                        && local.kdf == nueva.kdf
                        && local.vk_envuelta == nueva.vk_envuelta;
                    if !misma_clave {
                        self.bloquear(MotivoBloqueo::OtraVentana);
                    }
                    self.cabecera = Some(nueva);
                }
            }
        }
        Ok(())
    }

    /// Una escritura con comparación falló: otra ventana cambió la cabecera mientras tanto.
    /// Se bloquea, se adopta lo que hay en disco y se pide la clave de nuevo.
    fn cambio_ajeno(&mut self) -> ErrorServicio {
        self.bloquear(MotivoBloqueo::OtraVentana);
        if let Ok(h) = self.almacen.header() {
            self.cabecera = h;
        }
        ErrorServicio::Bloqueada
    }

    // --- inactividad -------------------------------------------------------------------------

    /// Cambia el plazo de inactividad (1 a 60 minutos) y lo guarda. Exige la bóveda abierta:
    /// con ella bloqueada, cualquiera frente al equipo podría subirlo para la próxima vez.
    pub fn set_inactividad_min(&mut self, minutos: u32, now: Momento) -> Resultado<()> {
        self.abierta(now)?;
        if !INACTIVIDAD_RANGO_MIN.contains(&minutos) {
            return Err(ErrorServicio::PlazoInvalido);
        }
        self.almacen
            .set_setting(AJUSTE_PLAZO, &minutos.to_string())?;
        self.plazo = Duration::from_secs(u64::from(minutos) * 60);
        Ok(())
    }

    pub fn avisos(&self) -> Avisos {
        self.avisos
    }

    /// Enciende o apaga los avisos. No exige la bóveda abierta: apagarlos no muestra nada y
    /// encenderlos solo vuelve a ofrecer.
    pub fn set_avisos(&mut self, avisos: Avisos) -> Resultado<()> {
        let texto = |on: bool| if on { "1" } else { "0" };
        self.almacen
            .set_setting(AJUSTE_OFRECER, texto(avisos.ofrecer))?;
        self.almacen
            .set_setting(AJUSTE_SUGERIR, texto(avisos.sugerir))?;
        self.almacen
            .set_setting(AJUSTE_PASSKEYS, texto(avisos.passkeys))?;
        // Volver a encender el ofrecimiento olvida los sitios en «nunca»: es la forma de
        // deshacer uno (la lista es ciega y no se puede mostrar).
        if avisos.ofrecer && !self.avisos.ofrecer {
            self.almacen.set_setting(AJUSTE_NUNCA, "")?;
        }
        self.avisos = avisos;
        Ok(())
    }

    /// Etiqueta ciega de un sitio en hexadecimal. Exige la bóveda abierta, sin contar actividad.
    fn marca_de_sitio(&mut self, direccion: &str, now: Momento) -> Resultado<String> {
        self.abierta_sin_actividad(now)?;
        let origen = origen_normalizado(direccion).ok_or(ErrorServicio::OrigenInvalido)?;
        let boveda = self.boveda.as_ref().ok_or(ErrorServicio::Bloqueada)?;
        let etiqueta = boveda.etiqueta_origen(&origen)?;
        Ok(a_hex(&etiqueta))
    }

    fn lista_nunca(&self) -> Resultado<Vec<String>> {
        Ok(self
            .almacen
            .setting(AJUSTE_NUNCA)?
            .unwrap_or_default()
            .split(',')
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// ¿La persona pidió que nunca se ofrezca guardar en este sitio?
    pub fn never_contains(&mut self, direccion: &str, now: Momento) -> Resultado<bool> {
        let marca = self.marca_de_sitio(direccion, now)?;
        Ok(self.lista_nunca()?.contains(&marca))
    }

    /// Anota que en este sitio no se ofrezca guardar.
    pub fn never_add(&mut self, direccion: &str, now: Momento) -> Resultado<()> {
        let marca = self.marca_de_sitio(direccion, now)?;
        let mut lista = self.lista_nunca()?;
        if lista.contains(&marca) {
            return Ok(());
        }
        if lista.len() >= MAX_NUNCA {
            lista.remove(0);
        }
        lista.push(marca);
        self.almacen.set_setting(AJUSTE_NUNCA, &lista.join(","))
    }

    pub fn inactividad_min(&self) -> u32 {
        u32::try_from(self.plazo.as_secs() / 60).unwrap_or(INACTIVIDAD_OMISION_MIN)
    }

    /// Anota actividad del gestor. Solo cuenta con la bóveda abierta.
    pub fn touch(&mut self, now: Momento) {
        if self.estado == Estado::Abierta {
            self.ultimo_uso = Some(now.instante);
        }
    }

    /// Cuándo vence la inactividad; `None` si no está abierta.
    pub fn deadline(&self) -> Option<Instant> {
        if self.estado != Estado::Abierta {
            return None;
        }
        self.ultimo_uso.map(|t| t + self.plazo)
    }

    /// Bloquea si venció la inactividad. Devuelve `true` si bloqueó.
    pub fn on_tick(&mut self, now: Momento) -> bool {
        match self.deadline() {
            Some(limite) if now.instante >= limite => {
                self.bloquear(MotivoBloqueo::Inactividad);
                true
            }
            _ => false,
        }
    }

    // --- bloqueo -----------------------------------------------------------------------------

    pub fn lock_now(&mut self) {
        self.bloquear(MotivoBloqueo::Manual);
    }

    pub fn on_windows_session_locked(&mut self) {
        self.bloquear(MotivoBloqueo::SesionDeWindows);
    }

    pub fn on_persona_closed(&mut self) {
        self.bloquear(MotivoBloqueo::PersonaCerrada);
    }

    /// Cierra la bóveda del todo: la próxima vez se pide la clave maestra aunque haya PIN.
    pub fn close(&mut self) {
        self.bloquear(MotivoBloqueo::Cierre);
    }

    fn bloquear(&mut self, motivo: MotivoBloqueo) {
        // Soltar la `Boveda` borra sus claves de la memoria (zeroize al soltar).
        self.boveda = None;
        self.reauth = None;
        self.ultimo_uso = None;
        if !motivo.es_pausa() {
            self.olvidar_atajo();
        }
        if self.en_curso.is_some() {
            // Un trabajo sigue corriendo en otro hilo: cuando vuelva, su resultado no abre nada.
            self.descartar = true;
        }
        match self.estado {
            Estado::Abierta => {
                self.estado = Estado::Bloqueada;
                log::info!("boveda bloqueada ({motivo})");
            }
            // Sigue `Desbloqueando` hasta que llegue el resultado; ahí se descarta.
            Estado::Desbloqueando | Estado::Bloqueada | Estado::SinBoveda => {}
        }
    }

    // --- crear, desbloquear ------------------------------------------------------------------

    fn exigir_libre(&self) -> Resultado<()> {
        if self.en_curso.is_some() {
            Err(ErrorServicio::Ocupado)
        } else {
            Ok(())
        }
    }

    /// Pide crear la bóveda. Devuelve el trabajo lento; su resultado va a [`Self::finish_create`].
    /// La clave maestra solo vive dentro del trabajo y se borra al terminar.
    pub fn create_job(
        &mut self,
        master: Zeroizing<String>,
        con_recuperacion: bool,
    ) -> Resultado<Trabajo<Result<CreacionBoveda, ErrorBoveda>>> {
        self.exigir_libre()?;
        if self.cabecera.is_some() {
            return Err(ErrorServicio::YaExiste);
        }
        self.en_curso = Some(Operacion::Crear);
        self.estado = Estado::Desbloqueando;
        self.descartar = false;
        Ok(Box::new(move || Boveda::crear(&master, con_recuperacion)))
    }

    /// Termina de crear: guarda la cabecera y abre. Devuelve la hoja de recuperación, una sola vez.
    pub fn finish_create(
        &mut self,
        resultado: Result<CreacionBoveda, ErrorBoveda>,
        now: Momento,
    ) -> Resultado<Option<ClaveRecuperacion>> {
        self.cerrar_operacion(Operacion::Crear)?;
        let descartar = std::mem::take(&mut self.descartar);
        self.estado = Estado::SinBoveda;
        let (boveda, cabecera, hoja) = resultado?;
        if descartar {
            return Err(ErrorServicio::Cancelado);
        }
        // Otra ventana pudo crear la suya mientras se derivaba la clave: no se la pisa.
        if self.almacen.header()?.is_some() {
            self.estado = Estado::Bloqueada;
            self.cabecera = self.almacen.header()?;
            return Err(ErrorServicio::YaExiste);
        }
        self.almacen.save_header(&cabecera, now.unix_ms)?;
        // El PIN de una bóveda anterior no dice nada de esta.
        self.guardar_pin(String::new())?;
        self.cabecera = Some(cabecera);
        self.boveda = Some(boveda);
        self.estado = Estado::Abierta;
        self.ultimo_uso = Some(now.instante);
        self.registrar_acierto();
        log::info!("boveda creada");
        Ok(hoja)
    }

    /// Pide desbloquear con la clave maestra.
    pub fn unlock_job(
        &mut self,
        master: Zeroizing<String>,
        now: Momento,
    ) -> Resultado<Trabajo<Result<Boveda, ErrorBoveda>>> {
        let cabecera = self.empezar_desbloqueo(now)?;
        Ok(Box::new(move || Boveda::abrir(&master, &cabecera)))
    }

    /// Pide desbloquear con la hoja de recuperación (se tolera espacios, guiones y minúsculas).
    pub fn unlock_with_recovery_job(
        &mut self,
        codigo: Zeroizing<String>,
        now: Momento,
    ) -> Resultado<Trabajo<Result<Boveda, ErrorBoveda>>> {
        let cabecera = self.empezar_desbloqueo(now)?;
        Ok(Box::new(move || {
            Boveda::abrir_con_recuperacion(&codigo, &cabecera)
        }))
    }

    fn empezar_desbloqueo(&mut self, now: Momento) -> Resultado<Cabecera> {
        self.exigir_libre()?;
        self.refrescar(now)?;
        match self.estado {
            Estado::SinBoveda => return Err(ErrorServicio::SinBoveda),
            Estado::Abierta => return Err(ErrorServicio::YaAbierta),
            Estado::Desbloqueando => return Err(ErrorServicio::Ocupado),
            Estado::Bloqueada => {}
        }
        self.exigir_sin_espera(now)?;
        let cabecera = self.cabecera.clone().ok_or(ErrorServicio::SinBoveda)?;
        self.en_curso = Some(Operacion::Desbloquear);
        self.estado = Estado::Desbloqueando;
        self.descartar = false;
        Ok(cabecera)
    }

    /// Termina de desbloquear. Un fallo de clave suma espera creciente.
    pub fn finish_unlock(
        &mut self,
        resultado: Result<Boveda, ErrorBoveda>,
        now: Momento,
    ) -> Resultado<()> {
        self.cerrar_operacion(Operacion::Desbloquear)?;
        let descartar = std::mem::take(&mut self.descartar);
        self.estado = Estado::Bloqueada;
        match resultado {
            Ok(_) if descartar => Err(ErrorServicio::Cancelado),
            Ok(boveda) => {
                self.boveda = Some(boveda);
                self.estado = Estado::Abierta;
                self.ultimo_uso = Some(now.instante);
                self.registrar_acierto();
                self.armar_atajo();
                log::info!("boveda desbloqueada");
                Ok(())
            }
            Err(e) => {
                self.registrar_fallo(&e, now);
                Err(e.into())
            }
        }
    }

    fn cerrar_operacion(&mut self, esperada: Operacion) -> Resultado<()> {
        if self.en_curso != Some(esperada) {
            return Err(ErrorServicio::SinTrabajo);
        }
        self.en_curso = None;
        Ok(())
    }

    // --- cambiar maestra, hoja de recuperación ------------------------------------------------

    /// Pide cambiar la clave maestra. Exige la actual (se verifica dentro del trabajo, que es
    /// lento). Con `rotar` también se cambia la clave interna (VK): cada IK se vuelve a envolver
    /// y el índice de origen se recalcula, y la hoja de recuperación anterior deja de servir.
    /// Sin ella, los elementos no se tocan y una copia antigua de la carpeta sigue abriéndose
    /// con la clave vieja. Resultado a [`Self::finish_change_master`].
    pub fn change_master_job(
        &mut self,
        actual: Zeroizing<String>,
        nueva: Zeroizing<String>,
        rotar: bool,
        now: Momento,
    ) -> Resultado<Trabajo<Result<CambioMaestra, ErrorBoveda>>> {
        self.abierta(now)?;
        self.exigir_libre()?;
        self.exigir_sin_espera(now)?;
        let cabecera = self.cabecera.clone().ok_or(ErrorServicio::SinBoveda)?;
        let (elementos, total) = if rotar {
            let (lista, saltadas) = self.almacen.items()?;
            let total = lista.len() + saltadas;
            (lista, total)
        } else {
            (Vec::new(), 0)
        };
        self.cambio_total = total;
        self.en_curso = Some(Operacion::CambiarMaestra);
        Ok(Box::new(move || {
            // Abrir con la actual prueba que la persona la conoce; la VK es la misma que la abierta.
            let boveda = Boveda::abrir(&actual, &cabecera)?;
            if rotar {
                boveda
                    .rotar_clave(&nueva, &elementos)
                    .map(CambioMaestra::Rotado)
            } else {
                boveda
                    .cambiar_maestra(&nueva, &cabecera)
                    .map(CambioMaestra::Solo)
            }
        }))
    }

    pub fn finish_change_master(
        &mut self,
        resultado: Result<CambioMaestra, ErrorBoveda>,
        now: Momento,
    ) -> Resultado<()> {
        self.cerrar_operacion(Operacion::CambiarMaestra)?;
        let total = std::mem::take(&mut self.cambio_total);
        match resultado {
            Ok(cambio) => {
                // Aunque se haya bloqueado entretanto, la cabecera ya está verificada: se guarda,
                // pero solo si nadie más la cambió desde que se leyó.
                let esperada = self.cabecera.clone().ok_or(ErrorServicio::SinBoveda)?;
                match cambio {
                    CambioMaestra::Solo(cabecera) => {
                        if !self
                            .almacen
                            .save_header_if(&esperada, &cabecera, now.unix_ms)?
                        {
                            return Err(self.cambio_ajeno());
                        }
                        self.cabecera = Some(cabecera);
                    }
                    CambioMaestra::Rotado(rotacion) => {
                        let Rotacion {
                            boveda,
                            cabecera,
                            elementos,
                            ilegibles,
                        } = rotacion;
                        if !self.almacen.rotate(
                            &esperada,
                            &cabecera,
                            &elementos,
                            total,
                            now.unix_ms,
                        )? {
                            return Err(self.cambio_ajeno());
                        }
                        self.cabecera = Some(cabecera);
                        self.pasar_pin(&boveda);
                        // Con la bóveda abierta, la VK nueva reemplaza a la vieja; bloqueada, se suelta.
                        if self.boveda.is_some() {
                            self.boveda = Some(boveda);
                        }
                        self.reauth = None;
                        log::info!("boveda: clave interna rotada ({ilegibles} ilegibles)");
                    }
                }
                self.registrar_acierto();
                self.touch(now);
                log::info!("boveda: clave maestra cambiada");
                Ok(())
            }
            Err(e) => {
                self.registrar_fallo(&e, now);
                Err(e.into())
            }
        }
    }

    /// Genera (o reemplaza) la hoja de recuperación de una bóveda abierta. Se muestra una sola vez.
    pub fn add_recovery_sheet(&mut self, now: Momento) -> Resultado<ClaveRecuperacion> {
        self.abierta(now)?;
        let actual = self.cabecera.as_ref().ok_or(ErrorServicio::SinBoveda)?;
        let boveda = self.boveda.as_ref().ok_or(ErrorServicio::Bloqueada)?;
        let (nueva, hoja) = boveda.con_recuperacion(actual)?;
        let esperada = actual.clone();
        if !self
            .almacen
            .save_header_if(&esperada, &nueva, now.unix_ms)?
        {
            return Err(self.cambio_ajeno());
        }
        self.cabecera = Some(nueva);
        Ok(hoja)
    }

    // --- reautenticación ---------------------------------------------------------------------

    /// Pide verificar la clave maestra o el PIN para una acción peligrosa. No cambia el estado
    /// salvo anotar actividad.
    pub fn reauth_job(
        &mut self,
        clave: ClaveReauth,
        now: Momento,
    ) -> Resultado<Trabajo<Result<(), ErrorBoveda>>> {
        self.abierta(now)?;
        self.exigir_libre()?;
        match clave {
            ClaveReauth::Maestra(master) => {
                self.exigir_sin_espera(now)?;
                let cabecera = self.cabecera.clone().ok_or(ErrorServicio::SinBoveda)?;
                self.en_curso = Some(Operacion::Reautenticar);
                Ok(Box::new(move || {
                    Boveda::abrir(&master, &cabecera).map(drop)
                }))
            }
            ClaveReauth::Pin(pin) => {
                let atajo = self.atajo_vigente()?;
                self.en_curso = Some(Operacion::ReautenticarPin);
                Ok(Box::new(move || {
                    Boveda::abrir_con_pin(&pin, &atajo).map(drop)
                }))
            }
        }
    }

    /// Termina la reautenticación y entrega el token de un solo uso (vale [`REAUTH_VIGENCIA`]).
    pub fn finish_reauth(
        &mut self,
        resultado: Result<(), ErrorBoveda>,
        now: Momento,
    ) -> Resultado<TokenReauth> {
        let con_maestra = self.en_curso != Some(Operacion::ReautenticarPin);
        self.cerrar_operacion(if con_maestra {
            Operacion::Reautenticar
        } else {
            Operacion::ReautenticarPin
        })?;
        let descartar = std::mem::take(&mut self.descartar);
        match resultado {
            Ok(()) if descartar || self.estado != Estado::Abierta => Err(ErrorServicio::Cancelado),
            Ok(()) => {
                if con_maestra {
                    self.registrar_acierto();
                }
                self.fallos_pin = 0;
                self.touch(now);
                let id = self.siguiente_token;
                self.siguiente_token += 1;
                self.reauth = Some((id, now.instante + REAUTH_VIGENCIA, con_maestra));
                Ok(TokenReauth { id })
            }
            Err(e) if con_maestra => {
                self.registrar_fallo(&e, now);
                Err(e.into())
            }
            Err(e) => Err(self.registrar_fallo_pin(e)),
        }
    }

    /// Gasta un token: vale una sola vez y solo antes de vencer. Para las acciones peligrosas que
    /// el servicio no ejecuta él mismo (ver una contraseña, exportar). Con `maestra`, uno
    /// conseguido con el PIN no alcanza.
    pub fn consume_reauth(
        &mut self,
        token: TokenReauth,
        maestra: bool,
        now: Momento,
    ) -> Resultado<()> {
        match self.reauth.take() {
            Some((id, limite, con_maestra))
                if id == token.id && now.instante <= limite && (con_maestra || !maestra) =>
            {
                Ok(())
            }
            _ => Err(ErrorServicio::ReautenticacionInvalida),
        }
    }

    // --- PIN ---------------------------------------------------------------------------------

    pub fn estado_pin(&self) -> EstadoPin {
        EstadoPin {
            puesto: !self.pin_guardado.is_empty(),
            listo: self.atajo.is_some(),
        }
    }

    fn olvidar_atajo(&mut self) {
        self.atajo = None;
        self.fallos_pin = 0;
    }

    fn guardar_pin(&mut self, texto: String) -> Resultado<()> {
        if self.almacen.setting(AJUSTE_PIN)?.unwrap_or_default() != texto {
            self.almacen.set_setting(AJUSTE_PIN, &texto)?;
        }
        self.pin_guardado = texto;
        self.olvidar_atajo();
        Ok(())
    }

    /// Relee lo guardado del PIN: otra ventana de la persona pudo cambiarlo o quitarlo, y entonces
    /// el atajo de aquí ya no vale.
    fn refrescar_pin(&mut self) {
        let Ok(guardado) = self.almacen.setting(AJUSTE_PIN) else {
            return;
        };
        self.pin_guardado = guardado.unwrap_or_default();
        if self
            .atajo
            .as_ref()
            .is_some_and(|(_, de)| *de != self.pin_guardado)
        {
            self.olvidar_atajo();
        }
    }

    /// Con la bóveda recién abierta con la clave maestra o la hoja: prepara el atajo del PIN.
    fn armar_atajo(&mut self) {
        self.refrescar_pin();
        if self.atajo.is_some() || self.pin_guardado.is_empty() {
            self.fallos_pin = 0;
            return;
        }
        let Some(boveda) = self.boveda.as_ref() else {
            return;
        };
        match de_hex(&self.pin_guardado)
            .ok_or(ErrorBoveda::Autenticacion)
            .and_then(|sellado| boveda.atajo_de_pin(&sellado))
        {
            Ok(atajo) => self.atajo = Some((atajo, self.pin_guardado.clone())),
            // Alterado, o de antes de rotar la clave interna en otra ventana: se olvida.
            Err(_) => {
                log::warn!("boveda: el PIN guardado no corresponde, se olvida");
                let _ = self.guardar_pin(String::new());
            }
        }
        self.fallos_pin = 0;
    }

    /// La clave interna rotó: el mismo PIN se sella con la nueva. Si no se puede, se olvida.
    fn pasar_pin(&mut self, nueva: &Boveda) {
        self.refrescar_pin();
        if self.pin_guardado.is_empty() {
            return;
        }
        let pasado = self.boveda.as_ref().and_then(|vieja| {
            let sellado = de_hex(&self.pin_guardado)?;
            vieja.pasar_pin(&sellado, nueva).ok()
        });
        match pasado {
            Some((sellado, atajo)) => {
                let texto = a_hex(&sellado);
                if self.guardar_pin(texto.clone()).is_ok() {
                    self.atajo = Some((atajo, texto));
                }
            }
            // Se bloqueó entretanto: el PIN se vuelve a poner con la bóveda abierta.
            None => {
                let _ = self.guardar_pin(String::new());
            }
        }
    }

    fn atajo_vigente(&mut self) -> Resultado<AtajoPin> {
        self.refrescar_pin();
        self.atajo
            .as_ref()
            .map(|(atajo, _)| atajo.clone())
            .ok_or(ErrorServicio::PinNoDisponible)
    }

    /// Un PIN equivocado. Al quinto seguido se olvida el atajo y la bóveda se cierra del todo.
    fn registrar_fallo_pin(&mut self, e: ErrorBoveda) -> ErrorServicio {
        if e != ErrorBoveda::ClaveIncorrecta {
            log::warn!("boveda: error {}", codigo(&e));
            return e.into();
        }
        self.fallos_pin += 1;
        log::warn!("boveda: PIN rechazado");
        let quedan = PIN_INTENTOS.saturating_sub(self.fallos_pin);
        if quedan == 0 {
            self.bloquear(MotivoBloqueo::Cierre);
            return ErrorServicio::PinNoDisponible;
        }
        ErrorServicio::PinIncorrecto(quedan)
    }

    /// Pide poner (o cambiar) el PIN. Exige la clave maestra, que se verifica dentro del trabajo.
    /// Un PIN igual a la clave maestra no se acepta.
    pub fn set_pin_job(
        &mut self,
        master: Zeroizing<String>,
        pin: Zeroizing<String>,
        now: Momento,
    ) -> Resultado<Trabajo<Result<(SecretoSellado, AtajoPin), ErrorBoveda>>> {
        self.abierta(now)?;
        self.exigir_libre()?;
        self.exigir_sin_espera(now)?;
        if *master == *pin {
            return Err(ErrorBoveda::PinInvalido.into());
        }
        tn_vault::pin::exigir_pin(&pin)?;
        let cabecera = self.cabecera.clone().ok_or(ErrorServicio::SinBoveda)?;
        self.en_curso = Some(Operacion::PonerPin);
        Ok(Box::new(move || {
            let boveda = Boveda::abrir(&master, &cabecera)?;
            boveda.poner_pin(&pin)
        }))
    }

    pub fn finish_set_pin(
        &mut self,
        resultado: Result<(SecretoSellado, AtajoPin), ErrorBoveda>,
        now: Momento,
    ) -> Resultado<()> {
        self.cerrar_operacion(Operacion::PonerPin)?;
        let descartar = std::mem::take(&mut self.descartar);
        match resultado {
            Ok(_) if descartar || self.estado != Estado::Abierta => Err(ErrorServicio::Cancelado),
            Ok((sellado, atajo)) => {
                self.registrar_acierto();
                let texto = a_hex(&sellado);
                self.guardar_pin(texto.clone())?;
                self.atajo = Some((atajo, texto));
                self.touch(now);
                log::info!("boveda: PIN puesto");
                Ok(())
            }
            Err(e) => {
                self.registrar_fallo(&e, now);
                Err(e.into())
            }
        }
    }

    /// Quita el PIN. Con la bóveda abierta no hace falta la clave maestra: quitarlo solo pide más.
    pub fn clear_pin(&mut self, now: Momento) -> Resultado<()> {
        self.abierta(now)?;
        self.guardar_pin(String::new())?;
        log::info!("boveda: PIN quitado");
        Ok(())
    }

    /// Pide volver a abrir con el PIN.
    pub fn unlock_with_pin_job(
        &mut self,
        pin: Zeroizing<String>,
        now: Momento,
    ) -> Resultado<Trabajo<Result<Boveda, ErrorBoveda>>> {
        self.exigir_libre()?;
        self.refrescar(now)?;
        match self.estado {
            Estado::SinBoveda => return Err(ErrorServicio::SinBoveda),
            Estado::Abierta => return Err(ErrorServicio::YaAbierta),
            Estado::Desbloqueando => return Err(ErrorServicio::Ocupado),
            Estado::Bloqueada => {}
        }
        let atajo = self.atajo_vigente()?;
        self.en_curso = Some(Operacion::DesbloquearPin);
        self.estado = Estado::Desbloqueando;
        self.descartar = false;
        Ok(Box::new(move || Boveda::abrir_con_pin(&pin, &atajo)))
    }

    /// Termina de abrir con el PIN.
    pub fn finish_unlock_with_pin(
        &mut self,
        resultado: Result<Boveda, ErrorBoveda>,
        now: Momento,
    ) -> Resultado<()> {
        self.cerrar_operacion(Operacion::DesbloquearPin)?;
        let descartar = std::mem::take(&mut self.descartar);
        self.estado = Estado::Bloqueada;
        match resultado {
            Ok(_) if descartar => Err(ErrorServicio::Cancelado),
            Ok(boveda) => {
                self.fallos_pin = 0;
                self.boveda = Some(boveda);
                self.estado = Estado::Abierta;
                self.ultimo_uso = Some(now.instante);
                log::info!("boveda desbloqueada con PIN");
                Ok(())
            }
            Err(e) => Err(self.registrar_fallo_pin(e)),
        }
    }

    // --- operaciones con la bóveda abierta ----------------------------------------------------

    /// Exige `Abierta` (bloqueando antes si venció la inactividad) y anota actividad.
    fn abierta(&mut self, now: Momento) -> Resultado<()> {
        self.abierta_sin_actividad(now)?;
        self.touch(now);
        Ok(())
    }

    /// Lo mismo que [`Self::abierta`] pero sin anotar actividad: comprueba el plazo (y bloquea
    /// si venció) sin correrlo. Para lecturas que hace la página sola (G11B-02).
    fn abierta_sin_actividad(&mut self, now: Momento) -> Resultado<()> {
        self.on_tick(now);
        self.refrescar(now)?;
        match self.estado {
            Estado::Abierta => Ok(()),
            Estado::SinBoveda => Err(ErrorServicio::SinBoveda),
            Estado::Bloqueada | Estado::Desbloqueando => Err(ErrorServicio::Bloqueada),
        }
    }

    /// Añade una credencial. El origen se normaliza (y se guarda ya normalizado); si no se puede,
    /// es error.
    pub fn add(&mut self, mut credencial: Credencial, now: Momento) -> Resultado<u64> {
        self.abierta(now)?;
        let origen = origen_normalizado(&credencial.origen).ok_or(ErrorServicio::OrigenInvalido)?;
        credencial.origen = Zeroizing::new(origen);
        let boveda = self.boveda.as_ref().ok_or(ErrorServicio::Bloqueada)?;
        let claro = credencial.a_bytes()?;
        let etiqueta = boveda.etiqueta_origen(&credencial.origen)?;
        self.almacen.create_item(now.unix_ms, &mut |id| {
            boveda
                .cifrar_elemento(id, claro.como_bytes())
                .map(|e| (e, etiqueta))
        })
    }

    /// Reemplaza una credencial (cifra de nuevo con IK y nonces nuevos).
    pub fn update(&mut self, id: u64, mut credencial: Credencial, now: Momento) -> Resultado<()> {
        self.abierta(now)?;
        let origen = origen_normalizado(&credencial.origen).ok_or(ErrorServicio::OrigenInvalido)?;
        credencial.origen = Zeroizing::new(origen);
        let boveda = self.boveda.as_ref().ok_or(ErrorServicio::Bloqueada)?;
        let claro = credencial.a_bytes()?;
        let etiqueta = boveda.etiqueta_origen(&credencial.origen)?;
        let elemento = boveda.cifrar_elemento(id, claro.como_bytes())?;
        if self
            .almacen
            .update_item(id, &elemento, &etiqueta, now.unix_ms)?
        {
            Ok(())
        } else {
            Err(ErrorServicio::NoEncontrado)
        }
    }

    /// Una credencial completa, descifrada.
    pub fn get(&mut self, id: u64, now: Momento) -> Resultado<Credencial> {
        self.abierta(now)?;
        let boveda = self.boveda.as_ref().ok_or(ErrorServicio::Bloqueada)?;
        let elemento = self.almacen.item(id)?.ok_or(ErrorServicio::NoEncontrado)?;
        leer(boveda, id, &elemento).map_err(Into::into)
    }

    /// Una credencial completa para el refresco automático del código de dos pasos: no cuenta
    /// como actividad de la persona, así que no aplaza el bloqueo por inactividad (G11B-02).
    pub fn get_sin_actividad(&mut self, id: u64, now: Momento) -> Resultado<Credencial> {
        self.abierta_sin_actividad(now)?;
        let boveda = self.boveda.as_ref().ok_or(ErrorServicio::Bloqueada)?;
        let elemento = self.almacen.item(id)?.ok_or(ErrorServicio::NoEncontrado)?;
        leer(boveda, id, &elemento).map_err(Into::into)
    }

    /// Lista para la página interna: sin contraseña ni notas. Los elementos ilegibles se cuentan
    /// aparte en vez de impedir ver los demás.
    pub fn list(&mut self, now: Momento) -> Resultado<Listado> {
        self.abierta(now)?;
        let boveda = self.boveda.as_ref().ok_or(ErrorServicio::Bloqueada)?;
        let mut listado = Listado::default();
        let (elementos, saltadas) = self.almacen.items()?;
        listado.ilegibles += saltadas;
        for (id, elemento) in elementos {
            match leer(boveda, id, &elemento) {
                Ok(c) => listado.elementos.push(Resumen {
                    id,
                    titulo: Zeroizing::new(c.titulo.to_string()),
                    usuario: Zeroizing::new(c.usuario.to_string()),
                    origen: Zeroizing::new(c.origen.to_string()),
                    proveedor: c.proveedor,
                    passkey: c.passkey.as_ref().map(|p| p.id().to_vec()),
                }),
                Err(_) => listado.ilegibles += 1,
            }
        }
        if listado.ilegibles > 0 {
            log::warn!("boveda: {} elementos ilegibles", listado.ilegibles);
        }
        Ok(listado)
    }

    /// Credenciales de un origen (una dirección de página cualquiera: se normaliza). Usa el índice
    /// ciego, así que no descifra el resto de la bóveda. La etiqueta del índice no está
    /// autenticada (quien escriba en la base puede copiarla a otra fila), así que se comprueba el
    /// origen DESCIFRADO de cada fila: la que no sea de este sitio se descarta, y la que no
    /// descifre se salta y se cuenta (G11-10).
    pub fn for_origin(
        &mut self,
        direccion: &str,
        now: Momento,
    ) -> Resultado<Vec<(u64, Credencial)>> {
        self.abierta(now)?;
        self.del_origen(direccion)
    }

    /// Igual que [`Self::for_origin`] sin contar actividad: un clic en un campo de una página o un
    /// envío de formulario no aplazan el bloqueo por inactividad.
    pub fn for_origin_sin_actividad(
        &mut self,
        direccion: &str,
        now: Momento,
    ) -> Resultado<Vec<(u64, Credencial)>> {
        self.abierta_sin_actividad(now)?;
        self.del_origen(direccion)
    }

    fn del_origen(&self, direccion: &str) -> Resultado<Vec<(u64, Credencial)>> {
        let origen = origen_normalizado(direccion).ok_or(ErrorServicio::OrigenInvalido)?;
        let boveda = self.boveda.as_ref().ok_or(ErrorServicio::Bloqueada)?;
        let etiqueta = boveda.etiqueta_origen(&origen)?;
        let mut fuera = Vec::new();
        let (filas, danadas) = self.almacen.items_by_tag(&etiqueta)?;
        let (mut ajenas, mut ilegibles) = (0usize, danadas);
        for (id, elemento) in filas {
            match leer(boveda, id, &elemento) {
                Ok(c) if origen_normalizado(&c.origen).as_deref() == Some(origen.as_str()) => {
                    fuera.push((id, c));
                }
                Ok(_) => ajenas += 1,
                Err(_) => ilegibles += 1,
            }
        }
        if ajenas + ilegibles > 0 {
            // Sin datos: solo cuántas.
            log::warn!(
                "boveda: busqueda por sitio, {ajenas} filas de otro sitio y {ilegibles} ilegibles descartadas"
            );
        }
        Ok(fuera)
    }

    pub fn delete(&mut self, id: u64, now: Momento) -> Resultado<()> {
        self.abierta(now)?;
        if self.almacen.delete_item(id)? {
            Ok(())
        } else {
            Err(ErrorServicio::NoEncontrado)
        }
    }

    /// Borra toda la bóveda. Exige un token de reautenticación vigente.
    pub fn delete_vault(&mut self, token: TokenReauth, now: Momento) -> Resultado<()> {
        self.abierta(now)?;
        self.consume_reauth(token, true, now)?;
        self.almacen.delete_all()?;
        self.guardar_pin(String::new())?;
        self.almacen.set_setting(AJUSTE_NUNCA, "")?;
        self.boveda = None;
        self.cabecera = None;
        self.reauth = None;
        self.ultimo_uso = None;
        self.estado = Estado::SinBoveda;
        log::info!("boveda borrada");
        Ok(())
    }
}

fn leer(boveda: &Boveda, id: u64, elemento: &ElementoCifrado) -> Result<Credencial, ErrorBoveda> {
    let claro: SecretoBytes = boveda.descifrar_elemento(id, elemento)?;
    Credencial::desde_bytes(claro.como_bytes())
}

fn a_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn de_hex(texto: &str) -> Option<Vec<u8>> {
    if !texto.len().is_multiple_of(2) || !texto.is_ascii() {
        return None;
    }
    (0..texto.len() / 2)
        .map(|i| u8::from_str_radix(&texto[i * 2..i * 2 + 2], 16).ok())
        .collect()
}

/// Código estable de un error, apto para registros (nunca datos).
fn codigo(e: &ErrorBoveda) -> &'static str {
    match e {
        ErrorBoveda::MaestraCorta { .. } => "maestra_corta",
        ErrorBoveda::PinInvalido => "pin_invalido",
        ErrorBoveda::ClaveIncorrecta => "clave_incorrecta",
        ErrorBoveda::CodigoInvalido => "codigo_invalido",
        ErrorBoveda::Autenticacion => "autenticacion",
        ErrorBoveda::FormatoNoSoportado(_) => "formato_no_soportado",
        ErrorBoveda::ParametrosFueraDeRango => "parametros_fuera_de_rango",
        ErrorBoveda::SinRecuperacion => "sin_recuperacion",
        ErrorBoveda::TotpInvalido => "totp_invalido",
        ErrorBoveda::CredencialInvalida => "credencial_invalida",
        ErrorBoveda::Azar => "azar",
        ErrorBoveda::Interno => "interno",
        ErrorBoveda::CsvInvalido => "csv_invalido",
        ErrorBoveda::CsvDemasiadoGrande => "csv_demasiado_grande",
        ErrorBoveda::CsvDemasiadasFilas => "csv_demasiadas_filas",
        ErrorBoveda::PgpInvalido => "pgp_invalido",
        ErrorBoveda::PgpFrase => "pgp_frase",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    const MAESTRA: &str = "frase maestra de prueba";

    /// Las pruebas que derivan con argon2id real (64 MiB) van de una en una: así no se juntan
    /// varias derivaciones de memoria a la vez.
    static TURNO: Mutex<()> = Mutex::new(());

    fn turno() -> MutexGuard<'static, ()> {
        TURNO.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn z(s: &str) -> Zeroizing<String> {
        Zeroizing::new(s.to_owned())
    }

    fn t0() -> Momento {
        Momento::ahora()
    }

    fn cred(origen: &str, usuario: &str, clave: &str) -> Credencial {
        Credencial {
            origen: z(origen),
            usuario: z(usuario),
            contrasena: z(clave),
            titulo: z("Titulo"),
            ..Credencial::default()
        }
    }

    /// Crea y abre una bóveda real sobre el almacén dado.
    fn crear<S: VaultStorage>(
        almacen: S,
        recuperacion: bool,
        now: Momento,
    ) -> (ServicioBoveda<S>, Option<ClaveRecuperacion>) {
        let mut s = ServicioBoveda::nuevo(almacen).unwrap();
        assert_eq!(s.estado(), Estado::SinBoveda);
        let trabajo = s.create_job(z(MAESTRA), recuperacion).unwrap();
        assert_eq!(s.estado(), Estado::Desbloqueando);
        let hoja = s.finish_create(trabajo(), now).unwrap();
        assert_eq!(s.estado(), Estado::Abierta);
        (s, hoja)
    }

    fn desbloquear<S: VaultStorage>(s: &mut ServicioBoveda<S>, now: Momento) {
        let trabajo = s.unlock_job(z(MAESTRA), now).unwrap();
        s.finish_unlock(trabajo(), now).unwrap();
        assert_eq!(s.estado(), Estado::Abierta);
    }

    // --- sin derivar ------------------------------------------------------------------------

    #[test]
    fn espera_creciente_como_lockout_de_perfiles() {
        assert_eq!(espera_tras(0), Duration::ZERO);
        assert_eq!(espera_tras(2), Duration::ZERO);
        assert_eq!(espera_tras(3), Duration::from_secs(1));
        assert_eq!(espera_tras(4), Duration::from_secs(2));
        assert_eq!(espera_tras(5), Duration::from_secs(4));
        assert_eq!(espera_tras(9), ESPERA_MAXIMA);
        assert_eq!(espera_tras(u32::MAX), ESPERA_MAXIMA);
    }

    #[test]
    fn arranque_segun_haya_cabecera() {
        let s = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();
        assert_eq!(s.estado(), Estado::SinBoveda);
        let mut con = AlmacenMemoria::default();
        let cab = Cabecera {
            formato: 1,
            sal: [1; SAL_LEN],
            kdf: ParametrosKdf {
                m_kib: 64,
                t: 1,
                p: 1,
            },
            vk_envuelta: vec![1; 8],
            vk_recuperacion: None,
        };
        con.save_header(&cab, 0).unwrap();
        let s = ServicioBoveda::nuevo(con).unwrap();
        assert_eq!(s.estado(), Estado::Bloqueada);
        assert!(s.deadline().is_none());
    }

    #[test]
    fn sin_boveda_no_se_desbloquea_ni_se_opera() {
        let now = t0();
        let mut s = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();
        assert!(matches!(
            s.unlock_job(z(MAESTRA), now),
            Err(ErrorServicio::SinBoveda)
        ));
        assert_eq!(s.list(now).unwrap_err(), ErrorServicio::SinBoveda);
        assert_eq!(
            s.finish_unlock(Err(ErrorBoveda::ClaveIncorrecta), now),
            Err(ErrorServicio::SinTrabajo)
        );
    }

    #[test]
    fn fallos_seguidos_suman_espera_y_se_rechaza_en_ese_lapso() {
        let now = t0();
        let mut almacen = AlmacenMemoria::default();
        almacen
            .save_header(
                &Cabecera {
                    formato: 1,
                    sal: [1; SAL_LEN],
                    kdf: ParametrosKdf {
                        m_kib: 64,
                        t: 1,
                        p: 1,
                    },
                    vk_envuelta: vec![1; 8],
                    vk_recuperacion: None,
                },
                0,
            )
            .unwrap();
        let mut s = ServicioBoveda::nuevo(almacen).unwrap();
        // Tres fallos libres (se crea el trabajo pero no se corre: se entrega el fallo a mano).
        for _ in 0..3 {
            let _trabajo = s.unlock_job(z("x"), now).unwrap();
            assert_eq!(s.estado(), Estado::Desbloqueando);
            let e = s
                .finish_unlock(Err(ErrorBoveda::ClaveIncorrecta), now)
                .unwrap_err();
            assert_eq!(e, ErrorServicio::Boveda(ErrorBoveda::ClaveIncorrecta));
            assert_eq!(s.estado(), Estado::Bloqueada);
        }
        // El tercer fallo ya impone 1 s.
        assert_eq!(s.espera_restante(now), Duration::from_secs(1));
        assert!(matches!(
            s.unlock_job(z("x"), now),
            Err(ErrorServicio::Espera(d)) if d == Duration::from_secs(1)
        ));
        // Pasada la espera se puede volver a intentar.
        let despues = now.mas(Duration::from_millis(1001));
        assert!(s.espera_restante(despues).is_zero());
        let _ = s.unlock_job(z("x"), despues).unwrap();
        let _ = s.finish_unlock(Err(ErrorBoveda::ClaveIncorrecta), despues);
        assert_eq!(s.espera_restante(despues), Duration::from_secs(2));
    }

    #[test]
    fn mientras_desbloquea_otro_pedido_se_rechaza() {
        let now = t0();
        let mut almacen = AlmacenMemoria::default();
        almacen
            .save_header(
                &Cabecera {
                    formato: 1,
                    sal: [1; SAL_LEN],
                    kdf: ParametrosKdf {
                        m_kib: 64,
                        t: 1,
                        p: 1,
                    },
                    vk_envuelta: vec![1; 8],
                    vk_recuperacion: None,
                },
                0,
            )
            .unwrap();
        let mut s = ServicioBoveda::nuevo(almacen).unwrap();
        let _t = s.unlock_job(z("x"), now).unwrap();
        assert!(matches!(
            s.unlock_job(z("x"), now),
            Err(ErrorServicio::Ocupado)
        ));
        assert!(matches!(
            s.create_job(z(MAESTRA), false),
            Err(ErrorServicio::Ocupado)
        ));
        // Un fallo que no es de clave (p. ej. formato) no suma espera.
        let _ = s.finish_unlock(Err(ErrorBoveda::FormatoNoSoportado(9)), now);
        assert!(s.espera_restante(now).is_zero());
        assert_eq!(s.estado(), Estado::Bloqueada);
    }

    #[test]
    fn plazo_de_inactividad_exige_boveda_abierta_y_solo_de_1_a_60() {
        let _g = turno();
        let now = t0();
        let mut s = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();
        assert_eq!(s.inactividad_min(), 5);
        // Sin bóveda o bloqueada no se cambia (G11-09).
        assert_eq!(
            s.set_inactividad_min(60, now),
            Err(ErrorServicio::SinBoveda)
        );
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        assert_eq!(
            s.set_inactividad_min(0, now),
            Err(ErrorServicio::PlazoInvalido)
        );
        assert_eq!(
            s.set_inactividad_min(61, now),
            Err(ErrorServicio::PlazoInvalido)
        );
        s.set_inactividad_min(1, now).unwrap();
        s.set_inactividad_min(60, now).unwrap();
        assert_eq!(s.inactividad_min(), 60);
        s.lock_now();
        assert_eq!(s.set_inactividad_min(5, now), Err(ErrorServicio::Bloqueada));
        assert_eq!(s.inactividad_min(), 60);
    }

    #[test]
    fn debug_y_errores_no_llevan_datos() {
        let r = Resumen {
            id: 3,
            titulo: z("secreto-titulo"),
            usuario: z("secreto-usuario"),
            origen: z("https://secreto.example"),
            proveedor: None,
            passkey: None,
        };
        let texto = format!("{r:?}");
        assert!(!texto.contains("secreto"));
        let s = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();
        assert_eq!(format!("{s:?}"), "ServicioBoveda { estado: SinBoveda }");
    }

    #[test]
    fn los_avisos_se_apagan_sin_bandera_y_sobreviven() {
        let mut s = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();
        // Encendidos por omisión, sin bóveda siquiera.
        assert_eq!(
            s.avisos(),
            Avisos {
                ofrecer: true,
                sugerir: true,
                passkeys: true,
            }
        );
        let apagados = Avisos {
            ofrecer: false,
            sugerir: true,
            passkeys: false,
        };
        s.set_avisos(apagados).unwrap();
        assert_eq!(s.avisos(), apagados);
        let otra = ServicioBoveda::nuevo(s.almacen).unwrap();
        assert_eq!(otra.avisos(), apagados);
    }

    // --- con argon2id real (en fila) ----------------------------------------------------------

    #[test]
    fn los_sitios_en_nunca_quedan_ciegos_y_con_tope() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        assert!(!s.never_contains("https://ejemplo.com/entrar", now).unwrap());
        s.never_add("https://Ejemplo.com/otra?x=1", now).unwrap();
        s.never_add("https://ejemplo.com", now).unwrap();
        assert!(s.never_contains("https://ejemplo.com/entrar", now).unwrap());
        assert!(!s.never_contains("https://sub.ejemplo.com", now).unwrap());
        // Una sola marca, y no dice qué sitio es.
        let guardado = s.almacen.ajustes[AJUSTE_NUNCA].clone();
        assert_eq!(guardado.split(',').count(), 1);
        assert!(!guardado.contains("ejemplo"));
        // Al pasar el tope sale la más antigua.
        for i in 0..MAX_NUNCA {
            s.never_add(&format!("https://s{i}.example"), now).unwrap();
        }
        assert_eq!(
            s.almacen.ajustes[AJUSTE_NUNCA].split(',').count(),
            MAX_NUNCA
        );
        assert!(!s.never_contains("https://ejemplo.com", now).unwrap());
        assert!(s.never_contains("https://s0.example", now).unwrap());
        // Bloqueada no se consulta ni se anota.
        s.lock_now();
        assert_eq!(
            s.never_contains("https://s0.example", now),
            Err(ErrorServicio::Bloqueada)
        );
        assert_eq!(
            s.never_add("https://s0.example", now),
            Err(ErrorServicio::Bloqueada)
        );
        // Apagar y volver a encender el ofrecimiento olvida la lista.
        for ofrecer in [false, true] {
            s.set_avisos(Avisos {
                ofrecer,
                sugerir: true,
                passkeys: true,
            })
            .unwrap();
        }
        desbloquear(&mut s, now);
        assert!(!s.never_contains("https://s0.example", now).unwrap());
    }

    #[test]
    fn mirar_un_sitio_sin_actividad_no_aplaza_el_bloqueo() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        s.add(cred("https://ejemplo.com", "ana", "clave-a"), now)
            .unwrap();
        let limite = s.deadline();
        let despues = now.mas(Duration::from_secs(30));
        let halladas = s
            .for_origin_sin_actividad("https://ejemplo.com", despues)
            .unwrap();
        assert_eq!(halladas.len(), 1);
        s.never_contains("https://ejemplo.com", despues).unwrap();
        assert_eq!(s.deadline(), limite);
        s.for_origin("https://ejemplo.com", despues).unwrap();
        assert_ne!(s.deadline(), limite);
    }

    #[test]
    fn crear_bloquear_y_desbloquear_en_memoria() {
        let _g = turno();
        let now = t0();
        let (mut s, hoja) = crear(AlmacenMemoria::default(), false, now);
        assert!(hoja.is_none());
        assert!(s.deadline().is_some());
        // Ya existe: no se crea otra.
        s.lock_now();
        assert_eq!(s.estado(), Estado::Bloqueada);
        assert!(s.deadline().is_none());
        assert!(matches!(
            s.create_job(z(MAESTRA), false),
            Err(ErrorServicio::YaExiste)
        ));
        // Bloqueada: las operaciones se niegan.
        assert_eq!(s.list(now).unwrap_err(), ErrorServicio::Bloqueada);
        // Clave equivocada: vuelve a Bloqueada.
        let trabajo = s.unlock_job(z("otra frase distinta"), now).unwrap();
        let e = s.finish_unlock(trabajo(), now).unwrap_err();
        assert_eq!(e, ErrorServicio::Boveda(ErrorBoveda::ClaveIncorrecta));
        assert_eq!(s.estado(), Estado::Bloqueada);
        desbloquear(&mut s, now);
        // Abierta: no se vuelve a desbloquear.
        assert!(matches!(
            s.unlock_job(z(MAESTRA), now),
            Err(ErrorServicio::YaAbierta)
        ));
    }

    #[test]
    fn la_busqueda_por_sitio_comprueba_el_origen_descifrado_g11_10() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        let a = s
            .add(cred("https://ejemplo.com", "ana", "clave-a"), now)
            .unwrap();
        let b = s
            .add(cred("https://ejemplo.com", "beto", "clave-b"), now)
            .unwrap();
        let c = s
            .add(cred("https://otro.example", "carla", "clave-c"), now)
            .unwrap();
        assert_eq!(s.for_origin("https://ejemplo.com", now).unwrap().len(), 2);

        // Quien escribe en la base copia la etiqueta de `a` a la fila de otro sitio (`c`)...
        let etiqueta = s.almacen.elementos[&a].1;
        s.almacen.elementos.get_mut(&c).unwrap().1 = etiqueta;
        // ...y deja ilegible la fila `b` (su contenido pasa a ser el de `c`, atado a otro id).
        let ajeno = s.almacen.elementos[&c].0.clone();
        s.almacen.elementos.get_mut(&b).unwrap().0 = ajeno;

        let hallados = s.for_origin("https://ejemplo.com", now).unwrap();
        let ids: Vec<u64> = hallados.iter().map(|(id, _)| *id).collect();
        // Solo la fila propia: la de otro sitio no sale en el menú y la ilegible no tumba la lista.
        assert_eq!(ids, vec![a]);
        assert!(
            hallados
                .iter()
                .all(|(_, c)| &*c.origen == "https://ejemplo.com")
        );
    }

    #[test]
    fn crud_con_indice_ciego_en_memoria() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        let a = s
            .add(cred("https://Ejemplo.com/ruta?x=1", "ana", "clave-a"), now)
            .unwrap();
        let b = s
            .add(cred("https://ejemplo.com", "beto", "clave-b"), now)
            .unwrap();
        let c = s
            .add(cred("https://otro.example", "carla", "clave-c"), now)
            .unwrap();
        assert!(a < b && b < c);
        // El origen se guardó normalizado.
        assert_eq!(&*s.get(a, now).unwrap().origen, "https://ejemplo.com");
        assert_eq!(&*s.get(a, now).unwrap().contrasena, "clave-a");

        let lista = s.list(now).unwrap();
        assert_eq!(lista.ilegibles, 0);
        assert_eq!(lista.elementos.len(), 3);
        assert_eq!(&*lista.elementos[1].usuario, "beto");

        let del_sitio = s.for_origin("https://EJEMPLO.com/login", now).unwrap();
        let ids: Vec<u64> = del_sitio.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, vec![a, b]);
        assert!(
            s.for_origin("https://nada.example", now)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            s.for_origin("ftp://x", now).unwrap_err(),
            ErrorServicio::OrigenInvalido
        );

        // Actualizar mueve la credencial a otro origen.
        s.update(b, cred("https://otro.example", "beto", "nueva"), now)
            .unwrap();
        assert_eq!(&*s.get(b, now).unwrap().contrasena, "nueva");
        assert_eq!(s.for_origin("https://ejemplo.com", now).unwrap().len(), 1);
        assert_eq!(s.for_origin("https://otro.example", now).unwrap().len(), 2);
        assert_eq!(
            s.update(99, cred("https://x.example", "u", "p"), now),
            Err(ErrorServicio::NoEncontrado)
        );

        // Origen que no se puede normalizar: error y nada se guarda.
        assert_eq!(
            s.add(cred("no es una url", "u", "p"), now),
            Err(ErrorServicio::OrigenInvalido)
        );
        assert_eq!(s.list(now).unwrap().elementos.len(), 3);

        s.delete(a, now).unwrap();
        assert_eq!(s.delete(a, now), Err(ErrorServicio::NoEncontrado));
        assert_eq!(s.get(a, now).unwrap_err(), ErrorServicio::NoEncontrado);
        assert_eq!(s.list(now).unwrap().elementos.len(), 2);
    }

    #[test]
    fn inactividad_bloquea_y_las_operaciones_extienden_el_plazo() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        let limite = s.deadline().unwrap();
        assert_eq!(limite, now.instante + Duration::from_secs(300));
        // Usar el gestor corre el plazo.
        let a_los_4 = now.mas(Duration::from_secs(240));
        s.list(a_los_4).unwrap();
        assert_eq!(
            s.deadline().unwrap(),
            a_los_4.instante + Duration::from_secs(300)
        );
        // Antes del plazo no bloquea; al vencer, sí.
        assert!(!s.on_tick(now.mas(Duration::from_secs(500))));
        assert_eq!(s.estado(), Estado::Abierta);
        assert!(s.on_tick(now.mas(Duration::from_secs(541))));
        assert_eq!(s.estado(), Estado::Bloqueada);
        assert!(s.deadline().is_none());
        // Una operación tardía también encuentra la bóveda bloqueada.
        desbloquear(&mut s, now.mas(Duration::from_secs(542)));
        let tarde = now.mas(Duration::from_secs(542 + 301));
        assert_eq!(s.list(tarde).unwrap_err(), ErrorServicio::Bloqueada);
        assert_eq!(s.estado(), Estado::Bloqueada);
    }

    #[test]
    fn eventos_de_bloqueo_y_resultado_tardio_descartado() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        s.on_windows_session_locked();
        assert_eq!(s.estado(), Estado::Bloqueada);
        desbloquear(&mut s, now);
        s.on_persona_closed();
        assert_eq!(s.estado(), Estado::Bloqueada);
        // Se bloquea mientras la derivación corre: el resultado no abre nada.
        let trabajo = s.unlock_job(z(MAESTRA), now).unwrap();
        s.on_windows_session_locked();
        assert_eq!(s.estado(), Estado::Desbloqueando);
        assert_eq!(
            s.finish_unlock(trabajo(), now),
            Err(ErrorServicio::Cancelado)
        );
        assert_eq!(s.estado(), Estado::Bloqueada);
        desbloquear(&mut s, now);
    }

    #[test]
    fn cambiar_maestra_exige_la_actual_y_no_toca_elementos() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        let id = s.add(cred("https://a.example", "u", "p"), now).unwrap();
        // Con la actual equivocada: error, sin cambios, cuenta como fallo.
        let t = s
            .change_master_job(z("no es la actual"), z("maestra nueva larga"), false, now)
            .unwrap();
        assert!(matches!(
            s.change_master_job(z(MAESTRA), z("x"), false, now),
            Err(ErrorServicio::Ocupado)
        ));
        assert_eq!(
            s.finish_change_master(t(), now),
            Err(ErrorServicio::Boveda(ErrorBoveda::ClaveIncorrecta))
        );
        // Con la actual correcta.
        let t = s
            .change_master_job(z(MAESTRA), z("maestra nueva larga"), false, now)
            .unwrap();
        s.finish_change_master(t(), now).unwrap();
        assert_eq!(&*s.get(id, now).unwrap().contrasena, "p");
        // La vieja ya no abre; la nueva sí.
        s.lock_now();
        let t = s.unlock_job(z(MAESTRA), now).unwrap();
        assert!(s.finish_unlock(t(), now).is_err());
        let t = s
            .unlock_job(z("maestra nueva larga"), now.mas(Duration::from_secs(5)))
            .unwrap();
        s.finish_unlock(t(), now.mas(Duration::from_secs(5)))
            .unwrap();
        assert_eq!(&*s.get(id, now).unwrap().contrasena, "p");
    }

    #[test]
    fn hoja_de_recuperacion_al_crear_y_despues() {
        let _g = turno();
        let now = t0();
        let (mut s, hoja) = crear(AlmacenMemoria::default(), true, now);
        let texto = hoja.expect("se pidió hoja").texto();
        let id = s.add(cred("https://a.example", "u", "p"), now).unwrap();
        s.lock_now();
        // Código mal escrito: fallo de código.
        let t = s.unlock_with_recovery_job(z("no vale"), now).unwrap();
        assert!(s.finish_unlock(t(), now).is_err());
        let t = s.unlock_with_recovery_job(texto.clone(), now).unwrap();
        s.finish_unlock(t(), now).unwrap();
        assert_eq!(&*s.get(id, now).unwrap().usuario, "u");
        // Reemplazar la hoja: la anterior deja de valer.
        let nueva = s.add_recovery_sheet(now).unwrap().texto();
        assert_ne!(*texto, *nueva);
        s.lock_now();
        let t = s
            .unlock_with_recovery_job(texto, now.mas(Duration::from_secs(9)))
            .unwrap();
        assert!(
            s.finish_unlock(t(), now.mas(Duration::from_secs(9)))
                .is_err()
        );
        let t = s
            .unlock_with_recovery_job(nueva, now.mas(Duration::from_secs(30)))
            .unwrap();
        s.finish_unlock(t(), now.mas(Duration::from_secs(30)))
            .unwrap();
    }

    #[test]
    fn reautenticacion_de_un_solo_uso_con_vencimiento() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        s.add(cred("https://a.example", "u", "p"), now).unwrap();
        // Maestra equivocada: no hay token.
        let t = s
            .reauth_job(ClaveReauth::Maestra(z("equivocada equivocada")), now)
            .unwrap();
        assert_eq!(
            s.finish_reauth(t(), now).unwrap_err(),
            ErrorServicio::Boveda(ErrorBoveda::ClaveIncorrecta)
        );
        assert_eq!(s.estado(), Estado::Abierta);
        // Correcta: sirve una vez.
        let t = s.reauth_job(ClaveReauth::Maestra(z(MAESTRA)), now).unwrap();
        let token = s.finish_reauth(t(), now).unwrap();
        s.consume_reauth(token, true, now).unwrap();
        // Vence a los 60 s.
        let t = s.reauth_job(ClaveReauth::Maestra(z(MAESTRA)), now).unwrap();
        let token = s.finish_reauth(t(), now).unwrap();
        assert_eq!(
            s.consume_reauth(
                token,
                true,
                now.mas(REAUTH_VIGENCIA + Duration::from_secs(1))
            ),
            Err(ErrorServicio::ReautenticacionInvalida)
        );
        // Un token viejo no sirve si se emitió otro después.
        let t = s.reauth_job(ClaveReauth::Maestra(z(MAESTRA)), now).unwrap();
        let viejo = s.finish_reauth(t(), now).unwrap();
        let t = s.reauth_job(ClaveReauth::Maestra(z(MAESTRA)), now).unwrap();
        let nuevo = s.finish_reauth(t(), now).unwrap();
        assert_eq!(
            s.consume_reauth(viejo, true, now),
            Err(ErrorServicio::ReautenticacionInvalida)
        );
        // Y gastar uno inválido invalida también el vigente (un solo intento).
        assert_eq!(
            s.consume_reauth(nuevo, true, now),
            Err(ErrorServicio::ReautenticacionInvalida)
        );
    }

    #[test]
    fn borrar_la_boveda_exige_reautenticacion() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        s.add(cred("https://a.example", "u", "p"), now).unwrap();
        let t = s.reauth_job(ClaveReauth::Maestra(z(MAESTRA)), now).unwrap();
        let token = s.finish_reauth(t(), now).unwrap();
        // Token vencido: no borra nada.
        let tarde = now.mas(REAUTH_VIGENCIA + Duration::from_secs(1));
        assert_eq!(
            s.delete_vault(token, tarde),
            Err(ErrorServicio::ReautenticacionInvalida)
        );
        assert_eq!(s.list(tarde).unwrap().elementos.len(), 1);
        // Token vigente: borra todo y vuelve a SinBoveda.
        let t = s
            .reauth_job(ClaveReauth::Maestra(z(MAESTRA)), tarde)
            .unwrap();
        let token = s.finish_reauth(t(), tarde).unwrap();
        s.delete_vault(token, tarde).unwrap();
        assert_eq!(s.estado(), Estado::SinBoveda);
        assert!(s.into_almacen().header().unwrap().is_none());
    }

    // --- PIN ----------------------------------------------------------------------------------

    const PIN: &str = "482913";

    fn poner_pin<S: VaultStorage>(s: &mut ServicioBoveda<S>, pin: &str, now: Momento) {
        let t = s.set_pin_job(z(MAESTRA), z(pin), now).unwrap();
        s.finish_set_pin(t(), now).unwrap();
    }

    fn con_pin<S: VaultStorage>(
        s: &mut ServicioBoveda<S>,
        pin: &str,
        now: Momento,
    ) -> Resultado<()> {
        let t = s.unlock_with_pin_job(z(pin), now)?;
        s.finish_unlock_with_pin(t(), now)
    }

    #[test]
    fn el_pin_vuelve_a_abrir_tras_una_pausa_y_no_tras_un_cierre() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        let id = s.add(cred("https://a.example", "u", "p"), now).unwrap();
        assert_eq!(s.estado_pin(), EstadoPin::default());
        // Sin PIN, bloquear pide la clave maestra.
        s.lock_now();
        assert_eq!(
            con_pin(&mut s, PIN, now),
            Err(ErrorServicio::PinNoDisponible)
        );
        desbloquear(&mut s, now);
        poner_pin(&mut s, PIN, now);
        let listo = EstadoPin {
            puesto: true,
            listo: true,
        };
        assert_eq!(s.estado_pin(), listo);
        // Pausas: por inactividad, manual y al bloquear Windows.
        s.lock_now();
        assert_eq!(s.estado(), Estado::Bloqueada);
        assert!(s.get(id, now).is_err());
        con_pin(&mut s, PIN, now).unwrap();
        assert_eq!(s.get(id, now).unwrap().contrasena.as_str(), "p");
        s.on_windows_session_locked();
        con_pin(&mut s, PIN, now).unwrap();
        let tarde = now.mas(Duration::from_secs(3600));
        assert!(s.on_tick(tarde));
        con_pin(&mut s, PIN, tarde).unwrap();
        // Cerrar del todo, o cerrar la persona: solo la clave maestra.
        for cierre in [
            ServicioBoveda::close as fn(&mut ServicioBoveda<AlmacenMemoria>),
            ServicioBoveda::on_persona_closed,
        ] {
            cierre(&mut s);
            let puesto = EstadoPin {
                puesto: true,
                listo: false,
            };
            assert_eq!(s.estado_pin(), puesto);
            assert_eq!(
                con_pin(&mut s, PIN, tarde),
                Err(ErrorServicio::PinNoDisponible)
            );
            desbloquear(&mut s, tarde);
            assert_eq!(s.estado_pin(), listo);
        }
        // Tras reiniciar el programa también hace falta la maestra la primera vez.
        let mut s = ServicioBoveda::nuevo(s.into_almacen()).unwrap();
        assert!(s.estado_pin().puesto && !s.estado_pin().listo);
        desbloquear(&mut s, tarde);
        s.lock_now();
        con_pin(&mut s, PIN, tarde).unwrap();
        // Quitarlo lo olvida todo.
        s.clear_pin(tarde).unwrap();
        assert_eq!(s.estado_pin(), EstadoPin::default());
        s.lock_now();
        assert!(con_pin(&mut s, PIN, tarde).is_err());
        assert!(s.clear_pin(tarde).is_err(), "bloqueada no se toca");
    }

    #[test]
    fn cinco_pin_equivocados_cierran_la_boveda() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        poner_pin(&mut s, PIN, now);
        s.lock_now();
        for quedan in (1..PIN_INTENTOS).rev() {
            assert_eq!(
                con_pin(&mut s, "000001", now),
                Err(ErrorServicio::PinIncorrecto(quedan))
            );
        }
        // Uno bueno a tiempo empieza la cuenta otra vez.
        con_pin(&mut s, PIN, now).unwrap();
        // También cuentan los equivocados al pedir ver una contraseña.
        for quedan in (1..PIN_INTENTOS).rev() {
            let t = s.reauth_job(ClaveReauth::Pin(z("000001")), now).unwrap();
            assert_eq!(
                s.finish_reauth(t(), now).unwrap_err(),
                ErrorServicio::PinIncorrecto(quedan)
            );
        }
        let t = s.reauth_job(ClaveReauth::Pin(z("000001")), now).unwrap();
        assert_eq!(
            s.finish_reauth(t(), now).unwrap_err(),
            ErrorServicio::PinNoDisponible
        );
        assert_eq!(s.estado(), Estado::Bloqueada);
        assert_eq!(
            con_pin(&mut s, PIN, now),
            Err(ErrorServicio::PinNoDisponible)
        );
        // Los fallos del PIN no le suman espera a la clave maestra.
        assert!(s.espera_restante(now).is_zero());
        desbloquear(&mut s, now);
    }

    #[test]
    fn el_pin_no_alcanza_para_lo_que_exige_la_maestra() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        s.add(cred("https://a.example", "u", "p"), now).unwrap();
        poner_pin(&mut s, PIN, now);
        let token = |s: &mut ServicioBoveda<AlmacenMemoria>| {
            let t = s.reauth_job(ClaveReauth::Pin(z(PIN)), now).unwrap();
            s.finish_reauth(t(), now).unwrap()
        };
        // Ver una contraseña, sí.
        let vale = token(&mut s);
        s.consume_reauth(vale, false, now).unwrap();
        // Exportar o borrar la bóveda, no.
        let vale = token(&mut s);
        assert_eq!(
            s.consume_reauth(vale, true, now),
            Err(ErrorServicio::ReautenticacionInvalida)
        );
        let vale = token(&mut s);
        assert_eq!(
            s.delete_vault(vale, now),
            Err(ErrorServicio::ReautenticacionInvalida)
        );
        assert_eq!(s.list(now).unwrap().elementos.len(), 1);
    }

    #[test]
    fn poner_un_pin_exige_la_maestra_y_un_pin_que_sirva() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        for malo in ["123456", "1234", MAESTRA] {
            assert!(matches!(
                s.set_pin_job(z(MAESTRA), z(malo), now),
                Err(ErrorServicio::Boveda(ErrorBoveda::PinInvalido))
            ));
        }
        let t = s.set_pin_job(z("no es la maestra"), z(PIN), now).unwrap();
        assert_eq!(
            s.finish_set_pin(t(), now),
            Err(ErrorServicio::Boveda(ErrorBoveda::ClaveIncorrecta))
        );
        assert_eq!(s.estado_pin(), EstadoPin::default());
        // Lo guardado no lleva el PIN.
        poner_pin(&mut s, PIN, now);
        let guardado = s.almacen.setting(AJUSTE_PIN).unwrap().unwrap();
        assert!(!guardado.is_empty() && !guardado.contains(PIN));
        // Un bloqueo mientras se pone lo descarta.
        let t = s.set_pin_job(z(MAESTRA), z("593817"), now).unwrap();
        s.lock_now();
        assert_eq!(s.finish_set_pin(t(), now), Err(ErrorServicio::Cancelado));
        assert_eq!(s.almacen.setting(AJUSTE_PIN).unwrap().unwrap(), guardado);
    }

    #[test]
    fn el_pin_sigue_tras_rotar_la_clave_interna_y_cambia_desde_otra_ventana() {
        let _g = turno();
        let now = t0();
        let (mut s, _) = crear(AlmacenMemoria::default(), false, now);
        let id = s.add(cred("https://a.example", "u", "p"), now).unwrap();
        poner_pin(&mut s, PIN, now);
        let t = s
            .change_master_job(z(MAESTRA), z("otra maestra bien larga"), true, now)
            .unwrap();
        s.finish_change_master(t(), now).unwrap();
        s.lock_now();
        con_pin(&mut s, PIN, now).unwrap();
        assert_eq!(s.get(id, now).unwrap().contrasena.as_str(), "p");
        // Otra ventana lo quitó (o lo cambió): el atajo de aquí ya no vale.
        s.lock_now();
        s.almacen.set_setting(AJUSTE_PIN, "").unwrap();
        assert_eq!(
            con_pin(&mut s, PIN, now),
            Err(ErrorServicio::PinNoDisponible)
        );
        // Algo alterado a mano en la base no abre nada: se olvida.
        s.almacen.set_setting(AJUSTE_PIN, "00ff").unwrap();
        let t = s.unlock_job(z("otra maestra bien larga"), now).unwrap();
        s.finish_unlock(t(), now).unwrap();
        assert_eq!(s.estado_pin(), EstadoPin::default());
        assert_eq!(s.almacen.setting(AJUSTE_PIN).unwrap().unwrap(), "");
    }

    // --- con tn_store::Store ------------------------------------------------------------------

    struct Archivo(std::path::PathBuf);

    impl Archivo {
        fn nuevo(nombre: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "tn-app-boveda-{nombre}-{}-{}",
                std::process::id(),
                Momento::ahora().unix_ms
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn base(&self) -> std::path::PathBuf {
            self.0.join("datos.db")
        }
    }

    impl Drop for Archivo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn con_la_base_real_persiste_y_se_reabre() {
        let _g = turno();
        let now = t0();
        let dir = Archivo::nuevo("persiste");
        let store = Store::open(&dir.base()).unwrap();
        let (mut s, hoja) = crear(store, true, now);
        let id = s
            .add(cred("https://sitio.example:8443", "ana", "clave-ana"), now)
            .unwrap();
        s.add(cred("https://sitio.example", "beto", "clave-beto"), now)
            .unwrap();
        assert!(hoja.is_some());
        drop(s);

        // Una base nueva sobre el mismo archivo: arranca bloqueada, con los datos cifrados.
        let store = Store::open(&dir.base()).unwrap();
        let mut s = ServicioBoveda::nuevo(store).unwrap();
        assert_eq!(s.estado(), Estado::Bloqueada);
        desbloquear(&mut s, now);
        assert_eq!(s.list(now).unwrap().elementos.len(), 2);
        let c = s.get(id, now).unwrap();
        assert_eq!(
            (c.usuario.as_str(), c.contrasena.as_str()),
            ("ana", "clave-ana")
        );
        let por_origen = s.for_origin("https://sitio.example:8443/x", now).unwrap();
        assert_eq!(por_origen.len(), 1);
        assert_eq!(por_origen[0].0, id);

        // Cambiar la maestra se guarda en la base y la fecha de creación se conserva.
        let t = s
            .change_master_job(z(MAESTRA), z("otra maestra larga"), false, now)
            .unwrap();
        s.finish_change_master(t(), now.mas(Duration::from_secs(10)))
            .unwrap();
        let almacen = s.into_almacen();
        let meta = almacen.vault_meta().unwrap().unwrap();
        assert_eq!(meta.created_at, now.unix_ms);
        assert_eq!(meta.master_changed_at, now.unix_ms + 10_000);
        let mut s = ServicioBoveda::nuevo(almacen).unwrap();
        let t = s.unlock_job(z("otra maestra larga"), now).unwrap();
        s.finish_unlock(t(), now).unwrap();
        assert_eq!(s.get(id, now).unwrap().usuario.as_str(), "ana");

        // Borrar elemento y la bóveda entera en la base real.
        s.delete(id, now).unwrap();
        let t = s
            .reauth_job(ClaveReauth::Maestra(z("otra maestra larga")), now)
            .unwrap();
        let token = s.finish_reauth(t(), now).unwrap();
        s.delete_vault(token, now).unwrap();
        let almacen = s.into_almacen();
        assert!(almacen.vault_meta().unwrap().is_none());
        assert!(almacen.vault_items().unwrap().0.is_empty());
    }

    #[test]
    fn la_base_no_guarda_nada_legible() {
        let _g = turno();
        let now = t0();
        let dir = Archivo::nuevo("opaco");
        let (mut s, _) = crear(Store::open(&dir.base()).unwrap(), false, now);
        s.add(
            cred(
                "https://visible-no.example",
                "usuario-secreto",
                "clave-secreta",
            ),
            now,
        )
        .unwrap();
        drop(s);
        // Buscar el texto en el archivo (y en su registro WAL si existe).
        for entrada in std::fs::read_dir(&dir.0).unwrap() {
            let bytes = std::fs::read(entrada.unwrap().path()).unwrap();
            for aguja in ["usuario-secreto", "clave-secreta", "visible-no.example"] {
                assert!(
                    !bytes.windows(aguja.len()).any(|w| w == aguja.as_bytes()),
                    "texto en claro en la base"
                );
            }
        }
    }

    // --- varias ventanas, intentos y rotación (informe G11) ---------------------------------------

    fn cabecera_falsa() -> Cabecera {
        Cabecera {
            formato: 1,
            sal: [1; SAL_LEN],
            kdf: ParametrosKdf {
                m_kib: 64,
                t: 1,
                p: 1,
            },
            vk_envuelta: vec![1; 8],
            vk_recuperacion: None,
        }
    }

    #[test]
    fn g11_07_el_cambio_de_clave_de_otra_ventana_no_se_deshace() {
        let _g = turno();
        let now = t0();
        let dir = Archivo::nuevo("dos-ventanas");
        let (mut a, _) = crear(Store::open(&dir.base()).unwrap(), false, now);
        let id = a.add(cred("https://a.example", "u", "p"), now).unwrap();
        // La ventana B abre la misma bóveda con la clave actual.
        let mut b = ServicioBoveda::nuevo(Store::open(&dir.base()).unwrap()).unwrap();
        desbloquear(&mut b, now);
        // B prepara su propio cambio de clave... y A cambia la suya primero.
        let tb = b
            .change_master_job(z(MAESTRA), z("clave de la ventana B"), false, now)
            .unwrap();
        let ta = a
            .change_master_job(z(MAESTRA), z("clave de la ventana A"), false, now)
            .unwrap();
        a.finish_change_master(ta(), now).unwrap();
        // El de B ya no vale: se bloquea y no pisa la cabecera de A.
        assert_eq!(
            b.finish_change_master(tb(), now),
            Err(ErrorServicio::Bloqueada)
        );
        assert_eq!(b.estado(), Estado::Bloqueada);
        // Generar una hoja desde B, que sigue viendo la cabecera vieja, tampoco la revierte.
        let mut c = ServicioBoveda::nuevo(Store::open(&dir.base()).unwrap()).unwrap();
        let t = c.unlock_job(z("clave de la ventana A"), now).unwrap();
        c.finish_unlock(t(), now).unwrap();
        assert_eq!(&*c.get(id, now).unwrap().contrasena, "p");
        // La clave vieja ya no abre, en ninguna ventana.
        let t = b.unlock_job(z(MAESTRA), now).unwrap();
        assert!(b.finish_unlock(t(), now).is_err());
    }

    #[test]
    fn g11_07_una_ventana_abierta_se_bloquea_si_otra_cambia_la_clave() {
        let _g = turno();
        let now = t0();
        let dir = Archivo::nuevo("dos-ventanas-bloqueo");
        let (mut a, _) = crear(Store::open(&dir.base()).unwrap(), false, now);
        let mut b = ServicioBoveda::nuevo(Store::open(&dir.base()).unwrap()).unwrap();
        desbloquear(&mut b, now);
        let t = a
            .change_master_job(z(MAESTRA), z("clave nueva de A"), false, now)
            .unwrap();
        a.finish_change_master(t(), now).unwrap();
        // B, con la cabecera vieja en memoria, ya no genera hojas ni lee: se bloquea.
        assert_eq!(
            b.add_recovery_sheet(now).unwrap_err(),
            ErrorServicio::Bloqueada
        );
        assert_eq!(b.estado(), Estado::Bloqueada);
        assert!(a.add_recovery_sheet(now).is_ok());
    }

    #[test]
    fn g11_07_borrar_la_boveda_en_otra_ventana_la_deja_sin_boveda_aqui() {
        let _g = turno();
        let now = t0();
        let dir = Archivo::nuevo("dos-ventanas-borrar");
        let (mut a, _) = crear(Store::open(&dir.base()).unwrap(), false, now);
        let mut b = ServicioBoveda::nuevo(Store::open(&dir.base()).unwrap()).unwrap();
        desbloquear(&mut b, now);
        let t = a.reauth_job(ClaveReauth::Maestra(z(MAESTRA)), now).unwrap();
        let token = a.finish_reauth(t(), now).unwrap();
        a.delete_vault(token, now).unwrap();
        assert_eq!(b.list(now).unwrap_err(), ErrorServicio::SinBoveda);
        assert_eq!(b.estado(), Estado::SinBoveda);
    }

    #[test]
    fn g11_08_los_intentos_sobreviven_al_reinicio_y_se_comparten() {
        let now = t0();
        let dir = Archivo::nuevo("intentos");
        let mut almacen = Store::open(&dir.base()).unwrap();
        almacen.save_header(&cabecera_falsa(), 0).unwrap();
        let mut a = ServicioBoveda::nuevo(almacen).unwrap();
        // Otra ventana, ya abierta antes de los fallos.
        let mut otra = ServicioBoveda::nuevo(Store::open(&dir.base()).unwrap()).unwrap();
        for _ in 0..3 {
            let _t = a.unlock_job(z("x"), now).unwrap();
            let _ = a.finish_unlock(Err(ErrorBoveda::ClaveIncorrecta), now);
        }
        assert_eq!(a.espera_restante(now), Duration::from_secs(1));
        // Reiniciar el navegador no reinicia la cuenta: servicio nuevo, misma base.
        drop(a);
        let mut b = ServicioBoveda::nuevo(Store::open(&dir.base()).unwrap()).unwrap();
        assert!(matches!(
            b.unlock_job(z("x"), now),
            Err(ErrorServicio::Espera(d)) if d == Duration::from_secs(1)
        ));
        // La otra ventana también ve la espera.
        assert!(matches!(
            otra.unlock_job(z("x"), now),
            Err(ErrorServicio::Espera(_))
        ));
        // Pasado el plazo se puede volver a intentar.
        let despues = now.mas(Duration::from_millis(1500));
        let _t = b.unlock_job(z("x"), despues).unwrap();
        let _ = b.finish_unlock(Err(ErrorBoveda::ClaveIncorrecta), despues);
        assert_eq!(b.espera_restante(despues), Duration::from_secs(2));
    }

    #[test]
    fn g11_09_el_plazo_elegido_se_guarda() {
        let _g = turno();
        let now = t0();
        let dir = Archivo::nuevo("plazo");
        let (mut s, _) = crear(Store::open(&dir.base()).unwrap(), false, now);
        s.set_inactividad_min(15, now).unwrap();
        drop(s);
        let s = ServicioBoveda::nuevo(Store::open(&dir.base()).unwrap()).unwrap();
        assert_eq!(s.inactividad_min(), 15);
    }

    #[test]
    fn g11_05_rotar_la_vk_invalida_la_copia_anterior() {
        let _g = turno();
        let now = t0();
        let dir = Archivo::nuevo("rotar");
        let (mut s, hoja) = crear(Store::open(&dir.base()).unwrap(), true, now);
        let texto_hoja = hoja.expect("hoja").texto();
        let a = s.add(cred("https://a.example", "ana", "pa"), now).unwrap();
        let b = s.add(cred("https://b.example", "beto", "pb"), now).unwrap();
        // La «copia anterior de la carpeta»: cabecera y elementos de antes de rotar.
        let copia = Store::open(&dir.base()).unwrap();
        let cabecera_vieja = VaultStorage::header(&copia).unwrap().unwrap();
        let elementos_viejos = VaultStorage::items(&copia).unwrap().0;
        drop(copia);

        let t = s
            .change_master_job(z(MAESTRA), z("clave maestra renovada"), true, now)
            .unwrap();
        s.finish_change_master(t(), now).unwrap();
        // Sigue abierta y lee con la VK nueva; el índice de origen se recalculó.
        assert_eq!(&*s.get(a, now).unwrap().contrasena, "pa");
        assert_eq!(s.for_origin("https://b.example", now).unwrap().len(), 1);
        assert_eq!(s.for_origin("https://a.example", now).unwrap()[0].0, a);
        // Con la copia vieja y la clave vieja se abre la VK vieja, pero ya no sirve para
        // ningún elemento que hay hoy en la base.
        let vieja = Boveda::abrir(MAESTRA, &cabecera_vieja).unwrap();
        let hoy = VaultStorage::items(&Store::open(&dir.base()).unwrap())
            .unwrap()
            .0;
        assert_eq!(hoy.len(), 2);
        for (id, elemento) in &hoy {
            assert!(vieja.descifrar_elemento(*id, elemento).is_err());
        }
        // Lo que sí quedó igual es el contenido cifrado: solo cambiaron las IK envueltas.
        for ((_, antes), (_, ahora)) in elementos_viejos.iter().zip(&hoy) {
            assert_eq!(antes.datos, ahora.datos);
            assert_ne!(antes.ik_envuelta, ahora.ik_envuelta);
        }
        // La hoja de recuperación anterior dejó de servir; la clave nueva abre y la vieja no.
        s.lock_now();
        let t = s.unlock_with_recovery_job(z(&texto_hoja), now).unwrap();
        assert!(s.finish_unlock(t(), now).is_err());
        let t = s
            .unlock_job(z(MAESTRA), now.mas(Duration::from_secs(5)))
            .unwrap();
        assert!(
            s.finish_unlock(t(), now.mas(Duration::from_secs(5)))
                .is_err()
        );
        let tarde = now.mas(Duration::from_secs(30));
        let t = s.unlock_job(z("clave maestra renovada"), tarde).unwrap();
        s.finish_unlock(t(), tarde).unwrap();
        assert_eq!(&*s.get(b, tarde).unwrap().contrasena, "pb");
        // Y se pueden seguir añadiendo elementos con la VK nueva.
        let c = s
            .add(cred("https://c.example", "carla", "pc"), tarde)
            .unwrap();
        assert_eq!(&*s.get(c, tarde).unwrap().contrasena, "pc");
    }
}

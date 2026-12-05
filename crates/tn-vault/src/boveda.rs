//! Jerarquía de claves en memoria: maestra → KEK → VK → IK por elemento.
//!
//! API pura: recibe y devuelve bytes; quien guarda en disco (`tn-store`) y decide cuándo bloquear
//! (`tn-app`) vive fuera de este crate. Descartar la `Boveda` (soltarla) la bloquea: la VK y la
//! subclave del índice se borran de la memoria.

use std::fmt;

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::credencial::Credencial;
use crate::error::{ErrorBoveda, Resultado};
use crate::kdf::{
    PARAMETROS_ACTUALES, ParametrosKdf, SAL_LEN, TOPES, Topes, derivar_kek, exigir_largo, sal_nueva,
};
use crate::recuperacion::ClaveRecuperacion;
use crate::secret::{Secreto32, SecretoBytes};
use crate::sello::{
    AAD_ELEMENTO, AAD_IK, AAD_VK, AAD_VK_RECUP, VERSION_FORMATO, aad, abrir, sellar,
};

/// Información de HKDF de la subclave del índice ciego (una clave nunca sirve para dos usos).
const INFO_INDICE: &[u8] = b"tn-vault/1/indice-ciego";
/// Largo de la etiqueta de origen: HMAC-SHA-256 recortado a 16 bytes.
pub const ETIQUETA_ORIGEN_LEN: usize = 16;

/// Lo que se guarda de la bóveda (todo cifrado o público): sal, parámetros y VK envuelta.
/// Cabe tal cual en la fila única de `vault_meta` y en `vault_recup`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cabecera {
    pub formato: u8,
    pub sal: [u8; SAL_LEN],
    pub kdf: ParametrosKdf,
    /// VK envuelta con la KEK de la clave maestra.
    pub vk_envuelta: Vec<u8>,
    /// VK envuelta con la clave de la hoja de recuperación, si se generó.
    pub vk_recuperacion: Option<Vec<u8>>,
}

/// Elemento cifrado listo para guardar: IK envuelta con la VK y contenido cifrado con la IK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementoCifrado {
    pub ik_envuelta: Vec<u8>,
    pub datos: Vec<u8>,
}

/// Un elemento después de rotar la VK: su IK vuelve a envolverse y su índice de origen se
/// recalcula con la subclave nueva. Los datos cifrados no cambian.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementoRotado {
    pub id: u64,
    /// La IK envuelta que tenía (con la VK anterior), para comprobar que no cambió.
    pub ik_envuelta_anterior: Vec<u8>,
    pub ik_envuelta: Vec<u8>,
    pub etiqueta: [u8; ETIQUETA_ORIGEN_LEN],
}

/// Resultado de [`Boveda::rotar_clave`].
#[derive(Debug)]
pub struct Rotacion {
    /// La bóveda con la VK nueva.
    pub boveda: Boveda,
    /// Cabecera nueva: sal nueva, VK nueva envuelta con la maestra nueva y **sin** hoja de
    /// recuperación (la anterior envolvía la VK vieja y ya no abre nada).
    pub cabecera: Cabecera,
    pub elementos: Vec<ElementoRotado>,
    /// Elementos que no se pudieron leer (dañados): se dejan como están.
    pub ilegibles: usize,
}

/// Bóveda desbloqueada. Sin `Clone` ni contenido en `Debug`.
pub struct Boveda {
    vk: Secreto32,
    clave_indice: Secreto32,
}

impl fmt::Debug for Boveda {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Boveda(***)")
    }
}

/// Parámetros de trabajo; las pruebas usan unos diminutos mediante las funciones `_con`.
#[derive(Clone, Copy)]
pub(crate) struct Ajuste {
    pub params: ParametrosKdf,
    pub topes: Topes,
}

pub(crate) const AJUSTE_REAL: Ajuste = Ajuste {
    params: PARAMETROS_ACTUALES,
    topes: TOPES,
};

fn clave_indice_desde(vk: &Secreto32) -> Resultado<Secreto32> {
    let hk = Hkdf::<Sha256>::new(None, vk.bytes());
    let mut salida = [0u8; 32];
    hk.expand(INFO_INDICE, &mut salida)
        .map_err(|_| ErrorBoveda::Interno)?;
    Ok(Secreto32::desde(&mut salida))
}

pub(crate) fn desde_vk(vk: Secreto32) -> Resultado<Boveda> {
    let clave_indice = clave_indice_desde(&vk)?;
    Ok(Boveda { vk, clave_indice })
}

pub(crate) fn abrir_vk(kek: &Secreto32, etiqueta: &[u8], envuelta: &[u8]) -> Resultado<Secreto32> {
    // Cualquier fallo al abrir la VK significa clave equivocada (o bóveda alterada): no se distingue.
    let claro = abrir(kek, &aad(etiqueta, None), envuelta).map_err(|e| match e {
        ErrorBoveda::FormatoNoSoportado(v) => ErrorBoveda::FormatoNoSoportado(v),
        _ => ErrorBoveda::ClaveIncorrecta,
    })?;
    Secreto32::desde_trozo(claro.como_bytes()).map_err(|_| ErrorBoveda::ClaveIncorrecta)
}

impl Boveda {
    pub(crate) fn vk(&self) -> &Secreto32 {
        &self.vk
    }

    /// Crea una bóveda nueva con una clave maestra (mínimo 12 caracteres). Con `con_recuperacion`
    /// también devuelve la hoja de recuperación, que se muestra una sola vez.
    pub fn crear(
        maestra: &str,
        con_recuperacion: bool,
    ) -> Result<(Self, Cabecera, Option<ClaveRecuperacion>), ErrorBoveda> {
        Self::crear_con(maestra, con_recuperacion, &AJUSTE_REAL)
    }

    pub(crate) fn crear_con(
        maestra: &str,
        con_recuperacion: bool,
        ajuste: &Ajuste,
    ) -> Result<(Self, Cabecera, Option<ClaveRecuperacion>), ErrorBoveda> {
        exigir_largo(maestra)?;
        let sal = sal_nueva()?;
        let kek = derivar_kek(maestra, &sal, &ajuste.params, &ajuste.topes)?;
        let vk = Secreto32::aleatorio()?;
        let vk_envuelta = sellar(&kek, &aad(AAD_VK, None), vk.bytes())?;
        let (vk_recuperacion, hoja) = if con_recuperacion {
            let hoja = ClaveRecuperacion::nueva()?;
            let env = sellar(&hoja.kek_envoltura()?, &aad(AAD_VK_RECUP, None), vk.bytes())?;
            (Some(env), Some(hoja))
        } else {
            (None, None)
        };
        let cabecera = Cabecera {
            formato: VERSION_FORMATO,
            sal,
            kdf: ajuste.params,
            vk_envuelta,
            vk_recuperacion,
        };
        Ok((desde_vk(vk)?, cabecera, hoja))
    }

    /// Desbloquea con la clave maestra. Valida los parámetros guardados contra los topes.
    pub fn abrir(maestra: &str, cabecera: &Cabecera) -> Result<Self, ErrorBoveda> {
        Self::abrir_con(maestra, cabecera, &TOPES)
    }

    pub(crate) fn abrir_con(
        maestra: &str,
        cabecera: &Cabecera,
        topes: &Topes,
    ) -> Result<Self, ErrorBoveda> {
        comprobar_formato(cabecera)?;
        let kek = derivar_kek(maestra, &cabecera.sal, &cabecera.kdf, topes)?;
        desde_vk(abrir_vk(&kek, AAD_VK, &cabecera.vk_envuelta)?)
    }

    /// Desbloquea con la hoja de recuperación (texto tolerante a espacios, guiones y minúsculas).
    pub fn abrir_con_recuperacion(codigo: &str, cabecera: &Cabecera) -> Result<Self, ErrorBoveda> {
        comprobar_formato(cabecera)?;
        let env = cabecera
            .vk_recuperacion
            .as_deref()
            .ok_or(ErrorBoveda::SinRecuperacion)?;
        let hoja = ClaveRecuperacion::desde_texto(codigo)?;
        desde_vk(abrir_vk(&hoja.kek_envoltura()?, AAD_VK_RECUP, env)?)
    }

    /// Cambia la clave maestra: sal nueva, KEK nueva y VK re-envuelta. Los elementos no se tocan
    /// (la VK es la misma) y la hoja de recuperación sigue valiendo. Devuelve la cabecera nueva.
    pub fn cambiar_maestra(&self, nueva: &str, actual: &Cabecera) -> Result<Cabecera, ErrorBoveda> {
        self.cambiar_maestra_con(nueva, actual, &AJUSTE_REAL)
    }

    pub(crate) fn cambiar_maestra_con(
        &self,
        nueva: &str,
        actual: &Cabecera,
        ajuste: &Ajuste,
    ) -> Result<Cabecera, ErrorBoveda> {
        exigir_largo(nueva)?;
        let sal = sal_nueva()?;
        let kek = derivar_kek(nueva, &sal, &ajuste.params, &ajuste.topes)?;
        Ok(Cabecera {
            formato: VERSION_FORMATO,
            sal,
            kdf: ajuste.params,
            vk_envuelta: sellar(&kek, &aad(AAD_VK, None), self.vk.bytes())?,
            vk_recuperacion: actual.vk_recuperacion.clone(),
        })
    }

    /// Rota la clave de la bóveda (VK) al cambiar la clave maestra: VK nueva al azar, sal y KEK
    /// nuevas, cada IK vuelta a envolver con la VK nueva y el índice de origen recalculado con
    /// la subclave nueva. El contenido cifrado de cada elemento no se toca (es barato). Quien
    /// tenga una copia anterior de la base ya no puede abrir nada con la clave vieja, porque la
    /// VK que abría las IK dejó de existir. La hoja de recuperación anterior deja de servir: la
    /// cabecera nueva no trae ninguna y hay que generar otra. Los elementos que no se pueden
    /// leer se saltan y se cuentan.
    pub fn rotar_clave(
        &self,
        nueva_maestra: &str,
        elementos: &[(u64, ElementoCifrado)],
    ) -> Result<Rotacion, ErrorBoveda> {
        self.rotar_clave_con(nueva_maestra, elementos, &AJUSTE_REAL)
    }

    pub(crate) fn rotar_clave_con(
        &self,
        nueva_maestra: &str,
        elementos: &[(u64, ElementoCifrado)],
        ajuste: &Ajuste,
    ) -> Result<Rotacion, ErrorBoveda> {
        exigir_largo(nueva_maestra)?;
        let sal = sal_nueva()?;
        let kek = derivar_kek(nueva_maestra, &sal, &ajuste.params, &ajuste.topes)?;
        let vk = Secreto32::aleatorio()?;
        let cabecera = Cabecera {
            formato: VERSION_FORMATO,
            sal,
            kdf: ajuste.params,
            vk_envuelta: sellar(&kek, &aad(AAD_VK, None), vk.bytes())?,
            vk_recuperacion: None,
        };
        let nueva = desde_vk(vk)?;
        let mut rotados = Vec::with_capacity(elementos.len());
        let mut ilegibles = 0usize;
        for (id, elemento) in elementos {
            match self.rotar_elemento(&nueva, *id, elemento) {
                Ok(r) => rotados.push(r),
                Err(_) => ilegibles += 1,
            }
        }
        Ok(Rotacion {
            boveda: nueva,
            cabecera,
            elementos: rotados,
            ilegibles,
        })
    }

    fn rotar_elemento(
        &self,
        nueva: &Boveda,
        id: u64,
        elemento: &ElementoCifrado,
    ) -> Resultado<ElementoRotado> {
        let ik_claro = abrir(&self.vk, &aad(AAD_IK, Some(id)), &elemento.ik_envuelta)?;
        let ik = Secreto32::desde_trozo(ik_claro.como_bytes())?;
        // El origen sale del contenido: sin él no se puede recalcular el índice.
        let claro = abrir(&ik, &aad(AAD_ELEMENTO, Some(id)), &elemento.datos)?;
        let credencial = Credencial::desde_bytes(claro.como_bytes())?;
        Ok(ElementoRotado {
            id,
            ik_envuelta_anterior: elemento.ik_envuelta.clone(),
            ik_envuelta: sellar(&nueva.vk, &aad(AAD_IK, Some(id)), ik.bytes())?,
            etiqueta: nueva.etiqueta_origen(&credencial.origen)?,
        })
    }

    /// Añade (o reemplaza) la hoja de recuperación de una bóveda ya creada. Devuelve la cabecera
    /// nueva y la hoja, que se muestra una sola vez.
    pub fn con_recuperacion(
        &self,
        actual: &Cabecera,
    ) -> Result<(Cabecera, ClaveRecuperacion), ErrorBoveda> {
        let hoja = ClaveRecuperacion::nueva()?;
        let env = sellar(
            &hoja.kek_envoltura()?,
            &aad(AAD_VK_RECUP, None),
            self.vk.bytes(),
        )?;
        let mut cab = actual.clone();
        cab.vk_recuperacion = Some(env);
        Ok((cab, hoja))
    }

    /// Cifra un elemento: IK nueva al azar, envuelta con la VK, y contenido cifrado con la IK.
    /// Cada llamada usa IK y nonces nuevos, también al recifrar el mismo elemento.
    pub fn cifrar_elemento(&self, id: u64, claro: &[u8]) -> Result<ElementoCifrado, ErrorBoveda> {
        let ik = Secreto32::aleatorio()?;
        Ok(ElementoCifrado {
            ik_envuelta: sellar(&self.vk, &aad(AAD_IK, Some(id)), ik.bytes())?,
            datos: sellar(&ik, &aad(AAD_ELEMENTO, Some(id)), claro)?,
        })
    }

    /// Descifra un elemento. Falla si se movió a otro `id`, si se alteró o si cambió su versión.
    pub fn descifrar_elemento(
        &self,
        id: u64,
        elemento: &ElementoCifrado,
    ) -> Result<SecretoBytes, ErrorBoveda> {
        let ik_claro = abrir(&self.vk, &aad(AAD_IK, Some(id)), &elemento.ik_envuelta)?;
        let ik = Secreto32::desde_trozo(ik_claro.como_bytes())?;
        abrir(&ik, &aad(AAD_ELEMENTO, Some(id)), &elemento.datos)
    }

    /// Índice ciego: HMAC-SHA-256(subclave HKDF de la VK, origen) recortado a 16 bytes. Permite
    /// buscar las credenciales de un origen sin descifrar la bóveda entera. El que llama debe
    /// normalizar el origen (esquema, host en minúsculas, puerto) para que siempre dé la misma
    /// etiqueta. Solo se puede calcular con la bóveda abierta.
    pub fn etiqueta_origen(&self, origen: &str) -> Result<[u8; ETIQUETA_ORIGEN_LEN], ErrorBoveda> {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(self.clave_indice.bytes())
            .map_err(|_| ErrorBoveda::Interno)?;
        mac.update(origen.as_bytes());
        let completa = mac.finalize().into_bytes();
        let mut fuera = [0u8; ETIQUETA_ORIGEN_LEN];
        fuera.copy_from_slice(&completa[..ETIQUETA_ORIGEN_LEN]);
        Ok(fuera)
    }
}

fn comprobar_formato(c: &Cabecera) -> Resultado<()> {
    if c.formato == VERSION_FORMATO {
        Ok(())
    } else {
        Err(ErrorBoveda::FormatoNoSoportado(c.formato))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::kdf::pruebas_comunes::{PARAMS_PRUEBA, TOPES_PRUEBA};
    use std::time::Instant;

    const AJUSTE_PRUEBA: Ajuste = Ajuste {
        params: PARAMS_PRUEBA,
        topes: TOPES_PRUEBA,
    };
    const MAESTRA: &str = "frase de prueba larga";

    fn nueva(recup: bool) -> (Boveda, Cabecera, Option<ClaveRecuperacion>) {
        Boveda::crear_con(MAESTRA, recup, &AJUSTE_PRUEBA).unwrap()
    }

    #[test]
    fn elemento_ida_y_vuelta() {
        let (b, _, _) = nueva(false);
        let e = b.cifrar_elemento(42, b"usuario\0contrasena").unwrap();
        assert_eq!(
            b.descifrar_elemento(42, &e).unwrap().como_bytes(),
            b"usuario\0contrasena"
        );
        let vacio = b.cifrar_elemento(1, b"").unwrap();
        assert!(b.descifrar_elemento(1, &vacio).unwrap().is_empty());
    }

    #[test]
    fn elemento_movido_a_otro_id_falla() {
        let (b, _, _) = nueva(false);
        let e = b.cifrar_elemento(1, b"x").unwrap();
        assert!(b.descifrar_elemento(2, &e).is_err());
        // Mezclar la IK de un elemento con los datos de otro tampoco abre.
        let f = b.cifrar_elemento(1, b"y").unwrap();
        let mezcla = ElementoCifrado {
            ik_envuelta: f.ik_envuelta,
            datos: e.datos,
        };
        assert!(b.descifrar_elemento(1, &mezcla).is_err());
    }

    #[test]
    fn alterar_nonce_cifrado_o_etiqueta_falla() {
        let (b, _, _) = nueva(false);
        let e = b.cifrar_elemento(9, b"contenido de prueba").unwrap();
        let n = e.datos.len();
        for pos in [2, 10, 25, 26, n - 17, n - 16, n - 1] {
            let mut malo = e.clone();
            malo.datos[pos] ^= 0x80;
            assert!(b.descifrar_elemento(9, &malo).is_err(), "datos pos {pos}");
        }
        for pos in [3, 25, e.ik_envuelta.len() - 1] {
            let mut malo = e.clone();
            malo.ik_envuelta[pos] ^= 0x01;
            assert!(b.descifrar_elemento(9, &malo).is_err(), "ik pos {pos}");
        }
    }

    #[test]
    fn version_alterada_falla() {
        let (b, _, _) = nueva(false);
        let mut e = b.cifrar_elemento(3, b"x").unwrap();
        e.datos[0] = 2;
        assert_eq!(
            b.descifrar_elemento(3, &e).unwrap_err(),
            ErrorBoveda::FormatoNoSoportado(2)
        );
    }

    #[test]
    fn nonce_e_ik_distintos_en_cada_cifrado() {
        let (b, _, _) = nueva(false);
        let a = b.cifrar_elemento(5, b"igual").unwrap();
        let c = b.cifrar_elemento(5, b"igual").unwrap();
        assert_ne!(a.datos[1..25], c.datos[1..25]);
        assert_ne!(a.ik_envuelta[1..25], c.ik_envuelta[1..25]);
        assert_ne!(a.datos, c.datos);
        assert_ne!(a.ik_envuelta, c.ik_envuelta);
    }

    #[test]
    fn maestra_equivocada_o_corta_falla() {
        let (_, cab, _) = nueva(false);
        assert!(Boveda::abrir_con(MAESTRA, &cab, &TOPES_PRUEBA).is_ok());
        assert_eq!(
            Boveda::abrir_con("otra frase de prueba", &cab, &TOPES_PRUEBA).unwrap_err(),
            ErrorBoveda::ClaveIncorrecta
        );
        assert_eq!(
            Boveda::crear_con("corta", false, &AJUSTE_PRUEBA).unwrap_err(),
            ErrorBoveda::MaestraCorta { minimo: 12 }
        );
    }

    #[test]
    fn cabecera_alterada_o_de_otra_version_falla() {
        let (_, cab, _) = nueva(false);
        let mut c = cab.clone();
        c.vk_envuelta[30] ^= 1;
        assert_eq!(
            Boveda::abrir_con(MAESTRA, &c, &TOPES_PRUEBA).unwrap_err(),
            ErrorBoveda::ClaveIncorrecta
        );
        let mut c = cab.clone();
        c.formato = 7;
        assert_eq!(
            Boveda::abrir_con(MAESTRA, &c, &TOPES_PRUEBA).unwrap_err(),
            ErrorBoveda::FormatoNoSoportado(7)
        );
        // Cambiar la sal equivale a otra KEK.
        let mut c = cab;
        c.sal[0] ^= 1;
        assert!(Boveda::abrir_con(MAESTRA, &c, &TOPES_PRUEBA).is_err());
    }

    #[test]
    fn parametros_guardados_fuera_de_rango_se_rechazan_al_abrir() {
        let (_, cab, _) = nueva(false);
        for kdf in [
            ParametrosKdf {
                m_kib: 1,
                ..cab.kdf
            },
            ParametrosKdf {
                m_kib: 4 * 1024 * 1024,
                ..cab.kdf
            },
            ParametrosKdf { t: 0, ..cab.kdf },
            ParametrosKdf { t: 1000, ..cab.kdf },
            ParametrosKdf { p: 0, ..cab.kdf },
            ParametrosKdf { p: 64, ..cab.kdf },
        ] {
            let c = Cabecera { kdf, ..cab.clone() };
            assert_eq!(
                Boveda::abrir_con(MAESTRA, &c, &TOPES_PRUEBA).unwrap_err(),
                ErrorBoveda::ParametrosFueraDeRango,
                "{kdf:?}"
            );
        }
        // Con los topes reales, los parámetros diminutos de prueba tampoco pasan.
        assert_eq!(
            Boveda::abrir(MAESTRA, &cab).unwrap_err(),
            ErrorBoveda::ParametrosFueraDeRango
        );
    }

    #[test]
    fn recuperacion_ida_y_vuelta() {
        let (b, cab, hoja) = nueva(true);
        let hoja = hoja.unwrap();
        let e = b.cifrar_elemento(1, b"secreto").unwrap();
        let texto = hoja.texto();
        let r = Boveda::abrir_con_recuperacion(&texto, &cab).unwrap();
        assert_eq!(
            r.descifrar_elemento(1, &e).unwrap().como_bytes(),
            b"secreto"
        );
        // Con espacios, minúsculas y sin guiones.
        let suelto = format!("  {} ", texto.replace('-', " ").to_lowercase());
        let r = Boveda::abrir_con_recuperacion(&suelto, &cab).unwrap();
        assert_eq!(
            r.descifrar_elemento(1, &e).unwrap().como_bytes(),
            b"secreto"
        );
    }

    #[test]
    fn recuperacion_alterada_o_ausente_falla() {
        let (_, cab, hoja) = nueva(true);
        let texto = hoja.unwrap().texto().to_string();
        let primero = texto.chars().next().unwrap();
        let otro = if primero == '2' { '3' } else { '2' };
        let malo = format!("{otro}{}", &texto[1..]);
        assert_eq!(
            Boveda::abrir_con_recuperacion(&malo, &cab).unwrap_err(),
            ErrorBoveda::ClaveIncorrecta
        );
        assert_eq!(
            Boveda::abrir_con_recuperacion("1234", &cab).unwrap_err(),
            ErrorBoveda::CodigoInvalido
        );
        let (_, sin, _) = nueva(false);
        assert_eq!(
            Boveda::abrir_con_recuperacion(&texto, &sin).unwrap_err(),
            ErrorBoveda::SinRecuperacion
        );
    }

    #[test]
    fn recuperacion_agregada_despues() {
        let (b, cab, _) = nueva(false);
        let e = b.cifrar_elemento(8, b"dato").unwrap();
        let (cab2, hoja) = b.con_recuperacion(&cab).unwrap();
        let r = Boveda::abrir_con_recuperacion(&hoja.texto(), &cab2).unwrap();
        assert_eq!(r.descifrar_elemento(8, &e).unwrap().como_bytes(), b"dato");
    }

    #[test]
    fn cambio_de_maestra_conserva_elementos_y_recuperacion() {
        let (b, cab, hoja) = nueva(true);
        let e = b.cifrar_elemento(11, b"no se toca").unwrap();
        let cab2 = b
            .cambiar_maestra_con("una maestra distinta", &cab, &AJUSTE_PRUEBA)
            .unwrap();
        assert_ne!(cab2.sal, cab.sal);
        assert_ne!(cab2.vk_envuelta, cab.vk_envuelta);
        // La maestra vieja ya no abre; la nueva sí, y el elemento (sin recifrar) se lee igual.
        assert!(Boveda::abrir_con(MAESTRA, &cab2, &TOPES_PRUEBA).is_err());
        let b2 = Boveda::abrir_con("una maestra distinta", &cab2, &TOPES_PRUEBA).unwrap();
        assert_eq!(
            b2.descifrar_elemento(11, &e).unwrap().como_bytes(),
            b"no se toca"
        );
        // La hoja de recuperación sigue sirviendo y el índice ciego no cambia.
        let r = Boveda::abrir_con_recuperacion(&hoja.unwrap().texto(), &cab2).unwrap();
        assert_eq!(
            r.descifrar_elemento(11, &e).unwrap().como_bytes(),
            b"no se toca"
        );
        assert_eq!(
            b.etiqueta_origen("https://a.com").unwrap(),
            b2.etiqueta_origen("https://a.com").unwrap()
        );
        // La nueva maestra también debe cumplir el largo mínimo.
        assert_eq!(
            b.cambiar_maestra_con("corta", &cab, &AJUSTE_PRUEBA)
                .unwrap_err(),
            ErrorBoveda::MaestraCorta { minimo: 12 }
        );
    }

    #[test]
    fn indice_ciego_es_estable_distinto_por_origen_y_por_boveda() {
        let (b, _, _) = nueva(false);
        let (otra, _, _) = nueva(false);
        let a1 = b.etiqueta_origen("https://ejemplo.com").unwrap();
        assert_eq!(a1, b.etiqueta_origen("https://ejemplo.com").unwrap());
        assert_ne!(a1, b.etiqueta_origen("https://ejemplo.org").unwrap());
        assert_ne!(a1, otra.etiqueta_origen("https://ejemplo.com").unwrap());
        // No contiene el origen en claro.
        assert!(!a1.windows(4).any(|w| w == b"http"));
    }

    #[test]
    fn debug_no_filtra_nada() {
        let (b, cab, hoja) = nueva(true);
        let t = format!("{b:?} {:?}", hoja.unwrap());
        assert!(t.contains("***"));
        let e = b.cifrar_elemento(1, b"hunter2").unwrap();
        // Cabecera y elemento cifrado solo traen bytes ya cifrados; el claro no aparece.
        assert!(!format!("{cab:?} {e:?}").contains("hunter2"));
    }

    #[test]
    fn parametros_reales_una_vez_y_tiempo() {
        let t0 = Instant::now();
        let (b, cab, _) = Boveda::crear(MAESTRA, false).unwrap();
        let crear = t0.elapsed();
        assert_eq!(cab.kdf, PARAMETROS_ACTUALES);
        let e = b.cifrar_elemento(1, b"x").unwrap();
        drop(b);
        let t1 = Instant::now();
        let b = Boveda::abrir(MAESTRA, &cab).unwrap();
        let abrir_t = t1.elapsed();
        assert_eq!(b.descifrar_elemento(1, &e).unwrap().como_bytes(), b"x");
        assert!(Boveda::abrir("otra frase de prueba", &cab).is_err());
        println!("TIEMPO argon2id 64 MiB t=3 p=1: crear {crear:?}, abrir {abrir_t:?}");
    }

    #[test]
    fn rotar_clave_deja_la_cabecera_anterior_sin_abrir_nada() {
        let (b, cab, _) = nueva(true);
        let cred = |o: &str| {
            Credencial {
                origen: zeroize::Zeroizing::new(o.to_owned()),
                usuario: zeroize::Zeroizing::new("ana".to_owned()),
                contrasena: zeroize::Zeroizing::new("clave".to_owned()),
                ..Credencial::default()
            }
            .a_bytes()
            .unwrap()
        };
        let a = b
            .cifrar_elemento(1, cred("https://a.com").como_bytes())
            .unwrap();
        let c = b
            .cifrar_elemento(2, cred("https://b.com").como_bytes())
            .unwrap();
        let mut malo = b.cifrar_elemento(3, b"basura").unwrap();
        malo.datos[30] ^= 1;
        let entrada = vec![(1, a.clone()), (2, c.clone()), (3, malo)];
        let r = b
            .rotar_clave_con("otra frase de prueba", &entrada, &AJUSTE_PRUEBA)
            .unwrap();
        assert_eq!(r.ilegibles, 1);
        assert_eq!(r.elementos.len(), 2);
        assert!(r.cabecera.vk_recuperacion.is_none());
        // La bóveda nueva lee los elementos con sus IK vueltas a envolver.
        for (rot, original) in r.elementos.iter().zip([&a, &c]) {
            let e = ElementoCifrado {
                ik_envuelta: rot.ik_envuelta.clone(),
                datos: original.datos.clone(),
            };
            assert!(r.boveda.descifrar_elemento(rot.id, &e).is_ok());
            assert_eq!(rot.ik_envuelta_anterior, original.ik_envuelta);
            // La bóveda anterior (la de la copia vieja) ya no abre la IK nueva.
            assert!(b.descifrar_elemento(rot.id, &e).is_err());
        }
        // El índice se recalcula con la subclave nueva.
        assert_eq!(
            r.elementos[0].etiqueta,
            r.boveda.etiqueta_origen("https://a.com").unwrap()
        );
        assert_ne!(
            r.elementos[0].etiqueta,
            b.etiqueta_origen("https://a.com").unwrap()
        );
        // La clave maestra nueva abre la cabecera nueva; la vieja no.
        assert!(Boveda::abrir_con("otra frase de prueba", &r.cabecera, &TOPES_PRUEBA).is_ok());
        assert!(Boveda::abrir_con(MAESTRA, &r.cabecera, &TOPES_PRUEBA).is_err());
        // Con la cabecera anterior (copia vieja) la clave vieja abre la VK vieja, que ya no
        // descifra ningún elemento rotado.
        let vieja = Boveda::abrir_con(MAESTRA, &cab, &TOPES_PRUEBA).unwrap();
        for rot in &r.elementos {
            let e = ElementoCifrado {
                ik_envuelta: rot.ik_envuelta.clone(),
                datos: if rot.id == 1 {
                    a.datos.clone()
                } else {
                    c.datos.clone()
                },
            };
            assert!(vieja.descifrar_elemento(rot.id, &e).is_err());
        }
    }
}

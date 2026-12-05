//! Pruebas de la segunda pasada de la revisión G11 (`docs/auditorias/2026-11-28-g11-segunda-pasada.md`).
//!
//! Solo pruebas: no cambian el código de producción. Las marcadas `#[ignore]` describen lo que
//! debe cumplirse al corregir un hallazgo: hoy fallan, y deben pasar (y perder la marca) cuando
//! se corrija. Se corren con `cargo test -p tn-app g11b -- --ignored`.

use std::time::Duration;

use tn_vault::Credencial;
use zeroize::Zeroizing;

use crate::vault_service::{AlmacenMemoria, Estado, Momento, ServicioBoveda};

/// Clave ficticia, solo para la prueba.
const MAESTRA: &str = "frase maestra de prueba";
/// Secreto TOTP de ejemplo del RFC 4648 (ficticio).
const TOTP: &str = "JBSWY3DPEHPK3PXP";

fn z(texto: &str) -> Zeroizing<String> {
    Zeroizing::new(texto.to_owned())
}

/// G11B-02. La página de contraseñas, con el detalle de un elemento con código de dos pasos a
/// la vista, pide sola un código nuevo cada vez que vence el anterior (`contrasenas.js`,
/// `latido`). Rust atiende `boveda-totp` con `ServicioBoveda::get_sin_actividad` (corregido: antes `get`, que cuenta como actividad).
/// Lo que debe cumplirse: sin que la persona haga nada, la bóveda se bloquea al vencer el plazo
/// de inactividad aunque ese detalle siga abierto.
#[test]
fn g11b_el_refresco_del_codigo_no_aplaza_el_bloqueo_por_inactividad() {
    let t0 = Momento::ahora();
    let mut servicio = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();
    let trabajo = servicio.create_job(z(MAESTRA), false).unwrap();
    servicio.finish_create(trabajo(), t0).unwrap();
    assert_eq!(servicio.estado(), Estado::Abierta);
    // Plazo de inactividad de 1 minuto, el más corto que se ofrece.
    servicio.set_inactividad_min(1, t0).unwrap();
    let id = servicio
        .add(
            Credencial {
                origen: z("https://acceso.ejemplo.test"),
                usuario: z("ana@ejemplo.test"),
                contrasena: z("clave-ficticia"),
                titulo: z("Ejemplo"),
                totp: Some(z(TOTP)),
                ..Credencial::default()
            },
            t0,
        )
        .unwrap();

    // Última acción de la persona: abrir el detalle, en t0. Después solo corre la página: una
    // consulta del código cada 30 s durante 5 minutos (lo mismo que hace `boveda-totp`).
    for paso in 1..=10u64 {
        let ahora = t0.mas(Duration::from_secs(30 * paso));
        let _ = servicio.get_sin_actividad(id, ahora);
    }

    // Cinco minutos sin que la persona toque nada, con un plazo de 1 minuto.
    let fin = t0.mas(Duration::from_secs(5 * 60));
    servicio.on_tick(fin);
    assert_eq!(
        servicio.estado(),
        Estado::Bloqueada,
        "la bóveda sigue abierta 5 min después de la última acción de la persona"
    );
}

/// Control de la prueba anterior: sin consultas de la página, el mismo plazo sí bloquea. Así se
/// ve que lo que mantiene abierta la bóveda es el refresco del código y no otra cosa.
#[test]
fn g11b_control_sin_consultas_el_plazo_de_un_minuto_bloquea() {
    let t0 = Momento::ahora();
    let mut servicio = ServicioBoveda::nuevo(AlmacenMemoria::default()).unwrap();
    let trabajo = servicio.create_job(z(MAESTRA), false).unwrap();
    servicio.finish_create(trabajo(), t0).unwrap();
    servicio.set_inactividad_min(1, t0).unwrap();
    assert!(servicio.on_tick(t0.mas(Duration::from_secs(61))));
    assert_eq!(servicio.estado(), Estado::Bloqueada);
}

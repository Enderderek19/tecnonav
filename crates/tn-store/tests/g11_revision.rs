//! Pruebas de la revisión de seguridad G11 (`docs/auditorias/2026-11-28-g11-boveda.md`),
//! hallazgo G11-05: qué queda en disco de la bóveda después de cambiar la clave maestra o de
//! borrarla.
//!
//! Corregidas en `g11-boveda-fix`: ya no llevan `#[ignore]`. Se pueden correr con
//! `cargo test -p tn-store --test g11_revision -- --nocapture`.

use std::fs;
use std::path::{Path, PathBuf};

use tn_store::{Store, VaultMeta};

/// Carpeta temporal propia de la prueba; se borra al soltarla.
struct Carpeta(PathBuf);

impl Carpeta {
    fn nueva(nombre: &str) -> Self {
        let ruta =
            std::env::temp_dir().join(format!("tecnonav-g11-{}-{nombre}", std::process::id()));
        let _ = fs::remove_dir_all(&ruta);
        fs::create_dir_all(&ruta).expect("carpeta temporal de la prueba");
        Self(ruta)
    }

    fn base(&self) -> PathBuf {
        self.0.join("tecnonav.db")
    }
}

impl Drop for Carpeta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Bytes reconocibles y sin repeticiones cortas, como los de un blob cifrado.
fn patron(semilla: u64, largo: usize) -> Vec<u8> {
    let mut x = semilla | 1;
    (0..largo)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// En qué archivos de la carpeta aparece `aguja` (base, `-wal`, `-shm`).
fn donde_aparece(carpeta: &Path, aguja: &[u8]) -> Vec<String> {
    let mut fuera = Vec::new();
    for entrada in fs::read_dir(carpeta).expect("carpeta de la prueba") {
        let entrada = entrada.expect("entrada de la carpeta");
        let bytes = fs::read(entrada.path()).unwrap_or_default();
        if bytes.windows(aguja.len()).any(|v| v == aguja) {
            fuera.push(entrada.file_name().to_string_lossy().into_owned());
        }
    }
    fuera.sort();
    fuera
}

fn meta(sal: u64, vk: u64) -> VaultMeta {
    VaultMeta {
        format: 1,
        kdf_salt: patron(sal, 16),
        kdf_m_kib: 65536,
        kdf_t: 3,
        kdf_p: 1,
        wrapped_vk: patron(vk, 73),
        recovery_wrapped_vk: None,
        created_at: 1,
        master_changed_at: 1,
    }
}

/// Tras cambiar la clave maestra, la envoltura de la VK hecha con la clave anterior no debe
/// seguir en disco: con ella y la clave vieja se abre toda la bóveda, porque la VK no cambia.
#[test]
fn g11_05_cambiar_la_maestra_no_deja_la_envoltura_anterior_en_disco() {
    let carpeta = Carpeta::nueva("maestra");
    let vieja = meta(0x1111, 0xAAAA);
    let nueva = meta(0x2222, 0xBBBB);
    let mut store = Store::open(&carpeta.base()).unwrap();
    store.save_vault_meta(&vieja).unwrap();
    store.save_vault_meta(&nueva).unwrap();

    // Con el navegador abierto (la conexión sigue viva, como en toda la sesión).
    let abierta = donde_aparece(&carpeta.0, &vieja.wrapped_vk);
    println!("G11-05 maestra, base abierta: envoltura vieja en {abierta:?}");
    drop(store);
    // Tras un cierre limpio.
    let cerrada = donde_aparece(&carpeta.0, &vieja.wrapped_vk);
    println!("G11-05 maestra, base cerrada: envoltura vieja en {cerrada:?}");
    assert!(
        !donde_aparece(&carpeta.0, &nueva.wrapped_vk).is_empty(),
        "la envoltura vigente sí debe estar"
    );
    assert!(
        abierta.is_empty() && cerrada.is_empty(),
        "abierta: {abierta:?}; cerrada: {cerrada:?}"
    );
}

/// Tras borrar la bóveda, ni la cabecera ni los elementos cifrados deben seguir en disco.
#[test]
fn g11_05_borrar_la_boveda_no_deja_sus_blobs_en_disco() {
    let carpeta = Carpeta::nueva("borrar");
    let cabecera = meta(0x3333, 0xCCCC);
    let mut store = Store::open(&carpeta.base()).unwrap();
    store.save_vault_meta(&cabecera).unwrap();
    let mut datos = Vec::new();
    for n in 0..40u64 {
        let d = patron(0x9000 + n, 300);
        let partes = (patron(0x5000 + n, 73), d.clone(), patron(0x7000 + n, 16));
        store
            .create_vault_item(10, |_| Ok::<_, ()>(partes))
            .unwrap()
            .unwrap();
        datos.push(d);
    }
    store.delete_vault().unwrap();
    assert!(store.vault_meta().unwrap().is_none());
    assert!(store.vault_items().unwrap().0.is_empty());

    let restos = |carpeta: &Path| {
        let cab = donde_aparece(carpeta, &cabecera.wrapped_vk);
        let items = datos
            .iter()
            .filter(|d| !donde_aparece(carpeta, d).is_empty())
            .count();
        (cab, items)
    };
    let abierta = restos(&carpeta.0);
    println!(
        "G11-05 borrar, base abierta: cabecera en {:?}; {} de {} elementos siguen en disco",
        abierta.0,
        abierta.1,
        datos.len()
    );
    drop(store);
    let cerrada = restos(&carpeta.0);
    println!(
        "G11-05 borrar, base cerrada: cabecera en {:?}; {} de {} elementos siguen en disco",
        cerrada.0,
        cerrada.1,
        datos.len()
    );
    assert!(
        abierta.0.is_empty() && abierta.1 == 0 && cerrada.0.is_empty() && cerrada.1 == 0,
        "abierta: {abierta:?}; cerrada: {cerrada:?}"
    );
}

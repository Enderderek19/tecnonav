//! Piezas de Windows para la actualización automática (1.16.0): verificar la firma del anuncio
//! de versión con la criptografía del sistema (CNG, ECDSA P-256) y saber si quedan otras
//! ventanas de TECNO NAV abiertas antes de correr el instalador.
//!
//! La firma la hace `scripts\publicar-version.ps1` con una llave CNG del equipo de TECNOSOFTT;
//! aquí solo se comprueba con la llave pública que trae el ejecutable.

use windows::Win32::{
    Foundation::{CloseHandle, NTSTATUS},
    Security::Cryptography::{
        BCRYPT_ALG_HANDLE, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALGORITHM, BCRYPT_FLAGS,
        BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCryptCloseAlgorithmProvider,
        BCryptDestroyKey, BCryptImportKeyPair, BCryptOpenAlgorithmProvider, BCryptVerifySignature,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            GetCurrentProcess, OpenProcess, PROCESS_SYNCHRONIZE, SetProcessWorkingSetSize,
            WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN},
};

/// Largo de la llave pública en formato `BCRYPT_ECCPUBLIC_BLOB` de P-256: cabecera de 8 bytes
/// (magia y largo) más X e Y de 32 bytes cada una.
pub const UPDATE_PUBLIC_KEY_LEN: usize = 72;
/// Firma ECDSA P-256 en formato IEEE P1363: r y s de 32 bytes.
pub const UPDATE_SIGNATURE_LEN: usize = 64;

/// Proveedor de ECDSA P-256 abierto; se cierra al soltarlo.
struct Algorithm(BCRYPT_ALG_HANDLE);

impl Algorithm {
    fn open() -> Option<Self> {
        let mut handle = BCRYPT_ALG_HANDLE::default();
        // SAFETY: `handle` es una variable local válida que la función llena; el nombre del
        // algoritmo es una constante del sistema y el proveedor por omisión va como nulo.
        let status = unsafe {
            BCryptOpenAlgorithmProvider(
                &raw mut handle,
                BCRYPT_ECDSA_P256_ALGORITHM,
                windows::core::PCWSTR::null(),
                BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
            )
        };
        ok(status).then_some(Self(handle))
    }
}

impl Drop for Algorithm {
    fn drop(&mut self) {
        // SAFETY: el proveedor lo abrió `open` y nadie más lo cierra.
        let _ = unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
    }
}

/// Llave importada; se destruye al soltarla.
struct Key(BCRYPT_KEY_HANDLE);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: la llave la creó `BCryptImportKeyPair` y nadie más la destruye.
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

fn ok(status: NTSTATUS) -> bool {
    status.0 >= 0
}

/// ¿`signature` es la firma ECDSA P-256 de `digest` (SHA-256 del anuncio) con `public_key`
/// (`BCRYPT_ECCPUBLIC_BLOB`)? Cualquier error cuenta como firma inválida.
pub fn verify_update_signature(public_key: &[u8], digest: &[u8; 32], signature: &[u8]) -> bool {
    if public_key.len() != UPDATE_PUBLIC_KEY_LEN || signature.len() != UPDATE_SIGNATURE_LEN {
        return false;
    }
    let Some(algorithm) = Algorithm::open() else {
        return false;
    };
    let mut handle = BCRYPT_KEY_HANDLE::default();
    // SAFETY: el proveedor está abierto, `handle` es local y la llave es un búfer de largo
    // comprobado; CNG valida la cabecera y rechaza un punto que no está en la curva.
    let status = unsafe {
        BCryptImportKeyPair(
            algorithm.0,
            None,
            BCRYPT_ECCPUBLIC_BLOB,
            &raw mut handle,
            public_key,
            0,
        )
    };
    if !ok(status) {
        return false;
    }
    let key = Key(handle);
    // SAFETY: la llave es válida hasta que `key` se suelta, después de esta llamada; el resumen
    // y la firma son búferes de largo fijo.
    let status = unsafe { BCryptVerifySignature(key.0, None, digest, signature, BCRYPT_FLAGS(0)) };
    drop(key);
    drop(algorithm);
    ok(status)
}

/// ¿Es el ejecutable del instalador de TECNO NAV (`TecnoNav-X.Y.Z-instalador.exe`)?
fn is_installer_name(name: &str) -> bool {
    let name = name.to_lowercase();
    name.starts_with("tecnonav-") && name.ends_with("-instalador.exe")
}

/// Si un instalador de TECNO NAV está corriendo en esta sesión, espera a que termine (como
/// mucho `timeout` en total), para no abrir la versión vieja a medio reemplazar. Una espera del
/// sistema sobre el proceso, sin sondeo. Devuelve si esperó a alguno.
pub fn wait_for_installer(timeout: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    let Some(own_session) = session_of(std::process::id()) else {
        return false;
    };
    let mut pids = Vec::new();
    // SAFETY: instantánea de los procesos del sistema; el manejador se cierra al final.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `snapshot` es válido y `entry` lleva su tamaño en `dwSize`, como piden.
    let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) }.is_ok();
    while more {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if is_installer_name(&String::from_utf16_lossy(&entry.szExeFile[..len]))
            && session_of(entry.th32ProcessID) == Some(own_session)
        {
            pids.push(entry.th32ProcessID);
        }
        // SAFETY: lo mismo que `Process32FirstW`.
        more = unsafe { Process32NextW(snapshot, &raw mut entry) }.is_ok();
    }
    // SAFETY: `snapshot` lo abrió `CreateToolhelp32Snapshot` y no se usa después.
    let _ = unsafe { CloseHandle(snapshot) };
    let mut waited = false;
    for pid in pids {
        // SAFETY: solo se pide permiso de espera sobre el proceso.
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
            continue;
        };
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let millis = u32::try_from(left.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: `handle` lo abrió `OpenProcess` y sigue abierto durante la espera.
        let _ = unsafe { WaitForSingleObject(handle, millis) };
        // SAFETY: manejador propio que no se usa después.
        let _ = unsafe { CloseHandle(handle) };
        waited = true;
    }
    waited
}

/// Sesión de Windows de un proceso; `None` si no se pudo saber.
fn session_of(pid: u32) -> Option<u32> {
    let mut session = 0u32;
    // SAFETY: `session` es una variable local que la función llena.
    unsafe { ProcessIdToSessionId(pid, &raw mut session) }
        .ok()
        .map(|()| session)
}

/// Devuelve a Windows la RAM física que este proceso ya no usa (lo que quedó del armado del
/// escudo, imágenes ya decodificadas). Lo que haga falta otra vez vuelve solo, desde la lista de
/// espera de Windows y sin leer el disco. Se llama una vez tras un trabajo grande o al minimizar;
/// nunca por sondeo.
pub fn trim_own_memory() {
    // SAFETY: `GetCurrentProcess` es un pseudo identificador que no se cierra; con los dos topes
    // en `usize::MAX` Windows saca del conjunto de trabajo todas las páginas que pueda.
    let trimmed = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
    if let Err(err) = trimmed {
        log::debug!("no se pudo recortar la memoria propia: {err}");
    }
}

/// ¿Windows se está apagando o cerrando la sesión? Entonces no se arranca el instalador:
/// Windows podría cortarlo a medias.
pub fn system_shutting_down() -> bool {
    // SAFETY: consulta sin punteros.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

/// ¿Hay otro proceso con el mismo nombre de ejecutable que este (otra ventana de TECNO NAV, la
/// de un perfil o una privada) en la misma sesión de Windows? Los de otra persona conectada al
/// mismo equipo no cuentan. Ante la duda (no se pudo mirar), responde que sí: el instalador no
/// debe correr con ventanas abiertas.
pub fn other_instances_running() -> bool {
    let Some(own_name) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().to_lowercase()))
    else {
        return true;
    };
    let own_pid = std::process::id();
    let Some(own_session) = session_of(own_pid) else {
        return true;
    };
    // SAFETY: instantánea de los procesos del sistema; el manejador se cierra al final.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return true;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..Default::default()
    };
    let mut found = false;
    // SAFETY: `snapshot` es válido y `entry` lleva su tamaño en `dwSize`, como piden.
    let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) }.is_ok();
    while more {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
        if entry.th32ProcessID != own_pid
            && name == own_name
            // Sin poder leer su sesión, cuenta como de esta sesión.
            && session_of(entry.th32ProcessID).is_none_or(|s| s == own_session)
        {
            found = true;
            break;
        }
        // SAFETY: lo mismo que `Process32FirstW`.
        more = unsafe { Process32NextW(snapshot, &raw mut entry) }.is_ok();
    }
    // SAFETY: `snapshot` lo abrió `CreateToolhelp32Snapshot` y no se usa después.
    let _ = unsafe { CloseHandle(snapshot) };
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::Cryptography::{
        BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair, BCryptSignHash,
    };

    /// Llave nueva de prueba: (llave privada, llave pública en `BCRYPT_ECCPUBLIC_BLOB`).
    fn test_key(algorithm: &Algorithm) -> (Key, Vec<u8>) {
        let mut handle = BCRYPT_KEY_HANDLE::default();
        // SAFETY: proveedor abierto y `handle` local; P-256 son 256 bits.
        assert!(ok(unsafe {
            BCryptGenerateKeyPair(algorithm.0, &raw mut handle, 256, 0)
        }));
        let key = Key(handle);
        // SAFETY: la llave recién creada, todavía sin terminar.
        assert!(ok(unsafe { BCryptFinalizeKeyPair(key.0, 0) }));
        let mut blob = vec![0u8; UPDATE_PUBLIC_KEY_LEN];
        let mut written = 0u32;
        // SAFETY: llave válida y búfer del largo justo de la llave pública.
        assert!(ok(unsafe {
            BCryptExportKey(
                key.0,
                None,
                BCRYPT_ECCPUBLIC_BLOB,
                Some(&mut blob),
                &raw mut written,
                0,
            )
        }));
        assert_eq!(written as usize, UPDATE_PUBLIC_KEY_LEN);
        (key, blob)
    }

    fn sign(key: &Key, digest: &[u8; 32]) -> Vec<u8> {
        let mut signature = vec![0u8; UPDATE_SIGNATURE_LEN];
        let mut written = 0u32;
        // SAFETY: llave privada válida, resumen de 32 bytes y búfer de 64.
        assert!(ok(unsafe {
            BCryptSignHash(
                key.0,
                None,
                digest,
                Some(&mut signature),
                &raw mut written,
                BCRYPT_FLAGS(0),
            )
        }));
        assert_eq!(written as usize, UPDATE_SIGNATURE_LEN);
        signature
    }

    #[test]
    fn a_good_signature_passes_and_any_change_fails() {
        let algorithm = Algorithm::open().expect("ECDSA P-256 de Windows");
        let (key, public) = test_key(&algorithm);
        let digest = [7u8; 32];
        let signature = sign(&key, &digest);
        assert!(verify_update_signature(&public, &digest, &signature));

        let mut other = digest;
        other[0] ^= 1;
        assert!(!verify_update_signature(&public, &other, &signature));
        let mut bad = signature.clone();
        bad[10] ^= 1;
        assert!(!verify_update_signature(&public, &digest, &bad));
        let (_, stranger) = test_key(&algorithm);
        assert!(!verify_update_signature(&stranger, &digest, &signature));
    }

    #[test]
    fn wrong_sizes_and_garbage_keys_fail() {
        let digest = [1u8; 32];
        assert!(!verify_update_signature(&[0u8; 72], &digest, &[0u8; 64]));
        assert!(!verify_update_signature(&[0u8; 10], &digest, &[0u8; 64]));
        assert!(!verify_update_signature(&[0u8; 72], &digest, &[0u8; 63]));
    }

    #[test]
    fn only_the_tecnonav_installer_name_matches() {
        assert!(is_installer_name("TecnoNav-1.16.1-instalador.exe"));
        assert!(is_installer_name("tecnonav-9.9.9-INSTALADOR.EXE"));
        assert!(!is_installer_name("tecnonav.exe"));
        assert!(!is_installer_name("unins000.exe"));
        assert!(!is_installer_name("Otro-1.0-instalador.exe"));
    }

    #[test]
    fn this_test_process_is_not_counted_as_another_instance() {
        // Ningún otro proceso se llama como el ejecutable de prueba.
        assert!(!other_instances_running());
    }
}

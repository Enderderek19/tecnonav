//! Una sola instancia por carpeta de datos.
//!
//! Dos `tecnonav.exe` sobre la misma carpeta restaurarían la misma sesión y el último en
//! cerrar pisaría la sesión y los ajustes del otro. La primera abre `instancia.lock` sin
//! compartir la escritura y lo mantiene abierto hasta salir; Windows lo suelta solo si el
//! proceso muere. El archivo guarda el identificador de su ventana, para que la segunda le
//! entregue sus direcciones y salga.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    thread,
    time::Duration,
};

const FILE_NAME: &str = "instancia.lock";
/// `ERROR_SHARING_VIOLATION`: otro proceso tiene el archivo abierto para escribir.
const SHARING_VIOLATION: i32 = 32;
const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
/// La primera instancia publica su ventana unos milisegundos después de arrancar: la segunda
/// reintenta hasta este total antes de rendirse.
const HAND_OFF_TRIES: u32 = 20;
const HAND_OFF_PAUSE: Duration = Duration::from_millis(100);

/// Resultado de pedir la carpeta de datos.
pub enum Claim {
    /// Esta es la primera instancia; el candado vive mientras viva el valor.
    First(InstanceLock),
    /// Ya hay otra instancia con esta carpeta.
    Running,
}

/// Candado de la primera instancia.
pub struct InstanceLock {
    file: File,
}

impl InstanceLock {
    /// Anota la ventana de esta instancia para que otra la encuentre.
    pub fn publish(&mut self, handle: u64) {
        let result = (|| -> io::Result<()> {
            self.file.set_len(0)?;
            self.file.seek(SeekFrom::Start(0))?;
            self.file.write_all(handle.to_string().as_bytes())
        })();
        if let Err(err) = result {
            log::warn!("no se pudo anotar la ventana en el candado de instancia: {err}");
        }
    }
}

/// Pide la carpeta de datos `dir` para esta instancia.
pub fn claim(dir: &Path) -> io::Result<Claim> {
    claim_named(dir, FILE_NAME)
}

/// Pide el candado `name` dentro de `dir` (la ventana de un contexto usa uno por contexto en
/// la carpeta de la persona).
pub fn claim_named(dir: &Path, name: &str) -> io::Result<Claim> {
    fs::create_dir_all(dir)?;
    let opened = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(FILE_SHARE_READ)
        .open(dir.join(name));
    match opened {
        Ok(file) => {
            // Lo que quedó de una ejecución anterior no es una ventana viva.
            file.set_len(0)?;
            Ok(Claim::First(InstanceLock { file }))
        }
        Err(err) if err.raw_os_error() == Some(SHARING_VIOLATION) => Ok(Claim::Running),
        Err(err) => Err(err),
    }
}

/// Entrega `urls` a la instancia que ya está abierta en `dir`. Reintenta mientras la primera
/// termina de arrancar. Devuelve `true` si la entrega se hizo.
pub fn hand_off(dir: &Path, urls: &[String]) -> bool {
    hand_off_named(dir, FILE_NAME, urls)
}

/// Igual que [`hand_off`], con la ventana anotada en el candado `name` de `dir`.
pub fn hand_off_named(dir: &Path, name: &str, urls: &[String]) -> bool {
    retry(dir, name, |handle| tn_shell::hand_off(handle, urls))
}

/// Pide a la ventana anotada en el candado `name` de `dir` que solo venga al frente, sin abrir
/// nada ni preguntar el perfil. Reintenta como [`hand_off`].
pub fn hand_off_front_named(dir: &Path, name: &str) -> bool {
    retry(dir, name, tn_shell::hand_off_front)
}

fn retry(dir: &Path, name: &str, send: impl Fn(u64) -> bool) -> bool {
    let path = dir.join(name);
    for attempt in 0..HAND_OFF_TRIES {
        if let Some(handle) = read_handle(&path)
            && send(handle)
        {
            return true;
        }
        if attempt + 1 < HAND_OFF_TRIES {
            thread::sleep(HAND_OFF_PAUSE);
        }
    }
    false
}

/// Pide que se cierre la ventana anotada en el candado `name` de `dir`, si hay una abierta.
/// Devuelve `true` si el aviso salió. No espera a que se cierre.
pub fn request_close_named(dir: &Path, name: &str) -> bool {
    match claim_named(dir, name) {
        // Nadie tiene el candado: no hay ventana que cerrar.
        Ok(Claim::First(_)) | Err(_) => false,
        Ok(Claim::Running) => read_handle(&dir.join(name)).is_some_and(tn_shell::request_close),
    }
}

/// ¿Hay otra ventana viva con el candado `name` de `dir`?
pub fn is_held(dir: &Path, name: &str) -> bool {
    matches!(claim_named(dir, name), Ok(Claim::Running))
}

fn read_handle(path: &Path) -> Option<u64> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(path)
        .ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    parse_handle(&text)
}

fn parse_handle(text: &str) -> Option<u64> {
    text.trim().parse().ok().filter(|handle| *handle != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carpeta(nombre: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tn-instancia-{nombre}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn la_segunda_ve_a_la_primera_y_lee_su_ventana() {
        let dir = carpeta("dos");
        let Claim::First(mut lock) = claim(&dir).unwrap() else {
            panic!("la primera debe quedarse con la carpeta");
        };
        assert!(matches!(claim(&dir).unwrap(), Claim::Running));
        let path = dir.join(FILE_NAME);
        assert_eq!(read_handle(&path), None);
        lock.publish(123_456);
        assert_eq!(read_handle(&path), Some(123_456));
        lock.publish(42);
        assert_eq!(read_handle(&path), Some(42));
        // Otro nombre es otro candado.
        assert!(matches!(
            claim_named(&dir, "instancia-2.lock").unwrap(),
            Claim::First(_)
        ));
        // Al soltar el candado, la carpeta queda libre y lo viejo se borra.
        drop(lock);
        let Claim::First(_lock) = claim(&dir).unwrap() else {
            panic!("sin la primera, la carpeta queda libre");
        };
        assert_eq!(read_handle(&path), None);
        drop(_lock);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn identificadores_invalidos() {
        assert_eq!(parse_handle(""), None);
        assert_eq!(parse_handle("0"), None);
        assert_eq!(parse_handle("abc"), None);
        assert_eq!(parse_handle(" 77 \r\n"), Some(77));
    }
}

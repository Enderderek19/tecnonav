//! Entrega de direcciones entre instancias: una segunda `tecnonav.exe` sobre la misma carpeta
//! de datos le pasa sus direcciones a la ventana que ya está abierta y sale.
//!
//! El canal es `WM_COPYDATA`: Windows copia los bytes al proceso que recibe y los deja válidos
//! solo mientras se atiende el mensaje. Lo que llega se trata como texto sin validar: aquí se
//! comprueba la marca, el tamaño y el UTF-8, y quien lo use pasa cada línea por las mismas
//! reglas que la barra de direcciones.

use std::ffi::c_void;

use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, GetWindowThreadProcessId, PostMessageW, SMTO_ABORTIFHUNG,
        SendMessageTimeoutW, WM_COPYDATA,
    },
};

use crate::window::{WM_CLOSE_ALL, is_main_window};

/// Marca del mensaje (`dwData`): "TNI1". Un `WM_COPYDATA` con otra marca no es nuestro.
const MAGIC: usize = 0x544E_4931;
/// Marca de "solo traer la ventana" (`TNIF`), sin direcciones: la manda la ventana de un perfil
/// que otra ventana pidió abrir y que ya estaba abierta (1.15.4). Sin ella, la ventana que
/// recibe entendería que se abrió TECNO NAV otra vez y volvería a preguntar el perfil.
const MAGIC_FRONT: usize = 0x544E_4946;
/// Tope de lo que se acepta en un mensaje.
pub(crate) const MAX_BYTES: usize = 64 * 1024;
/// Tope de direcciones por mensaje; el resto se descarta.
pub(crate) const MAX_URLS: usize = 50;
/// Cuánto espera la segunda instancia a que la primera atienda el mensaje.
const SEND_TIMEOUT_MS: u32 = 5_000;
/// `wparam` del mensaje: la segunda instancia le cedió el primer plano a la primera.
const MAY_ACTIVATE: usize = 1;

/// Misma forma que `COPYDATASTRUCT` de `Win32_System_DataExchange`; se define aquí para no
/// activar esa función del crate `windows` por una sola estructura.
#[repr(C)]
struct CopyData {
    dw_data: usize,
    cb_data: u32,
    lp_data: *const c_void,
}

/// Lo que pidió la otra instancia.
pub(crate) struct Request {
    /// Direcciones, sin validar. Puede venir vacía: se abrió TECNO NAV otra vez sin direcciones.
    pub(crate) urls: Vec<String>,
    /// Solo traer la ventana al frente (ver [`MAGIC_FRONT`]); `urls` viene vacía.
    pub(crate) front_only: bool,
    /// La otra instancia cedió el primer plano (la persona la abrió con un clic). Sin eso,
    /// traer la ventana al frente le quitaría el foco a quien esté trabajando en otra cosa.
    pub(crate) may_activate: bool,
}

/// Le entrega `urls` a la ventana `handle` de la primera instancia. Devuelve `true` si la
/// ventana es nuestra y aceptó el mensaje.
pub fn hand_off(handle: u64, urls: &[String]) -> bool {
    send(handle, MAGIC, &encode(urls))
}

/// Le pide a la ventana `handle` de la primera instancia que solo venga al frente, sin abrir
/// nada ni preguntar el perfil. Devuelve `true` si la ventana es nuestra y aceptó el mensaje.
pub fn hand_off_front(handle: u64) -> bool {
    send(handle, MAGIC_FRONT, &[])
}

fn send(handle: u64, magic: usize, payload: &[u8]) -> bool {
    let hwnd = HWND(handle as usize as *mut c_void);
    if hwnd.0.is_null() || !is_main_window(hwnd) {
        return false;
    }
    // Solo funciona si esta instancia tiene el primer plano (la abrió la persona); si no,
    // falla y la primera instancia no se trae al frente. Se cede solo a ese proceso.
    let mut pid = 0u32;
    // SAFETY: `pid` es un destino válido durante la llamada.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // SAFETY: llamada sin punteros.
    let may_activate = pid != 0 && unsafe { AllowSetForegroundWindow(pid) }.is_ok();
    let data = CopyData {
        dw_data: magic,
        cb_data: payload.len() as u32,
        lp_data: payload.as_ptr().cast(),
    };
    let mut result = 0usize;
    // SAFETY: `data` y `payload` viven hasta que la llamada regresa; Windows copia los bytes
    // al otro proceso. Con `SMTO_ABORTIFHUNG` y plazo, una ventana colgada no nos detiene.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(if may_activate { MAY_ACTIVATE } else { 0 }),
            LPARAM(&data as *const CopyData as isize),
            SMTO_ABORTIFHUNG,
            SEND_TIMEOUT_MS,
            Some(&mut result),
        )
    };
    sent.0 != 0 && result == 1
}

/// Le pide a la ventana `handle` de otra instancia que se cierre con todas las suyas (el
/// perfil puede tener varias ventanas en ese proceso): guarda su sesión y sale. Devuelve `true` si la ventana es nuestra y el aviso salió. No espera.
pub fn request_close(handle: u64) -> bool {
    let hwnd = HWND(handle as usize as *mut c_void);
    if hwnd.0.is_null() || !is_main_window(hwnd) {
        return false;
    }
    // SAFETY: `hwnd` es una ventana principal de TECNO NAV (comprobado arriba); el mensaje no
    // lleva punteros.
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE_ALL, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Lee un `WM_COPYDATA` recibido. `None` si no es nuestro o no cumple los topes.
///
/// # Safety
///
/// `lparam` debe ser el de un `WM_COPYDATA` que se está atendiendo: Windows garantiza que
/// apunta a una estructura válida y a sus bytes solo durante el mensaje.
pub(crate) unsafe fn receive(wparam: WPARAM, lparam: LPARAM) -> Option<Request> {
    let raw = lparam.0 as *const CopyData;
    if raw.is_null() {
        return None;
    }
    // SAFETY: ver el contrato de la función.
    let data = unsafe { &*raw };
    let len = data.cb_data as usize;
    if len > MAX_BYTES {
        return None;
    }
    let bytes: &[u8] = if len == 0 || data.lp_data.is_null() {
        &[]
    } else {
        // SAFETY: Windows deja `cb_data` bytes válidos en `lp_data` durante el mensaje; el
        // tamaño ya se acotó.
        unsafe { std::slice::from_raw_parts(data.lp_data.cast::<u8>(), len) }
    };
    let may_activate = wparam.0 == MAY_ACTIVATE;
    if data.dw_data == MAGIC_FRONT {
        return bytes.is_empty().then_some(Request {
            urls: Vec::new(),
            front_only: true,
            may_activate,
        });
    }
    let urls = decode(data.dw_data, bytes)?;
    Some(Request {
        urls,
        front_only: false,
        may_activate,
    })
}

/// Una dirección por línea.
fn encode(urls: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for url in urls.iter().take(MAX_URLS) {
        if url.contains(['\n', '\r']) || out.len() + url.len() + 1 > MAX_BYTES {
            continue;
        }
        if !out.is_empty() {
            out.push(b'\n');
        }
        out.extend_from_slice(url.as_bytes());
    }
    out
}

fn decode(magic: usize, bytes: &[u8]) -> Option<Vec<String>> {
    if magic != MAGIC || bytes.len() > MAX_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    Some(
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(MAX_URLS)
            .map(str::to_owned)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta_de_direcciones() {
        let urls = vec![
            "https://example.com/".to_owned(),
            "file:///C:/datos/a%20b.html".to_owned(),
        ];
        assert_eq!(decode(MAGIC, &encode(&urls)), Some(urls));
        assert_eq!(decode(MAGIC, &encode(&[])), Some(Vec::new()));
    }

    #[test]
    fn lo_ajeno_o_mal_formado_se_descarta() {
        assert_eq!(decode(MAGIC + 1, b"https://example.com/"), None);
        assert_eq!(decode(MAGIC, &[0xff, 0xfe]), None);
        assert_eq!(decode(MAGIC, &vec![b'a'; MAX_BYTES + 1]), None);
    }

    #[test]
    fn respeta_los_topes_y_no_parte_lineas() {
        let many: Vec<String> = (0..MAX_URLS + 10)
            .map(|i| format!("https://e{i}.example/"))
            .collect();
        assert_eq!(decode(MAGIC, &encode(&many)).unwrap().len(), MAX_URLS);
        // Una "dirección" con salto de línea no puede colar una segunda.
        let sneaky = vec!["https://a.example/\nhttps://b.example/".to_owned()];
        assert_eq!(decode(MAGIC, &encode(&sneaky)), Some(Vec::new()));
        let mut lines = decode(MAGIC, b" https://a.example/ \r\n\r\nhttps://b.example/").unwrap();
        lines.sort();
        assert_eq!(lines, ["https://a.example/", "https://b.example/"]);
    }
}

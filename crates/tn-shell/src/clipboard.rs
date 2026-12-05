//! Portapapeles de Windows para el gestor de contraseñas y aviso de sesión bloqueada.
//!
//! Copiar un secreto exige tres cosas que el portapapeles normal no hace:
//! - marcar el contenido para que el historial del portapapeles, la nube y los programas que
//!   vigilan el portapapeles lo ignoren (formatos `ExcludeClipboardContentFromMonitorProcessing`,
//!   `CanIncludeInClipboardHistory` y `CanUploadToCloudClipboard`);
//! - no dejar copias del texto en memoria propia más allá del bloque que Windows recibe;
//! - poder vaciarlo después solo si sigue ahí lo copiado (número de secuencia del portapapeles).
//!
//! Límite honesto: el bloque que recibe Windows queda en manos del sistema; otros programas
//! pueden leerlo mientras esté en el portapapeles. La efectividad de los tres formatos sobre
//! programas de terceros: Sin verificar.

use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
                RegisterClipboardFormatW, SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            RemoteDesktop::{
                NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
                WTSUnRegisterSessionNotification,
            },
        },
    },
    core::{PCWSTR, w},
};

/// Formato estándar de texto Unicode del portapapeles (`CF_UNICODETEXT`).
const CF_UNICODETEXT: u32 = 13;
/// Intentos seguidos de abrir el portapapeles (otro programa puede tenerlo abierto un instante).
const OPEN_ATTEMPTS: u32 = 3;

/// Número de secuencia actual del portapapeles. Cambia con cada cambio de contenido.
pub fn clipboard_sequence() -> u32 {
    // SAFETY: consulta sin punteros ni efectos.
    unsafe { GetClipboardSequenceNumber() }
}

/// Abre el portapapeles para `hwnd`. Reintenta unas veces seguidas, sin esperas.
///
/// # Safety
/// Quien llama debe cerrar el portapapeles con `CloseClipboard` si la función devuelve `true`.
unsafe fn open(hwnd: HWND) -> bool {
    for _ in 0..OPEN_ATTEMPTS {
        // SAFETY: `hwnd` es una ventana propia y vive durante la llamada.
        if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
            return true;
        }
    }
    false
}

/// Pone un `DWORD` 0 en el formato registrado `name`. Un error aquí no impide la copia: solo
/// deja el formato sin poner (se registra).
///
/// # Safety
/// El portapapeles debe estar abierto por quien llama.
unsafe fn set_zero_dword(name: PCWSTR) {
    // SAFETY: `name` es una cadena terminada en cero que vive durante la llamada.
    let format = unsafe { RegisterClipboardFormatW(name) };
    if format == 0 {
        log::warn!("portapapeles: no se pudo registrar un formato de exclusión");
        return;
    }
    // SAFETY: reserva un bloque movible de 4 bytes; el resultado se revisa.
    let Ok(block) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, 4) }) else {
        return;
    };
    // SAFETY: `block` es un bloque válido recién reservado.
    let ptr = unsafe { GlobalLock(block) }.cast::<u32>();
    if ptr.is_null() {
        // SAFETY: el bloque es nuestro y nadie más lo tiene.
        let _ = unsafe { GlobalFree(Some(block)) };
        return;
    }
    // SAFETY: `ptr` apunta a 4 bytes reservados y bloqueados, alineados a 8 por `GlobalAlloc`.
    unsafe { ptr.write(0) };
    // SAFETY: el bloque está bloqueado por nosotros.
    let _ = unsafe { GlobalUnlock(block) };
    // SAFETY: el portapapeles está abierto (lo exige quien llama); si Windows acepta el
    // bloque, pasa a ser suyo.
    if unsafe { SetClipboardData(format, Some(HANDLE(block.0))) }.is_err() {
        // SAFETY: Windows no aceptó el bloque: sigue siendo nuestro.
        let _ = unsafe { GlobalFree(Some(block)) };
    }
}

/// Copia `text` como texto Unicode, marcado para que no entre al historial ni a la nube, y
/// devuelve el número de secuencia del portapapeles ya con lo copiado (`None` si falló).
pub(crate) fn copy_secret_text(hwnd: HWND, text: &str) -> Option<u32> {
    let units = text.encode_utf16().count() + 1;
    let bytes = units.checked_mul(2)?;
    // SAFETY: se cierra más abajo en todos los caminos donde `open` devolvió `true`.
    if !unsafe { open(hwnd) } {
        log::warn!("portapapeles: no se pudo abrir");
        return None;
    }
    let result = (|| {
        // SAFETY: el portapapeles está abierto por este hilo.
        if unsafe { EmptyClipboard() }.is_err() {
            return None;
        }
        // SAFETY: reserva un bloque movible; el resultado se revisa.
        let block: HGLOBAL = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) }.ok()?;
        // SAFETY: `block` es válido y recién reservado.
        let ptr = unsafe { GlobalLock(block) }.cast::<u16>();
        if ptr.is_null() {
            // SAFETY: el bloque es nuestro.
            let _ = unsafe { GlobalFree(Some(block)) };
            return None;
        }
        // SAFETY: el bloque tiene `units` unidades de 16 bits; se escriben exactamente las del
        // texto más el cero final, directo en la memoria que recibe Windows (sin copia
        // intermedia en memoria propia).
        unsafe {
            let mut at = ptr;
            for unit in text.encode_utf16() {
                at.write(unit);
                at = at.add(1);
            }
            at.write(0);
        }
        // SAFETY: el bloque está bloqueado por nosotros.
        let _ = unsafe { GlobalUnlock(block) };
        // SAFETY: portapapeles abierto; si Windows acepta el bloque, pasa a ser suyo.
        if unsafe { SetClipboardData(CF_UNICODETEXT, Some(HANDLE(block.0))) }.is_err() {
            // SAFETY: Windows no aceptó el bloque: sigue siendo nuestro. Se pierde el texto
            // sin dejar copia propia.
            let _ = unsafe { GlobalFree(Some(block)) };
            return None;
        }
        // SAFETY: portapapeles abierto por este hilo en las tres llamadas.
        unsafe {
            set_zero_dword(w!("ExcludeClipboardContentFromMonitorProcessing"));
            set_zero_dword(w!("CanIncludeInClipboardHistory"));
            set_zero_dword(w!("CanUploadToCloudClipboard"));
        }
        // Con el portapapeles aún abierto nadie más lo cambia: la secuencia es la de lo copiado.
        Some(clipboard_sequence())
    })();
    // SAFETY: lo abrió `open` más arriba.
    let _ = unsafe { CloseClipboard() };
    if result.is_none() {
        log::warn!("portapapeles: no se pudo copiar");
    }
    result
}

/// Vacía el portapapeles solo si su número de secuencia sigue siendo `sequence` (nadie copió
/// otra cosa desde entonces). Devuelve si lo vació.
pub(crate) fn clear_if_unchanged(hwnd: HWND, sequence: u32) -> bool {
    // SAFETY: se cierra más abajo en todos los caminos donde `open` devolvió `true`.
    if !unsafe { open(hwnd) } {
        return false;
    }
    // Con el portapapeles abierto la comparación y el vaciado no se separan.
    let cleared = clipboard_sequence() == sequence
        // SAFETY: el portapapeles está abierto por este hilo.
        && unsafe { EmptyClipboard() }.is_ok();
    // SAFETY: lo abrió `open` más arriba.
    let _ = unsafe { CloseClipboard() };
    cleared
}

/// Pide a Windows los avisos de bloqueo y desbloqueo de la sesión para `hwnd`
/// (`WM_WTSSESSION_CHANGE`). Devuelve si quedó registrado.
pub(crate) fn register_session_notifications(hwnd: HWND) -> bool {
    // SAFETY: `hwnd` es una ventana propia y vive durante la llamada.
    unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok()
}

/// Deja de recibir los avisos de sesión. Sin efecto si no estaba registrada.
pub(crate) fn unregister_session_notifications(hwnd: HWND) {
    // SAFETY: `hwnd` es la ventana que se registró; si no estaba, falla sin efecto.
    let _ = unsafe { WTSUnRegisterSessionNotification(hwnd) };
}

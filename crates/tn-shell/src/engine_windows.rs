//! Ícono de TECNO NAV en las ventanas propias del motor: las herramientas de desarrollo (F12),
//! que el motor crea en su proceso y con su propio ícono.
//!
//! El motor no avisa cuándo las abre. Se escucha, solo del proceso del motor, que una de sus
//! ventanas pase al frente (`EVENT_SYSTEM_FOREGROUND`, fuera de contexto: Windows lo entrega al
//! bucle de mensajes). Sin ventanas del motor al frente no llega nada: no despierta en reposo.

use std::cell::{Cell, RefCell};

use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            EVENT_SYSTEM_FOREGROUND, GA_ROOT, GW_OWNER, GWL_STYLE, GetAncestor, GetClassNameW,
            GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId, ICON_BIG, ICON_SMALL,
            OBJID_WINDOW, SendNotifyMessageW, WINEVENT_OUTOFCONTEXT, WM_SETICON, WS_CAPTION,
        },
    },
};

use crate::appicon::{self, AppIcons};

/// Clase de las ventanas del motor.
const ENGINE_CLASS: &str = "Chrome_WidgetWin_";

/// Escucha puesta sobre un proceso del motor.
struct Hook {
    pid: u32,
    handle: HWINEVENTHOOK,
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: la puso este hilo con `SetWinEventHook` y no se usa después.
        let _ = unsafe { UnhookWinEvent(self.handle) };
    }
}

thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    /// Los íconos viven mientras viva el proceso: las ventanas del motor los usan sin copiarlos.
    static ICONS: Cell<Option<AppIcons>> = const { Cell::new(None) };
}

/// Pone el ícono de TECNO NAV a las ventanas con título que abra el proceso del motor `pid`. Se
/// llama al crear cada vista: con el mismo proceso no hace nada, con otro cambia la escucha.
pub fn brand_engine_windows(pid: u32) {
    HOOK.with(|slot| {
        let mut slot = slot.borrow_mut();
        if pid == 0 || slot.as_ref().is_some_and(|hook| hook.pid == pid) {
            return;
        }
        *slot = None;
        // SAFETY: escucha fuera de contexto, sin módulo, con una función de este programa; se
        // quita en `Drop`.
        let handle = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(on_foreground),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if handle.is_invalid() {
            log::warn!("no se pudo escuchar las ventanas del motor");
            return;
        }
        *slot = Some(Hook { pid, handle });
    });
}

unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if event == EVENT_SYSTEM_FOREGROUND
        && object == OBJID_WINDOW.0
        && child == 0
        && is_engine_window(hwnd)
    {
        set_icon(hwnd);
    }
}

/// Ventana suelta del motor: de su proceso y su clase, con barra de título y sin dueña.
fn is_engine_window(hwnd: HWND) -> bool {
    let Some(pid) = HOOK.with(|slot| {
        slot.try_borrow()
            .ok()
            .and_then(|slot| slot.as_ref().map(|hook| hook.pid))
    }) else {
        return false;
    };
    let mut owner_pid = 0;
    let mut class = [0u16; 64];
    // SAFETY: consultas sobre una ventana de otro proceso; los destinos viven durante las
    // llamadas y, si la ventana ya no existe, fallan sin efecto.
    let (read, style, root, owned) = unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut owner_pid));
        (
            GetClassNameW(hwnd, &mut class),
            GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
            GetAncestor(hwnd, GA_ROOT),
            GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()),
        )
    };
    let class = String::from_utf16_lossy(&class[..read.max(0) as usize]);
    owner_pid == pid
        && class.starts_with(ENGINE_CLASS)
        && style & WS_CAPTION.0 == WS_CAPTION.0
        && root == hwnd
        && !owned
}

fn set_icon(hwnd: HWND) {
    let icons = ICONS.get().unwrap_or_else(|| {
        // SAFETY: consulta sin punteros; con una ventana que ya no existe devuelve 0.
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let icons = appicon::build(dpi);
        ICONS.set(Some(icons));
        icons
    });
    for (kind, icon) in [(ICON_BIG, icons.big), (ICON_SMALL, icons.small)] {
        if icon.is_invalid() {
            continue;
        }
        // SAFETY: los íconos viven hasta el fin del proceso. No espera a la otra ventana.
        let _ = unsafe {
            SendNotifyMessageW(
                hwnd,
                WM_SETICON,
                WPARAM(kind as usize),
                LPARAM(icon.0 as isize),
            )
        };
    }
}

/// Espera, como mucho `timeout`, a que termine el proceso del motor `pid`. Se usa al reiniciar
/// TECNO NAV desde Ajustes › Desarrollo, con la ventana ya cerrada: el motor no arranca con
/// otras banderas sobre la misma carpeta mientras el proceso viejo siga vivo. `true` si
/// terminó (o ya no existía).
pub fn wait_engine_exit(pid: u32, timeout: std::time::Duration) -> bool {
    use windows::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    if pid == 0 {
        return true;
    }
    // SAFETY: solo pide permiso de espera sobre el proceso; un `pid` que ya no existe da error.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return true;
    };
    let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: `handle` es válido hasta `CloseHandle`, justo después.
    let done = unsafe { WaitForSingleObject(handle, millis) } == WAIT_OBJECT_0;
    // SAFETY: `handle` lo abrió `OpenProcess` arriba y no se usa después.
    let _ = unsafe { CloseHandle(handle) };
    done
}

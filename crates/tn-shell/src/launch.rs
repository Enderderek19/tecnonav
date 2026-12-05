//! Abrir otra ventana de TECNO NAV como un proceso aparte: cada contexto de una persona vive
//! en su propia ventana, como un navegador distinto.
//!
//! Se lanza el mismo ejecutable. La ventana nueva se abre igual que esta: si a esta la
//! lanzaron fuera de la pantalla y sin activarse (las pruebas en segundo plano), la nueva
//! también; si la abrió el Explorador, se abre normal.

use std::{mem::size_of, os::windows::ffi::OsStrExt};

use windows::{
    Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            CreateProcessW, GetStartupInfoW, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
            STARTF_USEPOSITION, STARTF_USESHOWWINDOW, STARTF_USESIZE, STARTUPINFOW,
        },
    },
    core::PWSTR,
};

/// Lanza este mismo ejecutable con `args` y no espera a que arranque. Los argumentos no
/// pueden estar vacíos ni llevar espacios o comillas (son marcas propias, no texto de nadie).
/// Devuelve si el proceso se creó.
pub fn launch_sibling(args: &[String]) -> bool {
    if args
        .iter()
        .any(|a| a.is_empty() || a.chars().any(|c| c == '"' || c.is_whitespace()))
    {
        log::warn!("argumento no válido para abrir otra ventana");
        return false;
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(err) => {
            log::warn!("no se encontró el ejecutable para abrir otra ventana: {err}");
            return false;
        }
    };
    let mut line: Vec<u16> = Vec::new();
    line.push(u16::from(b'"'));
    line.extend(exe.as_os_str().encode_wide());
    line.push(u16::from(b'"'));
    for arg in args {
        line.push(u16::from(b' '));
        line.extend(arg.encode_utf16());
    }
    line.push(0);

    let mut own = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `own` es un destino válido con `cb` fijado.
    unsafe { GetStartupInfoW(&mut own) };
    let inherited = STARTF_USESHOWWINDOW | STARTF_USEPOSITION | STARTF_USESIZE;
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: own.dwFlags & inherited,
        wShowWindow: own.wShowWindow,
        dwX: own.dwX,
        dwY: own.dwY,
        dwXSize: own.dwXSize,
        dwYSize: own.dwYSize,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: `line` es un búfer escribible terminado en cero que vive durante la llamada, como
    // pide `CreateProcessW`; `startup` e `info` son estructuras válidas. No se heredan handles.
    let created = unsafe {
        CreateProcessW(
            None,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            None,
            &startup,
            &mut info,
        )
    };
    match created {
        Ok(()) => {
            // SAFETY: handles recién devueltos por `CreateProcessW`; no se usan más.
            unsafe {
                let _ = CloseHandle(info.hThread);
                let _ = CloseHandle(info.hProcess);
            }
            true
        }
        Err(err) => {
            log::warn!("no se pudo abrir otra ventana: {err}");
            false
        }
    }
}

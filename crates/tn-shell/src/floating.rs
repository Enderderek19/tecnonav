//! Muestra los paneles propios (sugerencias, escudo, descargas, permisos, avisos) por encima de
//! su ventana.
//!
//! Los paneles se crean una vez y se ocultan. Windows mantiene un panel sobre su dueña mientras
//! está a la vista; si la dueña sube en el orden con el panel oculto (por ejemplo, al cerrarse un
//! diálogo «Guardar como»), el panel se queda debajo y al mostrarlo no se ve.

use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        GW_HWNDPREV, GW_OWNER, GetWindow, HWND_TOP, IsWindowVisible, SET_WINDOW_POS_FLAGS,
        SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos,
    },
};

/// Dónde entra un panel en el orden de ventanas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Ya está donde debe: no se toca.
    Keep,
    /// Debajo de esta ventana, que es la que está justo encima de la dueña.
    Below(isize),
    /// La dueña es la primera: el panel pasa a serlo.
    Top,
}

/// `shown`: el panel ya está a la vista. `above`: la ventana justo encima de la dueña.
fn place(shown: bool, panel: isize, above: Option<isize>) -> Place {
    match above {
        _ if shown => Place::Keep,
        Some(above) if above == panel => Place::Keep,
        Some(above) => Place::Below(above),
        None => Place::Top,
    }
}

/// Coloca y muestra `hwnd` justo encima de su dueña, sin activarlo, sin mover a la dueña y sin
/// pasar por delante de otros programas.
pub(crate) fn show(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: consultas sin punteros sobre ventanas; un identificador viejo da error.
    let (shown, above) = unsafe {
        let above = GetWindow(hwnd, GW_OWNER)
            .ok()
            .and_then(|owner| GetWindow(owner, GW_HWNDPREV).ok());
        (IsWindowVisible(hwnd).as_bool(), above)
    };
    let (after, order) = match place(shown, hwnd.0 as isize, above.map(|w| w.0 as isize)) {
        Place::Keep => (None, SWP_NOZORDER),
        Place::Below(_) => (above, SET_WINDOW_POS_FLAGS(0)),
        Place::Top => (Some(HWND_TOP), SET_WINDOW_POS_FLAGS(0)),
    };
    let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
    // SAFETY: ventana propia. Si la de referencia se cerró entre medias, la llamada falla y se
    // repite sin tocar el orden.
    unsafe {
        if SetWindowPos(hwnd, after, x, y, width, height, flags | order).is_err() {
            let _ = SetWindowPos(hwnd, None, x, y, width, height, flags | SWP_NOZORDER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_panel_a_la_vista_no_cambia_de_orden() {
        assert_eq!(place(true, 7, None), Place::Keep);
        assert_eq!(place(true, 7, Some(9)), Place::Keep);
    }

    #[test]
    fn un_panel_oculto_entra_justo_encima_de_su_ventana() {
        assert_eq!(place(false, 7, Some(7)), Place::Keep);
        assert_eq!(place(false, 7, Some(9)), Place::Below(9));
        assert_eq!(place(false, 7, None), Place::Top);
    }
}

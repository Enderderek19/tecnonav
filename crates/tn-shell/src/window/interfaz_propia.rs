//! Enganches de la interfaz propia de la página (Etapa 10) con la ventana principal: barra de
//! búsqueda, menú de clic derecho, burbuja de estado, indicador de zoom y avisos de página.
//!
//! Vive aparte de `window.rs` para que ese archivo solo lleve los enganches mínimos. El dibujo y
//! los mensajes de cada pieza están en sus módulos (`find_bar`, `status_bubble`, `page_dialog`);
//! aquí solo se pone cada una sobre la ventana, con su tema, su escala y el área de la página.

use std::rc::Rc;

use windows::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::ClientToScreen,
};

use super::{State, Window};
use crate::{
    FindEvent, FindView, PageAnswer, PageDialog, ShellEvent, dialog, find_bar,
    menu::{self, MenuEntry},
    page_dialog, status_bubble,
};

impl State {
    /// El área de la página en píxeles de pantalla.
    pub(super) fn content_screen(&self) -> RECT {
        let r = self.content_rect();
        let mut a = POINT { x: r.x, y: r.y };
        let mut b = POINT {
            x: r.x + r.width,
            y: r.y + r.height,
        };
        // SAFETY: ventana propia; los puntos son destinos válidos durante cada llamada.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut a);
            let _ = ClientToScreen(self.hwnd, &mut b);
        }
        RECT {
            left: a.x,
            top: a.y,
            right: b.x,
            bottom: b.y,
        }
    }

    fn dpi_and_theme(&self) -> (u32, crate::Theme) {
        let model = self.model.borrow();
        (model.dpi, model.theme)
    }

    /// La ventana se movió, cambió de tamaño o de escala, o el área de la página cambió: la barra
    /// de búsqueda sigue a la esquina de la página y la burbuja de estado se esconde (volverá
    /// con el próximo texto). Si la escala cambió, la barra se cierra y se avisa para que quien
    /// integra detenga la búsqueda.
    pub(super) fn place_interfaz(&self) {
        self.drop_notice();
        self.hide_tip();
        if find_bar::owner_window() != Some(self.hwnd) {
            return;
        }
        let (dpi, _) = self.dpi_and_theme();
        if !find_bar::place(self.content_screen(), dpi) {
            find_bar::hide();
            self.emit(ShellEvent::Find(FindEvent::Close));
        }
    }
}

impl Window {
    /// Abre la barra de búsqueda arriba a la derecha del área de la página y le da el foco; con
    /// la barra ya abierta, solo le da el foco y selecciona su texto. Lo que la persona hace en
    /// ella llega como [`ShellEvent::Find`]. `false` si no se pudo abrir (pantalla completa,
    /// selector de persona o error de ventana).
    pub fn show_find(&self, view: &FindView) -> bool {
        if self.state.fullscreen.get() || self.state.gate_on.get() {
            return false;
        }
        let weak = Rc::downgrade(&self.state);
        let emit: Rc<dyn Fn(FindEvent)> = Rc::new(move |event| {
            if let Some(state) = weak.upgrade() {
                state.emit(ShellEvent::Find(event));
            }
        });
        let (dpi, theme) = self.state.dpi_and_theme();
        find_bar::show(
            self.hwnd,
            self.state.content_screen(),
            theme,
            dpi,
            view,
            emit,
        )
    }

    /// Cierra la barra de búsqueda sin emitir [`FindEvent::Close`] (quien integra ya lo decidió).
    pub fn hide_find(&self) {
        if find_bar::owner_window() == Some(self.hwnd) {
            find_bar::hide();
        }
    }

    /// ¿Está abierta la barra de búsqueda?
    pub fn find_open(&self) -> bool {
        find_bar::owner_window() == Some(self.hwnd)
    }

    /// Pone el texto del campo de la barra sin avisarlo como pulsación.
    pub fn set_find_text(&self, text: &str) {
        if find_bar::owner_window() == Some(self.hwnd) {
            find_bar::set_text(text);
        }
    }

    /// Selecciona todo el texto del campo y le da el foco.
    pub fn focus_find(&self) {
        if find_bar::owner_window() == Some(self.hwnd) {
            find_bar::focus_select();
        }
    }

    /// Resultado de la búsqueda para el contador («3 de 12»): total de coincidencias y la activa
    /// (desde 1). `None` en el total deja el contador vacío (aún sin resultado).
    pub fn set_find_result(&self, count: Option<i32>, active: Option<i32>) {
        if find_bar::owner_window() == Some(self.hwnd) {
            find_bar::set_result(count, active);
        }
    }

    /// Abre `entries` (el menú propio) en el punto `(x, y)` del área cliente de la ventana, en
    /// píxeles físicos, y espera la elección. Devuelve la orden elegida, o `None` si se cerró
    /// sin elegir. Es el menú del clic derecho sobre la página.
    pub fn pick_page_menu(&self, entries: Vec<MenuEntry>, x: i32, y: i32) -> Option<usize> {
        let mut at = POINT { x, y };
        // SAFETY: ventana propia; el punto es un destino válido durante la llamada.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut at);
        }
        let anchor = RECT {
            left: at.x,
            top: at.y,
            right: at.x,
            bottom: at.y,
        };
        self.state.track_menu(entries, anchor, menu::Align::Left)
    }

    /// Texto de la burbuja de estado (el destino del enlace bajo el puntero). Vacío la esconde,
    /// salvo que muestre una nota pasajera ([`Window::flash`]), que se quita sola.
    pub fn set_status_text(&self, text: &str) {
        if self.state.fullscreen.get() || self.state.gate_on.get() {
            self.state.drop_notice();
            return;
        }
        if text.is_empty() && self.state.notice_on.get() {
            return;
        }
        self.state.drop_notice();
        let (dpi, theme) = self.state.dpi_and_theme();
        status_bubble::show(self.hwnd, self.state.content_screen(), theme, dpi, text);
    }

    /// Indicador de zoom de la barra de direcciones: `Some(110)` lo muestra; `None` (zoom normal)
    /// lo quita. Solo repinta si cambió.
    pub fn set_zoom_label(&self, percent: Option<u32>) {
        if self.state.zoom_percent.replace(percent) == percent {
            return;
        }
        self.state.relayout_edit();
        self.state.invalidate_chrome();
    }

    /// Aviso de página (`alert`, `confirm`, `prompt`, `beforeunload`, autenticación): diálogo
    /// propio, modal a la ventana. Espera la respuesta.
    pub fn show_page_dialog(&self, spec: &PageDialog) -> PageAnswer {
        let (prompt, mut options) = page_dialog::build(spec);
        if spec.own && !self.state.fullscreen.get() {
            let (x, y, _, _) = self.state.save_rect_px(0);
            options.anchor = Some((x, y));
        }
        let (dpi, theme) = self.state.dpi_and_theme();
        // Lo que esté abierto sobre la página (lista, paneles, burbuja) se cierra antes.
        self.state.drop_notice();
        self.state.hide_tip();
        self.state.hide_suggestions();
        self.state.hide_shield_panel();
        // La barra de búsqueda es otra ventana: queda quieta mientras el diálogo es modal.
        find_bar::set_enabled(false);
        let outcome = dialog::prompt_with(self.hwnd, prompt, dpi, theme, options);
        find_bar::set_enabled(true);
        page_dialog::answer(outcome)
    }
}

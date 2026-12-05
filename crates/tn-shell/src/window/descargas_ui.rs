//! Panel de descargas y pantalla de impresión dentro de la ventana principal.
//!
//! Va aparte de `window.rs` para no engordarlo: aquí vive el estado del panel (la lista de la
//! sesión que le da quien integra, si hubo alguna descarga y el desplazamiento) y los métodos
//! públicos de [`Window`]; en `window.rs` solo quedan los enganches (el campo, el botón de la
//! barra, la tecla, la rueda y el cierre junto al panel del escudo).
//!
//! Sin temporizadores ni hilos: el panel solo repinta cuando llega un cambio visible de la lista
//! (ver [`downloads_panel::visibly_equal`]) o la persona lo usa.

use std::path::PathBuf;

use super::*;
use crate::{
    DownloadAction, DownloadItem, PrintAnswer, PrintChoices, PrintForm, downloads_panel,
    downloads_panel::{Hit, Look, PanelView},
    native, print_dialog,
};

/// Estado del botón y del panel de descargas.
#[derive(Default)]
pub(super) struct DownloadsUi {
    /// Las descargas de la sesión de esta ventana, la más nueva primero.
    items: RefCell<Vec<DownloadItem>>,
    /// Hubo alguna descarga en esta sesión: el botón existe.
    ever: Cell<bool>,
    /// `Some` solo mientras el panel está abierto.
    panel: RefCell<Option<PanelModel>>,
    /// Ventana del panel; se crea la primera vez que se abre.
    hwnd: Cell<Option<HWND>>,
    /// Lugar y tamaño con que quedó puesta la ventana del panel, en píxeles de pantalla.
    placed: Cell<RECT>,
    renderer: RefCell<Option<downloads_panel::PanelRenderer>>,
}

/// Contenido vivo del panel abierto.
struct PanelModel {
    /// Primera fila a la vista (índice de la lista).
    scroll: usize,
    look: Look,
    /// Descarga de la fila apretada: si la lista se corre antes de soltar, no se activa otra.
    pressed_id: Option<u64>,
}

impl DownloadsUi {
    /// ¿Se muestra el botón de descargas?
    pub(super) fn visible(&self) -> bool {
        self.ever.get()
    }

    /// Avance de lo que está en curso, para la barrita del botón.
    pub(super) fn ring(&self) -> Option<f32> {
        self.items
            .try_borrow()
            .ok()
            .and_then(|items| downloads_panel::overall_progress(&items))
    }
}

/// Filas de la lista que se ven con ese desplazamiento.
fn shown_range(total: usize, scroll: usize) -> std::ops::Range<usize> {
    let scroll = scroll.min(downloads_panel::max_scroll(total));
    scroll..scroll + downloads_panel::visible_rows(total, scroll)
}

impl Window {
    /// Pone al día la lista de descargas de la sesión (la más nueva primero; se guardan hasta
    /// [`downloads_panel::MAX_ITEMS`]). El botón de la barra aparece con la primera descarga.
    /// Solo repinta si cambió algo que se ve: la barrita del botón o, con el panel abierto, la
    /// lista.
    pub fn set_downloads(&self, items: Vec<DownloadItem>) {
        self.state.set_downloads(items);
    }

    /// Hay (o ya no hay) descargas guardadas de otras sesiones: con ellas el botón está en la barra
    /// desde el arranque.
    pub fn set_saved_downloads(&self, any: bool) {
        self.state.set_saved_downloads(any);
    }

    /// Pone al día una sola descarga de la lista (un avance). `false` si esta ventana no la tiene:
    /// entonces toca darle la lista entera con [`Self::set_downloads`].
    pub fn update_download(&self, item: &DownloadItem) -> bool {
        self.state.update_download(item)
    }

    /// Abre o cierra el panel de descargas (Ctrl+J). Sin descargas todavía no hay botón: no
    /// hace nada.
    pub fn toggle_downloads_panel(&self) {
        if self.state.downloads_panel_visible() {
            self.state.hide_downloads_panel();
        } else {
            self.state.show_downloads_panel();
        }
    }

    /// ¿Está abierto el panel de descargas?
    pub fn downloads_panel_open(&self) -> bool {
        self.state.downloads_panel_visible()
    }

    /// Cierra el panel de descargas si estaba abierto.
    pub fn hide_downloads_panel(&self) {
        self.state.hide_downloads_panel();
    }

    /// Muestra la pantalla de impresión propia y espera (es modal, como los diálogos). `validate`
    /// revisa lo elegido antes de cerrar: su error, en español, se muestra en la pantalla.
    pub fn show_print_dialog(
        &self,
        form: &PrintForm,
        validate: impl Fn(&PrintChoices) -> std::result::Result<(), String> + 'static,
    ) -> PrintAnswer {
        let (dpi, theme) = {
            let model = self.state.model.borrow();
            (model.dpi, model.theme)
        };
        self.state.hide_suggestions();
        self.state.hide_shield_panel();
        print_dialog::run(self.state.hwnd, form, Box::new(validate), dpi, theme)
    }

    /// Diálogo de Windows para elegir dónde guardar un PDF (carpeta Documentos, filtro `.pdf`,
    /// `suggested` como nombre sin extensión). `None` si se cancela.
    pub fn choose_pdf_path(&self, suggested: &str) -> Option<PathBuf> {
        self.state.hide_shield_panel();
        native::choose_pdf_path(self.state.hwnd, suggested)
    }
}

impl State {
    /// La barrita del botón de descargas avanzó: solo ese botón.
    fn kick_downloads_button(&self) {
        match self.layout().downloads {
            Some(rect) => self.kick_areas(&[rect]),
            None => self.kick(),
        }
    }

    pub(super) fn downloads_panel_visible(&self) -> bool {
        self.downloads_ui
            .panel
            .try_borrow()
            .is_ok_and(|panel| panel.is_some())
    }

    fn set_downloads(&self, mut items: Vec<DownloadItem>) {
        items.truncate(downloads_panel::MAX_ITEMS);
        let ui = &self.downloads_ui;
        let (same, ring_before) = {
            let old = ui.items.borrow();
            (
                downloads_panel::visibly_equal(&old, &items),
                downloads_panel::overall_progress(&old),
            )
        };
        let ring_after = downloads_panel::overall_progress(&items);
        let had_button = ui.ever.get();
        if !items.is_empty() {
            ui.ever.set(true);
        }
        *ui.items.borrow_mut() = items;
        if had_button != ui.ever.get() {
            // El botón aparece y la barra de direcciones se acorta.
            self.relayout_edit();
            self.kick();
        } else if ring_before != ring_after {
            self.kick_downloads_button();
        }
        if same {
            return;
        }
        let total = ui.items.borrow().len();
        if let Some(model) = ui.panel.borrow_mut().as_mut() {
            model.scroll = model.scroll.min(downloads_panel::max_scroll(total));
        }
        if self.downloads_panel_visible() {
            self.place_downloads_panel();
            self.redraw_downloads_panel();
        }
    }

    fn set_saved_downloads(&self, any: bool) {
        let ui = &self.downloads_ui;
        let keep = any || !ui.items.borrow().is_empty() || self.downloads_panel_visible();
        if ui.ever.replace(keep) != keep {
            self.relayout_edit();
            self.kick();
        }
    }

    /// Un avance: compara y guarda solo esa descarga, sin copiar la lista (llegan muchos por
    /// segundo con una descarga rápida).
    fn update_download(&self, item: &DownloadItem) -> bool {
        let ui = &self.downloads_ui;
        let (same, ring_changed) = {
            let mut items = ui.items.borrow_mut();
            let Some(at) = items.iter().position(|i| i.id == item.id) else {
                return false;
            };
            let before = downloads_panel::overall_progress(&items);
            let same = downloads_panel::visibly_equal(
                std::slice::from_ref(&items[at]),
                std::slice::from_ref(item),
            );
            items[at].clone_from(item);
            (same, before != downloads_panel::overall_progress(&items))
        };
        if ring_changed {
            self.kick_downloads_button();
        }
        if !same && self.downloads_panel_visible() {
            self.redraw_downloads_panel();
        }
        true
    }

    /// Abre el panel bajo el botón de descargas, con su borde derecho alineado al del botón. Sin
    /// activarlo: el foco sigue donde estaba. Toma la captura del ratón para que un clic fuera
    /// (incluso sobre la página web) lo cierre.
    pub(super) fn show_downloads_panel(&self) {
        if self.fullscreen.get() || self.gate_on.get() {
            return;
        }
        // Pedido sin descargas en esta sesión (Ctrl+J o el menú ···): el botón aparece para
        // anclar el panel, que muestra la lista vacía y «Abrir la carpeta de descargas». Antes
        // no pasaba nada, sin ningún aviso.
        if !self.downloads_ui.visible() {
            self.downloads_ui.ever.set(true);
            self.relayout_edit();
            self.kick();
        }
        self.hide_suggestions();
        self.hide_shield_panel();
        let ui = &self.downloads_ui;
        let hwnd = match ui.hwnd.get() {
            Some(hwnd) => hwnd,
            None => {
                let Some(hwnd) =
                    downloads_panel::create_window(self.hwnd, Some(downloads_panel_proc))
                else {
                    log::warn!("no se pudo crear el panel de descargas");
                    return;
                };
                ui.hwnd.set(Some(hwnd));
                hwnd
            }
        };
        *ui.panel.borrow_mut() = Some(PanelModel {
            scroll: 0,
            look: Look::default(),
            pressed_id: None,
        });
        // Se abre ya dibujado: la ventana se muestra sin componerse en el escritorio, se pinta
        // (la primera vez también se crea su dibujo) y entonces se destapa. Antes salía en
        // blanco y se llenaba después.
        let theme = self.model.borrow().theme;
        downloads_panel::set_border(hwnd, theme);
        downloads_panel::set_cloaked(hwnd, true);
        ui.placed.set(RECT::default());
        self.place_downloads_panel();
        downloads_panel::set_cloaked(hwnd, false);
        if !self.downloads_panel_visible() {
            return;
        }
        // SAFETY: ventana propia; la captura se suelta al cerrar el panel o al perderla.
        unsafe { SetCapture(hwnd) };
    }

    /// Coloca el panel abierto bajo su botón y le da el alto que piden las filas a la vista. Si
    /// cambió de lugar o de tamaño, lo pinta enseguida: cambiar de tamaño borra lo dibujado y el
    /// repintado normal llega tarde (se veía un parpadeo).
    fn place_downloads_panel(&self) {
        let ui = &self.downloads_ui;
        let Some(hwnd) = ui.hwnd.get() else {
            return;
        };
        let rows = {
            let Some(scroll) = ui.panel.borrow().as_ref().map(|m| m.scroll) else {
                return;
            };
            shown_range(ui.items.borrow().len(), scroll).len()
        };
        let Some(button) = self.layout().downloads else {
            self.hide_downloads_panel();
            return;
        };
        let scale = self.scale();
        let (x, y) = downloads_panel::origin(button);
        let mut origin = POINT {
            x: (x * scale).round() as i32,
            y: (y * scale).round() as i32,
        };
        // SAFETY: `origin` es un destino válido durante la llamada.
        let _ = unsafe { ClientToScreen(self.hwnd, &mut origin) };
        let width = (downloads_panel::WIDTH * scale).round() as i32;
        let height = (downloads_panel::height(rows) * scale).round() as i32;
        let wanted = RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x + width,
            bottom: origin.y + height,
        };
        if ui.placed.replace(wanted) == wanted {
            return;
        }
        crate::floating::show(hwnd, origin.x, origin.y, width, height);
        self.redraw_downloads_panel();
        // SAFETY: ventana propia; aquí no hay nada prestado y el pintado es inmediato.
        let _ = unsafe { UpdateWindow(hwnd) };
    }

    pub(super) fn hide_downloads_panel(&self) {
        let ui = &self.downloads_ui;
        let Ok(mut panel) = ui.panel.try_borrow_mut() else {
            return;
        };
        if panel.take().is_none() {
            return;
        }
        drop(panel);
        if let Some(hwnd) = ui.hwnd.get() {
            // SAFETY: consulta sin punteros; la captura solo se suelta si es del panel.
            if unsafe { GetCapture() } == hwnd {
                // SAFETY: libera la captura propia.
                let _ = unsafe { ReleaseCapture() };
            }
            // SAFETY: ventana propia.
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
    }

    fn redraw_downloads_panel(&self) {
        if let Some(hwnd) = self.downloads_ui.hwnd.get() {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    /// Mueve el desplazamiento `rows` filas (negativo: hacia arriba). `true` si cambió algo.
    fn scroll_downloads(&self, rows: isize) -> bool {
        let ui = &self.downloads_ui;
        let total = ui.items.borrow().len();
        let max = downloads_panel::max_scroll(total);
        let changed = {
            let mut panel = ui.panel.borrow_mut();
            let Some(model) = panel.as_mut() else {
                return false;
            };
            let next = model.scroll.saturating_add_signed(rows).min(max);
            std::mem::replace(&mut model.scroll, next) != next
        };
        if changed {
            self.place_downloads_panel();
            self.redraw_downloads_panel();
        }
        changed
    }

    /// Rueda con el panel abierto: lo desplaza (una fila por muesca). `true` si la atendió.
    pub(super) fn downloads_wheel(&self, delta: i16) -> bool {
        if !self.downloads_panel_visible() {
            return false;
        }
        let steps = (-f32::from(delta) / WHEEL_DELTA).round() as isize;
        if steps != 0 {
            self.scroll_downloads(steps);
        }
        true
    }

    /// Tecla con el panel abierto. `true` si la atendió: Esc lo cierra; flechas y Re/Av Pág lo
    /// desplazan; Tab se queda en él.
    pub(super) fn downloads_panel_key(&self, vk: u16) -> bool {
        match vk {
            v if v == VK_ESCAPE.0 => {
                self.hide_downloads_panel();
                true
            }
            v if v == VK_UP.0 => {
                self.scroll_downloads(-1);
                true
            }
            v if v == VK_DOWN.0 => {
                self.scroll_downloads(1);
                true
            }
            v if v == VK_PRIOR.0 => {
                self.scroll_downloads(-(downloads_panel::MAX_VISIBLE as isize));
                true
            }
            v if v == VK_NEXT.0 => {
                self.scroll_downloads(downloads_panel::MAX_VISIBLE as isize);
                true
            }
            v if v == VK_TAB.0 => true,
            _ => false,
        }
    }

    /// Ratón sobre el panel (con la captura también llegan los movimientos y clics de fuera, con
    /// coordenadas fuera de la ventana). `down`: `Some(true)` al presionar, `Some(false)` al
    /// soltar, `None` al mover.
    fn on_downloads_mouse(&self, x_px: i32, y_px: i32, down: Option<bool>) {
        let scale = self.scale();
        let (x, y) = (x_px as f32 / scale, y_px as f32 / scale);
        let ui = &self.downloads_ui;
        let (hit, inside, target) = {
            let items = ui.items.borrow();
            let panel = ui.panel.borrow();
            let Some(model) = panel.as_ref() else {
                return;
            };
            let range = shown_range(items.len(), model.scroll);
            let shown = &items[range.clone()];
            let height = downloads_panel::height(shown.len());
            let inside = (0.0..downloads_panel::WIDTH).contains(&x) && (0.0..height).contains(&y);
            let hit = if inside {
                downloads_panel::hit(x, y, shown)
            } else {
                None
            };
            // Id de la descarga de la fila pulsada, ya resuelto mientras la lista está prestada.
            let target = match hit {
                Some(hit) => hit
                    .slot()
                    .and_then(|slot| items.get(range.start + slot))
                    .map(|i| i.id),
                None => None,
            };
            (hit, inside, target)
        };
        // Presionar fuera del panel lo cierra (el clic no llega a lo de abajo).
        if down == Some(true) && !inside {
            self.hide_downloads_panel();
            return;
        }
        let mut activate = None;
        let repaint = {
            let mut panel = ui.panel.borrow_mut();
            let Some(model) = panel.as_mut() else {
                return;
            };
            let before = model.look;
            model.look.hover = hit;
            match down {
                Some(true) => {
                    model.look.pressed = hit;
                    model.pressed_id = target;
                }
                Some(false) => {
                    let same = model.look.pressed == hit && model.pressed_id == target;
                    if model.look.pressed.is_some() && same {
                        activate = hit;
                    }
                    model.look.pressed = None;
                    model.pressed_id = None;
                }
                None => {}
            }
            before != model.look
        };
        if repaint {
            self.redraw_downloads_panel();
        }
        if let Some(hit) = activate {
            self.activate_downloads_hit(hit, target);
        }
    }

    /// Un botón del panel soltado sobre sí mismo: avisa a quien integra.
    fn activate_downloads_hit(&self, hit: Hit, target: Option<u64>) {
        let Some(action) = hit.action() else {
            self.hide_downloads_panel();
            return;
        };
        let id = match (action, target) {
            // El pie no habla de ninguna descarga en particular.
            (DownloadAction::OpenFolder | DownloadAction::OpenPage, _) => 0,
            (_, Some(id)) => id,
            (_, None) => return,
        };
        // Abrir algo lleva la atención a otra ventana: el panel se cierra. Pausar, reanudar,
        // cancelar o quitar lo dejan abierto para ver el resultado.
        if matches!(
            action,
            DownloadAction::Open
                | DownloadAction::ShowInFolder
                | DownloadAction::OpenFolder
                | DownloadAction::OpenPage
        ) {
            self.hide_downloads_panel();
        }
        self.emit(ShellEvent::DownloadAction { id, action });
    }

    fn paint_downloads_panel(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `ps` es válido y se empareja con `EndPaint`.
        let _hdc: HDC = unsafe { BeginPaint(hwnd, &mut ps) };
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        let ui = &self.downloads_ui;
        let mut slot = ui.renderer.borrow_mut();
        if slot.is_none() {
            match downloads_panel::PanelRenderer::new(hwnd, dpi) {
                Ok(r) => *slot = Some(r),
                Err(err) => log::error!("no se pudo crear el dibujo del panel de descargas: {err}"),
            }
        }
        let mut lost = false;
        if let Some(renderer) = slot.as_ref()
            && let Some(model) = ui.panel.borrow().as_ref()
        {
            renderer.set_dpi(dpi);
            let items = ui.items.borrow();
            let range = shown_range(items.len(), model.scroll);
            let view = PanelView {
                shown: &items[range.clone()],
                total: items.len(),
                scroll: range.start,
                look: model.look,
            };
            if let Err(err) = renderer.draw(view, theme) {
                if err.code() == D2DERR_RECREATE_TARGET {
                    lost = true;
                } else {
                    log::error!("fallo al dibujar el panel de descargas: {err}");
                }
            }
        }
        if lost {
            *slot = None;
        }
        drop(slot);
        // SAFETY: empareja el `BeginPaint` anterior.
        let _ = unsafe { EndPaint(hwnd, &ps) };
        if lost {
            // SAFETY: ventana propia.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
        }
    }

    fn resize_downloads_panel(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `rect` es un destino válido durante la llamada.
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let mut slot = self.downloads_ui.renderer.borrow_mut();
        if let Some(renderer) = slot.as_ref()
            && renderer
                .resize(
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                )
                .is_err()
        {
            *slot = None;
        }
    }
}

extern "system" fn downloads_panel_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // El panel nunca toma la activación.
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: la dueña del panel es la ventana principal, de nuestra clase.
    let state = unsafe { GetParent(hwnd) }
        .ok()
        // SAFETY: `owner` es la ventana principal de nuestra clase (ver arriba).
        .and_then(|owner| unsafe { shared_state(owner) });
    let (x, y) = lparam_xy(lparam);
    match (msg, state) {
        (WM_PAINT, Some(state)) => {
            state.paint_downloads_panel(hwnd);
            LRESULT(0)
        }
        (WM_SIZE, Some(state)) => {
            state.resize_downloads_panel(hwnd);
            LRESULT(0)
        }
        (WM_MOUSEMOVE, Some(state)) => {
            state.on_downloads_mouse(x, y, None);
            LRESULT(0)
        }
        (WM_LBUTTONDOWN, Some(state)) => {
            state.on_downloads_mouse(x, y, Some(true));
            LRESULT(0)
        }
        (WM_LBUTTONUP, Some(state)) => {
            state.on_downloads_mouse(x, y, Some(false));
            LRESULT(0)
        }
        (WM_MOUSEWHEEL, Some(state)) => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
            state.downloads_wheel(delta);
            LRESULT(0)
        }
        // Otra ventana tomó la captura (o se perdió): el panel se cierra.
        (WM_CAPTURECHANGED, Some(state)) => {
            if lparam.0 != hwnd.0 as isize {
                state.hide_downloads_panel();
            }
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_filas_a_la_vista_siguen_al_desplazamiento_y_se_acotan() {
        assert_eq!(shown_range(0, 0), 0..0);
        assert_eq!(shown_range(3, 0), 0..3);
        assert_eq!(shown_range(10, 0), 0..downloads_panel::MAX_VISIBLE);
        assert_eq!(shown_range(10, 2), 2..2 + downloads_panel::MAX_VISIBLE);
        // Un desplazamiento de más cae en el último tramo posible.
        let last = shown_range(10, 99);
        assert_eq!(last.end, 10);
        assert_eq!(last.len(), downloads_panel::MAX_VISIBLE);
    }
}

//! Avisos de la ventana principal: el aviso al pasar el ratón, la nota pasajera de la burbuja,
//! la señal de conexión sin cifrar, el nombre del perfil y el texto guía de la dirección.
//!
//! Vive aparte de `window.rs` para que ese archivo solo lleve los enganches mínimos.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicIsize, Ordering},
};

use windows::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DrawTextW, GetDC, GetMonitorInfoW,
        HFONT, HGDIOBJ, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    },
    UI::{
        Controls::EM_GETRECT,
        Input::KeyboardAndMouse::{TME_HOVER, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent},
        WindowsAndMessaging::{
            CallWindowProcW, DefWindowProcW, GWLP_USERDATA, GWLP_WNDPROC, GetClientRect,
            GetWindowLongPtrW, GetWindowTextLengthW, HideCaret, KillTimer, SendMessageW, SetTimer,
            SetWindowLongPtrW, ShowCaret, WM_GETFONT, WM_PAINT, WNDPROC,
        },
    },
};

use super::{NOTICE_TIMER_ID, State, Target, Window, folder_options};
use crate::{
    ConnectionMark, Theme,
    dialog::{Field, Outcome, Prompt},
    gdi, layout, native, status_bubble,
    theme::colorref,
    tips,
};

/// Texto guía del campo de dirección vacío.
const CUE: &str = "Busque en Google o escriba una dirección";
/// Cuánto se ve la nota pasajera, en milisegundos.
const NOTICE_MS: u32 = 6_000;

impl State {
    /// El puntero entró en otro control: se quita el aviso que hubiera y, si el nuevo lleva uno,
    /// se pide a Windows que avise cuando el puntero se quede quieto.
    pub(super) fn arm_tip(&self, target: Target) {
        self.hide_tip();
        if self.tip_text(target).is_none() {
            return;
        }
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_HOVER | TME_LEAVE,
            hwndTrack: self.hwnd,
            dwHoverTime: tips::DELAY_MS,
        };
        // SAFETY: `track` está completa y vive durante la llamada.
        if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
            self.tracking.set(true);
        }
    }

    pub(super) fn hide_tip(&self) {
        status_bubble::hide(status_bubble::Kind::Tip, self.hwnd);
    }

    /// El puntero se quedó quieto: se muestra el aviso del control, salvo con algo en la mano.
    pub(super) fn on_mouse_hover(&self, x: i32, y: i32) {
        if self.fullscreen.get() || self.gate_on.get() || self.minimized.get() {
            return;
        }
        // Con algo abierto bajo la barra, el aviso lo taparía.
        if self.shield_panel_visible()
            || self.downloads_panel_visible()
            || self.field_visible()
            || self.permission_visible()
            || self.save_visible()
        {
            return;
        }
        {
            let model = self.model.borrow();
            if model.pressed != Target::None
                || model.tab_drag.is_some_and(|d| d.active)
                || model.bk_drag.is_some_and(|d| d.active)
            {
                return;
            }
        }
        let target = self.hit(x, y);
        let Some(text) = self.tip_text(target) else {
            return;
        };
        let Some(rect) = self.layout().rect_of(target) else {
            return;
        };
        let anchor = self.screen_rect(rect);
        let work = work_area(&anchor);
        let (dpi, theme) = {
            let model = self.model.borrow();
            (model.dpi, model.theme)
        };
        let gap = gdi::px(tips::GAP, dpi as f32 / 96.0);
        status_bubble::present(
            status_bubble::Kind::Tip,
            self.hwnd,
            theme,
            dpi,
            &text,
            |width, height| tips::origin(&anchor, width, height, &work, gap),
            work.right - work.left,
        );
    }

    fn tip_text(&self, target: Target) -> Option<String> {
        let model = self.model.borrow();
        let tab = match target {
            Target::Tab(i) | Target::TabClose(i) | Target::TabAudio(i) => model.tabs.get(i),
            _ => None,
        };
        let bookmark = match target {
            Target::Bookmark(i) => model.bookmarks.get(i).map(|b| b.title.as_str()),
            _ => None,
        };
        tips::text(
            target,
            &tips::TipState {
                loading: model.loading,
                star: model.bk_page.is_some().then_some(model.starred),
                shield: model.shield,
                profile: &model.profile_name,
                theme: model.theme,
                connection: model.connection,
                tab: tab.map(|t| tips::TabTip {
                    title: &t.title,
                    asleep: model.sleeping.contains(&t.id),
                    audio: t.audio,
                }),
                bookmark,
            },
        )
    }

    /// Venció el plazo de la nota pasajera.
    pub(super) fn on_notice_timer(&self) {
        // SAFETY: ventana propia; apaga el temporizador de un disparo.
        let _ = unsafe { KillTimer(Some(self.hwnd), NOTICE_TIMER_ID) };
        if self.notice_on.replace(false) {
            status_bubble::hide(status_bubble::Kind::Status, self.hwnd);
        }
    }

    /// Esconde la burbuja y olvida la nota pasajera que tuviera.
    pub(super) fn drop_notice(&self) {
        if self.notice_on.replace(false) {
            // SAFETY: ventana propia; apaga el temporizador de un disparo.
            let _ = unsafe { KillTimer(Some(self.hwnd), NOTICE_TIMER_ID) };
        }
        status_bubble::hide(status_bubble::Kind::Status, self.hwnd);
    }

    /// Ancho (DIP) de un rótulo de la barra; aproximado si todavía no hay con qué medir.
    fn label_width(&self, text: &str) -> f32 {
        match self.renderer.try_borrow().ok().as_ref() {
            Some(slot) if slot.is_some() => slot.as_ref().map_or(0.0, |r| r.measure_label(text)),
            _ => text.chars().count() as f32 * 7.0,
        }
    }

    /// El campo de dirección quedó vacío o dejó de estarlo: se repinta entero, para que el
    /// texto guía no deje rastro.
    pub(super) fn refresh_cue(&self) {
        // SAFETY: consulta sobre un control propio.
        let empty = unsafe { GetWindowTextLengthW(self.edit) } == 0;
        if self.cue_on.replace(empty) != empty {
            // SAFETY: control propio.
            let _ = unsafe { InvalidateRect(Some(self.edit), None, true) };
        }
    }
}

impl Window {
    /// Nota pasajera en la burbuja de abajo a la izquierda: confirma algo que se acaba de hacer.
    /// Se quita sola a los pocos segundos o cuando hay algo más que decir.
    pub fn flash(&self, text: &str) {
        let state = &self.state;
        if state.fullscreen.get() || state.gate_on.get() || state.minimized.get() {
            return;
        }
        let (dpi, theme) = {
            let model = state.model.borrow();
            (model.dpi, model.theme)
        };
        status_bubble::show(self.hwnd, state.content_screen(), theme, dpi, text);
        // SAFETY: ventana propia; el temporizador es de un disparo (se apaga al vencer).
        let id = unsafe { SetTimer(Some(self.hwnd), NOTICE_TIMER_ID, NOTICE_MS, None) };
        state.notice_on.set(id != 0);
    }

    /// Señal de conexión sin cifrar a la izquierda de la dirección.
    pub fn set_connection(&self, mark: ConnectionMark) {
        if self.state.model.borrow().connection == mark {
            return;
        }
        // Sin destino de dibujo la medida sería aproximada, y se guarda.
        self.state.ensure_renderer();
        let width = self.state.label_width(mark.label());
        {
            let mut model = self.state.model.borrow_mut();
            model.connection = mark;
            model.connection_w = width;
        }
        self.state.relayout_edit();
        self.state.invalidate_chrome();
    }

    /// Nombre del perfil de la ventana. Con `shown` va escrito junto a su círculo; sin él, solo
    /// en el aviso del botón.
    pub fn set_profile(&self, name: &str, shown: bool) {
        let width = if shown {
            self.state.ensure_renderer();
            self.state.label_width(name)
        } else {
            0.0
        };
        {
            let mut model = self.state.model.borrow_mut();
            let same = model.profile_name == name && (model.profile_w - width).abs() < 0.5;
            if same {
                return;
            }
            model.profile_name = name.to_owned();
            model.profile_w = width;
        }
        self.state.relayout_edit();
        self.state.invalidate_chrome();
    }

    /// Nombre de la carpeta de marcadores `id` (`None`: la barra), si está en la barra.
    pub fn bookmark_folder_name(&self, id: Option<i64>) -> Option<String> {
        folder_options(&self.state.model.borrow().bookmarks)
            .into_iter()
            .find_map(|(folder, name, _)| (folder == id).then_some(name))
    }

    /// Pide el nombre de un perfil nuevo. `None` si se canceló; vacío si se dejó en blanco.
    pub fn prompt_profile_name(&self) -> Option<String> {
        let outcome = self.state.prompt_full(Prompt {
            title: "Perfil nuevo".into(),
            message: Some(
                "Tendrá su propia ventana, con sus cuentas, su historial y sus marcadores. Por \
                 ejemplo: Trabajo."
                    .into(),
            ),
            fields: vec![Field {
                label: "Nombre",
                value: String::new(),
            }],
            choice: None,
            extra: None,
            confirm: "Crear y abrir",
        });
        match outcome {
            Outcome::Saved { values, .. } => Some(
                values
                    .into_iter()
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
            ),
            Outcome::Extra | Outcome::Cancelled => None,
        }
    }

    /// Pide una carpeta con el diálogo de Windows, empezando en `current`. Espera la respuesta.
    pub fn choose_folder(&self, title: &str, current: Option<&Path>) -> Option<PathBuf> {
        native::choose_folder(self.hwnd, title, current)
    }

    /// Pregunta dónde guardar un archivo con el diálogo de Windows. Espera la respuesta.
    pub fn choose_save_path(&self, folder: Option<&Path>, name: &str) -> Option<PathBuf> {
        native::choose_save_path(self.hwnd, folder, name)
    }

    /// Pestañas que están dormidas. No repinta: solo lo dice el aviso de cada una.
    pub fn set_sleeping(&self, tabs: impl IntoIterator<Item = u64>) {
        let mut model = self.state.model.borrow_mut();
        model.sleeping.clear();
        model.sleeping.extend(tabs);
    }
}

/// Área útil del monitor donde está `anchor`; la propia ancla si no se puede saber.
pub(super) fn work_area(anchor: &RECT) -> RECT {
    let point = POINT {
        x: (anchor.left + anchor.right) / 2,
        y: anchor.top,
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` es un destino válido con su tamaño puesto.
    let ok = unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).as_bool()
    };
    if ok { info.rcWork } else { *anchor }
}

/// Procedimiento original de los campos de texto de Windows (es el mismo para todos).
static EDIT_BASE: AtomicIsize = AtomicIsize::new(0);

/// Pone el texto guía en el campo de dirección.
pub(super) fn attach_cue(edit: HWND) {
    // SAFETY: control propio recién creado; `edit_proc` vive todo el proceso.
    let base = unsafe { SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as isize) };
    // Con un error (0) se conserva el que ya se sabía: es el mismo para todos los campos.
    if base != 0 {
        EDIT_BASE.store(base, Ordering::Relaxed);
    }
}

/// Color del texto guía del campo, según el tema.
pub(super) fn set_cue_theme(edit: HWND, theme: Theme) {
    // SAFETY: control propio; su dato de usuario no lo usa nadie más.
    unsafe {
        SetWindowLongPtrW(
            edit,
            GWLP_USERDATA,
            colorref(theme.palette().muted) as isize,
        )
    };
}

extern "system" fn edit_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let base = EDIT_BASE.load(Ordering::Relaxed);
    if base == 0 {
        // SAFETY: argumentos recibidos de Windows, pasados sin cambios.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: `base` es el procedimiento que Windows devolvió al ponerse este en su lugar.
    let result = unsafe {
        let base: WNDPROC = std::mem::transmute::<isize, WNDPROC>(base);
        CallWindowProcW(base, hwnd, msg, wparam, lparam)
    };
    // SAFETY: consulta sobre el control que recibe el mensaje.
    if msg == WM_PAINT && unsafe { GetWindowTextLengthW(hwnd) } == 0 {
        draw_cue(hwnd);
    }
    result
}

fn draw_cue(hwnd: HWND) {
    let mut wide: Vec<u16> = CUE.encode_utf16().collect();
    // SAFETY: control propio, dentro de su pintura; el contexto y lo seleccionado se devuelven
    // antes de salir, y el texto y el rectángulo viven durante las llamadas.
    unsafe {
        let mut area = RECT::default();
        if GetClientRect(hwnd, &mut area).is_err() {
            return;
        }
        let mut text = RECT::default();
        SendMessageW(hwnd, EM_GETRECT, None, Some(LPARAM(&raw mut text as isize)));
        area.left = text.left.max(area.left);
        area.top = text.top.max(area.top);
        let font = HFONT(SendMessageW(hwnd, WM_GETFONT, None, None).0 as *mut _);
        let color = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32;
        let _ = HideCaret(Some(hwnd));
        let hdc = GetDC(Some(hwnd));
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(color));
        DrawTextW(
            hdc,
            &mut wide,
            &mut area,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(hdc, old);
        ReleaseDC(Some(hwnd), hdc);
        let _ = ShowCaret(Some(hwnd));
    }
}

/// Ancho del rótulo de la señal de conexión dentro de su píldora.
pub(super) fn connection_width(mark: ConnectionMark, text: f32) -> Option<f32> {
    (mark != ConnectionMark::None).then_some(text + 2.0 * layout::CONNECTION_PADDING)
}

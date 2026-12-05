//! Varias ventanas del mismo perfil dentro de un solo proceso (Etapa 9.2).
//!
//! # Diseño
//!
//! Hay una sola [`App`] por perfil. Lo que es del perfil (entorno de WebView2, escudo, base de
//! datos, ajustes, bóveda, historial, íconos) existe una sola vez y lo comparten todas las
//! ventanas: abrir otra ventana no crea otro entorno ni otro escudo ni otro bloqueo de la bóveda.
//!
//! Lo que es de cada ventana vive en [`WindowState`]: la ventana de Windows, su franja de
//! pestañas, el área de contenido, la pantalla completa, el aviso de permisos, la búsqueda y
//! demás interfaz propia, y la lista de descargas. La ventana "actual" guarda esos campos
//! directamente en `App` (así el resto del controlador no cambia: `self.window`,
//! `self.strip`...); las demás esperan en `parked` y [`App::activate_window`] las intercambia.
//!
//! # Reparto de eventos
//!
//! Cada ventana tiene su propio manejador (lo conecta `main`) que deja en el buzón un
//! `AppEvent::In(ventana, evento)`; los eventos de una vista web llevan el identificador de su
//! pestaña, y los identificadores de pestaña son únicos en todo el proceso (cada ventana tiene
//! su propia base, ver `TabStrip::id_base_for_window`). Antes de atender un evento, `drain`
//! pasa a ser actual la ventana a la que pertenece ([`target_window`]). Así ningún manejador
//! necesita saber que hay más de una.
//!
//! # Qué se guarda y qué se cierra
//!
//! * La sesión (versión 4) guarda una sección por ventana ([`snapshot_set`]).
//! * Cerrar una ventana habiendo otras vivas: la ventana se quita, sus vistas se sueltan y la
//!   sesión se guarda sin ella ([`close_plan`]).
//! * Cerrar la última: el bucle de mensajes termina y `shutdown` guarda lo que quedó. Quien
//!   cierra una por una "olvida" las anteriores, como en Chrome.
//! * "Salir" (menú principal), borrar el perfil abierto y el fin de sesión de Windows guardan
//!   TODAS las ventanas primero y congelan la sesión: cerrarlas una tras otra ya no la cambia,
//!   y al abrir de nuevo vuelven todas.
//! * Una ventana cerrada habiendo otras se recuerda en memoria (hasta [`CLOSED_WINDOWS`]):
//!   Ctrl+Shift+T y «Reabrir pestaña cerrada» la traen de vuelta con todas sus pestañas si es lo
//!   último que se cerró, como en Chrome (1.15.4, pedido del dueño: «no puedo regresar a las
//!   páginas anteriores»).

use std::{cell::Cell, mem, rc::Rc};

use tn_shell::{Rect, Window, WindowBounds};
use tn_tabs::{MAX_WINDOWS, Session, SessionSet, Tab, TabId, TabStrip, next_close_seq};

use super::{App, AppEvent, descargas_flow, interfaz_flow, permisos_flow};

/// Número de una ventana del perfil. Crece sin reutilizarse mientras el proceso vive.
pub type WinId = u32;

/// Crea una ventana de Windows con sus manejadores conectados al buzón de la aplicación. La
/// entrega `main`, que es quien sabe conectar los eventos; `App` solo decide cuándo hace falta
/// una.
pub type WindowFactory = Box<dyn Fn(WinId) -> Result<Rc<Window>, String>>;

/// Lo que es de una ventana (ver el diseño arriba).
pub(super) struct WindowState {
    pub(super) id: WinId,
    pub(super) window: Rc<Window>,
    pub(super) strip: TabStrip,
    pub(super) content: Rect,
    pub(super) page_fullscreen: bool,
    pub(super) user_fullscreen: bool,
    pub(super) minimized_since: Option<std::time::Instant>,
    pub(super) shield_panel_tab: Option<TabId>,
    pub(super) permission: Option<permisos_flow::PendingPermission>,
    pub(super) interfaz: interfaz_flow::Interfaz,
    pub(super) downloads: descargas_flow::Downloads,
    pub(super) page_focus_pending: Cell<bool>,
}

impl WindowState {
    pub(super) fn new(id: WinId, window: Rc<Window>, strip: TabStrip) -> Self {
        let content = window.content_rect();
        Self {
            id,
            window,
            strip,
            content,
            page_fullscreen: false,
            user_fullscreen: false,
            minimized_since: None,
            shield_panel_tab: None,
            permission: None,
            interfaz: interfaz_flow::Interfaz::default(),
            downloads: descargas_flow::Downloads::default(),
            page_focus_pending: Cell::new(false),
        }
    }
}

/// Cuántas ventanas cerradas se recuerdan para reabrirlas.
pub(super) const CLOSED_WINDOWS: usize = 10;

/// Ventana cerrada que se puede reabrir con sus pestañas. Solo vive en memoria.
pub(super) struct ClosedWindow {
    /// Orden del cierre, comparable con el de las pestañas ([`next_close_seq`]).
    pub(super) seq: u64,
    pub(super) session: Session,
}

/// Dónde queda una ventana nueva.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Placement {
    /// En cascada respecto de la última ventana abierta.
    Cascade,
    /// Con la esquina superior izquierda cerca de este punto de la pantalla (píxeles).
    Near(i32, i32),
}

// ---- Lógica pura ----------------------------------------------------------------------------

/// Vale la pena recordar la ventana cerrada: tiene alguna página además de la nueva pestaña y
/// la de elegir perfil (la ventana de paso de esa página no se recuerda).
pub(super) fn worth_remembering(session: &Session) -> bool {
    session.tabs.iter().any(|tab| {
        !tab.url.is_empty() && tab.url != tn_pages::NEW_TAB_URL && tab.url != tn_pages::PROFILES_URL
    })
}

/// Anota una ventana cerrada; la más vieja se olvida pasado el tope.
pub(super) fn remember_window(list: &mut Vec<ClosedWindow>, session: Session) {
    if list.len() == CLOSED_WINDOWS {
        list.remove(0);
    }
    list.push(ClosedWindow {
        seq: next_close_seq(),
        session,
    });
}

/// Ctrl+Shift+T reabre la ventana cerrada si se cerró después que la última pestaña cerrada de
/// la ventana actual.
pub(super) fn window_goes_first(tab_seq: Option<u64>, window_seq: Option<u64>) -> bool {
    window_seq.is_some_and(|w| tab_seq.is_none_or(|t| w > t))
}

/// A qué ventana pertenece un evento y cuál debe pasar a ser la actual.
///
/// * Un evento de una ventana (`In`) va a esa ventana.
/// * Un evento de una pestaña va a la ventana que la tiene (`owner_of`).
/// * Lo demás se atiende en la ventana actual.
///
/// `None`: el evento es de una ventana o de una pestaña que ya no existe; se descarta.
pub(super) fn target_window(
    event: &AppEvent,
    current: WinId,
    window_exists: impl Fn(WinId) -> bool,
    owner_of: impl Fn(TabId) -> Option<WinId>,
) -> Option<WinId> {
    if let AppEvent::In(win, _) = event {
        return window_exists(*win).then_some(*win);
    }
    match event.tab() {
        // Una pestaña ya cerrada: el controlador lo ignora en la ventana actual (todas sus
        // funciones revisan que la pestaña exista).
        Some(tab) => Some(owner_of(tab).unwrap_or(current)),
        None => Some(current),
    }
}

/// Qué pasa con una ventana destruida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ClosePlan {
    /// Era la última viva: se queda como está y el cierre de la aplicación guarda la sesión
    /// con ella.
    KeepForShutdown,
    /// Se quita (se sueltan sus vistas) y, si `save`, la sesión se guarda sin ella.
    Remove { save: bool },
}

/// Qué hacer al destruirse una ventana, con `alive_others` ventanas más aún vivas y la sesión
/// congelada o no (se guardó entera al salir).
pub(super) fn close_plan(alive_others: usize, frozen: bool) -> ClosePlan {
    if alive_others == 0 {
        ClosePlan::KeepForShutdown
    } else {
        ClosePlan::Remove { save: !frozen }
    }
}

/// Qué ventana queda como actual al quitar `doomed`: la que estaba al frente si sigue viva, y si
/// no, la primera viva por número. `alive` lista las ventanas vivas, sin `doomed`.
pub(super) fn successor(front: WinId, doomed: WinId, alive: &[WinId]) -> Option<WinId> {
    if front != doomed && alive.contains(&front) {
        return Some(front);
    }
    alive.iter().copied().filter(|&w| w != doomed).min()
}

/// Foto de la sesión de todas las ventanas, en el orden en que se crearon.
pub(super) fn snapshot_set<'a>(
    strips: impl IntoIterator<Item = (WinId, &'a TabStrip)>,
) -> SessionSet {
    let mut windows: Vec<(WinId, Session)> = strips
        .into_iter()
        .map(|(id, strip)| (id, strip.snapshot()))
        .collect();
    windows.sort_by_key(|(id, _)| *id);
    SessionSet {
        windows: windows.into_iter().map(|(_, session)| session).collect(),
    }
}

/// Una pestaña soltada lejos de la franja solo sale a una ventana nueva si la ventana tiene más
/// de una: con una sola, sacarla dejaría la ventana de origen vacía y no habría diferencia con
/// mover la ventana.
pub(super) fn drag_out_allowed(tabs_in_window: usize) -> bool {
    tabs_in_window > 1
}

/// Cabe otra ventana (hay un tope para que la sesión siempre se pueda guardar entera).
pub(super) fn can_add_window(open: usize) -> bool {
    open < MAX_WINDOWS
}

/// Esquina de una ventana nueva para que el puntero (`x`, `y`, pantalla) quede sobre su barra de
/// pestañas, dentro del área de trabajo `work` (`izquierda, arriba, derecha, abajo`).
pub(super) fn near_cursor(
    cursor: (i32, i32),
    size: (i32, i32),
    work: (i32, i32, i32, i32),
) -> (i32, i32) {
    /// Cuánto queda el puntero a la derecha y debajo de la esquina de la ventana, para que se
    /// sienta agarrada de su pestaña.
    const GRAB: (i32, i32) = (120, 22);
    let (left, top, right, bottom) = work;
    let x = (cursor.0 - GRAB.0).clamp(left, (right - size.0).max(left));
    let y = (cursor.1 - GRAB.1).clamp(top, (bottom - size.1).max(top));
    (x, y)
}

// ---- Cambio de ventana actual ---------------------------------------------------------------

impl App {
    /// Cambia los campos de la ventana actual por los de `other` (y su número).
    fn swap_window_fields(&mut self, other: &mut WindowState) {
        mem::swap(&mut self.win_id, &mut other.id);
        mem::swap(&mut self.window, &mut other.window);
        mem::swap(&mut self.strip, &mut other.strip);
        mem::swap(&mut self.content, &mut other.content);
        mem::swap(&mut self.page_fullscreen, &mut other.page_fullscreen);
        mem::swap(&mut self.user_fullscreen, &mut other.user_fullscreen);
        mem::swap(&mut self.minimized_since, &mut other.minimized_since);
        mem::swap(&mut self.shield_panel_tab, &mut other.shield_panel_tab);
        mem::swap(&mut self.permission, &mut other.permission);
        mem::swap(&mut self.interfaz, &mut other.interfaz);
        mem::swap(&mut self.downloads, &mut other.downloads);
        mem::swap(&mut self.page_focus_pending, &mut other.page_focus_pending);
    }

    /// Pasa a ser actual la ventana `id`. `false` si no existe (la actual no cambia).
    pub(super) fn activate_window(&mut self, id: WinId) -> bool {
        if id == self.win_id {
            return true;
        }
        let Some(index) = self.parked.iter().position(|w| w.id == id) else {
            return false;
        };
        let mut other = self.parked.swap_remove(index);
        self.swap_window_fields(&mut other);
        // `other` ya trae lo que era la actual, con su número.
        self.parked.push(other);
        true
    }

    /// Números de todas las ventanas, de menor a mayor.
    pub(super) fn window_ids(&self) -> Vec<WinId> {
        let mut ids: Vec<WinId> = self.parked.iter().map(|w| w.id).collect();
        ids.push(self.win_id);
        ids.sort_unstable();
        ids
    }

    /// Cuántas ventanas hay abiertas.
    pub(super) fn window_count(&self) -> usize {
        self.parked.len() + 1
    }

    /// Ventana a la que pertenece la pestaña `id`.
    pub(super) fn window_of_tab(&self, id: TabId) -> Option<WinId> {
        if self.strip.get(id).is_some() {
            return Some(self.win_id);
        }
        self.parked
            .iter()
            .find(|w| w.strip.get(id).is_some())
            .map(|w| w.id)
    }

    /// Ventana cuya lista de descargas sigue la vista de la pestaña cerrada `id` (ver
    /// `descargas_flow`): los avisos de esa vista van a ella.
    pub(super) fn window_keeping_downloads_of(&self, id: TabId) -> Option<WinId> {
        if self.keeps_download_view(id) {
            return Some(self.win_id);
        }
        self.parked
            .iter()
            .find(|w| w.downloads.keeps_view(id.get()))
            .map(|w| w.id)
    }

    /// La pestaña `id`, esté en la ventana que esté.
    pub(super) fn tab_anywhere(&self, id: TabId) -> Option<&Tab> {
        self.strip
            .get(id)
            .or_else(|| self.parked.iter().find_map(|w| w.strip.get(id)))
    }

    /// La pestaña con el número `raw` (el de la interfaz) y su ventana, en cualquiera.
    pub(super) fn find_tab_anywhere(&self, raw: u64) -> Option<(WinId, TabId)> {
        let own = self
            .strip
            .tabs()
            .iter()
            .map(Tab::id)
            .find(|t| t.get() == raw);
        if let Some(id) = own {
            return Some((self.win_id, id));
        }
        self.parked.iter().find_map(|w| {
            w.strip
                .tabs()
                .iter()
                .map(Tab::id)
                .find(|t| t.get() == raw)
                .map(|id| (w.id, id))
        })
    }

    /// Ventana de Windows que contiene la pestaña `id` (su vista cuelga de ella).
    pub(super) fn window_for_tab(&self, id: TabId) -> &Rc<Window> {
        if self.strip.get(id).is_none()
            && let Some(parked) = self.parked.iter().find(|w| w.strip.get(id).is_some())
        {
            return &parked.window;
        }
        &self.window
    }

    /// Las pestañas de todas las ventanas.
    pub(super) fn all_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.strip
            .tabs()
            .iter()
            .chain(self.parked.iter().flat_map(|w| w.strip.tabs().iter()))
    }

    /// Corre `f` con cada ventana como actual, y deja como actual la que lo era.
    pub(super) fn each_window(&mut self, mut f: impl FnMut(&mut App)) {
        let home = self.win_id;
        for id in self.window_ids() {
            if self.activate_window(id) {
                f(self);
            }
        }
        self.activate_window(home);
    }

    /// Foto de la sesión de todas las ventanas.
    pub(super) fn session_set(&self) -> SessionSet {
        snapshot_set(
            std::iter::once((self.win_id, &self.strip))
                .chain(self.parked.iter().map(|w| (w.id, &w.strip))),
        )
    }

    // ---- Abrir ventanas ----------------------------------------------------------------

    /// La aplicación sabe abrir otra ventana y no se llegó al tope.
    pub(super) fn can_open_window(&self) -> bool {
        self.window_factory.is_some() && can_add_window(self.window_count())
    }

    /// Crea la ventana de Windows de una ventana nueva, con su franja vacía (o la de `session`)
    /// y queda esperando entre las demás: no pasa a ser la actual. `None` si no se pudo.
    pub(super) fn create_window(
        &mut self,
        session: Option<&Session>,
        placement: Placement,
    ) -> Option<WinId> {
        if !can_add_window(self.window_count()) {
            log::warn!("no se abre otra ventana: ya hay {}", self.window_count());
            return None;
        }
        let factory = self.window_factory.as_ref()?;
        let id = self.next_win_id;
        let window = match factory(id) {
            Ok(window) => window,
            Err(err) => {
                log::error!("no se pudo crear la ventana nueva: {err}");
                return None;
            }
        };
        self.next_win_id += 1;
        // Misma apariencia que la actual, sin la cortina animada: la ventana aún no se ve.
        window.set_theme(self.window.theme(), false);
        window.set_bookmarks_bar_visible(self.bookmarks_bar_visible);
        let bounds = self.bounds_for(placement);
        // Las que abre la persona se activan; las que vuelven con la sesión no le quitan el foco
        // a lo que esté haciendo.
        window.show_at(bounds, session.is_none());
        self.last_bounds = Some(bounds);
        let base = TabStrip::id_base_for_window(id);
        let strip = match session {
            Some(session) => TabStrip::from_session_with_base(session, base),
            None => TabStrip::with_id_base(base),
        };
        self.parked.push(WindowState::new(id, window, strip));
        // La barra de marcadores de la ventana nueva se pide a la base; la respuesta llega a
        // todas las ventanas. Igual si hay descargas guardadas (el botón de la barra).
        self.store.request_bookmarks_bar();
        self.store.request_has_downloads();
        Some(id)
    }

    /// Posición y tamaño de una ventana nueva.
    fn bounds_for(&self, placement: Placement) -> WindowBounds {
        let source = self
            .last_bounds
            .or_else(|| self.window.bounds())
            .unwrap_or(WindowBounds {
                x: 80,
                y: 60,
                width: 1280,
                height: 800,
                maximized: false,
            });
        let own_work = self.window.work_area().unwrap_or((0, 0, 1920, 1080));
        match placement {
            Placement::Cascade => source.cascaded(own_work),
            Placement::Near(x, y) => {
                // El monitor es el del puntero, no el de la ventana de origen.
                let work = tn_shell::work_area_at(x, y).unwrap_or(own_work);
                let (x, y) = near_cursor((x, y), (source.width, source.height), work);
                WindowBounds {
                    x,
                    y,
                    // Soltada con el puntero, la ventana nueva no sale maximizada.
                    maximized: false,
                    ..source
                }
            }
        }
    }

    /// Ctrl+N y "Nueva ventana" del menú: otra ventana del mismo perfil con una pestaña nueva,
    /// que pasa a ser la actual.
    pub(super) fn open_new_window(&mut self) {
        let Some(id) = self.create_window(None, Placement::Cascade) else {
            return;
        };
        self.activate_window(id);
        let context = self.context;
        self.open_tab("", None, context);
        log::info!(
            "ventana nueva del mismo perfil: {} abiertas",
            self.window_count()
        );
    }

    /// Reabre una ventana de la sesión guardada y vuelve a la ventana que era la actual. Solo la
    /// pestaña activa recibe vista (lo que no se ve no trabaja).
    pub(super) fn restore_window(&mut self, session: &Session) -> Option<WinId> {
        let home = self.win_id;
        let id = self.create_window(Some(session), Placement::Cascade)?;
        self.activate_window(id);
        let now = std::time::Instant::now();
        let active = self.strip.active_id();
        for tab in self.strip.tabs() {
            if Some(tab.id()) != active {
                self.hidden_since.insert(tab.id(), now);
            }
        }
        if self.strip.is_empty() {
            let context = self.context;
            self.open_tab("", None, context);
        } else {
            self.sync_active(None);
        }
        self.activate_window(home);
        Some(id)
    }

    /// Reabre la última ventana cerrada con sus pestañas, al frente (Ctrl+Shift+T). Si ya no
    /// cabe otra ventana, queda en la lista.
    pub(super) fn reopen_closed_window(&mut self) {
        let Some(closed) = self.closed_windows.pop() else {
            return;
        };
        let Some(id) = self.restore_window(&closed.session) else {
            self.closed_windows.push(closed);
            return;
        };
        self.activate_window(id);
        self.mark_front();
        self.window.bring_to_front();
        self.session_dirty = true;
        self.refresh_can_reopen_all();
        log::info!(
            "ventana cerrada reabierta con {} pestañas",
            closed.session.tabs.len()
        );
    }

    /// Hay algo que reabrir en la ventana actual: una pestaña suya o una ventana cerrada.
    pub(super) fn refresh_can_reopen(&self) {
        self.window
            .set_can_reopen(self.strip.can_reopen() || !self.closed_windows.is_empty());
    }

    /// Igual que [`App::refresh_can_reopen`] en todas las ventanas: la lista de ventanas cerradas
    /// es del perfil.
    pub(super) fn refresh_can_reopen_all(&self) {
        self.refresh_can_reopen();
        let windows = !self.closed_windows.is_empty();
        for parked in &self.parked {
            parked
                .window
                .set_can_reopen(parked.strip.can_reopen() || windows);
        }
    }

    /// Vuelve a mostrar las ventanas del perfil que quedaron ocultas sin cerrarse (ver
    /// `Window::reveal_if_hidden`).
    pub(super) fn reveal_hidden_windows(&self) {
        self.window.reveal_if_hidden();
        for parked in &self.parked {
            parked.window.reveal_if_hidden();
        }
    }

    // ---- Mover una pestaña -------------------------------------------------------------

    /// "Mover a una ventana nueva" del menú de la pestaña `raw`, o su arrastre fuera de la
    /// franja (`near`: dónde cayó el puntero).
    ///
    /// La pestaña sale de su ventana con su dirección, su título, su contexto y su ícono; en la
    /// ventana nueva se vuelve a crear la vista (se pierden el historial de atrás y adelante, lo
    /// que se haya escrito en formularios y el silencio). No viajan que estuviera fijada ni su
    /// grupo (los grupos son de cada ventana). Si la ventana de origen se queda sin pestañas, se
    /// cierra.
    pub(super) fn move_tab_to_new_window(&mut self, raw: u64, near: Option<(i32, i32)>) {
        let Some(id) = self.find_tab(raw) else {
            return;
        };
        let origin = self.win_id;
        let placement = near.map_or(Placement::Cascade, |(x, y)| Placement::Near(x, y));
        let Some(target) = self.create_window(None, placement) else {
            return;
        };
        let before = self.strip.active_id();
        let Some((moved, closed)) = self.strip.take_for_move(id) else {
            // No pasa (la pestaña se acaba de buscar), pero la ventana vacía no se queda.
            self.discard_empty_window(target);
            return;
        };
        let icon = self.icons.get(&id).cloned();
        self.forget_tab(id);
        self.session_dirty = true;
        self.memory_dirty = true;
        if closed.was_last {
            // Sin pestañas: la ventana de origen se cierra; su Destroyed la quita.
            self.window.close();
        } else {
            self.sync_active(before);
        }
        self.activate_window(target);
        let new_id = self.open_tab(&moved.url, None, moved.context);
        if !moved.title.is_empty() {
            self.strip.set_title(new_id, &moved.title);
        }
        if let Some(icon) = icon {
            self.icons.insert(new_id, icon);
        }
        self.refresh_tabs();
        log::info!("pestaña movida a una ventana nueva");
        debug_assert_ne!(origin, target);
    }

    /// Quita una ventana que se creó y no llegó a usarse.
    fn discard_empty_window(&mut self, id: WinId) {
        if let Some(index) = self.parked.iter().position(|w| w.id == id) {
            let state = self.parked.swap_remove(index);
            state.window.close();
        }
    }

    // ---- Cerrar ------------------------------------------------------------------------

    /// La ventana actual se destruyó (la persona la cerró). Ver [`close_plan`].
    pub(super) fn on_window_destroyed(&mut self) {
        let doomed = self.win_id;
        let alive: Vec<WinId> = self
            .parked
            .iter()
            .filter(|w| w.window.is_alive())
            .map(|w| w.id)
            .collect();
        let ClosePlan::Remove { save } = close_plan(alive.len(), self.session_frozen) else {
            return;
        };
        // Ctrl+Shift+T la puede traer de vuelta (no al salir: ahí la sesión ya la guardó).
        if save {
            let session = self.strip.snapshot();
            if worth_remembering(&session) {
                remember_window(&mut self.closed_windows, session);
            }
        }
        // Sus vistas se sueltan ahora, con ella como ventana actual. También las que seguían
        // por sus descargas: su lista se va con la ventana.
        self.release_kept_downloads();
        for id in self
            .strip
            .tabs()
            .iter()
            .map(Tab::id)
            .collect::<Vec<TabId>>()
        {
            self.forget_tab(id);
        }
        let Some(next) = successor(self.front_win, doomed, &alive) else {
            return;
        };
        self.activate_window(next);
        self.parked.retain(|w| w.id != doomed);
        if self.front_win == doomed {
            self.front_win = self.win_id;
        }
        self.publish_front();
        self.refresh_can_reopen_all();
        // La ventana que queda repasa lo que depende del conjunto (por ejemplo, el panel).
        self.memory_dirty = true;
        if save {
            self.save_session(false);
        }
        log::info!("ventana cerrada: quedan {}", self.window_count());
    }

    /// "Salir": guarda la sesión con TODAS las ventanas, la congela y las cierra.
    pub(super) fn quit_all(&mut self) {
        self.window.cancel_save();
        self.save_session(true);
        self.session_frozen = true;
        let windows: Vec<Rc<Window>> = std::iter::once(&self.window)
            .chain(self.parked.iter().map(|w| &w.window))
            .cloned()
            .collect();
        for window in windows {
            window.close();
        }
    }

    // ---- Instancia ---------------------------------------------------------------------

    /// La ventana actual es la más reciente que se usó: otra instancia que pida abrir
    /// direcciones debe traer esta al frente.
    pub(super) fn mark_front(&mut self) {
        if self.front_win == self.win_id && self.front_published {
            return;
        }
        self.front_win = self.win_id;
        self.publish_front();
    }

    /// Anota en los candados de instancia la ventana al frente (la actual, o la que quedó).
    pub(super) fn publish_front(&mut self) {
        let handle = self.window.instance_handle();
        if let Some(lock) = self.window_lock.as_mut() {
            lock.publish(handle);
        }
        if let Some(lock) = self.main_lock.borrow_mut().as_mut() {
            lock.publish(handle);
        }
        self.front_published = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tn_tabs::OpenPosition;

    fn strip_with(base_window: WinId, urls: &[&str]) -> TabStrip {
        let mut strip = TabStrip::with_id_base(TabStrip::id_base_for_window(base_window));
        for url in urls {
            strip.open(url, OpenPosition::End, true);
        }
        strip
    }

    fn web(tab: TabId) -> AppEvent {
        AppEvent::Web(tab, tn_webview::WebViewEvent::DomReady)
    }

    // ---- Reparto de eventos por ventana --------------------------------------------------

    #[test]
    fn un_evento_de_ventana_va_a_esa_ventana() {
        let event = AppEvent::In(
            2,
            Box::new(AppEvent::Command(crate::shortcuts::Command::NewTab)),
        );
        let target = target_window(&event, 0, |w| w <= 2, |_| None);
        assert_eq!(target, Some(2));
    }

    #[test]
    fn un_evento_de_una_ventana_cerrada_se_descarta() {
        let event = AppEvent::In(
            5,
            Box::new(AppEvent::Command(crate::shortcuts::Command::NewTab)),
        );
        assert_eq!(target_window(&event, 0, |w| w <= 2, |_| None), None);
    }

    #[test]
    fn un_evento_de_pestana_va_a_la_ventana_que_la_tiene() {
        let first = strip_with(0, &["https://a/"]);
        let second = strip_with(1, &["https://b/"]);
        let tab_b = second.tabs()[0].id();
        let tab_a = first.tabs()[0].id();
        let owner = |tab: TabId| {
            [(0, &first), (1, &second)]
                .into_iter()
                .find(|(_, strip)| strip.get(tab).is_some())
                .map(|(win, _)| win)
        };
        assert_eq!(target_window(&web(tab_b), 0, |_| true, owner), Some(1));
        assert_eq!(target_window(&web(tab_a), 1, |_| true, owner), Some(0));
        // Una pestaña que ya se cerró se atiende donde se está: las funciones la ignoran.
        let gone = TabStrip::with_id_base(TabStrip::id_base_for_window(7));
        let mut gone = gone;
        let lost = gone.open("https://x/", OpenPosition::End, true);
        assert_eq!(target_window(&web(lost), 1, |_| true, owner), Some(1));
    }

    #[test]
    fn lo_que_no_es_de_una_ventana_ni_de_una_pestana_va_a_la_actual() {
        let event = AppEvent::Shell(tn_shell::ShellEvent::Tick);
        assert_eq!(target_window(&event, 3, |_| true, |_| None), Some(3));
    }

    #[test]
    fn las_pestanas_de_dos_ventanas_nunca_comparten_numero() {
        let first = strip_with(0, &["https://a/", "https://b/"]);
        let second = strip_with(1, &["https://a/", "https://b/"]);
        for a in first.tabs() {
            for b in second.tabs() {
                assert_ne!(a.id(), b.id());
            }
        }
    }

    // ---- Qué se cierra y qué se guarda ---------------------------------------------------

    #[test]
    fn al_cerrar_una_de_varias_se_quita_y_se_guarda() {
        assert_eq!(close_plan(2, false), ClosePlan::Remove { save: true });
        assert_eq!(close_plan(1, false), ClosePlan::Remove { save: true });
    }

    fn session_of(urls: &[&str]) -> Session {
        Session {
            tabs: urls
                .iter()
                .map(|url| tn_tabs::SessionTab {
                    url: (*url).to_owned(),
                    title: String::new(),
                    context: 1,
                    pinned: false,
                    group: None,
                })
                .collect(),
            groups: Vec::new(),
            active: Some(0),
        }
    }

    #[test]
    fn se_recuerda_la_ventana_con_paginas() {
        assert!(worth_remembering(&session_of(&[
            tn_pages::NEW_TAB_URL,
            "https://ejemplo.com/"
        ])));
        assert!(!worth_remembering(&session_of(&[tn_pages::NEW_TAB_URL])));
        assert!(!worth_remembering(&session_of(&[tn_pages::PROFILES_URL])));
        assert!(!worth_remembering(&session_of(&[""])));
    }

    #[test]
    fn las_ventanas_cerradas_tienen_tope() {
        let mut list = Vec::new();
        for i in 0..CLOSED_WINDOWS + 3 {
            remember_window(&mut list, session_of(&[&format!("https://e{i}.example/")]));
        }
        assert_eq!(list.len(), CLOSED_WINDOWS);
        assert_eq!(list[0].session.tabs[0].url, "https://e3.example/");
        assert!(list.windows(2).all(|w| w[0].seq < w[1].seq));
    }

    #[test]
    fn ctrl_shift_t_reabre_lo_ultimo_que_se_cerro() {
        assert!(!window_goes_first(None, None));
        assert!(!window_goes_first(Some(4), None));
        assert!(window_goes_first(None, Some(4)));
        assert!(window_goes_first(Some(3), Some(4)));
        assert!(!window_goes_first(Some(5), Some(4)));
    }

    #[test]
    fn al_cerrar_la_ultima_se_deja_para_el_cierre() {
        assert_eq!(close_plan(0, false), ClosePlan::KeepForShutdown);
        assert_eq!(close_plan(0, true), ClosePlan::KeepForShutdown);
    }

    #[test]
    fn con_la_sesion_congelada_se_quita_sin_guardar() {
        // "Salir" guardó todas las ventanas: cerrarlas una por una no cambia el archivo.
        assert_eq!(close_plan(3, true), ClosePlan::Remove { save: false });
    }

    #[test]
    fn la_sucesora_es_la_que_estaba_al_frente_si_vive() {
        assert_eq!(successor(3, 1, &[0, 2, 3]), Some(3));
        // Si la del frente es la que se cierra, o ya no vive, la primera viva.
        assert_eq!(successor(1, 1, &[2, 0, 3]), Some(0));
        assert_eq!(successor(9, 1, &[2, 3]), Some(2));
        assert_eq!(successor(0, 0, &[]), None);
    }

    #[test]
    fn la_sesion_guarda_una_seccion_por_ventana_en_orden_de_creacion() {
        let first = strip_with(0, &["https://a/"]);
        let third = strip_with(2, &["https://c/", "https://d/"]);
        let second = strip_with(1, &["https://b/"]);
        // Aunque se entreguen desordenadas (la actual primero, las demás como quedaron).
        let set = snapshot_set([(2, &third), (0, &first), (1, &second)]);
        let urls: Vec<Vec<&str>> = set
            .windows
            .iter()
            .map(|w| w.tabs.iter().map(|t| t.url.as_str()).collect())
            .collect();
        assert_eq!(
            urls,
            [
                vec!["https://a/"],
                vec!["https://b/"],
                vec!["https://c/", "https://d/"]
            ]
        );
        // Y lo escrito se vuelve a leer igual.
        assert_eq!(SessionSet::from_text(&set.to_text()), Ok(set));
    }

    #[test]
    fn una_ventana_con_solo_nueva_pestana_se_guarda_vacia_y_vuelve() {
        let first = strip_with(0, &["https://a/"]);
        let blank = strip_with(1, &[""]);
        let set = snapshot_set([(0, &first), (1, &blank)]);
        assert_eq!(set.windows.len(), 2);
        assert!(set.windows[1].tabs.is_empty());
        let back = SessionSet::from_text(&set.to_text()).expect("válida");
        assert_eq!(back.windows.len(), 2);
    }

    // ---- Mover una pestaña ---------------------------------------------------------------

    #[test]
    fn mover_la_ultima_pestana_deja_la_ventana_de_origen_sin_pestanas() {
        let mut strip = strip_with(0, &["https://a/"]);
        let only = strip.tabs()[0].id();
        let (moved, closed) = strip.take_for_move(only).expect("existe");
        assert_eq!(moved.url, "https://a/");
        assert!(closed.was_last, "la ventana de origen debe cerrarse");
        assert!(strip.is_empty());
    }

    #[test]
    fn mover_una_pestana_de_varias_deja_la_ventana_con_las_demas() {
        let mut strip = strip_with(0, &["https://a/", "https://b/", "https://c/"]);
        let middle = strip.tabs()[1].id();
        let (_, closed) = strip.take_for_move(middle).expect("existe");
        assert!(!closed.was_last);
        assert_eq!(strip.len(), 2);
        assert!(closed.next_active.is_some());
    }

    #[test]
    fn solo_se_arrastra_fuera_una_pestana_si_hay_otra_que_se_queda() {
        assert!(!drag_out_allowed(0));
        assert!(!drag_out_allowed(1));
        assert!(drag_out_allowed(2));
    }

    #[test]
    fn hay_un_tope_de_ventanas() {
        assert!(can_add_window(1));
        assert!(can_add_window(MAX_WINDOWS - 1));
        assert!(!can_add_window(MAX_WINDOWS));
    }

    #[test]
    fn la_ventana_soltada_queda_bajo_el_puntero_y_dentro_de_la_pantalla() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(near_cursor((600, 300), (1000, 700), work), (480, 278));
        // Cerca del borde derecho e inferior no se sale.
        assert_eq!(near_cursor((1900, 1030), (1000, 700), work), (920, 340));
        // Arriba a la izquierda tampoco.
        assert_eq!(near_cursor((10, 5), (1000, 700), work), (0, 0));
        // Una ventana más grande que el área queda en la esquina.
        assert_eq!(near_cursor((500, 500), (3000, 2000), work), (0, 0));
    }
}
